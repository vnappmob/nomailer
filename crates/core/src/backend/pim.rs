//! The Calendar and Contacts capability groups.
//!
//! See the architecture document, "P3: calendar and contacts core", and
//! D29. Both groups are collections (calendars, address books) of JSON
//! objects (JSCalendar events, JSContact cards), so they share one trait,
//! parametrised by [`PimKind`]. A backend declares each group separately
//! through [`PimBackend::pim_capabilities`].
//!
//! As for mail (D21), server ids, sync states and page cursors are opaque
//! strings owned by the backend, and the trait performs no I/O of its own.

use std::future::Future;

use serde_json::{Map, Value};

use super::mail::{MailError, PageCursor, SyncToken};

/// Which capability group an object or collection belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PimKind {
    /// Calendars holding JSCalendar events.
    Calendar,
    /// Address books holding JSContact cards.
    Contacts,
}

impl PimKind {
    /// The name the store uses for the kind.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Calendar => "calendar",
            Self::Contacts => "contacts",
        }
    }

    /// Reads a name written by [`Self::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "calendar" => Some(Self::Calendar),
            "contacts" => Some(Self::Contacts),
            _ => None,
        }
    }
}

/// Server id of a calendar or address book. Opaque to the core.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RemoteCollectionId(pub String);

/// Server id of an event or contact card. Opaque to the core.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RemoteObjectId(pub String);

/// A calendar or address book as the server describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteCollection {
    pub id: RemoteCollectionId,
    pub name: String,
    /// A CSS colour, for calendars that have one.
    pub color: Option<String>,
    pub sort_order: i64,
    /// New objects go here unless the user picks another collection.
    pub is_default: bool,
    /// The user chose to show it.
    pub is_visible: bool,
    /// Objects may be created and changed in it.
    pub may_write: bool,
    /// The collection's objects may be deleted.
    pub may_delete: bool,
    /// The user may share the collection (cards p4-16, p4-17).
    pub may_share: bool,
    /// Who the collection is shared with, when the server says.
    pub share_with: Option<crate::share::ShareWith>,
}

/// An event or card as the server sends it.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteObject {
    pub id: RemoteObjectId,
    /// Every collection the object is in. At least one.
    pub collections: Vec<RemoteCollectionId>,
    /// The JSCalendar or JSContact object, without its server id and its
    /// collection map. Properties the core does not model are kept.
    pub body: Map<String, Value>,
}

/// What a backend offers for one group.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PimCapabilities {
    /// One object can be in several collections at once.
    pub object_in_several_collections: bool,
    /// [`PimBackend::find_object`] is implemented, so a create whose outcome
    /// is unknown can be checked before it is repeated.
    pub find_by_uid: bool,
    /// The server sends scheduling messages (iTIP invitations, updates and
    /// cancellations) for a write that asks for them with `notify`.
    pub server_scheduling: bool,
    /// The account's server sends no scheduling messages, so invitations,
    /// updates and cancellations of its events go out as iMIP mail through
    /// another account's queue (card p5-15, D83, "Scheduling"). Never true
    /// together with `server_scheduling`.
    pub imip_scheduling: bool,
    /// The server sends the user's reply (iTIP `REPLY`) to the organizer
    /// itself whenever the user's participation in someone else's meeting
    /// changes, whatever `notify` says, so the app sends no iMIP reply for
    /// an event stored in this account (card p5-15, D83; RFC 6638 attendee
    /// scheduling).
    pub server_replies: bool,
    /// [`PimBackend::upload_blob`] and [`PimBackend::download_blob`] work:
    /// event attachments and contact photos held as blobs (card p4-22).
    pub blobs: bool,
}

/// How busy someone is during a period.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BusyStatus {
    Confirmed,
    Tentative,
    /// Out of office.
    Unavailable,
}

