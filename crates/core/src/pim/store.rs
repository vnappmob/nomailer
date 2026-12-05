//! Persistence of calendars and contacts.
//!
//! A separate trait from the mail [`Store`](crate::shell::Store), so the
//! store of a shell that has no calendar yet does not have to implement it.
//! Schema: architecture document, "P3: calendar and contacts core", "Store
//! schema version 6". Like the mail store, it is synchronous.

use serde_json::{Map, Value};

use crate::backend::pim::{PimKind, RemoteCollection, RemoteCollectionId, RemoteObjectId};
use crate::model::AccountId;
use crate::shell::persistence::StoreError;

use super::refused::{RefusedChange, RefusedId};
use super::reminders::{ReminderKey, ReminderState};
use super::{Collection, CollectionId, LocalPatch, ObjectId, ObjectIndex, StoredObject};

/// An object as received from the server, ready to be stored.
#[derive(Debug, Clone, PartialEq)]
pub struct ServerWrite {
    /// The stored row it replaces or links to; `None` inserts a new row.
    pub local: Option<ObjectId>,
    pub remote_id: RemoteObjectId,
    pub uid: String,
    pub body: Map<String, Value>,
    pub collections: Vec<RemoteCollectionId>,
    /// Index of the effective body (this body with the row's patch).
    pub index: ObjectIndex,
}

/// A new object created by the user.
#[derive(Debug, Clone, PartialEq)]
pub struct NewObject {
    pub account: AccountId,
    pub kind: PimKind,
    pub uid: String,
    pub body: Map<String, Value>,
    pub collections: Vec<CollectionId>,
    pub index: ObjectIndex,
    /// The queued create asks the server to send invitations.
    pub notify: bool,
}

/// Why bytes are kept in `pim_blobs` (card p4-22).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BlobPurpose {
    /// A contact photo downloaded from the server.
    Photo,
    /// An event attachment: a file waiting for upload, or one downloaded.
    Attachment,
}

impl BlobPurpose {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Photo => "photo",
            Self::Attachment => "attachment",
        }
    }

    #[must_use]
    pub fn parse(name: &str) -> Self {
        if name == "photo" {
            Self::Photo
        } else {
            Self::Attachment
        }
    }
}

/// Bytes kept for calendars and contacts (schema version 18).
#[derive(Clone, PartialEq, Eq)]
pub struct PimBlob {
    pub id: i64,
    pub account: AccountId,
    /// The server's blob id; `None` for a file not uploaded yet.
    pub blob_id: Option<String>,
    pub purpose: BlobPurpose,
    pub content_type: String,
    pub data: Vec<u8>,
}

impl std::fmt::Debug for PimBlob {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The bytes may be a user's file; keep them out of logs.
        f.debug_struct("PimBlob")
            .field("id", &self.id)
            .field("purpose", &self.purpose)
            .field("size", &self.data.len())
            .finish_non_exhaustive()
    }
}

/// Calendars and contacts in the local store.
pub trait PimStore {
    // ---- bytes for photos and event attachments (card p4-22) ----

    /// Stores bytes for the account and returns the row id. With a
    /// `blob_id` the account already has, that row is replaced.
    fn add_pim_blob(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
        blob_id: Option<&str>,
        content_type: &str,
        data: &[u8],
        now: i64,
    ) -> Result<i64, StoreError>;

    /// A stored row by its id.
    fn pim_blob(&self, id: i64) -> Result<Option<PimBlob>, StoreError>;

    /// The account's row for a server blob id.
    fn pim_blob_by_remote(
        &self,
        account: AccountId,
        blob_id: &str,
    ) -> Result<Option<PimBlob>, StoreError>;

    /// Records the server's blob id of an uploaded row.
    fn set_pim_blob_remote(&self, id: i64, blob_id: &str) -> Result<(), StoreError>;

    /// The server blob ids of the account's rows for `purpose`.
    fn pim_blob_remote_ids(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
    ) -> Result<Vec<String>, StoreError>;

    /// Removes the account's rows for `purpose` with these server blob ids.
    fn remove_pim_blobs(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
        blob_ids: &[String],
    ) -> Result<(), StoreError>;

    /// Removes a row by its id.
    fn remove_pim_blob(&self, id: i64) -> Result<(), StoreError>;

    /// The kind's object sync state, `None` before the first complete sync.
    fn pim_object_state(
        &self,
        account: AccountId,
        kind: PimKind,
    ) -> Result<Option<String>, StoreError>;

