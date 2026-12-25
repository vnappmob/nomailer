//! Link checks in a real WebView2 window (cards ux-102 and sec-06;
//! architecture document, "Test automation").
//!
//! The UI built with the stub bridge (`npm --prefix ui run build:e2e`) runs
//! with the app's own security settings and the shell's navigation plugin.
//! A message rendered by the core is opened in the reading pane and its
//! links are clicked with real input, sent to the webview through the
//! DevTools protocol (nothing is sent to the screen). Addresses the shell
//! would hand to the system are recorded instead: the shell's `outside`
//! module is replaced here, so no browser ever starts.
//!
//! Windows only; elsewhere it prints that it was skipped. It shows a window,
//! so it is meant for a CI runner.

// WebView2's COM interfaces are `unsafe` in the bindings; each use says why
// it is sound. Checks fail by panicking, as tests do.
#![allow(unsafe_code, clippy::unwrap_used, clippy::expect_used)]

#[cfg(target_os = "windows")]
#[allow(dead_code)]
mod logging {
    pub fn info(_: &str, message: &str) {
        println!("  log   {message}");
    }
    pub fn warn(_: &str, message: &str) {
        println!("  warn  {message}");
    }
}
#[cfg(target_os = "windows")]
mod outside {
    use std::sync::Mutex;

    /// The addresses the shell asked the system to open.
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
#[cfg(target_os = "windows")]
#[allow(dead_code, unused_imports)]
#[path = "../src/native.rs"]
mod native;
#[cfg(target_os = "windows")]
#[allow(dead_code, unused_imports)]
#[path = "../src/outside.rs"]
mod real_outside;

#[cfg(not(target_os = "windows"))]
fn main() {
    println!("WebView2 link checks: skipped (Windows only)");
}

#[cfg(target_os = "windows")]
fn main() {
    win::main();
}

#[cfg(target_os = "windows")]
mod win {
    use std::borrow::Cow;
    use std::path::{Path, PathBuf};
    use std::sync::mpsc;
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    use serde_json::{Value, json};
    use tauri::utils::assets::{AssetKey, AssetsIter, CspHash};
    use tauri::{
        AppHandle, Listener, Manager, WebviewUrl, WebviewWindow, WebviewWindowBuilder, Wry,
    };
    use webview2_com::CallDevToolsProtocolMethodCompletedHandler;
    use windows::core::HSTRING;

    use crate::{native, outside, real_outside};

    static FAILED: Mutex<Vec<String>> = Mutex::new(Vec::new());

    fn verify(name: &str, ok: bool, detail: impl FnOnce() -> String) {
        if ok {
            println!("  ok    {name}");
        } else {
            let detail = detail();
            println!("  FAIL  {name}: {detail}");
            FAILED.lock().unwrap().push(name.to_owned());
        }
    }

    // ---- the app ----------------------------------------------------------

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

    /// Set by the workflow on its throwaway runner, where the browser may be
    /// started and ended (card sec-06).
    const LAUNCH: &str = "NOMAILER_URL_PROBE";

    /// The command lines of the running Edge browser processes. WebView2's
    /// own processes have another name.
    fn browser_command_lines() -> String {
        let script = "Get-CimInstance Win32_Process -Filter \"Name='msedge.exe'\" | \
                      Where-Object { $_.CommandLine -notmatch '--type=' } | \
                      ForEach-Object { $_.CommandLine }";
        std::process::Command::new("powershell")
            .args(["-NoProfile", "-Command", script])
            .output()
            .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
            .unwrap_or_default()
    }

    fn end_browser() {
        let _ = std::process::Command::new("taskkill")
            .args(["/F", "/IM", "msedge.exe"])
            .output();
        std::thread::sleep(Duration::from_secs(1));
    }

