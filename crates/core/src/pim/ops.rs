//! Local changes to events and contact cards, and how the operation queue
//! sends them.
//!
//! A command writes the store and queues the operation in one transaction
//! (invariants 1 and 2); [`run_due`] sends it later through [`save`] and
//! [`destroy`], with the operations table, states and backoff of
//! [`crate::queue`]. See the architecture document, "P3: calendar
//! and contacts core", "Local changes".

use std::fmt;

use serde_json::{Map, Value};

use crate::backend::mail::MailError;
use crate::backend::pim::{PimBackend, PimKind, RemoteCollectionId, RemoteObjectId};
use crate::model::{AccountId, Operation, OperationId, OperationKind, OperationState};
use crate::queue::{RunReport, backoff_millis};
use crate::shell::persistence::StoreError;
use crate::shell::{Clock, Random, Store};

use super::event::ParticipationStatus;
use super::refused::{self, Pending, RefusalReason};
use super::store::{NewObject, ServerWrite};
use super::{CollectionId, LocalPatch, ObjectId, PimStore, StoredObject, diff, index, new_uid};

/// Why a command was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PimError {
    Store(StoreError),
    /// The object or collection does not exist (any more).
    NotFound,
    /// The collection does not allow the change.
    ReadOnly,
    /// The input cannot be stored as it is.
    Invalid(&'static str),
}

impl fmt::Display for PimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(e) => e.fmt(f),
            Self::NotFound => f.write_str("the item no longer exists"),
            Self::ReadOnly => f.write_str("this calendar or address book cannot be changed"),
            Self::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for PimError {}

impl From<StoreError> for PimError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

/// Properties the server owns or that the store keeps elsewhere; a body
/// written by the user never sets them.
const SERVER_OWNED: &[&str] = &[
    "id",
    "calendarIds",
    "addressBookIds",
    "created",
    "updated",
    "sequence",
    "isOrigin",
    "baseEventId",
    "blobId",
];

fn clean(mut body: Map<String, Value>) -> Map<String, Value> {
    for key in SERVER_OWNED {
        body.remove(*key);
    }
    body
}

fn writable<S: PimStore>(
    store: &S,
    account: AccountId,
    kind: PimKind,
    collections: &[CollectionId],
) -> Result<(), PimError> {
    if collections.is_empty() {
        return Err(PimError::Invalid("choose a calendar or address book"));
    }
    let known = store.collections(account, kind)?;
    for id in collections {
        let c = known
            .iter()
            .find(|c| c.id == *id)
            .ok_or(PimError::NotFound)?;
        if !c.may_write {
            return Err(PimError::ReadOnly);
        }
    }
    Ok(())
}

fn check_body(kind: PimKind, body: &Map<String, Value>) -> Result<(), PimError> {
    match kind {
        PimKind::Calendar if body.get("start").and_then(Value::as_str).is_none() => {
            Err(PimError::Invalid("an event needs a start"))
        }
        _ => Ok(()),
    }
}

/// Whether `color` is a colour written as `#rrggbb`, the one form the
/// calendar colour picker produces and every server takes.
#[must_use]
pub fn is_hex_color(color: &str) -> bool {
    color.len() == 7 && color.starts_with('#') && color[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// Stores the colour the user chose for a calendar (shown at once) and
/// queues sending it to the server. The colour is normalised to lower case.
///
/// # Errors
///
/// Fails when the calendar is unknown or cannot be changed, the colour is
/// not `#rrggbb`, or the store fails.
pub fn set_collection_color<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    id: CollectionId,
    color: &str,
) -> Result<(), PimError> {
    if !is_hex_color(color) {
        return Err(PimError::Invalid("choose a colour written as #rrggbb"));
    }
    let collection = store.collection(id)?.ok_or(PimError::NotFound)?;
    if !collection.may_write {
        return Err(PimError::ReadOnly);
    }
    store.set_collection_color(id, &color.to_ascii_lowercase(), clock.now_unix_millis())?;
    Ok(())
}

/// The longest name of a calendar or address book the user creates.
const MAX_COLLECTION_NAME: usize = 200;

/// Stores a calendar or address book the user created (card ux-80): shown
/// at once as a placeholder, created on the server by the queue. The name
/// is trimmed; a colour is kept for calendars only and sent once the
/// server has the calendar.
///
/// # Errors
///
/// Fails when the name is empty or too long, the colour is not `#rrggbb`,
/// or the store fails.
pub fn create_collection<S: PimStore, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    account: AccountId,
    kind: PimKind,
    name: &str,
    color: Option<&str>,
) -> Result<CollectionId, PimError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(PimError::Invalid("enter a name"));
    }
    if name.chars().count() > MAX_COLLECTION_NAME {
        return Err(PimError::Invalid("the name is too long"));
    }
    let color = match (kind, color) {
        (PimKind::Calendar, Some(c)) => {
            if !is_hex_color(c) {
                return Err(PimError::Invalid("choose a colour written as #rrggbb"));
            }
            Some(c.to_ascii_lowercase())
        }
        _ => None,
    };
    let mut bytes = [0_u8; 6];
    random.fill_bytes(&mut bytes);
    let key: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    Ok(store.add_new_collection(
        account,
        kind,
        name,
        color.as_deref(),
        &key,
        clock.now_unix_millis(),
    )?)
}

