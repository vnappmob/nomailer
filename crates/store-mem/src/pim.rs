//! Calendars and contacts in memory, for the web shell.
//!
//! Follows the SQLite store (`crates/store-sqlite/src/pim.rs`): an object
//! keeps the server's body and the user's local patch apart, memberships
//! follow the server unless the user changed them, and saves coalesce.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use nomailer_core::backend::pim::{PimKind, RemoteCollection, RemoteCollectionId, RemoteObjectId};
use nomailer_core::model::{AccountId, OperationKind, OperationState};
use nomailer_core::pim::refused::{RefusedChange, RefusedId};
use nomailer_core::pim::reminders::{ReminderKey, ReminderState};
use nomailer_core::pim::store::{BlobPurpose, NewObject, PimBlob, ServerWrite};
use nomailer_core::pim::{
    Collection, CollectionId, LocalPatch, NEW_COLLECTION, ObjectId, ObjectIndex, PimStore,
    StoredObject, apply_patch, diff,
};
use nomailer_core::share::Rights;
use nomailer_core::shell::persistence::StoreError;
use serde_json::{Map, Value};

use crate::{MemStore, State};

struct ObjectRow {
    account: AccountId,
    kind: PimKind,
    remote_id: Option<RemoteObjectId>,
    uid: String,
    server: Option<Map<String, Value>>,
    /// Server ids of the collections the server has the object in.
    server_collections: Vec<RemoteCollectionId>,
    patch: LocalPatch,
    deleted: bool,
    index: ObjectIndex,
    members: BTreeSet<CollectionId>,
    /// Held by a rebuild for a collection of this name, with `notify`
    /// (card ux-41, D51).
    held: Option<(String, bool)>,
}

impl ObjectRow {
    fn stored(&self, id: ObjectId) -> StoredObject {
        StoredObject {
            id,
            account: self.account,
            kind: self.kind,
            remote_id: self.remote_id.clone(),
            uid: self.uid.clone(),
            server: self.server.clone(),
            patch: self.patch.clone(),
            deleted: self.deleted,
            collections: self.members.iter().copied().collect(),
        }
    }
}

/// Calendar and contact data of every account.
#[derive(Default)]
pub(crate) struct PimData {
    states: HashMap<(AccountId, PimKind), String>,
    collections: BTreeMap<CollectionId, Collection>,
    objects: BTreeMap<ObjectId, ObjectRow>,
    reminders: HashMap<ReminderKey, ReminderState>,
    /// Photos and event attachments (card p4-22), by row id.
    blobs: BTreeMap<i64, PimBlob>,
    /// Refused changes (card ux-87), by id.
    refused: BTreeMap<RefusedId, RefusedChange>,
}

impl PimData {
    /// The rebuild's part of calendars and contacts (card ux-41, D51):
    /// `held` objects wait for a collection of the new server; everything
    /// else of the account goes, except files waiting for upload.
    pub(crate) fn rebuild(&mut self, account: AccountId, held: &[(ObjectId, bool)]) {
        for (id, notify) in held {
            let name = self.objects.get(id).and_then(|o| {
                o.members
                    .iter()
                    .filter_map(|c| self.collections.get(c))
                    .min_by_key(|c| c.id)
                    .map(|c| c.name.clone())
            });
            if let Some(o) = self.objects.get_mut(id)
                && o.account == account
                && o.remote_id.is_none()
            {
                o.held = Some((name.unwrap_or_default(), *notify));
                o.patch.collections = None;
                o.members.clear();
            }
        }
        self.objects
            .retain(|_, o| o.account != account || o.held.is_some());
        self.collections.retain(|_, c| c.account != account);
        self.states.retain(|(a, _), _| *a != account);
        self.blobs
            .retain(|_, b| b.account != account || b.blob_id.is_none());
        let objects = &self.objects;
        self.reminders
            .retain(|k, _| objects.contains_key(&k.object));
    }

    pub(crate) fn clear_account(&mut self, account: AccountId) {
        self.refused.retain(|_, r| r.account != account);
        self.blobs.retain(|_, b| b.account != account);
        self.states.retain(|(a, _), _| *a != account);
        self.collections.retain(|_, c| c.account != account);
        self.objects.retain(|_, o| o.account != account);
        let objects = &self.objects;
        self.reminders
            .retain(|k, _| objects.contains_key(&k.object));
    }

    fn local_collection(
        &self,
        account: AccountId,
        kind: PimKind,
        remote: &RemoteCollectionId,
    ) -> Option<CollectionId> {
        self.collections
            .values()
            .find(|c| c.account == account && c.kind == kind && &c.remote_id == remote)
            .map(|c| c.id)
    }

    fn remove_object(
        &mut self,
        id: ObjectId,
        ops: &mut BTreeMap<nomailer_core::model::OperationId, nomailer_core::model::Operation>,
    ) {
        drop_waiting_saves(ops, id);
        self.objects.remove(&id);
        self.reminders.retain(|k, _| k.object != id);
    }
}

fn drop_waiting_saves(
    ops: &mut BTreeMap<nomailer_core::model::OperationId, nomailer_core::model::Operation>,
    object: ObjectId,
) {
    ops.retain(|_, o| {
        !(matches!(&o.kind, OperationKind::SaveObject { object: x, .. } if *x == object)
            && o.state != OperationState::InFlight)
    });
}

