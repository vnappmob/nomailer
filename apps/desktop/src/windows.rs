//! The Settings window and the event that keeps the windows in step.
//!
//! Settings open in a window of their own (D28), which loads the same UI with
//! `?window=settings`. Its commands are granted in `capabilities/settings.json`.
//! Preferences that live in the webview's storage are shared by both windows;
//! the `settings-changed` event tells the other window to read them again.

use std::collections::HashSet;
use std::sync::{Mutex, OnceLock};

use crate::window_state::{Rect, Scope, restore, size_for, track};
use tauri::{
    AppHandle, Emitter, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

/// Label of the Settings window.
pub const SETTINGS: &str = "settings";

/// Pages the Settings window can be opened at; anything else opens the default page.
const PAGES: &[&str] = &[
    "accounts",
    "appearance",
    "shortcuts",
    "signatures",
    "auto-replies",
    "rules",
    "notifications",
    "privacy",
    "import",
    "diagnostics",
    // Diagnostics with the Support contact field focused (card ux-127).
    "support",
    "about",
];

/// What a `settings-changed` event can be about.
const TOPICS: &[&str] = &["accounts", "appearance", "mail", "notifications", "privacy"];

/// The event sent to every window when something a window shows has changed.
pub const SETTINGS_CHANGED: &str = "settings-changed";

/// Event sent to an already open Settings window to show a page.
const SETTINGS_PAGE: &str = "settings-page";

fn page_of(page: Option<String>) -> Option<String> {
    let page = page?;
    if PAGES.contains(&page.as_str()) {
        return Some(page);
    }
    // Accounts with one account's password field (card ux-05) or "Change
    // account settings" (card ux-41) open, or a mail page of one account,
    // the selected folder's (D50).
    let id = [
        "password-",
        "server-",
        "details-",
        "auto-replies-",
        "rules-",
    ]
    .iter()
    .find_map(|prefix| page.strip_prefix(prefix))?;
    (!id.is_empty() && id.len() <= 15 && id.bytes().all(|b| b.is_ascii_digit())).then_some(page)
}

fn topic_of(topic: &str) -> Option<&'static str> {
    TOPICS.iter().copied().find(|t| *t == topic)
}

/// Opens the Settings window, or brings it to the front, at a page.
///
/// Async because creating a window from a synchronous command deadlocks on
/// Windows.
#[tauri::command]
pub async fn open_settings(handle: AppHandle, page: Option<String>) -> Result<(), String> {
    let page = page_of(page);
    if let Some(window) = handle.get_webview_window(SETTINGS) {
        let _ = window.unminimize();
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        if let Some(page) = &page {
            handle
                .emit_to(SETTINGS, SETTINGS_PAGE, page)
                .map_err(|e| e.to_string())?;
        }
        return Ok(());
    }
    let mut url = String::from("index.html?window=settings");
    if let Some(page) = page {
        url.push('#');
        url.push_str(&page);
    }
    let builder = WebviewWindowBuilder::new(&handle, SETTINGS, WebviewUrl::App(url.into()))
        .title("Settings")
        .inner_size(1040.0, 680.0)
        .min_inner_size(760.0, 480.0)
        .on_download(crate::native::on_download);
    let builder = restore(&handle, builder, SETTINGS, (760.0, 480.0), Scope::Full);
    let window = crate::chrome::overlay(builder)
        .build()
        .map_err(|e| e.to_string())?;
    track(&window, SETTINGS, Scope::Full);
    Ok(())
}

/// Tells every window that something it shows has changed.
#[tauri::command]
pub fn settings_changed(handle: AppHandle, topic: String) -> Result<(), String> {
    let topic = topic_of(&topic).ok_or_else(|| format!("unknown settings topic: {topic}"))?;
    notify(&handle, topic);
    Ok(())
}

/// Sends `settings-changed`; a window that misses it reads the state on its next poll.
pub fn notify(handle: &AppHandle, topic: &'static str) {
    let _ = handle.emit(SETTINGS_CHANGED, topic);
}

// ---- cascading new windows (card ux-103) ------------------------------------------

/// How far, in points, a new composer or message window sits right of and
/// below the one opened before it.
const CASCADE_STEP: f64 = 24.0;

/// Labels of the composer and message windows in the order they were opened.
fn opened() -> &'static Mutex<Vec<String>> {
    static LIST: OnceLock<Mutex<Vec<String>>> = OnceLock::new();
    LIST.get_or_init(Mutex::default)
}

