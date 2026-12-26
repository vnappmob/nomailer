//! Shell checks in a real WKWebView (card qa-01; architecture document,
//! "Test automation").
//!
//! Starts a Tauri app with the shell's own navigation plugin and menu bar,
//! hidden windows only and the activation policy "prohibited", so it never
//! shows a window, a Dock icon or a menu bar and never takes focus. It then
//! checks, in the system's WKWebView:
//!
//! - the menu bar the shell builds;
//! - the tray menu (card ux-107) built from a synthetic snapshot, as a
//!   menu only: no tray icon is created;
//! - that the context-menu filter is installed on the webview's class, and
//!   what it does to menus made of WebKit's real item identifiers;
//! - the menus WebKit itself builds for a right-click on plain text, a text
//!   field, selected text, a link, an image and a link in a sandboxed
//!   `srcdoc` frame. The right-click is a synthetic `NSEvent` sent to the
//!   view object, not to the screen, and AppKit's methods that would show a
//!   menu are replaced in this process so that nothing is ever shown;
//! - the navigation policy: links open outside (through a fake `open` on
//!   `PATH`, so no browser starts), a suspicious link of mail (card ux-101)
//!   opens nothing and tells the window, everything else is refused;
//! - that the page can read which link of a sandboxed message frame is
//!   under the pointer or focused (the hover chip of card ux-101);
//! - keys a browser uses for reload, zoom, history and the inspector;
//! - with the built UI (`ui/dist`), its styles and its context-menu handling.
//!
//! AppKit needs the main thread, which the default test harness does not
//! give, so this file has its own `main` (`harness = false`). The shell's
//! `native.rs` and `menu.rs` are compiled in with `#[path]`; the few shell
//! modules they call are replaced by the stubs below.
//!
//! macOS only; elsewhere it prints that it was skipped.

// Objective-C messages to AppKit and WebKit objects need `unsafe`; each use
// says why it is sound. Checks fail by panicking, as tests do.
#![allow(unsafe_code, clippy::unwrap_used, clippy::expect_used)]

#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod logging {
    pub fn info(_: &str, _: &str) {}
    pub fn warn(_: &str, message: &str) {
        crate::mac::WARNINGS
            .lock()
            .unwrap()
            .push(message.to_owned());
    }
}
#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod notices {
    pub const MENU_ID: &str = "open-licences";
    pub fn on_menu_event(_: &tauri::AppHandle, _: &str) {}
}
#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod windows {
    pub async fn open_settings(_: tauri::AppHandle, _: Option<String>) -> Result<(), String> {
        Ok(())
    }
}
#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod quit {
    use std::sync::atomic::{AtomicUsize, Ordering};
    /// Quits the user asked for (the app's own `quit::request`).
    pub static REQUESTS: AtomicUsize = AtomicUsize::new(0);
    pub fn request(_: &tauri::AppHandle) {
        REQUESTS.fetch_add(1, Ordering::SeqCst);
    }
    /// Times the last window closing reached the app.
    pub static LAST_CLOSED: AtomicUsize = AtomicUsize::new(0);
    pub fn last_window_closed(_: &tauri::AppHandle) {
        LAST_CLOSED.fetch_add(1, Ordering::SeqCst);
    }
}
#[cfg(target_os = "macos")]
#[allow(unused_imports)]
#[path = "../src/chrome.rs"]
mod chrome;
#[cfg(target_os = "macos")]
#[path = "../src/last_window.rs"]
mod last_window;
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/menu.rs"]
mod menu;
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/native.rs"]
mod native;
// The real one: these checks record what it runs with a fake `open`.
#[cfg(target_os = "macos")]
// Its unit tests are not run here (`harness = false`).
#[allow(dead_code, unused_imports)]
#[path = "../src/outside.rs"]
mod outside;
#[cfg(target_os = "macos")]
#[path = "../src/quit_guard.rs"]
mod quit_guard;
#[cfg(target_os = "macos")]
// Their unit tests are not run here (`harness = false`).
#[allow(dead_code, unused_imports)]
#[path = "../src/tray_menu.rs"]
mod tray_menu;
#[cfg(target_os = "macos")]
// Their unit tests are not run here (`harness = false`).
#[allow(dead_code, unused_imports)]
#[path = "../src/tray_model.rs"]
mod tray_model;
#[cfg(target_os = "macos")]
#[allow(dead_code)]
#[path = "../src/window_state.rs"]
mod window_state;

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("shell checks: skipped (macOS only)");
}

