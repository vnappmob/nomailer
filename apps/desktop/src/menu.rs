//! The macOS menu bar (card p2-new-01; architecture document, "Native
//! window behaviour").
//!
//! The standard menus, so that the system's editing keys (Cmd+Z, Cmd+X,
//! Cmd+C, Cmd+V, Cmd+A) work in every text field of every window, plus
//! Settings, the licence notices, and in debug builds the developer tools.
//! The Mail and Message menus carry the mail commands (card ux-06), and
//! the View menu My Day (card ux-118): a click
//! is sent to the main window as a `menu-command` event, and the main window
//! enables and disables them with `set_menu_state`.
//! There is no Reload and no history item. Windows and Linux get no menu bar:
//! the app's command bar and Settings window hold the same commands, and
//! editing keys work in WebView2 without a menu.

use tauri::menu::{
    AboutMetadata, HELP_SUBMENU_ID, Menu, MenuItem, PredefinedMenuItem, Submenu, WINDOW_SUBMENU_ID,
};
use tauri::{AppHandle, Emitter, Manager};

use crate::{notices, windows};

/// Id of "Settings…" in the app menu.
const SETTINGS_ID: &str = "open-settings";
/// Id of "Quit NoMailer" in the app menu: the app's own item rather than
/// AppKit's, so it can ask before quitting while mail waits (card ux-107).
const QUIT_ID: &str = "app-quit";
/// Id of "Developer Tools" in the View menu (debug builds only).
const DEVTOOLS_ID: &str = "open-devtools";

/// Prefix of the ids of the mail commands, so they cannot collide with others.
const COMMAND_PREFIX: &str = "cmd:";
/// The event the main window receives for a mail command.
pub const COMMAND_EVENT: &str = "menu-command";

/// One item of the Mail and Message menus: the UI's shortcut action (its id),
/// the title, and the accelerator, which must be the action's macOS binding
/// in `ui/src/lib/shortcuts.ts` (`ui/tests/menu.test.mjs` reads this table and
/// compares). `None` for a separator's id.
type Entry = (Option<&'static str>, &'static str, Option<&'static str>);

/// The Mail menu.
pub const MAIL_MENU: &[Entry] = &[
    (Some("new"), "New Message", Some("Cmd+N")),
    (Some("sync"), "Check Mail", Some("F9")),
];

/// The Message menu. Mark as Read shows no key although its binding is Cmd+T
/// (card ux-22): Cmd+T is the font panel in the composer, and a menu key
/// equivalent would take it there (and from a composer window); the main
/// window's own handler runs it only with the focus in the mail panes. Delete
/// shows none: its keys are Delete and Backspace without a modifier, and a
/// key equivalent on Backspace could take the key from text fields; the main
/// window's own handler keeps it.
pub const MESSAGE_MENU: &[Entry] = &[
    (Some("reply"), "Reply", Some("Cmd+R")),
    (Some("replyAll"), "Reply All", Some("Cmd+Shift+R")),
    (Some("forward"), "Forward", Some("Cmd+J")),
    (None, "", None),
    (Some("markRead"), "Mark as Read", None),
    (Some("markUnread"), "Mark as Unread", Some("Cmd+Shift+T")),
    (Some("flag"), "Flag", Some("Insert")),
    (None, "", None),
    (Some("moveTo"), "Move to…", Some("Cmd+Shift+M")),
    (Some("delete"), "Delete", None),
];

/// The File menu's own commands: open a message file and print. Print has
/// the standard key; Open takes Cmd+O, which nothing else in the app uses.
pub const FILE_MENU: &[Entry] = &[
    (Some("openFile"), "Open Message File…", Some("Cmd+O")),
    (Some("print"), "Print…", Some("Cmd+P")),
];

/// The View menu's own command (card ux-118): show or hide the My Day pane
/// of Mail.
pub const VIEW_MENU: &[Entry] = &[(Some("myDay"), "My Day", Some("Cmd+Shift+Y"))];

/// The menu id of a mail command.
fn command_id(action: &str) -> String {
    format!("{COMMAND_PREFIX}{action}")
}

/// The action of a menu id, if it is a mail command.
pub fn command_action(id: &str) -> Option<&'static str> {
    let action = id.strip_prefix(COMMAND_PREFIX)?;
    MAIL_MENU
        .iter()
        .chain(MESSAGE_MENU)
        .chain(FILE_MENU)
        .chain(VIEW_MENU)
        .find_map(|(a, _, _)| a.filter(|a| *a == action))
}