    /// Stores or clears the kind's object sync state.
    fn set_pim_object_state(
        &self,
        account: AccountId,
        kind: PimKind,
        state: Option<&str>,
    ) -> Result<(), StoreError>;

    /// Replaces the stored collections of a kind with the server's list.
    /// Collections that disappeared are removed with their memberships;
    /// placeholders of collections being created are kept (card ux-80).
    fn replace_collections(
        &self,
        account: AccountId,
        kind: PimKind,
        collections: &[RemoteCollection],
    ) -> Result<(), StoreError>;

    /// The stored collections of a kind, by sort order and name.
    fn collections(&self, account: AccountId, kind: PimKind)
    -> Result<Vec<Collection>, StoreError>;

    /// One stored collection.
    fn collection(&self, id: CollectionId) -> Result<Option<Collection>, StoreError>;

    /// Records a colour the user chose for a collection and queues sending
    /// it, unless a send is already waiting, in one transaction.
    fn set_collection_color(
        &self,
        id: CollectionId,
        color: &str,
        now: i64,
    ) -> Result<(), StoreError>;

    /// Stores a calendar or address book the user created as a placeholder
    /// row (server id [`super::NEW_COLLECTION`] and `key`, writable, the
    /// colour as its pending colour, after the stored ones) and queues
    /// [`crate::model::OperationKind::CreateCollection`], in one
    /// transaction (card ux-80). Returns the row's id.
    fn add_new_collection(
        &self,
        account: AccountId,
        kind: PimKind,
        name: &str,
        color: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<CollectionId, StoreError>;

    /// Records the server id of a created collection on its placeholder
    /// row. When a sync already stored a row with that id (the create's
    /// answer was lost), the placeholder is removed and that row is kept.
    /// Returns the row that holds the collection.
    fn confirm_new_collection(
        &self,
        id: CollectionId,
        remote: &RemoteCollectionId,
    ) -> Result<CollectionId, StoreError>;

    /// Removes a placeholder row the server refused to create; a row the
    /// server confirmed is left alone.
    fn remove_new_collection(&self, id: CollectionId) -> Result<(), StoreError>;

    /// What the user did with reminders of the account's events: dismissed
    /// or snoozed, by alert.
    fn reminder_states(
        &self,
        account: AccountId,
    ) -> Result<std::collections::HashMap<ReminderKey, ReminderState>, StoreError>;

    /// Records that the user dismissed or snoozed an alert.
    fn set_reminder_state(
        &self,
        key: &ReminderKey,
        state: &ReminderState,
    ) -> Result<(), StoreError>;

    /// Records that the server has `sent` as the collection's colour:
    /// stores it as the server colour and clears the pending colour when it
    /// is still `sent`.
    fn confirm_collection_color(&self, id: CollectionId, sent: &str) -> Result<(), StoreError>;

    /// Drops the pending colour (the server refused it or the collection is
    /// gone).
    fn discard_collection_color(&self, id: CollectionId) -> Result<(), StoreError>;

    /// Records a share change the user made on a collection (`None` removes
    /// the principal's share) and queues sending it, unless a send of the
    /// collection is already waiting, in one transaction. A newer change for
    /// the same principal replaces a waiting one (cards p4-16, p4-17).
    fn queue_collection_share(
        &self,
        id: CollectionId,
        principal: &str,
        rights: Option<&crate::share::Rights>,
        now: i64,
    ) -> Result<(), StoreError>;

    /// Records that the server accepted the share change `sent` for
    /// `principal`: applies it to the stored shares and drops the pending
    /// change when it is still `sent`.
    fn confirm_collection_share(
        &self,
        id: CollectionId,
        principal: &str,
        sent: Option<&crate::share::Rights>,
    ) -> Result<(), StoreError>;

    /// Drops every pending share change of the collection (the server
    /// refused one, or the collection is gone).
    fn discard_collection_shares(&self, id: CollectionId) -> Result<(), StoreError>;

    /// The stored objects with these server ids, and the objects not yet
    /// linked to a server id whose `uid` is in `uids`.
    fn objects_for_sync(
        &self,
        account: AccountId,
        kind: PimKind,
        remote_ids: &[RemoteObjectId],
        uids: &[String],
    ) -> Result<Vec<StoredObject>, StoreError>;

    /// Writes objects received from the server. The row's local patch is
    /// kept; its memberships are replaced by the server's unless the patch
    /// changes them.
    fn write_server_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        writes: &[ServerWrite],
    ) -> Result<(), StoreError>;

    /// Removes the objects with these server ids.
    fn remove_server_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> Result<(), StoreError>;

