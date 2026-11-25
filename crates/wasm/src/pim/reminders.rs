//! Event reminders for the web bridge. The core decides which alerts are
//! due (`nomailer_core::pim::reminders`); this module supplies the clock and
//! the data shapes of the desktop's reminder commands
//! (`apps/desktop/src/reminders.rs`). The page asks on a timer and shows
//! what is due while the tab is open; nothing runs when it is closed. See
//! the architecture document, "P4: reminders in the web client".

use nomailer_core::backend::pim::PimKind;
use nomailer_core::followup::{self, FollowUpReminder};
use nomailer_core::model::{AccountId, EmailId};
use nomailer_core::pim::reminders::{self, Reminder, ReminderKey};
use nomailer_core::pim::{ObjectId, PimStore};
use nomailer_core::shell::{Clock, Store};
use serde::{Deserialize, Serialize};

use crate::app::{App, queue_error, store_error};

/// The longest a snooze may be, in seconds.
const MAX_SNOOZE_SECS: i64 = 7 * 24 * 3600;

/// What the page shows of one alert; the desktop's `ReminderDto`.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderDto {
    account_id: i64,
    event_id: i64,
    /// `None` for an event that does not repeat.
    recurrence_id: Option<String>,
    alert: String,
    /// When the alert was due, in milliseconds since the Unix epoch.
    fire_at: i64,
    start: i64,
    end: i64,
    all_day: bool,
    title: String,
    location: Option<String>,
    calendar: Option<String>,
    /// `followUp` for the reminder of a flagged message (card p4-23).
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    email_id: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sender: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<String>,
}

/// Names one alert, as the page got it from [`list_reminders`].
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReminderRef {
    event_id: i64,
    recurrence_id: Option<String>,
    alert: String,
    /// Milliseconds since the Unix epoch.
    fire_at: i64,
    /// For a snooze: when the alert shows again, in milliseconds.
    until: Option<i64>,
    /// Set for the follow-up reminder of a message.
    #[serde(default)]
    email_id: Option<i64>,
}

fn key_of(r: &ReminderRef) -> ReminderKey {
    ReminderKey {
        object: ObjectId(r.event_id),
        recurrence_id: r.recurrence_id.clone().unwrap_or_default(),
        alert: r.alert.clone(),
    }
}

fn dto(app: &App, account: AccountId, r: Reminder) -> ReminderDto {
    let calendar = app
        .store
        .collections(account, PimKind::Calendar)
        .ok()
        .and_then(|list| {
            list.into_iter()
                .find(|c| r.collections.contains(&c.id))
                .map(|c| c.name)
        });
    ReminderDto {
        account_id: account.0,
        event_id: r.key.object.0,
        recurrence_id: (!r.key.recurrence_id.is_empty()).then(|| r.key.recurrence_id.clone()),
        alert: r.key.alert,
        fire_at: r.fire_at.saturating_mul(1000),
        start: r.start.saturating_mul(1000),
        end: r.end.saturating_mul(1000),
        all_day: r.all_day,
        title: r.title,
        location: r.location,
        calendar,
        kind: None,
        email_id: None,
        sender: None,
        due: None,
    }
}

fn follow_up_dto(r: FollowUpReminder) -> ReminderDto {
    let at = r.remind_at.saturating_mul(1000);
    ReminderDto {
        account_id: r.account.0,
        event_id: 0,
        recurrence_id: None,
        alert: "followup".to_owned(),
        fire_at: at,
        start: at,
        end: at,
        all_day: false,
        title: r.subject.unwrap_or_default(),
        location: None,
        calendar: None,
        kind: Some("followUp"),
        email_id: Some(r.email.0),
        sender: r
            .from
            .into_iter()
            .next()
            .map(|a| a.name.filter(|n| !n.trim().is_empty()).unwrap_or(a.email)),
        due: r.due,
    }
}

/// The alerts that are due, across the accounts, oldest first. `zone` is
/// the viewer's IANA time zone, for floating and all-day events.
pub fn list_reminders<C: Clock>(
    app: &App,
    clock: &C,
    zone: &str,
) -> Result<Vec<ReminderDto>, String> {
    let mut all = Vec::new();
    for account in app.store.accounts().map_err(|e| store_error(&e))? {
        let list =
            reminders::due(&app.store, clock, account.id, zone).map_err(|e| store_error(&e))?;
        all.extend(list.into_iter().map(|r| (account.id, r)));
    }
    all.sort_by(|a, b| (a.1.fire_at, &a.1.key).cmp(&(b.1.fire_at, &b.1.key)));
    let mut out: Vec<ReminderDto> = all.into_iter().map(|(a, r)| dto(app, a, r)).collect();
    let follow =
        followup::due(&app.store, None, clock.now_unix_millis()).map_err(|e| store_error(&e))?;
    out.extend(follow.into_iter().map(follow_up_dto));
    out.sort_by_key(|r| r.fire_at);
    Ok(out)
}

