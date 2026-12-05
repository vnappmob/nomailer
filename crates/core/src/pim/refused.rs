//! Calendar and contacts changes the server refused (card ux-87).
//!
//! When the queue rolls back a refused change ([`super::ops::run_due`]), it
//! records what the user did, on which item and why, so the UI can say
//! what was not saved. Records last until the user dismisses them or makes
//! the same change again successfully. See the architecture document,
//! "Refused calendar and contacts changes (card ux-87)".

use serde_json::{Map, Value};

use crate::backend::mail::MailError;
use crate::backend::pim::PimKind;
use crate::model::AccountId;
use crate::shell::persistence::StoreError;

use super::event::{self, ParticipationStatus};
use super::ops::{PimError, PimOpError};
use super::{CollectionId, ObjectId, PimStore, StoredObject, index};

/// Local id of a refused-change record.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RefusedId(pub i64);

/// What was changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedItem {
    Event,
    Contact,
    /// A contact group (a card of kind `group`).
    Group,
    Calendar,
    AddressBook,
}

impl RefusedItem {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Event => "event",
            Self::Contact => "contact",
            Self::Group => "group",
            Self::Calendar => "calendar",
            Self::AddressBook => "addressBook",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "event" => Self::Event,
            "contact" => Self::Contact,
            "group" => Self::Group,
            "calendar" => Self::Calendar,
            "addressBook" => Self::AddressBook,
            _ => return None,
        })
    }

    /// A calendar or address book rather than an item in one.
    #[must_use]
    pub fn is_collection(self) -> bool {
        matches!(self, Self::Calendar | Self::AddressBook)
    }
}

/// What the user did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusedAction {
    /// Answers to someone else's meeting.
    Accept,
    Tentative,
    Decline,
    Create,
    Save,
    /// Moved to other collections only.
    Move,
    Delete,
    /// A calendar's colour.
    Colour,
    /// Who the collection is shared with.
    Share,
}

impl RefusedAction {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Accept => "accept",
            Self::Tentative => "tentative",
            Self::Decline => "decline",
            Self::Create => "create",
            Self::Save => "save",
            Self::Move => "move",
            Self::Delete => "delete",
            Self::Colour => "colour",
            Self::Share => "share",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "accept" => Self::Accept,
            "tentative" => Self::Tentative,
            "decline" => Self::Decline,
            "create" => Self::Create,
            "save" => Self::Save,
            "move" => Self::Move,
            "delete" => Self::Delete,
            "colour" => Self::Colour,
            "share" => Self::Share,
            _ => return None,
        })
    }

    /// An answer to an invitation.
    #[must_use]
    pub fn is_answer(self) -> bool {
        matches!(self, Self::Accept | Self::Tentative | Self::Decline)
    }

    /// The refused actions a successful `self` on the same item makes
    /// again, so their records go by themselves.
    fn redoes(self, refused: Self) -> bool {
        match self {
            // A new answer replaces a refused answer, and a refused
            // deletion of the meeting (the Decline of a stored copy).
            Self::Accept | Self::Tentative | Self::Decline => {
                refused.is_answer() || refused == Self::Delete
            }
            Self::Create | Self::Save | Self::Move => {
                matches!(refused, Self::Create | Self::Save | Self::Move)
            }
            // The item is gone; nothing refused about it is left to make.
            Self::Delete => true,
            Self::Colour | Self::Share => refused == self,
        }
    }
}

/// Why the server refused, as a class the UI words; never the server's
/// text.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RefusalReason {
    /// The user may not change the calendar or address book.
    Permission,
    /// It changed on the server at the same time (HTTP 412, JMAP
    /// `stateMismatch`).
    Changed,
    /// It was deleted on the server.
    Gone,
    /// The account is full.
    Full,
    Other,
}

impl RefusalReason {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Permission => "permission",
            Self::Changed => "changed",
            Self::Gone => "gone",
            Self::Full => "full",
            Self::Other => "other",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "permission" => Self::Permission,
            "changed" => Self::Changed,
            "gone" => Self::Gone,
            "full" => Self::Full,
            _ => Self::Other,
        }
    }

    /// The class of a backend refusal.
    #[must_use]
    pub fn of_mail(e: &MailError) -> Self {
        match e {
            MailError::NotFound => Self::Gone,
            MailError::Rejected(kind) => match kind.as_str() {
                "forbidden" | "forbiddenFrom" | "notPermitted" => Self::Permission,
                CONFLICT | "precondition" => Self::Changed,
                "overQuota" | "noRoom" => Self::Full,
                _ => Self::Other,
            },
            _ => Self::Other,
        }
    }

    /// The class of a refused queued operation.
    #[must_use]
    pub fn of(e: &PimOpError) -> Self {
        match e {
            PimOpError::Mail(e) => Self::of_mail(e),
            PimOpError::Removed => Self::Gone,
            PimOpError::Store(_) | PimOpError::Gone | PimOpError::Invalid(_) => Self::Other,
        }
    }
}

