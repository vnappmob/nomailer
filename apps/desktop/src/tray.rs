//! The tray icon: the menu bar item on macOS, the notification area icon on
//! Windows, the tray icon on Linux (card ux-107, D102; architecture
//! document, "Tray").
//!
//! A worker thread of its own reads a snapshot of the local store, turns it
//! into the menu's items with `tray_model::model` and replaces the native
//! menu and the icon when they changed. While the icon is shown, closing the
//! main window hides it, so the app keeps syncing and notifying.

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::backend::pim::PimKind;
use nomailer_core::model::{AccountId, ListSort, ReadFilter, UnifiedView};
use nomailer_core::pim::PimStore;
use nomailer_core::pim::event::{self, ShowAs, ViewerZone};
use nomailer_core::shell::{Clock, Store};
use serde::Serialize;
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Emitter, Listener, Manager, WebviewWindow, Wry};

use crate::mail::App;
use crate::platform::SystemClock;
use crate::tray_menu::{image, native_menu};
use crate::tray_model::{
    self, AccountLine, Action, Icon, Item, Meeting, MessageLine, Platform, Snapshot,
};

/// The tray icon's id.
const TRAY_ID: &str = "nomailer";
/// The event the main window receives for a tray command (bridge
/// `onTrayCommand`).
pub const COMMAND_EVENT: &str = "tray-command";
/// Changes closer together than this make one rebuild.
const SETTLE: Duration = Duration::from_millis(500);
/// The longest wait between two rebuilds, so "Today" follows the clock.
const TICK_SECS: i64 = 60;
/// The key of the first-close notification's `extra` data.
const KEY_OPEN_MAIN: &str = "openMain";

/// The colours an account can have, `--cal-1` to `--cal-8` of the light
/// theme (`ui/src/app.css`).
const PALETTE: [[u8; 3]; 8] = [
    [0x0f, 0x76, 0x6e],
    [0x4f, 0x5b, 0xd5],
    [0xb4, 0x53, 0x09],
    [0xbe, 0x18, 0x5d],
    [0x6d, 0x28, 0xd9],
    [0x03, 0x69, 0xa1],
    [0x4d, 0x7c, 0x0f],
    [0x57, 0x53, 0x4e],
];

/// Wakes the worker; `None` until it runs.
static WAKE: Mutex<Option<Sender<()>>> = Mutex::new(None);
/// Syncs running now.
static SYNCING: AtomicUsize = AtomicUsize::new(0);
/// Accounts whose last sync was refused at sign-in.
static SIGN_IN: Mutex<BTreeSet<i64>> = Mutex::new(BTreeSet::new());
/// What the main window reports: offline, and a 12-hour clock.
static UI: Mutex<(bool, bool)> = Mutex::new((false, false));
/// The tray icon while it is shown, and what it shows. Only the worker
/// takes this lock: it holds it while Tauri sets the menu on the main
/// thread, so code on the main thread reads [`VISIBLE`] instead.
static SHOWN: Mutex<Option<Shown>> = Mutex::new(None);
/// Whether the icon is shown now.
static VISIBLE: AtomicBool = AtomicBool::new(false);

