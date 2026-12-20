// Memory soak of the UI in a real WKWebView (card perf-11; "Memory under
// repeated use" in docs/08-performance.md). Opt-in: run `shell_ui` with
// `NOMAILER_SOAK_UI=1` (`NOMAILER_SOAK_ROUNDS`, default 1000, and
// `NOMAILER_SOAK_EVERY`, default 100, change its length).
//
// One hidden window runs the UI with the stub bridge and bigger synthetic
// data (`soak.init.js`). Each round switches folders and opens a message;
// every 4th round goes Calendar, Contacts, Mail; every 5th opens the
// composer, types and closes it; every 3rd searches and clears. Every
// `EVERY` rounds the harness waits for the page to settle, asks WebKit to
// collect JavaScript garbage when it can, and samples the physical
// footprint of this process and of the WebKit services (WebContent,
// GPU, Networking) that serve the window, as `scripts/compare-procinfo.c`
// reads them. Prints numbers only.

use std::ffi::{c_int, c_void};
use std::sync::mpsc;
use std::time::Duration;

use objc2::runtime::{AnyObject, Sel};
use objc2::{msg_send, sel};
use tauri::{AppHandle, WebviewWindow};

use super::{eval, open, record, scenario, wait_for};

#[repr(C)]
struct RusageInfoV4 {
    uuid: [u8; 16],
    user_time: u64,
    system_time: u64,
    pkg_idle_wkups: u64,
    interrupt_wkups: u64,
    pageins: u64,
    wired_size: u64,
    resident_size: u64,
    phys_footprint: u64,
    // The rest of `rusage_info_v4`, never read.
    rest: [u64; 24],
}

unsafe extern "C" {
    fn proc_pid_rusage(pid: c_int, flavor: c_int, buffer: *mut c_void) -> c_int;
    fn proc_listallpids(buffer: *mut c_void, size: c_int) -> c_int;
    fn proc_pidpath(pid: c_int, buffer: *mut c_void, size: u32) -> c_int;
    /// Undocumented libSystem function behind Activity Monitor's grouping.
    fn responsibility_get_pid_responsible_for_pid(pid: c_int) -> c_int;
}

/// `phys_footprint` of a process, in bytes; `None` when it may not be read.
fn footprint(pid: i32) -> Option<u64> {
    let mut info = RusageInfoV4 {
        uuid: [0; 16],
        user_time: 0,
        system_time: 0,
        pkg_idle_wkups: 0,
        interrupt_wkups: 0,
        pageins: 0,
        wired_size: 0,
        resident_size: 0,
        phys_footprint: 0,
        rest: [0; 24],
    };
    // SAFETY: `info` is as large as `rusage_info_v4` and lives for the call;
    // flavor 4 is RUSAGE_INFO_V4.
    let ok = unsafe { proc_pid_rusage(pid, 4, (&raw mut info).cast()) };
    (ok == 0).then_some(info.phys_footprint)
}

fn path(pid: i32) -> String {
    let mut buffer = vec![0u8; 4096];
    // SAFETY: the buffer is 4096 bytes and the size says so.
    let n = unsafe { proc_pidpath(pid, buffer.as_mut_ptr().cast(), 4096) };
    if n <= 0 {
        return String::new();
    }
    String::from_utf8_lossy(&buffer[..usize::try_from(n).unwrap_or(0)]).into_owned()
}

fn all_pids() -> Vec<i32> {
    // SAFETY: a null buffer asks for the size; the second call gets at most
    // the size it says.
    let n = unsafe { proc_listallpids(std::ptr::null_mut(), 0) };
    let mut pids = vec![0i32; usize::try_from(n).unwrap_or(0) + 256];
    let bytes = c_int::try_from(pids.len() * 4).unwrap_or(0);
    // SAFETY: `pids` holds `bytes` bytes.
    let n = unsafe { proc_listallpids(pids.as_mut_ptr().cast(), bytes) };
    pids.truncate(usize::try_from(n).unwrap_or(0));
    pids
}

