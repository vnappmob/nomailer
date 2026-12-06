//! Calendars and contacts: data model, local changes, recurrence expansion
//! and sync.
//!
//! See the architecture document, "P3: calendar and contacts core", and
//! D29. Calendars and address books are collections; events and contact
//! cards are objects stored as the server's JSON body plus a local patch of
//! top-level properties that waits in the operation queue.

pub mod attach;
pub mod contact;
pub mod edit;
pub mod event;
pub mod icalendar;
pub mod import;
pub mod invite;
pub mod itip;
pub mod ops;
pub mod photos;
pub mod refused;
pub mod related;
pub mod reminders;
pub mod schedule;
pub mod search;
pub mod store;
pub mod sync;
pub mod vcard;

use serde_json::{Map, Value};

use crate::backend::pim::{PimKind, RemoteCollectionId, RemoteObjectId};
use crate::model::AccountId;
use crate::shell::Random;
use crate::shell::persistence::StoreError;

pub use store::PimStore;

/// Local id of a calendar or address book.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CollectionId(pub i64);

/// Local id of an event or contact card.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ObjectId(pub i64);

/// The start of the server id a calendar or address book the user created
/// carries until the server confirms it (card ux-80); the rest is the
/// queued create's key. A sync keeps such rows.
pub const NEW_COLLECTION: &str = "nomailer-new:";

/// A stored calendar or address book.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: CollectionId,
    pub account: AccountId,
    pub kind: PimKind,
    pub remote_id: RemoteCollectionId,
    pub name: String,
    /// The server's colour.
    pub color: Option<String>,
    /// A colour the user chose that the server has not confirmed yet.
    pub pending_color: Option<String>,
    pub sort_order: i64,
    pub is_default: bool,
    pub is_visible: bool,
    pub may_write: bool,
    pub may_delete: bool,
    pub may_share: bool,
    /// Who the collection is shared with, as the server last said.
    pub share_with: Option<crate::share::ShareWith>,
    /// Share changes the user made that the server has not confirmed yet:
    /// principal to rights, `None` for a removal.
    pub pending_shares: std::collections::BTreeMap<String, Option<crate::share::Rights>>,
}

impl Collection {
    /// Who the collection is shared with as the user sees it: the server's
    /// list with the unconfirmed changes applied.
    #[must_use]
    pub fn effective_shares(&self) -> crate::share::ShareWith {
        let mut shares = self.share_with.clone().unwrap_or_default();
        for (principal, rights) in &self.pending_shares {
            match rights {
                Some(r) => {
                    shares.insert(principal.clone(), r.clone());
                }
                None => {
                    shares.remove(principal);
                }
            }
        }
        shares
    }

    /// The user created it and the server has not confirmed it yet
    /// (card ux-80).
    #[must_use]
    pub fn is_new(&self) -> bool {
        self.remote_id.0.starts_with(NEW_COLLECTION)
    }

    /// The colour to show: the user's unconfirmed choice, else the server's.
    #[must_use]
    pub fn effective_color(&self) -> Option<&str> {
        self.pending_color.as_deref().or(self.color.as_deref())
    }
}

/// Edits not yet confirmed by the server.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LocalPatch {
    /// Top-level properties to set; `null` removes one.
    pub properties: Map<String, Value>,
    /// The collections the object should be in, when the user changed them.
    pub collections: Option<Vec<CollectionId>>,
}

impl LocalPatch {
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.properties.is_empty() && self.collections.is_none()
    }
}

/// A stored event or contact card.
#[derive(Debug, Clone, PartialEq)]
pub struct StoredObject {
    pub id: ObjectId,
    pub account: AccountId,
    pub kind: PimKind,
    /// `None` until the server has created the object.
    pub remote_id: Option<RemoteObjectId>,
    pub uid: String,
    /// The body last received from or confirmed by the server; `None` for
    /// an object created locally and not confirmed yet.
    pub server: Option<Map<String, Value>>,
    pub patch: LocalPatch,
    /// Deleted locally; the destroy waits in the queue.
    pub deleted: bool,
    /// The collections it is in now, local edits included.
    pub collections: Vec<CollectionId>,
}