/// A create of a calendar or address book the server refused, kept to be
/// shown with Try again (card ux-80, `cal-dav-create`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedCreate {
    pub operation: OperationId,
    pub kind: PimKind,
    pub name: String,
    pub color: Option<String>,
    /// Why, in a few words, for "Couldn't create <name>: <reason>."
    pub reason: String,
}

/// The account's refused creates of calendars or address books.
///
/// # Errors
///
/// Fails if the store fails.
pub fn refused_creates<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Vec<RefusedCreate>, StoreError> {
    Ok(store
        .operations(account)?
        .into_iter()
        .filter(|o| o.state == OperationState::Failed)
        .filter_map(|o| match o.kind {
            OperationKind::CreateCollection {
                kind, name, color, ..
            } => Some(RefusedCreate {
                operation: o.id,
                kind,
                name,
                color,
                reason: o.last_error.unwrap_or_default(),
            }),
            _ => None,
        })
        .collect())
}

/// Try again for a refused create: drops the refused operation and stores
/// the same calendar or address book again (card ux-80).
///
/// # Errors
///
/// Fails when the operation is not a refused create of the account, or as
/// [`create_collection`].
pub fn retry_create<S: Store + PimStore, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    account: AccountId,
    operation: OperationId,
) -> Result<CollectionId, PimError> {
    let refused = refused_creates(store, account)?
        .into_iter()
        .find(|r| r.operation == operation)
        .ok_or(PimError::NotFound)?;
    store.finish_operation(operation)?;
    create_collection(
        store,
        random,
        clock,
        account,
        refused.kind,
        &refused.name,
        refused.color.as_deref(),
    )
}

/// Stores a new event or card in `collections` and queues its creation.
/// The core assigns its `uid`; `@type` and the JSContact version are filled
/// in when missing.
///
/// # Errors
///
/// Fails when a collection is unknown or read-only, the body is unusable,
/// or the store fails.
pub fn create_object<S: PimStore, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    account: AccountId,
    kind: PimKind,
    collections: &[CollectionId],
    body: Map<String, Value>,
) -> Result<ObjectId, PimError> {
    create_object_notify(
        store,
        random,
        clock,
        account,
        kind,
        collections,
        body,
        false,
    )
}

/// As [`create_object`]; with `notify`, the queued create asks the server
/// to send invitations to the event's attendees (calendars only).
///
/// # Errors
///
/// As [`create_object`]; also fails when `notify` is set for a contact.
#[allow(clippy::too_many_arguments)]
pub fn create_object_notify<S: PimStore, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    account: AccountId,
    kind: PimKind,
    collections: &[CollectionId],
    body: Map<String, Value>,
    notify: bool,
) -> Result<ObjectId, PimError> {
    check_notify(kind, notify)?;
    create_with_uid(
        store,
        clock,
        account,
        kind,
        collections,
        body,
        new_uid(random),
        notify,
    )
}

fn check_notify(kind: PimKind, notify: bool) -> Result<(), PimError> {
    if notify && kind != PimKind::Calendar {
        return Err(PimError::Invalid("only events can notify attendees"));
    }
    Ok(())
}

/// Stores an event received by mail (an invitation the user answered) and
/// queues its creation. Unlike [`create_object`] it keeps the body's `uid`,
/// which identifies the meeting to the organizer and to the other
/// participants.
///
/// # Errors
///
/// As [`create_object`]; also fails when the body has no `uid`.
pub fn add_received_object<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    kind: PimKind,
    collections: &[CollectionId],
    body: Map<String, Value>,
) -> Result<ObjectId, PimError> {
    let uid = body
        .get("uid")
        .and_then(Value::as_str)
        .filter(|u| !u.is_empty())
        .ok_or(PimError::Invalid("the item has no uid"))?
        .to_owned();
    create_with_uid(store, clock, account, kind, collections, body, uid, false)
}

