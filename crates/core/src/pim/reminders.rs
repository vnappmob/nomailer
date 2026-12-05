//! Event reminders: which alerts have come due, and dismissing or
//! snoozing them.
//!
//! The alerts are the events' own (`alerts` in JSCalendar), expanded over
//! the occurrences of every event. The decision "has it come due" reads the
//! time from the [`Clock`] the shell supplies (invariant 3). Dismissing and
//! snoozing are kept in the local store only: they change no event and send
//! nothing to the server. See the architecture document, "P3: reminders".

use serde_json::{Map, Value};

use super::edit::{civil_seconds, duration_seconds};
use super::event::{self, Alert, ViewerZone};
use super::{CollectionId, ObjectId, PimStore};
use crate::model::AccountId;
use crate::shell::Clock;
use crate::shell::persistence::StoreError;

/// How long after its time an alert still shows if nobody saw it, in
/// seconds: events from the days the app was closed are gathered, those from
/// last month are not.
pub const LOOKBACK_SECS: i64 = 24 * 3600;

/// How far ahead occurrences are read, in seconds. An alert may fire up to
/// this long before its event starts.
pub const LOOKAHEAD_SECS: i64 = 14 * 24 * 3600;

/// How far back occurrences are read, so that an alert that was snoozed
/// still finds its occurrence.
const SNOOZE_REACH_SECS: i64 = 3 * 24 * 3600;

/// Identifies one alert of one occurrence.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ReminderKey {
    pub object: ObjectId,
    /// Empty for an event that does not repeat.
    pub recurrence_id: String,
    /// The alert's key in the event.
    pub alert: String,
}

/// What the user did with an alert at a given fire time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReminderState {
    /// The fire time the choice was made for. Moving the event or changing
    /// its alert changes the fire time and so brings the alert back.
    pub fire_at: i64,
    pub dismissed: bool,
    /// Seconds; the alert shows again from then on.
    pub snooze_until: Option<i64>,
}

/// An alert that has come due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reminder {
    pub key: ReminderKey,
    /// When the alert was due, in seconds since the Unix epoch.
    pub fire_at: i64,
    /// When it shows again after a snooze; `None` if it was never snoozed.
    pub snoozed_until: Option<i64>,
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub title: String,
    pub location: Option<String>,
    pub collections: Vec<CollectionId>,
}

/// When an alert of an occurrence fires, in seconds: its offset from the
/// start or the end, or its absolute time. `None` for an alert the core
/// cannot place.
#[must_use]
pub fn fire_time(alert: &Alert, start: i64, end: i64) -> Option<i64> {
    if let Some(at) = &alert.at {
        // An absolute trigger is a UTC date-time.
        return civil_seconds(at);
    }
    let offset = duration_seconds(alert.offset.as_deref()?)?;
    Some(if alert.relative_to_end { end } else { start } + offset)
}

fn recurrence_key(id: Option<&String>) -> String {
    id.cloned().unwrap_or_default()
}

/// The alerts of the account's events that have come due and not been
/// dismissed, oldest first. `zone` is the IANA zone floating and all-day
/// events are placed on.
///
/// # Errors
///
/// Fails if the store fails.
pub fn due<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    zone: &str,
) -> Result<Vec<Reminder>, StoreError> {
    Ok(due_and_next(store, clock, account, zone)?.0)
}

