//! UI checks in a real WKWebView (card qa-1.0; architecture document,
//! "Test automation").
//!
//! The UI built with the stub bridge (`npm --prefix ui run build:e2e`, in
//! `ui/dist-e2e`) runs in hidden windows of a Tauri app configured as the
//! desktop app is: the content security policy and `freezePrototype` of
//! `tauri.conf.json`, the built assets served through Tauri's own protocol.
//! Each scenario opens a hidden, unfocused window with its stub answers as
//! an initialization script, runs a script in the page that clicks through
//! the flow with DOM calls (never input to the screen) and reports what it
//! found. Message documents come from the core (`message::render_with`), so
//! the frames hold what the shell would hand the UI.
//!
//! The Playwright tests in `ui/e2e` cover the same flows in Playwright's
//! WebKit, without the app's policy and without the system's WKWebView;
//! this file checks that they hold in the webview the app ships with.
//!
//! AppKit needs the main thread, so this file has its own `main`
//! (`harness = false`). macOS only; skipped when `ui/dist-e2e` is missing.

#![allow(unsafe_code, clippy::unwrap_used, clippy::expect_used)]

// The navigation policy, for a link clicked in a plain-text message (cards
// ux-140, ux-141); what it would open is recorded, so no browser starts.
#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod logging {
    pub fn info(_: &str, message: &str) {
        println!("  log   {message}");
    }
    pub fn warn(_: &str, message: &str) {
        println!("  warn  {message}");
    }
}
#[cfg(target_os = "macos")]
#[allow(dead_code)]
mod outside {
    use std::sync::Mutex;

    pub static OPENED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    /// The waiting launch: a click in a message must never come here.
    pub fn launch(address: &str) -> std::io::Result<()> {
        OPENED.lock().unwrap().push(format!("waited for {address}"));
        Ok(())
    }

    pub fn launch_detached(address: &str) -> std::io::Result<()> {
        OPENED.lock().unwrap().push(address.to_owned());
        Ok(())
    }
}
#[cfg(target_os = "macos")]
#[allow(dead_code, unused_imports)]
#[path = "../src/native.rs"]
mod native;

#[cfg(not(target_os = "macos"))]
fn main() {
    println!("shell UI checks: skipped (macOS only)");
}

#[cfg(target_os = "macos")]
fn main() {
    mac::main();
}