#[allow(clippy::too_many_arguments)]
fn create_with_uid<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    kind: PimKind,
    collections: &[CollectionId],
    body: Map<String, Value>,
    uid: String,
    notify: bool,
) -> Result<ObjectId, PimError> {
    writable(store, account, kind, collections)?;
    let mut body = clean(body);
    check_body(kind, &body)?;
    body.insert("uid".into(), Value::String(uid.clone()));
    match kind {
        PimKind::Calendar => {
            body.entry("@type")
                .or_insert_with(|| Value::String("Event".into()));
        }
        PimKind::Contacts => {
            body.entry("@type")
                .or_insert_with(|| Value::String("Card".into()));
            body.entry("version")
                .or_insert_with(|| Value::String("1.0".into()));
        }
    }
    let new = NewObject {
        account,
        kind,
        uid,
        index: index(kind, &body),
        body,
        collections: collections.to_vec(),
        notify,
    };
    Ok(store.create_object(&new, clock.now_unix_millis())?)
}

fn live<S: PimStore>(store: &S, id: ObjectId) -> Result<StoredObject, PimError> {
    match store.object(id)? {
        Some(o) if !o.deleted => Ok(o),
        _ => Err(PimError::NotFound),
    }
}

/// Replaces the body the user sees with `edited` and queues the change.
/// Only top-level properties that differ from the server's body are kept in
/// the patch, so an edit that is undone by hand sends nothing.
///
/// # Errors
///
/// Fails when the object is gone or read-only, the body is unusable, or the
/// store fails.
pub fn edit_object<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    id: ObjectId,
    edited: Map<String, Value>,
) -> Result<(), PimError> {
    edit_object_notify(store, clock, id, edited, false)
}

/// As [`edit_object`]; with `notify`, the queued save asks the server to
/// send the update (or, for removed attendees and excluded occurrences, the
/// cancellation) to the attendees. Repeated edits share one queued save,
/// which notifies when any of them asked to.
///
/// # Errors
///
/// As [`edit_object`]; also fails when `notify` is set for a contact.
pub fn edit_object_notify<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    id: ObjectId,
    edited: Map<String, Value>,
    notify: bool,
) -> Result<(), PimError> {
    let object = live(store, id)?;
    check_notify(object.kind, notify)?;
    writable(store, object.account, object.kind, &object.collections)?;
    // An organizer's update sent as mail raises the sequence itself
    // (`itip::next_sequence`); the server's copy must keep it, or the next
    // update would be sent with the same one.
    let raised = edited.get("sequence").and_then(Value::as_u64).filter(|n| {
        *n > object
            .effective()
            .get("sequence")
            .and_then(Value::as_u64)
            .unwrap_or(0)
    });
    let mut edited = clean(edited);
    if let Some(n) = raised {
        edited.insert("sequence".into(), Value::from(n));
    }
    check_body(object.kind, &edited)?;
    // The uid identifies the object; it never changes.
    edited.insert("uid".into(), Value::String(object.uid.clone()));
    let base = object.server.clone().unwrap_or_default();
    let mut properties = diff(&base, &edited);
    // What the server owns is left as the server holds it: `clean` took it
    // out of the edit, which must not read as removing it (card ux-85).
    properties.retain(|k, v| !(v.is_null() && SERVER_OWNED.contains(&k.as_str())));
    let patch = LocalPatch {
        properties,
        collections: object.patch.collections,
    };
    let idx = index(object.kind, &edited);
    store.update_object(id, &patch, &idx, notify, clock.now_unix_millis())?;
    Ok(())
}

/// Moves or copies an object to exactly these collections.
///
/// # Errors
///
/// Fails when the object or a collection is gone or read-only, or the
/// store fails.
pub fn set_collections<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    id: ObjectId,
    collections: &[CollectionId],
) -> Result<(), PimError> {
    let object = live(store, id)?;
    writable(store, object.account, object.kind, collections)?;
    let mut sorted = collections.to_vec();
    sorted.sort();
    sorted.dedup();
    let patch = LocalPatch {
        properties: object.patch.properties.clone(),
        collections: Some(sorted),
    };
    let idx = index(object.kind, &object.effective());
    store.update_object(id, &patch, &idx, false, clock.now_unix_millis())?;
    Ok(())
}