fn enqueue_save(s: &mut State, account: AccountId, object: ObjectId, notify: bool, now: i64) {
    let mut waiting = false;
    for o in s.operations.values_mut() {
        if o.state != OperationState::Pending {
            continue;
        }
        if let OperationKind::SaveObject {
            object: x,
            notify: n,
        } = &mut o.kind
            && *x == object
        {
            waiting = true;
            // A save already waiting takes the mark; it sends every edit.
            *n |= notify;
        }
    }
    if !waiting {
        s.push_operation(account, OperationKind::SaveObject { object, notify }, now);
    }
}

fn by_title(a: &(&ObjectId, &ObjectRow), b: &(&ObjectId, &ObjectRow)) -> std::cmp::Ordering {
    a.1.index
        .title
        .to_lowercase()
        .cmp(&b.1.index.title.to_lowercase())
        .then(a.0.cmp(b.0))
}

impl PimStore for MemStore {
    fn add_pim_blob(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
        blob_id: Option<&str>,
        content_type: &str,
        data: &[u8],
        _now: i64,
    ) -> Result<i64, StoreError> {
        self.with(|s| {
            if let Some(remote) = blob_id {
                s.pim
                    .blobs
                    .retain(|_, b| !(b.account == account && b.blob_id.as_deref() == Some(remote)));
            }
            let id = s.next_id();
            s.pim.blobs.insert(
                id,
                PimBlob {
                    id,
                    account,
                    blob_id: blob_id.map(str::to_owned),
                    purpose,
                    content_type: content_type.to_owned(),
                    data: data.to_vec(),
                },
            );
            id
        })
    }

    fn pim_blob(&self, id: i64) -> Result<Option<PimBlob>, StoreError> {
        self.with(|s| s.pim.blobs.get(&id).cloned())
    }

    fn pim_blob_by_remote(
        &self,
        account: AccountId,
        blob_id: &str,
    ) -> Result<Option<PimBlob>, StoreError> {
        self.with(|s| {
            s.pim
                .blobs
                .values()
                .find(|b| b.account == account && b.blob_id.as_deref() == Some(blob_id))
                .cloned()
        })
    }

    fn set_pim_blob_remote(&self, id: i64, blob_id: &str) -> Result<(), StoreError> {
        self.with(|s| {
            let Some(account) = s.pim.blobs.get(&id).map(|b| b.account) else {
                return;
            };
            s.pim.blobs.retain(|k, b| {
                *k == id || !(b.account == account && b.blob_id.as_deref() == Some(blob_id))
            });
            if let Some(b) = s.pim.blobs.get_mut(&id) {
                b.blob_id = Some(blob_id.to_owned());
            }
        })
    }

    fn pim_blob_remote_ids(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
    ) -> Result<Vec<String>, StoreError> {
        self.with(|s| {
            let mut ids: Vec<String> = s
                .pim
                .blobs
                .values()
                .filter(|b| b.account == account && b.purpose == purpose)
                .filter_map(|b| b.blob_id.clone())
                .collect();
            ids.sort();
            ids
        })
    }

    fn remove_pim_blobs(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
        blob_ids: &[String],
    ) -> Result<(), StoreError> {
        self.with(|s| {
            s.pim.blobs.retain(|_, b| {
                !(b.account == account
                    && b.purpose == purpose
                    && b.blob_id.as_ref().is_some_and(|id| blob_ids.contains(id)))
            });
        })
    }

    fn remove_pim_blob(&self, id: i64) -> Result<(), StoreError> {
        self.with(|s| {
            s.pim.blobs.remove(&id);
        })
    }

    fn pim_object_state(
        &self,
        account: AccountId,
        kind: PimKind,
    ) -> Result<Option<String>, StoreError> {
        self.with(|s| s.pim.states.get(&(account, kind)).cloned())
    }

    fn set_pim_object_state(
        &self,
        account: AccountId,
        kind: PimKind,
        state: Option<&str>,
    ) -> Result<(), StoreError> {
        self.with(|s| match state {
            Some(v) => {
                s.pim.states.insert((account, kind), v.to_owned());
            }
            None => {
                s.pim.states.remove(&(account, kind));
            }
        })
    }