struct Shown {
    icon: tauri::tray::TrayIcon<Wry>,
    items: Vec<Item>,
    picture: Icon,
    tooltip: String,
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Marks the menu stale: the worker reads the store again shortly.
pub fn nudge() {
    if let Some(tx) = lock(&WAKE).as_ref() {
        let _ = tx.send(());
    }
}

/// Counts a running sync while it lives.
pub struct SyncRunning;

impl SyncRunning {
    pub fn start() -> Self {
        SYNCING.fetch_add(1, Ordering::SeqCst);
        nudge();
        Self
    }
}

impl Drop for SyncRunning {
    fn drop(&mut self) {
        SYNCING.fetch_sub(1, Ordering::SeqCst);
        nudge();
    }
}

/// Records how an account's sync ended: refused at sign-in or not.
pub fn note_sign_in(account: AccountId, refused: bool) {
    let changed = {
        let mut set = lock(&SIGN_IN);
        if refused {
            set.insert(account.0)
        } else {
            set.remove(&account.0)
        }
    };
    if changed {
        nudge();
    }
}

fn platform() -> Platform {
    Platform::current()
}

/// Starts the worker and the listeners that nudge it.
pub fn start(handle: &AppHandle, app: Arc<App>) {
    let (tx, rx) = mpsc::channel();
    *lock(&WAKE) = Some(tx);
    for name in [
        crate::push::MAIL_CHANGED,
        crate::push::PIM_CHANGED,
        crate::mail::ACCOUNTS_CHANGED,
    ] {
        handle.listen_any(name, |_| nudge());
    }
    let handle = handle.clone();
    let spawned = std::thread::Builder::new()
        .name("tray".to_owned())
        .spawn(move || run(&handle, &app, &rx));
    if let Err(e) = spawned {
        crate::logging::warn("tray", &format!("cannot start: {e}"));
    }
    nudge();
}

fn run(handle: &AppHandle, app: &App, rx: &Receiver<()>) {
    let mut wait = Duration::ZERO;
    loop {
        match rx.recv_timeout(wait) {
            Ok(()) => {
                // A burst of changes makes one rebuild.
                std::thread::sleep(SETTLE);
                while rx.try_recv().is_ok() {}
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
        let next = refresh(handle, app);
        wait = Duration::from_secs(u64::try_from(next.clamp(1, TICK_SECS)).unwrap_or(60));
    }
}

/// Rebuilds what changed; returns the seconds until the menu must be
/// rebuilt for the clock (a meeting starts or ends, midnight).
fn refresh(handle: &AppHandle, app: &App) -> i64 {
    let settings = app.settings.get();
    if !settings.tray {
        hide(handle);
        return TICK_SECS;
    }
    let now = SystemClock.now_unix_millis().div_euclid(1000);
    let (snapshot, next) = snapshot(app, now);
    let items = tray_model::model(&snapshot, settings.tray_details);
    let total = tray_model::unread_total(&snapshot.accounts);
    let picture = tray_model::icon(platform(), total, settings.tray_details);
    let tooltip = tray_model::tooltip(&snapshot);
    if let Err(e) = show(handle, items, picture, tooltip) {
        crate::logging::warn("tray", &format!("cannot update the icon: {e}"));
    }
    next.saturating_sub(now)
}

/// Removes the icon (the worker only).
fn hide(handle: &AppHandle) {
    if lock(&SHOWN).take().is_some() {
        VISIBLE.store(false, Ordering::SeqCst);
        let _ = handle.remove_tray_by_id(TRAY_ID);
    }
}

/// Whether the icon is shown now.
pub fn is_shown() -> bool {
    VISIBLE.load(Ordering::SeqCst)
}

fn show(handle: &AppHandle, items: Vec<Item>, picture: Icon, tooltip: String) -> tauri::Result<()> {
    let mut shown = lock(&SHOWN);
    let Some(current) = shown.as_mut() else {
        let menu = native_menu(handle, &items)?;
        let mut builder = TrayIconBuilder::with_id(TRAY_ID)
            .icon(image(picture)?)
            .icon_as_template(matches!(picture, Icon::Template { .. }))
            .tooltip(&tooltip)
            .menu(&menu)
            // Windows opens the window on a left click and the menu on a
            // right click; macOS and Linux open the menu on either.
            .show_menu_on_left_click(platform() != Platform::Windows);
        if platform() == Platform::Windows {
            builder = builder.on_tray_icon_event(|tray, event| {
                if let TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                } = event
                {
                    show_main(tray.app_handle());
                }
            });
        }
        let icon = builder.build(handle)?;
        VISIBLE.store(true, Ordering::SeqCst);
        *shown = Some(Shown {
            icon,
            items,
            picture,
            tooltip,
        });
        return Ok(());
    };
    // The menu is replaced as a whole, never edited in place (see
    // "Threads" in the architecture document).
    if current.items != items {
        let menu = native_menu(handle, &items)?;
        current.icon.set_menu(Some(menu))?;
        current.items = items;
    }
    if current.picture != picture {
        current.icon.set_icon(Some(image(picture)?))?;
        current
            .icon
            .set_icon_as_template(matches!(picture, Icon::Template { .. }))?;
        current.picture = picture;
    }
    if current.tooltip != tooltip {
        current.icon.set_tooltip(Some(&tooltip))?;
        current.tooltip = tooltip;
    }
    Ok(())
}

/// Reads the snapshot at `now` (seconds) and the next time, in seconds,
/// at which the clock changes the menu.
fn snapshot(app: &App, now: i64) -> (Snapshot, i64) {
    let zone = iana_time_zone::get_timezone().unwrap_or_else(|_| "UTC".to_owned());
    let viewer = ViewerZone::named(&zone, event::year_of(now).saturating_add(1));
    let wall_now = viewer.wall_clock(now);
    let midnight = viewer.instant_of((wall_now.div_euclid(86_400) + 1) * 86_400);
    let all = app.store.accounts().unwrap_or_default();
    let own: Vec<_> = crate::mail::mail_accounts(all.clone())
        .into_iter()
        .filter(|a| !a.is_linked())
        .collect();
    let colour_of = colours(&own);
    let mut accounts = Vec::new();
    for a in &own {
        let boxes = app.store.mailboxes(a.id).unwrap_or_default();
        let inboxes: Vec<_> = boxes
            .iter()
            .filter(|m| m.role == Some(MailboxRole::Inbox))
            .collect();
        accounts.push(AccountLine {
            id: a.id.0,
            inbox: inboxes.first().map(|m| m.id.0),
            name: a.name.clone(),
            unread: inboxes.iter().map(|m| m.unread.unwrap_or(0)).sum(),
            colour: colour_of(a.id),
        });
    }
    let inbox_of: HashMap<i64, i64> = accounts
        .iter()
        .filter_map(|a| a.inbox.map(|i| (a.id, i)))
        .collect();
    let ids: Vec<AccountId> = own.iter().map(|a| a.id).collect();
    let sort = ListSort {
        read: ReadFilter::Unread,
        ..ListSort::default()
    };
    let messages = app
        .store
        .emails_in_view(
            UnifiedView::AllInboxes,
            &ids,
            sort,
            0,
            tray_model::MESSAGES as u32,
        )
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| {
            let first = r.email.from.first();
            Some(MessageLine {
                account: r.account.0,
                inbox: *inbox_of.get(&r.account.0)?,
                email: r.email.id.0,
                sender: first
                    .map(|f| {
                        f.name
                            .clone()
                            .filter(|n| !n.trim().is_empty())
                            .unwrap_or_else(|| f.email.clone())
                    })
                    .unwrap_or_default(),
                subject: r.email.subject,
            })
        })
        .collect();
    let (meetings, can_create_event) = meetings(app, &all, &colour_of, &viewer, now, midnight);
    let next = meetings
        .iter()
        .flatten()
        .flat_map(|m| [m.1, m.2])
        .filter(|t| *t > now)
        .chain([midnight, now + TICK_SECS])
        .min()
        .unwrap_or(now + TICK_SECS);
    let sign_in: Vec<(i64, String)> = lock(&SIGN_IN)
        .iter()
        .filter_map(|id| own.iter().find(|a| a.id.0 == *id))
        .map(|a| (a.id.0, a.name.clone()))
        .collect();
    let (offline, hour12) = *lock(&UI);
    let snapshot = Snapshot {
        accounts,
        messages,
        meetings: meetings.map(|list| list.into_iter().map(|m| m.0).collect()),
        can_create_event,
        offline,
        syncing: SYNCING.load(Ordering::SeqCst) > 0,
        sign_in,
        hour12,
    };
    (snapshot, next)
}

/// Each own account's colour, as the UI picks it (`accountColour`): the
/// stored one, else by the order accounts were added.
fn colours(own: &[nomailer_core::model::Account]) -> impl Fn(AccountId) -> [u8; 3] + use<> {
    let mut by_added: Vec<(AccountId, Option<u8>)> = own.iter().map(|a| (a.id, a.colour)).collect();
    by_added.sort_by_key(|(id, _)| id.0);
    move |id| {
        let place = by_added.iter().position(|(a, _)| *a == id);
        let stored = by_added
            .iter()
            .find(|(a, _)| *a == id)
            .and_then(|(_, c)| *c)
            .filter(|c| (1..=8).contains(c));
        let index = stored.map_or_else(|| place.unwrap_or(0) % 8, |c| usize::from(c - 1));
        PALETTE[index]
    }
}

/// A calendar's `#rrggbb` colour.
fn parse_colour(text: &str) -> Option<[u8; 3]> {
    let hex = text.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.is_ascii() {
        return None;
    }
    let part = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some([part(0)?, part(2)?, part(4)?])
}

/// The meetings from `now` to `midnight` with their start and end
/// instants, `None` when no account has a calendar; and whether a calendar
/// accepts new events.
#[allow(clippy::type_complexity)]
fn meetings(
    app: &App,
    accounts: &[nomailer_core::model::Account],
    colour_of: &dyn Fn(AccountId) -> [u8; 3],
    viewer: &ViewerZone,
    now: i64,
    midnight: i64,
) -> (Option<Vec<(Meeting, i64, i64)>>, bool) {
    let mut any = false;
    let mut writable = false;
    let mut out = Vec::new();
    for account in accounts {
        let calendars = app
            .store
            .collections(account.id, PimKind::Calendar)
            .unwrap_or_default();
        if calendars.is_empty() {
            continue;
        }
        any = true;
        writable |= calendars.iter().any(|c| c.may_write);
        let shown: HashMap<_, _> = calendars
            .iter()
            .filter(|c| c.is_visible)
            .map(|c| (c.id, c.effective_color().and_then(parse_colour)))
            .collect();
        if shown.is_empty() {
            continue;
        }
        let me = crate::calendar::my_addresses(app, account.id);
        let mask = crate::calendar::masks_private(app, account.id);
        let owner = account.parent.unwrap_or(account.id);
        let objects = app
            .store
            .events_in_range(account.id, now, midnight)
            .unwrap_or_default();
        for object in objects {
            let Some(colour) = object.collections.iter().find_map(|c| shown.get(c)) else {
                continue;
            };
            let body = object.effective();
            let Ok(list) = event::occurrences_of(object.id, &body, now, midnight, viewer) else {
                continue;
            };
            for o in list {
                let mine = crate::calendar::my_status(&o.view, &me);
                if o.instance.all_day
                    || o.instance.end <= now
                    || o.view.status.as_deref() == Some("cancelled")
                    || o.view.show_as() == ShowAs::Free
                    || mine.as_deref() == Some("declined")
                {
                    continue;
                }
                let view = if mask && o.view.is_private() {
                    event::masked(o.view)
                } else {
                    o.view
                };
                out.push((
                    Meeting {
                        event_id: object.id.0,
                        recurrence_id: o.instance.recurrence_id,
                        title: view.title,
                        start_local: viewer.wall_clock(o.instance.start),
                        end_local: viewer.wall_clock(o.instance.end),
                        in_progress: o.instance.start <= now,
                        tentative: mine.as_deref() == Some("tentative"),
                        colour: colour.unwrap_or_else(|| colour_of(owner)),
                    },
                    o.instance.start,
                    o.instance.end,
                ));
            }
        }
    }
    out.sort_by_key(|m| (m.1, m.2, m.0.event_id));
    (any.then_some(out), writable)
}

// ---- actions ---------------------------------------------------------------

/// Shows, unminimizes and focuses the main window.
pub fn show_main(handle: &AppHandle) -> Option<WebviewWindow> {
    let main = handle.get_webview_window("main")?;
    let _ = main.unminimize();
    let _ = main.show();
    let _ = main.set_focus();
    Some(main)
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct Command {
    action: &'static str,
}

/// Shows the main window and opens Report a problem there (card ux-127):
/// from Settings, Diagnostics.
#[tauri::command]
pub fn open_report_problem(handle: AppHandle) {
    if show_main(&handle).is_some() {
        let _ = handle.emit_to(
            "main",
            COMMAND_EVENT,
            Command {
                action: "reportProblem",
            },
        );
    }
}

/// Handles a click on a tray menu item; ids of other menus are ignored.
pub fn on_menu_event(handle: &AppHandle, id: &str) {
    let Some(action) = Action::parse(id) else {
        return;
    };
    if action == Action::Quit {
        quit(handle);
        return;
    }
    if show_main(handle).is_none() {
        return;
    }
    let command = |name| {
        let _ = handle.emit_to("main", COMMAND_EVENT, Command { action: name });
    };
    let open = |account: i64, mailbox: i64, email: Option<i64>| {
        let target = crate::notify::Target {
            account_id: account,
            mailbox_id: mailbox,
            email_id: email,
        };
        let _ = handle.emit_to("main", crate::notify::OPEN_EVENT, target);
    };
    match action {
        Action::Message {
            account,
            inbox,
            email,
        } => open(account, inbox, Some(email)),
        Action::Inbox { account, inbox } => open(account, inbox, None),
        Action::SignIn { account } => {
            // The account's Inbox: opening it syncs it, and the status bar
            // tells what failed.
            if let Some(inbox) = inbox_of(handle, AccountId(account)) {
                open(account, inbox, None);
            }
        }
        Action::Event {
            event_id,
            recurrence_id,
        } => {
            let _ = handle.emit_to(
                "main",
                crate::reminders::OPEN,
                serde_json::json!({
                    "eventId": event_id,
                    "recurrenceId": recurrence_id,
                    "emailId": null,
                }),
            );
        }
        Action::ShowAll => command("allInboxes"),
        Action::NewMessage => command("newMessage"),
        Action::NewEvent => command("newEvent"),
        Action::Sync => command("sync"),
        Action::ReportProblem => command("reportProblem"),
        // With no account the main window is the add-account page.
        Action::AddAccount | Action::Open | Action::Quit => {}
    }
}

fn inbox_of(handle: &AppHandle, account: AccountId) -> Option<i64> {
    let app = handle.try_state::<Arc<App>>()?;
    app.store
        .mailboxes(account)
        .ok()?
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
        .map(|m| m.id.0)
}

/// Quits the app, as Cmd+Q does: asks first while mail waits to be sent.
fn quit(handle: &AppHandle) {
    crate::quit::request(handle);
}

// ---- background running --------------------------------------------------------

/// Keeps the app running when the main window is closed while the icon is
/// shown: the close is turned into hiding the window.
pub fn keep_running(window: &WebviewWindow) {
    let handle = window.app_handle().clone();
    let hidden = window.clone();
    window.on_window_event(move |event| {
        let tauri::WindowEvent::CloseRequested { api, .. } = event else {
            return;
        };
        let Some(app) = handle.try_state::<Arc<App>>() else {
            return;
        };
        if !app.settings.get().tray || !is_shown() {
            // Closing the last window quits the app, which asks first while
            // mail waits to be sent.
            if handle.webview_windows().len() == 1 {
                api.prevent_close();
                crate::quit::request_close(&hidden);
            }
            return;
        }
        api.prevent_close();
        let _ = hidden.hide();
        first_close_notice(&handle, &app);
    });
}

/// The one-time notification of the first close with the icon shown.
fn first_close_notice(handle: &AppHandle, app: &App) {
    if app.settings.get().tray_notice_shown {
        return;
    }
    if app.settings.update(|s| s.tray_notice_shown = true).is_err() {
        return;
    }
    let body = match platform() {
        Platform::Mac => {
            "It keeps checking for mail from the menu bar. To quit, click the NoMailer icon \
             there and choose Quit NoMailer, or press ⌘Q."
        }
        Platform::Windows => {
            "It keeps checking for mail from the notification area. To quit, right-click the \
             NoMailer icon and choose Quit NoMailer. If you don't see it, select ^ on the taskbar."
        }
        Platform::Linux => {
            "It keeps checking for mail from the system tray. To quit, click the NoMailer icon \
             there and choose Quit NoMailer."
        }
    };
    let mut extra = serde_json::Map::new();
    extra.insert(KEY_OPEN_MAIN.to_owned(), true.into());
    crate::os_notify::post(
        handle,
        crate::os_notify::Post {
            title: "NoMailer is still running".to_owned(),
            body: body.to_owned(),
            category: None,
            extra,
        },
    );
}

/// A click on the first-close notification shows the main window.
pub fn on_response(handle: &AppHandle, action: &str, extra: &HashMap<String, serde_json::Value>) {
    if action == crate::os_notify::TAP && extra.contains_key(KEY_OPEN_MAIN) {
        show_main(handle);
    }
}

// ---- commands ----------------------------------------------------------------

/// The two switches of Settings, General, and where the icon lives.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TraySettingsDto {
    shown: bool,
    details: bool,
    /// `menuBar`, `notificationArea` or `systemTray`.
    place: &'static str,
}

#[tauri::command]
pub fn get_tray_settings(app: tauri::State<'_, Arc<App>>) -> TraySettingsDto {
    let s = app.settings.get();
    TraySettingsDto {
        shown: s.tray,
        details: s.tray_details,
        place: match platform() {
            Platform::Mac => "menuBar",
            Platform::Windows => "notificationArea",
            Platform::Linux => "systemTray",
        },
    }
}

/// Changes the switches; the icon follows at once.
#[tauri::command]
pub fn set_tray_settings(
    handle: AppHandle,
    app: tauri::State<'_, Arc<App>>,
    shown: bool,
    details: bool,
) -> Result<(), String> {
    app.settings.update(|s| {
        s.tray = shown;
        s.tray_details = details;
    })?;
    if !shown {
        // The worker removes the icon. A hidden main window would keep the app alive with no way back
        // but the Dock: it closes, and the app quits with its last window
        // as before.
        if let Some(main) = handle.get_webview_window("main")
            && !main.is_visible().unwrap_or(true)
        {
            let _ = main.destroy();
        }
    }
    nudge();
    Ok(())
}

/// Whether the system uses a 12-hour clock, as the main window last said.
pub fn hour12() -> bool {
    lock(&UI).1
}

/// What the main window knows and the shell does not: whether the app is
/// offline (`navigator.onLine`) and whether the system uses a 12-hour clock.
#[tauri::command]
pub fn set_tray_status(offline: bool, hour12: bool) {
    let changed = {
        let mut ui = lock(&UI);
        let changed = *ui != (offline, hour12);
        *ui = (offline, hour12);
        changed
    };
    if changed {
        nudge();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn calendar_colours_are_read_from_hex_only() {
        assert_eq!(parse_colour("#0F766e"), Some([0x0f, 0x76, 0x6e]));
        assert_eq!(parse_colour("teal"), None);
        assert_eq!(parse_colour("#fff"), None);
        assert_eq!(parse_colour("#ééé"), None);
    }

    #[test]
    fn account_colours_follow_the_ui_rule() {
        let account = |id: i64, colour: Option<u8>| nomailer_core::model::Account {
            id: AccountId(id),
            name: String::new(),
            session_url: String::new(),
            username: String::new(),
            mail_state: None,
            parent: None,
            remote_account: None,
            owner_email: None,
            colour,
            paired_with: None,
            paired_secret: false,
            in_pane: true,
        };
        let of = colours(&[account(5, None), account(2, Some(4)), account(9, Some(0))]);
        assert_eq!(of(AccountId(2)), PALETTE[3]);
        assert_eq!(of(AccountId(5)), PALETTE[1]);
        // Out of range: by the order accounts were added.
        assert_eq!(of(AccountId(9)), PALETTE[2]);
    }

    /// The count rule (D50, D88): every Inbox of the user's own accounts,
    /// hidden ones included, linked ones left out; the newest unread
    /// messages come from the same Inboxes.
    #[test]
    fn the_snapshot_counts_the_inboxes_the_dock_badge_counts() {
        use nomailer_core::backend::mail::{
            EmailAddress, EmailSummary, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
        };
        use nomailer_core::model::{LinkedAccount, NewAccount};

        let (app, dir) = crate::dev_server_account_settings_test::test_app("tray-snapshot");
        let add = |name: &str| {
            app.store
                .create_account(&NewAccount {
                    name: name.into(),
                    session_url: "https://mail.example.test/jmap".into(),
                    username: format!("{name}@example.test"),
                })
                .unwrap()
        };
        let inbox = |account: AccountId, unread: u32| {
            app.store
                .replace_mailboxes(
                    account,
                    &[RemoteMailbox {
                        id: RemoteMailboxId("inbox".into()),
                        name: "Inbox".into(),
                        parent: None,
                        role: Some(MailboxRole::Inbox),
                        can_hold_emails: true,
                        total_emails: Some(unread),
                        unread_emails: Some(unread),
                        access: None,
                    }],
                )
                .unwrap();
        };
        let mail = |account: AccountId, id: &str, at: i64| {
            app.store
                .upsert_emails(
                    account,
                    &[EmailSummary {
                        id: RemoteEmailId(id.into()),
                        mailboxes: vec![RemoteMailboxId("inbox".into())],
                        message_id: None,
                        thread_id: None,
                        references: Vec::new(),
                        subject: Some(format!("Subject {id}")),
                        from: vec![EmailAddress {
                            name: None,
                            email: format!("{id}@example.test"),
                        }],
                        to: Vec::new(),
                        cc: Vec::new(),
                        received_at: Some(at),
                        keywords: std::collections::BTreeSet::new(),
                        size: 10,
                        preview: None,
                        has_attachment: false,
                        importance: nomailer_core::importance::Importance::default(),
                    }],
                )
                .unwrap();
        };
        let work = add("Work");
        let personal = add("Personal");
        inbox(work, 1);
        inbox(personal, 1);
        mail(work, "w1", 100);
        mail(personal, "p1", 200);
        // Hidden from the folder pane: still counted.
        app.store.set_account_in_pane(personal, false).unwrap();
        // A mailbox shared with the user: not counted.
        let linked = app
            .store
            .replace_linked_accounts(
                work,
                &[LinkedAccount {
                    remote_account: "shared".into(),
                    name: "Shared".into(),
                    owner_email: None,
                }],
            )
            .unwrap();
        for l in &linked {
            inbox(*l, 9);
            mail(*l, "s1", 300);
        }
        let (s, _) = snapshot(&app, 1_000);
        let _ = std::fs::remove_dir_all(dir);
        assert!(!linked.is_empty());
        assert_eq!(s.accounts.len(), 2);
        assert_eq!(tray_model::unread_total(&s.accounts), 2);
        let senders: Vec<_> = s.messages.iter().map(|m| m.sender.as_str()).collect();
        assert_eq!(senders, ["p1@example.test", "w1@example.test"]);
        assert!(s.meetings.is_none());
        assert!(s.messages.iter().all(|m| {
            Some(m.inbox)
                == s.accounts
                    .iter()
                    .find(|a| a.id == m.account)
                    .and_then(|a| a.inbox)
        }));
    }
}