/// Deletes an object and queues its removal from the server.
///
/// # Errors
///
/// Fails when the object is gone or its collection does not allow
/// deleting, or the store fails.
pub fn delete_object<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    id: ObjectId,
) -> Result<(), PimError> {
    delete_object_notify(store, clock, id, false)
}

/// As [`delete_object`]; with `notify`, the queued destroy asks the server
/// to send a cancellation to the attendees.
///
/// # Errors
///
/// As [`delete_object`]; also fails when `notify` is set for a contact.
pub fn delete_object_notify<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    id: ObjectId,
    notify: bool,
) -> Result<(), PimError> {
    let object = live(store, id)?;
    check_notify(object.kind, notify)?;
    let known = store.collections(object.account, object.kind)?;
    if object
        .collections
        .iter()
        .any(|c| known.iter().any(|k| k.id == *c && !k.may_delete))
    {
        return Err(PimError::ReadOnly);
    }
    store.delete_object(id, notify, clock.now_unix_millis())?;
    Ok(())
}

// ---- running queued operations ----------------------------------------------

/// How a queued operation ended, when it did not succeed.
#[derive(Debug)]
pub enum PimOpError {
    Mail(MailError),
    Store(StoreError),
    /// Nothing left to do: the object is gone locally or on the server.
    Gone,
    /// The object was deleted on the server while the change waited; the
    /// local object is removed and the change is recorded as refused
    /// (card ux-87).
    Removed,
    /// The operation cannot be sent as it is.
    Invalid(&'static str),
}

impl From<MailError> for PimOpError {
    fn from(e: MailError) -> Self {
        Self::Mail(e)
    }
}

impl From<StoreError> for PimOpError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

fn remote_collections<S: PimStore>(
    store: &S,
    object: &StoredObject,
    local: &[CollectionId],
) -> Result<Vec<RemoteCollectionId>, PimOpError> {
    let known = store.collections(object.account, object.kind)?;
    let mut out = Vec::new();
    for id in local {
        let c = known
            .iter()
            .find(|c| c.id == *id)
            .ok_or(PimOpError::Invalid(
                "The calendar or address book no longer exists on the server.",
            ))?;
        out.push(c.remote_id.clone());
    }
    Ok(out)
}

/// Sends an object's pending changes: creates it when the server does not
/// have it yet, otherwise updates the patched properties. `retried` is true
/// when an earlier attempt may have reached the server. `notify` asks the
/// server to send scheduling messages, when the backend can.
///
/// # Errors
///
/// Returns the backend's error for the queue to retry, fail or roll back.
pub async fn save<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    id: ObjectId,
    retried: bool,
    notify: bool,
) -> Result<(), PimOpError> {
    let object = match store.object(id)? {
        // A destroy follows; it removes the object whatever this would do.
        Some(o) if !o.deleted => o,
        _ => return Err(PimOpError::Gone),
    };
    let caps = backend
        .pim_capabilities(object.kind)
        .ok_or(MailError::Unsupported("calendars or contacts"))?;
    let notify = notify && caps.server_scheduling;
    let object = upload_attachments(backend, store, object, caps.blobs).await?;
    let collections = match &object.patch.collections {
        Some(local) => Some(remote_collections(store, &object, local)?),
        None => None,
    };
    let mut remote = object.remote_id.clone();
    if remote.is_none() && retried && caps.find_by_uid {
        remote = backend.find_object(object.kind, &object.uid).await?;
        if let Some(found) = &remote {
            // The earlier create reached the server. Write the whole body
            // again as an update, so a lost edit is not lost twice.
            let sent = LocalPatch {
                properties: object.effective(),
                collections: object.patch.collections.clone(),
            };
            return update(
                backend,
                store,
                &object,
                found,
                collections.as_deref(),
                &sent,
                notify,
            )
            .await;
        }
    }
    match &remote {
        None => {
            let collections = match collections {
                Some(c) => c,
                None => remote_collections(store, &object, &object.collections)?,
            };
            let sent = LocalPatch {
                properties: object.effective(),
                collections: object.patch.collections.clone(),
            };
            let created = backend
                .create_object(object.kind, &collections, &sent.properties, notify)
                .await?;
            store.confirm_object_write(id, Some(&created), &sent)?;
            if store.object(id)?.is_none() {
                // The user deleted the event while the create was in
                // flight, before it had a server id to destroy. Remove
                // what the server just made, or the next sync brings it
                // back.
                match backend.destroy_object(object.kind, &created, notify).await {
                    Ok(()) | Err(MailError::NotFound) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            Ok(())
        }
        Some(remote) => {
            if object.patch.is_empty() {
                return Ok(());
            }
            let sent = object.patch.clone();
            update(
                backend,
                store,
                &object,
                remote,
                collections.as_deref(),
                &sent,
                notify,
            )
            .await
        }
    }
}

/// Uploads the files an object's patch still waits for (card p4-22) and
/// writes their blob ids into the stored patch, so the write below and its
/// confirmation carry them. A file whose stored row is gone loses its
/// link. Each attempt uploads again: an unreferenced blob expires on the
/// server.
async fn upload_attachments<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    object: StoredObject,
    blobs: bool,
) -> Result<StoredObject, PimOpError> {
    let pending = super::attach::placeholders(&object.patch.properties);
    if pending.is_empty() {
        return Ok(object);
    }
    if !blobs {
        return Err(MailError::Unsupported("attachments on events").into());
    }
    let mut properties = object.patch.properties.clone();
    for local in pending {
        match store.pim_blob(local)? {
            Some(blob) => {
                let remote = backend
                    .upload_blob(object.kind, &blob.content_type, blob.data)
                    .await?;
                super::attach::resolve(&mut properties, local, Some(&remote));
                store.set_pim_blob_remote(local, &remote)?;
            }
            None => super::attach::resolve(&mut properties, local, None),
        }
    }
    let patch = LocalPatch {
        properties,
        collections: object.patch.collections.clone(),
    };
    let body = super::apply_patch(object.server.as_ref(), &patch.properties);
    // Queues a save that will find nothing left to send.
    store.update_object(object.id, &patch, &index(object.kind, &body), false, 0)?;
    store.object(object.id)?.ok_or(PimOpError::Gone)
}

async fn update<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    object: &StoredObject,
    remote: &RemoteObjectId,
    collections: Option<&[RemoteCollectionId]>,
    sent: &LocalPatch,
    notify: bool,
) -> Result<(), PimOpError> {
    match backend
        .update_object(object.kind, remote, collections, &sent.properties, notify)
        .await
    {
        Ok(()) => {
            let moved = backend.moved_id(object.kind, remote);
            store.confirm_object_write(object.id, Some(moved.as_ref().unwrap_or(remote)), sent)?;
            Ok(())
        }
        Err(MailError::NotFound) => {
            // Deleted on the server meanwhile: the server wins.
            store.remove_object(object.id)?;
            Err(PimOpError::Removed)
        }
        Err(e) => Err(e.into()),
    }
}