/// Where a new window of `size` goes: `step` right of and below `anchor` (the
/// outer position of the window it follows), or the top left of the work
/// `area` when that would not fit inside it. `None` without an anchor leaves
/// the position to the system.
fn cascade(
    anchor: Option<(f64, f64)>,
    size: (f64, f64),
    area: Rect,
    step: f64,
) -> Option<(f64, f64)> {
    let (ax, ay) = anchor?;
    let (x, y) = (ax + step, ay + step);
    let inside = x >= area.x
        && y >= area.y
        && x + size.0 <= area.x + area.w
        && y + size.1 <= area.y + area.h;
    Some(if inside { (x, y) } else { (area.x, area.y) })
}

/// Applies the cascade to a builder: it follows the window of the same kind
/// opened last that is still open, or the main window when there is none.
pub(crate) fn cascaded<'a>(
    handle: &AppHandle,
    builder: WebviewWindowBuilder<'a, tauri::Wry, AppHandle>,
    prefix: &str,
    key: &str,
    min: (f64, f64),
    default: (f64, f64),
) -> WebviewWindowBuilder<'a, tauri::Wry, AppHandle> {
    let previous = opened().lock().ok().and_then(|list| {
        list.iter()
            .rev()
            .filter(|l| l.starts_with(prefix))
            .find_map(|l| handle.get_webview_window(l))
    });
    let Some(anchor) = previous.or_else(|| handle.get_webview_window("main")) else {
        return builder;
    };
    let scale = anchor.scale_factor().unwrap_or(1.0);
    let Ok(origin) = anchor.outer_position() else {
        return builder;
    };
    let monitor = anchor
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| handle.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return builder;
    };
    let s = monitor.scale_factor();
    let work = monitor.work_area();
    let area = Rect {
        x: f64::from(work.position.x) / s,
        y: f64::from(work.position.y) / s,
        w: f64::from(work.size.width) / s,
        h: f64::from(work.size.height) / s,
    };
    let size = size_for(handle, key, min, default);
    let anchor = (f64::from(origin.x) / scale, f64::from(origin.y) / scale);
    match cascade(Some(anchor), size, area, CASCADE_STEP) {
        Some((x, y)) => builder.position(x, y),
        None => builder,
    }
}

/// Remembers a new window for the cascade and forgets those that are gone.
pub(crate) fn remember_opened(handle: &AppHandle, label: &str) {
    if let Ok(mut list) = opened().lock() {
        list.retain(|l| handle.get_webview_window(l).is_some());
        list.push(label.to_owned());
    }
}

// ---- the composer window (card p2-21) ---------------------------------------------

/// Prefix of the label of a composer window; one window per draft.
const COMPOSER_PREFIX: &str = "composer-";

/// Event sent to a composer window when the user closes it: the UI saves the
/// draft and then calls `close_composer`.
const COMPOSER_CLOSE_REQUESTED: &str = "composer-close-requested";

/// Event sent to every window when a composer window closed, so the main
/// window refreshes Drafts and the Outbox.
const COMPOSER_CLOSED: &str = "composer-closed";

/// Windows that were asked to close and have not answered yet. A second
/// close request while one is pending closes the window at once, so a window
/// whose UI is stuck, or cannot save the draft, can still be closed (the
/// draft keeps its last saved state).
fn closing() -> &'static Mutex<HashSet<String>> {
    static SET: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();
    SET.get_or_init(Mutex::default)
}

fn composer_label(draft_id: i64) -> String {
    format!("{COMPOSER_PREFIX}{draft_id}")
}

/// The address of a composer window: the draft, and `open=template` when the
/// window opens with the Insert template picker (Message from template…, card
/// ux-120), or `open=address` when the draft comes from an email address in a
/// message, so its body is new text (card ux-141). Any other `open` value is ignored.
fn composer_url(draft_id: i64, open: Option<&str>) -> String {
    match open {
        Some(open @ ("template" | "address")) => {
            format!("index.html?window=composer&draft={draft_id}&open={open}")
        }
        _ => format!("index.html?window=composer&draft={draft_id}"),
    }
}