impl BusyStatus {
    /// The JSCalendar name.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Confirmed => "confirmed",
            Self::Tentative => "tentative",
            Self::Unavailable => "unavailable",
        }
    }

    /// Reads a JSCalendar `busyStatus`; an unknown value counts as busy.
    #[must_use]
    pub fn parse(name: &str) -> Self {
        match name {
            "tentative" => Self::Tentative,
            "unavailable" => Self::Unavailable,
            _ => Self::Confirmed,
        }
    }
}

/// One busy period, in seconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BusyPeriod {
    pub start: i64,
    pub end: i64,
    pub status: BusyStatus,
}

/// Free/busy of one address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Availability {
    /// The busy periods in the requested range; empty when free.
    Busy(Vec<BusyPeriod>),
    /// The server cannot tell (unknown person, directory closed, no
    /// support).
    NotAvailable,
}

/// Changes since a sync state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectChanges {
    pub created: Vec<RemoteObjectId>,
    pub updated: Vec<RemoteObjectId>,
    pub destroyed: Vec<RemoteObjectId>,
    pub new_state: SyncToken,
    /// More changes follow; ask again from `new_state`.
    pub has_more: bool,
}

/// Result of asking for changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectChangesOutcome {
    Changes(ObjectChanges),
    /// The state can no longer be used; every object must be listed again.
    Reset,
}

/// One page of object ids.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectPage {
    pub ids: Vec<RemoteObjectId>,
    /// Cursor for the next page, or `None` after the last one.
    pub next: Option<PageCursor>,
}

/// Calendars and contacts on a server.
///
/// Write methods ask the server to send scheduling messages (iTIP) only when
/// `notify` is true, which the core sets only when the user chose to send
/// invitations, updates or cancellations and the backend declares
/// [`PimCapabilities::server_scheduling`].
pub trait PimBackend {
    /// What the account offers for `kind`; `None` when it has no such group.
    fn pim_capabilities(&self, kind: PimKind) -> Option<PimCapabilities>;

    /// Every collection of the kind.
    fn list_collections(
        &mut self,
        kind: PimKind,
    ) -> impl Future<Output = Result<Vec<RemoteCollection>, MailError>>;

    /// The current state of the kind's objects, for a later
    /// [`Self::object_changes`].
    fn object_state(&mut self, kind: PimKind)
    -> impl Future<Output = Result<SyncToken, MailError>>;

    /// A page of the ids of every object of the kind, in a stable order.
    fn list_objects(
        &mut self,
        kind: PimKind,
        after: Option<&PageCursor>,
        limit: u32,
    ) -> impl Future<Output = Result<ObjectPage, MailError>>;

    /// The objects with these ids. Ids that no longer exist are left out.
    fn get_objects(
        &mut self,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> impl Future<Output = Result<Vec<RemoteObject>, MailError>>;

    /// What changed since `since`.
    fn object_changes(
        &mut self,
        kind: PimKind,
        since: &SyncToken,
    ) -> impl Future<Output = Result<ObjectChangesOutcome, MailError>>;

    /// The object with this `uid`, if there is one.
    fn find_object(
        &mut self,
        kind: PimKind,
        uid: &str,
    ) -> impl Future<Output = Result<Option<RemoteObjectId>, MailError>>;

    /// Creates an object in `collections` and returns its server id.
    fn create_object(
        &mut self,
        kind: PimKind,
        collections: &[RemoteCollectionId],
        body: &Map<String, Value>,
        notify: bool,
    ) -> impl Future<Output = Result<RemoteObjectId, MailError>>;

    /// Replaces the top-level properties in `patch` (`null` removes one) and,
    /// when given, the object's collections. Fails with
    /// [`MailError::NotFound`] when the object is gone and with
    /// [`MailError::Rejected`] when the server refuses the change.
    fn update_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        collections: Option<&[RemoteCollectionId]>,
        patch: &Map<String, Value>,
        notify: bool,
    ) -> impl Future<Output = Result<(), MailError>>;