/// Makes a refused answer again on the server's current copy (card ux-87,
/// decision 1): reads it, sets only the participant's status and writes
/// the participants. On success the store takes that copy and drops any
/// other local change made with the answer.
///
/// # Errors
///
/// Returns the backend's error for the queue to fail and roll back.
async fn retry_answer<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    id: ObjectId,
    key: &str,
    status: &ParticipationStatus,
    notify: bool,
) -> Result<(), PimOpError> {
    let object = match store.object(id)? {
        Some(o) if !o.deleted => o,
        _ => return Err(PimOpError::Gone),
    };
    let Some(remote) = object.remote_id.clone() else {
        return Err(PimOpError::Invalid("The event is not on the server yet."));
    };
    let kind = object.kind;
    let notify = notify
        && backend
            .pim_capabilities(kind)
            .is_some_and(|c| c.server_scheduling);
    let Some(fresh) = backend
        .get_objects(kind, std::slice::from_ref(&remote))
        .await?
        .into_iter()
        .next()
    else {
        store.remove_object(id)?;
        return Err(PimOpError::Removed);
    };
    let Some(answered) = super::edit::with_participation(&fresh.body, key, status) else {
        // The user is no longer invited in the server's copy.
        return Err(MailError::Rejected(super::refused::CONFLICT.into()).into());
    };
    let patch = diff(&fresh.body, &answered);
    match backend
        .update_object(kind, &remote, None, &patch, notify)
        .await
    {
        Ok(()) => {
            let remote_id = backend.moved_id(kind, &remote).unwrap_or(remote);
            let idx = index(kind, &answered);
            store.write_server_objects(
                object.account,
                kind,
                &[ServerWrite {
                    local: Some(id),
                    remote_id,
                    uid: object.uid.clone(),
                    body: answered,
                    collections: fresh.collections,
                    index: idx.clone(),
                }],
            )?;
            store.discard_local_changes(id, &idx)?;
            Ok(())
        }
        Err(MailError::NotFound) => {
            store.remove_object(id)?;
            Err(PimOpError::Removed)
        }
        Err(e) => Err(e.into()),
    }
}

