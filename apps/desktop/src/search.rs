//! Search across calendar and contacts for the shared search of the title
//! bar (card p3-new-01). Mail is searched by `search_local` and
//! `search_server`. Reads only the local store (invariant 1).

use std::sync::Arc;

use nomailer_core::model::AccountId;
use nomailer_core::pim::PimStore;
use nomailer_core::pim::contact;
use nomailer_core::pim::search::{EventHit, search_events, words};
use nomailer_core::shell::Clock;
use serde::Serialize;
use tauri::State;

use crate::mail::{App, store_error};
use crate::platform::SystemClock;

/// Hits shown per kind; the totals say how many matched.
const SHOWN: usize = 8;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EventHitDto {
    event_id: i64,
    recurrence_id: Option<String>,
    /// Milliseconds since the Unix epoch.
    start: i64,
    end: i64,
    all_day: bool,
    title: String,
    location: Option<String>,
    calendar_ids: Vec<i64>,
    /// The event has no occurrence in the year before or the two years after now.
    outside_window: bool,
}

impl From<EventHit> for EventHitDto {
    fn from(h: EventHit) -> Self {
        Self {
            event_id: h.object.0,
            recurrence_id: h.recurrence_id,
            start: h.start.saturating_mul(1000),
            end: h.end.saturating_mul(1000),
            all_day: h.all_day,
            title: h.title,
            location: h.location,
            calendar_ids: h.collections.iter().map(|c| c.0).collect(),
            outside_window: h.outside_window,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ContactHitDto {
    id: i64,
    name: String,
    /// The first address, or the organization.
    subtitle: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PimSearchDto {
    events: Vec<EventHitDto>,
    event_total: usize,
    contacts: Vec<ContactHitDto>,
    contact_total: usize,
}

/// Events and contact cards of the account that match every word of `query`.
#[tauri::command]
pub fn search_pim(
    app: State<'_, Arc<App>>,
    account_id: i64,
    query: String,
    zone: String,
) -> Result<PimSearchDto, String> {
    let account = AccountId(account_id);
    let now = SystemClock.now_unix_millis() / 1000;
    let (events, event_total) = search_events(&app.store, account, &query, now, &zone, SHOWN)
        .map_err(|e| store_error(&e))?;
    let words = words(&query);
    let cards = if words.is_empty() {
        Vec::new()
    } else {
        app.store
            .search_contacts(account, &words, 5000)
            .map_err(|e| store_error(&e))?
    };
    let mut contacts = Vec::new();
    let mut contact_total = 0;
    for o in cards {
        let v = contact::view(&o.effective());
        if v.is_group {
            continue;
        }
        contact_total += 1;
        if contacts.len() < SHOWN {
            let subtitle = v
                .emails
                .first()
                .map(|e| e.address.clone())
                .or_else(|| v.organizations.first().cloned())
                .unwrap_or_default();
            contacts.push(ContactHitDto {
                id: o.id.0,
                name: v.display_name,
                subtitle,
            });
        }
    }
    Ok(PimSearchDto {
        events: events.into_iter().map(Into::into).collect(),
        event_total,
        contacts,
        contact_total,
    })
}
