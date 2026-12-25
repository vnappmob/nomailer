//! Makes the webviews behave like an application window instead of a web
//! page (card p2-new-01; architecture document, "Native window behaviour").
//!
//! Three layers, each enough on its own for what it covers:
//!
//! - Navigation: no webview may leave the app. Links to web addresses open
//!   in the system's browser, an email address in a message opens a new
//!   message (card ux-141), and everything else is refused. This also covers links clicked inside the sandboxed message
//!   frame, which has no scripts (invariant 7) and therefore cannot be
//!   observed from the page.
//! - The platform webview: on macOS the context menu WebKit builds is
//!   filtered before it opens, and what started a navigation is noted
//!   (`platform_mac`); on Windows the default
//!   context menu is filtered and WebView2's browser keys, swipe navigation
//!   and pinch zoom are switched off (`platform_win`).
//! - The UI (`ui/src/lib/nativeFeel.ts`) suppresses the context menu on
//!   chrome and stops stray file drops, in case the platform layer is missing.
//!
//! The decisions are pure functions here so that they are tested on every
//! platform; the platform modules only apply them.

use tauri::plugin::TauriPlugin;
use tauri::webview::DownloadEvent;
use tauri::{Runtime, Url, Webview};

use crate::logging;

// Explicit paths, so that the shell checks (`tests/shell.rs`) can include
// this file with `#[path]` and still find the platform modules.
#[cfg(target_os = "macos")]
#[path = "native/platform_mac.rs"]
mod platform_mac;
#[cfg(target_os = "windows")]
#[path = "native/platform_win.rs"]
mod platform_win;

/// What happens to a navigation the webview is about to start.
#[derive(Debug, PartialEq, Eq)]
pub enum Navigation {
    /// The app's own pages and the message frame's `about:srcdoc`.
    Allow,
    /// A web address: opened with the system's handler, not here.
    OpenOutside,
    /// An email address: a window that shows mail is told to write a message
    /// (card ux-141, D119); from any other window the system's mail program
    /// opens.
    Write,
    /// Anything else (files, other schemes): refused.
    Block,
    /// A suspicious link of a message body (card ux-101, D97): the window
    /// is told the link's id and asks the user; nothing opens here.
    Warn(String),
}

/// The dev server the debug shell loads when built without `custom-protocol`.
const DEV_ORIGIN: (&str, u16) = ("localhost", 5173);

/// Decides a navigation. `dev_server` is true only in debug builds.
#[must_use]
pub fn navigation(url: &Url, dev_server: bool) -> Navigation {
    match url.scheme() {
        // The bundled UI: `tauri://localhost` on macOS and Linux.
        "tauri" if url.host_str() == Some("localhost") => Navigation::Allow,
        // The message and quote frames (`srcdoc`) and empty frames.
        "about" if matches!(url.path(), "srcdoc" | "blank") => Navigation::Allow,
        "http" | "https" => {
            let host = url.host_str().unwrap_or_default();
            let plain = url.scheme() == "http";
            // The bundled UI on Windows (`http://tauri.localhost`), and the
            // dev server in debug builds.
            let bundled = plain && host == "tauri.localhost";
            let dev =
                dev_server && plain && host == DEV_ORIGIN.0 && url.port() == Some(DEV_ORIGIN.1);
            if bundled || dev {
                Navigation::Allow
            } else if host.trim_end_matches('.') == nomailer_core::links::WARN_HOST {
                nomailer_core::links::warning_id(url.as_str())
                    .map_or(Navigation::Block, |id| Navigation::Warn(id.to_owned()))
            } else if host.is_empty() {
                Navigation::Block
            } else {
                Navigation::OpenOutside
            }
        }
        "mailto" => Navigation::Write,
        _ => Navigation::Block,
    }
}

/// The event that tells a window to ask about a suspicious link; its
/// payload is the link's id.
pub const MAIL_LINK_EVENT: &str = "mail-link";

