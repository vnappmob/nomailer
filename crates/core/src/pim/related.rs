//! What the store holds about a contact: the latest messages to or from the
//! card's addresses and the events it is part of (card p4-12). Both read only
//! the store (invariant 1), by address, from indexes.

use serde_json::{Map, Value};

use crate::backend::pim::PimKind;
use crate::model::{AccountId, EmailListItem};
use crate::shell::Store;
use crate::shell::persistence::StoreError;

use super::event::{self, ViewerZone};
use super::search::EventHit;
use super::{ObjectId, PimStore, contact};

/// How far after `now` the next occurrence of a repeating event is looked
/// for, in seconds (two years).
const AHEAD: i64 = 2 * 365 * 24 * 3600;
/// Most events read before the nearest are chosen.
const EVENT_SCAN: u32 = 500;

/// The addresses of a contact card, lower case, each once. Empty for a
/// group or an unknown card.
///
/// # Errors
///
/// Fails if the store fails.
pub fn contact_addresses<S: PimStore>(
    store: &S,
    contact: ObjectId,
) -> Result<(AccountId, Vec<String>), StoreError> {
    let Some(object) = store.object(contact)? else {
        return Ok((AccountId(0), Vec::new()));
    };
    let view = contact::view(&object.effective());
    if object.kind != PimKind::Contacts || view.is_group {
        return Ok((object.account, Vec::new()));
    }
    let mut out: Vec<String> = Vec::new();
    for e in &view.emails {
        let a = e.address.trim().to_lowercase();
        if !a.is_empty() && !out.contains(&a) {
            out.push(a);
        }
    }
    Ok((object.account, out))
}

/// The newest `limit` messages sent from or to the card's addresses.
///
/// # Errors
///
/// Fails if the store fails.
pub fn recent_mail<S: Store + PimStore>(
    store: &S,
    contact: ObjectId,
    limit: u32,
) -> Result<Vec<EmailListItem>, StoreError> {
    let (account, addresses) = contact_addresses(store, contact)?;
    store.emails_with_addresses(account, &addresses, limit)
}

/// The next occurrence, at or after `now` (seconds since the Unix epoch),
/// of each event that has the card's address as organizer or participant,
/// nearest first, at most `limit`. An event with no occurrence in the next
/// two years, or that cannot be read, is left out.
///
/// # Errors
///
/// Fails if the store fails.
pub fn upcoming_events<S: PimStore>(
    store: &S,
    contact: ObjectId,
    now: i64,
    viewer_zone: &str,
    limit: usize,
) -> Result<Vec<EventHit>, StoreError> {
    let (account, addresses) = contact_addresses(store, contact)?;
    let until = now.saturating_add(AHEAD);
    let viewer = ViewerZone::named(viewer_zone, event::year_of(until).saturating_add(1));
    let mut hits = Vec::new();
    for object in store.events_with_participants(account, &addresses, now, EVENT_SCAN)? {
        let body: Map<String, Value> = object.effective();
        let Ok(list) = event::occurrences_of(object.id, &body, now, until, &viewer) else {
            continue;
        };
        let Some(o) = list.iter().find(|o| o.instance.end >= now) else {
            continue;
        };
        hits.push(EventHit {
            object: object.id,
            recurrence_id: o.instance.recurrence_id.clone(),
            start: o.instance.start,
            end: o.instance.end,
            all_day: o.instance.all_day,
            title: o.view.title.clone(),
            location: o.view.locations.first().cloned(),
            collections: object.collections.clone(),
            outside_window: false,
        });
    }
    hits.sort_by_key(|h| (h.start, h.object));
    hits.truncate(limit);
    Ok(hits)
}