/// The refusal kind a backend gives when the server's copy changed while
/// the write was made (JMAP's `stateMismatch`; the DAV backend gives it
/// after `412 Precondition Failed`).
pub const CONFLICT: &str = "stateMismatch";

/// One refused change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedChange {
    /// Ignored when the record is added.
    pub id: RefusedId,
    pub account: AccountId,
    /// When it was refused, in milliseconds since the Unix epoch.
    pub at: i64,
    pub item: RefusedItem,
    pub action: RefusedAction,
    /// The event or card; `None` for a collection change.
    pub object: Option<ObjectId>,
    /// The calendar or address book of a collection change.
    pub collection: Option<CollectionId>,
    /// The object's `uid`, so a reused local id is not taken for it and an
    /// invitation finds the answer to it.
    pub uid: Option<String>,
    /// The event's title, the contact's name or the collection's name.
    pub title: String,
    /// An event's local start, `YYYY-MM-DDTHH:MM:SS` (a date for an all-day
    /// event).
    pub start: Option<String>,
    /// The meeting's organizer, by name or else address.
    pub organizer: Option<String>,
    pub reason: RefusalReason,
}

/// A refused change as listed, with whether the item can be opened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RefusedView {
    pub change: RefusedChange,
    /// The item is still on the server as the store has it: offer Open.
    pub open: bool,
}

/// What a queued write is about to do, taken from the store before it
/// runs; recorded if the server refuses it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pending {
    pub(crate) record: RefusedChange,
    /// For an answer: the participant's key and the answer, to make it
    /// again on the server's current copy.
    pub(crate) answer: Option<(String, ParticipationStatus)>,
}

impl Pending {
    #[must_use]
    pub fn action(&self) -> RefusedAction {
        self.record.action
    }
}

fn item_of(kind: PimKind, body: &Map<String, Value>) -> RefusedItem {
    match kind {
        PimKind::Calendar => RefusedItem::Event,
        PimKind::Contacts if body.get("kind").and_then(Value::as_str) == Some("group") => {
            RefusedItem::Group
        }
        PimKind::Contacts => RefusedItem::Contact,
    }
}

/// The one participant whose answer differs between the server's copy and
/// the edited body, when it is an answer to someone else's meeting:
/// `accepted`, `tentative` or `declined`, for a participant that is not the
/// organizer.
#[must_use]
pub fn answer_change(
    server: Option<&Map<String, Value>>,
    edited: &Map<String, Value>,
) -> Option<(String, ParticipationStatus)> {
    let server = server?;
    let before = event::view(server);
    let after = event::view(edited);
    let mut changed = after.participants.iter().filter(|p| {
        before
            .participants
            .iter()
            .find(|b| b.key == p.key)
            .is_none_or(|b| b.status != p.status)
    });
    let p = changed.next()?;
    if changed.next().is_some() {
        return None;
    }
    if !matches!(
        p.status,
        ParticipationStatus::Accepted
            | ParticipationStatus::Tentative
            | ParticipationStatus::Declined
    ) {
        return None;
    }
    // The organizer changing their own status is not an answer.
    let organizer = after.organizer.as_deref()?;
    if p.email
        .as_deref()
        .is_some_and(|e| e.eq_ignore_ascii_case(organizer))
    {
        return None;
    }
    Some((p.key.clone(), p.status.clone()))
}

fn organizer_of(body: &Map<String, Value>) -> Option<String> {
    let view = event::view(body);
    let address = view.organizer?;
    let name = view
        .participants
        .iter()
        .find(|p| {
            p.email
                .as_deref()
                .is_some_and(|e| e.eq_ignore_ascii_case(&address))
        })
        .and_then(|p| p.name.clone())
        .filter(|n| !n.trim().is_empty());
    Some(name.unwrap_or(address))
}

/// What a queued save (`destroy` false) or destroy of `object` is about to
/// do. `None` when the object is gone, or a save has nothing to write.
///
/// # Errors
///
/// Fails if the store fails.
pub fn pending_object<S: PimStore>(
    store: &S,
    object: ObjectId,
    destroy: bool,
) -> Result<Option<Pending>, StoreError> {
    let Some(o) = store.object(object)? else {
        return Ok(None);
    };
    // A save with nothing to write (queued while an earlier one was refused
    // and rolled back) makes no change, so it neither records nor clears one.
    if !destroy && o.remote_id.is_some() && o.patch.is_empty() {
        return Ok(None);
    }
    Ok(Some(pending_of(&o, destroy)))
}

