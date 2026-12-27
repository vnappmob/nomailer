//! Measuring builds only (`--features office-measure`): opens and closes viewer windows and
//! looks into them without touching the screen.
//!
//! Commands are JSON lines read from the named pipe `NOMAILER_OFFICE_CONTROL`; each answer is a
//! JSON line at the end of the file `NOMAILER_OFFICE_ANSWERS`. The thread sleeps in `read`
//! between commands, so it costs no idle time.

use std::io::{BufRead, BufReader, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::Deserialize;
use serde_json::{Value, json};
use tauri::{AppHandle, Manager, WebviewUrl, WebviewWindowBuilder};

use super::{Offices, open_local};

const PIPE: &str = "NOMAILER_OFFICE_CONTROL";
const ANSWERS: &str = "NOMAILER_OFFICE_ANSWERS";

#[derive(Deserialize)]
#[serde(tag = "do", rename_all = "camelCase")]
enum Command {
    Open {
        path: PathBuf,
    },
    /// A window of the viewer's size with a page of the app and no file: what a window costs.
    Blank {
        page: String,
    },
    Close {
        label: String,
    },
    Eval {
        label: String,
        js: String,
    },
    Snap {
        label: String,
        to: PathBuf,
    },
    Theme {
        dark: bool,
    },
    Hide {
        label: String,
        hidden: bool,
    },
    /// Puts a window in the Dock or takes it out again.
    Minimize {
        label: String,
        minimized: bool,
    },
    Resize {
        label: String,
        size: (f64, f64),
    },
    /// Keeps the main thread for so many milliseconds. `mode`: with a run loop in that mode, as an
    /// open menu, a resize or a modal dialog does on macOS.
    Hold {
        ms: u64,
        mode: Option<String>,
    },
    /// The dialog of a window that its user has open.
    Asking {
        label: String,
        ms: u64,
    },
    /// The windows of files: name, place, size, and how each is seen.
    Windows,
    Pids,
}

pub fn running() -> bool {
    std::env::var_os(PIPE).is_some()
}

fn now() -> f64 {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    since.map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

fn run(app: &AppHandle, command: Command) -> Result<Value, String> {
    let window = |label: &str| {
        app.get_webview_window(label)
            .ok_or_else(|| format!("no window {label}"))
    };
    let told = |e: tauri::Error| e.to_string();
    match command {
        Command::Open { path } => {
            let at = now();
            Ok(json!({ "at": at, "label": open_local(app, path)? }))
        }
        Command::Blank { page } => {
            let at = now();
            let label = format!("{}blank-{at:.0}", super::PREFIX);
            let builder = WebviewWindowBuilder::new(app, &label, WebviewUrl::App(page.into()))
                .inner_size(1080.0, 760.0)
                .focused(false);
            crate::chrome::overlay(builder).build().map_err(told)?;
            Ok(json!({ "at": at, "label": label }))
        }
        Command::Close { label } => {
            window(&label)?.close().map_err(told)?;
            Ok(json!({ "at": now() }))
        }
        Command::Eval { label, js } => {
            let (tell, answer) = mpsc::channel();
            window(&label)?
                .eval_with_callback(js, move |v| {
                    let _ = tell.send(v);
                })
                .map_err(told)?;
            let text = answer.recv_timeout(Duration::from_secs(10));
            let text = text.map_err(|e| e.to_string())?;
            Ok(serde_json::from_str(&text).unwrap_or(Value::String(text)))
        }
        Command::Snap { label, to } => {
            let png = snapshot(&window(&label)?)?;
            std::fs::write(&to, png).map_err(|e| e.to_string())?;
            Ok(json!(to))
        }
        Command::Theme { dark } => {
            app.set_theme(Some(if dark {
                tauri::Theme::Dark
            } else {
                tauri::Theme::Light
            }));
            Ok(Value::Null)
        }
        Command::Hide { label, hidden } => {
            let window = window(&label)?;
            if hidden { window.hide() } else { window.show() }.map_err(told)?;
            Ok(Value::Null)
        }
        Command::Minimize { label, minimized } => {
            let window = window(&label)?;
            if minimized {
                window.minimize()
            } else {
                window.unminimize()
            }
            .map_err(told)?;
            Ok(Value::Null)
        }
        Command::Resize { label, size } => {
            let size = tauri::LogicalSize::new(size.0, size.1);
            window(&label)?.set_size(size).map_err(told)?;
            Ok(Value::Null)
        }
        Command::Hold { ms, mode } => {
            let time = Duration::from_millis(ms);
            app.run_on_main_thread(move || match mode {
                Some(mode) => run_loop(&mode, time),
                None => std::thread::sleep(time),
            })
            .map_err(told)?;
            Ok(Value::Null)
        }
        Command::Asking { label, ms } => {
            let asking = super::Asking::of(&app.state::<Offices>(), &label);
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(ms));
                drop(asking);
            });
            Ok(Value::Null)
        }
        Command::Windows => {
            let mut all = app.webview_windows();
            all.retain(|label, _| label.starts_with(super::PREFIX));
            let seen = all.iter().map(|(label, w)| {
                let place = super::Place::of(w).map_err(told)?;
                Ok(json!({
                    "label": label, "title": w.title().map_err(told)?, "at": place.at,
                    "size": place.size, "focused": place.focused, "visible": place.visible,
                    "minimized": place.minimized,
                }))
            });
            Ok(Value::Array(seen.collect::<Result<_, String>>()?))
        }
        Command::Pids => Ok(json!(app.state::<Offices>().readers())),
    }
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn snapshot(window: &tauri::WebviewWindow) -> Result<Vec<u8>, String> {
    use objc2::msg_send;
    use objc2::runtime::AnyObject;
    let (tell, answer) = mpsc::channel::<Option<Vec<u8>>>();
    window
        .with_webview(move |webview| {
            let view = webview.inner().cast::<AnyObject>();
            let done = block2::RcBlock::new(move |image: *mut AnyObject, _: *mut AnyObject| {
                let _ = tell.send(png_of(image));
            });
            let none: *mut AnyObject = std::ptr::null_mut();
            // SAFETY: `view` is the window's WKWebView, alive while the window is; called on
            // the main thread by `with_webview`.
            unsafe {
                let _: () = msg_send![&*view, takeSnapshotWithConfiguration: none, completionHandler: &*done];
            }
        })
        .map_err(|e| e.to_string())?;
    let png = answer.recv_timeout(Duration::from_secs(10));
    png.ok().flatten().ok_or_else(|| "no snapshot".into())
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn png_of(image: *mut objc2::runtime::AnyObject) -> Option<Vec<u8>> {
    use objc2::runtime::AnyObject;
    use objc2::{class, msg_send};
    if image.is_null() {
        return None;
    }
    // SAFETY: `image` is the `NSImage` WebKit hands over, alive during the call; the objects
    // made from it are autoreleased and used before the pool drains. 4 is PNG.
    unsafe {
        let tiff: *mut AnyObject = msg_send![image, TIFFRepresentation];
        let rep: *mut AnyObject = msg_send![class!(NSBitmapImageRep), imageRepWithData: tiff];
        if rep.is_null() {
            return None;
        }
        let empty: *mut AnyObject = msg_send![class!(NSDictionary), dictionary];
        let data: *mut AnyObject =
            msg_send![rep, representationUsingType: 4usize, properties: empty];
        if data.is_null() {
            return None;
        }
        let bytes: *const std::ffi::c_void = msg_send![data, bytes];
        let length: usize = msg_send![data, length];
        Some(std::slice::from_raw_parts(bytes.cast::<u8>(), length).to_vec())
    }
}

#[cfg(not(target_os = "macos"))]
fn snapshot(_window: &tauri::WebviewWindow) -> Result<Vec<u8>, String> {
    Err("only on macOS".into())
}

pub fn start(app: &AppHandle) {
    let (Some(pipe), Some(answers)) = (std::env::var_os(PIPE), std::env::var_os(ANSWERS)) else {
        return;
    };
    let app = app.clone();
    std::thread::spawn(move || {
        // Opened again when the last writer has gone.
        while let Ok(commands) = std::fs::File::open(&pipe) {
            for line in BufReader::new(commands).lines().map_while(Result::ok) {
                let command = serde_json::from_str::<Command>(&line).map_err(|e| e.to_string());
                let answer = match command.and_then(|c| run(&app, c)) {
                    Ok(value) => json!({ "ok": value }),
                    Err(why) => json!({ "error": why }),
                };
                let to = std::fs::OpenOptions::new()
                    .append(true)
                    .create(true)
                    .open(&answers);
                if let Ok(mut to) = to {
                    let _ = writeln!(to, "{answer}");
                }
            }
        }
    });
}

#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
fn run_loop(mode: &str, time: Duration) {
    use objc2::msg_send;
    use objc2::runtime::{AnyObject, Bool};
    use objc2_foundation::NSString;
    let mode = NSString::from_str(mode);
    let until = std::time::Instant::now() + time;
    while std::time::Instant::now() < until {
        // SAFETY: on the main thread; `currentRunLoop` and `dateWithTimeIntervalSinceNow:` return
        // autoreleased objects, which live until the pool of the main loop is drained, and
        // `runMode:beforeDate:` takes both and returns a `BOOL`.
        unsafe {
            let own: *mut AnyObject = msg_send![objc2::class!(NSRunLoop), currentRunLoop];
            let soon: *mut AnyObject =
                msg_send![objc2::class!(NSDate), dateWithTimeIntervalSinceNow: 0.05f64];
            let _: Bool = msg_send![own, runMode: &*mode, beforeDate: soon];
        }
    }
}

#[cfg(not(target_os = "macos"))]
fn run_loop(_mode: &str, time: Duration) {
    std::thread::sleep(time);
}