    /// The server ids of every stored object of a kind.
    fn remote_object_ids(
        &self,
        account: AccountId,
        kind: PimKind,
    ) -> Result<Vec<RemoteObjectId>, StoreError>;

    /// One stored object, deleted ones included.
    fn object(&self, id: ObjectId) -> Result<Option<StoredObject>, StoreError>;

    /// The objects of a kind that are not deleted, in one collection or in
    /// all, by title.
    fn objects(
        &self,
        account: AccountId,
        kind: PimKind,
        collection: Option<CollectionId>,
    ) -> Result<Vec<StoredObject>, StoreError>;

    /// Events that are not deleted and whose indexed range overlaps
    /// `[from, until)`, plus those whose range is unknown.
    fn events_in_range(
        &self,
        account: AccountId,
        from: i64,
        until: i64,
    ) -> Result<Vec<StoredObject>, StoreError>;

    /// Events that are not deleted, have one of `addresses` (lower case) as
    /// organizer or participant and have not ended by `from`, by start, at
    /// most `limit`. Answered from an index on the address.
    fn events_with_participants(
        &self,
        account: AccountId,
        addresses: &[String],
        from: i64,
        limit: u32,
    ) -> Result<Vec<StoredObject>, StoreError>;

    /// Contacts that are not deleted whose search text contains every word
    /// of `words` (lower case), by title, at most `limit`.
    fn search_contacts(
        &self,
        account: AccountId,
        words: &[String],
        limit: u32,
    ) -> Result<Vec<StoredObject>, StoreError>;

    /// Objects of a kind with these `uid`s (group members).
    fn objects_by_uid(
        &self,
        account: AccountId,
        kind: PimKind,
        uids: &[String],
    ) -> Result<Vec<StoredObject>, StoreError>;

    /// Stores a new object and queues its creation, in one transaction.
    fn create_object(&self, object: &NewObject, now: i64) -> Result<ObjectId, StoreError>;

    /// Replaces an object's local patch and index, and its memberships when
    /// the patch names collections, and queues a save unless one is already
    /// waiting (not in flight), in one transaction. With `notify`, the
    /// waiting save is marked to notify attendees; without it, a waiting
    /// save keeps its mark.
    fn update_object(
        &self,
        id: ObjectId,
        patch: &LocalPatch,
        index: &ObjectIndex,
        notify: bool,
        now: i64,
    ) -> Result<(), StoreError>;

    /// Deletes an object locally: one the server never created is removed
    /// with its waiting save; any other is marked deleted, its waiting saves
    /// are dropped and a destroy is queued, which notifies attendees when
    /// `notify` is set.
    fn delete_object(&self, id: ObjectId, notify: bool, now: i64) -> Result<(), StoreError>;

    /// Records a confirmed write: sets the server id when given, merges the
    /// sent properties into the server body, and removes from the patch the
    /// properties (and collections) whose value is still what was sent.
    fn confirm_object_write(
        &self,
        id: ObjectId,
        remote_id: Option<&RemoteObjectId>,
        sent: &LocalPatch,
    ) -> Result<(), StoreError>;

    /// Undoes local changes the server refused: drops the patch, shows a
    /// deleted object again, restores the server's memberships and writes
    /// `index`. An object the server never created is removed.
    fn discard_local_changes(&self, id: ObjectId, index: &ObjectIndex) -> Result<(), StoreError>;

    /// Removes an object row whatever its state (the server no longer has
    /// it, or its destroy was confirmed).
    fn remove_object(&self, id: ObjectId) -> Result<(), StoreError>;

    /// Puts the new objects a rebuild held (card ux-41, D51: created here,
    /// never on the old server) into the collection of this kind with the
    /// name they were in, else the default one, else the first, and queues
    /// their creation. Objects stay held while the account has no
    /// collection of the kind. Returns how many were placed.
    fn rehome_held_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        now: i64,
    ) -> Result<usize, StoreError>;

    // ---- refused changes (card ux-87) ----

    /// Records a refused change and returns its id (the change's own `id`
    /// is ignored).
    fn add_refused_change(&self, change: &RefusedChange) -> Result<RefusedId, StoreError>;

    /// The account's refused changes, newest first.
    fn refused_changes(&self, account: AccountId) -> Result<Vec<RefusedChange>, StoreError>;

    /// Removes one of the account's refused changes; false when there is
    /// none with this id.
    fn remove_refused_change(&self, account: AccountId, id: RefusedId) -> Result<bool, StoreError>;
}