/// The event that tells a window to write to the address of a clicked
/// `mailto:` link; its payload is the address with [`MAILTO_FIELDS`] only.
pub const MAIL_ADDRESS_EVENT: &str = "mail-address";

/// Whether the window with this label shows messages and can open a composer.
/// A `mailto:` link anywhere else belongs to the app, not to a message.
fn shows_messages(label: &str) -> bool {
    label == "main" || label.starts_with("message-")
}

/// Decides a navigation of a frame, or a request for a new window from one
/// (card ux-102, Windows, where the webview reports them apart). The frames
/// of the app hold mail: they load their own `srcdoc` document and never go
/// anywhere else, not even to the app's pages (a relative link of a message
/// resolves to one). A link opens outside or warns only when the user acted.
#[must_use]
pub fn frame_navigation(url: &Url, user_initiated: bool) -> Navigation {
    match navigation(url, false) {
        Navigation::Allow if url.scheme() == "about" => Navigation::Allow,
        Navigation::Allow => Navigation::Block,
        Navigation::OpenOutside | Navigation::Write | Navigation::Warn(_) if !user_initiated => {
            Navigation::Block
        }
        decision => decision,
    }
}

/// Refuses a `mailto:` navigation a frame started without a click (card
/// ux-141, D119): the sandbox of the message frames lets one through on
/// macOS, and only the user may start a message. `asked` is whether the
/// app's own page started the navigation or the user clicked a link.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn write_only_when_asked(decision: Navigation, asked: bool) -> Navigation {
    match decision {
        Navigation::Write if !asked => Navigation::Block,
        decision => decision,
    }
}

/// Applies [`navigation`]: true lets the webview navigate.
fn on_navigation<R: Runtime>(webview: &Webview<R>, url: &Url) -> bool {
    let decision = navigation(url, cfg!(debug_assertions));
    #[cfg(target_os = "macos")]
    let decision = write_only_when_asked(decision, platform_mac::asked());
    apply(webview, url, decision)
}

/// Applies [`frame_navigation`] to the address as the webview reports it, or
/// as the document of a frame has it: a relative one does not parse and does
/// nothing.
fn on_frame_navigation<R: Runtime>(
    webview: &Webview<R>,
    address: &str,
    user_initiated: bool,
) -> bool {
    Url::parse(address)
        .is_ok_and(|url| apply(webview, &url, frame_navigation(&url, user_initiated)))
}

fn apply<R: Runtime>(webview: &Webview<R>, url: &Url, decision: Navigation) -> bool {
    match decision {
        Navigation::Allow => true,
        Navigation::Warn(id) => {
            use tauri::Emitter;
            // To this window only: the UI listens on its own window, so
            // another window showing the same message does not ask too.
            if let Err(error) = webview.emit_to(webview.label(), MAIL_LINK_EVENT, id) {
                logging::warn("app", &format!("cannot ask about a link: {error}"));
            }
            false
        }
        Navigation::Write if shows_messages(webview.label()) => {
            use tauri::Emitter;
            // To this window only, as above.
            let address = outside_url(url);
            if let Err(error) =
                webview.emit_to(webview.label(), MAIL_ADDRESS_EVENT, address.as_str())
            {
                logging::warn("app", &format!("cannot write to an address: {error}"));
            }
            false
        }
        Navigation::OpenOutside | Navigation::Write => {
            // The address is not logged: it may hold personal data.
            if let Err(error) = open_outside_detached(url) {
                logging::warn(
                    "app",
                    &format!("cannot open a link outside the app: {error}"),
                );
            }
            false
        }
        Navigation::Block => {
            logging::info(
                "app",
                &format!("refused a navigation to a {} address", url.scheme()),
            );
            false
        }
    }
}

/// The fields of a `mailto:` address passed on to the composer or to the
/// system's mail handler (RFC 6068). Others are dropped: some handlers honour `attach` or
/// `attachment` and would attach a local file, and `bcc` or `from` would
/// hide who the message goes to or claim to be from.
const MAILTO_FIELDS: [&str; 4] = ["to", "cc", "subject", "body"];