/// Sends a collection's pending colour.
///
/// # Errors
///
/// Returns the backend's error for the queue to retry, fail or roll back.
pub async fn save_collection<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    id: CollectionId,
) -> Result<(), PimOpError> {
    let collection = store.collection(id)?.ok_or(PimOpError::Gone)?;
    if let Some(color) = collection.pending_color.clone() {
        match backend
            .set_collection_color(collection.kind, &collection.remote_id, &color)
            .await
        {
            Ok(()) => store.confirm_collection_color(id, &color)?,
            // The calendar is gone; the next sync removes it.
            Err(MailError::NotFound) => return Err(PimOpError::Gone),
            Err(e) => return Err(e.into()),
        }
    }
    // Share changes (cards p4-16, p4-17): each is a patch of one entry, so
    // repeating one after a lost answer sets the same value.
    for (principal, rights) in &collection.pending_shares {
        match backend
            .set_collection_share(
                collection.kind,
                &collection.remote_id,
                principal,
                rights.as_ref(),
            )
            .await
        {
            Ok(()) => store.confirm_collection_share(id, principal, rights.as_ref())?,
            Err(MailError::NotFound) => return Err(PimOpError::Gone),
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

/// Creates a calendar or address book the user asked for, then sends its
/// colour (card ux-80). A colour the server refuses is dropped, as for a
/// colour change; one that could not be sent is queued again.
///
/// # Errors
///
/// Returns the backend's error for the queue to retry or fail.
async fn make_collection<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    collection: CollectionId,
    kind: PimKind,
    name: &str,
    key: &str,
    now: i64,
) -> Result<(), PimOpError> {
    let Some(row) = store.collection(collection)? else {
        return Err(PimOpError::Gone);
    };
    if !row.is_new() {
        return Ok(());
    }
    let remote = backend.create_collection_keyed(kind, name, key).await?;
    let id = store.confirm_new_collection(collection, &remote)?;
    if let Some(color) = row.pending_color {
        match backend.set_collection_color(kind, &remote, &color).await {
            Ok(()) => store.confirm_collection_color(id, &color)?,
            Err(e) if e.is_transient() || e == MailError::Authentication => {
                store.set_collection_color(id, &color, now)?;
            }
            Err(_) => store.discard_collection_color(id)?,
        }
    }
    Ok(())
}

/// Why the server refused to create a calendar or address book, in a few
/// words for "Couldn't create <name>: <reason>." (card ux-80).
#[must_use]
pub fn describe_create(e: &MailError) -> String {
    match e {
        MailError::Rejected(kind) => match kind.as_str() {
            "forbidden" => "the server does not allow it".into(),
            "overQuota" => "the account is full".into(),
            _ => "the server refused it".into(),
        },
        MailError::Unsupported(_) => "the server does not create them".into(),
        MailError::Protocol(_) | MailError::InvalidReference(_) => {
            "the server gave an answer NoMailer could not use".into()
        }
        _ => "the server refused it".into(),
    }
}

/// Removes an object from the server and then from the store. `notify`
/// asks the server to send cancellations, when the backend can.
///
/// # Errors
///
/// Returns the backend's error for the queue to retry, fail or roll back.
pub async fn destroy<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    object: ObjectId,
    kind: PimKind,
    remote: &RemoteObjectId,
    notify: bool,
) -> Result<(), PimOpError> {
    let notify = notify
        && backend
            .pim_capabilities(kind)
            .is_some_and(|c| c.server_scheduling);
    match backend.destroy_object(kind, remote, notify).await {
        Ok(()) | Err(MailError::NotFound) => {
            store.remove_object(object)?;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

/// Runs the account's due calendar and contact operations, oldest first,
/// with the mail queue's backoff. Stops at the first transient failure, as
/// the mail queue does; a refusal fails the operation and rolls it back.
///
/// # Errors
///
/// Fails only if the store fails; operation failures are recorded on the
/// operations.
pub async fn run_due<B: PimBackend, S: Store + PimStore, C: Clock>(
    backend: &mut B,
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<RunReport, StoreError> {
    let mut report = RunReport::default();
    let due: Vec<Operation> = store
        .due_operations(clock.now_unix_millis())?
        .into_iter()
        .filter(|o| o.account == account && o.kind.is_pim())
        .collect();
    let mut stopped: Option<String> = None;
    for op in due {
        if let Some(error) = &stopped {
            store.defer_operation(op.id, clock.now_unix_millis() + backoff_millis(1), error)?;
            continue;
        }
        if !store.begin_attempt(op.id)? {
            continue;
        }
        let attempts = op.attempts + 1;
        let (result, object, pending) = match &op.kind {
            OperationKind::SaveCollection(id) => {
                let before = refused::pending_collection(store, *id)?;
                let result = save_collection(backend, store, *id).await;
                // What is still pending after a failure is what was not
                // made; the rest was (card ux-87).
                let left = match &result {
                    Ok(()) => Vec::new(),
                    Err(_) => refused::pending_collection(store, *id)?,
                };
                let refusal = match &result {
                    Err(PimOpError::Mail(e))
                        if *e != MailError::Authentication && !e.is_transient() =>
                    {
                        Some(RefusalReason::of_mail(e))
                    }
                    Err(PimOpError::Invalid(_)) => Some(RefusalReason::Other),
                    _ => None,
                };
                if refusal.is_some() || result.is_ok() {
                    for p in &before {
                        if !left.iter().any(|l| l.action() == p.action()) {
                            refused::made(store, p)?;
                        }
                    }
                }
                if let Some(reason) = refusal {
                    for p in &left {
                        refused::record(store, p, reason, clock.now_unix_millis())?;
                    }
                }
                // A refusal drops the colour; the server's colour wins.
                match &result {
                    Err(PimOpError::Mail(e))
                        if *e != MailError::Authentication && !e.is_transient() =>
                    {
                        store.discard_collection_color(*id)?;
                        store.discard_collection_shares(*id)?;
                    }
                    Err(PimOpError::Invalid(_)) => {
                        store.discard_collection_color(*id)?;
                        store.discard_collection_shares(*id)?;
                    }
                    Err(PimOpError::Gone) => store.discard_collection_shares(*id)?,
                    _ => {}
                }
                match result {
                    Ok(()) | Err(PimOpError::Gone | PimOpError::Removed) => {
                        store.finish_operation(op.id)?;
                        report.done += 1;
                    }
                    Err(PimOpError::Store(e)) => return Err(e),
                    Err(PimOpError::Mail(e))
                        if e == MailError::Authentication || e.is_transient() =>
                    {
                        let text = crate::queue::describe(&e);
                        store.defer_operation(
                            op.id,
                            clock.now_unix_millis() + backoff_millis(attempts),
                            &text,
                        )?;
                        report.deferred += 1;
                        stopped = Some(text);
                    }
                    Err(PimOpError::Mail(e)) => {
                        store.fail_operation(op.id, &describe(&e))?;
                        report.failed += 1;
                        report.rolled_back += 1;
                    }
                    Err(PimOpError::Invalid(why)) => {
                        store.fail_operation(op.id, why)?;
                        report.failed += 1;
                        report.rolled_back += 1;
                    }
                }
                continue;
            }
            OperationKind::CreateCollection {
                collection,
                kind,
                name,
                key,
                ..
            } => {
                let result = make_collection(
                    backend,
                    store,
                    *collection,
                    *kind,
                    name,
                    key,
                    clock.now_unix_millis(),
                )
                .await;
                match result {
                    Ok(()) | Err(PimOpError::Gone | PimOpError::Removed) => {
                        store.finish_operation(op.id)?;
                        report.done += 1;
                    }
                    Err(PimOpError::Store(e)) => return Err(e),
                    Err(PimOpError::Mail(e))
                        if e == MailError::Authentication || e.is_transient() =>
                    {
                        // Waits for the network: "Waiting to create …".
                        let text = crate::queue::describe(&e);
                        store.defer_operation(
                            op.id,
                            clock.now_unix_millis() + backoff_millis(attempts),
                            &text,
                        )?;
                        report.deferred += 1;
                        stopped = Some(text);
                    }
                    Err(PimOpError::Mail(e)) => {
                        // The placeholder goes; the failed operation stays
                        // for the red line and Try again.
                        store.remove_new_collection(*collection)?;
                        store.fail_operation(op.id, &describe_create(&e))?;
                        report.failed += 1;
                        report.rolled_back += 1;
                    }
                    Err(PimOpError::Invalid(why)) => {
                        store.remove_new_collection(*collection)?;
                        store.fail_operation(op.id, why)?;
                        report.failed += 1;
                        report.rolled_back += 1;
                    }
                }
                continue;
            }
            OperationKind::SaveObject { object, notify } => {
                let pending = refused::pending_object(store, *object, false)?;
                let mut result = save(backend, store, *object, op.attempts > 0, *notify).await;
                // An answer refused because the server's copy changed is
                // made once more on that copy (card ux-87, decision 1).
                if let (
                    Err(e),
                    Some(Pending {
                        answer: Some((key, status)),
                        ..
                    }),
                ) = (&result, &pending)
                    && matches!(e, PimOpError::Mail(_))
                    && RefusalReason::of(e) == RefusalReason::Changed
                {
                    result = retry_answer(backend, store, *object, key, status, *notify).await;
                }
                (result, *object, pending)
            }
            OperationKind::DestroyObject {
                object,
                kind,
                remote,
                notify,
            } => {
                let pending = refused::pending_object(store, *object, true)?;
                (
                    destroy(backend, store, *object, *kind, remote, *notify).await,
                    *object,
                    pending,
                )
            }
            // Not a calendar or contact operation; filtered out above.
            _ => continue,
        };
        let record = |reason: RefusalReason| -> Result<(), StoreError> {
            if let Some(p) = &pending {
                refused::record(store, p, reason, clock.now_unix_millis())?;
            }
            Ok(())
        };
        match result {
            Ok(()) => {
                store.finish_operation(op.id)?;
                if let Some(p) = &pending {
                    refused::made(store, p)?;
                }
                report.done += 1;
            }
            Err(PimOpError::Gone) => {
                store.finish_operation(op.id)?;
                report.done += 1;
            }
            Err(PimOpError::Removed) => {
                // Deleted on the server meanwhile: nothing to roll back. An
                // edit or an answer was not made; a Decline wanted the
                // meeting gone, and it is (card ux-87).
                store.finish_operation(op.id)?;
                if !pending
                    .as_ref()
                    .is_some_and(|p| p.action() == refused::RefusedAction::Decline)
                {
                    record(RefusalReason::Gone)?;
                }
                report.done += 1;
            }
            Err(PimOpError::Store(e)) => {
                let _ = store.defer_operation(
                    op.id,
                    clock.now_unix_millis() + backoff_millis(attempts),
                    "The local store failed.",
                );
                return Err(e);
            }
            Err(PimOpError::Mail(e)) if e == MailError::Authentication || e.is_transient() => {
                // Waits for the network or for working credentials rather
                // than undoing what the user did.
                let text = crate::queue::describe(&e);
                store.defer_operation(
                    op.id,
                    clock.now_unix_millis() + backoff_millis(attempts),
                    &text,
                )?;
                report.deferred += 1;
                stopped = Some(text);
            }
            Err(PimOpError::Mail(e)) => {
                store.fail_operation(op.id, &describe(&e))?;
                record(RefusalReason::of_mail(&e))?;
                roll_back(store, object)?;
                report.failed += 1;
                report.rolled_back += 1;
            }
            Err(PimOpError::Invalid(why)) => {
                store.fail_operation(op.id, why)?;
                record(RefusalReason::Other)?;
                roll_back(store, object)?;
                report.failed += 1;
                report.rolled_back += 1;
            }
        }
    }
    Ok(report)
}

/// Undoes the local effect of a refused save or destroy: the server's
/// version wins.
///
/// # Errors
///
/// Fails if the store fails.
pub fn roll_back<S: PimStore>(store: &S, id: ObjectId) -> Result<(), StoreError> {
    let Some(object) = store.object(id)? else {
        return Ok(());
    };
    let body = object.server.clone().unwrap_or_default();
    store.discard_local_changes(id, &index(object.kind, &body))
}

/// User-facing text for a refused change to an event or card. Never quotes
/// the server.
#[must_use]
pub fn describe(e: &MailError) -> String {
    match e {
        MailError::Rejected(kind) => match kind.as_str() {
            "forbidden" => "The server does not allow this change.".into(),
            "invalidProperties" | "invalidPatch" => {
                "The server did not accept this event or contact.".into()
            }
            "overQuota" => "The account is full.".into(),
            "noRoom" => "The server has no room for this change.".into(),
            "tooLarge" => "The event or contact is larger than the server accepts.".into(),
            _ => "The server refused the change.".into(),
        },
        other => crate::queue::describe_change(other),
    }
}