fn responsible(pid: i32) -> i32 {
    // SAFETY: plain query of a pid.
    unsafe { responsibility_get_pid_responsible_for_pid(pid) }
}

/// The kind of a WebKit service by its executable path.
fn kind(path: &str) -> Option<&'static str> {
    [
        ("com.apple.WebKit.WebContent", "web"),
        ("com.apple.WebKit.GPU", "gpu"),
        ("com.apple.WebKit.Networking", "net"),
    ]
    .iter()
    .find(|(needle, _)| path.contains(needle))
    .map(|(_, k)| *k)
}

/// What the page's WKWebView says about itself: the pid of its web process
/// (private `_webProcessIdentifier`) and whether the process pool collects
/// JavaScript garbage on request (private
/// `_garbageCollectJavaScriptObjectsForTesting`, called when present).
struct View {
    web_pid: i32,
    collected: bool,
}

unsafe extern "C" {
    fn object_getClass(obj: *const c_void) -> *const c_void;
    fn class_copyMethodList(class: *const c_void, count: *mut u32) -> *mut *const c_void;
    fn method_getName(method: *const c_void) -> *const c_void;
    fn sel_getName(sel: *const c_void) -> *const std::ffi::c_char;
}

/// Names of the methods of an object's class that contain `needle`, for finding the right private selector.
fn methods_like(obj: *mut AnyObject, needles: &[&str]) -> Vec<String> {
    let mut found = Vec::new();
    // SAFETY: `obj` is a live Objective-C object; the list is freed by the caller's process exit (a few hundred pointers, once).
    unsafe {
        let mut count = 0u32;
        let list = class_copyMethodList(object_getClass(obj.cast()), &raw mut count);
        for i in 0..count as usize {
            let name = std::ffi::CStr::from_ptr(sel_getName(method_getName(*list.add(i)))).to_string_lossy().into_owned();
            if needles.iter().any(|n| name.contains(n)) {
                found.push(name);
            }
        }
    }
    found
}

fn view(window: &WebviewWindow, collect: bool) -> View {
    let (tx, rx) = mpsc::channel();
    window
        .with_webview(move |webview| {
            let view = webview.inner().cast::<AnyObject>();
            // SAFETY: `view` is the window's WKWebView, alive while the
            // window is; called on the main thread by `with_webview`. Each
            // private selector is checked with `respondsToSelector:` first.
            let out = unsafe {
                let has = |obj: *mut AnyObject, s: Sel| -> bool {
                    msg_send![&*obj, respondsToSelector: s]
                };
                let pid: i32 = if has(view, sel!(_webProcessIdentifier)) {
                    msg_send![&*view, _webProcessIdentifier]
                } else {
                    -1
                };
                let mut collected = false;
                if collect {
                    let config: *mut AnyObject = msg_send![&*view, configuration];
                    let pool: *mut AnyObject = msg_send![&*config, processPool];
                    if std::env::var("NOMAILER_SOAK_SELECTORS").is_ok() {
                        println!("SELECTORS pool {:?}", methods_like(pool, &["arbage", "emory", "eclaim", "ressure"]));
                        println!("SELECTORS view {:?}", methods_like(view, &["arbage", "emory", "eclaim", "ressure"]));
                    }
                    if has(pool, sel!(_garbageCollectJavaScriptObjectsForTesting)) {
                        let _: () = msg_send![&*pool, _garbageCollectJavaScriptObjectsForTesting];
                        collected = true;
                    } else if has(pool, sel!(_garbageCollectJavaScriptObjects)) {
                        let _: () = msg_send![&*pool, _garbageCollectJavaScriptObjects];
                        collected = true;
                    }
                }
                View {
                    web_pid: pid,
                    collected,
                }
            };
            let _ = tx.send(out);
        })
        .ok();
    rx.recv_timeout(Duration::from_secs(5)).unwrap_or(View {
        web_pid: -1,
        collected: false,
    })
}

/// One sample, in MiB: this process and the WebKit services of the window.
#[derive(Clone, Default)]
struct Sample {
    host: f64,
    web: f64,
    gpu: f64,
    net: f64,
}