/// The address handed on: a `mailto:` address keeps only
/// [`MAILTO_FIELDS`]; web addresses are unchanged.
fn outside_url(url: &Url) -> Url {
    if url.scheme() != "mailto" {
        return url.clone();
    }
    let Some(query) = url.query() else {
        return url.clone();
    };
    let kept: Vec<&str> = query
        .split('&')
        .filter(|pair| {
            let key = pair.split('=').next().unwrap_or_default();
            MAILTO_FIELDS
                .iter()
                .any(|f| f.eq_ignore_ascii_case(&percent_decoded(key)))
        })
        .collect();
    let mut cleaned = url.clone();
    cleaned.set_query((!kept.is_empty()).then(|| kept.join("&")).as_deref());
    cleaned
}

/// `s` with its `%XX` escapes decoded; bytes that do not form UTF-8 are
/// replaced. Enough to compare a field name.
fn percent_decoded(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            bytes[i],
            bytes.get(i + 1).copied().and_then(hex),
            bytes.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(hi), Some(lo)) => {
                out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// A web address the user chose to open after the warning of a suspicious
/// link (card ux-101): `http:` or `https:` with a host, under the same rule
/// as a click in a message ([`navigation`] opens it outside), so never the
/// app's own pages or the stand-in host.
#[must_use]
pub fn mail_link(address: &str) -> Option<Url> {
    let url = Url::parse(address.trim()).ok()?;
    (matches!(url.scheme(), "http" | "https")
        && navigation(&url, cfg!(debug_assertions)) == Navigation::OpenOutside)
        .then_some(url)
}

/// An email address for the system's mail program: the app's own `mailto:`
/// links, and an address in a message while there is no account.
#[must_use]
pub fn mail_address(address: &str) -> Option<Url> {
    let url = Url::parse(address.trim()).ok()?;
    (url.scheme() == "mailto").then_some(url)
}

/// Opens a web or mail address with the system's handler, and waits a
/// moment to tell of a failure. Not for the thread of the windows.
pub fn open_outside(url: &Url) -> std::io::Result<()> {
    crate::outside::launch(outside_url(url).as_str())
}

/// The same without waiting, for a click the webview reports on the thread of
/// the windows: a slow handler must not freeze them.
fn open_outside_detached(url: &Url) -> std::io::Result<()> {
    crate::outside::launch_detached(outside_url(url).as_str())
}

/// The plugin that applies the navigation policy and the platform settings
/// to every webview of the app, including windows opened later.
pub fn plugin<R: Runtime>() -> TauriPlugin<R> {
    tauri::plugin::Builder::new("native-window")
        .on_navigation(on_navigation)
        .on_webview_ready(|webview| configure(&webview))
        .build()
}

fn configure<R: Runtime>(webview: &Webview<R>) {
    #[cfg(target_os = "macos")]
    let result = webview.with_webview(|platform| platform_mac::install(platform.inner()));
    #[cfg(target_os = "windows")]
    let result = {
        let target = webview.clone();
        webview.with_webview(move |platform| {
            platform_win::install(&platform.controller(), move |address, user_initiated| {
                on_frame_navigation(&target, address, user_initiated)
            });
        })
    };
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let result: tauri::Result<()> = {
        let _ = webview;
        Ok(())
    };
    if let Err(error) = result {
        logging::warn("app", &format!("cannot configure a webview: {error}"));
    }
}

// ---- the context menu -------------------------------------------------------

/// What happens to one item of the menu the webview built.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
#[derive(Debug, PartialEq, Eq)]
pub enum MenuItem {
    Keep,
    /// Kept under another title.
    Retitle(&'static str),
    Remove,
}

/// Parts of WebKit's item identifiers (`WKMenuItemIdentifier…` and the
/// private `_WKMenuItemIdentifier…`) that are removed even when they also
/// match a kept part, for example "CopyLinkWithHighlight" or "OpenLinkInNewWindow".
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_REMOVED: &[&str] = &[
    "Reload",
    "Inspect",
    "GoBack",
    "GoForward",
    "NewWindow",
    "DownloadLinkedFile",
    "DownloadMedia",
    "SearchWeb",
    "Share",
    "Translate",
    "LookUp",
    "Speech",
    "Media",
    "Writing",
    "Summar",
    "AutoFill",
    "Font",
    "ParagraphDirection",
    "Substitution",
    "Transformation",
    "Highlight",
    "Services",
    "FullScreen",
    "Fullscreen",
    "Play",
    "Pause",
    "Mute",
    "Loop",
    "PictureInPicture",
    // Copy Subject (lifting an image's subject) and the substitution settings
    // (Smart Copy/Paste and others) contain "Copy" or "Paste" but are not
    // editing items.
    "Subject",
    "Smart",
];

/// Parts of identifiers that are kept.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_KEPT: &[&str] = &[
    "Cut",
    "Copy",
    "Paste",
    "SelectAll",
    "Spelling",
    "Guess",
    "Grammar",
];

/// Standard editing actions kept when an item carries no identifier.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_KEPT_ACTIONS: &[&str] = &["cut:", "copy:", "paste:", "pasteAsPlainText:", "selectAll:"];

/// The action of the items WebKit builds without an identifier: Cut, the
/// spelling items and others. WebKit forwards them to WebCore by tag.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_FORWARD_ACTION: &str = "forwardContextMenuAction:";

/// WebCore's tags (its internal `ContextMenuAction` values) of the forwarded
/// items that are kept: 13 Cut, 15 a spelling guess, 17 Ignore Spelling,
/// 18 Learn Spelling. They are not public API; they were read from WebKit's
/// real menus with the shell checks (`tests/shell.rs`) on 2026-11-22, and
/// those checks fail if a WebKit update changes them.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
const MAC_KEPT_TAGS: &[isize] = &[13, 15, 17, 18];

/// Decides one item of WebKit's context menu on macOS from its identifier,
/// action selector and tag (titles are localised and never looked at).
/// AppKit reports the action as the identifier of an item that has none;
/// such an identifier is treated as absent.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
#[must_use]
pub fn mac_menu_item(identifier: Option<&str>, action: Option<&str>, tag: isize) -> MenuItem {
    let identifier = identifier.filter(|id| !id.is_empty() && Some(*id) != action);
    if let Some(id) = identifier {
        if MAC_REMOVED.iter().any(|part| id.contains(part)) {
            return MenuItem::Remove;
        }
        if id.ends_with("OpenLink") {
            return MenuItem::Retitle("Open Link in Browser");
        }
        if id.ends_with("DownloadImage") {
            return MenuItem::Retitle("Save Image…");
        }
        if MAC_KEPT.iter().any(|part| id.contains(part)) {
            return MenuItem::Keep;
        }
        return MenuItem::Remove;
    }
    match action {
        Some(MAC_FORWARD_ACTION) if MAC_KEPT_TAGS.contains(&tag) => MenuItem::Keep,
        Some(action) if MAC_KEPT_ACTIONS.contains(&action) => MenuItem::Keep,
        _ => MenuItem::Remove,
    }
}

/// Names of WebView2's context menu items (`ICoreWebView2ContextMenuItem::Name`)
/// that are kept on Windows. Spelling suggestions have no fixed name and are
/// kept by their kind instead; see `platform_win`.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
const WIN_KEPT: &[&str] = &[
    "cut",
    "copy",
    "paste",
    "pasteAndMatchStyle",
    "selectAll",
    "copyLinkLocation",
    "copyImage",
    "saveImageAs",
    "spellCheck",
];

/// Decides one item of WebView2's context menu on Windows from its name.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[must_use]
pub fn win_menu_item(name: &str) -> MenuItem {
    if WIN_KEPT.contains(&name) {
        MenuItem::Keep
    } else {
        MenuItem::Remove
    }
}

/// Indices of separators to remove so that the menu has none at either end
/// and never two in a row, given whether each remaining item is a separator.
#[cfg_attr(not(any(target_os = "macos", target_os = "windows")), allow(dead_code))]
#[must_use]
pub fn stray_separators(separators: &[bool]) -> Vec<usize> {
    let mut remove = Vec::new();
    let mut previous_kept_is_separator = true; // a separator at the top goes
    for (index, &is_separator) in separators.iter().enumerate() {
        if is_separator && previous_kept_is_separator {
            remove.push(index);
        } else {
            previous_kept_is_separator = is_separator;
        }
    }
    if previous_kept_is_separator {
        // The last kept item is a separator: drop it too.
        if let Some(last) = (0..separators.len())
            .rev()
            .find(|i| separators[*i] && !remove.contains(i))
        {
            remove.push(last);
        }
    }
    remove.sort_unstable();
    remove
}

// ---- saving images from the message frame ------------------------------------

/// Handles a download the webview started: in this app only "Save Image…"
/// from the context menu does that. The user picks the file; nothing is
/// written without that choice.
pub fn on_download<R: Runtime>(_webview: Webview<R>, event: DownloadEvent<'_>) -> bool {
    match event {
        DownloadEvent::Requested { url, destination } => {
            if !matches!(url.scheme(), "data" | "https") {
                return false;
            }
            let Some(path) = rfd::FileDialog::new()
                .set_file_name(suggested_name(&url))
                .save_file()
            else {
                return false;
            };
            // WebKit refuses to write over an existing file; the save panel
            // already asked whether to replace it.
            if path.exists() && std::fs::remove_file(&path).is_err() {
                return false;
            }
            *destination = path;
            true
        }
        DownloadEvent::Finished { success, .. } => {
            if !success {
                logging::warn("app", "an image could not be saved");
            }
            true
        }
        _ => false,
    }
}

/// A file name for the save panel: the last part of an `https` path, or
/// "image" with the extension of a `data:` URL's type.
#[must_use]
pub fn suggested_name(url: &Url) -> String {
    if url.scheme() == "data" {
        let kind = url.path().split([';', ',']).next().unwrap_or_default();
        let extension = match kind {
            "image/png" => "png",
            "image/jpeg" | "image/jpg" => "jpg",
            "image/gif" => "gif",
            "image/webp" => "webp",
            "image/svg+xml" => "svg",
            _ => "",
        };
        return if extension.is_empty() {
            "image".into()
        } else {
            format!("image.{extension}")
        };
    }
    let last = url
        .path_segments()
        .and_then(|mut segments| segments.next_back())
        .unwrap_or_default();
    let clean: String = last
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .take(80)
        .collect();
    if clean.trim_matches('.').is_empty() {
        "image".into()
    } else {
        clean
    }
}

/// A link of a message frame the user clicked, cancelled in the frame by the
/// UI (card ux-102): decided as a navigation of that frame would be.
#[tauri::command]
pub fn follow_frame_link<R: Runtime>(webview: Webview<R>, url: String) {
    on_frame_navigation(&webview, &url, true);
}

/// The developer tools: only in debug builds, from the View menu or the
/// UI's shortcut, never from a context menu.
#[tauri::command]
pub fn open_devtools<R: Runtime>(webview_window: tauri::WebviewWindow<R>) -> Result<(), String> {
    #[cfg(debug_assertions)]
    {
        webview_window.open_devtools();
        Ok(())
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = webview_window;
        Err("The developer tools are only in development builds.".into())
    }
}

/// Opens the system's emoji and symbol picker for the focused field (card
/// ux-94, D93): on macOS AppKit's Character Viewer, which inserts into the
/// webview's first responder. False where the shell has no picker to open.
#[tauri::command]
pub fn show_character_palette<R: Runtime>(app: tauri::AppHandle<R>) -> bool {
    #[cfg(target_os = "macos")]
    {
        app.run_on_main_thread(order_front_character_palette)
            .is_ok()
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = app;
        false
    }
}

/// `-[NSApplication orderFrontCharacterPalette:]` on the shared application.
/// The workspace denies `unsafe_code`; it is allowed here for the two
/// Objective-C messages, each with its safety argument.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn order_front_character_palette() {
    use objc2::msg_send;
    use objc2::runtime::{AnyClass, AnyObject};
    let Some(class) = AnyClass::get(c"NSApplication") else {
        return;
    };
    // SAFETY: `+[NSApplication sharedApplication]` takes no arguments and
    // returns the process's application object (never released while the
    // app runs); this runs on the main thread, where AppKit must be used.
    let app: *mut AnyObject = unsafe { msg_send![class, sharedApplication] };
    if app.is_null() {
        return;
    }
    // SAFETY: `app` is the live shared application checked above;
    // `orderFrontCharacterPalette:` takes an optional sender (nil here) and
    // returns nothing. Main thread, as above.
    unsafe {
        let _: () = msg_send![app, orderFrontCharacterPalette: std::ptr::null_mut::<AnyObject>()];
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(s: &str) -> Url {
        Url::parse(s).unwrap()
    }

    #[test]
    fn a_frame_writes_only_after_a_click() {
        assert_eq!(
            write_only_when_asked(Navigation::Write, false),
            Navigation::Block
        );
        assert_eq!(
            write_only_when_asked(Navigation::Write, true),
            Navigation::Write
        );
        // The other decisions stay as they were.
        assert_eq!(
            write_only_when_asked(Navigation::OpenOutside, false),
            Navigation::OpenOutside
        );
    }

    #[test]
    fn mailto_keeps_only_the_safe_fields() {
        let cleaned = outside_url(&url(
            "mailto:a@example.test?subject=Hi%20there&ATTACH=%2Fetc%2Fpasswd&body=Text&cc=b@example.test&bcc=c@example.test&from=x@example.test&attachment=~%2F.ssh%2Fid_rsa",
        ));
        assert_eq!(
            cleaned.as_str(),
            "mailto:a@example.test?subject=Hi%20there&body=Text&cc=b@example.test"
        );
        assert_eq!(
            outside_url(&url("mailto:a@example.test?attach=x&%61ttach=y")).as_str(),
            "mailto:a@example.test"
        );
        // Web addresses are left as they are.
        let web = url("https://example.test/a?attach=1");
        assert_eq!(outside_url(&web), web);
    }

    #[test]
    fn app_pages_and_frames_stay() {
        for s in [
            "tauri://localhost/index.html?window=settings",
            "http://tauri.localhost/index.html",
            "about:srcdoc",
            "about:blank",
        ] {
            assert_eq!(navigation(&url(s), false), Navigation::Allow, "{s}");
        }
    }

    #[test]
    fn dev_server_only_in_debug() {
        let dev = url("http://localhost:5173/");
        assert_eq!(navigation(&dev, true), Navigation::Allow);
        assert_eq!(navigation(&dev, false), Navigation::OpenOutside);
        assert_eq!(
            navigation(&url("http://localhost:8080/"), true),
            Navigation::OpenOutside
        );
    }

    #[test]
    fn web_and_mail_addresses_open_outside() {
        for s in [
            "https://www.example.org/more",
            "http://example.net/",
            "https://tauri.localhost/", // only plain http is the bundled UI
        ] {
            assert_eq!(navigation(&url(s), false), Navigation::OpenOutside, "{s}");
        }
    }

    #[test]
    fn suspicious_links_of_mail_ask_first() {
        let id = "0123456789abcdef";
        assert_eq!(
            navigation(&url(&format!("https://nomailer-link.invalid/{id}")), false),
            Navigation::Warn(id.to_owned())
        );
        // Anything else on the reserved host is neither a warning nor opened.
        for s in [
            "https://nomailer-link.invalid/0123456789ABCDEF",
            "https://nomailer-link.invalid/x",
            "https://nomailer-link.invalid/0123456789abcdef?x=1",
            "https://user@nomailer-link.invalid/0123456789abcdef",
            "https://nomailer-link.invalid:8443/0123456789abcdef",
            "http://nomailer-link.invalid/0123456789abcdef",
            "https://NOMAILER-LINK.INVALID./0123456789abcdef",
        ] {
            assert_eq!(navigation(&url(s), false), Navigation::Block, "{s}");
        }
    }

    #[test]
    fn an_email_address_is_written_to_only_from_a_window_that_shows_mail() {
        let address = url("mailto:someone@example.test?subject=Hi");
        assert_eq!(navigation(&address, false), Navigation::Write);
        assert_eq!(frame_navigation(&address, true), Navigation::Write);
        assert_eq!(frame_navigation(&address, false), Navigation::Block);
        for label in ["main", "message-7"] {
            assert!(shows_messages(label), "{label}");
        }
        for label in ["settings", "reminders", "composer-7", "mainly"] {
            assert!(!shows_messages(label), "{label}");
        }
        assert!(mail_address(" mailto:?subject=x ").is_some());
        for other in [
            "https://example.test/",
            "file:///etc/hosts",
            "a@example.test",
        ] {
            assert!(mail_address(other).is_none(), "{other}");
        }
    }

    #[test]
    fn confirmed_mail_links_open_only_web_addresses() {
        assert_eq!(
            mail_link("https://203.0.113.7/a").map(|u| u.to_string()),
            Some("https://203.0.113.7/a".into())
        );
        assert!(mail_link(" http://user@example.test/ ").is_some());
        for s in [
            "mailto:a@example.test",
            "file:///etc/hosts",
            "javascript:alert(1)",
            "https://nomailer-link.invalid/0123456789abcdef",
            "http://tauri.localhost/index.html",
            "tauri://localhost/",
            "not a url",
        ] {
            assert!(mail_link(s).is_none(), "{s}");
        }
    }

    #[test]
    fn frames_of_mail_never_leave_their_document() {
        assert_eq!(
            frame_navigation(&url("about:srcdoc"), false),
            Navigation::Allow
        );
        for s in [
            "http://tauri.localhost/index.html",
            "tauri://localhost/",
            "file:///C:/Windows/win.ini",
            "data:text/html,x",
        ] {
            assert_eq!(frame_navigation(&url(s), true), Navigation::Block, "{s}");
        }
        let web = url("https://example.test/");
        assert_eq!(frame_navigation(&web, true), Navigation::OpenOutside);
        // A redirect nobody asked for opens nothing and asks nothing.
        assert_eq!(frame_navigation(&web, false), Navigation::Block);
        let warned = url("https://nomailer-link.invalid/0123456789abcdef");
        assert_eq!(frame_navigation(&warned, false), Navigation::Block);
        assert!(matches!(
            frame_navigation(&warned, true),
            Navigation::Warn(_)
        ));
    }

    #[test]
    fn everything_else_is_refused() {
        for s in [
            "file:///etc/hosts",
            "javascript:alert(1)",
            "data:text/html,<p>x</p>",
            "tauri://example.org/",
            "ftp://example.org/",
            "about:config",
            "blob:tauri://localhost/123",
        ] {
            assert_eq!(navigation(&url(s), false), Navigation::Block, "{s}");
        }
    }

    #[test]
    fn mac_menu_keeps_editing_and_link_items_only() {
        use MenuItem::*;
        let cases = [
            ("WKMenuItemIdentifierReload", Remove),
            ("WKMenuItemIdentifierInspectElement", Remove),
            ("WKMenuItemIdentifierGoBack", Remove),
            ("WKMenuItemIdentifierOpenLinkInNewWindow", Remove),
            ("WKMenuItemIdentifierDownloadLinkedFile", Remove),
            ("WKMenuItemIdentifierSearchWeb", Remove),
            ("WKMenuItemIdentifierShareMenu", Remove),
            ("WKMenuItemIdentifierLookUp", Remove),
            ("WKMenuItemIdentifierTranslate", Remove),
            ("WKMenuItemIdentifierSpeechMenu", Remove),
            ("_WKMenuItemIdentifierCopyLinkWithHighlight", Remove),
            ("WKMenuItemIdentifierCopy", Keep),
            ("WKMenuItemIdentifierPaste", Keep),
            ("WKMenuItemIdentifierCopyLink", Keep),
            ("WKMenuItemIdentifierCopyImage", Keep),
            (
                "WKMenuItemIdentifierOpenLink",
                Retitle("Open Link in Browser"),
            ),
            ("WKMenuItemIdentifierDownloadImage", Retitle("Save Image…")),
            ("WKMenuItemIdentifierSomethingNew", Remove),
            ("WKMenuItemIdentifierCopySubject", Remove),
            ("WKMenuItemIdentifierSmartCopyPaste", Remove),
        ];
        for (id, expected) in cases {
            assert_eq!(mac_menu_item(Some(id), None, 0), expected, "{id}");
        }
    }

    #[test]
    fn mac_items_without_identifier_go_by_action() {
        assert_eq!(mac_menu_item(None, Some("cut:"), 0), MenuItem::Keep);
        assert_eq!(
            mac_menu_item(Some(""), Some("selectAll:"), 0),
            MenuItem::Keep
        );
        assert_eq!(mac_menu_item(None, Some("reload:"), 0), MenuItem::Remove);
        assert_eq!(mac_menu_item(None, None, 0), MenuItem::Remove);
    }

    #[test]
    fn mac_identifier_that_is_only_the_action_goes_by_action() {
        // AppKit reports an item's action as its identifier when none is set.
        assert_eq!(mac_menu_item(Some("cut:"), Some("cut:"), 0), MenuItem::Keep);
        assert_eq!(
            mac_menu_item(Some("reload:"), Some("reload:"), 0),
            MenuItem::Remove
        );
    }

    #[test]
    fn mac_forwarded_items_go_by_tag() {
        // Cut, spelling guesses, Ignore Spelling and Learn Spelling carry no
        // identifier; WebKit forwards them with WebCore's tag (seen with the
        // shell checks, `tests/shell.rs`).
        let forward = Some("forwardContextMenuAction:");
        for tag in [13, 15, 17, 18] {
            assert_eq!(
                mac_menu_item(forward, forward, tag),
                MenuItem::Keep,
                "{tag}"
            );
        }
        for tag in [0, 12, 14, 16, 19, 1000] {
            assert_eq!(
                mac_menu_item(forward, forward, tag),
                MenuItem::Remove,
                "{tag}"
            );
        }
    }

    #[test]
    fn windows_menu_keeps_editing_items_only() {
        for name in [
            "cut",
            "copy",
            "paste",
            "selectAll",
            "copyLinkLocation",
            "saveImageAs",
        ] {
            assert_eq!(win_menu_item(name), MenuItem::Keep, "{name}");
        }
        for name in [
            "back",
            "forward",
            "reload",
            "saveAs",
            "print",
            "inspectElement",
            "other",
        ] {
            assert_eq!(win_menu_item(name), MenuItem::Remove, "{name}");
        }
    }

    #[test]
    fn separators_are_tidied() {
        assert_eq!(stray_separators(&[]), Vec::<usize>::new());
        assert_eq!(stray_separators(&[true]), vec![0]);
        assert_eq!(stray_separators(&[true, false, true]), vec![0, 2]);
        assert_eq!(stray_separators(&[false, true, true, false]), vec![2]);
        assert_eq!(stray_separators(&[false, true, false]), Vec::<usize>::new());
        assert_eq!(stray_separators(&[false, true, true]), vec![1, 2]);
    }

    #[test]
    fn save_names_are_plain() {
        assert_eq!(
            suggested_name(&url("data:image/png;base64,AAAA")),
            "image.png"
        );
        assert_eq!(suggested_name(&url("data:application/x-foo,AAAA")), "image");
        assert_eq!(
            suggested_name(&url("https://img.example.org/a/b/logo-2x.png?x=1")),
            "logo-2x.png"
        );
        assert_eq!(suggested_name(&url("https://img.example.org/")), "image");
        assert_eq!(
            suggested_name(&url("https://img.example.org/%2E%2E")),
            "image"
        );
    }
}