    /// The server id the last [`Self::update_object`] of `id` gave the
    /// object, when moving it to another collection changed its id (a DAV
    /// object's href, card p5-15). Asked once after each successful update;
    /// the default says the id never changes.
    fn moved_id(&mut self, kind: PimKind, id: &RemoteObjectId) -> Option<RemoteObjectId> {
        let _ = (kind, id);
        None
    }

    /// Sets the colour of a collection (a CSS colour such as `#7c3aed`).
    /// Fails with [`MailError::NotFound`] when the collection is gone and
    /// with [`MailError::Rejected`] when the server refuses the change.
    fn set_collection_color(
        &mut self,
        kind: PimKind,
        id: &RemoteCollectionId,
        color: &str,
    ) -> impl Future<Output = Result<(), MailError>>;

    /// Shares a collection with `principal` with these rights (a patch of
    /// that one entry, so it is safe to repeat), or stops sharing it with
    /// `None` (cards p4-16, p4-17). The default refuses.
    fn set_collection_share(
        &mut self,
        _kind: PimKind,
        _id: &RemoteCollectionId,
        _principal: &str,
        _rights: Option<&crate::share::Rights>,
    ) -> impl Future<Output = Result<(), MailError>> {
        async {
            Err(MailError::Unsupported(
                "sharing calendars and address books",
            ))
        }
    }

    /// Creates a calendar or address book with this name and returns its
    /// server id. Used by imports, which put what they read into a new
    /// collection. The default refuses.
    fn create_collection(
        &mut self,
        kind: PimKind,
        name: &str,
    ) -> impl Future<Output = Result<RemoteCollectionId, MailError>> {
        let _ = (kind, name);
        async {
            Err(MailError::Unsupported(
                "creating a calendar or address book",
            ))
        }
    }

    /// Creates a calendar or address book the user asked for (card ux-80)
    /// and returns its server id. `key` is the queued create's own: a create
    /// repeated with the same key after a lost answer returns the
    /// collection the first attempt made instead of making a second, when
    /// the backend can tell. The default is [`Self::create_collection`].
    fn create_collection_keyed(
        &mut self,
        kind: PimKind,
        name: &str,
        key: &str,
    ) -> impl Future<Output = Result<RemoteCollectionId, MailError>> {
        let _ = key;
        self.create_collection(kind, name)
    }

    /// Destroys an object. Fails with [`MailError::NotFound`] when it is
    /// already gone.
    fn destroy_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        notify: bool,
    ) -> impl Future<Output = Result<(), MailError>>;

    /// Uploads bytes and returns the server's blob id (card p4-22). Used by
    /// the queue for event attachments. The default refuses.
    fn upload_blob(
        &mut self,
        kind: PimKind,
        content_type: &str,
        data: Vec<u8>,
    ) -> impl Future<Output = Result<String, MailError>> {
        let _ = (kind, content_type, data);
        async { Err(MailError::Unsupported("attachments on events")) }
    }

    /// Downloads a blob of the account (card p4-22): a contact photo or an
    /// event attachment. The default refuses.
    fn download_blob(
        &mut self,
        kind: PimKind,
        blob_id: &str,
        content_type: &str,
    ) -> impl Future<Output = Result<Vec<u8>, MailError>> {
        let _ = (kind, blob_id, content_type);
        async { Err(MailError::Unsupported("files of calendars and contacts")) }
    }

    /// The largest upload the server takes, in bytes, when it says.
    fn max_upload(&self) -> Option<u64> {
        None
    }

    /// Free/busy of each address in `[from, until)` (seconds since the Unix
    /// epoch), in the order given. `own` are the account's own addresses
    /// (compared without case), which the backend may look up as the
    /// signed-in user rather than through a directory. A read from the
    /// server on a user action; nothing is stored. The default answers
    /// [`Availability::NotAvailable`] for every address.
    fn availability(
        &mut self,
        addresses: &[String],
        own: &[String],
        from: i64,
        until: i64,
    ) -> impl Future<Output = Result<Vec<Availability>, MailError>> {
        let _ = (own, from, until);
        let out = vec![Availability::NotAvailable; addresses.len()];
        async move { Ok(out) }
    }
}
