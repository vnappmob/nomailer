//! Event reminders: the Reminders window and the system notifications.
//!
//! The core decides which alerts are due (`nomailer_core::pim::reminders`);
//! this module only supplies the clock, checks it on a timer, and shows the
//! result. A check runs every few seconds, also while the machine is offline,
//! and gathers alerts that came due while the app was closed. Nothing here
//! logs titles, locations or addresses.
//!
//! Follow-up reminders of flagged mail (card p4-23) share the window: the
//! core lists those whose time has come (`nomailer_core::followup::due`),
//! and Dismiss and Snooze change the message's keywords through the queue,
//! so they apply on every device.
//!
//! The Reminders window loads the same UI with `?window=reminders`; its
//! commands are granted in `capabilities/reminders.json`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use nomailer_core::backend::pim::PimKind;
use nomailer_core::followup::{self, FollowUpReminder};
use nomailer_core::model::{AccountId, EmailId};
use nomailer_core::pim::reminders::{self, Reminder, ReminderKey};
use nomailer_core::pim::{ObjectId, PimStore};
use nomailer_core::shell::{Clock, Store};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};

use crate::mail::{App, queue_error, store_error};
use crate::platform::SystemClock;

/// Label of the Reminders window.
pub const WINDOW: &str = "reminders";

/// Event sent to every window when the list of due reminders may have changed.
pub const CHANGED: &str = "reminders-changed";

/// Event sent to the main window to show an event.
pub const OPEN: &str = "reminder-open";

/// The longest a snooze may be, in seconds.
const MAX_SNOOZE_SECS: i64 = 7 * 24 * 3600;

/// At most this many notifications are shown for one check; the Reminders
/// window lists the rest.
const NOTIFICATIONS: usize = 3;

type AppState<'a> = State<'a, Arc<App>>;

/// Alerts already announced in this run, so that each is announced once;
/// follow-ups by email and reminder time.
#[derive(Default)]
pub struct Announced(Mutex<HashSet<Announcement>>, Mutex<HashSet<(i64, i64)>>);

type Announcement = (i64, ReminderKey, i64);

/// What the Reminders window shows of one alert.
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
    /// `followUp` for the reminder of a flagged message; absent for events.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    /// The flagged message, for a follow-up.
    #[serde(skip_serializing_if = "Option::is_none")]
    email_id: Option<i64>,
    /// The message's sender, for a follow-up.
    #[serde(skip_serializing_if = "Option::is_none")]
    sender: Option<String>,
    /// The follow-up's due date, `YYYY-MM-DD`.
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<String>,
}

/// Names one alert, as the UI got it from [`list_reminders`].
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
    /// Set for the follow-up reminder of a message; the other fields are
    /// then ignored.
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

fn zone() -> String {
    iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_owned())
}

/// The alerts that are due, across the accounts, oldest first.
fn collect(app: &App) -> Result<Vec<(AccountId, Reminder)>, String> {
    Ok(collect_and_next(app)?.0)
}

/// The due alerts, and the next time, in seconds, an event alert fires or
/// a snooze of one ends (card p2-37).
/// The due alerts of every account, and the next time anything fires.
type DueAndNext = (Vec<(AccountId, Reminder)>, Option<i64>);

