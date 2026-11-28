//! Sync of calendars and contacts.
//!
//! See the architecture document, "P3: calendar and contacts core",
//! "Sync". Generic over the backend and the store; it branches on the
//! backend's declared capabilities only (invariant 5). The server wins;
//! local patches stay on top of what it sends.

use std::collections::{HashMap, HashSet};

use crate::backend::mail::{MailError, SyncToken};
use crate::backend::pim::{
    ObjectChangesOutcome, PimBackend, PimKind, RemoteObject, RemoteObjectId,
};
use crate::model::AccountId;
use crate::sync::SyncError;

use super::store::ServerWrite;
use super::{PimStore, StoredObject, apply_patch, index, text};

/// Object ids per listing page.
pub const LIST_PAGE: u32 = 500;

/// Objects fetched per `get`.
const GET_BATCH: usize = 500;

/// What a sync of one kind did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PimSyncReport {
    /// The account offers the kind; false means nothing was done.
    pub supported: bool,
    /// Every object was listed (no stored state, or a reset).
    pub full: bool,
    pub stored: usize,
    pub removed: usize,
}

/// Brings one kind of one account up to date with the server.
///
/// # Errors
///
/// Fails if the backend or store fails. A failed sync leaves the stored
/// state unchanged, so the next sync repeats the work.
pub async fn sync_kind<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    kind: PimKind,
) -> Result<PimSyncReport, SyncError> {
    let report = sync_objects(backend, store, account, kind).await?;
    if kind == PimKind::Contacts && report.supported {
        // Contact photos (card p4-22); a failed download never fails the
        // sync and is tried again next time.
        super::photos::fetch(backend, store, account).await?;
    }
    Ok(report)
}

async fn sync_objects<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    kind: PimKind,
) -> Result<PimSyncReport, SyncError> {
    let mut report = PimSyncReport::default();
    if backend.pim_capabilities(kind).is_none() {
        return Ok(report);
    }
    report.supported = true;
    let collections = backend.list_collections(kind).await?;
    store.replace_collections(account, kind, &collections)?;
    if !collections.is_empty() {
        // New events and cards a switch to a moved mailbox held (card
        // ux-41, D51) get a collection of the new server and are queued.
        // The sync has no clock; due at once is what is meant.
        store.rehome_held_objects(account, kind, 0)?;
    }
    if collections.is_empty() {
        // Objects live in collections, so there are none to list; a shared
        // account with nothing of this kind shared answers the object
        // methods with an error on the reference server (cards p4-16,
        // p4-17).
        let gone = store.remote_object_ids(account, kind)?;
        store.remove_server_objects(account, kind, &gone)?;
        report.removed += gone.len();
        store.set_pim_object_state(account, kind, None)?;
        return Ok(report);
    }
    let state = store.pim_object_state(account, kind)?;
    match state {
        None => full(backend, store, account, kind, &mut report).await,
        Some(state) => {
            let mut since = SyncToken(state);
            loop {
                let outcome = match backend.object_changes(kind, &since).await {
                    Ok(o) => o,
                    // The reference server answers a state it no longer
                    // knows with `invalidArguments` rather than
                    // `cannotCalculateChanges`.
                    Err(MailError::InvalidReference(_)) => ObjectChangesOutcome::Reset,
                    Err(e) => return Err(e.into()),
                };
                match outcome {
                    ObjectChangesOutcome::Reset => {
                        return full(backend, store, account, kind, &mut report).await;
                    }
                    ObjectChangesOutcome::Changes(c) => {
                        let mut fetch = c.created;
                        fetch.extend(c.updated);
                        let destroyed: HashSet<&RemoteObjectId> = c.destroyed.iter().collect();
                        fetch.retain(|id| !destroyed.contains(id));
                        report.stored +=
                            fetch_and_store(backend, store, account, kind, &fetch).await?;
                        store.remove_server_objects(account, kind, &c.destroyed)?;
                        report.removed += c.destroyed.len();
                        store.set_pim_object_state(account, kind, Some(&c.new_state.0))?;
                        if !c.has_more {
                            return Ok(report);
                        }
                        since = c.new_state;
                    }
                }
            }
        }
    }
}