/// Opens the composer for a draft in a window of its own, or brings the
/// window it is already in to the front. The caller saves the draft first
/// and stops editing it itself (a pop-out from an inline reply).
#[tauri::command]
pub async fn open_composer(
    handle: AppHandle,
    draft_id: i64,
    open: Option<String>,
) -> Result<(), String> {
    if draft_id <= 0 {
        return Err("That draft does not exist.".into());
    }
    let label = composer_label(draft_id);
    if let Some(window) = handle.get_webview_window(&label) {
        let _ = window.unminimize();
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let url = composer_url(draft_id, open.as_deref());
    let builder = WebviewWindowBuilder::new(&handle, &label, WebviewUrl::App(url.into()))
        .title("New message")
        .inner_size(820.0, 680.0)
        .min_inner_size(560.0, 420.0)
        .on_download(crate::native::on_download);
    let builder = restore(
        &handle,
        builder,
        "composer",
        (560.0, 420.0),
        Scope::SizeOnly,
    );
    let builder = cascaded(
        &handle,
        builder,
        COMPOSER_PREFIX,
        "composer",
        (560.0, 420.0),
        (820.0, 680.0),
    );
    let window = crate::chrome::overlay(builder)
        .build()
        .map_err(|e| e.to_string())?;
    remember_opened(&handle, &label);
    track(&window, "composer", Scope::SizeOnly);
    let closer = handle.clone();
    window.on_window_event(move |event| {
        if let WindowEvent::CloseRequested { api, .. } = event {
            let Ok(mut pending) = closing().lock() else {
                return;
            };
            if pending.remove(&label) {
                // The second request: close for real.
                drop(pending);
                let _ = closer.emit(COMPOSER_CLOSED, ());
                return;
            }
            api.prevent_close();
            pending.insert(label.clone());
            drop(pending);
            let _ = closer.emit_to(label.as_str(), COMPOSER_CLOSE_REQUESTED, ());
        }
    });
    Ok(())
}

// ---- a message in a window of its own (card p4-20) -----------------------------------

/// Prefix of the label of a message window; one window per message.
const MESSAGE_PREFIX: &str = "message-";

/// Opens a stored message in a window of its own, or brings the window it is
/// already in to the front. The window reads the message through the same
/// commands as the main window and changes it through the queue.
///
/// Async because creating a window from a synchronous command deadlocks on
/// Windows.
#[tauri::command]
pub async fn open_message(handle: AppHandle, email_id: i64) -> Result<(), String> {
    if email_id <= 0 {
        return Err("That message does not exist.".into());
    }
    let label = format!("{MESSAGE_PREFIX}{email_id}");
    if let Some(window) = handle.get_webview_window(&label) {
        let _ = window.unminimize();
        window.show().map_err(|e| e.to_string())?;
        window.set_focus().map_err(|e| e.to_string())?;
        return Ok(());
    }
    let url = format!("index.html?window=message&email={email_id}");
    let builder = WebviewWindowBuilder::new(&handle, &label, WebviewUrl::App(url.into()))
        .title("Message")
        .inner_size(860.0, 720.0)
        .min_inner_size(480.0, 480.0)
        .on_download(crate::native::on_download);
    let builder = restore(&handle, builder, "message", (520.0, 360.0), Scope::SizeOnly);
    let builder = cascaded(
        &handle,
        builder,
        MESSAGE_PREFIX,
        "message",
        (480.0, 480.0),
        (860.0, 720.0),
    );
    let window = crate::chrome::overlay(builder)
        .build()
        .map_err(|e| e.to_string())?;
    remember_opened(&handle, &label);
    track(&window, "message", Scope::SizeOnly);
    Ok(())
}

/// Refuses a message window that asks about another message than its own:
/// a message window may read and change only the message it shows (its
/// capability says so). Other windows are not limited here.
pub(crate) fn own_message(caller: &str, email_id: i64) -> Result<(), String> {
    match caller.strip_prefix(MESSAGE_PREFIX) {
        Some(own) if own != email_id.to_string() => {
            Err("This window can only show its own message.".into())
        }
        _ => Ok(()),
    }
}

/// The message a message window shows, read from its label: `None` for any
/// other window, an error for a message label without a valid id.
pub(crate) fn message_window_email(label: &str) -> Option<Result<i64, String>> {
    let id = label.strip_prefix(MESSAGE_PREFIX)?;
    Some(
        id.parse::<i64>()
            .map_err(|_| "This window was not opened for a message.".to_string()),
    )
}

/// Closes the calling message window.
#[tauri::command]
pub fn close_message(window: WebviewWindow) -> Result<(), String> {
    if !window.label().starts_with(MESSAGE_PREFIX) {
        return Err("Only a message window can close itself this way.".into());
    }
    window.destroy().map_err(|e| e.to_string())
}

/// Opens the system's print dialog for the calling window's content (the
/// print document the UI has put there; card p4-20).
#[tauri::command]
pub fn print_window(window: WebviewWindow) -> Result<(), String> {
    window.print().map_err(|e| format!("Cannot print: {e}"))
}

/// Closes the calling composer window once the UI has saved, sent or
/// discarded its draft, and tells the other windows.
#[tauri::command]
pub fn close_composer(handle: AppHandle, window: WebviewWindow) -> Result<(), String> {
    if !window.label().starts_with(COMPOSER_PREFIX) {
        return Err("Only a composer window can close itself this way.".into());
    }
    if let Ok(mut pending) = closing().lock() {
        pending.remove(window.label());
    }
    let _ = handle.emit(COMPOSER_CLOSED, ());
    window.destroy().map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    const AREA: Rect = Rect {
        x: 0.0,
        y: 25.0,
        w: 1440.0,
        h: 875.0,
    };

    #[test]
    fn cascade_offsets_from_the_anchor() {
        assert_eq!(
            cascade(Some((100.0, 100.0)), (820.0, 680.0), AREA, 24.0),
            Some((124.0, 124.0))
        );
    }

    #[test]
    fn cascade_without_an_anchor_leaves_the_position_to_the_system() {
        assert_eq!(cascade(None, (820.0, 680.0), AREA, 24.0), None);
    }

    #[test]
    fn cascade_wraps_to_the_top_left_when_it_does_not_fit() {
        // Too far right.
        assert_eq!(
            cascade(Some((600.0, 100.0)), (820.0, 680.0), AREA, 24.0),
            Some((0.0, 25.0))
        );
        // Too far down.
        assert_eq!(
            cascade(Some((100.0, 230.0)), (820.0, 680.0), AREA, 24.0),
            Some((0.0, 25.0))
        );
    }

    #[test]
    fn cascade_keeps_a_window_that_fits_exactly() {
        assert_eq!(
            cascade(Some((596.0, 196.0)), (820.0, 680.0), AREA, 24.0),
            Some((620.0, 220.0))
        );
    }

    #[test]
    fn cascade_wraps_an_anchor_outside_the_work_area() {
        assert_eq!(
            cascade(Some((-900.0, 100.0)), (820.0, 680.0), AREA, 24.0),
            Some((0.0, 25.0))
        );
    }

    #[test]
    fn only_known_pages_reach_the_url() {
        assert_eq!(page_of(Some("rules".into())).as_deref(), Some("rules"));
        assert_eq!(page_of(Some("support".into())).as_deref(), Some("support"));
        assert_eq!(
            page_of(Some("password-12".into())).as_deref(),
            Some("password-12")
        );
        assert_eq!(page_of(Some("password-".into())), None);
        assert_eq!(
            page_of(Some("server-7".into())).as_deref(),
            Some("server-7")
        );
        assert_eq!(page_of(Some("server-x".into())), None);
        // The account's details on General (card ux-71).
        assert_eq!(
            page_of(Some("details-5".into())).as_deref(),
            Some("details-5")
        );
        assert_eq!(page_of(Some("details-".into())), None);
        // A mail page for one account (D50): the selected folder's account.
        assert_eq!(page_of(Some("rules-3".into())).as_deref(), Some("rules-3"));
        assert_eq!(
            page_of(Some("auto-replies-41".into())).as_deref(),
            Some("auto-replies-41")
        );
        assert_eq!(page_of(Some("rules-".into())), None);
        assert_eq!(page_of(Some("rules-1x".into())), None);
        assert_eq!(page_of(Some("about-1".into())), None);
        assert_eq!(page_of(Some("password-1#x".into())), None);
        assert_eq!(page_of(Some("rules&x=1".into())), None);
        assert_eq!(page_of(Some("../index.html".into())), None);
        assert_eq!(page_of(None), None);
    }

    #[test]
    fn a_composer_window_is_named_after_its_draft() {
        assert_eq!(composer_label(42), "composer-42");
        assert!(composer_label(7).starts_with(COMPOSER_PREFIX));
    }

    #[test]
    fn a_composer_window_opens_the_template_picker_only_when_asked() {
        assert_eq!(composer_url(5, None), "index.html?window=composer&draft=5");
        assert_eq!(
            composer_url(5, Some("template")),
            "index.html?window=composer&draft=5&open=template"
        );
        assert_eq!(
            composer_url(5, Some("x&draft=9")),
            "index.html?window=composer&draft=5"
        );
    }

    #[test]
    fn a_message_window_reaches_only_its_own_message() {
        assert!(own_message("message-7", 7).is_ok());
        assert!(own_message("message-7", 8).is_err());
        assert!(own_message("message-7", 77).is_err());
        assert!(own_message("message-", 0).is_err());
        assert!(own_message("main", 8).is_ok());
        assert!(own_message("composer-3", 8).is_ok());
    }

    #[test]
    fn the_message_of_a_message_window_is_read_from_its_label() {
        assert_eq!(message_window_email("message-7"), Some(Ok(7)));
        assert!(matches!(message_window_email("message-x"), Some(Err(_))));
        assert!(matches!(message_window_email("message-"), Some(Err(_))));
        assert_eq!(message_window_email("main"), None);
        assert_eq!(message_window_email("composer-3"), None);
    }

    #[test]
    fn a_message_window_is_named_after_its_message() {
        assert!(format!("{MESSAGE_PREFIX}7").starts_with("message-"));
        assert_ne!(MESSAGE_PREFIX, COMPOSER_PREFIX);
    }

    #[test]
    fn only_known_topics_are_sent() {
        assert_eq!(topic_of("accounts"), Some("accounts"));
        assert_eq!(topic_of("mail-changed"), None);
    }
}