impl StoredObject {
    /// The body as the user sees it: the server's with the local patch on
    /// top.
    #[must_use]
    pub fn effective(&self) -> Map<String, Value> {
        apply_patch(self.server.as_ref(), &self.patch.properties)
    }
}

/// Values the store keeps next to the body so that it can select objects
/// without parsing JSON.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ObjectIndex {
    /// Event title or contact display name.
    pub title: String,
    /// Start of the earliest occurrence, in seconds since the Unix epoch.
    pub range_start: Option<i64>,
    /// End of the latest occurrence; `None` when the series has no end.
    pub range_end: Option<i64>,
    /// Lower-case text searched for contacts.
    pub search_text: String,
    /// For events: the lower-case addresses of the organizer and the
    /// participants, so that the events of a person are found from an index.
    pub participants: Vec<String>,
}

/// Computes the index of a body of the given kind.
#[must_use]
pub fn index(kind: PimKind, body: &Map<String, Value>) -> ObjectIndex {
    match kind {
        PimKind::Calendar => event::index(body),
        PimKind::Contacts => contact::index(body),
    }
}

/// `base` with `patch` applied: each key replaces the top-level property,
/// `null` removes it.
#[must_use]
pub fn apply_patch(
    base: Option<&Map<String, Value>>,
    patch: &Map<String, Value>,
) -> Map<String, Value> {
    let mut body = base.cloned().unwrap_or_default();
    for (key, value) in patch {
        if value.is_null() {
            body.remove(key);
        } else {
            body.insert(key.clone(), value.clone());
        }
    }
    body
}

/// The patch that turns `base` into `edited`, top-level properties only.
#[must_use]
pub fn diff(base: &Map<String, Value>, edited: &Map<String, Value>) -> Map<String, Value> {
    let mut patch = Map::new();
    for (key, value) in edited {
        if base.get(key) != Some(value) {
            patch.insert(key.clone(), value.clone());
        }
    }
    for key in base.keys() {
        if !edited.contains_key(key) {
            patch.insert(key.clone(), Value::Null);
        }
    }
    patch
}

/// A new `uid`: `urn:uuid:` and a random (version 4) UUID.
#[must_use]
pub fn new_uid<R: Random>(random: &R) -> String {
    let mut b = [0_u8; 16];
    random.fill_bytes(&mut b);
    b[6] = (b[6] & 0x0f) | 0x40;
    b[8] = (b[8] & 0x3f) | 0x80;
    let hex: String = b.iter().map(|x| format!("{x:02x}")).collect();
    format!(
        "urn:uuid:{}-{}-{}-{}-{}",
        &hex[0..8],
        &hex[8..12],
        &hex[12..16],
        &hex[16..20],
        &hex[20..32]
    )
}

/// The occurrences of the account's events that overlap `[from, until)`
/// (seconds since the Unix epoch), ordered by start. Floating and all-day
/// events are placed on the clock of `viewer_zone`, an IANA name; an unknown
/// name is read as UTC. Reads only the store (invariant 1). An event whose
/// body cannot be expanded is skipped.
///
/// # Errors
///
/// Fails if the store fails.
pub fn occurrences<S: PimStore>(
    store: &S,
    account: AccountId,
    from: i64,
    until: i64,
    viewer_zone: &str,
) -> Result<Vec<event::Occurrence>, StoreError> {
    let viewer = event::ViewerZone::named(viewer_zone, event::year_of(until).saturating_add(1));
    let mut out = Vec::new();
    for object in store.events_in_range(account, from, until)? {
        if let Ok(list) =
            event::occurrences_of(object.id, &object.effective(), from, until, &viewer)
        {
            out.extend(list);
        }
    }
    out.sort_by(|a, b| {
        (a.instance.start, a.instance.end, a.object).cmp(&(
            b.instance.start,
            b.instance.end,
            b.object,
        ))
    });
    Ok(out)
}

