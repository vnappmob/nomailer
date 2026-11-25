//! Search over events, for the shared search of the title bar (card
//! p3-new-01). Reads only the local store (invariant 1).
//!
//! The store keeps no text index of events, so the stored events of the
//! account are read and matched in memory. Calendars are small next to
//! mailboxes; the cost is bounded by [`SCAN_LIMIT`].

use serde_json::{Map, Value};

use crate::model::AccountId;
use crate::shell::persistence::StoreError;

use super::event::{self, ViewerZone};
use super::{CollectionId, ObjectId, PimStore};
use crate::backend::pim::PimKind;

/// Most events read for one search.
pub const SCAN_LIMIT: usize = 20_000;

/// How far before and after `now` the occurrence shown for a hit is looked
/// for, in seconds (one year before, two years after).
const BEFORE: i64 = 365 * 24 * 3600;
const AFTER: i64 = 2 * 365 * 24 * 3600;

/// An event that matches a search, with the occurrence to show for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventHit {
    pub object: ObjectId,
    /// `None` for an event that does not repeat.
    pub recurrence_id: Option<String>,
    /// Seconds since the Unix epoch.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    pub location: Option<String>,
    pub collections: Vec<CollectionId>,
    /// The repeat pattern has no occurrence in the window around now.
    pub outside_window: bool,
}

/// Lower-case words of a search text, as the contact search takes them.
#[must_use]
pub fn words(text: &str) -> Vec<String> {
    text.split_whitespace()
        .take(10)
        .map(str::to_lowercase)
        .collect()
}

fn haystack(view: &event::EventView) -> String {
    let mut text = view.title.to_lowercase();
    for part in view
        .description
        .iter()
        .chain(view.locations.iter())
        .chain(view.organizer.iter())
    {
        text.push(' ');
        text.push_str(&part.to_lowercase());
    }
    for p in &view.participants {
        for part in p.name.iter().chain(p.email.iter()) {
            text.push(' ');
            text.push_str(&part.to_lowercase());
        }
    }
    text
}

/// The account's events whose title, description, location, organizer or
/// participants contain every word of `text`, ordered by the occurrence
/// shown: the first one that has not ended at `now`, else the latest one
/// before it. Returns at most `limit` hits and the number of matching
/// events. Events that cannot be read are skipped.
///
/// # Errors
///
/// Fails if the store fails.
pub fn search_events<S: PimStore>(
    store: &S,
    account: AccountId,
    text: &str,
    now: i64,
    viewer_zone: &str,
    limit: usize,
) -> Result<(Vec<EventHit>, usize), StoreError> {
    let words = words(text);
    if words.is_empty() {
        return Ok((Vec::new(), 0));
    }
    let from = now.saturating_sub(BEFORE);
    let until = now.saturating_add(AFTER);
    let viewer = ViewerZone::named(viewer_zone, event::year_of(until).saturating_add(1));
    let mut hits = Vec::new();
    for object in store
        .objects(account, PimKind::Calendar, None)?
        .into_iter()
        .take(SCAN_LIMIT)
    {
        let body: Map<String, Value> = object.effective();
        let view = event::view(&body);
        let hay = haystack(&view);
        if !words.iter().all(|w| hay.contains(w.as_str())) {
            continue;
        }
        let Ok(list) = event::occurrences_of(object.id, &body, from, until, &viewer) else {
            continue;
        };
        let upcoming = list.iter().find(|o| o.instance.end >= now);
        let chosen = upcoming.or_else(|| list.last());
        let (start, end, all_day, recurrence_id, title, location, outside_window) = match chosen {
            Some(o) => (
                o.instance.start,
                o.instance.end,
                o.instance.all_day,
                o.instance.recurrence_id.clone(),
                o.view.title.clone(),
                o.view.locations.first().cloned(),
                false,
            ),
            None => (0, 0, view.all_day, None, view.title.clone(), None, true),
        };
        hits.push(EventHit {
            object: object.id,
            recurrence_id,
            start,
            end,
            all_day,
            title,
            location,
            collections: object.collections.clone(),
            outside_window,
        });
    }
    let total = hits.len();
    // Events with an occurrence around now first, nearest to now first.
    hits.sort_by_key(|h| (h.outside_window, (h.start - now).abs(), h.object));
    hits.truncate(limit);
    Ok((hits, total))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn words_are_lower_case_and_limited() {
        assert_eq!(words("  Team  SYNC "), vec!["team", "sync"]);
        assert!(words("   ").is_empty());
        assert_eq!(words("a b c d e f g h i j k").len(), 10);
    }

    #[test]
    fn haystack_covers_title_location_and_people() {
        let body = serde_json::json!({
            "@type": "Event", "uid": "u", "title": "Planning",
            "start": "2027-03-01T09:00:00", "timeZone": "Etc/UTC", "duration": "PT1H",
            "locations": {"l": {"name": "Room Alpha"}},
            "participants": {"p": {"name": "Carol Example", "email": "carol@example.test",
                                   "roles": {"attendee": true}}}
        });
        let view = event::view(body.as_object().unwrap());
        let hay = haystack(&view);
        for w in ["planning", "alpha", "carol", "example.test"] {
            assert!(hay.contains(w), "{w}");
        }
    }
}