fn pending_of(o: &StoredObject, destroy: bool) -> Pending {
    let effective = o.effective();
    // A deletion is described by what the server holds.
    let body = if destroy {
        o.server.clone().unwrap_or_else(|| effective.clone())
    } else {
        effective.clone()
    };
    let answer = if destroy {
        None
    } else {
        answer_change(o.server.as_ref(), &effective)
    };
    let action = if destroy {
        RefusedAction::Delete
    } else if o.remote_id.is_none() {
        RefusedAction::Create
    } else if let Some((_, status)) = &answer {
        match status {
            ParticipationStatus::Accepted => RefusedAction::Accept,
            ParticipationStatus::Tentative => RefusedAction::Tentative,
            _ => RefusedAction::Decline,
        }
    } else if o.patch.properties.is_empty() && o.patch.collections.is_some() {
        RefusedAction::Move
    } else {
        RefusedAction::Save
    };
    let (start, organizer) = match o.kind {
        PimKind::Calendar => (event::view(&body).start, organizer_of(&body)),
        PimKind::Contacts => (None, None),
    };
    Pending {
        record: RefusedChange {
            id: RefusedId(0),
            account: o.account,
            at: 0,
            item: item_of(o.kind, &body),
            action,
            object: Some(o.id),
            collection: None,
            uid: Some(o.uid.clone()),
            title: index(o.kind, &body).title,
            start,
            organizer,
            reason: RefusalReason::Other,
        },
        answer: answer.filter(|_| action.is_answer()),
    }
}

/// What a queued collection save is about to send: a colour, share
/// changes, or both. Empty when the collection is gone.
///
/// # Errors
///
/// Fails if the store fails.
pub fn pending_collection<S: PimStore>(
    store: &S,
    id: CollectionId,
) -> Result<Vec<Pending>, StoreError> {
    let Some(c) = store.collection(id)? else {
        return Ok(Vec::new());
    };
    let item = match c.kind {
        PimKind::Calendar => RefusedItem::Calendar,
        PimKind::Contacts => RefusedItem::AddressBook,
    };
    let mut out = Vec::new();
    let actions = [
        (c.pending_color.is_some(), RefusedAction::Colour),
        (!c.pending_shares.is_empty(), RefusedAction::Share),
    ];
    for (pending, action) in actions {
        if pending {
            out.push(Pending {
                record: RefusedChange {
                    id: RefusedId(0),
                    account: c.account,
                    at: 0,
                    item,
                    action,
                    object: None,
                    collection: Some(id),
                    uid: None,
                    title: c.name.clone(),
                    start: None,
                    organizer: None,
                    reason: RefusalReason::Other,
                },
                answer: None,
            });
        }
    }
    Ok(out)
}

/// Records a refused change.
///
/// # Errors
///
/// Fails if the store fails.
pub fn record<S: PimStore>(
    store: &S,
    pending: &Pending,
    reason: RefusalReason,
    now: i64,
) -> Result<RefusedId, StoreError> {
    let mut change = pending.record.clone();
    change.at = now;
    change.reason = reason;
    store.add_refused_change(&change)
}

/// After a successful write: removes the records of the same item that
/// this write made again.
///
/// # Errors
///
/// Fails if the store fails.
pub fn made<S: PimStore>(store: &S, pending: &Pending) -> Result<(), StoreError> {
    let done = &pending.record;
    for r in store.refused_changes(done.account)? {
        let same = match (done.object, done.collection) {
            (Some(o), _) => r.object == Some(o) && r.uid == done.uid,
            (None, Some(c)) => r.collection == Some(c),
            (None, None) => false,
        };
        if same && done.action.redoes(r.action) {
            store.remove_refused_change(done.account, r.id)?;
        }
    }
    Ok(())
}

/// The account's refused calendar and contacts changes, newest first.
///
/// # Errors
///
/// Fails if the store fails.
pub fn list<S: PimStore>(store: &S, account: AccountId) -> Result<Vec<RefusedView>, StoreError> {
    let mut out = Vec::new();
    for change in store.refused_changes(account)? {
        let open = match change.object {
            Some(id) if !change.item.is_collection() => store.object(id)?.is_some_and(|o| {
                o.remote_id.is_some() && !o.deleted && change.uid.as_deref() == Some(&o.uid)
            }),
            _ => false,
        };
        out.push(RefusedView { change, open });
    }
    Ok(out)
}