/// Contacts whose names, addresses or organizations contain every word of
/// `query`, for autocomplete. Reads only the store.
///
/// # Errors
///
/// Fails if the store fails.
pub fn search_contacts<S: PimStore>(
    store: &S,
    account: AccountId,
    query: &str,
    limit: u32,
) -> Result<Vec<(ObjectId, contact::ContactView)>, StoreError> {
    let words: Vec<String> = query
        .split_whitespace()
        .take(10)
        .map(str::to_lowercase)
        .collect();
    Ok(store
        .search_contacts(account, &words, limit)?
        .into_iter()
        .map(|o| (o.id, contact::view(&o.effective())))
        .collect())
}

/// The stored cards a group names as members; members not stored are left
/// out.
///
/// # Errors
///
/// Fails if the store fails.
pub fn group_members<S: PimStore>(
    store: &S,
    group: &StoredObject,
) -> Result<Vec<StoredObject>, StoreError> {
    let members = contact::view(&group.effective()).members;
    store.objects_by_uid(group.account, PimKind::Contacts, &members)
}

/// Where a recipient suggestion comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SuggestionKind {
    /// An address of a contact card.
    Contact,
    /// A contact group; `members` holds one address per member.
    Group,
    /// The sender of a stored email who is not a contact.
    Recent,
    /// A person in the organization's directory (card p4-21).
    Directory,
    /// A distribution list in the directory: one address the server
    /// expands (card p4-21).
    List,
}

/// One entry of the recipient autocomplete.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    pub kind: SuggestionKind,
    pub name: Option<String>,
    /// Empty for a group.
    pub email: String,
    /// Organization and the like, for the second line.
    pub detail: Option<String>,
    pub members: Vec<crate::backend::mail::EmailAddress>,
}

fn words_of(query: &str) -> Vec<String> {
    query
        .split_whitespace()
        .take(10)
        .map(str::to_lowercase)
        .collect()
}

/// The addresses in the store's From and To fields that match every word of
/// `query`, are not in `skip` (lower-case addresses) and were not dismissed,
/// most frequent first (card ux-95, D89). Works without calendars and
/// contacts, so the web shell offers it alone.
///
/// # Errors
///
/// Fails if the store fails.
pub fn suggest_recent<S: crate::shell::Store>(
    store: &S,
    account: AccountId,
    query: &str,
    skip: &[String],
    limit: usize,
) -> Result<Vec<Suggestion>, StoreError> {
    let words = words_of(query);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let dismissed: std::collections::HashMap<String, i64> =
        store.dismissed_suggestions(account)?.into_iter().collect();
    let mut found: Vec<_> = store
        .recent_correspondents(account, 2000)?
        .into_iter()
        .filter(|c| !skip.contains(&c.address.email.to_lowercase()))
        .filter(|c| {
            dismissed
                .get(&c.address.email.to_lowercase())
                .is_none_or(|at| c.last_at > *at)
        })
        .filter(|c| {
            let hay = format!(
                "{} {}",
                c.address.name.as_deref().unwrap_or(""),
                c.address.email
            )
            .to_lowercase();
            words.iter().all(|w| hay.contains(w.as_str()))
        })
        .collect();
    // Most written-to first, then newest; the sort is stable, so equal
    // entries keep the store's newest-first order.
    found.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| b.last_at.cmp(&a.last_at))
    });
    Ok(found
        .into_iter()
        .take(limit)
        .map(|c| Suggestion {
            kind: SuggestionKind::Recent,
            name: c.address.name,
            email: c.address.email,
            detail: None,
            members: Vec::new(),
        })
        .collect())
}

/// People and distribution lists of the directory serving `account` that
/// match every word and whose address is not in `skip` (card p4-21).
///
/// # Errors
///
/// Fails if the store fails.
pub fn suggest_directory<S: crate::shell::Store>(
    store: &S,
    account: AccountId,
    words: &[String],
    skip: &[String],
    limit: usize,
) -> Result<Vec<Suggestion>, StoreError> {
    use crate::directory;
    use crate::share::PrincipalKind;
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let dir = directory::directory_account(store, account)?;
    Ok(store
        .directory(dir)?
        .into_iter()
        .filter(|p| directory::is_recipient(p.kind) && directory::matches(p, words))
        .filter_map(|p| {
            let email = p.email.clone()?;
            if skip.contains(&email.to_lowercase()) {
                return None;
            }
            let list = p.kind == PrincipalKind::Group;
            Some(Suggestion {
                kind: if list {
                    SuggestionKind::List
                } else {
                    SuggestionKind::Directory
                },
                name: (!p.name.trim().is_empty()).then(|| p.name.clone()),
                email,
                detail: if list {
                    Some("Distribution list".to_owned())
                } else {
                    p.description.clone()
                },
                members: Vec::new(),
            })
        })
        .take(limit)
        .collect())
}