/// Dismisses alerts: they do not show again unless the event changes.
pub fn dismiss_reminders<C: Clock>(
    app: &App,
    clock: &C,
    items: &[ReminderRef],
) -> Result<(), String> {
    for r in items {
        if let Some(email) = r.email_id {
            followup::dismiss(&app.store, clock, EmailId(email)).map_err(|e| queue_error(&e))?;
            continue;
        }
        reminders::dismiss(&app.store, &key_of(r), r.fire_at.div_euclid(1000))
            .map_err(|e| store_error(&e))?;
    }
    Ok(())
}

/// Hides alerts until the time each names, at most a week from now.
pub fn snooze_reminders<C: Clock>(
    app: &App,
    clock: &C,
    items: &[ReminderRef],
) -> Result<(), String> {
    let now = clock.now_unix_millis().div_euclid(1000);
    for r in items {
        let until = r
            .until
            .ok_or_else(|| "Choose how long to snooze.".to_owned())?
            .div_euclid(1000)
            .clamp(now, now + MAX_SNOOZE_SECS);
        if let Some(email) = r.email_id {
            followup::snooze(&app.store, clock, EmailId(email), until)
                .map_err(|e| queue_error(&e))?;
            continue;
        }
        reminders::snooze(&app.store, &key_of(r), r.fire_at.div_euclid(1000), until)
            .map_err(|e| store_error(&e))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pim::calendar::{EventInput, create_event};
    use crate::pim::testutil::{NOW, account, calendar_id};
    use crate::shell::BrowserClock;

    fn input(reminder: Option<i64>) -> EventInput {
        serde_json::from_value(serde_json::json!({
            "title": "Standup",
            "description": null,
            "location": null,
            "start": "2027-01-15T10:00:00",
            "end": "2027-01-15T10:30:00",
            "timeZone": "UTC",
            "allDay": false,
            "repeatChanged": true,
            "repeat": null,
            "reminderChanged": true,
            "reminderMinutes": reminder,
        }))
        .unwrap()
    }

    fn to_ref(r: &ReminderDto, until: Option<i64>) -> ReminderRef {
        ReminderRef {
            event_id: r.event_id,
            recurrence_id: r.recurrence_id.clone(),
            alert: r.alert.clone(),
            fire_at: r.fire_at,
            until,
            email_id: r.email_id,
        }
    }

    #[test]
    fn an_alert_is_due_dismissed_and_snoozed() {
        let (app, id) = account();
        let cal = calendar_id(&app, id);
        create_event(&app, id.0, cal, input(Some(15)), None).unwrap();
        // The 15-minute alert of a 10:00 event fired at 09:45, five minutes ago.
        let due = list_reminders(&app, &BrowserClock, "UTC").unwrap();
        assert_eq!(due.len(), 1);
        assert_eq!(due[0].title, "Standup");
        assert_eq!(due[0].calendar.as_deref(), Some("Calendar"));
        assert_eq!(due[0].fire_at, NOW - 5 * 60_000);

        // A snooze hides it until its time, then it comes back.
        let later = NOW + 10 * 60_000;
        snooze_reminders(&app, &BrowserClock, &[to_ref(&due[0], Some(later))]).unwrap();
        assert!(
            list_reminders(&app, &BrowserClock, "UTC")
                .unwrap()
                .is_empty()
        );
        crate::shell::tests::set_now(later + 1_000);
        let again = list_reminders(&app, &BrowserClock, "UTC").unwrap();
        assert_eq!(again.len(), 1);

        // Dismissed, it stays away.
        dismiss_reminders(&app, &BrowserClock, &[to_ref(&again[0], None)]).unwrap();
        assert!(
            list_reminders(&app, &BrowserClock, "UTC")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn nothing_is_due_before_the_alert_or_without_one() {
        let (app, id) = account();
        let cal = calendar_id(&app, id);
        create_event(&app, id.0, cal, input(Some(5)), None).unwrap();
        create_event(&app, id.0, cal, input(None), None).unwrap();
        // 09:50 is ten minutes early for the 5-minute alert.
        assert!(
            list_reminders(&app, &BrowserClock, "UTC")
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_snooze_needs_a_time() {
        let (app, id) = account();
        let cal = calendar_id(&app, id);
        create_event(&app, id.0, cal, input(Some(15)), None).unwrap();
        let due = list_reminders(&app, &BrowserClock, "UTC").unwrap();
        assert!(snooze_reminders(&app, &BrowserClock, &[to_ref(&due[0], None)]).is_err());
        // Nothing was stored by the refused snooze.
        assert_eq!(list_reminders(&app, &BrowserClock, "UTC").unwrap().len(), 1);
    }
}