fn collect_and_next(app: &App) -> Result<DueAndNext, String> {
    let zone = zone();
    let mut out = Vec::new();
    let mut next: Option<i64> = None;
    for account in app.store.accounts().map_err(|e| store_error(&e))? {
        let (list, at) = reminders::due_and_next(&app.store, &SystemClock, account.id, &zone)
            .map_err(|e| store_error(&e))?;
        out.extend(list.into_iter().map(|r| (account.id, r)));
        if let Some(at) = at {
            next = Some(next.map_or(at, |n| n.min(at)));
        }
    }
    out.sort_by(|a, b| (a.1.fire_at, &a.1.key).cmp(&(b.1.fire_at, &b.1.key)));
    Ok((out, next))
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

/// The follow-up reminders that are due, across the accounts.
fn follow_ups(app: &App) -> Result<Vec<FollowUpReminder>, String> {
    followup::due(&app.store, None, SystemClock.now_unix_millis()).map_err(|e| store_error(&e))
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

/// How many reminders of either kind are due.
fn count(app: &App) -> Result<usize, String> {
    Ok(collect(app)?.len() + follow_ups(app)?.len())
}

/// The alerts that are due now. Read by the Reminders window.
#[tauri::command]
pub fn list_reminders(app: AppState<'_>) -> Result<Vec<ReminderDto>, String> {
    let mut list: Vec<ReminderDto> = collect(&app)?
        .into_iter()
        .map(|(account, r)| dto(&app, account, r))
        .collect();
    list.extend(follow_ups(&app)?.into_iter().map(follow_up_dto));
    list.sort_by_key(|r| r.fire_at);
    Ok(list)
}

/// Dismisses alerts: they do not show again unless the event changes.
#[tauri::command]
pub fn dismiss_reminders(
    handle: AppHandle,
    app: AppState<'_>,
    items: Vec<ReminderRef>,
) -> Result<(), String> {
    for r in &items {
        if let Some(email) = r.email_id {
            followup::dismiss(&app.store, &SystemClock, EmailId(email))
                .map_err(|e| queue_error(&e))?;
            app.wake_queue();
            continue;
        }
        reminders::dismiss(&app.store, &key_of(r), r.fire_at.div_euclid(1000))
            .map_err(|e| store_error(&e))?;
    }
    changed(&handle, &app);
    Ok(())
}

/// Hides alerts until the time each names.
#[tauri::command]
pub fn snooze_reminders(
    handle: AppHandle,
    app: AppState<'_>,
    items: Vec<ReminderRef>,
) -> Result<(), String> {
    let now = SystemClock.now_unix_millis().div_euclid(1000);
    for r in &items {
        let until = r
            .until
            .ok_or_else(|| "Choose how long to snooze.".to_owned())?
            .div_euclid(1000)
            .clamp(now, now + MAX_SNOOZE_SECS);
        if let Some(email) = r.email_id {
            followup::snooze(&app.store, &SystemClock, EmailId(email), until)
                .map_err(|e| queue_error(&e))?;
            app.wake_queue();
            continue;
        }
        reminders::snooze(&app.store, &key_of(r), r.fire_at.div_euclid(1000), until)
            .map_err(|e| store_error(&e))?;
    }
    changed(&handle, &app);
    Ok(())
}

/// Opens the Reminders window with whatever is due, or tells that nothing is.
#[tauri::command]
pub fn show_reminders(handle: AppHandle, app: AppState<'_>) -> Result<usize, String> {
    let count = count(&app)?;
    if count > 0 {
        open_window(&handle, count);
        if let Some(window) = handle.get_webview_window(WINDOW) {
            let _ = window.set_focus();
        }
    }
    Ok(count)
}

/// Shows an event, or the message of a follow-up, in the main window.
#[tauri::command]
pub fn open_reminder_item(handle: AppHandle, item: ReminderRef) -> Result<(), String> {
    let main = handle
        .get_webview_window("main")
        .ok_or_else(|| "The main window is closed.".to_owned())?;
    let _ = main.unminimize();
    main.show().map_err(|e| e.to_string())?;
    main.set_focus().map_err(|e| e.to_string())?;
    handle
        .emit_to(
            "main",
            OPEN,
            serde_json::json!({
                "eventId": item.event_id,
                "recurrenceId": item.recurrence_id,
                "emailId": item.email_id,
            }),
        )
        .map_err(|e| e.to_string())
}

/// Tells the windows the list changed, updates the window title and closes
/// the window when nothing is due.
fn changed(handle: &AppHandle, app: &App) {
    // A dismissed or snoozed alert changes the next time to wait for.
    crate::due::nudge();
    let count = count(app).unwrap_or(0);
    if let Some(window) = handle.get_webview_window(WINDOW) {
        if count == 0 {
            let _ = window.close();
        } else {
            let _ = window.set_title(&title(count));
        }
    }
    let _ = handle.emit(CHANGED, count);
}

fn title(count: usize) -> String {
    if count == 1 {
        "1 Reminder".to_owned()
    } else {
        format!("{count} Reminders")
    }
}

/// Opens the Reminders window without taking the focus from what the user is
/// doing, or shows it if it is open already.
fn open_window(handle: &AppHandle, count: usize) {
    if let Some(window) = handle.get_webview_window(WINDOW) {
        let _ = window.set_title(&title(count));
        let _ = window.show();
        return;
    }
    let builder = WebviewWindowBuilder::new(
        handle,
        WINDOW,
        WebviewUrl::App("index.html?window=reminders".into()),
    )
    .title(title(count))
    .inner_size(600.0, 420.0)
    .min_inner_size(480.0, 320.0)
    .focused(false)
    .on_download(crate::native::on_download);
    let _ = builder.build();
}

/// The snooze choices of a system notification: action id, label, minutes
/// (0 means "when it starts").
const SNOOZES: &[(&str, &str, i64)] = &[
    ("snooze-5", "Snooze 5 minutes", 5),
    ("snooze-10", "Snooze 10 minutes", 10),
    ("snooze-start", "Snooze until it starts", 0),
    ("snooze-60", "Snooze 1 hour", 60),
];

/// The actions of an event reminder's notification, registered by
/// `os_notify` at start-up: the snooze choices of [`SNOOZES`], then Dismiss.
pub const CATEGORY: crate::os_notify::Category = (
    "reminder",
    &[
        ("snooze-5", "Snooze 5 minutes"),
        ("snooze-10", "Snooze 10 minutes"),
        ("snooze-start", "Snooze until it starts"),
        ("snooze-60", "Snooze 1 hour"),
        ("dismiss", "Dismiss"),
    ],
);

/// The snooze choices of [`SNOOZES`] in the menu of a Windows notification
/// (`win_toast.rs`), under the title "Snooze for".
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const MENU: &[(&str, &str)] = &[
    ("snooze-5", "5 minutes"),
    ("snooze-10", "10 minutes"),
    ("snooze-start", "Until it starts"),
    ("snooze-60", "1 hour"),
];

/// The other button of that notification.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
pub const DISMISS: (&str, &str) = ("dismiss", "Dismiss");

/// What a response to a reminder notification asks for.
#[derive(Debug, PartialEq, Eq)]
enum Response {
    Dismiss(ReminderKey, i64),
    /// The key, the alert's time and the end of the snooze, in seconds.
    Snooze(ReminderKey, i64, i64),
    /// A click on the notification: show what is due.
    Open,
}

/// Reads a response from the action id and the notification's `extra`
/// data; `None` for a notification that is not an event reminder.
fn response(
    action: &str,
    extra: &HashMap<String, serde_json::Value>,
    now_ms: i64,
) -> Option<Response> {
    let (Some(event), Some(alert), Some(fire)) = (
        extra.get("eventId").and_then(serde_json::Value::as_i64),
        extra.get("alert").and_then(serde_json::Value::as_str),
        extra.get("fireAt").and_then(serde_json::Value::as_i64),
    ) else {
        return None;
    };
    let item = ReminderRef {
        event_id: event,
        recurrence_id: extra
            .get("recurrenceId")
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        alert: alert.to_owned(),
        fire_at: fire,
        until: None,
        email_id: None,
    };
    let fire = fire.div_euclid(1000);
    if action == "dismiss" {
        return Some(Response::Dismiss(key_of(&item), fire));
    }
    if let Some((_, _, minutes)) = SNOOZES.iter().find(|(a, _, _)| *a == action) {
        let start = extra
            .get("start")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(now_ms);
        let until = if *minutes == 0 {
            start.max(now_ms)
        } else {
            now_ms + minutes * 60_000
        };
        return Some(Response::Snooze(
            key_of(&item),
            fire,
            until.div_euclid(1000),
        ));
    }
    (action == crate::os_notify::TAP).then_some(Response::Open)
}

/// Handles a response to a reminder notification: Dismiss, a snooze choice,
/// or the notification itself (shows the Reminders window). Called by
/// `os_notify` for every notification; others are left alone.
pub fn on_response(handle: &AppHandle, action: &str, extra: &HashMap<String, serde_json::Value>) {
    let Some(response) = response(action, extra, SystemClock.now_unix_millis()) else {
        return;
    };
    let Some(app) = handle.try_state::<Arc<App>>() else {
        return;
    };
    match response {
        Response::Dismiss(key, fire) => {
            let _ = reminders::dismiss(&app.store, &key, fire);
        }
        Response::Snooze(key, fire, until) => {
            let _ = reminders::snooze(&app.store, &key, fire, until);
        }
        Response::Open => {
            let count = count(&app).unwrap_or(0);
            if count > 0 {
                open_window(handle, count);
            }
            return;
        }
    }
    changed(handle, &app);
}

/// Announces follow-up reminders that came due since the last check, with
/// a notification each (no actions: the window has them); `true` when one
/// was new.
fn announce_follow_ups(
    handle: &AppHandle,
    announced: &Announced,
    due: &[FollowUpReminder],
) -> bool {
    let mut seen = announced.1.lock().unwrap_or_else(PoisonError::into_inner);
    let current: HashSet<(i64, i64)> = due.iter().map(|r| (r.email.0, r.remind_at)).collect();
    let fresh: Vec<&FollowUpReminder> = due
        .iter()
        .filter(|r| !seen.contains(&(r.email.0, r.remind_at)))
        .collect();
    *seen = current;
    drop(seen);
    for r in fresh.iter().take(NOTIFICATIONS) {
        crate::os_notify::post(
            handle,
            crate::os_notify::Post {
                title: r.subject.as_deref().unwrap_or("(no subject)").to_owned(),
                body: "Follow up".to_owned(),
                ..Default::default()
            },
        );
    }
    !fresh.is_empty()
}

fn announce(handle: &AppHandle, app: &App, due: &[(AccountId, Reminder)]) {
    let Some(announced) = handle.try_state::<Announced>() else {
        return;
    };
    let follow = follow_ups(app).unwrap_or_default();
    if announce_follow_ups(handle, &announced, &follow) {
        let total = due.len() + follow.len();
        open_window(handle, total);
        let _ = handle.emit(CHANGED, total);
    }
    let mut seen = announced.0.lock().unwrap_or_else(PoisonError::into_inner);
    let current: HashSet<Announcement> = due
        .iter()
        .map(|(a, r)| (a.0, r.key.clone(), r.snoozed_until.unwrap_or(r.fire_at)))
        .collect();
    let fresh: Vec<&(AccountId, Reminder)> = due
        .iter()
        .filter(|(a, r)| {
            !seen.contains(&(a.0, r.key.clone(), r.snoozed_until.unwrap_or(r.fire_at)))
        })
        .collect();
    *seen = current;
    drop(seen);
    if fresh.is_empty() {
        return;
    }
    for (_, r) in fresh.iter().take(NOTIFICATIONS) {
        let when = describe_when(r);
        let body = match &r.location {
            Some(l) => format!("{when} · {l}"),
            None => when,
        };
        crate::os_notify::post(
            handle,
            crate::os_notify::Post {
                title: r.title.clone(),
                body,
                category: Some(CATEGORY.0),
                extra: post_extra(r),
            },
        );
    }
    let total = due.len() + follow.len();
    open_window(handle, total);
    let _ = handle.emit(CHANGED, total);
}

/// The ids an event reminder's notification carries, read back by
/// [`response`].
fn post_extra(r: &Reminder) -> serde_json::Map<String, serde_json::Value> {
    let mut extra = serde_json::Map::new();
    extra.insert("eventId".to_owned(), r.key.object.0.into());
    extra.insert(
        "recurrenceId".to_owned(),
        r.key.recurrence_id.clone().into(),
    );
    extra.insert("alert".to_owned(), r.key.alert.clone().into());
    extra.insert("fireAt".to_owned(), r.fire_at.saturating_mul(1000).into());
    extra.insert("start".to_owned(), r.start.saturating_mul(1000).into());
    extra
}

/// "In 15 minutes", "Now" or "4 hours ago", from the alert to the start.
fn describe_when(r: &Reminder) -> String {
    let now = SystemClock.now_unix_millis().div_euclid(1000);
    let minutes = (r.start - now).div_euclid(60);
    match minutes {
        m if m >= 120 => format!("In {} hours", m / 60),
        m if m >= 60 => "In 1 hour".to_owned(),
        m if m > 1 => format!("In {m} minutes"),
        1 => "In 1 minute".to_owned(),
        0 => "Now".to_owned(),
        m if m > -60 => format!("Started {} minutes ago", -m),
        m => format!("Started {} hours ago", -m / 60),
    }
}

/// Starts the check that announces due alerts.
pub fn start(handle: AppHandle, app: Arc<App>) {
    let woken = crate::due::register();
    std::thread::spawn(move || {
        // Waits until the next alert, follow-up reminder or end of a
        // snooze instead of reading the store on a timer (card p2-37).
        crate::due::run(
            &woken,
            || SystemClock.now_unix_millis(),
            || {
                let now = SystemClock.now_unix_millis();
                let Ok((due, next)) = collect_and_next(&app) else {
                    // The store failed: tried again a minute later.
                    return Some(now + crate::due::SLICE_MS);
                };
                announce(&handle, &app, &due);
                let follow = followup::next(&app.store, now).ok().flatten();
                [next, follow]
                    .into_iter()
                    .flatten()
                    .min()
                    .map(|at| at.saturating_mul(1000))
            },
        );
    });
}

#[cfg(test)]
mod tests {
    use nomailer_core::pim::CollectionId;

    use super::*;

    fn reminder() -> Reminder {
        Reminder {
            key: ReminderKey {
                object: ObjectId(5),
                recurrence_id: "2027-01-04T09:00:00".into(),
                alert: "a1".into(),
            },
            fire_at: 1_000,
            snoozed_until: None,
            start: 1_900,
            end: 3_700,
            all_day: false,
            title: "Synthetic meeting".into(),
            location: None,
            collections: vec![CollectionId(1)],
        }
    }

    fn extra(r: &Reminder) -> HashMap<String, serde_json::Value> {
        post_extra(r).into_iter().collect()
    }

    #[test]
    fn the_notification_offers_every_snooze_then_dismiss() {
        let ids: Vec<&str> = CATEGORY.1.iter().map(|(id, _)| *id).collect();
        let mut expected: Vec<&str> = SNOOZES.iter().map(|(id, _, _)| *id).collect();
        expected.push("dismiss");
        assert_eq!(ids, expected);
        for ((id, label), (sid, slabel, _)) in CATEGORY.1.iter().zip(SNOOZES) {
            assert_eq!((id, label), (sid, slabel));
        }
        // The Windows menu offers the same times, and the same Dismiss.
        let menu: Vec<&str> = MENU.iter().map(|(id, _)| *id).collect();
        assert_eq!(menu, expected[..menu.len()]);
        assert_eq!(menu.len(), SNOOZES.len());
        assert_eq!(CATEGORY.1.last(), Some(&DISMISS));
    }

    #[test]
    fn dismiss_and_snooze_route_to_the_alert_they_name() {
        let r = reminder();
        let now = 1_200_000;
        assert_eq!(
            response("dismiss", &extra(&r), now),
            Some(Response::Dismiss(r.key.clone(), 1_000))
        );
        assert_eq!(
            response("snooze-10", &extra(&r), now),
            Some(Response::Snooze(r.key.clone(), 1_000, 1_800))
        );
        // Until it starts: the start, or now once it has started.
        assert_eq!(
            response("snooze-start", &extra(&r), now),
            Some(Response::Snooze(r.key.clone(), 1_000, 1_900))
        );
        assert_eq!(
            response("snooze-start", &extra(&r), 2_000_000),
            Some(Response::Snooze(r.key.clone(), 1_000, 2_000))
        );
        assert_eq!(response("tap", &extra(&r), now), Some(Response::Open));
        assert_eq!(response("unknown", &extra(&r), now), None);
    }

    #[test]
    fn other_notifications_are_left_alone() {
        let mut mail = HashMap::new();
        mail.insert("mailAccount".to_owned(), serde_json::json!(1));
        mail.insert("mailFolder".to_owned(), serde_json::json!(2));
        assert_eq!(response("tap", &mail, 0), None);
        assert_eq!(response("dismiss", &HashMap::new(), 0), None);
    }
}