/// [`due`], and the earliest time after now at which its answer changes by
/// the clock alone (an alert that fires, a snooze that ends), in seconds;
/// `None` when no alert of the read window is still to come. A shell waits
/// until then instead of checking on a timer (card p2-37). Occurrences
/// beyond [`LOOKAHEAD_SECS`] are not read, so the shell asks again before
/// that much time has passed.
///
/// # Errors
///
/// Fails if the store fails.
pub fn due_and_next<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    zone: &str,
) -> Result<(Vec<Reminder>, Option<i64>), StoreError> {
    let now = clock.now_unix_millis().div_euclid(1000);
    let mut next: Option<i64> = None;
    let mut later = |at: i64| next = Some(next.map_or(at, |n: i64| n.min(at)));
    let from = now - SNOOZE_REACH_SECS;
    let until = now + LOOKAHEAD_SECS;
    let viewer = ViewerZone::named(zone, event::year_of(until).saturating_add(1));
    let states = store.reminder_states(account)?;
    let mut out = Vec::new();
    for object in store.events_in_range(account, from, until)? {
        let body: Map<String, Value> = object.effective();
        // An event the core cannot read is skipped, as in the views.
        let Ok(occurrences) = event::occurrences_of(object.id, &body, from, until, &viewer) else {
            continue;
        };
        for o in occurrences {
            for alert in &o.view.alerts {
                let Some(fire_at) = fire_time(alert, o.instance.start, o.instance.end) else {
                    continue;
                };
                let key = ReminderKey {
                    object: object.id,
                    recurrence_id: recurrence_key(o.instance.recurrence_id.as_ref()),
                    alert: alert.key.clone(),
                };
                let state = states.get(&key).filter(|s| s.fire_at == fire_at);
                let mut snoozed_until = None;
                match state {
                    Some(s) if s.dismissed => continue,
                    Some(s) => {
                        if let Some(until) = s.snooze_until {
                            if until > now {
                                later(until);
                                continue;
                            }
                            snoozed_until = Some(until);
                        }
                    }
                    None => {
                        if fire_at > now {
                            later(fire_at);
                            continue;
                        }
                        if fire_at < now - LOOKBACK_SECS {
                            continue;
                        }
                    }
                }
                out.push(Reminder {
                    key,
                    fire_at,
                    snoozed_until,
                    start: o.instance.start,
                    end: o.instance.end,
                    all_day: o.instance.all_day,
                    title: o.view.title.clone(),
                    location: o.view.locations.first().cloned(),
                    collections: object.collections.clone(),
                });
            }
        }
    }
    out.sort_by(|a, b| (a.fire_at, &a.key).cmp(&(b.fire_at, &b.key)));
    Ok((out, next))
}

/// Dismisses an alert: it does not show again unless the event or its alert
/// changes.
///
/// # Errors
///
/// Fails if the store fails.
pub fn dismiss<S: PimStore>(store: &S, key: &ReminderKey, fire_at: i64) -> Result<(), StoreError> {
    store.set_reminder_state(
        key,
        &ReminderState {
            fire_at,
            dismissed: true,
            snooze_until: None,
        },
    )
}

/// Hides an alert until `until` (seconds), when it shows again.
///
/// # Errors
///
/// Fails if the store fails.
pub fn snooze<S: PimStore>(
    store: &S,
    key: &ReminderKey,
    fire_at: i64,
    until: i64,
) -> Result<(), StoreError> {
    store.set_reminder_state(
        key,
        &ReminderState {
            fire_at,
            dismissed: false,
            snooze_until: Some(until),
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn alert(offset: Option<&str>, end: bool, at: Option<&str>) -> Alert {
        Alert {
            key: "1".into(),
            offset: offset.map(str::to_owned),
            relative_to_end: end,
            at: at.map(str::to_owned),
            action: "display".into(),
        }
    }

    #[test]
    fn an_offset_is_taken_from_the_start_or_the_end() {
        assert_eq!(
            fire_time(&alert(Some("-PT15M"), false, None), 10_000, 20_000),
            Some(9_100)
        );
        assert_eq!(
            fire_time(&alert(Some("PT0S"), false, None), 10_000, 20_000),
            Some(10_000)
        );
        assert_eq!(
            fire_time(&alert(Some("-PT5M"), true, None), 10_000, 20_000),
            Some(19_700)
        );
    }

    #[test]
    fn an_absolute_trigger_is_a_utc_time() {
        let t = fire_time(&alert(None, false, Some("1970-01-02T00:00:00Z")), 0, 0);
        assert_eq!(t, Some(86_400));
    }

    #[test]
    fn an_alert_without_a_time_does_not_fire() {
        assert_eq!(fire_time(&alert(None, false, None), 0, 0), None);
        assert_eq!(fire_time(&alert(Some("P1Y"), false, None), 0, 0), None);
    }
}