impl Sample {
    fn total(&self) -> f64 {
        self.host + self.web + self.gpu + self.net
    }
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

fn sample(web_pid: i32) -> Sample {
    let me = i32::try_from(std::process::id()).unwrap_or(0);
    let mut s = Sample {
        host: footprint(me).map_or(0.0, mib),
        ..Sample::default()
    };
    // The WebKit services answer to whoever Activity Monitor groups them
    // under; the web process names it.
    let owner = responsible(web_pid);
    for pid in all_pids() {
        let p = path(pid);
        let Some(k) = kind(&p) else { continue };
        if pid != web_pid && (owner <= 0 || responsible(pid) != owner) {
            continue;
        }
        let value = footprint(pid).map_or(0.0, mib);
        match k {
            "web" if pid == web_pid => s.web = value,
            "gpu" => s.gpu += value,
            "net" => s.net += value,
            _ => {}
        }
    }
    s
}

// ---- the pass rule (docs/08-performance.md) ----------------------------------

/// Samples before this index are warm-up: JavaScriptCore's heap and the
/// image caches grow to their working size.
const WARM_UP_SAMPLES: usize = 3;
/// The slope after the warm-up, in MiB per 1,000 rounds, must stay under this.
const MAX_SLOPE_MIB_PER_1000: f64 = 25.0;
/// The last sample may exceed the first one after the warm-up by at most this many percent.
const MAX_GROWTH_PERCENT: f64 = 15.0;

fn slope(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    let mean_x = (n - 1.0) / 2.0;
    let mean_y = values.iter().sum::<f64>() / n;
    let num: f64 = values
        .iter()
        .enumerate()
        .map(|(i, y)| (i as f64 - mean_x) * (y - mean_y))
        .sum();
    let den: f64 = (0..values.len()).map(|i| (i as f64 - mean_x).powi(2)).sum();
    num / den
}

pub fn run(handle: &AppHandle) {
    let rounds: u64 = std::env::var("NOMAILER_SOAK_ROUNDS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000);
    let every: u64 = std::env::var("NOMAILER_SOAK_EVERY")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(100);
    println!("SOAK ui: {rounds} rounds, a sample every {every}");
    let only = std::env::var("NOMAILER_SOAK_ONLY")
        .map(|v| format!("window.__soakOnly = {};\n", serde_json::json!(v)))
        .unwrap_or_default();
    // Fewer contacts, to find what in the module grows (NOMAILER_SOAK_CONTACT_ROWS).
    let only = match std::env::var("NOMAILER_SOAK_CONTACT_ROWS") {
        Ok(n) if n.parse::<u32>().is_ok() => format!("{only}window.__soakContactRows = {n};\n"),
        _ => only,
    };
    let window = open(handle, "index.html", &format!("{only}{}", include_str!("soak.init.js")));
    let ready = wait_for(
        &window,
        "document.readyState === 'complete' && !!window.__nomailerStub && !!window.soak && !!document.querySelector('#app *, body > div *')",
        Duration::from_secs(30),
    );
    if !ready {
        record(
            "soak ui: the UI started",
            Err("the UI did not start".into()),
        );
        return;
    }
    if let Ok(probe) = std::env::var("NOMAILER_SOAK_PROBE") {
        let out = scenario(&window, &probe, Duration::from_secs(60));
        println!("PROBE {out:?}");
        let _ = window.destroy();
        return;
    }
    let mut samples: Vec<Sample> = Vec::new();
    let mut collected = false;
    let mut failure: Option<String> = None;
    let mut done = 0u64;
    let mut dom = 0u64;
    loop {
        // Settle: timers fire, the frame's documents go, then a collection.
        std::thread::sleep(Duration::from_secs(2));
        let v = view(&window, true);
        collected |= v.collected;
        std::thread::sleep(Duration::from_secs(2));
        let alive = scenario(&window, "return window.soak.alive();", Duration::from_secs(30)).unwrap_or_default();
        println!("SOAK ui alive after the collection (tracked, still held): {alive}");
        let s = sample(v.web_pid);
        println!(
            "SOAK ui round {done}: host {:.1} MiB, web {:.1}, gpu {:.1}, net {:.1}, total {:.1}; {dom} DOM nodes",
            s.host,
            s.web,
            s.gpu,
            s.net,
            s.total()
        );
        samples.push(s);
        if done >= rounds {
            break;
        }
        let step = every.min(rounds - done);
        match scenario(
            &window,
            &format!("return await window.soak.chunk({step});"),
            Duration::from_secs(600),
        ) {
            Ok(stats) => {
                done += step;
                dom = stats["dom"].as_u64().unwrap_or(0);
                println!("SOAK ui stub subscriptions held: {}; live listeners: {}", stats["listeners"], stats["live"]);
                if done == step {
                    println!("SOAK ui stats after the first chunk: {stats}");
                }
            }
            Err(e) => {
                failure = Some(e);
                break;
            }
        }
    }
    // Does what the rounds left go back to the system when nothing happens?
    // (WebKit's allocator returns pages in the background, not at once.)
    if failure.is_none() {
        for wait in [20u64, 40] {
            std::thread::sleep(Duration::from_secs(wait));
            let v = view(&window, true);
            std::thread::sleep(Duration::from_secs(2));
            let s = sample(v.web_pid);
            println!(
                "SOAK ui idle, {wait} s later: host {:.1} MiB, web {:.1}, gpu {:.1}, net {:.1}, total {:.1}",
                s.host,
                s.web,
                s.gpu,
                s.net,
                s.total()
            );
        }
    }
    let errors = eval(&window, "qa.errors");
    let _ = window.destroy();
    println!("SOAK ui: JavaScript garbage collection requested through WebKit: {collected}");
    if let Some(e) = failure {
        record("soak ui: the rounds ran to the end", Err(e));
        return;
    }
    if errors.as_array().is_some_and(|l| !l.is_empty()) {
        record("soak ui: no page errors", Err(format!("{errors}")));
        return;
    }
    record("soak ui: the rounds ran to the end", Ok(()));
    judge(&samples, every);
}

type Getter = fn(&Sample) -> f64;

fn judge(samples: &[Sample], every: u64) {
    if samples.len() <= WARM_UP_SAMPLES + 2 {
        record(
            "soak ui: enough samples to judge",
            Err(format!("{} samples", samples.len())),
        );
        return;
    }
    let rows: [(&str, Getter); 5] = [
        ("host", |s| s.host),
        ("web", |s| s.web),
        ("gpu", |s| s.gpu),
        ("net", |s| s.net),
        ("total", Sample::total),
    ];
    for (name, get) in rows {
        let values: Vec<f64> = samples.iter().map(get).collect();
        let after = &values[WARM_UP_SAMPLES..];
        let per_1000 = slope(after) * 1000.0 / every as f64;
        let growth = if after[0] > 0.0 {
            (values.last().copied().unwrap_or(0.0) / after[0] - 1.0) * 100.0
        } else {
            0.0
        };
        println!(
            "SOAK ui {name}: start {:.1} MiB; after warm-up (sample {WARM_UP_SAMPLES}) {:.1}; end {:.1}; slope {per_1000:.2} MiB per 1000 rounds; growth {growth:.1} %",
            values[0],
            after[0],
            values.last().copied().unwrap_or(0.0)
        );
        // Only the web process and the total decide; the others are reported.
        if name == "web" || name == "total" {
            let ok = per_1000 <= MAX_SLOPE_MIB_PER_1000 && growth <= MAX_GROWTH_PERCENT;
            record(
                &format!("soak ui: the {name} footprint levels off"),
                if ok {
                    Ok(())
                } else {
                    Err(format!(
                        "slope {per_1000:.2} MiB per 1000 rounds (limit {MAX_SLOPE_MIB_PER_1000}), growth {growth:.1} % (limit {MAX_GROWTH_PERCENT} %)"
                    ))
                },
            );
        }
    }
}