    /// The real launcher hands the default browser the address as written,
    /// whatever it holds.
    fn system_launcher() {
        if std::env::var_os(LAUNCH).is_none() {
            println!("  info  system launcher: skipped ({LAUNCH} is not set)");
            return;
        }
        let mut cases: Vec<(String, String)> = [
            "https://example.test/a,b",
            "https://example.test/?a=1&b=2",
            "https://example.test/#,/root,C:\\Windows",
            "https://example.test/?x=\" --flag \"y",
        ]
        .into_iter()
        .map(|a| (a.to_owned(), a.to_owned()))
        .collect();
        // Around and past the 2,083 characters some Windows interfaces allow.
        const LONG: &str = "https://example.test/?q=";
        for length in [2000, 2100, 4000, 8000] {
            cases.push((
                format!("{length} characters"),
                format!("{LONG}{}end", "a".repeat(length - LONG.len() - 3)),
            ));
        }
        for (name, address) in &cases {
            end_browser();
            let expected = real_outside::windows_address(address).unwrap();
            let launched = real_outside::launch(address);
            let until = Instant::now() + Duration::from_secs(15);
            let mut seen = String::new();
            while !seen.contains(&expected) && Instant::now() < until {
                std::thread::sleep(Duration::from_millis(500));
                // PowerShell breaks long lines when its output is captured.
                seen = browser_command_lines().replace(['\r', '\n'], "");
            }
            verify(
                &format!("system launcher: {name}"),
                launched.is_ok() && seen.contains(&expected),
                || {
                    let start: String = seen.chars().take(200).collect();
                    format!(
                        "{launched:?}; {} characters sent, the browser's command line has {}: {start:?}",
                        expected.len(),
                        seen.len()
                    )
                },
            );
        }
        end_browser();
    }