#[cfg(target_os = "macos")]
fn main() {
    mac::main();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::borrow::Cow;
    use std::ffi::{CStr, c_char, c_void};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use objc2::rc::Retained;
    use objc2::runtime::{AnyClass, AnyObject, Bool, Imp, Sel};
    use objc2::{Encode, Encoding, class, msg_send, sel};
    use objc2_foundation::NSString;
    use serde_json::Value;
    use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
    use tauri::{
        AppHandle, Listener, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry,
    };

    use crate::{
        chrome, last_window, menu, native, quit, quit_guard, tray_menu, tray_model, window_state,
    };

    /// Warnings the shell logged.
    pub static WARNINGS: Mutex<Vec<String>> = Mutex::new(Vec::new());

    // ---- results ---------------------------------------------------------

    static RESULTS: Mutex<Vec<(String, Result<(), String>)>> = Mutex::new(Vec::new());

    fn record(name: &str, result: Result<(), String>) {
        match &result {
            Ok(()) => println!("  ok    {name}"),
            Err(e) => println!("  FAIL  {name}: {e}"),
        }
        RESULTS.lock().unwrap().push((name.to_owned(), result));
    }

    fn verify(name: &str, ok: bool, detail: impl FnOnce() -> String) {
        record(name, if ok { Ok(()) } else { Err(detail()) });
    }

    // ---- the pages -------------------------------------------------------

    /// A synthetic page with one element per case, at fixed places.
    const CHECK_PAGE: &str = r#"<!doctype html>
<html><head><meta charset="utf-8"><title>check</title>
<meta http-equiv="Content-Security-Policy" content="default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-src http: https:">
<style>
  body { margin: 0; font: 16px sans-serif; }
  .at { position: absolute; left: 10px; width: 300px; height: 40px; margin: 0; }
  #plain { top: 10px; } #words { top: 60px; } #field { top: 110px; height: 60px; }
  #link { top: 190px; display: block; } #image { top: 240px; width: 40px; height: 40px; }
  #frame { top: 300px; height: 80px; border: 0; }
</style></head><body>
<div id="plain" class="at">Plain text of the page</div>
<p id="words" class="at">Selected words of the page</p>
<textarea id="field" class="at" spellcheck="true">Thiss sentense has mispelled wordz</textarea>
<a id="link" class="at" href="https://example.test/page">A link</a>
<img id="image" class="at" alt="" src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==">
<iframe id="frame" class="at" sandbox="" referrerpolicy="no-referrer"
  srcdoc="<body style='margin:0'><a href='https://example.test/frame' style='display:block;height:40px;font:16px sans-serif'>A link in the frame</a></body>"></iframe>
<iframe id="frame2" class="at" style="left:330px;top:300px;height:80px;border:0" sandbox="allow-same-origin" referrerpolicy="no-referrer"
  srcdoc="<body style='margin:0'><a href='https://example.test/frame2' style='display:block;height:40px;font:16px sans-serif'>Same origin frame</a></body>"></iframe>
<iframe id="frame3" class="at" style="left:650px;top:300px;height:80px;border:0;width:140px" sandbox="allow-same-origin" referrerpolicy="no-referrer"
  srcdoc="<!doctype html><html><head><meta charset='utf-8'><meta http-equiv='x-dns-prefetch-control' content='off'><meta name='referrer' content='no-referrer'><meta http-equiv='Content-Security-Policy' content=&quot;default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:; form-action 'none'&quot;></head><body style='margin:0'><a href='https://example.test/frame3' rel='noopener noreferrer' style='display:block;height:40px;font:16px sans-serif'>App frame</a></body></html>"></iframe>
<iframe id="frame4" class="at" style="top:400px;height:80px;border:0" sandbox="allow-same-origin" referrerpolicy="no-referrer"
  srcdoc="<!doctype html><html><head><meta charset='utf-8'><meta http-equiv='Content-Security-Policy' content=&quot;default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:; form-action 'none'&quot;></head><body style='margin:0'><a href='https://nomailer-link.invalid/0123456789abcdef' rel='noopener noreferrer' style='display:block;height:40px;font:16px sans-serif'>billing.example.com</a></body></html>"></iframe>
<script>window.marker = String(Math.random());</script>
</body></html>"#;

    /// The sandbox of the message frames on macOS (`messageSandbox.ts`, D119).
    const MESSAGE_SANDBOX: &str = "allow-same-origin allow-top-navigation-to-custom-protocols";

    /// A message with email addresses, rendered by the core, in a frame like
    /// the reading pane's (card ux-141): one the sender linked, one in the
    /// text. Shown in a window labelled as the main window.
    fn mail_page() -> String {
        let raw = b"From: a@example.test\r\nContent-Type: text/html\r\n\r\n\
            <a href=\"mailto:ann@example.test?subject=Hi&amp;attach=/etc/hosts&amp;bcc=eve@example.test\" style=\"display:block;height:40px\">Write to Ann</a>\
            <div style=\"height:40px\">bob@example.test</div>";
        let rendered = nomailer_core::message::render_as(
            raw,
            nomailer_core::message::RenderOptions {
                text_links: true,
                ..Default::default()
            },
        );
        let srcdoc = rendered
            .html
            .unwrap()
            .replace('&', "&amp;")
            .replace('"', "&quot;");
        // The app's own rule for what a frame may load, on macOS.
        let config: Value = serde_json::from_str(include_str!("../tauri.macos.conf.json")).unwrap();
        let frames = config["app"]["security"]["csp"]["frame-src"]
            .as_str()
            .unwrap();
        // The flags checked here are the ones the UI gives its frames.
        assert!(
            include_str!("../../../ui/src/lib/messageSandbox.ts")
                .contains(&format!("? \"{MESSAGE_SANDBOX}\" :")),
            "messageSandbox.ts has other flags"
        );
        format!(
            r#"<!doctype html><html><head><meta charset="utf-8"><title>mail</title>
<meta http-equiv="Content-Security-Policy" content="default-src 'self'; script-src 'self' 'unsafe-inline'; style-src 'self' 'unsafe-inline'; frame-src {frames}"></head>
<body style="margin:0"><iframe id="mail" style="position:absolute;left:0;top:0;width:500px;height:400px;border:0" sandbox="{MESSAGE_SANDBOX}" referrerpolicy="no-referrer" srcdoc="{srcdoc}"></iframe>
<script>window.marker = 'mail';</script></body></html>"#
        )
    }

    /// A conversation as `Thread.svelte` lays it out: a `.thread` scroller
    /// with the UI's own styles (`app.css`, root marked `data-native`) and
    /// message frames sandboxed and sized as `autoHeight.ts` does, each
    /// holding a message document of the core (`html_document`, so with
    /// `FRAME_STYLE`) taller than the window.
    fn thread_page() -> String {
        let paragraphs: String = (1..=60)
            .map(|i| format!("<p>Paragraph {i} of a long synthetic message.</p>"))
            .collect();
        let doc = nomailer_core::message::html_document(&format!(
            "<a href='https://example.test/'>A link</a>{paragraphs}"
        ));
        let srcdoc = doc
            .replace('&', "&amp;")
            .replace('"', "&quot;")
            .replace('<', "&lt;");
        let frame = format!(
            r#"<section class="card"><iframe class="body" sandbox="allow-same-origin" referrerpolicy="no-referrer" srcdoc="{srcdoc}"></iframe></section>"#
        );
        let framed = |class: &str, bodies: Vec<String>| -> String {
            bodies
                .iter()
                .map(|body| {
                    let (clean, _) = nomailer_core::message::sanitize_html(body);
                    let srcdoc = nomailer_core::message::html_document(&clean)
                        .replace('&', "&amp;")
                        .replace('"', "&quot;")
                        .replace('<', "&lt;");
                    format!(
                        r#"<section class="card"><iframe class="{class}" sandbox="allow-same-origin" srcdoc="{srcdoc}"></iframe></section>"#
                    )
                })
                .collect()
        };
        let wide = framed("wide", wide_bodies());
        let still = framed("wide still", still_wide_bodies());
        format!(
            r#"<!doctype html>
<html data-native><head><meta charset="utf-8"><title>thread</title>
<style>{css}
body {{ margin: 0; height: 100vh; display: flex; flex-direction: column; }}
.thread {{ flex: 1; min-height: 0; overflow-y: auto; display: flex; flex-direction: column; gap: 12px; padding: 0 24px 24px; }}
.head {{ flex: none; height: 60px; }}
.card {{ flex: none; position: relative; overflow: hidden; overscroll-behavior: auto; }}
.body {{ display: block; border: 0; width: 100%; height: 120px; }}
.wide {{ display: block; border: 0; width: 520px; height: 120px; }}
</style></head><body>
<div class="thread"><div class="head">Conversation</div>{frame}{frame}{wide}{still}</div>
<script>
  for (const frame of document.querySelectorAll('iframe')) {{
    frame.addEventListener('load', () => {{
      const doc = frame.contentDocument;
      doc.documentElement.style.overflowY = 'hidden';
      doc.documentElement.style.overflowX = 'auto';
      const fit = () => {{
        const bar = Math.max(0, doc.defaultView.innerHeight - doc.documentElement.clientHeight);
        frame.style.height = Math.ceil(Math.max(doc.documentElement.offsetHeight, doc.body.scrollHeight) + bar) + 'px';
      }};
      new ResizeObserver(fit).observe(doc.documentElement);
      fit();
    }});
  }}
  window.marker = 'thread';
</script>
</body></html>"#,
            css = include_str!("../../../ui/src/app.css"),
        )
    }

    /// Synthetic messages whose code or quotes made a message wider than the
    /// reading pane before card ux-75: a long preformatted line in nested
    /// quotes, inline code in a table, Gmail's and Apple Mail's
    /// quotes, and a message style or attribute that sets `white-space: pre`
    /// or `nowrap`.
    fn wide_bodies() -> Vec<String> {
        let token = format!("{}/{}", "x".repeat(40), "abcdefghij".repeat(30));
        let line = format!("const value = someFunction({});", "argument, ".repeat(30));
        vec![
            format!(
                "<blockquote><blockquote><blockquote><pre>{line}\n{token}</pre></blockquote></blockquote></blockquote>"
            ),
            format!("<p>Run <code>{token}</code> now.</p>"),
            format!("<table width=\"420\"><tr><td><pre>{line}</pre></td></tr></table>"),
            format!("<table width=\"420\"><tr><td>See <code>{line}</code></td></tr></table>"),
            format!(
                "<div class=\"gmail_quote\"><blockquote class=\"gmail_quote\" style=\"margin:0 0 0 .8ex;border-left:1px solid #ccc;padding-left:1ex\"><pre>{line}</pre><code>{token}</code></blockquote></div>"
            ),
            format!(
                "<blockquote type=\"cite\"><div><code>{token}</code></div><pre>{token}</pre></blockquote>"
            ),
            format!(
                "<style>pre{{white-space:pre}}</style><blockquote><pre>{line}</pre></blockquote>"
            ),
            format!("<blockquote><pre style=\"white-space:pre\">{line}</pre></blockquote>"),
            format!("<style>code{{white-space:nowrap}}</style><p><code>{line}</code></p>"),
            vs_code_clipboard(&line, &token),
            newsletter_with_code(420),
            format!(
                "<blockquote type=\"cite\">{}</blockquote>",
                vs_code_clipboard(&line, &token)
            ),
            format!(
                "<p>See <span style=\"font-family: Consolas, monospace; white-space: pre;\">{line}</span> above.</p>"
            ),
            format!("<div style=\"white-space: nowrap\">{line}</div>"),
            format!(
                "<table width=\"420\"><tr><td><div style=\"font-family: monospace; white-space: pre\">{line}</div></td></tr></table>"
            ),
        ]
    }

    /// Code copied from Visual Studio Code, as its clipboard HTML is laid
    /// out: one `div` with `white-space: pre` holding a `div` per line of
    /// coloured `span`s. Synthetic code.
    fn vs_code_clipboard(line: &str, token: &str) -> String {
        format!(
            "<div style=\"color: #cccccc;background-color: #1f1f1f;font-family: Menlo, Monaco, 'Courier New', monospace;font-weight: normal;font-size: 12px;line-height: 18px;white-space: pre;\">\
             <div><span style=\"color: #569cd6;\">function</span><span style=\"color: #cccccc;\"> </span><span style=\"color: #dcdcaa;\">example</span><span style=\"color: #cccccc;\">() {{</span></div>\
             <div><span style=\"color: #cccccc;\">    {line}</span></div>\
             <div><span style=\"color: #ce9178;\">    \"{token}\"</span></div>\
             <div><span style=\"color: #cccccc;\">}}</span></div></div>"
        )
    }

    /// A newsletter laid out in fixed-width tables with a single-cell table
    /// holding a link around inline code: a string of 130 characters without
    /// spaces, which stretched every table around it (ux-75). Synthetic.
    fn newsletter_with_code(width: u32) -> String {
        let inner = width - 80;
        let token = "abcdefghij".repeat(13);
        format!(
            "<table width=\"{width}\" align=\"center\" style=\"min-width:{width}px;width:{width}px\"><tr><td>\
             <table width=\"{inner}\" style=\"max-width:{width}px;width:{inner}px\"><tr><td style=\"color:#455a64;font-size:14px;line-height:24px\">\
             <p>An update about your plan.</p><ul><li>First change.</li><li>Second change.</li></ul>\
             <table bgcolor=\"#f5f5f5\" cellpadding=\"8\"><tr><td style=\"border:solid #000000 0.1px;color:#808080\">\
             <a href=\"https://example.test/\" style=\"text-decoration:none;color:#898989\"><code>{token}</code></a>\
             </td></tr></table><p>Thank you.</p></td></tr></table></td></tr></table>"
        )
    }

    /// Synthetic messages that are wider than a 520 px frame after every
    /// wrapping rule (card ux-75): a fixed-width newsletter table, a `nowrap`
    /// table cell, a large picture and a fixed-width block. Each must scroll
    /// sideways inside its own frame, and a vertical wheel must still reach
    /// the conversation.
    fn still_wide_bodies() -> Vec<String> {
        let line = format!("Total due {}", "and more ".repeat(30));
        vec![
            "<table width=\"900\"><tr><td>Newsletter column one</td><td>Column two</td></tr></table>".to_owned(),
            format!("<table><tr><td style=\"white-space: nowrap\">{line}</td></tr></table>"),
            format!("<img width=\"1200\" height=\"40\" alt=\"Banner\" src=\"data:image/gif;base64,{GIF}\">"),
            format!("<div style=\"width: 900px\">{line}</div>"),
        ]
    }

    /// A 1 by 1 pixel GIF.
    const GIF: &str = "R0lGODlhAQABAIAAAP///wAAACH5BAEAAAAALAAAAAABAAEAAAICRAEAOw==";

    /// Serves the check pages, and the built UI from `ui/dist` when present.
    struct Pages {
        dist: Option<PathBuf>,
        thread: String,
    }

    impl tauri::Assets<Wry> for Pages {
        fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
            let path = key.as_ref().trim_start_matches('/');
            if path == "check.html" {
                return Some(Cow::Borrowed(CHECK_PAGE.as_bytes()));
            }
            if path == "mail.html" {
                return Some(Cow::Owned(mail_page().into_bytes()));
            }
            if path == "thread.html" {
                return Some(Cow::Borrowed(self.thread.as_bytes()));
            }
            let dist = self.dist.as_ref()?;
            if path.split('/').any(|part| part == "..") {
                return None;
            }
            std::fs::read(dist.join(path)).ok().map(Cow::Owned)
        }
        fn iter(&self) -> Box<AssetsIter<'_>> {
            Box::new(std::iter::empty())
        }
        fn csp_hashes(&self, _: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
            Box::new(std::iter::empty())
        }
    }

    fn ui_dist() -> Option<PathBuf> {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist");
        dist.join("index.html").is_file().then_some(dist)
    }

    // ---- start-up ----------------------------------------------------------

    pub fn main() {
        let started = Instant::now();
        let opens = fake_open();
        let dist = ui_dist();
        let context = tauri::test::mock_context::<Wry, _>(Pages {
            dist: dist.clone(),
            thread: thread_page(),
        });
        let mut app = tauri::Builder::<Wry>::default()
            .plugin(native::plugin())
            .enable_macos_default_menu(false)
            .activate_ignoring_other_apps(false)
            .on_menu_event(|app, event| menu::on_menu_event(app, event.id().as_ref()))
            .setup(move |app| {
                if let Some(bar) = menu::menu(app.handle())? {
                    app.set_menu(bar)?;
                }
                let check = hidden(app.handle(), "check", "check.html")?;
                let thread = hidden(app.handle(), "thread", "thread.html")?;
                let ui = match dist {
                    Some(_) => Some(hidden(app.handle(), "ui", "index.html")?),
                    None => None,
                };
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run(&handle, &check, &thread, ui.as_ref(), &opens);
                    }));
                    if outcome.is_err() {
                        record("checks ran to the end", Err("a check panicked".into()));
                    }
                    finish(started, &opens);
                });
                Ok(())
            })
            .build(context)
            .expect("the check app starts");
        app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
        app.run(|handle, event| {
            last_window::on_run_event(handle, &event);
            // Whatever the shell did, the checks go on: an exit here would
            // end the process as if they had passed.
            if let tauri::RunEvent::ExitRequested {
                code: None, api, ..
            } = &event
            {
                api.prevent_exit();
            }
        });
    }

    /// Closing the last window, whichever it is, is handed to the app, which
    /// asks before quitting while mail waits (card ux-144, D103). Windows are
    /// destroyed, as `close_composer` and `close_message` do, which sends no
    /// close request. Runs last: it leaves no window.
    fn last_window_asks_first(handle: &AppHandle) {
        use std::sync::atomic::Ordering;
        let asked = || quit::LAST_CLOSED.load(Ordering::SeqCst);
        let open = || handle.webview_windows().len();
        let mut early = false;
        // The first window made goes first, so another one is the last.
        let mut labels: Vec<String> = handle.webview_windows().into_keys().collect();
        labels.sort_by_key(|label| label != "check");
        for (i, label) in labels.iter().enumerate() {
            early |= asked() != 0;
            if let Some(window) = handle.get_webview_window(label) {
                let _ = window.destroy();
            }
            let left = labels.len() - i - 1;
            let deadline = Instant::now() + Duration::from_secs(5);
            while open() > left && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(10));
            }
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while asked() == 0 && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(10));
        }
        verify(
            "quit: closing the last window, not the main one, asks the app",
            !early && open() == 0 && asked() == 1,
            || {
                format!(
                    "asked {} times, {} windows left, early: {early}",
                    asked(),
                    open()
                )
            },
        );
    }

    /// A window that is never shown and never focused.
    fn hidden(handle: &AppHandle, label: &str, page: &str) -> tauri::Result<WebviewWindow> {
        WebviewWindowBuilder::new(handle, label, WebviewUrl::App(page.into()))
            .visible(false)
            .focused(false)
            .focusable(false)
            .inner_size(800.0, 600.0)
            .build()
    }

    /// Destroys a window and waits until the event loop has handled its end.
    /// tauri-runtime-wry finds a window's `Destroyed` event by the address of
    /// its `NSWindow`: a window built before that event is handled can get
    /// the same address, and is then forgotten in place of the old one (every
    /// later call on it fails with `FailedToReceiveMessage`).
    fn gone(window: WebviewWindow) {
        let (tx, rx) = mpsc::channel();
        window.on_window_event(move |event| {
            if matches!(event, tauri::WindowEvent::Destroyed) {
                let _ = tx.send(());
            }
        });
        if window.destroy().is_ok() {
            let _ = rx.recv_timeout(Duration::from_secs(3));
        }
    }

    fn finish(started: Instant, opens: &FakeOpen) {
        let results = RESULTS.lock().unwrap();
        let failed = results.iter().filter(|(_, r)| r.is_err()).count();
        println!(
            "\nshell checks: {} passed, {failed} failed, {:.1}s",
            results.len() - failed,
            started.elapsed().as_secs_f64()
        );
        let _ = std::fs::remove_dir_all(&opens.dir);
        std::process::exit(i32::from(failed > 0));
    }

    // ---- a fake `open` -----------------------------------------------------

    /// The shell opens links with `open`; a script of that name first on
    /// `PATH` records the address instead, so no browser starts.
    struct FakeOpen {
        dir: PathBuf,
        log: PathBuf,
        /// Whether the shell's `Command::new("open")` reaches the fake one.
        works: bool,
    }

    impl FakeOpen {
        fn lines(&self) -> Vec<String> {
            std::fs::read_to_string(&self.log)
                .unwrap_or_default()
                .lines()
                .map(str::to_owned)
                .collect()
        }
    }

    fn fake_open() -> FakeOpen {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("nomailer-shell-check-{}", std::process::id()));
        let bin = dir.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let log = dir.join("open.log");
        let script = bin.join("open");
        std::fs::write(
            &script,
            format!(
                "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\" >> '{}'; done\n",
                log.display()
            ),
        )
        .unwrap();
        std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
        let path = std::env::var("PATH").unwrap_or_default();
        // SAFETY: called at the start of `main`, before any other thread exists.
        unsafe { std::env::set_var("PATH", format!("{}:{path}", bin.display())) };
        let probe = std::process::Command::new("open")
            .arg("probe:")
            .status()
            .is_ok_and(|s| s.success());
        let fake = FakeOpen {
            dir,
            log,
            works: false,
        };
        let works = probe && fake.lines() == ["probe:"];
        let _ = std::fs::remove_file(&fake.log);
        FakeOpen { works, ..fake }
    }

    // ---- helpers -----------------------------------------------------------

    /// Evaluates a script in the webview and returns its JSON result.
    fn eval(window: &WebviewWindow, script: &str) -> Value {
        let (tx, rx) = mpsc::channel();
        window
            .eval_with_callback(script, move |result| {
                let _ = tx.send(result);
            })
            .unwrap();
        let text = rx.recv_timeout(Duration::from_secs(5)).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or(Value::Null)
    }

    fn wait_for(window: &WebviewWindow, script: &str, timeout: Duration) -> bool {
        let until = Instant::now() + timeout;
        while Instant::now() < until {
            if eval(window, script) == Value::Bool(true) {
                return true;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        false
    }

    /// Runs `f` on the main thread with the window's `WKWebView`.
    fn with_view<T: Send + 'static>(
        window: &WebviewWindow,
        f: impl FnOnce(&AnyObject) -> T + Send + 'static,
    ) -> T {
        let (tx, rx) = mpsc::channel();
        window
            .with_webview(move |platform| {
                // SAFETY: Tauri passes its live `WKWebView` on the main thread
                // for the duration of this closure.
                let view: &AnyObject = unsafe { &*platform.inner().cast::<AnyObject>() };
                let _ = tx.send(f(view));
            })
            .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    fn on_main<T: Send + 'static>(handle: &AppHandle, f: impl FnOnce() -> T + Send + 'static) -> T {
        let (tx, rx) = mpsc::channel();
        handle
            .run_on_main_thread(move || {
                let _ = tx.send(f());
            })
            .unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap()
    }

    // ---- Objective-C -------------------------------------------------------

    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct Point {
        x: f64,
        y: f64,
    }

    // SAFETY: `NSPoint` is `CGPoint`, a struct of two doubles, on 64-bit macOS.
    unsafe impl Encode for Point {
        const ENCODING: Encoding = Encoding::Struct("CGPoint", &[f64::ENCODING, f64::ENCODING]);
    }

    fn ns(s: &str) -> Retained<NSString> {
        NSString::from_str(s)
    }

    /// One item of an `NSMenu`, as the checks see it.
    #[derive(Clone, Debug)]
    pub struct Item {
        identifier: String,
        tag: isize,
        action: String,
        title: String,
        separator: bool,
    }

    fn items(menu: &AnyObject) -> Vec<Item> {
        // SAFETY: `menu` is an `NSMenu` on the main thread; these are public
        // AppKit methods with these return types.
        unsafe {
            let count: isize = msg_send![menu, numberOfItems];
            (0..count)
                .filter_map(|i| {
                    let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
                    let item = item.as_ref()?;
                    let identifier: Option<Retained<NSString>> = msg_send![item, identifier];
                    let title: Option<Retained<NSString>> = msg_send![item, title];
                    let action: Option<Sel> = msg_send![item, action];
                    let separator: bool = msg_send![item, isSeparatorItem];
                    let tag: isize = msg_send![item, tag];
                    Some(Item {
                        tag,
                        identifier: identifier.map(|s| s.to_string()).unwrap_or_default(),
                        action: action
                            .map(|a| a.name().to_string_lossy().into_owned())
                            .unwrap_or_default(),
                        title: title.map(|s| s.to_string()).unwrap_or_default(),
                        separator,
                    })
                })
                .collect()
        }
    }

    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    /// The value of one of WebKit's `_WKMenuItemIdentifier…` constants.
    fn webkit_identifier(name: &CStr) -> Option<String> {
        const RTLD_DEFAULT: *mut c_void = -2isize as *mut c_void;
        // SAFETY: WebKit is loaded (wry links it); the symbol, when present,
        // is an `NSString *const`, read on the main thread.
        unsafe {
            let symbol = dlsym(RTLD_DEFAULT, name.as_ptr()).cast::<*const NSString>();
            let value = symbol.as_ref()?.as_ref()?;
            Some(value.to_string())
        }
    }

    /// Builds an `NSMenu` from (identifier, action, title) triples; an empty
    /// title makes a separator.
    fn build_menu(entries: &[(&str, &str, &str)]) -> Retained<AnyObject> {
        // SAFETY: public AppKit API on the main thread; `NSMenu` and
        // `NSMenuItem` are created and filled here and not shared.
        unsafe {
            let menu: Retained<AnyObject> = msg_send![class!(NSMenu), new];
            for (identifier, action, title) in entries {
                let item: Retained<AnyObject> = if title.is_empty() {
                    msg_send![class!(NSMenuItem), separatorItem]
                } else {
                    let selector = if action.is_empty() {
                        None
                    } else {
                        Some(Sel::register(&std::ffi::CString::new(*action).unwrap()))
                    };
                    let item: Retained<AnyObject> = msg_send![class!(NSMenuItem), new];
                    let _: () = msg_send![&*item, setTitle: &*ns(title)];
                    let _: () = msg_send![&*item, setAction: selector];
                    item
                };
                if !identifier.is_empty() {
                    let _: () = msg_send![&*item, setIdentifier: &*ns(identifier)];
                }
                let _: () = msg_send![&*menu, addItem: &*item];
            }
            menu
        }
    }

    // ---- capturing WebKit's own context menu --------------------------------

    /// A menu WebKit tried to show: its items before and after the view's
    /// `willOpenMenu:withEvent:`, and the AppKit method it used.
    #[derive(Clone, Debug)]
    pub struct Captured {
        via: &'static str,
        before: Vec<Item>,
        after: Vec<Item>,
    }

    static CAPTURED: Mutex<Vec<Captured>> = Mutex::new(Vec::new());

    /// As AppKit does for a context menu: the view hears about it first.
    fn capture(
        via: &'static str,
        menu: *mut AnyObject,
        event: *mut AnyObject,
        view: *mut AnyObject,
    ) {
        // SAFETY: AppKit's signature: a menu, an event (may be nil) and a view
        // (may be nil), on the main thread.
        let Some(menu) = (unsafe { menu.as_ref() }) else {
            return;
        };
        let before = items(menu);
        if let Some(view) = unsafe { view.as_ref() } {
            let responds: bool =
                unsafe { msg_send![view, respondsToSelector: sel!(willOpenMenu:withEvent:)] };
            if responds {
                let _: () = unsafe { msg_send![view, willOpenMenu: menu, withEvent: event] };
            }
        }
        let after = items(menu);
        CAPTURED
            .lock()
            .unwrap()
            .push(Captured { via, before, after });
    }

    unsafe extern "C-unwind" fn pop_up_context_menu(
        _class: *mut AnyObject,
        _cmd: Sel,
        menu: *mut AnyObject,
        event: *mut AnyObject,
        view: *mut AnyObject,
    ) {
        capture("popUpContextMenu:withEvent:forView:", menu, event, view);
    }

    unsafe extern "C-unwind" fn pop_up_context_menu_font(
        _class: *mut AnyObject,
        _cmd: Sel,
        menu: *mut AnyObject,
        event: *mut AnyObject,
        view: *mut AnyObject,
        _font: *mut AnyObject,
    ) {
        capture(
            "popUpContextMenu:withEvent:forView:withFont:",
            menu,
            event,
            view,
        );
    }

    unsafe extern "C-unwind" fn pop_up_positioning(
        menu: *mut AnyObject,
        _cmd: Sel,
        _item: *mut AnyObject,
        _location: Point,
        view: *mut AnyObject,
    ) -> Bool {
        // Not a context menu for AppKit: the view is not told.
        let Some(menu) = (unsafe { menu.as_ref() }) else {
            return Bool::NO;
        };
        let _ = view;
        let snapshot = items(menu);
        CAPTURED.lock().unwrap().push(Captured {
            via: "popUpMenuPositioningItem:atLocation:inView:",
            before: snapshot.clone(),
            after: snapshot,
        });
        Bool::NO
    }

    /// Replaces AppKit's methods that show a menu, in this process only, so
    /// that a menu WebKit wants to show is recorded and never shown. Returns
    /// false if any of them could not be replaced.
    fn replace_menu_presentation() -> bool {
        type Context4 = unsafe extern "C-unwind" fn(
            *mut AnyObject,
            Sel,
            *mut AnyObject,
            *mut AnyObject,
            *mut AnyObject,
        );
        type Context5 = unsafe extern "C-unwind" fn(
            *mut AnyObject,
            Sel,
            *mut AnyObject,
            *mut AnyObject,
            *mut AnyObject,
            *mut AnyObject,
        );
        type Positioning = unsafe extern "C-unwind" fn(
            *mut AnyObject,
            Sel,
            *mut AnyObject,
            Point,
            *mut AnyObject,
        ) -> Bool;
        let class: &AnyClass = class!(NSMenu);
        let (Some(a), Some(b), Some(c)) = (
            class.class_method(sel!(popUpContextMenu:withEvent:forView:)),
            class.class_method(sel!(popUpContextMenu:withEvent:forView:withFont:)),
            class.instance_method(sel!(popUpMenuPositioningItem:atLocation:inView:)),
        ) else {
            return false;
        };
        // SAFETY: each replacement has the C signature of the method it
        // replaces (AppKit's public declarations), and they are installed on
        // the main thread before any menu is shown.
        unsafe {
            a.set_implementation(std::mem::transmute::<Context4, Imp>(pop_up_context_menu));
            b.set_implementation(std::mem::transmute::<Context5, Imp>(
                pop_up_context_menu_font,
            ));
            c.set_implementation(std::mem::transmute::<Positioning, Imp>(pop_up_positioning));
        }
        true
    }

    /// Modifier keys held during the synthetic clicks.
    static MODIFIERS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

    /// Sends a synthetic mouse event to the view object (not to the screen).
    fn send_mouse(view: &AnyObject, css: (f64, f64), right: bool) {
        let (down, up, down_sel, up_sel) = if right {
            (3usize, 4usize, sel!(rightMouseDown:), sel!(rightMouseUp:))
        } else {
            (1, 2, sel!(mouseDown:), sel!(mouseUp:))
        };
        // SAFETY: public AppKit API on the main thread. The point is in the
        // view's coordinates (WKWebView is flipped, so these are CSS pixels at
        // zoom 1), converted to the window's.
        unsafe {
            let window: *mut AnyObject = msg_send![view, window];
            let number: isize = match window.as_ref() {
                Some(w) => msg_send![w, windowNumber],
                None => 0,
            };
            let location: Point = msg_send![view, convertPoint: Point { x: css.0, y: css.1 }, toView: std::ptr::null_mut::<AnyObject>()];
            for (kind, selector) in [(down, down_sel), (up, up_sel)] {
                let event: *mut AnyObject = msg_send![
                    class!(NSEvent),
                    mouseEventWithType: kind,
                    location: location,
                    modifierFlags: MODIFIERS.load(std::sync::atomic::Ordering::SeqCst),
                    timestamp: 0.0f64,
                    windowNumber: number,
                    context: std::ptr::null_mut::<AnyObject>(),
                    eventNumber: 0isize,
                    clickCount: 1isize,
                    pressure: 1.0f32
                ];
                if let Some(event) = event.as_ref() {
                    let _: () = msg_send![view, performSelector: selector, withObject: event];
                }
            }
        }
    }

    /// Per window, what to add to a CSS point so that the synthetic event
    /// lands there (the window's title bar and frame shift it).
    static SHIFT: Mutex<Vec<(String, (f64, f64))>> = Mutex::new(Vec::new());

    /// Finds the shift with one right-click whose `mousedown` the page records.
    fn calibrate(window: &WebviewWindow, at: (f64, f64)) {
        eval(
            window,
            "window.__seen = null; addEventListener('mousedown', (e) => { window.__seen = [e.clientX, e.clientY]; }, { capture: true, once: true })",
        );
        with_view(window, move |view| send_mouse(view, at, true));
        let mut seen = Value::Null;
        let until = Instant::now() + Duration::from_secs(3);
        while seen.is_null() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
            seen = eval(window, "window.__seen");
        }
        let shift = match (seen[0].as_f64(), seen[1].as_f64()) {
            (Some(x), Some(y)) => (at.0 - x, at.1 - y),
            _ => (0.0, 0.0),
        };
        SHIFT
            .lock()
            .unwrap()
            .push((window.label().to_owned(), shift));
        CAPTURED.lock().unwrap().clear();
    }

    /// Clicks at a CSS point of the window's page.
    fn click(window: &WebviewWindow, css: (f64, f64), right: bool) {
        let shift = SHIFT
            .lock()
            .unwrap()
            .iter()
            .find(|(label, _)| label == window.label())
            .map_or((0.0, 0.0), |(_, s)| *s);
        let point = (css.0 + shift.0, css.1 + shift.1);
        with_view(window, move |view| send_mouse(view, point, right));
    }

    const COMMAND: usize = 1 << 20;
    const OPTION: usize = 1 << 19;

    /// A synthetic key-down event for the window of `view`.
    fn key_event(
        view: &AnyObject,
        characters: &str,
        key_code: u16,
        flags: usize,
    ) -> Retained<AnyObject> {
        // SAFETY: public AppKit API on the main thread.
        unsafe {
            let window: *mut AnyObject = msg_send![view, window];
            let number: isize = match window.as_ref() {
                Some(w) => msg_send![w, windowNumber],
                None => 0,
            };
            let event: Option<Retained<AnyObject>> = msg_send![
                class!(NSEvent),
                keyEventWithType: 10usize,
                location: Point { x: 0.0, y: 0.0 },
                modifierFlags: flags,
                timestamp: 0.0f64,
                windowNumber: number,
                context: std::ptr::null_mut::<AnyObject>(),
                characters: &*ns(characters),
                charactersIgnoringModifiers: &*ns(characters),
                isARepeat: false,
                keyCode: key_code
            ];
            event.unwrap()
        }
    }

    // ---- the checks --------------------------------------------------------

    fn run(
        handle: &AppHandle,
        check: &WebviewWindow,
        thread: &WebviewWindow,
        ui: Option<&WebviewWindow>,
        opens: &FakeOpen,
    ) {
        println!("shell checks (hidden windows, no focus)");
        let loaded = wait_for(
            check,
            "document.readyState === 'complete' && !!window.marker",
            Duration::from_secs(10),
        );
        verify("the check page loads in a hidden window", loaded, || {
            "not loaded".into()
        });
        if !loaded {
            return;
        }
        let marker = eval(check, "window.marker");

        menu_bar(handle);
        tray_menu_built(handle);
        quit_asks_first(handle);
        filter_installed(check);
        filter_on_synthetic_menus(check);
        let replaced = on_main(handle, replace_menu_presentation);
        verify(
            "AppKit's menu presentation is replaced in this process",
            replaced,
            || "a method was not found; right-click checks skipped".into(),
        );
        if replaced {
            calibrate(check, (400.0, 500.0));
            webkit_menus(check);
        }
        navigation(handle, check, opens, &marker);
        mail_addresses(handle, opens);
        frame_hover(check);
        keys(handle, check, &marker);
        thread_frames(thread);
        wide_frames(thread);
        window_buttons(handle);
        hidden_maximized(handle);
        reveal_waits(handle);
        if let Some(ui) = ui {
            built_ui(ui);
        } else {
            println!("  skip  the built UI: ui/dist not found (run `npm --prefix ui run build`)");
        }
        let (active, visible) = on_main(handle, || {
            // SAFETY: public AppKit API on the main thread.
            unsafe {
                let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
                let active: bool = msg_send![&*app, isActive];
                let windows: *mut AnyObject = msg_send![&*app, windows];
                let count: usize = msg_send![&*windows, count];
                let mut visible = 0;
                for i in 0..count {
                    let window: *mut AnyObject = msg_send![&*windows, objectAtIndex: i];
                    let shown: bool = msg_send![&*window, isVisible];
                    visible += usize::from(shown);
                }
                (active, visible)
            }
        });
        verify(
            "the check app never became active and showed no window",
            !active && visible == 0,
            || format!("active {active}, visible windows {visible}"),
        );
        let warnings = WARNINGS.lock().unwrap().clone();
        verify("the shell logged no warnings", warnings.is_empty(), || {
            format!("{warnings:?}")
        });
        last_window_asks_first(handle);
    }

    /// The menu bar: the items of `menu.rs`, no Reload, no Cmd+R.
    /// The tray menu of a synthetic snapshot with two accounts, built from
    /// this (non-main) thread as the shell's tray worker builds it; no icon
    /// is created, so nothing shows in the menu bar.
    fn tray_menu_built(handle: &AppHandle) {
        use tauri::menu::MenuItemKind;
        use tray_model::{AccountLine, Meeting, MessageLine, Snapshot};
        let snapshot = Snapshot {
            accounts: vec![
                AccountLine {
                    id: 1,
                    inbox: Some(10),
                    name: "Work".into(),
                    unread: 6,
                    colour: [0x0f, 0x76, 0x6e],
                },
                AccountLine {
                    id: 2,
                    inbox: Some(20),
                    name: "Personal".into(),
                    unread: 1,
                    colour: [0x4f, 0x5b, 0xd5],
                },
            ],
            messages: vec![MessageLine {
                account: 2,
                inbox: 20,
                email: 5,
                sender: "Thu Ha".into(),
                subject: Some("Cuối tuần này đi ăn phở không?".into()),
            }],
            meetings: Some(vec![Meeting {
                event_id: 7,
                recurrence_id: Some("2026-11-25T15:00:00".into()),
                title: "Dentist".into(),
                start_local: 15 * 3600,
                end_local: 16 * 3600,
                in_progress: false,
                tentative: false,
                colour: [0xb4, 0x53, 0x09],
            }]),
            can_create_event: true,
            ..Snapshot::default()
        };
        let items = tray_model::model(&snapshot, true);
        let built = tray_menu::native_menu(handle, &items);
        verify("tray menu: built from a snapshot", built.is_ok(), || {
            format!("{:?}", built.as_ref().err())
        });
        let Ok(menu) = built else {
            return;
        };
        let native = menu.items().unwrap_or_default();
        verify(
            "tray menu: one native item per model item",
            native.len() == items.len(),
            || format!("{} native, {} in the model", native.len(), items.len()),
        );
        let mut seen = Vec::new();
        for item in &native {
            let entry = match item {
                MenuItemKind::MenuItem(i) => (i.text().unwrap(), i.is_enabled().unwrap(), "text"),
                MenuItemKind::Icon(i) => (i.text().unwrap(), i.is_enabled().unwrap(), "dot"),
                MenuItemKind::Predefined(_) => ("─".to_owned(), false, "separator"),
                _ => ("?".to_owned(), false, "other"),
            };
            seen.push(entry);
        }
        let has = |text: &str, enabled: bool, kind: &str| {
            seen.iter()
                .any(|(t, e, k)| t == text && *e == enabled && *k == kind)
        };
        verify(
            "tray menu: headings disabled, lines with a dot, commands enabled",
            has("Unread mail (7)", false, "text")
                && has("Thu Ha — Cuối tuần này đi ăn phở không?", true, "dot")
                && has("15:00 · Dentist", true, "dot")
                && has("Show all in All Inboxes", true, "text")
                && has("New event", true, "text")
                && has("Quit NoMailer", true, "text"),
            || format!("{seen:?}"),
        );
        let ids_parse = native.iter().all(|i| {
            let id = i.id().as_ref().to_owned();
            id.starts_with(&format!("{}label:", tray_model::PREFIX))
                || matches!(i, MenuItemKind::Predefined(_))
                || tray_model::Action::parse(&id).is_some()
        });
        verify(
            "tray menu: every item id is a tray action",
            ids_parse,
            || {
                format!(
                    "{:?}",
                    native.iter().map(|i| i.id().0.clone()).collect::<Vec<_>>()
                )
            },
        );
    }

    /// Quit NoMailer and Cmd+Q are the app's own item, and AppKit's own quit
    /// (the Dock menu's Quit) is held back for the app to ask first, except
    /// when the system quits the app (card ux-107).
    fn quit_asks_first(handle: &AppHandle) {
        use std::sync::atomic::Ordering;
        let bar = handle.menu().expect("a menu bar is set");
        let own = bar
            .items()
            .unwrap()
            .iter()
            .filter_map(|i| i.as_submenu().cloned())
            .take(1)
            .any(|app| {
                app.items().unwrap().iter().any(|i| {
                    matches!(i, tauri::menu::MenuItemKind::MenuItem(m)
                    if m.id().as_ref() == "app-quit"
                        && m.text().unwrap() == format!("Quit {}", handle.package_info().name))
                })
            });
        verify(
            "quit: Quit <app name> is the app's own item in the app menu",
            own,
            || "no item app-quit titled Quit NoMailer".to_owned(),
        );
        let before = quit::REQUESTS.load(Ordering::SeqCst);
        menu::on_menu_event(handle, "app-quit");
        verify(
            "quit: Quit NoMailer asks the app",
            quit::REQUESTS.load(Ordering::SeqCst) == before + 1,
            || "quit::request was not called".to_owned(),
        );
        let installed = quit_guard::install(|| {
            quit::REQUESTS.fetch_add(1, Ordering::SeqCst);
        });
        verify(
            "quit: applicationShouldTerminate: added to the app delegate",
            installed,
            || "class_addMethod refused".to_owned(),
        );
        // SAFETY: plain getters; on the main thread. The added method takes
        // the application and returns an `NSUInteger`.
        let reply: usize = unsafe {
            let app: Retained<AnyObject> = msg_send![class!(NSApplication), sharedApplication];
            let delegate: Retained<AnyObject> = msg_send![&*app, delegate];
            msg_send![&*delegate, applicationShouldTerminate: &*app]
        };
        verify(
            "quit: a quit with no system reason is cancelled and handed to the app",
            reply == quit_guard::TERMINATE_CANCEL
                && quit::REQUESTS.load(Ordering::SeqCst) == before + 2,
            || format!("reply {reply}"),
        );
        let code = |c: &[u8; 4]| u32::from_be_bytes(*c);
        // SAFETY: the class methods build Apple event descriptors from
        // 32-bit codes; a nil target is allowed.
        let event = |reason: Option<&[u8; 4]>| -> Retained<AnyObject> {
            unsafe {
                let event: Retained<AnyObject> = msg_send![
                    class!(NSAppleEventDescriptor),
                    appleEventWithEventClass: code(b"aevt"),
                    eventID: code(b"quit"),
                    targetDescriptor: None::<&AnyObject>,
                    returnID: -1i16,
                    transactionID: 0i32
                ];
                if let Some(reason) = reason {
                    let why: Retained<AnyObject> = msg_send![
                        class!(NSAppleEventDescriptor),
                        descriptorWithEnumCode: code(reason)
                    ];
                    let _: () = msg_send![&*event, setAttributeDescriptor: &*why, forKeyword: code(b"why?")];
                }
                event
            }
        };
        let system = [b"logo", b"rlgo", b"rrst", b"rsdn", b"rest", b"shut"]
            .iter()
            .all(|r| quit_guard::is_system_reason(&event(Some(r))));
        verify(
            "quit: log out, restart and shut down quit without asking",
            system,
            || "a system reason was not recognised".to_owned(),
        );
        verify(
            "quit: a quit event with no reason or another reason asks",
            !quit_guard::is_system_reason(&event(None))
                && !quit_guard::is_system_reason(&event(Some(b"xxxx"))),
            || "taken for a system quit".to_owned(),
        );
    }

    fn menu_bar(handle: &AppHandle) {
        let bar = handle.menu().expect("a menu bar is set");
        let mut titles = Vec::new();
        let mut all = Vec::new();
        for item in bar.items().unwrap() {
            let Some(sub) = item.as_submenu() else {
                continue;
            };
            titles.push(sub.text().unwrap());
            for child in sub.items().unwrap() {
                let text = match &child {
                    tauri::menu::MenuItemKind::MenuItem(i) => i.text().unwrap(),
                    tauri::menu::MenuItemKind::Predefined(i) => i.text().unwrap(),
                    tauri::menu::MenuItemKind::Submenu(i) => i.text().unwrap(),
                    _ => String::new(),
                };
                all.push(format!("{}/{}", sub.text().unwrap(), text));
            }
        }
        verify(
            "menu bar: app, File, Edit, View, Mail, Message, Window, Help",
            titles.get(1..)
                == Some(
                    &["File", "Edit", "View", "Mail", "Message", "Window", "Help"]
                        .map(String::from)[..],
                ),
            || format!("{titles:?}"),
        );
        verify(
            "menu bar: Mail has New Message and Check Mail",
            ["Mail/New Message", "Mail/Check Mail"]
                .iter()
                .all(|t| all.iter().any(|a| a == t)),
            || format!("{all:?}"),
        );
        verify(
            "menu bar: Message has Reply … Delete",
            [
                "Reply",
                "Reply All",
                "Forward",
                "Mark as Read",
                "Mark as Unread",
                "Flag",
                "Move to…",
                "Delete",
            ]
            .iter()
            .all(|t| all.iter().any(|a| *a == format!("Message/{t}"))),
            || format!("{all:?}"),
        );
        let has = |needle: &str| all.iter().any(|t| t.ends_with(needle));
        verify(
            "menu bar: Settings… in the app menu",
            all.iter().any(|t| t.ends_with("/Settings…")),
            || format!("{all:?}"),
        );
        verify(
            "menu bar: Edit has Undo, Redo, Cut, Copy, Paste, Select All",
            ["Undo", "Redo", "Cut", "Copy", "Paste", "Select All"]
                .iter()
                .all(|t| all.iter().any(|a| a.starts_with("Edit/") && a.ends_with(t))),
            || format!("{all:?}"),
        );
        verify(
            "menu bar: no Reload, no history items",
            // Message > Forward forwards mail; it is not a history item.
            !all.iter().any(|t| {
                t.contains("Reload")
                    || t.contains("Back")
                    || (t.contains("Forward") && t != "Message/Forward")
            }),
            || format!("{all:?}"),
        );
        verify(
            "menu bar: Developer Tools only in debug builds",
            has("View/Developer Tools") == cfg!(debug_assertions),
            || format!("{all:?}"),
        );
        // The installed NSMenu: titles with their key equivalents.
        let keys: Vec<(String, String, usize)> = on_main(handle, || {
            // SAFETY: public AppKit API on the main thread.
            unsafe {
                let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
                let main: *mut AnyObject = msg_send![&*app, mainMenu];
                let mut out = Vec::new();
                let mut stack: Vec<*mut AnyObject> = vec![main];
                while let Some(menu) = stack.pop() {
                    let Some(menu) = menu.as_ref() else { continue };
                    let count: isize = msg_send![menu, numberOfItems];
                    for i in 0..count {
                        let item: *mut AnyObject = msg_send![menu, itemAtIndex: i];
                        let Some(item) = item.as_ref() else { continue };
                        let key: Retained<NSString> = msg_send![item, keyEquivalent];
                        let mask: usize = msg_send![item, keyEquivalentModifierMask];
                        let title: Retained<NSString> = msg_send![item, title];
                        if !key.to_string().is_empty() {
                            out.push((title.to_string(), key.to_string(), mask));
                        }
                        let sub: *mut AnyObject = msg_send![item, submenu];
                        stack.push(sub);
                    }
                }
                out
            }
        });
        let key_of = |title: &str| {
            keys.iter()
                .find(|(t, _, _)| t == title)
                .map(|(_, k, m)| (k.clone(), *m))
        };
        const SHIFT: usize = 1 << 17;
        verify(
            "menu bar: the mail commands carry the keys of shortcuts.ts",
            key_of("New Message") == Some(("n".into(), COMMAND))
                && key_of("Reply") == Some(("r".into(), COMMAND))
                && key_of("Reply All").is_some_and(|(k, m)| {
                    k.eq_ignore_ascii_case("r") && m & (COMMAND | SHIFT) == COMMAND | SHIFT
                })
                && key_of("Forward") == Some(("j".into(), COMMAND))
                && key_of("Mark as Unread").is_some_and(|(k, m)| {
                    k.eq_ignore_ascii_case("t") && m & (COMMAND | SHIFT) == COMMAND | SHIFT
                })
                // Mark as Read takes no key: Cmd+T is the font panel in the composer (ux-22).
                && key_of("Mark as Read").is_none_or(|(k, _)| k.trim().is_empty())
                && key_of("Move to…").is_some_and(|(k, m)| {
                    k.eq_ignore_ascii_case("m") && m & (COMMAND | SHIFT) == COMMAND | SHIFT
                })
                && key_of("Check Mail").is_some_and(|(k, m)| k == "\u{F70C}" && m & COMMAND == 0)
                && key_of("Flag").is_some_and(|(k, _)| k == "\u{F727}")
                && key_of("Mark as Read").is_none()
                && key_of("Delete").is_none(),
            || format!("{keys:?}"),
        );
        verify(
            "menu bar: only Reply and Reply All take R; nothing takes Cmd+= or Cmd+-",
            keys.iter().all(|(t, k, _)| {
                !matches!(k.as_str(), "=" | "+" | "-")
                    && (!k.eq_ignore_ascii_case("r") || t == "Reply" || t == "Reply All")
            }),
            || format!("{keys:?}"),
        );
        let keys: Vec<(String, usize)> = keys.into_iter().map(|(_, k, m)| (k, m)).collect();
        verify(
            "menu bar: Cmd+, is Settings…",
            keys.iter().any(|(k, _)| k == ","),
            || format!("{keys:?}"),
        );
        menu_commands(handle);
    }

    /// The enabled state of a mail command, read back through Tauri.
    fn command_enabled(handle: &AppHandle, title: &str) -> Option<bool> {
        let bar = handle.menu()?;
        for item in bar.items().ok()? {
            let Some(sub) = item.as_submenu() else {
                continue;
            };
            for child in sub.items().ok()? {
                if let Some(i) = child.as_menuitem()
                    && i.text().ok()?.as_str() == title
                {
                    return i.is_enabled().ok();
                }
            }
        }
        None
    }

    /// The mail commands (ux-06): disabled until the main window enables
    /// them, and a key equivalent of an enabled item reaches the main window
    /// as a `menu-command` event.
    fn menu_commands(handle: &AppHandle) {
        let titles = ["New Message", "Reply", "Delete", "Mark as Read"];
        let at_start: Vec<_> = titles.iter().map(|t| command_enabled(handle, t)).collect();
        verify(
            "menu commands: disabled until the main window says which apply",
            at_start.iter().all(|e| *e == Some(false)),
            || format!("{at_start:?}"),
        );
        menu::set_menu_state(
            handle.clone(),
            vec!["new".into(), "reply".into(), "bogus".into()],
        );
        let now: Vec<_> = titles.iter().map(|t| command_enabled(handle, t)).collect();
        verify(
            "menu commands: set_menu_state enables the listed ones only",
            now == [Some(true), Some(true), Some(false), Some(false)],
            || format!("{now:?}"),
        );
        let (tx, rx) = mpsc::channel::<String>();
        let id = handle.listen_any(menu::COMMAND_EVENT, move |event| {
            let _ = tx.send(event.payload().to_owned());
        });
        let taken = on_main(handle, || {
            // SAFETY: public AppKit API on the main thread; the event has no window.
            unsafe {
                let event: Option<Retained<AnyObject>> = msg_send![
                    class!(NSEvent),
                    keyEventWithType: 10usize,
                    location: Point { x: 0.0, y: 0.0 },
                    modifierFlags: COMMAND,
                    timestamp: 0.0f64,
                    windowNumber: 0isize,
                    context: std::ptr::null_mut::<AnyObject>(),
                    characters: &*ns("r"),
                    charactersIgnoringModifiers: &*ns("r"),
                    isARepeat: false,
                    keyCode: 15u16
                ];
                let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
                let main: *mut AnyObject = msg_send![&*app, mainMenu];
                match (main.as_ref(), event) {
                    (Some(m), Some(e)) => {
                        let taken: bool = msg_send![m, performKeyEquivalent: &*e];
                        taken
                    }
                    _ => false,
                }
            }
        });
        let got = rx.recv_timeout(Duration::from_secs(3)).ok();
        handle.unlisten(id);
        verify(
            "menu commands: Cmd+R on an enabled Reply emits menu-command \"reply\"",
            taken && got.as_deref() == Some("\"reply\""),
            || format!("taken {taken}, event {got:?}"),
        );
        // Back to all disabled, so the key checks below see a menu that
        // leaves Cmd+R to the page.
        menu::set_menu_state(handle.clone(), Vec::new());
    }

    /// The filter is a method of the webview's own class (the class wry
    /// defines), whatever class the instance reports at run time.
    fn filter_installed(check: &WebviewWindow) {
        let (classes, defines) = with_view(check, |view| {
            let mut classes = Vec::new();
            let mut defines = false;
            let mut class = Some(view.class());
            while let Some(c) = class {
                let name = c.name().to_string_lossy().into_owned();
                if c.superclass().map(AnyClass::name) == Some(c"WKWebView") {
                    defines = c
                        .instance_methods()
                        .iter()
                        .any(|m| m.name() == sel!(willOpenMenu:withEvent:));
                }
                classes.push(name);
                class = c.superclass();
            }
            (classes, defines)
        });
        verify(
            "context menu: the filter is a method of the webview's class",
            defines,
            || format!("not found; class chain {classes:?}"),
        );
    }

    /// The decision the design states for each of WebKit's identifiers
    /// (architecture document, "Native window behaviour").
    fn expected(identifier: &str) -> &'static str {
        match identifier {
            "Copy"
            | "Paste"
            | "CopyLink"
            | "CopyImage"
            | "SpellingMenu"
            | "ShowSpellingPanel"
            | "CheckSpelling"
            | "CheckSpellingWhileTyping"
            | "CheckGrammarWithSpelling" => "keep",
            "OpenLink" => "Open Link in Browser",
            "DownloadImage" => "Save Image…",
            _ => "remove",
        }
    }

    /// WebKit's identifiers exported by the installed WebKit, without the
    /// `_WKMenuItemIdentifier` prefix of their symbol names.
    const WEBKIT_IDENTIFIERS: &[&str] = &[
        "AddHighlightToCurrentQuickNote",
        "AddHighlightToNewQuickNote",
        "CheckGrammarWithSpelling",
        "CheckSpelling",
        "CheckSpellingWhileTyping",
        "Copy",
        "CopyImage",
        "CopyLink",
        "CopyLinkWithHighlight",
        "CopyMediaLink",
        "CopySubject",
        "DownloadImage",
        "DownloadLinkedFile",
        "DownloadMedia",
        "GoBack",
        "GoForward",
        "InspectElement",
        "LookUp",
        "OpenFrameInNewWindow",
        "OpenImageInNewWindow",
        "OpenLink",
        "OpenLinkInNewWindow",
        "OpenMediaInNewWindow",
        "Paste",
        "PauseAllAnimations",
        "PauseAnimation",
        "PlayAllAnimations",
        "PlayAnimation",
        "Proofread",
        "Reload",
        "RevealImage",
        "Rewrite",
        "SearchWeb",
        "ShareMenu",
        "ShowHideMediaControls",
        "ShowHideMediaStats",
        "ShowSpellingPanel",
        "ShowSubstitutions",
        "SmartCopyPaste",
        "SmartDashes",
        "SmartLinks",
        "SmartQuotes",
        "SpeechMenu",
        "SpellingMenu",
        "SubstitutionsMenu",
        "Summarize",
        "TextReplacement",
        "ToggleFullScreen",
        "TogglePictureInPicture",
        "ToggleVideoViewer",
        "Translate",
        "WritingTools",
    ];

    /// A menu of every identifier WebKit exports, plus items with only an
    /// action, run through the real class's `willOpenMenu:withEvent:`.
    fn filter_on_synthetic_menus(check: &WebviewWindow) {
        let outcome = with_view(check, |view| {
            let mut missing = Vec::new();
            let mut entries: Vec<(String, String, String)> = Vec::new();
            for name in WEBKIT_IDENTIFIERS {
                let symbol =
                    std::ffi::CString::new(format!("_WKMenuItemIdentifier{name}")).unwrap();
                match webkit_identifier(&symbol) {
                    Some(value) => entries.push((value, String::new(), (*name).to_owned())),
                    None => missing.push(*name),
                }
                entries.push((String::new(), String::new(), String::new())); // separator
            }
            for (action, title) in [
                ("cut:", "act-cut"),
                ("selectAll:", "act-selectAll"),
                ("reload:", "act-reload"),
            ] {
                entries.push((String::new(), action.to_owned(), title.to_owned()));
            }
            let borrowed: Vec<(&str, &str, &str)> = entries
                .iter()
                .map(|(a, b, c)| (a.as_str(), b.as_str(), c.as_str()))
                .collect();
            let menu = build_menu(&borrowed);
            // SAFETY: the method the shell added, or NSView's, with a menu and
            // a nil event, on the main thread, as AppKit calls it.
            unsafe {
                let _: () = msg_send![view, willOpenMenu: &*menu, withEvent: std::ptr::null_mut::<AnyObject>()];
            }
            (missing, entries, items(&menu))
        });
        let (missing, entries, after) = outcome;
        // Older macOS releases (such as the CI runners' image) do not export
        // the identifiers added later; the menu filter cannot meet those items
        // there either. Fail only when the lookup itself finds nothing.
        if !missing.is_empty() {
            println!("note: this WebKit does not export {missing:?}");
        }
        verify(
            "WebKit exports the identifiers the checks know",
            missing.len() < WEBKIT_IDENTIFIERS.len(),
            || format!("missing {missing:?}"),
        );
        let mut wrong = Vec::new();
        for (value, _, name) in entries.iter().filter(|(v, _, _)| !v.is_empty()) {
            let kept = after.iter().find(|i| &i.identifier == value);
            let got = match kept {
                None => "remove".to_owned(),
                Some(i) if i.title == *name => "keep".to_owned(),
                Some(i) => i.title.clone(),
            };
            if got != expected(name) {
                wrong.push(format!(
                    "{name} ({value}): {got}, expected {}",
                    expected(name)
                ));
            }
        }
        verify(
            "context menu: each WebKit identifier is kept, retitled or removed as designed",
            wrong.is_empty(),
            || wrong.join("; "),
        );
        let titles: Vec<&str> = after
            .iter()
            .filter(|i| i.title.starts_with("act-"))
            .map(|i| i.title.as_str())
            .collect();
        verify(
            "context menu: items with no identifier are kept by action (cut:, selectAll:)",
            titles == ["act-cut", "act-selectAll"],
            || format!("{titles:?}"),
        );
        let separators: Vec<bool> = after.iter().map(|i| i.separator).collect();
        let tidy = separators.first() != Some(&true)
            && separators.last() != Some(&true)
            && !separators.windows(2).any(|w| w[0] && w[1]);
        verify(
            "context menu: no separator at either end or twice in a row",
            tidy,
            || format!("{separators:?}"),
        );
    }

    /// Right-clicks with synthetic events and records the menus WebKit
    /// builds, before and after the filter.
    fn webkit_menus(check: &WebviewWindow) {
        let center = |id: &str| -> (f64, f64) {
            // The frame's link fills the top 40 pixels of the frame.
            let v = eval(
                check,
                &format!(
                    "(() => {{ const r = document.getElementById('{id}').getBoundingClientRect(); return [r.x + 20, '{id}' === 'frame' ? r.y + 15 : r.y + r.height / 2]; }})()"
                ),
            );
            (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0))
        };
        let cases: [(&str, &str, &str); 6] = [
            ("plain text", "plain", "getSelection().removeAllRanges()"),
            (
                "selected text",
                "words",
                "(() => { const r = document.createRange(); r.selectNodeContents(document.getElementById('words')); getSelection().removeAllRanges(); getSelection().addRange(r); })()",
            ),
            (
                "a text field (misspelt word)",
                "field",
                "getSelection().removeAllRanges(); document.getElementById('field').focus()",
            ),
            ("a link", "link", "getSelection().removeAllRanges()"),
            ("an image", "image", "getSelection().removeAllRanges()"),
            (
                "a link in the sandboxed message frame",
                "frame",
                "getSelection().removeAllRanges()",
            ),
        ];
        let mut report = Vec::new();
        for (name, id, prepare) in cases {
            eval(check, prepare);
            let point = center(id);
            CAPTURED.lock().unwrap().clear();
            click(check, point, true);
            let until = Instant::now() + Duration::from_secs(3);
            while CAPTURED.lock().unwrap().is_empty() && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(50));
            }
            let captured = CAPTURED.lock().unwrap().clone();
            report.push((name, captured));
        }
        // Written out in full, so the report shows what WebKit really builds.
        for (name, captured) in &report {
            println!("        right-click on {name}:");
            if captured.is_empty() {
                println!("          no menu");
            }
            for c in captured {
                println!("          via {}", c.via);
                println!("          WebKit: {}", describe(&c.before));
                println!("          shown:  {}", describe(&c.after));
            }
        }
        let shown = |name: &str| -> Option<Vec<Item>> {
            report
                .iter()
                .find(|(n, _)| *n == name)
                .and_then(|(_, c)| c.first())
                .map(|c| c.after.iter().filter(|i| !i.separator).cloned().collect())
        };
        let ids = |items: &[Item]| -> Vec<String> {
            items
                .iter()
                .map(
                    |i| match i.identifier.strip_prefix("WKMenuItemIdentifier") {
                        Some(id) => id.to_owned(),
                        None if i.action == "forwardContextMenuAction:" => format!("tag{}", i.tag),
                        None => i.action.clone(),
                    },
                )
                .collect()
        };
        let captured_any = report.iter().any(|(_, c)| !c.is_empty());
        verify(
            "context menu: WebKit builds a menu for a synthetic right-click",
            captured_any,
            || "no menu for any case; the checks below are inconclusive".into(),
        );
        if !captured_any {
            return;
        }
        let via_context = report
            .iter()
            .flat_map(|(_, c)| c)
            .all(|c| c.via.starts_with("popUpContextMenu"));
        verify(
            "context menu: WebKit shows it as a context menu (the view is told first)",
            via_context,
            || "WebKit used another AppKit method; willOpenMenu:withEvent: is not called".into(),
        );
        let forbidden = [
            "Reload",
            "Inspect",
            "GoBack",
            "GoForward",
            "SearchWeb",
            "LookUp",
            "Translate",
            "Share",
            "Speech",
            "Writing",
            "NewWindow",
        ];
        let leaks: Vec<String> = report
            .iter()
            .flat_map(|(name, c)| c.iter().map(move |c| (name, c)))
            .flat_map(|(name, c)| {
                c.after
                    .iter()
                    .filter(|i| forbidden.iter().any(|f| i.identifier.contains(f)))
                    .map(move |i| format!("{name}: {}", i.identifier))
            })
            .collect();
        verify(
            "context menu: no Reload, Inspect, history, search, share or writing items anywhere",
            leaks.is_empty(),
            || leaks.join("; "),
        );
        if let Some(items) = shown("plain text") {
            verify(
                "context menu: plain text shows nothing",
                items.is_empty(),
                || format!("{:?}", ids(&items)),
            );
        }
        if let Some(items) = shown("selected text") {
            let ids = ids(&items);
            verify(
                "context menu: selected text shows Copy only",
                ids == ["Copy"],
                || format!("{ids:?}"),
            );
        }
        if let Some(items) = shown("a text field (misspelt word)") {
            let ids = ids(&items);
            // Tags: 13 Cut, 15 a spelling guess, 17 Ignore Spelling, 18 Learn Spelling.
            let editing = ["tag13", "Copy", "Paste"]
                .iter()
                .all(|w| ids.iter().any(|i| i == w));
            verify(
                "context menu: a text field shows Cut, Copy and Paste",
                editing,
                || format!("{ids:?}"),
            );
            let spelling = ["tag15", "tag17", "tag18", "SpellingMenu"]
                .iter()
                .all(|w| ids.iter().any(|i| i == w));
            verify(
                "context menu: a misspelt word shows guesses, Ignore and Learn Spelling",
                spelling,
                || format!("{ids:?}"),
            );
            let allowed = [
                "tag13",
                "tag15",
                "tag17",
                "tag18",
                "Copy",
                "Paste",
                "SpellingMenu",
            ];
            let other: Vec<&String> = ids
                .iter()
                .filter(|i| !allowed.contains(&i.as_str()))
                .collect();
            verify(
                "context menu: a text field shows nothing else",
                other.is_empty(),
                || format!("{other:?}"),
            );
        }
        if let Some(items) = shown("a link") {
            let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
            verify(
                "context menu: a link shows Open Link in Browser and Copy Link only",
                titles
                    == [
                        "Open Link in Browser",
                        titles.get(1).copied().unwrap_or_default(),
                    ]
                    && ids(&items) == ["OpenLink", "CopyLink"],
                || format!("{:?}", ids(&items)),
            );
        }
        if let Some(items) = shown("a link in the sandboxed message frame") {
            verify(
                "context menu: a link in the message frame shows Open Link in Browser and Copy Link only",
                ids(&items) == ["OpenLink", "CopyLink"]
                    && items
                        .first()
                        .is_some_and(|i| i.title == "Open Link in Browser"),
                || format!("{:?}", ids(&items)),
            );
        }
        if let Some(items) = shown("an image") {
            let titles: Vec<&str> = items.iter().map(|i| i.title.as_str()).collect();
            verify(
                "context menu: an image shows Save Image… and Copy Image only",
                titles.first() == Some(&"Save Image…")
                    && ids(&items) == ["DownloadImage", "CopyImage"],
                || format!("{:?}", ids(&items)),
            );
        }
    }

    fn describe(items: &[Item]) -> String {
        let parts: Vec<String> = items
            .iter()
            .map(|i| {
                if i.separator {
                    "|".to_owned()
                } else if !i.identifier.starts_with("WKMenuItemIdentifier") {
                    format!("[id {:?} action {} tag {}]", i.identifier, i.action, i.tag)
                } else {
                    i.identifier
                        .trim_start_matches("WKMenuItemIdentifier")
                        .to_owned()
                }
            })
            .collect();
        if parts.is_empty() {
            "(empty)".into()
        } else {
            parts.join(" ")
        }
    }

    fn stays(check: &WebviewWindow, marker: &Value) -> bool {
        std::thread::sleep(Duration::from_millis(400));
        eval(check, "window.marker") == *marker
            && eval(check, "location.href") == "tauri://localhost/check.html"
    }

    /// The navigation policy, in the real webview.
    fn navigation(handle: &AppHandle, check: &WebviewWindow, opens: &FakeOpen, marker: &Value) {
        verify(
            "navigation: the fake `open` is the one the shell runs",
            opens.works,
            || "not reached; link checks skipped so that no browser opens".into(),
        );
        let wait_open = |expected: &str| {
            let until = Instant::now() + Duration::from_secs(3);
            while Instant::now() < until {
                if opens.lines().iter().any(|l| l == expected) {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(50));
            }
            false
        };
        if opens.works {
            eval(check, "document.getElementById('link').click()");
            verify(
                "navigation: a web link opens outside and the page stays",
                wait_open("https://example.test/page") && stays(check, marker),
                || format!("opened {:?}", opens.lines()),
            );
            eval(check, "location.href = 'mailto:someone@example.test'");
            verify(
                "navigation: a mailto link of a window without mail opens outside and the page stays",
                wait_open("mailto:someone@example.test") && stays(check, marker),
                || format!("opened {:?}", opens.lines()),
            );
            // A real click in the sandboxed frame, which has no script.
            let v = eval(
                check,
                "(() => { const r = document.getElementById('frame').getBoundingClientRect(); return [r.x + 20, r.y + 20]; })()",
            );
            let point = (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
            click(check, point, false);
            verify(
                "navigation: a link clicked in the sandboxed frame opens outside",
                wait_open("https://example.test/frame") && stays(check, marker),
                || format!("opened {:?}", opens.lines()),
            );
        }
        for (id, left) in [("frame2", 340.0), ("frame3", 660.0)] {
            let point = (left, 320.0);
            click(check, point, false);
            let expected = format!("https://example.test/{id}");
            verify(
                &format!("navigation: a link clicked in {id} opens outside"),
                wait_open(&expected) && stays(check, marker),
                || format!("opened {:?}", opens.lines()),
            );
        }
        // With a modifier key a browser opens a new tab or window; there is
        // none, so the link opens outside as with a plain click. The checks
        // for WebView2 (`shell_win.rs`) expect the same.
        for (name, flags) in [("Cmd", 1usize << 20), ("Shift", 1 << 17)] {
            let before = opens.lines().len();
            MODIFIERS.store(flags, std::sync::atomic::Ordering::SeqCst);
            click(check, (660.0, 320.0), false);
            MODIFIERS.store(0, std::sync::atomic::Ordering::SeqCst);
            std::thread::sleep(Duration::from_millis(1500));
            let opened = opens.lines()[before..].to_vec();
            verify(
                &format!("navigation: {name}+click in a message frame opens outside"),
                opened == ["https://example.test/frame3"] && stays(check, marker),
                || format!("opened {opened:?}"),
            );
        }
        // A suspicious link of a message (card ux-101): its stand-in address
        // opens nothing and the window is told the id.
        let (tx, rx) = mpsc::channel();
        let listener = handle.listen_any(native::MAIL_LINK_EVENT, move |event| {
            let _ = tx.send(event.payload().to_owned());
        });
        let before = opens.lines().len();
        let v = eval(
            check,
            "(() => { const r = document.getElementById('frame4').getBoundingClientRect(); return [r.x + 20, r.y + 20]; })()",
        );
        click(
            check,
            (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0)),
            false,
        );
        let told = rx.recv_timeout(Duration::from_secs(3)).ok();
        handle.unlisten(listener);
        verify(
            "navigation: a suspicious link of mail tells the window and opens nothing",
            told.as_deref() == Some("\"0123456789abcdef\"")
                && stays(check, marker)
                && opens.lines().len() == before,
            || format!("told {told:?}, opened {:?}", &opens.lines()[before..]),
        );
        let before = opens.lines().len();
        for (name, script) in [
            ("a file address", "location.href = 'file:///etc/hosts'"),
            (
                "a data address",
                "location.href = 'data:text/html,<p>x</p>'",
            ),
            (
                "another app scheme",
                "location.href = 'tauri://example.org/'",
            ),
            ("an unknown scheme", "location.href = 'ftp://example.org/'"),
        ] {
            eval(check, script);
            verify(
                &format!("navigation: {name} is refused and the page stays"),
                stays(check, marker),
                || format!("now at {}", eval(check, "location.href")),
            );
        }
        let after = opens.lines();
        verify(
            "navigation: refused addresses are not opened outside either",
            after.len() == before,
            || format!("{:?}", &after[before..]),
        );
    }

    /// An email address clicked in a message frame (card ux-141, D119): the
    /// window that shows mail is told the address, without the fields a
    /// sender must not set, and nothing opens outside.
    fn mail_addresses(handle: &AppHandle, opens: &FakeOpen) {
        let Ok(window) = hidden(handle, "main", "mail.html") else {
            record(
                "a window that shows mail opens",
                Err("it was not built".into()),
            );
            return;
        };
        let frame = "document.getElementById('mail').contentDocument";
        let ready = wait_for(
            &window,
            &format!("window.marker === 'mail' && {frame}?.querySelectorAll('a').length === 2"),
            Duration::from_secs(10),
        );
        verify("mail addresses: the message is shown", ready, || {
            format!("{}", eval(&window, &format!("{frame}?.body?.innerHTML")))
        });
        if !ready {
            return;
        }
        calibrate(&window, (700.0, 500.0));
        let (tx, rx) = mpsc::channel();
        let listener = handle.listen_any(native::MAIL_ADDRESS_EVENT, move |event| {
            let _ = tx.send(event.payload().to_owned());
        });
        let before = opens.lines().len();
        for (index, name, expected) in [
            (
                0,
                "a link of the sender",
                "\"mailto:ann@example.test?subject=Hi\"",
            ),
            (1, "an address in the text", "\"mailto:bob@example.test\""),
        ] {
            let v = eval(
                &window,
                &format!(
                    "(() => {{ const r = {frame}.querySelectorAll('a')[{index}].getBoundingClientRect(); return [r.x + 20, r.y + r.height / 2]; }})()"
                ),
            );
            click(
                &window,
                (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0)),
                false,
            );
            let told = rx.recv_timeout(Duration::from_secs(3)).ok();
            std::thread::sleep(Duration::from_millis(500));
            verify(
                &format!("mail addresses: {name} tells the window and opens nothing outside"),
                told.as_deref() == Some(expected)
                    && opens.lines().len() == before
                    && eval(&window, "window.marker") == "mail"
                    && eval(&window, &format!("{frame}.querySelectorAll('a').length")) == 2,
                || format!("told {told:?}, opened {:?}", &opens.lines()[before..]),
            );
        }
        frame_flags(&window, &rx, opens);
        handle.unlisten(listener);
        gone(window);
    }

    /// What the flags of the message frames must not allow (D119), with
    /// content the core would never let through.
    fn frame_flags(window: &WebviewWindow, told: &mpsc::Receiver<String>, opens: &FakeOpen) {
        // Shows `html` in the frame, as the pane does for the next message.
        let show = |html: &str, sandbox: &str| {
            eval(
                window,
                &format!(
                    "(() => {{ window.__ran = 0; document.getElementById('mail')?.remove(); const f = document.createElement('iframe'); f.id = 'mail'; f.style.cssText = 'position:absolute;left:0;top:0;width:500px;height:400px;border:0'; f.setAttribute('sandbox', {}); f.srcdoc = {}; document.body.appendChild(f); }})()",
                    Value::from(sandbox),
                    Value::from(html)
                ),
            );
            std::thread::sleep(Duration::from_millis(700));
        };
        let quiet = |name: &str, before: usize| {
            let event = told.recv_timeout(Duration::from_millis(1200)).ok();
            let here = eval(window, "window.marker") == "mail"
                && eval(window, "location.href") == "tauri://localhost/mail.html";
            let ran = eval(window, "window.__ran");
            verify(
                &format!("message frame: {name}"),
                event.is_none() && opens.lines().len() == before && here && ran == 0,
                || {
                    format!(
                        "told {event:?}, opened {:?}, page stayed {here}, script ran {ran}",
                        &opens.lines()[before..]
                    )
                },
            );
        };
        for (name, href, extra) in [
            ("a custom scheme does nothing", "x-test:run", ""),
            ("a telephone number does nothing", "tel:+15550100", ""),
            ("a file address does nothing", "file:///etc/hosts", ""),
            (
                "a script address does nothing",
                "javascript:parent.__ran=1",
                "",
            ),
            (
                "a custom scheme for the whole window does nothing",
                "x-test:run",
                "target='_top'",
            ),
            (
                "a web address for the whole window does nothing",
                "https://example.test/top",
                "target='_top'",
            ),
        ] {
            show(
                &format!(
                    "<body style='margin:0'><a href='{href}' {extra} style='display:block;height:60px'>link</a>"
                ),
                MESSAGE_SANDBOX,
            );
            let before = opens.lines().len();
            click(window, (20.0, 30.0), false);
            // The click did reach the link.
            let hit = eval(
                window,
                "!!document.getElementById('mail').contentDocument?.querySelector('a:hover, a:focus')",
            );
            verify(
                &format!("message frame: the click arrives ({name})"),
                hit == true,
                || format!("{hit}"),
            );
            quiet(name, before);
        }
        for (name, address) in [
            (
                "a refresh to an email address does nothing",
                "mailto:eve@example.test",
            ),
            ("a refresh to a custom scheme does nothing", "x-test:run"),
        ] {
            let before = opens.lines().len();
            show(
                &format!(
                    "<head><meta http-equiv='refresh' content='0;url={address}'></head><body>x</body>"
                ),
                MESSAGE_SANDBOX,
            );
            quiet(name, before);
        }
        let before = opens.lines().len();
        show(
            "<body onload='parent.__ran=1'><script>parent.__ran=1; location.href='mailto:eve@example.test'</script>\
             <img src='x:' onerror='parent.__ran=1'></body>",
            MESSAGE_SANDBOX,
        );
        quiet("script does not run", before);
        // The shell's own rule, behind the sandbox: with script allowed, which
        // no frame of the app has, a frame reaches the shell without a click.
        show(
            "<script>location.href='mailto:eve@example.test'</script>",
            &format!("{MESSAGE_SANDBOX} allow-scripts"),
        );
        quiet(
            "a navigation to an email address without a click does nothing",
            before,
        );
    }

    /// The page reads which link of a sandboxed frame without script is
    /// under the pointer, after a real mouse move (card ux-101: listeners
    /// in the frame do not run, so the hover chip reads the frame's state).
    /// A window restored as maximized is built hidden and shown only once it
    /// is maximized (`window_state::reveal`), so that the zoom is never seen.
    /// This checks the half that needs a real window: a window that is never
    /// shown still reaches the maximized state. It is never shown here.
    fn hidden_maximized(handle: &AppHandle) {
        let window =
            WebviewWindowBuilder::new(handle, "maximized", WebviewUrl::App("check.html".into()))
                .visible(false)
                .focused(false)
                .focusable(false)
                .maximized(true)
                .inner_size(800.0, 600.0)
                .build();
        let Ok(window) = window else {
            record(
                "a hidden window can be maximized",
                Err("it was not built".into()),
            );
            return;
        };
        let deadline = Instant::now() + Duration::from_secs(3);
        while Instant::now() < deadline && !window.is_maximized().unwrap_or(false) {
            std::thread::sleep(Duration::from_millis(20));
        }
        let maximized = window.is_maximized().unwrap_or(false);
        let visible = window.is_visible().unwrap_or(true);
        verify(
            "a hidden window reaches the maximized state without being shown",
            maximized && !visible,
            || format!("maximized {maximized}, visible {visible}"),
        );
        gone(window);
    }

    /// The main window is built hidden and shown by `window_state::reveal`
    /// once its UI has drawn its first view (`window_ready`), and, when it
    /// is restored maximized, once it is maximized; or after a timeout, so
    /// that it is never lost. The act of showing is replaced here by a
    /// record of when it would happen, so no window is ever shown.
    fn reveal_waits(handle: &AppHandle) {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};

        let shown = |window: &WebviewWindow,
                     until: window_state::Until,
                     timeout: Duration|
         -> mpsc::Receiver<Instant> {
            let (tx, rx) = mpsc::channel();
            window_state::reveal_with(window, until, timeout, move |_| {
                let _ = tx.send(Instant::now());
            });
            rx
        };

        // The first view, then the window.
        let Ok(window) = hidden(handle, "reveal-painted", "check.html") else {
            record("reveal waits for the first view", Err("no window".into()));
            return;
        };
        let painted = Arc::new(AtomicBool::new(false));
        let before = window.is_visible();
        let rx = shown(
            &window,
            window_state::Until {
                maximized: false,
                painted: Some(Arc::clone(&painted)),
            },
            Duration::from_secs(10),
        );
        let early = rx.recv_timeout(Duration::from_millis(300)).is_ok();
        let set = Instant::now();
        painted.store(true, Ordering::Release);
        let after = rx
            .recv_timeout(Duration::from_secs(2))
            .ok()
            .map(|at| at - set);
        verify(
            "reveal waits for the first view and follows it at once",
            !early && after.is_some_and(|d| d < Duration::from_millis(100)),
            || format!("shown early {early}, after the first view {after:?}"),
        );
        record(
            "the reveal check showed no window",
            stays_hidden(&window, before),
        );
        gone(window);

        // Nothing comes: the timeout shows it.
        let Ok(window) = hidden(handle, "reveal-timeout", "check.html") else {
            record("reveal shows after the timeout", Err("no window".into()));
            return;
        };
        let started = Instant::now();
        let rx = shown(
            &window,
            window_state::Until {
                maximized: false,
                painted: Some(Arc::new(AtomicBool::new(false))),
            },
            Duration::from_millis(600),
        );
        let at = rx
            .recv_timeout(Duration::from_secs(3))
            .ok()
            .map(|at| at - started);
        verify(
            "reveal shows a window whose UI never says it is drawn after the timeout",
            at.is_some_and(|d| d >= Duration::from_millis(600) && d < Duration::from_millis(900)),
            || format!("shown after {at:?}"),
        );
        gone(window);

        // Restored maximized: both the first view and the maximized frame.
        let window = WebviewWindowBuilder::new(
            handle,
            "reveal-maximized",
            WebviewUrl::App("check.html".into()),
        )
        .visible(false)
        .focused(false)
        .focusable(false)
        .maximized(true)
        .inner_size(800.0, 600.0)
        .build();
        let Ok(window) = window else {
            record("reveal waits for both", Err("no window".into()));
            return;
        };
        let (tx, rx) = mpsc::channel();
        window_state::reveal_with(
            &window,
            window_state::Until {
                maximized: true,
                painted: Some(Arc::new(AtomicBool::new(true))),
            },
            Duration::from_secs(10),
            move |w| {
                let _ = tx.send(w.is_maximized());
            },
        );
        // A hidden window can take seconds to reach its maximized frame on a
        // busy machine (seen under the load of `scripts/ci.sh`).
        let at_show = rx.recv_timeout(Duration::from_secs(9));
        verify(
            "reveal shows a window restored maximized once it is maximized and drawn",
            matches!(at_show, Ok(Ok(true))),
            || format!("maximized when shown: {at_show:?}"),
        );
        gone(window);

        // The canvas colour is the window's background before the page paints.
        let Ok(window) = hidden(handle, "reveal-canvas", "check.html") else {
            return;
        };
        let _ = window.set_background_color(Some(chrome::canvas(true)));
        let rgb = window_background(&window);
        let want = chrome::canvas(true);
        let close = |a: f64, b: u8| (a * 255.0 - f64::from(b)).abs() < 1.5;
        verify(
            "the window takes the canvas colour as its background",
            rgb.is_some_and(|(r, g, b)| close(r, want.0) && close(g, want.1) && close(b, want.2)),
            || format!("background {rgb:?}"),
        );
        gone(window);

        // The page load alone shows the window, without `window_ready`: the
        // launch splash of `index.html` is what a slow start shows (ux-106).
        let painted = Arc::new(AtomicBool::new(false));
        let built = WebviewWindowBuilder::new(
            handle,
            "reveal-page-load",
            WebviewUrl::App("check.html".into()),
        )
        .visible(false)
        .focused(false)
        .focusable(false)
        .inner_size(800.0, 600.0)
        .on_page_load(window_state::show_on_page_load(&painted))
        .build();
        let Ok(window) = built else {
            record("reveal follows the page load", Err("no window".into()));
            return;
        };
        let started = Instant::now();
        let rx = shown(
            &window,
            window_state::Until {
                maximized: false,
                painted: Some(Arc::clone(&painted)),
            },
            Duration::from_secs(10),
        );
        let at = rx
            .recv_timeout(Duration::from_secs(5))
            .ok()
            .map(|at| at - started);
        verify(
            "reveal shows a window once its page has loaded, with no word from the UI",
            at.is_some() && painted.load(Ordering::Acquire),
            || format!("shown after {at:?}"),
        );
        gone(window);
    }

    /// Whether a window that `reveal_with` was told not to show is hidden.
    /// A window that is shown stays shown, so a hidden reading within two
    /// seconds proves that nothing showed it; the readings are retried
    /// because a reading can fail or, on a loaded runner, come back visible
    /// for a moment (once on GitHub's macOS runner, card rel-08). A reading
    /// that is never hidden fails, with what was read before the reveal.
    fn stays_hidden(window: &WebviewWindow, before: tauri::Result<bool>) -> Result<(), String> {
        let deadline = Instant::now() + Duration::from_secs(2);
        let mut readings = Vec::new();
        loop {
            let now = window.is_visible();
            if matches!(now, Ok(false)) {
                return Ok(());
            }
            if readings.len() < 8 {
                readings.push(format!("{now:?}"));
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "the window is not hidden: before the reveal {before:?}, after it {}",
                    readings.join(", ")
                ));
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    /// The sRGB components of a window's background colour.
    fn window_background(window: &WebviewWindow) -> Option<(f64, f64, f64)> {
        let (tx, rx) = mpsc::channel();
        let ns = window.ns_window().ok()? as usize;
        window
            .run_on_main_thread(move || {
                // SAFETY: `ns` is the window's live `NSWindow`, read on the
                // main thread while the window exists; the messages are
                // AppKit's public `backgroundColor`, `sRGBColorSpace`,
                // `colorUsingColorSpace:` and component getters.
                let rgb = unsafe {
                    let window = ns as *mut AnyObject;
                    let color: *mut AnyObject = msg_send![window, backgroundColor];
                    let space: *mut AnyObject = msg_send![class!(NSColorSpace), sRGBColorSpace];
                    let srgb: *mut AnyObject = msg_send![color, colorUsingColorSpace: space];
                    if srgb.is_null() {
                        None
                    } else {
                        let r: f64 = msg_send![srgb, redComponent];
                        let g: f64 = msg_send![srgb, greenComponent];
                        let b: f64 = msg_send![srgb, blueComponent];
                        Some((r, g, b))
                    }
                };
                let _ = tx.send(rgb);
            })
            .ok()?;
        rx.recv_timeout(Duration::from_secs(3)).ok().flatten()
    }

    fn frame_hover(check: &WebviewWindow) {
        let v = eval(
            check,
            "(() => { const r = document.getElementById('frame2').getBoundingClientRect(); return [r.x + 20, r.y + 20]; })()",
        );
        let point = (v[0].as_f64().unwrap_or(0.0), v[1].as_f64().unwrap_or(0.0));
        let shift = SHIFT
            .lock()
            .unwrap()
            .iter()
            .find(|(label, _)| label == check.label())
            .map_or((0.0, 0.0), |(_, s)| *s);
        let at = (point.0 + shift.0, point.1 + shift.1);
        // A synthetic mouse move does not update hover in a hidden window
        // (seen 2026-12-07: not even for a link of the page itself), so the
        // button goes down on the link, which does, and comes up outside
        // the frame, so that no click happens.
        with_view(check, move |view| send_button(view, at, true));
        let read = "(() => { const f = document.getElementById('frame2'); const a = f.contentDocument.querySelector('a:hover'); return [f.matches(':hover'), a ? a.getAttribute('href') : null]; })()";
        let until = Instant::now() + Duration::from_secs(3);
        let mut seen = eval(check, read);
        while seen[1].is_null() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(50));
            seen = eval(check, read);
        }
        let outside = (10.0 + shift.0, 20.0 + shift.1);
        with_view(check, move |view| send_button(view, outside, false));
        verify(
            "hover: the page reads the link under the pointer in a sandboxed frame",
            seen[0] == Value::Bool(true) && seen[1] == "https://example.test/frame2",
            || format!("read {seen}"),
        );
        let focused = eval(
            check,
            "(() => { const d = document.getElementById('frame4').contentDocument; d.querySelector('a').focus(); return d.activeElement ? d.activeElement.getAttribute('href') : null; })()",
        );
        verify(
            "hover: the page reads the focused link of a sandboxed frame",
            focused == "https://nomailer-link.invalid/0123456789abcdef",
            || format!("read {focused}"),
        );
    }

    /// Sends a synthetic left button press (`down`) or release to the view
    /// object.
    fn send_button(view: &AnyObject, css: (f64, f64), down: bool) {
        let (kind, selector) = if down {
            (1usize, sel!(mouseDown:))
        } else {
            (2, sel!(mouseUp:))
        };
        // SAFETY: public AppKit API on the main thread, as in `send_mouse`.
        unsafe {
            let window: *mut AnyObject = msg_send![view, window];
            let number: isize = match window.as_ref() {
                Some(w) => msg_send![w, windowNumber],
                None => 0,
            };
            let location: Point = msg_send![view, convertPoint: Point { x: css.0, y: css.1 }, toView: std::ptr::null_mut::<AnyObject>()];
            let event: *mut AnyObject = msg_send![
                class!(NSEvent),
                mouseEventWithType: kind,
                location: location,
                modifierFlags: 0usize,
                timestamp: 0.0f64,
                windowNumber: number,
                context: std::ptr::null_mut::<AnyObject>(),
                eventNumber: 0isize,
                clickCount: 1isize,
                pressure: 1.0f32
            ];
            if let Some(event) = event.as_ref() {
                let _: () = msg_send![view, performSelector: selector, withObject: event];
            }
        }
    }

    /// Keys a browser binds: none reloads, zooms, goes back or opens the
    /// inspector. The events go to the view object and to the menu bar
    /// directly; the window is not key, so this shows what WebKit and the
    /// menu bar bind, not what a focused window would receive.
    fn keys(handle: &AppHandle, check: &WebviewWindow, marker: &Value) {
        let settings = with_view(check, |view| {
            // SAFETY: public WKWebView properties, read on the main thread.
            unsafe {
                let magnify: bool = msg_send![view, allowsMagnification];
                let swipe: bool = msg_send![view, allowsBackForwardNavigationGestures];
                (magnify, swipe)
            }
        });
        verify("keys: pinch zoom is off", !settings.0, || {
            "allowsMagnification is on".into()
        });
        verify("keys: back and forward swipes are off", !settings.1, || {
            "allowsBackForwardNavigationGestures is on".into()
        });
        eval(check, "history.pushState({}, '', '#second')");
        let cases: [(&str, &str, u16, usize); 7] = [
            ("Cmd+R", "r", 15, COMMAND),
            ("Cmd+Shift+R", "R", 15, COMMAND | (1 << 17)),
            ("Cmd+=", "=", 24, COMMAND),
            ("Cmd+-", "-", 27, COMMAND),
            ("Cmd+[", "[", 33, COMMAND),
            ("Option+Cmd+I", "i", 34, COMMAND | OPTION),
            ("F5", "\u{F708}", 96, 0),
        ];
        let (tx, rx) = mpsc::channel::<String>();
        let listening = handle.listen_any(menu::COMMAND_EVENT, move |event| {
            let _ = tx.send(event.payload().to_owned());
        });
        let mut handled = Vec::new();
        for (name, chars, code, flags) in cases {
            let chars = chars.to_owned();
            let taken = with_view(check, move |view| {
                let event = key_event(view, &chars, code, flags);
                // SAFETY: public AppKit API on the main thread.
                unsafe {
                    let app: *mut AnyObject = msg_send![class!(NSApplication), sharedApplication];
                    let main: *mut AnyObject = msg_send![&*app, mainMenu];
                    let by_menu: bool = match main.as_ref() {
                        Some(m) => msg_send![m, performKeyEquivalent: &*event],
                        None => false,
                    };
                    let _: bool = msg_send![view, performKeyEquivalent: &*event];
                    let _: () = msg_send![view, keyDown: &*event];
                    by_menu
                }
            });
            if taken {
                handled.push(name);
            }
        }
        std::thread::sleep(Duration::from_millis(500));
        handle.unlisten(listening);
        let commands: Vec<String> = rx.try_iter().collect();
        // Cmd+R and Cmd+Shift+R are Reply and Reply All (ux-06); disabled
        // here, so AppKit may claim the key but no command runs.
        verify(
            "keys: the menu bar takes none of Cmd+=, Cmd+[, Option+Cmd+I, F5; Cmd+R only as a disabled Reply",
            handled
                .iter()
                .all(|n| matches!(*n, "Cmd+R" | "Cmd+Shift+R"))
                && commands.is_empty(),
            || format!("taken {handled:?}, commands {commands:?}"),
        );
        let at = eval(check, "location.href");
        verify(
            "keys: no reload or history step (page and address unchanged)",
            eval(check, "window.marker") == *marker && at == "tauri://localhost/check.html#second",
            || format!("at {at}"),
        );
        let zoom = with_view(check, |view| {
            // SAFETY: public WKWebView properties, read on the main thread.
            unsafe {
                let page: f64 = msg_send![view, pageZoom];
                let magnification: f64 = msg_send![view, magnification];
                (page, magnification)
            }
        });
        verify("keys: no zoom", zoom == (1.0, 1.0), || format!("{zoom:?}"));
        let window = check.clone();
        let inspector = on_main(handle, move || window.is_devtools_open());
        verify("keys: the inspector stays closed", !inspector, || {
            "open".into()
        });
    }

    /// A conversation scrolls as one pane (ux-04): the message frames,
    /// sized to their documents, leave the wheel to the conversation. The
    /// frame's document (the core's `FRAME_STYLE`) does not scroll
    /// vertically and does not contain its overscroll, so WebKit passes a
    /// wheel over a frame on to `.thread`. (A synthetic wheel event reaches no page in these hidden
    /// windows, so this checks the styles WebKit computes, not the gesture.)
    fn thread_frames(thread: &WebviewWindow) {
        let ready = wait_for(
            thread,
            "window.marker === 'thread' && [...document.querySelectorAll('iframe.body')].every((f) => f.offsetHeight > 1000)",
            Duration::from_secs(10),
        );
        verify("thread page: frames grow to their messages", ready, || {
            format!(
                "{}",
                eval(
                    thread,
                    "[...document.querySelectorAll('iframe.body')].map((f) => f.offsetHeight)"
                )
            )
        });
        if !ready {
            return;
        }
        let styles = eval(
            thread,
            r#"[...document.querySelectorAll('iframe.body')].map((f) => {
                const root = f.contentDocument.documentElement;
                const s = getComputedStyle(root);
                return [s.overflowY, s.overscrollBehaviorY];
              })"#,
        );
        let ok = styles.as_array().is_some_and(|frames| {
            !frames.is_empty() && frames.iter().all(|f| f[0] == "hidden" && f[1] == "auto")
        });
        verify(
            "thread page: a message frame passes the wheel on (no vertical scroll, overscroll not contained)",
            ok,
            || format!("[overflowY, overscroll-behavior-y] of each frame's root: {styles}"),
        );
    }

    /// Code and quotes stay inside the reading pane (ux-75): each frame of
    /// [`wide_bodies`], 520 px wide and holding the core's sanitized message
    /// in its own document, does not scroll sideways.
    fn wide_frames(thread: &WebviewWindow) {
        let script = r#"[...document.querySelectorAll('iframe.wide:not(.still)')].map((f) => {
                const d = f.contentDocument;
                return d && d.readyState === 'complete' ? [d.documentElement.scrollWidth, d.documentElement.clientWidth] : null;
              })"#;
        let ready = wait_for(
            thread,
            &format!("{script}.every((w) => w !== null)"),
            Duration::from_secs(10),
        );
        let widths = eval(thread, script);
        let ok = ready
            && widths.as_array().is_some_and(|frames| {
                frames.len() == wide_bodies().len()
                    && frames.iter().all(|w| {
                        let scroll = w[0].as_f64().unwrap_or(f64::MAX);
                        let client = w[1].as_f64().unwrap_or(0.0);
                        client > 400.0 && scroll <= client
                    })
            });
        verify(
            "thread page: code and quotes stay inside a 520 px frame (no sideways scroll)",
            ok,
            || format!("[scrollWidth, clientWidth] of each frame's root: {widths}"),
        );
        still_wide_frames(thread);
    }

    /// A message still wider than its frame after wrapping (ux-75) scrolls
    /// sideways inside that frame: the frame's document is wider than the
    /// frame, can be scrolled sideways, does not scroll vertically, does
    /// not contain its overscroll (so a vertical wheel still reaches the
    /// conversation), and the frame is as tall as the document. A synthetic
    /// wheel reaches no page in these hidden windows, so the gesture itself
    /// is not checked here.
    fn still_wide_frames(thread: &WebviewWindow) {
        let script = r#"[...document.querySelectorAll('iframe.still')].map((f) => {
                const d = f.contentDocument;
                if (!d || d.readyState !== 'complete') return null;
                const root = d.documentElement;
                const s = d.defaultView.getComputedStyle(root);
                d.defaultView.scrollTo(40, 0);
                const scrolled = d.defaultView.scrollX;
                d.defaultView.scrollTo(0, 0);
                return {
                  scroll: root.scrollWidth, client: root.clientWidth, scrolled,
                  x: s.overflowX, y: s.overflowY, over: s.overscrollBehaviorY + ' ' + s.overscrollBehaviorX,
                  tall: f.offsetHeight >= root.offsetHeight, attr: f.getAttribute('scrolling'),
                };
              })"#;
        let ready = wait_for(
            thread,
            &format!("{script}.every((w) => w !== null)"),
            Duration::from_secs(10),
        );
        let frames = eval(thread, script);
        let ok = ready
            && frames.as_array().is_some_and(|frames| {
                frames.len() == still_wide_bodies().len()
                    && frames.iter().all(|f| {
                        let scroll = f["scroll"].as_f64().unwrap_or(0.0);
                        let client = f["client"].as_f64().unwrap_or(f64::MAX);
                        scroll > client
                            && f["scrolled"].as_f64() == Some(40.0)
                            && f["x"] == "auto"
                            && f["y"] == "hidden"
                            && f["over"] == "auto auto"
                            && f["tall"] == true
                            && f["attr"].is_null()
                    })
            });
        verify(
            "thread page: a message wider than its frame scrolls sideways inside it",
            ok,
            || format!("each frame: {frames}"),
        );
    }

    /// The built UI in WKWebView: the styles of "Native window behaviour"
    /// and the UI's own context-menu decision.
    /// A rectangle in AppKit's coordinates (origin at the bottom left).
    #[repr(C)]
    #[derive(Clone, Copy, Debug)]
    struct Rect {
        origin: Point,
        size: Point,
    }

    // SAFETY: `NSRect` is `CGRect`, a `CGPoint` and a `CGSize` (two doubles
    // each), on 64-bit macOS; `Point` has the same layout as `CGSize`.
    unsafe impl Encode for Rect {
        const ENCODING: Encoding = Encoding::Struct(
            "CGRect",
            &[
                Point::ENCODING,
                Encoding::Struct("CGSize", &[f64::ENCODING, f64::ENCODING]),
            ],
        );
    }

    /// The window buttons of a hidden window with the shell's overlay title
    /// bar, as `(left, centre from the top, width, height)` in points, once
    /// tao has placed them.
    fn button_frames(handle: &AppHandle) -> Vec<(f64, f64, f64, f64)> {
        let window = chrome::overlay(
            WebviewWindowBuilder::new(handle, "chrome", WebviewUrl::App("check.html".into()))
                .visible(false)
                .focused(false)
                .focusable(false)
                .inner_size(1200.0, 780.0),
        )
        .build()
        .unwrap();
        let ns_window = window.ns_window().unwrap() as usize;
        let frames = on_main(handle, move || {
            // SAFETY: `ns_window` is the live `NSWindow` of a window this
            // check still owns; public AppKit API on the main thread.
            unsafe {
                let ns_window = ns_window as *mut AnyObject;
                // tao places the buttons when its view draws, as a shown
                // window's does; draw it once, off screen.
                let content: *mut AnyObject = msg_send![&*ns_window, contentView];
                let _: () = msg_send![&*content, display];
                let frame: Rect = msg_send![&*ns_window, frame];
                (0usize..3)
                    .map(|kind| {
                        let button: *mut AnyObject =
                            msg_send![&*ns_window, standardWindowButton: kind];
                        let bounds: Rect = msg_send![&*button, bounds];
                        let nil: *mut AnyObject = std::ptr::null_mut();
                        let r: Rect = msg_send![&*button, convertRect: bounds, toView: nil];
                        (
                            r.origin.x,
                            frame.size.y - (r.origin.y + r.size.y / 2.0),
                            r.size.x,
                            r.size.y,
                        )
                    })
                    .collect()
            }
        });
        window.destroy().unwrap();
        frames
    }

    /// The window buttons line up with the UI's title bar row ("Window
    /// chrome" in docs/06-design-system.md).
    fn window_buttons(handle: &AppHandle) {
        let frames = button_frames(handle);
        let near = |a: f64, b: f64| (a - b).abs() <= 0.5;
        verify(
            "window buttons: centred on the title bar row",
            frames.len() == 3 && frames.iter().all(|f| near(f.1, chrome::TITLE_BAR_CENTRE)),
            || format!("{frames:?}, expected centre {}", chrome::TITLE_BAR_CENTRE),
        );
        verify(
            "window buttons: the close button starts at the inset",
            frames
                .first()
                .is_some_and(|f| near(f.0, chrome::TRAFFIC_LIGHT_X)),
            || format!("{frames:?}, expected x {}", chrome::TRAFFIC_LIGHT_X),
        );
        verify(
            "window buttons: as much room after the zoom button as before the close button",
            frames.last().is_some_and(|f| {
                near(
                    f.0 + f.2 + chrome::TRAFFIC_LIGHT_X,
                    chrome::TRAFFIC_LIGHT_INSET,
                )
            }),
            || format!("{frames:?}, expected inset {}", chrome::TRAFFIC_LIGHT_INSET),
        );
    }

    fn built_ui(ui: &WebviewWindow) {
        let loaded = wait_for(
            ui,
            "document.readyState === 'complete' && document.documentElement.hasAttribute('data-native')",
            Duration::from_secs(10),
        );
        verify(
            "built UI: loads and marks the root data-native",
            loaded,
            || "not loaded".into(),
        );
        if !loaded {
            return;
        }
        std::thread::sleep(Duration::from_millis(500));
        let styles = eval(
            ui,
            r#"(() => {
                const s = (e) => getComputedStyle(e);
                const input = document.createElement('input');
                const editor = document.createElement('div');
                editor.contentEditable = 'true';
                const selectable = document.createElement('span');
                selectable.className = 'selectable';
                const img = document.createElement('img');
                const a = document.createElement('a');
                a.href = '#';
                document.body.append(input, editor, selectable, img, a);
                const out = {
                  htmlOverscroll: s(document.documentElement).overscrollBehaviorY,
                  bodyOverscroll: s(document.body).overscrollBehaviorY,
                  bodySelect: s(document.body).webkitUserSelect || s(document.body).userSelect,
                  bodyCursor: s(document.body).cursor,
                  inputSelect: s(input).webkitUserSelect || s(input).userSelect,
                  editorSelect: s(editor).webkitUserSelect || s(editor).userSelect,
                  selectableSelect: s(selectable).webkitUserSelect || s(selectable).userSelect,
                  imgDrag: s(img).webkitUserDrag,
                  linkDrag: s(a).webkitUserDrag,
                };
                input.remove(); editor.remove(); selectable.remove(); img.remove(); a.remove();
                return out;
              })()"#,
        );
        let get = |k: &str| styles[k].as_str().unwrap_or_default().to_owned();
        verify(
            "built UI: the page does not bounce (overscroll-behavior none)",
            get("htmlOverscroll") == "none" && get("bodyOverscroll") == "none",
            || format!("{styles}"),
        );
        verify(
            "built UI: chrome text is not selectable, arrow cursor",
            get("bodySelect") == "none" && get("bodyCursor") == "default",
            || format!("{styles}"),
        );
        verify(
            "built UI: fields, editors and .selectable text are selectable",
            ["inputSelect", "editorSelect", "selectableSelect"]
                .iter()
                .all(|k| get(k) != "none"),
            || format!("{styles}"),
        );
        verify(
            "built UI: images and links cannot be dragged",
            get("imgDrag") == "none" && get("linkDrag") == "none",
            || format!("{styles}"),
        );
        let scrollers = eval(
            ui,
            r#"(() => { const bad = []; for (const e of document.querySelectorAll('*')) { const s = getComputedStyle(e); if (/(auto|scroll)/.test(s.overflowY) && s.overscrollBehaviorY === 'auto') bad.push(e.tagName + '.' + e.className); } return bad; })()"#,
        );
        verify(
            "built UI: every scrolling element contains its overscroll",
            scrollers.as_array().is_some_and(Vec::is_empty),
            || format!("{scrollers}"),
        );
        // A right-click on chrome: the UI prevents it, so WebKit builds no menu.
        calibrate(ui, (5.0, 590.0));
        CAPTURED.lock().unwrap().clear();
        click(ui, (5.0, 590.0), true);
        std::thread::sleep(Duration::from_millis(800));
        let captured = CAPTURED.lock().unwrap().clone();
        verify(
            "built UI: a right-click on chrome opens no menu",
            captured.iter().all(|c| c.after.iter().all(|i| i.separator)),
            || {
                captured
                    .iter()
                    .map(|c| describe(&c.after))
                    .collect::<Vec<_>>()
                    .join("; ")
            },
        );
    }
}