/// Recipient suggestions for `query`: contacts and groups first, then the
/// directory's people and distribution lists, then recent correspondents. `own` are the account's own addresses (lower
/// case), which are never suggested. Reads only the store (invariant 1).
///
/// # Errors
///
/// Fails if the store fails.
pub fn suggest_recipients<S: crate::shell::Store + PimStore>(
    store: &S,
    account: AccountId,
    query: &str,
    own: &[String],
    limit: usize,
) -> Result<Vec<Suggestion>, StoreError> {
    let words = words_of(query);
    if words.is_empty() {
        return Ok(Vec::new());
    }
    let mut out: Vec<Suggestion> = Vec::new();
    let mut skip: Vec<String> = own.to_vec();
    let limit_u32 = u32::try_from(limit).unwrap_or(u32::MAX);
    for object in store.search_contacts(account, &words, limit_u32.saturating_mul(2))? {
        let v = contact::view(&object.effective());
        let name = (!v.display_name.is_empty()).then(|| v.display_name.clone());
        let detail = v.organizations.first().cloned();
        if v.is_group {
            let members: Vec<_> = group_members(store, &object)?
                .iter()
                .filter_map(|m| {
                    let mv = contact::view(&m.effective());
                    Some(crate::backend::mail::EmailAddress {
                        name: (!mv.display_name.is_empty()).then(|| mv.display_name.clone()),
                        email: mv.emails.first()?.address.clone(),
                    })
                })
                .collect();
            if !members.is_empty() {
                out.push(Suggestion {
                    kind: SuggestionKind::Group,
                    name,
                    email: String::new(),
                    detail: Some(format!("Contact group, {} members", members.len())),
                    members,
                });
            }
            continue;
        }
        for e in &v.emails {
            skip.push(e.address.to_lowercase());
            if own.contains(&e.address.to_lowercase()) {
                continue;
            }
            out.push(Suggestion {
                kind: SuggestionKind::Contact,
                name: name.clone(),
                email: e.address.clone(),
                detail: detail.clone(),
                members: Vec::new(),
            });
        }
    }
    out.truncate(limit);
    if out.len() < limit {
        let more = suggest_directory(store, account, &words, &skip, limit - out.len())?;
        skip.extend(more.iter().map(|s| s.email.to_lowercase()));
        out.extend(more);
    }
    if out.len() < limit {
        out.extend(suggest_recent(
            store,
            account,
            query,
            &skip,
            limit - out.len(),
        )?);
    }
    Ok(out)
}

/// A string property of a JSON object.
pub(crate) fn text<'a>(body: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    body.get(key).and_then(Value::as_str)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    struct Fixed(u8);
    impl Random for Fixed {
        fn fill_bytes(&self, buf: &mut [u8]) {
            buf.fill(self.0);
        }
    }

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn patch_applies_and_diffs() {
        let base = map(json!({"title": "a", "description": "d", "keep": 1}));
        let edited = map(json!({"title": "b", "keep": 1, "new": true}));
        let patch = diff(&base, &edited);
        assert_eq!(
            Value::Object(patch.clone()),
            json!({"title": "b", "new": true, "description": null})
        );
        assert_eq!(apply_patch(Some(&base), &patch), edited);
        assert_eq!(
            apply_patch(None, &map(json!({"x": 1, "y": null}))),
            map(json!({"x": 1}))
        );
    }

    #[test]
    fn uids_are_version_4_uuids() {
        let uid = new_uid(&Fixed(0xff));
        assert_eq!(uid, "urn:uuid:ffffffff-ffff-4fff-bfff-ffffffffffff");
        assert_eq!(
            new_uid(&Fixed(0)),
            "urn:uuid:00000000-0000-4000-8000-000000000000"
        );
    }
}