/// Lists every object, stores them, removes stored ones the server no
/// longer has, then stores the state taken before the listing.
async fn full<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    kind: PimKind,
    report: &mut PimSyncReport,
) -> Result<PimSyncReport, SyncError> {
    report.full = true;
    let state = backend.object_state(kind).await?;
    let mut seen: HashSet<RemoteObjectId> = HashSet::new();
    let mut after = None;
    loop {
        let page = backend
            .list_objects(kind, after.as_ref(), LIST_PAGE)
            .await?;
        report.stored += fetch_and_store(backend, store, account, kind, &page.ids).await?;
        seen.extend(page.ids);
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    let gone: Vec<RemoteObjectId> = store
        .remote_object_ids(account, kind)?
        .into_iter()
        .filter(|id| !seen.contains(id))
        .collect();
    store.remove_server_objects(account, kind, &gone)?;
    report.removed += gone.len();
    store.set_pim_object_state(account, kind, Some(&state.0))?;
    Ok(*report)
}

async fn fetch_and_store<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    kind: PimKind,
    ids: &[RemoteObjectId],
) -> Result<usize, SyncError> {
    let mut stored = 0;
    for chunk in ids.chunks(GET_BATCH) {
        let objects = backend.get_objects(kind, chunk).await?;
        stored += objects.len();
        store_objects(store, account, kind, objects)?;
    }
    Ok(stored)
}

/// Writes server objects, keeping each row's local patch and linking
/// objects created here whose `uid` the server now reports.
fn store_objects<S: PimStore>(
    store: &S,
    account: AccountId,
    kind: PimKind,
    objects: Vec<RemoteObject>,
) -> Result<(), SyncError> {
    if objects.is_empty() {
        return Ok(());
    }
    let remote_ids: Vec<RemoteObjectId> = objects.iter().map(|o| o.id.clone()).collect();
    let uids: Vec<String> = objects
        .iter()
        .filter_map(|o| text(&o.body, "uid").map(str::to_owned))
        .collect();
    let existing = store.objects_for_sync(account, kind, &remote_ids, &uids)?;
    let mut by_remote: HashMap<&RemoteObjectId, &StoredObject> = HashMap::new();
    let mut unlinked_by_uid: HashMap<&str, &StoredObject> = HashMap::new();
    for o in &existing {
        match &o.remote_id {
            Some(r) => {
                by_remote.insert(r, o);
            }
            None => {
                unlinked_by_uid.insert(o.uid.as_str(), o);
            }
        }
    }
    let mut writes = Vec::with_capacity(objects.len());
    for object in objects {
        let uid = text(&object.body, "uid").unwrap_or_default().to_owned();
        let row = by_remote
            .get(&object.id)
            .copied()
            .or_else(|| unlinked_by_uid.remove(uid.as_str()));
        let effective = match row {
            Some(r) => apply_patch(Some(&object.body), &r.patch.properties),
            None => object.body.clone(),
        };
        writes.push(ServerWrite {
            local: row.map(|r| r.id),
            index: index(kind, &effective),
            remote_id: object.id,
            uid,
            body: object.body,
            collections: object.collections,
        });
    }
    store.write_server_objects(account, kind, &writes)?;
    Ok(())
}

/// Syncs calendars, then contacts. A kind that fails does not stop the
/// other; the first error is returned after both ran.
///
/// # Errors
///
/// The first failure, if any.
pub async fn sync_calendars_and_contacts<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<(PimSyncReport, PimSyncReport), SyncError> {
    let calendar = sync_kind(backend, store, account, PimKind::Calendar).await;
    let contacts = sync_kind(backend, store, account, PimKind::Contacts).await;
    Ok((calendar?, contacts?))
}