    fn replace_collections(
        &self,
        account: AccountId,
        kind: PimKind,
        collections: &[RemoteCollection],
    ) -> Result<(), StoreError> {
        self.with(|s| {
            for c in collections {
                if let Some(id) = s.pim.local_collection(account, kind, &c.id) {
                    if let Some(row) = s.pim.collections.get_mut(&id) {
                        row.name.clone_from(&c.name);
                        row.color.clone_from(&c.color);
                        row.sort_order = c.sort_order;
                        row.is_default = c.is_default;
                        row.is_visible = c.is_visible;
                        row.may_write = c.may_write;
                        row.may_delete = c.may_delete;
                        row.may_share = c.may_share;
                        row.share_with.clone_from(&c.share_with);
                    }
                } else {
                    let id = CollectionId(s.next_id());
                    s.pim.collections.insert(
                        id,
                        Collection {
                            id,
                            account,
                            kind,
                            remote_id: c.id.clone(),
                            name: c.name.clone(),
                            color: c.color.clone(),
                            pending_color: None,
                            sort_order: c.sort_order,
                            is_default: c.is_default,
                            is_visible: c.is_visible,
                            may_write: c.may_write,
                            may_delete: c.may_delete,
                            may_share: c.may_share,
                            share_with: c.share_with.clone(),
                            pending_shares: BTreeMap::new(),
                        },
                    );
                }
            }
            let keep: BTreeSet<&RemoteCollectionId> = collections.iter().map(|c| &c.id).collect();
            let gone: Vec<CollectionId> = s
                .pim
                .collections
                .values()
                .filter(|c| {
                    c.account == account
                        && c.kind == kind
                        && !c.is_new()
                        && !keep.contains(&c.remote_id)
                })
                .map(|c| c.id)
                .collect();
            for id in gone {
                s.pim.collections.remove(&id);
                for o in s.pim.objects.values_mut() {
                    o.members.remove(&id);
                }
            }
        })
    }

    fn collections(
        &self,
        account: AccountId,
        kind: PimKind,
    ) -> Result<Vec<Collection>, StoreError> {
        self.with(|s| {
            let mut list: Vec<Collection> = s
                .pim
                .collections
                .values()
                .filter(|c| c.account == account && c.kind == kind)
                .cloned()
                .collect();
            list.sort_by(|a, b| (a.sort_order, &a.name, a.id).cmp(&(b.sort_order, &b.name, b.id)));
            list
        })
    }

    fn collection(&self, id: CollectionId) -> Result<Option<Collection>, StoreError> {
        self.with(|s| s.pim.collections.get(&id).cloned())
    }