    pub fn main() {
        let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/dist-e2e");
        // Unlike the macOS checks, a missing build fails: a run that checked
        // nothing must not look like a pass on the runner.
        if !dist.join("index.html").is_file() {
            println!("WebView2 link checks: ui/dist-e2e is missing");
            std::process::exit(i32::from(std::env::var_os("CI").is_some()));
        }
        let started = Instant::now();
        let data = std::env::temp_dir().join(format!("nomailer-shell-win-{}", std::process::id()));
        std::fs::create_dir_all(&data).unwrap();
        // SAFETY: called at the start of `main`, before any other thread exists.
        unsafe { std::env::set_var("NOMAILER_DATA_DIR", &data) };

        let conf: Value = serde_json::from_str(include_str!("../tauri.conf.json")).unwrap();
        let security = &conf["app"]["security"];
        let mut context = tauri::test::mock_context::<Wry, _>(Dist(dist));
        context.config_mut().app.security.csp =
            Some(serde_json::from_value(security["csp"].clone()).unwrap());
        context.config_mut().app.security.freeze_prototype =
            security["freezePrototype"].as_bool().unwrap_or(false);
        let app = tauri::Builder::<Wry>::default()
            .plugin(native::plugin())
            .invoke_handler(tauri::generate_handler![native::follow_frame_link])
            .setup(move |app| {
                let handle = app.handle().clone();
                let data = data.clone();
                std::thread::spawn(move || {
                    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        run(&handle, &data);
                    }));
                    verify("the checks ran to the end", outcome.is_ok(), || {
                        "a check panicked".into()
                    });
                    let failed = FAILED.lock().unwrap().len();
                    println!(
                        "\nWebView2 link checks: {failed} failed, {:.1}s",
                        started.elapsed().as_secs_f64()
                    );
                    let _ = std::fs::remove_dir_all(&data);
                    std::process::exit(i32::from(failed > 0));
                });
                Ok(())
            })
            .build(context)
            .expect("the check app starts");
        app.run(|_, _| {});
    }

    // ---- the webview ------------------------------------------------------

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

    /// Calls a DevTools protocol method of the webview and waits for it.
    fn devtools(window: &WebviewWindow, method: &str, params: &Value) {
        let (tx, rx) = mpsc::channel();
        let method = method.to_owned();
        let params = params.to_string();
        window
            .with_webview(move |platform| {
                let handler = CallDevToolsProtocolMethodCompletedHandler::create(Box::new(
                    move |result, _| {
                        let _ = tx.send(result.is_ok());
                        Ok(())
                    },
                ));
                // SAFETY: the controller is the live one of this webview and
                // `with_webview` runs on the thread that owns it.
                unsafe {
                    let webview = platform.controller().CoreWebView2().unwrap();
                    webview
                        .CallDevToolsProtocolMethod(
                            &HSTRING::from(method),
                            &HSTRING::from(params),
                            &handler,
                        )
                        .unwrap();
                }
            })
            .unwrap();
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)),
            Ok(true),
            "a DevTools call failed"
        );
    }

    /// Modifier bits of `Input.dispatchMouseEvent`.
    const CTRL: u8 = 2;
    const SHIFT: u8 = 8;

    #[derive(Clone, Copy)]
    struct Gesture {
        name: &'static str,
        button: &'static str,
        buttons: u8,
        modifiers: u8,
    }

    const CLICK: Gesture = Gesture {
        name: "click",
        button: "left",
        buttons: 1,
        modifiers: 0,
    };
    const MIDDLE: Gesture = Gesture {
        name: "middle click",
        button: "middle",
        buttons: 4,
        modifiers: 0,
    };
    const CTRL_CLICK: Gesture = Gesture {
        name: "Ctrl+click",
        button: "left",
        buttons: 1,
        modifiers: CTRL,
    };
    const SHIFT_CLICK: Gesture = Gesture {
        name: "Shift+click",
        button: "left",
        buttons: 1,
        modifiers: SHIFT,
    };

    fn mouse(window: &WebviewWindow, at: (f64, f64), gesture: Gesture) {
        for (kind, buttons) in [
            ("mouseMoved", 0),
            ("mousePressed", gesture.buttons),
            ("mouseReleased", 0),
        ] {
            let button = if kind == "mouseMoved" {
                "none"
            } else {
                gesture.button
            };
            devtools(
                window,
                "Input.dispatchMouseEvent",
                &json!({
                    "type": kind,
                    "x": at.0,
                    "y": at.1,
                    "button": button,
                    "buttons": buttons,
                    "clickCount": i32::from(kind != "mouseMoved"),
                    "modifiers": gesture.modifiers,
                }),
            );
        }
    }

    // ---- the message ------------------------------------------------------

    /// Hosts of `.test` and `example.*` only: nothing here is ever fetched.
    const BODY: &str = "<p>Synthetic message</p>\
        <p><a href=\"https://example.test/plain\">plain link</a></p>\
        <p><a href=\"https://other.example.test/x\">www.example.com</a></p>\
        <p><a href=\"mailto:someone@example.test?subject=Hi&amp;attach=C%3A%5Csecret\">mail link</a></p>\
        <p><a href=\"https://example.test/blank\" target=\"_blank\">blank target</a></p>\
        <p><a href=\"file:///C:/Windows/win.ini\">file link</a></p>\
        <p><a href=\"javascript:alert(1)\">script link</a></p>\
        <p><a href=\"ms-settings:display\">custom scheme</a></p>\
        <p><a href=\"index.html?from=mail\">relative link</a></p>\
        <p><a href=\"#marker\">anchor link</a></p>\
        <meta http-equiv=\"refresh\" content=\"0;url=https://example.test/refresh\">";

    /// A message whose picture never answers, so that no `load` is fired.
    const SLOW_BODY: &str = "<p><a href=\"https://example.test/slow\">slow link</a></p>\
        <p>Synthetic message</p>\
        <img src=\"https://pictures.example.test/slow.png\">";

    /// Opens the next message and follows its link as soon as the document is
    /// there, from inside the page: no pointer enters the frame.
    const EARLY_CLICK: &str = r#"(() => {
        window.__qaSlow = true;
        window.__qaEarly = undefined;
        const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
        (async () => {
            document.querySelectorAll('button.row')[1].click();
            const until = Date.now() + 15000;
            while (Date.now() < until) {
                const doc = document.querySelector('article.reader iframe.body')?.contentDocument;
                const link = [...(doc?.querySelectorAll('a') ?? [])].find((a) => a.textContent === 'slow link');
                if (link) {
                    // A few frames, far less than any person takes to click.
                    await sleep(40);
                    window.__qaEarly = doc.readyState;
                    link.click();
                    return;
                }
                await sleep(1);
            }
            window.__qaEarly = 'no document';
        })();
        return true;
    })()"#;

    fn loaded(body: &str, images: bool) -> Value {
        let raw = format!(
            "From: News <news@example.test>\r\nTo: pilot@example.test\r\n\
             Subject: Links\r\nDate: Tue, 14 Nov 2023 12:00:00 +0000\r\n\
             Message-ID: <links-1@example.test>\r\nMIME-Version: 1.0\r\n\
             Content-Type: text/html; charset=utf-8\r\n\r\n<html><body>{body}</body></html>\r\n"
        );
        let m = nomailer_core::message::render_with(raw.as_bytes(), images);
        json!({
            "subject": m.subject,
            "from": [{ "name": "News", "email": "news@example.test" }],
            "to": [{ "name": null, "email": "pilot@example.test" }],
            "cc": [],
            "date": m.date,
            "text": m.text,
            "html": m.html,
            "links": m.links.iter().map(|l| json!({ "href": l.href, "url": l.url })).collect::<Vec<_>>(),
            "blockedRemote": m.blocked_remote,
            "trackersBlocked": 0,
            "trackerHosts": [],
            "trackerHostTotal": 0,
            "remotePolicy": "block",
            "attachments": [],
        })
    }

    /// The same frame with links the core would never let through, to check
    /// the shell's own layer: the sandbox is the reading pane's.
    const RAW_FRAME: &str = r#"(() => {
        document.getElementById('qa-raw')?.remove();
        const f = document.createElement('iframe');
        f.id = 'qa-raw';
        f.setAttribute('sandbox', 'allow-same-origin');
        f.setAttribute('referrerpolicy', 'no-referrer');
        f.style.cssText = 'position:fixed;left:0;top:0;width:500px;height:500px;border:0;z-index:99999;background:white';
        const link = (text, href, extra) => `<a href="${href}" ${extra || ''} style="display:block;height:30px;font:16px sans-serif">${text}</a>`;
        f.srcdoc = '<body style="margin:0"><p style="margin:0;height:20px">Synthetic message</p>' +
            link('plain link', 'https://example.test/raw') +
            link('blank target', 'https://example.test/raw-blank', 'target="_blank"') +
            link('top target', 'https://example.test/raw-top', 'target="_top"') +
            link('file link', 'file:///C:/Windows/win.ini') +
            link('script link', 'javascript:alert(1)') +
            link('data link', 'data:text/html,<p>x</p>') +
            link('custom scheme', 'ms-settings:display') +
            link('app page', 'http://tauri.localhost/index.html?from=mail') +
            '</body>';
        document.body.appendChild(f);
        return true;
    })()"#;

    /// A frame that redirects itself without script.
    const REFRESH_FRAME: &str = r#"(() => {
        document.getElementById('qa-raw')?.remove();
        const f = document.createElement('iframe');
        f.id = 'qa-raw';
        f.setAttribute('sandbox', 'allow-same-origin');
        f.srcdoc = '<head><meta http-equiv="refresh" content="0;url=https://example.test/raw-refresh"></head><body><p>Synthetic message</p></body>';
        document.body.appendChild(f);
        return true;
    })()"#;

    // ---- the checks -------------------------------------------------------

    /// What one gesture on a link must lead to.
    #[derive(Debug, PartialEq, Eq)]
    enum Outcome {
        Opens(&'static str),
        Warns,
        /// The window is told to write to this address (card ux-141).
        Writes(&'static str),
        Nothing,
    }

    /// The words of the message and of the frames made here. The core removes
    /// `id` attributes, so the document is recognised by its text.
    const WORDS: &str = "Synthetic message";

    fn holds_document(frame: &str) -> String {
        format!(
            "!!document.querySelector('{frame}')?.contentDocument?.body?.textContent.includes('{WORDS}')"
        )
    }

    struct Check<'a> {
        handle: &'a AppHandle,
        window: WebviewWindow,
        warnings: Arc<Mutex<Vec<String>>>,
        addresses: Arc<Mutex<Vec<String>>>,
    }

    impl Check<'_> {
        /// The centre of the link whose text is `text` in the frame `frame`.
        fn point(&self, frame: &str, text: &str) -> Option<(f64, f64)> {
            let script = format!(
                "(() => {{ const f = document.querySelector('{frame}'); \
                 const a = [...(f?.contentDocument?.querySelectorAll('a') ?? [])].find((a) => a.textContent === '{text}'); \
                 if (!a) return null; a.scrollIntoView({{ block: 'nearest' }}); \
                 const o = f.getBoundingClientRect(), r = a.getBoundingClientRect(); \
                 return [o.left + r.left + Math.min(20, r.width / 2), o.top + r.top + r.height / 2]; }})()"
            );
            let v = eval(&self.window, &script);
            Some((v[0].as_f64()?, v[1].as_f64()?))
        }

        /// Whether the frame still holds its own document.
        fn intact(&self, frame: &str) -> bool {
            eval(&self.window, &holds_document(frame)) == Value::Bool(true)
        }

        fn after(&self, name: &str, frame: &str, expected: &Outcome) {
            // Nothing has no event to wait for: give the webview time to act.
            std::thread::sleep(Duration::from_millis(1500));
            let opened: Vec<String> = outside::OPENED.lock().unwrap().drain(..).collect();
            let warned: Vec<String> = self.warnings.lock().unwrap().drain(..).collect();
            let written: Vec<String> = self.addresses.lock().unwrap().drain(..).collect();
            let intact = self.intact(frame);
            let location = eval(&self.window, "location.href");
            let windows = self.handle.webview_windows().len();
            let right = match expected {
                Outcome::Opens(url) => opened == [*url] && warned.is_empty() && written.is_empty(),
                Outcome::Warns => opened.is_empty() && warned.len() == 1 && written.is_empty(),
                Outcome::Writes(address) => {
                    opened.is_empty() && warned.is_empty() && written == [format!("\"{address}\"")]
                }
                Outcome::Nothing => opened.is_empty() && warned.is_empty() && written.is_empty(),
            };
            let stayed = intact
                && windows == 1
                && location.as_str().is_some_and(|l| {
                    l.starts_with("http://tauri.localhost/") && !l.contains("from=mail")
                });
            verify(name, right && stayed, || {
                format!(
                    "expected {expected:?}; opened {opened:?}, warned {warned:?}, written {written:?}, \
                     frame intact {intact}, page {location}, windows {windows}"
                )
            });
        }

        /// Puts a broken message frame back before the next gesture.
        fn restore(&self) {
            if !self.intact("article.reader iframe.body") {
                eval(
                    &self.window,
                    "(() => { const f = document.querySelector('article.reader iframe.body'); f.srcdoc = f.srcdoc; })()",
                );
                std::thread::sleep(Duration::from_millis(500));
                outside::OPENED.lock().unwrap().clear();
                self.warnings.lock().unwrap().clear();
                self.addresses.lock().unwrap().clear();
            }
        }
    }

    fn run(handle: &AppHandle, data: &Path) {
        system_launcher();
        let init = format!(
            "{}\ntry {{ localStorage.setItem('whenFolderOpens', 'none'); }} catch (e) {{}}\n\
             window.__nomailerStubOverrides = {{ loadMessage: () => window.__qaSlow ? ({}) : ({}), \
             followFrameLink: (url) => window.__TAURI_INTERNALS__.invoke('follow_frame_link', {{ url }}) }};",
            include_str!("shell_ui/helpers.js"),
            loaded(SLOW_BODY, true),
            loaded(BODY, false)
        );
        let window =
            WebviewWindowBuilder::new(handle, "main", WebviewUrl::App("index.html".into()))
                .inner_size(1280.0, 800.0)
                .data_directory(data.join("webview"))
                .initialization_script(init)
                .build()
                .unwrap();
        // Step one: the webview starts and can be read.
        let ready = wait_for(
            &window,
            "document.readyState === 'complete' && !!window.__nomailerStub && !!document.querySelector('button.row')",
            Duration::from_secs(60),
        );
        println!(
            "  info  webview: {}",
            eval(
                &window,
                "[location.href, navigator.userAgent, innerWidth, innerHeight, document.visibilityState, devicePixelRatio]"
            )
        );
        verify("the UI starts in WebView2 and can be read", ready, || {
            format!("page errors {}", eval(&window, "window.qa && qa.errors"))
        });
        if !ready {
            return;
        }

        let warnings = Arc::new(Mutex::new(Vec::new()));
        let seen = warnings.clone();
        handle.listen_any(native::MAIL_LINK_EVENT, move |event| {
            seen.lock().unwrap().push(event.payload().to_owned());
        });
        let addresses = Arc::new(Mutex::new(Vec::new()));
        let seen = addresses.clone();
        handle.listen_any(native::MAIL_ADDRESS_EVENT, move |event| {
            seen.lock().unwrap().push(event.payload().to_owned());
        });
        let check = Check {
            handle,
            window,
            warnings,
            addresses,
        };

        // Input reaches the page.
        let row = eval(
            &check.window,
            "(() => { const r = document.querySelector('button.row').getBoundingClientRect(); return [r.x + r.width / 2, r.y + r.height / 2]; })()",
        );
        mouse(
            &check.window,
            (row[0].as_f64().unwrap(), row[1].as_f64().unwrap()),
            CLICK,
        );
        const MESSAGE: &str = "article.reader iframe.body";
        let open = wait_for(
            &check.window,
            &holds_document(MESSAGE),
            Duration::from_secs(15),
        );
        verify(
            "a click sent to the webview opens the message",
            open,
            || "the message frame did not appear".into(),
        );
        if !open {
            return;
        }
        println!(
            "  info  links of the document: {}",
            eval(
                &check.window,
                "[...document.querySelector('article.reader iframe.body').contentDocument.querySelectorAll('a')].map((a) => [a.textContent, a.getAttribute('href'), a.getAttribute('target'), a.getAttribute('rel')])"
            )
        );
        std::thread::sleep(Duration::from_millis(1000));
        check.after(
            "message: showing it opens nothing, its meta refresh included",
            MESSAGE,
            &Outcome::Nothing,
        );

        let message: [(&str, Outcome); 9] = [
            ("plain link", Outcome::Opens("https://example.test/plain")),
            ("www.example.com", Outcome::Warns),
            (
                "mail link",
                Outcome::Writes("mailto:someone@example.test?subject=Hi"),
            ),
            ("blank target", Outcome::Opens("https://example.test/blank")),
            ("file link", Outcome::Nothing),
            ("script link", Outcome::Nothing),
            ("custom scheme", Outcome::Nothing),
            ("relative link", Outcome::Nothing),
            ("anchor link", Outcome::Nothing),
        ];
        for (text, expected) in &message {
            let gestures: &[Gesture] = if matches!(expected, Outcome::Nothing) {
                &[CLICK]
            } else {
                &[CLICK, CTRL_CLICK, SHIFT_CLICK, MIDDLE]
            };
            for &gesture in gestures {
                check.restore();
                let name = format!("message: {}, {}", text, gesture.name);
                let Some(point) = check.point(MESSAGE, text) else {
                    // The core removed the address: nothing to click.
                    verify(&name, matches!(expected, Outcome::Nothing), || {
                        "the link is not in the document".into()
                    });
                    continue;
                };
                mouse(&check.window, point, gesture);
                check.after(&name, MESSAGE, expected);
            }
        }

        // The picture's request is held by DevTools and never answered.
        devtools(
            &check.window,
            "Fetch.enable",
            &json!({ "patterns": [{ "urlPattern": "https://pictures.example.test/*" }] }),
        );
        eval(&check.window, EARLY_CLICK);
        let clicked = wait_for(
            &check.window,
            "window.__qaEarly !== undefined",
            Duration::from_secs(20),
        );
        let state = eval(&check.window, "window.__qaEarly");
        verify(
            "a message still loading a picture: clicked before its load",
            clicked && (state == "loading" || state == "interactive"),
            || format!("the document was {state}"),
        );
        check.after(
            "a message still loading a picture: the link opens once and the message stays",
            MESSAGE,
            &Outcome::Opens("https://example.test/slow"),
        );
        devtools(&check.window, "Fetch.disable", &json!({}));
        eval(&check.window, "window.__qaSlow = false; true");

        // The UI takes no clicks of this frame, so it shows what the shell's
        // own layer does. Whether WebView2 tells the shell before the app's
        // content security policy refuses the navigation is reported, not
        // required; what must hold is that nothing else is ever opened.
        const RAW: &str = "#qa-raw";
        let raw: [(&str, Option<&str>); 8] = [
            ("plain link", Some("https://example.test/raw")),
            // The sandbox has no `allow-popups` or `allow-top-navigation`.
            ("blank target", None),
            ("top target", None),
            ("file link", None),
            ("script link", None),
            ("data link", None),
            ("custom scheme", None),
            ("app page", None),
        ];
        for (text, allowed) in raw {
            eval(&check.window, RAW_FRAME);
            std::thread::sleep(Duration::from_millis(400));
            let name = format!("unsanitized frame: {text} opens nothing else");
            let Some(point) = check.point(RAW, text) else {
                verify(&name, false, || "the link is not in the frame".into());
                continue;
            };
            mouse(&check.window, point, CLICK);
            std::thread::sleep(Duration::from_millis(1500));
            let opened: Vec<String> = outside::OPENED.lock().unwrap().drain(..).collect();
            let warned = check.warnings.lock().unwrap().drain(..).count();
            println!(
                "  info  unsanitized frame, {text}: opened {opened:?}, frame kept its document {}",
                check.intact(RAW)
            );
            verify(
                &name,
                warned == 0 && opened.iter().all(|o| Some(o.as_str()) == allowed),
                || format!("opened {opened:?}, warned {warned}"),
            );
        }
        eval(&check.window, REFRESH_FRAME);
        check.after(
            "unsanitized frame: a meta refresh opens nothing",
            RAW,
            &Outcome::Nothing,
        );
        verify(
            "the checks left one window",
            handle.webview_windows().len() == 1,
            || format!("{}", handle.webview_windows().len()),
        );
    }
}