/// A submenu of mail commands; every one starts disabled until the main
/// window says which apply.
fn command_menu(
    handle: &AppHandle,
    title: &str,
    entries: &[Entry],
) -> tauri::Result<Submenu<tauri::Wry>> {
    let menu = Submenu::new(handle, title, true)?;
    for (action, text, accel) in entries {
        match action {
            Some(action) => menu.append(&MenuItem::with_id(
                handle,
                command_id(action),
                *text,
                false,
                *accel,
            )?)?,
            None => menu.append(&PredefinedMenuItem::separator(handle)?)?,
        }
    }
    Ok(menu)
}

/// Builds the menu bar on macOS; `None` elsewhere.
pub fn menu(handle: &AppHandle) -> tauri::Result<Option<Menu<tauri::Wry>>> {
    if !cfg!(target_os = "macos") {
        return Ok(None);
    }
    let info = handle.package_info();
    let about = AboutMetadata {
        name: Some(info.name.clone()),
        version: Some(info.version.to_string()),
        ..Default::default()
    };
    let sep = || PredefinedMenuItem::separator(handle);
    let settings = MenuItem::with_id(handle, SETTINGS_ID, "Settings…", true, Some("CmdOrCtrl+,"))?;
    let quit = MenuItem::with_id(
        handle,
        QUIT_ID,
        format!("Quit {}", info.name),
        true,
        Some("CmdOrCtrl+Q"),
    )?;
    let app_menu = Submenu::with_items(
        handle,
        info.name.clone(),
        true,
        &[
            &PredefinedMenuItem::about(handle, None, Some(about))?,
            &sep()?,
            &settings,
            &sep()?,
            &PredefinedMenuItem::services(handle, None)?,
            &sep()?,
            &PredefinedMenuItem::hide(handle, None)?,
            &PredefinedMenuItem::hide_others(handle, None)?,
            &PredefinedMenuItem::show_all(handle, None)?,
            &sep()?,
            &quit,
        ],
    )?;
    let file = command_menu(handle, "File", FILE_MENU)?;
    file.append(&sep()?)?;
    file.append(&PredefinedMenuItem::close_window(handle, None)?)?;
    let edit = Submenu::with_items(
        handle,
        "Edit",
        true,
        &[
            &PredefinedMenuItem::undo(handle, None)?,
            &PredefinedMenuItem::redo(handle, None)?,
            &sep()?,
            &PredefinedMenuItem::cut(handle, None)?,
            &PredefinedMenuItem::copy(handle, None)?,
            &PredefinedMenuItem::paste(handle, None)?,
            &PredefinedMenuItem::select_all(handle, None)?,
        ],
    )?;
    let view = command_menu(handle, "View", VIEW_MENU)?;
    view.append(&sep()?)?;
    view.append(&PredefinedMenuItem::fullscreen(handle, None)?)?;
    let mail = command_menu(handle, "Mail", MAIL_MENU)?;
    let message = command_menu(handle, "Message", MESSAGE_MENU)?;
    if cfg!(debug_assertions) {
        // No accelerator: the UI handles Option+Cmd+I itself (`nativeFeel.ts`).
        let devtools =
            MenuItem::with_id(handle, DEVTOOLS_ID, "Developer Tools", true, None::<&str>)?;
        view.append(&sep()?)?;
        view.append(&devtools)?;
    }
    let window = Submenu::with_id_and_items(
        handle,
        WINDOW_SUBMENU_ID,
        "Window",
        true,
        &[
            &PredefinedMenuItem::minimize(handle, None)?,
            &PredefinedMenuItem::maximize(handle, None)?,
            &sep()?,
            &PredefinedMenuItem::bring_all_to_front(handle, None)?,
        ],
    )?;
    let licences = MenuItem::with_id(
        handle,
        notices::MENU_ID,
        "Open-source Licences",
        true,
        None::<&str>,
    )?;
    // The id makes Tauri register it as the Help menu (with the search field).
    let help = Submenu::with_id_and_items(handle, HELP_SUBMENU_ID, "Help", true, &[&licences])?;
    Menu::with_items(
        handle,
        &[
            &app_menu, &file, &edit, &view, &mail, &message, &window, &help,
        ],
    )
    .map(Some)
}