    fn set_collection_color(
        &self,
        id: CollectionId,
        color: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            let Some(c) = s.pim.collections.get_mut(&id) else {
                return Err(StoreError("the collection no longer exists".into()));
            };
            c.pending_color = Some(color.to_owned());
            let account = c.account;
            let waiting = s.operations.values().any(|o| {
                matches!(&o.kind, OperationKind::SaveCollection(x) if *x == id)
                    && o.state == OperationState::Pending
            });
            if !waiting {
                s.push_operation(account, OperationKind::SaveCollection(id), now);
            }
            Ok(())
        })?
    }

    fn add_new_collection(
        &self,
        account: AccountId,
        kind: PimKind,
        name: &str,
        color: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<CollectionId, StoreError> {
        self.with(|s| {
            let sort_order = s
                .pim
                .collections
                .values()
                .filter(|c| c.account == account && c.kind == kind)
                .map(|c| c.sort_order)
                .max()
                .map_or(0, |m| m.saturating_add(1));
            let id = CollectionId(s.next_id());
            s.pim.collections.insert(
                id,
                Collection {
                    id,
                    account,
                    kind,
                    remote_id: RemoteCollectionId(format!("{NEW_COLLECTION}{key}")),
                    name: name.to_owned(),
                    color: None,
                    pending_color: color.map(str::to_owned),
                    sort_order,
                    is_default: false,
                    is_visible: true,
                    may_write: true,
                    may_delete: false,
                    may_share: false,
                    share_with: None,
                    pending_shares: BTreeMap::new(),
                },
            );
            s.push_operation(
                account,
                OperationKind::CreateCollection {
                    collection: id,
                    kind,
                    name: name.to_owned(),
                    color: color.map(str::to_owned),
                    key: key.to_owned(),
                },
                now,
            );
            id
        })
    }

    fn confirm_new_collection(
        &self,
        id: CollectionId,
        remote: &RemoteCollectionId,
    ) -> Result<CollectionId, StoreError> {
        self.with(|s| {
            let Some(row) = s.pim.collections.get(&id).cloned() else {
                return Err(StoreError("the collection no longer exists".into()));
            };
            if !row.is_new() {
                return Ok(id);
            }
            if let Some(synced) = s.pim.local_collection(row.account, row.kind, remote) {
                s.pim.collections.remove(&id);
                for o in s.pim.objects.values_mut() {
                    if o.members.remove(&id) {
                        o.members.insert(synced);
                    }
                }
                if let (Some(c), Some(color)) =
                    (s.pim.collections.get_mut(&synced), row.pending_color)
                {
                    c.pending_color = Some(color);
                }
                return Ok(synced);
            }
            if let Some(c) = s.pim.collections.get_mut(&id) {
                c.remote_id = remote.clone();
            }
            Ok(id)
        })?
    }

    fn remove_new_collection(&self, id: CollectionId) -> Result<(), StoreError> {
        self.with(|s| {
            if s.pim.collections.get(&id).is_some_and(Collection::is_new) {
                s.pim.collections.remove(&id);
                for o in s.pim.objects.values_mut() {
                    o.members.remove(&id);
                }
            }
        })
    }

    fn reminder_states(
        &self,
        account: AccountId,
    ) -> Result<HashMap<ReminderKey, ReminderState>, StoreError> {
        self.with(|s| {
            s.pim
                .reminders
                .iter()
                .filter(|(k, _)| {
                    s.pim
                        .objects
                        .get(&k.object)
                        .is_some_and(|o| o.account == account)
                })
                .map(|(k, v)| (k.clone(), *v))
                .collect()
        })
    }

    fn set_reminder_state(
        &self,
        key: &ReminderKey,
        state: &ReminderState,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            s.pim.reminders.insert(key.clone(), *state);
        })
    }

    fn confirm_collection_color(&self, id: CollectionId, sent: &str) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(c) = s.pim.collections.get_mut(&id) {
                c.color = Some(sent.to_owned());
                if c.pending_color.as_deref() == Some(sent) {
                    c.pending_color = None;
                }
            }
        })
    }

    fn queue_collection_share(
        &self,
        id: CollectionId,
        principal: &str,
        rights: Option<&Rights>,
        now: i64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            let Some(c) = s.pim.collections.get_mut(&id) else {
                return Err(StoreError("the collection no longer exists".into()));
            };
            c.pending_shares
                .insert(principal.to_owned(), rights.cloned());
            let account = c.account;
            let waiting = s.operations.values().any(|o| {
                matches!(&o.kind, OperationKind::SaveCollection(x) if *x == id)
                    && o.state == OperationState::Pending
            });
            if !waiting {
                s.push_operation(account, OperationKind::SaveCollection(id), now);
            }
            Ok(())
        })?
    }

    fn confirm_collection_share(
        &self,
        id: CollectionId,
        principal: &str,
        sent: Option<&Rights>,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(c) = s.pim.collections.get_mut(&id) {
                let shares = c.share_with.get_or_insert_with(BTreeMap::new);
                match sent {
                    Some(r) => {
                        shares.insert(principal.to_owned(), r.clone());
                    }
                    None => {
                        shares.remove(principal);
                    }
                }
                if c.pending_shares.get(principal).map(Option::as_ref) == Some(sent) {
                    c.pending_shares.remove(principal);
                }
            }
        })
    }

    fn discard_collection_shares(&self, id: CollectionId) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(c) = s.pim.collections.get_mut(&id) {
                c.pending_shares.clear();
            }
        })
    }

    fn discard_collection_color(&self, id: CollectionId) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(c) = s.pim.collections.get_mut(&id) {
                c.pending_color = None;
            }
        })
    }

    fn objects_for_sync(
        &self,
        account: AccountId,
        kind: PimKind,
        remote_ids: &[RemoteObjectId],
        uids: &[String],
    ) -> Result<Vec<StoredObject>, StoreError> {
        self.with(|s| {
            let mut out = Vec::new();
            for (id, o) in &s.pim.objects {
                if o.account != account || o.kind != kind {
                    continue;
                }
                let by_remote = o.remote_id.as_ref().is_some_and(|r| remote_ids.contains(r));
                let by_uid = o.remote_id.is_none() && uids.contains(&o.uid);
                if by_remote || by_uid {
                    out.push(o.stored(*id));
                }
            }
            out
        })
    }

    fn write_server_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        writes: &[ServerWrite],
    ) -> Result<(), StoreError> {
        self.with(|s| {
            for w in writes {
                let existing = w.local.or_else(|| {
                    s.pim
                        .objects
                        .iter()
                        .find(|(_, o)| {
                            o.account == account
                                && o.kind == kind
                                && o.remote_id.as_ref() == Some(&w.remote_id)
                        })
                        .map(|(id, _)| *id)
                });
                let id = match existing.filter(|id| s.pim.objects.contains_key(id)) {
                    Some(id) => id,
                    None => {
                        let id = ObjectId(s.next_id());
                        s.pim.objects.insert(
                            id,
                            ObjectRow {
                                account,
                                kind,
                                remote_id: None,
                                uid: String::new(),
                                server: None,
                                server_collections: Vec::new(),
                                patch: LocalPatch::default(),
                                deleted: false,
                                index: ObjectIndex::default(),
                                members: BTreeSet::new(),
                                held: None,
                            },
                        );
                        id
                    }
                };
                let local: BTreeSet<CollectionId> = w
                    .collections
                    .iter()
                    .filter_map(|c| s.pim.local_collection(account, kind, c))
                    .collect();
                if let Some(o) = s.pim.objects.get_mut(&id) {
                    o.remote_id = Some(w.remote_id.clone());
                    o.uid.clone_from(&w.uid);
                    o.server = Some(w.body.clone());
                    o.server_collections.clone_from(&w.collections);
                    o.index = w.index.clone();
                    // Memberships follow the server unless the user changed them.
                    if o.patch.collections.is_none() {
                        o.members = local;
                    }
                }
            }
        })
    }

    fn remove_server_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> Result<(), StoreError> {
        self.with(|s| {
            let gone: Vec<ObjectId> = s
                .pim
                .objects
                .iter()
                .filter(|(_, o)| {
                    o.account == account
                        && o.kind == kind
                        && o.remote_id.as_ref().is_some_and(|r| ids.contains(r))
                })
                .map(|(id, _)| *id)
                .collect();
            for id in gone {
                s.pim.remove_object(id, &mut s.operations);
            }
        })
    }

    fn remote_object_ids(
        &self,
        account: AccountId,
        kind: PimKind,
    ) -> Result<Vec<RemoteObjectId>, StoreError> {
        self.with(|s| {
            s.pim
                .objects
                .values()
                .filter(|o| o.account == account && o.kind == kind)
                .filter_map(|o| o.remote_id.clone())
                .collect()
        })
    }

    fn object(&self, id: ObjectId) -> Result<Option<StoredObject>, StoreError> {
        self.with(|s| s.pim.objects.get(&id).map(|o| o.stored(id)))
    }

    fn objects(
        &self,
        account: AccountId,
        kind: PimKind,
        collection: Option<CollectionId>,
    ) -> Result<Vec<StoredObject>, StoreError> {
        self.with(|s| {
            let mut list: Vec<(&ObjectId, &ObjectRow)> = s
                .pim
                .objects
                .iter()
                .filter(|(_, o)| {
                    o.account == account
                        && o.kind == kind
                        && !o.deleted
                        && collection.is_none_or(|c| o.members.contains(&c))
                })
                .collect();
            list.sort_by(by_title);
            list.into_iter().map(|(id, o)| o.stored(*id)).collect()
        })
    }

    fn events_in_range(
        &self,
        account: AccountId,
        from: i64,
        until: i64,
    ) -> Result<Vec<StoredObject>, StoreError> {
        self.with(|s| {
            let mut list: Vec<(&ObjectId, &ObjectRow)> = s
                .pim
                .objects
                .iter()
                .filter(|(_, o)| {
                    o.account == account
                        && o.kind == PimKind::Calendar
                        && !o.deleted
                        && o.index.range_start.is_none_or(|v| v < until)
                        && o.index.range_end.is_none_or(|v| v > from)
                })
                .collect();
            list.sort_by(|a, b| (a.1.index.range_start, a.0).cmp(&(b.1.index.range_start, b.0)));
            list.into_iter().map(|(id, o)| o.stored(*id)).collect()
        })
    }

    fn events_with_participants(
        &self,
        account: AccountId,
        addresses: &[String],
        from: i64,
        limit: u32,
    ) -> Result<Vec<StoredObject>, StoreError> {
        let wanted: Vec<String> = addresses.iter().map(|a| a.to_lowercase()).collect();
        self.with(|s| {
            let mut list: Vec<(&ObjectId, &ObjectRow)> = s
                .pim
                .objects
                .iter()
                .filter(|(_, o)| {
                    o.account == account
                        && o.kind == PimKind::Calendar
                        && !o.deleted
                        && o.index.range_end.is_none_or(|v| v > from)
                        && o.index.participants.iter().any(|p| wanted.contains(p))
                })
                .collect();
            list.sort_by(|a, b| (a.1.index.range_start, a.0).cmp(&(b.1.index.range_start, b.0)));
            list.into_iter()
                .take(limit as usize)
                .map(|(id, o)| o.stored(*id))
                .collect()
        })
    }

    fn search_contacts(
        &self,
        account: AccountId,
        words: &[String],
        limit: u32,
    ) -> Result<Vec<StoredObject>, StoreError> {
        self.with(|s| {
            let mut list: Vec<(&ObjectId, &ObjectRow)> = s
                .pim
                .objects
                .iter()
                .filter(|(_, o)| {
                    o.account == account
                        && o.kind == PimKind::Contacts
                        && !o.deleted
                        && words
                            .iter()
                            .all(|w| o.index.search_text.contains(w.as_str()))
                })
                .collect();
            list.sort_by(by_title);
            list.into_iter()
                .take(limit as usize)
                .map(|(id, o)| o.stored(*id))
                .collect()
        })
    }

    fn objects_by_uid(
        &self,
        account: AccountId,
        kind: PimKind,
        uids: &[String],
    ) -> Result<Vec<StoredObject>, StoreError> {
        self.with(|s| {
            let mut list: Vec<(&ObjectId, &ObjectRow)> = s
                .pim
                .objects
                .iter()
                .filter(|(_, o)| {
                    o.account == account && o.kind == kind && !o.deleted && uids.contains(&o.uid)
                })
                .collect();
            list.sort_by(by_title);
            list.into_iter().map(|(id, o)| o.stored(*id)).collect()
        })
    }

    fn create_object(&self, object: &NewObject, now: i64) -> Result<ObjectId, StoreError> {
        self.with(|s| {
            let id = ObjectId(s.next_id());
            s.pim.objects.insert(
                id,
                ObjectRow {
                    account: object.account,
                    kind: object.kind,
                    remote_id: None,
                    uid: object.uid.clone(),
                    server: None,
                    server_collections: Vec::new(),
                    patch: LocalPatch {
                        properties: object.body.clone(),
                        collections: Some(object.collections.clone()),
                    },
                    deleted: false,
                    index: object.index.clone(),
                    members: object.collections.iter().copied().collect(),
                    held: None,
                },
            );
            enqueue_save(s, object.account, id, object.notify, now);
            id
        })
    }

    fn update_object(
        &self,
        id: ObjectId,
        patch: &LocalPatch,
        index: &ObjectIndex,
        notify: bool,
        now: i64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            let Some(o) = s.pim.objects.get_mut(&id) else {
                return Err(StoreError("the object no longer exists".into()));
            };
            o.patch = patch.clone();
            o.index = index.clone();
            if let Some(collections) = &patch.collections {
                o.members = collections.iter().copied().collect();
            }
            let account = o.account;
            enqueue_save(s, account, id, notify, now);
            Ok(())
        })?
    }

    fn delete_object(&self, id: ObjectId, notify: bool, now: i64) -> Result<(), StoreError> {
        self.with(|s| {
            let Some(o) = s.pim.objects.get_mut(&id) else {
                return;
            };
            match o.remote_id.clone() {
                None => s.pim.remove_object(id, &mut s.operations),
                Some(remote) => {
                    o.deleted = true;
                    let (account, kind) = (o.account, o.kind);
                    drop_waiting_saves(&mut s.operations, id);
                    s.push_operation(
                        account,
                        OperationKind::DestroyObject {
                            object: id,
                            kind,
                            remote,
                            notify,
                        },
                        now,
                    );
                }
            }
        })
    }

    fn confirm_object_write(
        &self,
        id: ObjectId,
        remote_id: Option<&RemoteObjectId>,
        sent: &LocalPatch,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            let remote_of: HashMap<CollectionId, RemoteCollectionId> = s
                .pim
                .collections
                .values()
                .map(|c| (c.id, c.remote_id.clone()))
                .collect();
            let Some(o) = s.pim.objects.get_mut(&id) else {
                return;
            };
            let effective = apply_patch(o.server.as_ref(), &o.patch.properties);
            let server = apply_patch(o.server.as_ref(), &sent.properties);
            // What the user sees must not change: see the SQLite store.
            o.patch.properties = diff(&server, &effective);
            o.server = Some(server);
            if let Some(remote) = remote_id {
                o.remote_id = Some(remote.clone());
            }
            if let Some(sent_collections) = &sent.collections
                && o.patch.collections.as_ref() == Some(sent_collections)
            {
                o.patch.collections = None;
                o.server_collections = sent_collections
                    .iter()
                    .filter_map(|c| remote_of.get(c).cloned())
                    .collect();
            }
        })
    }

    fn discard_local_changes(&self, id: ObjectId, index: &ObjectIndex) -> Result<(), StoreError> {
        self.with(|s| {
            let Some(o) = s.pim.objects.get(&id) else {
                return;
            };
            if o.server.is_none() {
                s.pim.remove_object(id, &mut s.operations);
                return;
            }
            let (account, kind) = (o.account, o.kind);
            let members: BTreeSet<CollectionId> = o
                .server_collections
                .iter()
                .filter_map(|c| s.pim.local_collection(account, kind, c))
                .collect();
            if let Some(o) = s.pim.objects.get_mut(&id) {
                o.patch = LocalPatch::default();
                o.deleted = false;
                o.index = index.clone();
                o.members = members;
            }
        })
    }

    fn remove_object(&self, id: ObjectId) -> Result<(), StoreError> {
        self.with(|s| s.pim.remove_object(id, &mut s.operations))
    }

    fn add_refused_change(&self, change: &RefusedChange) -> Result<RefusedId, StoreError> {
        self.with(|s| {
            let id = RefusedId(s.next_id());
            let mut row = change.clone();
            row.id = id;
            s.pim.refused.insert(id, row);
            id
        })
    }

    fn refused_changes(&self, account: AccountId) -> Result<Vec<RefusedChange>, StoreError> {
        self.with(|s| {
            s.pim
                .refused
                .values()
                .rev()
                .filter(|r| r.account == account)
                .cloned()
                .collect()
        })
    }

    fn remove_refused_change(&self, account: AccountId, id: RefusedId) -> Result<bool, StoreError> {
        self.with(|s| {
            if s.pim.refused.get(&id).is_some_and(|r| r.account == account) {
                s.pim.refused.remove(&id);
                true
            } else {
                false
            }
        })
    }

    fn rehome_held_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        now: i64,
    ) -> Result<usize, StoreError> {
        self.with(|s| {
            let held: Vec<(ObjectId, String, bool)> = s
                .pim
                .objects
                .iter()
                .filter(|(_, o)| o.account == account && o.kind == kind)
                .filter_map(|(id, o)| o.held.clone().map(|(n, notify)| (*id, n, notify)))
                .collect();
            let mut placed = 0;
            for (id, name, notify) in held {
                let mut candidates: Vec<&Collection> = s
                    .pim
                    .collections
                    .values()
                    .filter(|c| c.account == account && c.kind == kind)
                    .collect();
                candidates.sort_by_key(|c| {
                    (
                        !c.name.eq_ignore_ascii_case(&name),
                        !c.is_default,
                        c.sort_order,
                        c.id,
                    )
                });
                let Some(collection) = candidates.first().map(|c| c.id) else {
                    continue;
                };
                if let Some(o) = s.pim.objects.get_mut(&id) {
                    o.held = None;
                    o.patch.collections = Some(vec![collection]);
                    o.members = [collection].into_iter().collect();
                }
                enqueue_save(s, account, id, notify, now);
                placed += 1;
            }
            placed
        })
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use nomailer_core::model::NewAccount;
    use nomailer_core::pim::index;
    use nomailer_core::shell::Store;
    use serde_json::json;

    fn store() -> (MemStore, AccountId) {
        let s = MemStore::new();
        let a = s
            .create_account(&NewAccount {
                name: "a".into(),
                session_url: "u".into(),
                username: "alice@example.test".into(),
            })
            .unwrap();
        (s, a)
    }

    fn collection(id: &str, may_write: bool) -> RemoteCollection {
        RemoteCollection {
            may_share: false,
            share_with: None,
            id: RemoteCollectionId(id.into()),
            name: format!("Calendar {id}"),
            color: None,
            sort_order: 0,
            is_default: id == "b",
            is_visible: true,
            may_write,
            may_delete: may_write,
        }
    }

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    fn event(title: &str, start: &str) -> Map<String, Value> {
        map(
            json!({"@type": "Event", "uid": format!("uid-{title}"), "title": title,
                   "start": start, "timeZone": "Etc/UTC", "duration": "PT1H"}),
        )
    }

    fn write(remote: &str, body: Map<String, Value>, local: Option<ObjectId>) -> ServerWrite {
        ServerWrite {
            local,
            remote_id: RemoteObjectId(remote.into()),
            uid: body["uid"].as_str().unwrap().to_owned(),
            index: index(PimKind::Calendar, &body),
            body,
            collections: vec![RemoteCollectionId("b".into())],
        }
    }

    #[test]
    fn collections_are_replaced() {
        let (s, a) = store();
        s.replace_collections(
            a,
            PimKind::Calendar,
            &[collection("b", true), collection("c", false)],
        )
        .unwrap();
        s.replace_collections(a, PimKind::Contacts, &[collection("b", true)])
            .unwrap();
        assert_eq!(s.collections(a, PimKind::Calendar).unwrap().len(), 2);
        s.replace_collections(a, PimKind::Calendar, &[collection("c", false)])
            .unwrap();
        let left = s.collections(a, PimKind::Calendar).unwrap();
        assert_eq!(left.len(), 1);
        assert!(!left[0].may_write);
        assert_eq!(s.collections(a, PimKind::Contacts).unwrap().len(), 1);
        assert_eq!(s.pim_object_state(a, PimKind::Calendar).unwrap(), None);
        s.set_pim_object_state(a, PimKind::Calendar, Some("s1"))
            .unwrap();
        s.set_pim_object_state(a, PimKind::Calendar, Some("s2"))
            .unwrap();
        assert_eq!(
            s.pim_object_state(a, PimKind::Calendar).unwrap().as_deref(),
            Some("s2")
        );
    }

    #[test]
    fn server_objects_keep_the_local_patch() {
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        let body = event("One", "2027-03-01T09:00:00");
        s.write_server_objects(a, PimKind::Calendar, &[write("x", body.clone(), None)])
            .unwrap();
        let stored = s.objects(a, PimKind::Calendar, None).unwrap();
        assert_eq!(stored.len(), 1);
        let id = stored[0].id;
        assert_eq!(stored[0].collections.len(), 1);
        let patch = LocalPatch {
            properties: map(json!({"title": "Local"})),
            collections: None,
        };
        s.update_object(id, &patch, &ObjectIndex::default(), false, 0)
            .unwrap();
        s.update_object(id, &patch, &ObjectIndex::default(), true, 0)
            .unwrap();
        let ops = s.operations(a).unwrap();
        assert_eq!(ops.len(), 1, "saves are coalesced");
        assert_eq!(
            ops[0].kind,
            OperationKind::SaveObject {
                object: id,
                notify: true
            },
            "a later edit that notifies marks the waiting save"
        );
        let mut newer = body.clone();
        newer.insert("description".into(), json!("server"));
        s.write_server_objects(a, PimKind::Calendar, &[write("x", newer, Some(id))])
            .unwrap();
        let o = s.object(id).unwrap().unwrap();
        assert_eq!(o.effective()["title"], "Local");
        assert_eq!(o.effective()["description"], "server");
        s.confirm_object_write(id, None, &patch).unwrap();
        let o = s.object(id).unwrap().unwrap();
        assert!(o.patch.is_empty());
        assert_eq!(o.server.unwrap()["title"], "Local");
    }

    #[test]
    fn created_objects_link_by_uid_and_confirm() {
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        let cal = s.collections(a, PimKind::Calendar).unwrap()[0].id;
        let body = event("New", "2027-03-02T09:00:00");
        let id = s
            .create_object(
                &NewObject {
                    account: a,
                    kind: PimKind::Calendar,
                    uid: "uid-New".into(),
                    index: index(PimKind::Calendar, &body),
                    body: body.clone(),
                    collections: vec![cal],
                    notify: false,
                },
                0,
            )
            .unwrap();
        let o = s.object(id).unwrap().unwrap();
        assert!(o.server.is_none() && o.remote_id.is_none());
        assert_eq!(o.patch.collections, Some(vec![cal]));
        let found = s
            .objects_for_sync(a, PimKind::Calendar, &[], &["uid-New".into()])
            .unwrap();
        assert_eq!(found[0].id, id);
        s.confirm_object_write(
            id,
            Some(&RemoteObjectId("r1".into())),
            &LocalPatch {
                properties: body,
                collections: Some(vec![cal]),
            },
        )
        .unwrap();
        let o = s.object(id).unwrap().unwrap();
        assert_eq!(o.remote_id, Some(RemoteObjectId("r1".into())));
        assert!(o.patch.is_empty());
        assert_eq!(s.remote_object_ids(a, PimKind::Calendar).unwrap().len(), 1);
        let w = write("r1", o.server.clone().unwrap(), None);
        s.write_server_objects(a, PimKind::Calendar, &[w]).unwrap();
        assert_eq!(s.objects(a, PimKind::Calendar, Some(cal)).unwrap().len(), 1);
    }

    #[test]
    fn delete_and_roll_back() {
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        let body = event("Gone", "2027-03-03T09:00:00");
        s.write_server_objects(a, PimKind::Calendar, &[write("x", body.clone(), None)])
            .unwrap();
        let id = s.objects(a, PimKind::Calendar, None).unwrap()[0].id;
        s.delete_object(id, false, 0).unwrap();
        assert!(s.objects(a, PimKind::Calendar, None).unwrap().is_empty());
        let ops = s.operations(a).unwrap();
        assert_eq!(
            ops[0].kind,
            OperationKind::DestroyObject {
                object: id,
                kind: PimKind::Calendar,
                remote: RemoteObjectId("x".into()),
                notify: false,
            }
        );
        assert_eq!(ops[0].state, OperationState::Pending);
        s.discard_local_changes(id, &index(PimKind::Calendar, &body))
            .unwrap();
        let back = s.objects(a, PimKind::Calendar, None).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].collections.len(), 1);
        s.remove_object(id).unwrap();
        assert!(s.object(id).unwrap().is_none());
        let cal = s.collections(a, PimKind::Calendar).unwrap()[0].id;
        let local = s
            .create_object(
                &NewObject {
                    account: a,
                    kind: PimKind::Calendar,
                    uid: "u".into(),
                    index: ObjectIndex::default(),
                    body,
                    collections: vec![cal],
                    notify: false,
                },
                0,
            )
            .unwrap();
        s.delete_object(local, false, 0).unwrap();
        assert!(s.object(local).unwrap().is_none());
        assert!(s.operations(a).unwrap().iter().all(
            |o| !matches!(o.kind, OperationKind::SaveObject { object, .. } if object == local)
        ));
    }

    #[test]
    fn range_and_search_queries() {
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        s.write_server_objects(
            a,
            PimKind::Calendar,
            &[
                write("1", event("March", "2027-03-03T09:00:00"), None),
                write("2", event("April", "2027-04-03T09:00:00"), None),
            ],
        )
        .unwrap();
        let march = 1_803_859_200;
        let april = 1_806_537_600;
        let found = s.events_in_range(a, march, april).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].effective()["title"], "March");
        s.replace_collections(a, PimKind::Contacts, &[collection("b", true)])
            .unwrap();
        let card = map(json!({"uid": "c1", "name": {"full": "Carol 100% Example"},
                              "emails": {"e": {"address": "carol@example.test"}}}));
        s.write_server_objects(
            a,
            PimKind::Contacts,
            &[ServerWrite {
                local: None,
                remote_id: RemoteObjectId("c".into()),
                uid: "c1".into(),
                index: index(PimKind::Contacts, &card),
                body: card,
                collections: vec![RemoteCollectionId("b".into())],
            }],
        )
        .unwrap();
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            s.search_contacts(a, &words(&["car", "example.test"]), 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            s.search_contacts(a, &words(&["100%"]), 10).unwrap().len(),
            1
        );
        assert!(
            s.search_contacts(a, &words(&["1_0"]), 10)
                .unwrap()
                .is_empty()
        );
        assert!(
            s.search_contacts(a, &words(&["bob"]), 10)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            s.objects_by_uid(a, PimKind::Contacts, &["c1".into()])
                .unwrap()
                .len(),
            1
        );
        s.remove_server_objects(a, PimKind::Contacts, &[RemoteObjectId("c".into())])
            .unwrap();
        assert!(s.objects(a, PimKind::Contacts, None).unwrap().is_empty());
    }

    #[test]
    fn event_search_picks_the_upcoming_occurrence() {
        use nomailer_core::pim::search::search_events;
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        let mut weekly = event("Standup", "2027-03-01T09:00:00");
        weekly.insert(
            "recurrenceRules".into(),
            json!([{"@type": "RecurrenceRule", "frequency": "weekly"}]),
        );
        let mut review = event("Quarterly review", "2027-06-01T09:00:00");
        review.insert("description".into(), json!("budget with Carol"));
        s.write_server_objects(
            a,
            PimKind::Calendar,
            &[write("1", weekly, None), write("2", review, None)],
        )
        .unwrap();
        let now = 1_804_000_000; // 2027-03-02, inside the first week
        let (hits, total) = search_events(&s, a, "standup", now, "Etc/UTC", 10).unwrap();
        assert_eq!((hits.len(), total), (1, 1));
        assert!(hits[0].end >= now, "the next occurrence, not the first");
        assert!(hits[0].recurrence_id.is_some());
        let (hits, _) = search_events(&s, a, "BUDGET carol", now, "Etc/UTC", 10).unwrap();
        assert_eq!(hits[0].title, "Quarterly review");
        let (hits, total) = search_events(&s, a, "nothing here", now, "Etc/UTC", 10).unwrap();
        assert!(hits.is_empty() && total == 0);
        let (hits, total) = search_events(&s, a, "  ", now, "Etc/UTC", 10).unwrap();
        assert!(hits.is_empty() && total == 0);
    }
}