/// Dismisses one refused change.
///
/// # Errors
///
/// [`PimError::NotFound`] when the account has no such record, or the
/// store fails.
pub fn dismiss<S: PimStore>(store: &S, account: AccountId, id: RefusedId) -> Result<(), PimError> {
    if store.remove_refused_change(account, id)? {
        Ok(())
    } else {
        Err(PimError::NotFound)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    fn meeting(status: &str) -> Map<String, Value> {
        map(json!({
            "@type": "Event", "uid": "u1", "title": "Design review",
            "start": "2026-11-27T15:00:00",
            "organizer": "mailto:lan@example.test",
            "participants": {
                "o": {"name": "Lan Nguyen", "email": "lan@example.test", "roles": {"owner": true}},
                "me": {"email": "me@example.test", "roles": {"attendee": true},
                       "participationStatus": status}
            }
        }))
    }

    #[test]
    fn an_answer_is_one_attendee_status_change() {
        let server = meeting("needs-action");
        let (key, status) = answer_change(Some(&server), &meeting("accepted")).unwrap();
        assert_eq!(key, "me");
        assert_eq!(status, ParticipationStatus::Accepted);
        assert!(answer_change(Some(&server), &meeting("needs-action")).is_none());
        assert!(answer_change(None, &meeting("accepted")).is_none());
    }

    #[test]
    fn a_reset_to_needs_action_is_not_an_answer() {
        let server = meeting("accepted");
        assert!(answer_change(Some(&server), &meeting("needs-action")).is_none());
    }

    #[test]
    fn two_changed_answers_are_not_one_answer() {
        let server = meeting("needs-action");
        let mut edited = meeting("accepted");
        edited["participants"]["o"]["participationStatus"] = json!("declined");
        assert!(answer_change(Some(&server), &edited).is_none());
    }

    #[test]
    fn organizer_reads_name_then_address() {
        assert_eq!(
            organizer_of(&meeting("accepted")).as_deref(),
            Some("Lan Nguyen")
        );
        let mut b = meeting("accepted");
        b["participants"]["o"]
            .as_object_mut()
            .unwrap()
            .remove("name");
        assert_eq!(organizer_of(&b).as_deref(), Some("lan@example.test"));
    }

    #[test]
    fn reasons_come_from_the_error_kind() {
        let r = |k: &str| RefusalReason::of_mail(&MailError::Rejected(k.into()));
        assert_eq!(r("forbidden"), RefusalReason::Permission);
        assert_eq!(r(CONFLICT), RefusalReason::Changed);
        assert_eq!(r("overQuota"), RefusalReason::Full);
        assert_eq!(r("noRoom"), RefusalReason::Full);
        assert_eq!(r("invalidProperties"), RefusalReason::Other);
        assert_eq!(
            RefusalReason::of_mail(&MailError::NotFound),
            RefusalReason::Gone
        );
        for reason in [
            RefusalReason::Permission,
            RefusalReason::Changed,
            RefusalReason::Gone,
            RefusalReason::Full,
            RefusalReason::Other,
        ] {
            assert_eq!(RefusalReason::parse(reason.as_str()), reason);
        }
    }

    #[test]
    fn names_round_trip() {
        for a in [
            RefusedAction::Accept,
            RefusedAction::Tentative,
            RefusedAction::Decline,
            RefusedAction::Create,
            RefusedAction::Save,
            RefusedAction::Move,
            RefusedAction::Delete,
            RefusedAction::Colour,
            RefusedAction::Share,
        ] {
            assert_eq!(RefusedAction::parse(a.as_str()), Some(a));
        }
        for i in [
            RefusedItem::Event,
            RefusedItem::Contact,
            RefusedItem::Group,
            RefusedItem::Calendar,
            RefusedItem::AddressBook,
        ] {
            assert_eq!(RefusedItem::parse(i.as_str()), Some(i));
        }
    }

    #[test]
    fn what_a_success_makes_again() {
        use RefusedAction as A;
        assert!(A::Accept.redoes(A::Decline));
        assert!(A::Tentative.redoes(A::Delete));
        assert!(!A::Accept.redoes(A::Save));
        assert!(A::Save.redoes(A::Move));
        assert!(!A::Save.redoes(A::Accept));
        assert!(A::Delete.redoes(A::Save));
        assert!(A::Colour.redoes(A::Colour));
        assert!(!A::Colour.redoes(A::Share));
    }
}