#[cfg(target_os = "macos")]
mod mac {
    use std::borrow::Cow;
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    use serde_json::{Value, json};
    use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
    use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry};

    use crate::{native, outside};

    // The memory soak of card perf-11, a file of its own.
    mod soak {
        include!("shell_ui/soak.rs");
    }

    static RESULTS: Mutex<Vec<(String, Result<(), String>)>> = Mutex::new(Vec::new());

    fn record(name: &str, result: Result<(), String>) {
        match &result {
            Ok(()) => println!("  ok    {name}"),
            Err(e) => println!("  FAIL  {name}: {e}"),
        }
        RESULTS.lock().unwrap().push((name.to_owned(), result));
    }

    // ---- assets ----------------------------------------------------------

    /// Serves `ui/dist-e2e` as the app's assets.
    struct Dist(PathBuf);

    impl tauri::Assets<Wry> for Dist {
        fn get(&self, key: &AssetKey) -> Option<Cow<'_, [u8]>> {
            let path = key.as_ref().trim_start_matches('/');
            if path.split('/').any(|part| part == "..") {
                return None;
            }
            std::fs::read(self.0.join(path)).ok().map(Cow::Owned)
        }
        fn iter(&self) -> Box<AssetsIter<'_>> {
            Box::new(std::iter::empty())
        }
        fn csp_hashes(&self, _: &AssetKey) -> Box<dyn Iterator<Item = CspHash<'_>> + '_> {
            Box::new(std::iter::empty())
        }
    }

    fn dist() -> Option<PathBuf> {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist-e2e");
        dist.join("index.html").is_file().then_some(dist)
    }

    /// The security settings of `tauri.conf.json`.
    fn app_security() -> (tauri::utils::config::Csp, bool) {
        let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let security = &conf["app"]["security"];
        let csp = serde_json::from_value(security["csp"].clone()).unwrap();
        (csp, security["freezePrototype"].as_bool().unwrap_or(false))
    }

    // ---- start-up --------------------------------------------------------

    pub fn main() {
        let Some(dist) = dist() else {
            println!(
                "shell UI checks: skipped (ui/dist-e2e not found; run `npm --prefix ui run build:e2e`)"
            );
            return;
        };
        let started = Instant::now();
        // A temporary data directory, as AGENTS.md asks of every harness;
        // the stub bridge writes nothing, but the webview's own storage
        // (sessionStorage, caches) stays out of the real one.
        let data = std::env::temp_dir().join(format!("nomailer-shell-ui-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        // SAFETY: called at the start of `main`, before any other thread exists.
        unsafe { std::env::set_var("NOMAILER_DATA_DIR", &data) };

        let second_pass = std::env::var(PASS).is_ok_and(|v| v == "scroll-bars");
        // The memory soak (card perf-11) replaces the checks when asked for.
        let soak_run = std::env::var("NOMAILER_SOAK_UI").is_ok_and(|v| v == "1");
        if !second_pass && !soak_run {
            scroll_bars_pass();
        }

        let mut context = tauri::test::mock_context::<Wry, _>(Dist(dist));
        let (csp, freeze) = app_security();
        context.config_mut().app.security.csp = Some(csp);
        context.config_mut().app.security.freeze_prototype = freeze;
        let mut app = tauri::Builder::<Wry>::default()
            .enable_macos_default_menu(false)
            .activate_ignoring_other_apps(false)
            .invoke_handler(tauri::generate_handler![native::follow_frame_link])
            .setup(move |app| {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        if soak_run {
                            soak::run(&handle);
                        } else if second_pass {
                            scroll_bars_checks(&handle);
                        } else {
                            run(&handle);
                        }
                    }));
                    if outcome.is_err() {
                        record("checks ran to the end", Err("a check panicked".into()));
                    }
                    finish(started, &data);
                });
                Ok(())
            })
            .build(context)
            .expect("the check app starts");
        app.set_activation_policy(tauri::ActivationPolicy::Prohibited);
        // Scenarios close their window before the next opens; the app must
        // not quit when none is left. `finish` ends the process.
        app.run(|_, event| {
            if let tauri::RunEvent::ExitRequested { api, .. } = event {
                api.prevent_exit();
            }
        });
    }

    fn finish(started: Instant, data: &Path) {
        let results = RESULTS.lock().unwrap();
        let failed = results.iter().filter(|(_, r)| r.is_err()).count();
        println!(
            "\nshell UI checks: {} passed, {failed} failed, {:.1}s",
            results.len() - failed,
            started.elapsed().as_secs_f64()
        );
        let _ = std::fs::remove_dir_all(data);
        std::process::exit(i32::from(failed > 0));
    }

    // ---- scroll bars that take room ----------------------------------------

    /// Set in the second pass, which the first runs as a child process.
    const PASS: &str = "NOMAILER_SHELL_UI_PASS";

    /// The checks whose layout depends on the width of scroll bars run again
    /// in a child process with scroll bars that take room in the layout, as a
    /// Mac without a trackpad shows them, and as the GitHub runners do (card
    /// rel-08). `AppleShowScrollBars` is given as an argument, so it is read
    /// from the argument domain of that process alone; no setting of the
    /// machine changes. WebKit reads the scroller style when it starts a web
    /// process, so it cannot change within one run.
    fn scroll_bars_pass() {
        let outcome = std::env::current_exe()
            .map_err(|e| e.to_string())
            .and_then(|exe| {
                std::process::Command::new(exe)
                    .args(["-AppleShowScrollBars", "Always"])
                    .env(PASS, "scroll-bars")
                    .status()
                    .map_err(|e| e.to_string())
            })
            .and_then(|status| {
                if status.success() {
                    Ok(())
                } else {
                    Err(format!("the child pass ended with {status}"))
                }
            });
        record(
            "scroll bars that take room: the second pass passed",
            outcome,
        );
    }

    fn scroll_bars_checks(handle: &AppHandle) {
        println!(
            "shell UI checks, second pass: scroll bars that take room (AppleShowScrollBars Always)"
        );
        check(
            handle,
            "scroll bars take room in this pass",
            "index.html",
            "",
            include_str!("shell_ui/scroll-bars.js"),
        );
        calendar_choice(handle, ", with scroll bars that take room");
        calendar_grid(handle);
    }

    fn calendar_choice(handle: &AppHandle, variant: &str) {
        check(
            handle,
            &format!(
                "event editor: the calendar list floats above the dialog, right edge on the box, and Escape closes only the list (ux-89){variant}"
            ),
            "index.html",
            include_str!("shell_ui/calendar-choice.init.js"),
            include_str!("shell_ui/calendar-choice.js"),
        );
    }

    // ---- windows and scripts ---------------------------------------------

    /// Helpers every scenario script may use, as `qa.…`.
    const HELPERS: &str = include_str!("shell_ui/helpers.js");

    /// The scenarios open a message themselves, so the folder starts with none shown (card ux-29, "When a folder opens").
    const NO_AUTO_OPEN: &str = "try { if (localStorage.getItem('whenFolderOpens') === null) localStorage.setItem('whenFolderOpens', 'none'); } catch (e) {}";

    static NEXT: Mutex<u32> = Mutex::new(0);

    /// A hidden, unfocused window at `page` with `init` run before the UI.
    fn open(handle: &AppHandle, page: &str, init: &str) -> WebviewWindow {
        let label = {
            let mut n = NEXT.lock().unwrap();
            *n += 1;
            format!("w{n}")
        };
        let url = if page.contains('?') {
            WebviewUrl::CustomProtocol(format!("tauri://localhost/{page}").parse().unwrap())
        } else {
            WebviewUrl::App(page.into())
        };
        WebviewWindowBuilder::new(handle, &label, url)
            .visible(false)
            .focused(false)
            .focusable(false)
            .inner_size(1280.0, 800.0)
            .initialization_script(format!("{HELPERS}\n{NO_AUTO_OPEN}\n{init}"))
            .build()
            .unwrap()
    }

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

    /// Runs an async scenario `body` (a function body that may `await` and
    /// throws on failure) and returns what it returned, or the error.
    fn scenario(window: &WebviewWindow, body: &str, timeout: Duration) -> Result<Value, String> {
        eval(
            window,
            &format!(
                "window.__qaResult = undefined; (async () => {{ {body}\n }})().then(\
                 (r) => {{ window.__qaResult = {{ ok: true, value: r === undefined ? null : r }}; }},\
                 (e) => {{ window.__qaResult = {{ ok: false, error: String(e && e.message || e), log: qa.log }}; }}); true"
            ),
        );
        if !wait_for(window, "window.__qaResult !== undefined", timeout) {
            let log = eval(window, "qa.log");
            return Err(format!("timed out; log {log}"));
        }
        let result = eval(window, "window.__qaResult");
        if result["ok"] == Value::Bool(true) {
            Ok(result["value"].clone())
        } else {
            Err(format!("{} (log {})", result["error"], result["log"]))
        }
    }

    /// Opens a window, waits for the UI, runs the scenario, records the
    /// result under `name` and closes the window.
    fn check(handle: &AppHandle, name: &str, page: &str, init: &str, body: &str) -> Option<Value> {
        let window = open(handle, page, init);
        let ready = wait_for(
            &window,
            "document.readyState === 'complete' && !!window.__nomailerStub && !!document.querySelector('#app *, body > div *')",
            Duration::from_secs(15),
        );
        let outcome = if ready {
            scenario(&window, body, Duration::from_secs(60))
        } else {
            Err(format!(
                "the UI did not start; state {}, errors {}",
                eval(
                    &window,
                    "[location.href, document.readyState, typeof window.qa, !!window.__nomailerStub, document.body && document.body.innerHTML.length]"
                ),
                eval(&window, "window.qa && qa.errors")
            ))
        };
        let errors = eval(&window, "qa.errors");
        let _ = window.destroy();
        // Let WebKit tear the view down before the next one starts.
        std::thread::sleep(Duration::from_millis(500));
        let outcome = outcome.and_then(|value| match errors.as_array() {
            Some(list) if !list.is_empty() => Err(format!("page errors {errors}")),
            _ => Ok(value),
        });
        let value = outcome.as_ref().ok().cloned();
        record(name, outcome.map(drop));
        value
    }

    // ---- data from the core ----------------------------------------------

    const PIXEL: &[u8] = &[
        0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f,
        0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xfc,
        0xcf, 0xc0, 0x50, 0x0f, 0x00, 0x04, 0x85, 0x01, 0x80, 0x84, 0xa9, 0x8c, 0x21, 0x00, 0x00,
        0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
    ];

    fn base64(bytes: &[u8]) -> String {
        const ABC: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let b = [
                chunk[0],
                *chunk.get(1).unwrap_or(&0),
                *chunk.get(2).unwrap_or(&0),
            ];
            let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(char::from(ABC[((n >> (18 - 6 * i)) & 63) as usize]));
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    /// A synthetic newsletter: a style block, a picture placed through
    /// `cid:`, a remote image and a script, in `multipart/related`.
    fn newsletter() -> Vec<u8> {
        let html = "<html><head><style>.note { color: rgb(0, 51, 102); } \
            td { border: 1px solid rgb(10, 20, 30); }</style></head><body>\
            <p class=\"note\">Styled paragraph</p>\
            <img id=\"logo\" src=\"cid:logo@example.test\" alt=\"Logo\">\
            <img id=\"remote\" src=\"https://images.example.test/banner.png\" alt=\"Banner\">\
            <table><tr><td>cell</td></tr></table>\
            <script>document.body.dataset.ran = 'yes'</script></body></html>";
        format!(
            "From: News <news@example.test>\r\nTo: pilot@example.test\r\n\
             Subject: Newsletter\r\nDate: Tue, 14 Nov 2023 12:00:00 +0000\r\n\
             Message-ID: <news-1@example.test>\r\nMIME-Version: 1.0\r\n\
             Content-Type: multipart/related; boundary=\"b1\"\r\n\r\n\
             --b1\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n\
             --b1\r\nContent-Type: image/png\r\nContent-ID: <logo@example.test>\r\n\
             Content-Disposition: inline; filename=\"logo.png\"\r\n\
             Content-Transfer-Encoding: base64\r\n\r\n{}\r\n--b1--\r\n",
            base64(PIXEL)
        )
        .into_bytes()
    }

    /// A synthetic message with code pasted from Visual Studio Code (a
    /// `div` with `white-space: pre` around coloured `span`s) and a table
    /// 1,400 px wide (card ux-75).
    fn wide_message() -> Vec<u8> {
        let line = format!("const value = someFunction({});", "argument, ".repeat(30));
        let html = format!(
            "<html><body><p>Here is the code.</p>\
             <div style=\"color: #cccccc;background-color: #1f1f1f;font-family: Menlo, Monaco, 'Courier New', monospace;font-size: 12px;line-height: 18px;white-space: pre;\">\
             <div><span style=\"color: #569cd6;\">function</span><span style=\"color: #cccccc;\"> example() {{</span></div>\
             <div><span style=\"color: #cccccc;\">    {line}</span></div><div><span style=\"color: #cccccc;\">}}</span></div></div>\
             <table width=\"1400\"><tr><td>Column one</td><td>Column two</td></tr></table>\
             </body></html>"
        );
        format!(
            "From: News <news@example.test>\r\nTo: pilot@example.test\r\n\
             Subject: Wide\r\nDate: Tue, 14 Nov 2023 12:00:00 +0000\r\n\
             Message-ID: <wide-1@example.test>\r\nMIME-Version: 1.0\r\n\
             Content-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n"
        )
        .into_bytes()
    }

    /// Synthetic messages of each body kind for the selection check, keyed
    /// by kind, each with the text its body must contain.
    fn selection_messages() -> Value {
        const HEAD: &str = "From: Mail Delivery <postmaster@example.test>\r\n\
            To: pilot@example.test\r\nDate: Tue, 14 Nov 2023 12:00:00 +0000\r\n\
            MIME-Version: 1.0\r\n";
        let report = format!(
            "{HEAD}Subject: Failed to deliver message\r\n\
             Message-ID: <dsn-1@example.test>\r\n\
             Content-Type: multipart/report; report-type=delivery-status; boundary=\"r1\"\r\n\r\n\
             --r1\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
             Your message could not be delivered to nobody@example.test.\r\n\
             --r1\r\nContent-Type: message/delivery-status\r\n\r\n\
             Reporting-MTA: dns; mx.example.test\r\n\r\n\
             Final-Recipient: rfc822; nobody@example.test\r\nAction: failed\r\nStatus: 5.1.1\r\n\r\n\
             --r1\r\nContent-Type: message/rfc822-headers\r\n\r\n\
             From: pilot@example.test\r\nTo: nobody@example.test\r\nSubject: Hello\r\n\r\n\
             --r1--\r\n"
        );
        let plain = format!(
            "{HEAD}Subject: Plain\r\nMessage-ID: <plain-1@example.test>\r\n\
             Content-Type: text/plain; charset=utf-8\r\n\r\nA plain text body to copy.\r\n"
        );
        let styled = format!(
            "{HEAD}Subject: Styled\r\nMessage-ID: <styled-1@example.test>\r\n\
             Content-Type: text/html; charset=utf-8\r\n\r\n\
             <html><head><style>p {{ color: rgb(0, 51, 102); }}</style></head>\
             <body><p>A styled body to copy.</p></body></html>\r\n"
        );
        let bare = format!(
            "{HEAD}Subject: Bare\r\nMessage-ID: <bare-1@example.test>\r\n\
             Content-Type: text/html; charset=utf-8\r\n\r\n<p>A bare body to copy.</p>\r\n"
        );
        let entry = |raw: &str, marker: &str| {
            let mut value = loaded(raw.as_bytes(), false, "block");
            value["marker"] = json!(marker);
            value
        };
        json!({
            "report": entry(&report, "could not be delivered"),
            "plain": entry(&plain, "plain text body to copy"),
            "styled": entry(&styled, "styled body to copy"),
            "bare": entry(&bare, "bare body to copy"),
        })
    }

    /// The answer of `load_message` for a raw message, as the shell gives it.
    fn loaded(raw: &[u8], images: bool, policy: &str) -> Value {
        let m = nomailer_core::message::render_with(raw, images);
        json!({
            "subject": m.subject,
            "from": [{ "name": "News", "email": "news@example.test" }],
            "to": [{ "name": null, "email": "pilot@example.test" }],
            "cc": [],
            "date": m.date,
            "text": m.text,
            "html": m.html,
            "blockedRemote": m.blocked_remote,
            "trackersBlocked": m.trackers.count,
            "trackerHosts": m.trackers.hosts,
            "trackerHostTotal": m.trackers.host_total,
            "remotePolicy": policy,
            "attachments": m.attachments.iter().map(|a| json!({
                "index": a.index,
                "name": a.name,
                "contentType": a.content_type,
                "size": a.size,
                "inline": a.inline,
                "shownInBody": a.shown_in_body,
            })).collect::<Vec<_>>(),
        })
    }

    // ---- the checks ------------------------------------------------------

    fn run(handle: &AppHandle) {
        println!(
            "shell UI checks (built UI with the stub bridge, the app's policy, hidden windows)"
        );
        let raw = newsletter();
        let blocked = loaded(&raw, false, "ask");
        let shown = loaded(&raw, true, "ask");
        check(
            handle,
            "reader: the core's document shows its style block and cid: picture under the app's policy",
            "index.html",
            &format!(
                "window.__nomailerStubOverrides = {{ loadMessage: (id, images) => images ? {shown} : {blocked} }};"
            ),
            include_str!("shell_ui/reader.js"),
        );
        text_links(handle);
        for file in [
            "warehouse-budget-2027.xlsx",
            "contract-draft-v3.docx",
            "q4-vendor-review.pptx",
        ] {
            check(
                handle,
                &format!(
                    "Office file window: {file} is drawn, searched and closed again from Find under the app's policy (ux-142)"
                ),
                &format!("office.html?file={file}"),
                include_str!("shell_ui/office.init.js"),
                include_str!("shell_ui/office.js"),
            );
        }
        let wide = loaded(&wide_message(), false, "block");
        check(
            handle,
            "reader: pasted code wraps and a wider table scrolls sideways inside its frame (ux-75)",
            "index.html",
            &format!("window.__nomailerStubOverrides = {{ loadMessage: () => ({wide}) }};"),
            include_str!("shell_ui/reader-wide.js"),
        );
        if let Some(measured) = check(
            handle,
            "reader: the Sensitivity bar's text keeps 4.5:1 in both themes (ux-97)",
            "index.html",
            "",
            include_str!("shell_ui/sensitivity.js"),
        ) {
            println!("        {measured}");
        }
        let selection_init = format!(
            "window.__messages = {}; window.__pick = 'report'; \
             window.__nomailerStubOverrides = {{ loadMessage: () => window.__messages[window.__pick] }};",
            selection_messages()
        );
        check(
            handle,
            "reader: the body of a delivery report, plain text and HTML can be selected",
            "index.html",
            &selection_init,
            include_str!("shell_ui/selection.js"),
        );
        check(
            handle,
            "conversation: the subject and header fields can be selected; a drag or double click does not toggle (ux-46)",
            "index.html",
            "window.__nomailerStubConversation = { size: 6, unread: [] };",
            include_str!("shell_ui/conversation-header.js"),
        );
        check(
            handle,
            "list: a plain drag of one row and of a selection reaches a folder (pointer events, ux-13)",
            "index.html",
            "",
            include_str!("shell_ui/row-drag.js"),
        );
        check(
            handle,
            "list: one row shows hover, none while dragging or after a drop, and it follows a scroll (ux-108)",
            "index.html",
            include_str!("shell_ui/row-hover.init.js"),
            include_str!("shell_ui/row-hover.js"),
        );
        check(
            handle,
            "list: a vertical drag selects a range drawn as one block, Escape gives the selection back, a sideways drag still moves (ux-109)",
            "index.html",
            include_str!("shell_ui/drag-select.init.js"),
            include_str!("shell_ui/drag-select.js"),
        );
        check(
            handle,
            "reader: text zoom with Cmd+= reaches the message frame and Cmd+0 resets it",
            "index.html",
            "",
            include_str!("shell_ui/zoom.js"),
        );
        check(
            handle,
            "keys: Outlook for Mac's Ctrl+5 and Ctrl+= act on the selected message and not in the search box (ux-22)",
            "index.html",
            "",
            include_str!("shell_ui/mac-keys.js"),
        );
        check(
            handle,
            "print: the memo document is laid out, styled and out of sight in the print frame",
            "index.html",
            "",
            include_str!("shell_ui/print.js"),
        );
        check(
            handle,
            "message window: double-click and Enter on a row ask for one",
            "index.html",
            "",
            include_str!("shell_ui/main-window.js"),
        );
        check(
            handle,
            "message window: the page shows the message in its frame",
            "index.html?window=message&email=11",
            "",
            include_str!("shell_ui/message-window.js"),
        );

        check(
            handle,
            "send later: a preset schedules the send from the composer window",
            "index.html?window=composer&draft=100",
            "window.__nomailerStubOverrides = { delayedSendLimit: 2592000 };",
            include_str!("shell_ui/send-later.js"),
        );
        check(
            handle,
            "undo send: Send holds the message for the chosen delay",
            "index.html?window=composer&draft=100",
            "localStorage.setItem('undoSendSeconds', '10');",
            include_str!("shell_ui/undo-send.js"),
        );
        check(
            handle,
            "scheduled: a held send is listed and Cancel send takes it back",
            "index.html",
            "window.__nomailerStubOverrides = { listOutbox: [{ draftId: 7, subject: 'Contract', to: [{ name: null, email: 'avery@example.test' }], sending: true, failed: false, attempts: 0, error: null, errorKind: null, sendAt: Math.floor(Date.now() / 1000) + 7200, held: true, cancelling: false }], unscheduleDraft: 'queued' };",
            include_str!("shell_ui/scheduled.js"),
        );
        check(
            handle,
            "share dialog: a person from the directory is added, a share changed and removed",
            "index.html",
            include_str!("shell_ui/share.init.js"),
            include_str!("shell_ui/share.js"),
        );
        check(
            handle,
            "POP folders: New subfolder creates and selects a folder; Delete folder names the rule (p6-03)",
            "index.html",
            include_str!("shell_ui/pop-folders.init.js"),
            include_str!("shell_ui/pop-folders.js"),
        );
        check(
            handle,
            "help tip: the [?] bubble opens in the top layer, inside the window, above the dialog",
            "index.html",
            include_str!("shell_ui/pop-folders.init.js"),
            include_str!("shell_ui/helptip.js"),
        );
        check(
            handle,
            "read receipt: the bar sends or declines and goes away",
            "index.html",
            "window.__nomailerStubOverrides = { receiptState: { state: 'ask', to: ['sam@example.test'], elsewhere: false } };",
            include_str!("shell_ui/receipts.js"),
        );
        check(
            handle,
            "categories: a category from the menu shows as a coloured dot and a chip",
            "index.html",
            "",
            include_str!("shell_ui/categories.js"),
        );
        check(
            handle,
            "directory: the Contacts view is read-only, leaves rooms out and searches",
            "index.html",
            include_str!("shell_ui/directory.init.js"),
            include_str!("shell_ui/directory.js"),
        );
        check(
            handle,
            "add room: picker, chip, scheduling row, booked as a location",
            "index.html",
            include_str!("shell_ui/directory.init.js"),
            include_str!("shell_ui/room.js"),
        );
        check(
            handle,
            "attachment preview: text, picture, and a PDF drawn by PDF.js in its worker",
            "index.html",
            include_str!("shell_ui/preview.init.js"),
            include_str!("shell_ui/preview.js"),
        );
        check(
            handle,
            "rail: twenty account icons scroll between Mail and the pinned Calendar, Contacts and Settings; an icon filters the pane",
            "index.html",
            include_str!("shell_ui/rail.init.js"),
            include_str!("shell_ui/rail.js"),
        );
        calendar_choice(handle, "");
        check(
            handle,
            "side panes: the info strip spans the Calendar and Contacts panes alike and its popover is never covered (ux-122)",
            "index.html",
            include_str!("shell_ui/pane-info.init.js"),
            include_str!("shell_ui/pane-info.js"),
        );
        check(
            handle,
            "command bar: New message is 40 px high in the Ribbon; a narrow window has no scroll and More holds the hidden commands (ux-67)",
            "index.html",
            "",
            include_str!("shell_ui/command-bar.js"),
        );
        check(
            handle,
            "accounts: dragging a rail icon and a folder pane header reorders them, with no file-drop overlay (pointer events, ux-51)",
            "index.html",
            include_str!("shell_ui/account-drag.init.js"),
            include_str!("shell_ui/account-drag.js"),
        );
        check(
            handle,
            "accounts: dragging the handle in Settings reorders the accounts, with no file-drop overlay (ux-51)",
            "index.html?window=settings&page=accounts",
            include_str!("shell_ui/account-drag.init.js"),
            include_str!("shell_ui/account-drag.js"),
        );
        check(
            handle,
            "folder tree: the arrow opens and closes a folder with subfolders, the name selects, Right and Left walk the tree (ux-69)",
            "index.html",
            include_str!("shell_ui/folder-tree.init.js"),
            include_str!("shell_ui/folder-tree.js"),
        );
        check(
            handle,
            "account details: a failed Test is a red block pinned above the footer and outlines Password (ux-72)",
            "index.html?window=settings&page=accounts",
            include_str!("shell_ui/account-server.init.js"),
            include_str!("shell_ui/account-server.js"),
        );
        check(
            handle,
            "account details: a sign-in error opens on Server with Password first and the error pinned (ux-72)",
            "index.html?window=settings#password-2",
            include_str!("shell_ui/account-server.init.js"),
            include_str!("shell_ui/account-server-signin.js"),
        );
        calendar_grid(handle);
        images_policy();
        remote_images(handle);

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
        record(
            "the check app never became active and showed no window",
            if !active && visible == 0 {
                Ok(())
            } else {
                Err(format!("active {active}, visible windows {visible}"))
            },
        );
        let _ = handle.webview_windows();
    }

    /// Links of a plain-text message (cards ux-140 and ux-141), as the UI
    /// shows them in this webview: a click reaches the shell's command.
    fn text_links(handle: &AppHandle) {
        let raw = b"From: a@example.test\r\nContent-Type: text/plain\r\n\r\n\
            See https://docs.example.test/plan or write to ann@example.test.\r\n";
        let options = nomailer_core::message::RenderOptions {
            text_links: true,
            ..Default::default()
        };
        let rendered = nomailer_core::message::render_as(raw, options);
        let segments: Vec<Value> = rendered
            .text_segments
            .iter()
            .flatten()
            .map(|s| json!({ "text": s.text, "href": s.href }))
            .collect();
        let mut message = loaded(raw, false, "ask");
        message["textSegments"] = json!(segments);
        let name =
            "plain text: a click on a web address reaches the shell, which opens it (ux-140)";
        outside::OPENED.lock().unwrap().clear();
        let ran = check(
            handle,
            name,
            "index.html",
            &format!(
                "window.__nomailerStubOverrides = {{ loadMessage: () => ({message}), \
                 followFrameLink: (url) => window.__TAURI_INTERNALS__.invoke('follow_frame_link', {{ url }}) }};"
            ),
            include_str!("shell_ui/text-links.js"),
        );
        let opened = std::mem::take(&mut *outside::OPENED.lock().unwrap());
        // The windows of these checks are not labelled as windows that show
        // mail, so the email address goes outside too; `shell.rs` checks the
        // event a mail window gets.
        record(
            "plain text: the shell got both addresses of the message",
            if ran.is_some()
                && opened == ["https://docs.example.test/plan", "mailto:ann@example.test"]
            {
                Ok(())
            } else {
                Err(format!("opened {opened:?}"))
            },
        );
    }

    /// Show images (ux-11, D48): a message frame is a `srcdoc` document,
    /// so both the app's policy and the message's own apply to it, and an
    /// https image loads only when both allow it. No https host is
    /// reachable from this test, and WebKit reports no policy violation for
    /// such frames, so the effective policy is checked instead of a load.
    fn images_policy() {
        let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let words = |s: &str| -> Vec<String> { s.split_whitespace().map(str::to_owned).collect() };
        let sources = |policy: &str| -> Vec<String> {
            policy
                .split(';')
                .map(str::trim)
                .find_map(|d| d.strip_prefix("img-src"))
                .map(words)
                .unwrap_or_default()
        };
        let app = words(
            conf["app"]["security"]["csp"]["img-src"]
                .as_str()
                .unwrap_or_default(),
        );
        let shown = sources(nomailer_core::message::MESSAGE_CSP_IMAGES);
        let blocked = sources(nomailer_core::message::MESSAGE_CSP);
        let has = |list: &[String], s: &str| list.iter().any(|x| x == s);
        let mut problems = Vec::new();
        if !(has(&app, "https:") && has(&shown, "https:")) {
            problems.push(format!(
                "https images after Show images: app {app:?}, message {shown:?}"
            ));
        }
        if has(&blocked, "https:") {
            problems.push(format!(
                "the blocking message policy allows https: {blocked:?}"
            ));
        }
        for list in [&app, &shown, &blocked] {
            if has(list, "http:") || has(list, "*") {
                problems.push(format!("a policy allows http: or *: {list:?}"));
            }
        }
        record(
            "show images: the effective policy lets https images through only after Show images",
            if problems.is_empty() {
                Ok(())
            } else {
                Err(problems.join("; "))
            },
        );
    }

    /// Remote images (card ux-45, D52): the notice and Show images in the
    /// real WKWebView. The image source is `http://httpbin.org/image/png`,
    /// a public test service, which the core upgrades to https; the other
    /// image's host is under `.invalid`, which never resolves. The load
    /// over the network is required only with `NOMAILER_SHELL_UI_NETWORK=1`.
    fn remote_images(handle: &AppHandle) {
        let html = "<p>Remote pictures</p>\
            <img src=\"http://httpbin.org/image/png\" alt=\"Net\">\
            <img src=\"https://images.example.invalid/x.png\" alt=\"Gone\">";
        let raw = format!(
            "From: News <news@example.test>\r\nTo: pilot@example.test\r\n\
             Subject: Pictures\r\nDate: Tue, 14 Nov 2023 12:00:00 +0000\r\n\
             Message-ID: <pictures-1@example.test>\r\nMIME-Version: 1.0\r\n\
             Content-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n"
        );
        let with = |images: bool| {
            let mut v = loaded(raw.as_bytes(), images, "ask");
            v["images"] = json!(if images { "allowed" } else { "blocked" });
            v["trust"] = json!(true);
            v["trustDomain"] = json!("example.test");
            v
        };
        let (blocked, shown) = (with(false), with(true));
        let network = std::env::var("NOMAILER_SHELL_UI_NETWORK").is_ok_and(|v| v == "1");
        let name = "remote images: the notice's choices, Show images, an upgraded https image, the muted line";
        let window = open(
            handle,
            "index.html",
            &format!(
                "window.__nomailerStubOverrides = {{ loadMessage: (id, images) => images ? {shown} : {blocked} }};"
            ),
        );
        let ready = wait_for(
            &window,
            "document.readyState === 'complete' && !!window.__nomailerStub && !!document.querySelector('#app *, body > div *')",
            Duration::from_secs(15),
        );
        let outcome = if ready {
            scenario(
                &window,
                include_str!("shell_ui/remote-images.js"),
                Duration::from_secs(60),
            )
        } else {
            Err("the UI did not start".into())
        };
        let _ = window.close();
        let result = outcome.and_then(|v| {
            println!("        {v}");
            let mut problems = Vec::new();
            let want = [
                "Show images",
                "Always from news@example.test",
                "Always from @example.test",
                "Privacy settings…",
            ];
            if v["choices"] != json!(want) {
                problems.push(format!("choices {}", v["choices"]));
            }
            if v["netSrc"] != json!("https://httpbin.org/image/png") {
                problems.push(format!("source {}", v["netSrc"]));
            }
            if v["referrerMeta"] != json!(true) {
                problems.push("no no-referrer policy in the document".into());
            }
            if v["loadedWithImages"] != json!(true) {
                problems.push("loadMessage was not asked for images".into());
            }
            if v["goneWidth"] != json!(0)
                || v["partial"].is_null()
                || v["partialButtons"] != json!(0)
            {
                problems.push(format!(
                    "failed image: width {}, line {}, buttons {}",
                    v["goneWidth"], v["partial"], v["partialButtons"]
                ));
            }
            let arrived = v["netWidth"].as_u64().unwrap_or(0) > 0;
            if network && !arrived {
                problems.push("the https image did not load (NOMAILER_SHELL_UI_NETWORK=1)".into());
            }
            if !network {
                println!(
                    "        https image {} (not required; set NOMAILER_SHELL_UI_NETWORK=1)",
                    if arrived { "loaded" } else { "not loaded" }
                );
            }
            if problems.is_empty() {
                Ok(())
            } else {
                Err(problems.join("; "))
            }
        });
        record(name, result);
    }

    /// The time grid through a drag on empty time and Escape (card ux-115):
    /// the day columns stay where they were and under their headers, the
    /// grid gets no sideways overflow, and the snapshot WebKit paints keeps
    /// every column line and, after Escape, the same pixels as before the
    /// drag. `NOMAILER_SHELL_UI_SNAPSHOTS=<dir>` keeps the snapshots.
    fn calendar_grid(handle: &AppHandle) {
        let name = "calendar: a drag on empty time, a selected slot with its menu, and Escape keep the time grid's lines and layout (ux-115, ux-117)";
        let window = open(
            handle,
            "index.html",
            include_str!("shell_ui/calendar-grid.init.js"),
        );
        let result = (|| -> Result<(), String> {
            if !wait_for(
                &window,
                "document.readyState === 'complete' && !!window.__nomailerStub && !!document.querySelector('#app *, body > div *')",
                Duration::from_secs(15),
            ) {
                return Err("the UI did not start".into());
            }
            scenario(
                &window,
                include_str!("shell_ui/calendar-grid.js"),
                Duration::from_secs(10),
            )?;
            let keep = std::env::var_os("NOMAILER_SHELL_UI_SNAPSHOTS").map(PathBuf::from);
            let mut problems = Vec::new();
            let mut base: Option<(Value, Picture)> = None;
            for step in [
                "open",
                "drag",
                "release",
                "escapeQuick",
                "escapeDrag",
                "allDay",
                "select",
                "move",
            ] {
                let seen = scenario(
                    &window,
                    &format!("return await window.__phase.{step}();"),
                    Duration::from_secs(30),
                )
                .map_err(|e| format!("{step}: {e}"))?;
                // The first snapshots of a new hidden window can come back blank.
                let mut picture = snapshot(&window).map_err(|e| format!("{step}: {e}"))?;
                for _ in 0..20 {
                    if !picture.blank() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(250));
                    picture = snapshot(&window).map_err(|e| format!("{step}: {e}"))?;
                }
                if let Some(dir) = &keep {
                    let _ =
                        std::fs::write(dir.join(format!("calendar-grid-{step}.png")), &picture.png);
                }
                let px = |v: &Value| v.as_f64().unwrap_or(0.0);
                let dpr = px(&seen["dpr"]);
                let device = |v: f64| (v * dpr).round() as usize;
                if seen["allDay"] != Value::Bool(true) {
                    problems.push(format!(
                        "{step}: the all-day row is not over the day columns"
                    ));
                }
                if seen["heads"] != seen["columns"] {
                    problems.push(format!(
                        "{step}: columns {} under headers {}",
                        seen["columns"], seen["heads"]
                    ));
                }
                // Up to a pixel of rounding at the last column.
                if px(&seen["overflowX"]) > 1.0 {
                    problems.push(format!(
                        "{step}: the grid overflows sideways by {} px",
                        seen["overflowX"]
                    ));
                }
                // Every column line at 09:30, where nothing of the gesture is drawn.
                let row = device(px(&seen["rows"][0]));
                let missing: Vec<usize> = seen["columns"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .enumerate()
                    .filter(|(_, left)| {
                        let x = device(px(left));
                        x + 8 >= picture.width || picture.pixel(x, row) == picture.pixel(x + 8, row)
                    })
                    .map(|(i, _)| i)
                    .collect();
                if !missing.is_empty() {
                    problems.push(format!(
                        "{step}: no line at the left of columns {missing:?}"
                    ));
                }
                match &base {
                    None => base = Some((seen.clone(), picture)),
                    Some((before, first)) => {
                        if seen["columns"] != before["columns"] {
                            problems.push(format!(
                                "{step}: columns at {} (were {})",
                                seen["columns"], before["columns"]
                            ));
                        }
                        let escaped = step != "drag" && step != "release";
                        if escaped && px(&seen["leftovers"]) > 0.0 {
                            problems.push(format!(
                                "{step}: {} parts of the gesture left",
                                seen["leftovers"]
                            ));
                        }
                        if step == "escapeDrag"
                            && (seen["capturedAfterEscape"] != Value::Bool(false)
                                || px(&seen["leftoversAfterEscape"]) > 0.0)
                        {
                            problems.push(format!(
                                "{step}: after Escape the pointer is {}captured and {} parts are left",
                                if seen["capturedAfterEscape"] == Value::Bool(false) { "not " } else { "" },
                                seen["leftoversAfterEscape"]
                            ));
                        }
                        // The same pixels across the grid as before the drag: at 09:30
                        // always, and after Escape also where the block was. Rows near
                        // the current-time line are left out, since it moves.
                        let rows = if escaped { 3 } else { 1 };
                        for i in 0..rows {
                            let y = px(&seen["rows"][i]);
                            if seen["nowAt"]
                                .as_f64()
                                .is_some_and(|now| (now - y).abs() < 6.0)
                            {
                                continue;
                            }
                            let r = device(y);
                            let (from, to) = (
                                device(px(&seen["left"])),
                                device(px(&seen["right"])).min(picture.width),
                            );
                            if let Some(x) =
                                (from..to).find(|&x| picture.pixel(x, r) != first.pixel(x, r))
                            {
                                problems.push(format!("{step}: the row at {y:.0} px differs from before the drag from x {x}"));
                            }
                        }
                    }
                }
            }
            if problems.is_empty() {
                Ok(())
            } else {
                Err(problems.join("; "))
            }
        })();
        let errors = eval(&window, "qa.errors");
        let _ = window.destroy();
        std::thread::sleep(Duration::from_millis(500));
        let result = result.and_then(|()| match errors.as_array() {
            Some(list) if !list.is_empty() => Err(format!("page errors {errors}")),
            _ => Ok(()),
        });
        record(name, result);
    }

    /// A picture of the window's page as WebKit paints it (`takeSnapshot`
    /// of the hidden WKWebView), as rows of RGBA pixels.
    struct Picture {
        width: usize,
        rgba: Vec<u8>,
        png: Vec<u8>,
    }

    impl Picture {
        fn blank(&self) -> bool {
            self.rgba.chunks(4).all(|p| p == &self.rgba[..4])
        }

        fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
            let i = (y * self.width + x) * 4;
            [
                self.rgba[i],
                self.rgba[i + 1],
                self.rgba[i + 2],
                self.rgba[i + 3],
            ]
        }
    }

    fn snapshot(window: &WebviewWindow) -> Result<Picture, String> {
        let (tx, rx) = mpsc::channel::<Result<Picture, String>>();
        window
            .with_webview(move |webview| {
                let view = webview.inner().cast::<AnyObject>();
                let tx = tx.clone();
                let done = block2::RcBlock::new(move |image: *mut AnyObject, _error: *mut AnyObject| {
                    let _ = tx.send(picture(image));
                });
                // SAFETY: `view` is the window's WKWebView, alive while the
                // window is; called on the main thread by `with_webview`.
                unsafe {
                    let none: *mut AnyObject = std::ptr::null_mut();
                    let _: () = msg_send![&*view, takeSnapshotWithConfiguration: none, completionHandler: &*done];
                }
            })
            .map_err(|e| e.to_string())?;
        rx.recv_timeout(Duration::from_secs(10))
            .map_err(|_| "no snapshot".to_string())?
    }

    /// The pixels of an `NSImage`, drawn into an RGBA bitmap at its own pixel size.
    fn picture(image: *mut AnyObject) -> Result<Picture, String> {
        if image.is_null() {
            return Err("the snapshot failed".into());
        }
        // SAFETY: public AppKit API on the main thread (the snapshot's completion handler).
        unsafe {
            let tiff: *mut AnyObject = msg_send![&*image, TIFFRepresentation];
            let rep: *mut AnyObject = msg_send![class!(NSBitmapImageRep), imageRepWithData: tiff];
            if rep.is_null() {
                return Err("no bitmap".into());
            }
            let width: isize = msg_send![&*rep, pixelsWide];
            let height: isize = msg_send![&*rep, pixelsHigh];
            let bpr: isize = msg_send![&*rep, bytesPerRow];
            let spp: isize = msg_send![&*rep, samplesPerPixel];
            let bps: isize = msg_send![&*rep, bitsPerSample];
            let data: *const u8 = msg_send![&*rep, bitmapData];
            if bps != 8 || !(3..=4).contains(&spp) || data.is_null() {
                return Err(format!("bitmap format {bps} bits, {spp} samples"));
            }
            let (w, h) = (width as usize, height as usize);
            let mut rgba = Vec::with_capacity(w * h * 4);
            for y in 0..h {
                let row = std::slice::from_raw_parts(data.add(y * bpr as usize), w * spp as usize);
                for px in row.chunks(spp as usize) {
                    rgba.extend_from_slice(&[
                        px[0],
                        px[1],
                        px[2],
                        if spp == 4 { px[3] } else { 255 },
                    ]);
                }
            }
            let props: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
            let png: *mut AnyObject =
                msg_send![&*rep, representationUsingType: 4usize, properties: props];
            let len: usize = msg_send![&*png, length];
            let bytes: *const u8 = msg_send![&*png, bytes];
            let png = std::slice::from_raw_parts(bytes, len).to_vec();
            Ok(Picture {
                width: w,
                rgba,
                png,
            })
        }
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
}