/// Handles a click on one of the app's own items.
pub fn on_menu_event(handle: &AppHandle, id: &str) {
    match id {
        SETTINGS_ID => {
            let handle = handle.clone();
            tauri::async_runtime::spawn(async move {
                let _ = windows::open_settings(handle, None).await;
            });
        }
        DEVTOOLS_ID => open_devtools(handle),
        QUIT_ID => crate::quit::request(handle),
        _ => match command_action(id) {
            Some(action) => send_command(handle, action),
            None => notices::on_menu_event(handle, id),
        },
    }
}

/// Brings the main window to the front and hands it the command.
fn send_command(handle: &AppHandle, action: &str) {
    // Print belongs to the window that has the focus (a message window prints
    // its own message); everything else is the main window's.
    if action == "print"
        && let Some(window) = handle
            .webview_windows()
            .into_values()
            .find(|w| w.is_focused().unwrap_or(false))
    {
        let _ = handle.emit_to(window.label(), COMMAND_EVENT, action);
        return;
    }
    if let Some(main) = handle.get_webview_window("main") {
        let _ = main.unminimize();
        let _ = main.show();
        let _ = main.set_focus();
    }
    let _ = handle.emit_to("main", COMMAND_EVENT, action);
}

/// Whether each mail command should be enabled, given the actions the main
/// window says apply; unknown actions are ignored.
pub fn command_states(enabled: &[String]) -> Vec<(String, bool)> {
    MAIL_MENU
        .iter()
        .chain(MESSAGE_MENU)
        .chain(FILE_MENU)
        .chain(VIEW_MENU)
        .filter_map(|(a, _, _)| *a)
        .map(|a| (command_id(a), enabled.iter().any(|e| e == a)))
        .collect()
}

/// Enables the mail commands that apply to the main window's selection
/// (card ux-06). The main window sends the list again only when it changes.
#[tauri::command]
pub fn set_menu_state(app: AppHandle, enabled: Vec<String>) {
    let Some(bar) = app.menu() else {
        return;
    };
    let states = command_states(&enabled);
    let Ok(items) = bar.items() else {
        return;
    };
    for sub in items.iter().filter_map(|i| i.as_submenu()) {
        let Ok(children) = sub.items() else {
            continue;
        };
        for child in children {
            if let Some(item) = child.as_menuitem()
                && let Some((_, on)) = states.iter().find(|(id, _)| item.id() == id)
            {
                let _ = item.set_enabled(*on);
            }
        }
    }
}

/// Opens the developer tools of the focused window (debug builds only).
fn open_devtools(handle: &AppHandle) {
    #[cfg(debug_assertions)]
    if let Some(window) = handle
        .webview_windows()
        .into_values()
        .find(|w| w.is_focused().unwrap_or(false))
    {
        window.open_devtools();
    }
    #[cfg(not(debug_assertions))]
    let _ = handle;
}

#[cfg(test)]
mod tests {
    #[test]
    fn command_ids_round_trip() {
        assert_eq!(super::command_action("cmd:reply"), Some("reply"));
        assert_eq!(super::command_action("cmd:replyAll"), Some("replyAll"));
        assert_eq!(super::command_action("cmd:unknown"), None);
        assert_eq!(super::command_action("reply"), None);
        assert_eq!(super::command_action("open-settings"), None);
    }

    #[test]
    fn every_command_has_a_unique_action() {
        let actions: Vec<_> = super::MAIL_MENU
            .iter()
            .chain(super::MESSAGE_MENU)
            .chain(super::FILE_MENU)
            .chain(super::VIEW_MENU)
            .filter_map(|(a, _, _)| *a)
            .collect();
        let mut sorted = actions.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), actions.len());
        assert_eq!(actions.len(), 13);
    }

    #[test]
    fn states_follow_the_list_and_ignore_unknown_actions() {
        let states = super::command_states(&["reply".into(), "bogus".into(), "new".into()]);
        assert_eq!(states.len(), 13);
        let on: Vec<_> = states
            .iter()
            .filter(|(_, on)| *on)
            .map(|(id, _)| id.as_str())
            .collect();
        assert_eq!(on, ["cmd:new", "cmd:reply"]);
        assert!(super::command_states(&[]).iter().all(|(_, on)| !on));
    }
}
