//! Remembers the size, position and maximized or full-screen state of windows
//! across restarts (card ux-73).
//!
//! The state is kept in `window-state.json` in the data directory, so it
//! follows `NOMAILER_DATA_DIR` like everything else the shell writes. It holds
//! geometry only, no mail data.
//!
//! The main and Settings windows restore size, position and state. Composer
//! and message windows restore the size of the one closed last and are placed
//! by the system as before, since several can be open at once. The state is
//! applied to the window builder, so the window is created in place and does
//! not jump. Positions are in logical points of the global desktop space; a
//! saved position that is no longer on a connected display is dropped and the
//! window is centred on the primary display at the saved size, clamped to it.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use tauri::{
    AppHandle, LogicalPosition, Manager, Runtime, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};

const FILE: &str = "window-state.json";

/// Smallest part of a window that must be on a display for the saved
/// position to count as reachable, in points.
const MIN_VISIBLE_W: f64 = 120.0;
const MIN_VISIBLE_H: f64 = 48.0;

/// What is remembered about one kind of window.
#[derive(Serialize, Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Saved {
    /// Inner size of the window when it was not maximized, in points.
    pub width: f64,
    pub height: f64,
    /// Outer position of the window when it was not maximized, in points.
    pub x: Option<f64>,
    pub y: Option<f64>,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub fullscreen: bool,
}

/// A rectangle in points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// Where and how large to create a window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub width: f64,
    pub height: f64,
    /// `None` leaves the position to the system.
    pub position: Option<(f64, f64)>,
}

fn visible_part(window: Rect, display: Rect) -> (f64, f64) {
    let w = (window.x + window.w).min(display.x + display.w) - window.x.max(display.x);
    let h = (window.y + window.h).min(display.y + display.h) - window.y.max(display.y);
    (w.max(0.0), h.max(0.0))
}

/// Works out the placement of a window from its saved state and the displays
/// that are connected now (their work areas). `min` is the window's minimum
/// size; `restore_position` is false for windows that only restore their size.
///
/// A saved window keeps its position when enough of it is on a display and its
/// title bar is not above that display; it is nudged fully inside and its size
/// clamped to that display. Otherwise it is centred on the primary display
/// (the first one when none is marked primary). Without any display the size
/// is returned as saved and the position is left to the system.
pub fn place(
    saved: &Saved,
    min: (f64, f64),
    displays: &[Rect],
    primary: Option<Rect>,
    restore_position: bool,
) -> Placement {
    let fit = |d: Rect| {
        (
            saved.width.max(min.0).min(d.w.max(min.0)),
            saved.height.max(min.1).min(d.h.max(min.1)),
        )
    };
    let Some(home) = primary.or_else(|| displays.first().copied()) else {
        return Placement {
            width: saved.width.max(min.0),
            height: saved.height.max(min.1),
            position: None,
        };
    };
    if !restore_position {
        let (width, height) = fit(home);
        return Placement {
            width,
            height,
            position: None,
        };
    }
    if let (Some(x), Some(y)) = (saved.x, saved.y)
        && x.is_finite()
        && y.is_finite()
    {
        let rect = Rect {
            x,
            y,
            w: saved.width,
            h: saved.height,
        };
        let on = displays.iter().copied().find(|d| {
            let (vw, vh) = visible_part(rect, *d);
            vw >= MIN_VISIBLE_W.min(rect.w) && vh >= MIN_VISIBLE_H.min(rect.h) && y >= d.y
        });
        if let Some(d) = on {
            let (width, height) = fit(d);
            let nx = x.min(d.x + d.w - width).max(d.x);
            let ny = y.min(d.y + d.h - height).max(d.y);
            return Placement {
                width,
                height,
                position: Some((nx, ny)),
            };
        }
    }
    let (width, height) = fit(home);
    Placement {
        width,
        height,
        position: Some((
            home.x + ((home.w - width) / 2.0).max(0.0),
            home.y + ((home.h - height) / 2.0).max(0.0),
        )),
    }
}

/// How long after the last change the states are written, so that a resize
/// drag writes the file once and an abnormal exit or the updater's relaunch
/// loses at most this much.
const WRITE_DELAY: Duration = Duration::from_millis(500);

struct Shared {
    path: PathBuf,
    states: Mutex<BTreeMap<String, Saved>>,
}

impl Shared {
    fn flush(&self) {
        let Ok(states) = self.states.lock() else {
            return;
        };
        let Ok(json) = serde_json::to_vec(&*states) else {
            return;
        };
        let tmp = self.path.with_extension("json.tmp");
        if std::fs::write(&tmp, json).is_ok() {
            let _ = std::fs::rename(&tmp, &self.path);
        }
    }
}

/// The remembered states, by key, and where they are written.
pub struct WindowStates {
    shared: Arc<Shared>,
    /// Wakes the writer thread, started on the first change.
    changed: Mutex<Option<Sender<()>>>,
}

impl WindowStates {
    /// Reads the file; a missing or unreadable file gives no states.
    pub fn load(dir: &Path) -> Self {
        let path = dir.join(FILE);
        let states = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            shared: Arc::new(Shared {
                path,
                states: Mutex::new(states),
            }),
            changed: Mutex::new(None),
        }
    }

    fn get(&self, key: &str) -> Option<Saved> {
        self.shared.states.lock().ok()?.get(key).copied()
    }

    fn set(&self, key: &str, change: impl FnOnce(Option<Saved>) -> Option<Saved>) {
        let changed = match self.shared.states.lock() {
            Ok(mut states) => {
                let old = states.get(key).copied();
                match change(old) {
                    Some(next) if Some(next) != old => {
                        states.insert(key.to_owned(), next);
                        true
                    }
                    _ => false,
                }
            }
            Err(_) => false,
        };
        if changed {
            self.write_soon();
        }
    }

    /// Asks the writer thread to write the file once no change has come for
    /// [`WRITE_DELAY`].
    fn write_soon(&self) {
        let Ok(mut changed) = self.changed.lock() else {
            return;
        };
        if let Some(tx) = changed.as_ref()
            && tx.send(()).is_ok()
        {
            return;
        }
        let (tx, rx) = mpsc::channel::<()>();
        let shared = Arc::clone(&self.shared);
        let started = std::thread::Builder::new()
            .name("window-state".to_owned())
            .spawn(move || {
                while rx.recv().is_ok() {
                    loop {
                        match rx.recv_timeout(WRITE_DELAY) {
                            Ok(()) => continue,
                            Err(RecvTimeoutError::Timeout) => break,
                            Err(RecvTimeoutError::Disconnected) => {
                                shared.flush();
                                return;
                            }
                        }
                    }
                    shared.flush();
                }
            });
        if started.is_ok() && tx.send(()).is_ok() {
            *changed = Some(tx);
        }
    }

    /// Writes the file now; best effort, since a lost window position must
    /// never stop the app.
    pub fn flush(&self) {
        self.shared.flush();
    }
}

/// How much of a window is remembered.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Size, position and state.
    Full,
    /// Size only.
    SizeOnly,
}

fn displays<R: Runtime>(manager: &AppHandle<R>) -> (Vec<Rect>, Option<Rect>) {
    let rect = |m: &tauri::window::Monitor| {
        let s = m.scale_factor();
        let area = m.work_area();
        Rect {
            x: f64::from(area.position.x) / s,
            y: f64::from(area.position.y) / s,
            w: f64::from(area.size.width) / s,
            h: f64::from(area.size.height) / s,
        }
    };
    let all = manager
        .available_monitors()
        .map(|v| v.iter().map(rect).collect())
        .unwrap_or_default();
    let primary = manager.primary_monitor().ok().flatten().map(|m| rect(&m));
    (all, primary)
}

/// Applies the remembered state of `key` to a builder. Without one the
/// builder keeps the size it was given.
pub fn restore<'a, R: Runtime, M: Manager<R>>(
    handle: &AppHandle<R>,
    mut builder: WebviewWindowBuilder<'a, R, M>,
    key: &str,
    min: (f64, f64),
    scope: Scope,
) -> WebviewWindowBuilder<'a, R, M> {
    let Some(saved) = handle.try_state::<WindowStates>().and_then(|s| s.get(key)) else {
        return builder;
    };
    if !(saved.width.is_finite() && saved.height.is_finite()) || saved.width < 1.0 {
        return builder;
    }
    let (all, primary) = displays(handle);
    let p = place(&saved, min, &all, primary, scope == Scope::Full);
    builder = builder.inner_size(p.width, p.height);
    if let Some((x, y)) = p.position {
        builder = builder.position(x, y);
    }
    if scope == Scope::Full {
        if saved.fullscreen {
            builder = builder.fullscreen(true);
        } else if saved.maximized {
            builder = builder.maximized(true);
        }
    }
    if opens_hidden(saved.maximized, saved.fullscreen, scope, ZOOM_ANIMATES) {
        builder = builder.visible(false);
    }
    builder
}

/// Whether the system animates a window growing to its maximized frame.
///
/// On macOS tao zooms a window with `NSWindow.zoom(_:)` after it has been
/// ordered front, so a window restored maximized is first seen at its saved
/// normal frame and then slides to the screen (read from tao 0.37.3; the
/// absence of the animation on a hidden window is not verified by a test).
const ZOOM_ANIMATES: bool = cfg!(target_os = "macos");

/// Whether a restored window is built hidden, to be shown by [`reveal`] once
/// it has reached its maximized frame. Full screen is applied by tao before
/// the window is shown, so it needs no help.
fn opens_hidden(maximized: bool, fullscreen: bool, scope: Scope, zoom_animates: bool) -> bool {
    zoom_animates && scope == Scope::Full && maximized && !fullscreen
}

/// Whether [`restore`] builds the window of `key` hidden to wait for its
/// maximized frame.
pub fn waits_for_maximized<R: Runtime>(handle: &AppHandle<R>, key: &str, scope: Scope) -> bool {
    handle
        .try_state::<WindowStates>()
        .and_then(|s| s.get(key))
        .is_some_and(|saved| opens_hidden(saved.maximized, saved.fullscreen, scope, ZOOM_ANIMATES))
}

/// How long [`reveal`] waits before showing the window anyway, so that a
/// window is never lost: a UI that fails to start, or a window that never
/// reaches its maximized frame, is shown after this.
const REVEAL_TIMEOUT: Duration = Duration::from_millis(2000);
const REVEAL_POLL: Duration = Duration::from_millis(5);

/// What a window built hidden waits for before [`reveal`] shows it.
pub struct Until {
    /// Its maximized frame (see [`waits_for_maximized`]).
    pub maximized: bool,
    /// The UI's first view: set by the UI through `window_ready`.
    pub painted: Option<Arc<AtomicBool>>,
}

/// Set once the main window's UI has drawn its first view.
pub struct MainPainted(pub Arc<AtomicBool>);

/// A page-load handler for a window built hidden: once the page has loaded
/// (`PageLoadEvent::Finished`), the launch splash of `index.html` is drawn
/// and the window may be shown, without waiting for the UI's first view
/// (card ux-106). `window_ready` still sets the flag, and the colour.
pub fn show_on_page_load<R: Runtime>(
    painted: &Arc<AtomicBool>,
) -> impl Fn(WebviewWindow<R>, tauri::webview::PageLoadPayload<'_>) + Send + Sync + 'static {
    let painted = Arc::clone(painted);
    move |_, payload| {
        if payload.event() == tauri::webview::PageLoadEvent::Finished {
            painted.store(true, Ordering::Release);
        }
    }
}

/// The main window's UI has drawn its first view, in the dark or light
/// theme it resolved: the window takes that theme's canvas colour and
/// [`reveal`] shows it. Other windows are ignored.
#[tauri::command]
pub fn window_ready(
    window: tauri::WebviewWindow,
    painted: tauri::State<'_, MainPainted>,
    dark: bool,
) {
    if window.label() != "main" {
        return;
    }
    let _ = window.set_background_color(Some(crate::chrome::canvas(dark)));
    painted.0.store(true, Ordering::Release);
}

/// Whether a window built hidden is shown now.
fn shows_now(until: (bool, bool), now: (bool, bool), timed_out: bool) -> bool {
    let (wants_maximized, wants_painted) = until;
    let (maximized, painted) = now;
    timed_out || ((!wants_maximized || maximized) && (!wants_painted || painted))
}

/// Shows a window built hidden once it has what `until` names, or after
/// [`REVEAL_TIMEOUT`] if it never does. Does nothing for a window that is
/// already visible.
pub fn reveal<R: Runtime>(window: &WebviewWindow<R>, until: Until) {
    if window.is_visible().unwrap_or(true) {
        return;
    }
    reveal_with(window, until, REVEAL_TIMEOUT, |w| {
        let _ = w.show();
    });
}

/// [`reveal`] with the timeout and the act of showing given, so that the
/// shell checks run it on a window that is never shown.
pub fn reveal_with<R: Runtime>(
    window: &WebviewWindow<R>,
    until: Until,
    timeout: Duration,
    show: impl FnOnce(&WebviewWindow<R>) + Send + 'static,
) {
    let wants = (until.maximized, until.painted.is_some());
    let started = std::thread::Builder::new()
        .name("window-reveal".to_owned())
        .spawn({
            let window = window.clone();
            move || {
                let deadline = Instant::now() + timeout;
                loop {
                    let painted = until
                        .painted
                        .as_ref()
                        .is_some_and(|p| p.load(Ordering::Acquire));
                    // Asked only when it matters: the answer comes from the
                    // main thread. A window the event loop does not know yet
                    // gives an error, which counts as not maximized (seen in
                    // the shell checks for a window built off the main thread).
                    let maximized = until.maximized && window.is_maximized().unwrap_or(false);
                    if shows_now(wants, (maximized, painted), Instant::now() >= deadline) {
                        break;
                    }
                    std::thread::sleep(REVEAL_POLL);
                }
                show(&window);
            }
        });
    if started.is_err() {
        let _ = window.show();
    }
}

/// The size a window of `key` gets from `restore` (size-only scope): the
/// saved size fitted to the primary display, or `default` without a saved one.
pub fn size_for<R: Runtime>(
    handle: &AppHandle<R>,
    key: &str,
    min: (f64, f64),
    default: (f64, f64),
) -> (f64, f64) {
    let Some(saved) = handle.try_state::<WindowStates>().and_then(|s| s.get(key)) else {
        return default;
    };
    if !(saved.width.is_finite() && saved.height.is_finite()) || saved.width < 1.0 {
        return default;
    }
    let (all, primary) = displays(handle);
    let p = place(&saved, min, &all, primary, false);
    (p.width, p.height)
}

/// Starts remembering a window under `key`; the state is written shortly
/// after each change, when the window closes and when the app exits.
pub fn track<R: Runtime>(window: &WebviewWindow<R>, key: &'static str, scope: Scope) {
    let handle = window.app_handle().clone();
    let tracked = window.clone();
    window.on_window_event(move |event| {
        let Some(states) = handle.try_state::<WindowStates>() else {
            return;
        };
        match event {
            WindowEvent::Moved(_) | WindowEvent::Resized(_) => {
                record(&tracked, &states, key, scope)
            }
            WindowEvent::CloseRequested { .. } => {
                record(&tracked, &states, key, scope);
                states.flush();
            }
            WindowEvent::Destroyed => states.flush(),
            _ => {}
        }
    });
}

/// What a window looks like at one moment, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Observed {
    width: f64,
    height: f64,
    position: Option<(f64, f64)>,
    maximized: bool,
    fullscreen: bool,
}

/// Works out the state to remember from the one remembered so far and what the
/// window looks like now. The size and position are those of the window when
/// it is neither maximized nor full screen, so that leaving the state later
/// brings back the size the user chose. A window first seen maximized or full
/// screen (on macOS a window dragged to fill the screen counts as maximized)
/// is remembered at its present size, so that the state is kept at all.
fn noted(old: Option<Saved>, now: Observed, scope: Scope) -> Option<Saved> {
    let zoomed = now.maximized || now.fullscreen;
    let mut next = match old {
        Some(old) => old,
        // A window that only keeps its size has no state to keep, so a
        // maximized size is not taken as the size the user chose.
        None if zoomed && scope == Scope::SizeOnly => return None,
        None => Saved {
            width: now.width,
            height: now.height,
            x: None,
            y: None,
            maximized: false,
            fullscreen: false,
        },
    };
    if !zoomed || old.is_none() {
        next.width = now.width;
        next.height = now.height;
        if scope == Scope::Full {
            next.x = now.position.map(|p| p.0);
            next.y = now.position.map(|p| p.1);
        }
    }
    if scope == Scope::Full {
        next.maximized = now.maximized;
        next.fullscreen = now.fullscreen;
    }
    Some(next)
}

/// Notes the window's present geometry (see [`noted`]).
fn record<R: Runtime>(window: &WebviewWindow<R>, states: &WindowStates, key: &str, scope: Scope) {
    // A minimized window reports positions that mean nothing (Windows
    // reports -32000), so nothing is noted.
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let scale = window.scale_factor().unwrap_or(1.0);
    let Ok(size) = window.inner_size() else {
        return;
    };
    let size = size.to_logical::<f64>(scale);
    let position = window
        .outer_position()
        .ok()
        .map(|p| p.to_logical::<f64>(scale))
        .map(|p: LogicalPosition<f64>| (p.x, p.y));
    let now = Observed {
        width: size.width,
        height: size.height,
        position,
        maximized: window.is_maximized().unwrap_or(false),
        fullscreen: window.is_fullscreen().unwrap_or(false),
    };
    states.set(key, |old| noted(old, now, scope));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_maximized_window_on_a_system_that_animates_opens_hidden() {
        assert!(opens_hidden(true, false, Scope::Full, true));
        assert!(!opens_hidden(true, false, Scope::Full, false));
        assert!(!opens_hidden(false, false, Scope::Full, true));
        assert!(!opens_hidden(true, true, Scope::Full, true));
        assert!(!opens_hidden(true, false, Scope::SizeOnly, true));
    }

    #[test]
    fn a_hidden_window_waits_for_what_it_needs_or_the_timeout() {
        // Nothing to wait for.
        assert!(shows_now((false, false), (false, false), false));
        // The first view of the UI.
        assert!(!shows_now((false, true), (false, false), false));
        assert!(shows_now((false, true), (false, true), false));
        // The maximized frame.
        assert!(!shows_now((true, false), (false, false), false));
        assert!(shows_now((true, false), (true, false), false));
        // Both, whichever comes last.
        assert!(!shows_now((true, true), (true, false), false));
        assert!(!shows_now((true, true), (false, true), false));
        assert!(shows_now((true, true), (true, true), false));
        // The timeout shows it whatever is missing.
        assert!(shows_now((true, true), (false, false), true));
    }

    const MIN: (f64, f64) = (760.0, 480.0);

    fn display(x: f64, y: f64, w: f64, h: f64) -> Rect {
        Rect { x, y, w, h }
    }

    fn saved(x: f64, y: f64, w: f64, h: f64) -> Saved {
        Saved {
            width: w,
            height: h,
            x: Some(x),
            y: Some(y),
            maximized: false,
            fullscreen: false,
        }
    }

    #[test]
    fn a_position_on_a_connected_display_is_kept() {
        let main = display(0.0, 25.0, 1728.0, 1055.0);
        let p = place(
            &saved(100.0, 80.0, 1200.0, 780.0),
            MIN,
            &[main],
            Some(main),
            true,
        );
        assert_eq!(p.position, Some((100.0, 80.0)));
        assert_eq!((p.width, p.height), (1200.0, 780.0));
    }

    #[test]
    fn a_window_on_a_second_display_stays_there_while_it_is_connected() {
        let main = display(0.0, 25.0, 1728.0, 1055.0);
        let right = display(1728.0, 0.0, 1920.0, 1080.0);
        let p = place(
            &saved(2000.0, 100.0, 1000.0, 700.0),
            MIN,
            &[main, right],
            Some(main),
            true,
        );
        assert_eq!(p.position, Some((2000.0, 100.0)));
    }

    #[test]
    fn a_position_on_a_disconnected_display_falls_back_to_the_primary_centred() {
        let main = display(0.0, 25.0, 1600.0, 875.0);
        let p = place(
            &saved(2000.0, 100.0, 1000.0, 700.0),
            MIN,
            &[main],
            Some(main),
            true,
        );
        assert_eq!(p.position, Some((300.0, 25.0 + 87.5)));
        assert_eq!((p.width, p.height), (1000.0, 700.0));
    }

    #[test]
    fn the_size_is_clamped_to_the_display_it_falls_back_to() {
        let small = display(0.0, 25.0, 1280.0, 775.0);
        let p = place(
            &saved(4000.0, 0.0, 2000.0, 1400.0),
            MIN,
            &[small],
            Some(small),
            true,
        );
        assert_eq!((p.width, p.height), (1280.0, 775.0));
        assert_eq!(p.position, Some((0.0, 25.0)));
    }

    #[test]
    fn a_window_mostly_off_the_display_is_nudged_inside() {
        let main = display(0.0, 25.0, 1600.0, 875.0);
        let p = place(
            &saved(1400.0, 600.0, 1000.0, 700.0),
            MIN,
            &[main],
            Some(main),
            true,
        );
        assert_eq!(p.position, Some((600.0, 200.0)));
    }

    #[test]
    fn a_title_bar_above_the_display_is_not_reachable() {
        let main = display(0.0, 25.0, 1600.0, 875.0);
        let p = place(
            &saved(100.0, -300.0, 1000.0, 700.0),
            MIN,
            &[main],
            Some(main),
            true,
        );
        assert_eq!(p.position, Some((300.0, 112.5)));
    }

    #[test]
    fn a_size_only_window_keeps_the_system_position() {
        let main = display(0.0, 25.0, 1600.0, 875.0);
        let p = place(
            &saved(100.0, 80.0, 820.0, 680.0),
            (560.0, 420.0),
            &[main],
            Some(main),
            false,
        );
        assert_eq!(p.position, None);
        assert_eq!((p.width, p.height), (820.0, 680.0));
    }

    #[test]
    fn the_minimum_size_wins_over_a_small_saved_size() {
        let main = display(0.0, 25.0, 1600.0, 875.0);
        let p = place(
            &saved(100.0, 80.0, 100.0, 100.0),
            MIN,
            &[main],
            Some(main),
            true,
        );
        assert_eq!((p.width, p.height), MIN);
    }

    #[test]
    fn without_a_display_the_size_is_kept_and_the_position_left_to_the_system() {
        let p = place(&saved(100.0, 80.0, 900.0, 600.0), MIN, &[], None, true);
        assert_eq!(p.position, None);
        assert_eq!((p.width, p.height), (900.0, 600.0));
    }

    #[test]
    fn the_first_display_is_home_when_none_is_primary() {
        let a = display(0.0, 0.0, 1000.0, 800.0);
        let p = place(&saved(5000.0, 5000.0, 800.0, 500.0), MIN, &[a], None, true);
        assert_eq!(p.position, Some((100.0, 150.0)));
    }

    #[test]
    fn states_are_kept_in_the_data_directory() {
        let dir = temp_dir("load");
        let s = WindowStates::load(&dir);
        assert_eq!(s.get("main"), None);
        s.set("main", |_| Some(saved(1.0, 2.0, 900.0, 600.0)));
        s.flush();
        assert!(dir.join(FILE).exists());
        assert_eq!(
            WindowStates::load(&dir).get("main"),
            Some(saved(1.0, 2.0, 900.0, 600.0))
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn an_unreadable_file_gives_no_states() {
        let dir = temp_dir("bad");
        std::fs::write(dir.join(FILE), b"not json").unwrap();
        assert_eq!(WindowStates::load(&dir).get("main"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("nomailer-winstate-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn a_change_is_written_shortly_after_without_a_flush() {
        let dir = temp_dir("debounce");
        let s = WindowStates::load(&dir);
        s.set("main", |_| Some(saved(1.0, 2.0, 900.0, 600.0)));
        s.set("main", |_| Some(saved(3.0, 4.0, 950.0, 640.0)));
        let deadline = std::time::Instant::now() + Duration::from_secs(5);
        let mut read = None;
        while std::time::Instant::now() < deadline {
            read = WindowStates::load(&dir).get("main");
            if read.is_some() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        assert_eq!(read, Some(saved(3.0, 4.0, 950.0, 640.0)));
        drop(s);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    fn observed(w: f64, h: f64, maximized: bool, fullscreen: bool) -> Observed {
        Observed {
            width: w,
            height: h,
            position: Some((0.0, 33.0)),
            maximized,
            fullscreen,
        }
    }

    #[test]
    fn a_window_first_seen_maximized_is_remembered() {
        let next = noted(None, observed(1512.0, 875.0, true, false), Scope::Full);
        assert_eq!(
            next,
            Some(Saved {
                width: 1512.0,
                height: 875.0,
                x: Some(0.0),
                y: Some(33.0),
                maximized: true,
                fullscreen: false,
            })
        );
    }

    #[test]
    fn a_window_first_seen_full_screen_is_remembered() {
        let next = noted(None, observed(1512.0, 982.0, false, true), Scope::Full);
        assert_eq!(next.map(|s| s.fullscreen), Some(true));
    }

    #[test]
    fn maximizing_keeps_the_size_chosen_before() {
        let before = saved(100.0, 80.0, 1200.0, 780.0);
        let next = noted(
            Some(before),
            observed(1512.0, 875.0, true, false),
            Scope::Full,
        );
        assert_eq!(
            next,
            Some(Saved {
                maximized: true,
                ..before
            })
        );
    }

    #[test]
    fn a_normal_window_notes_its_size_and_position() {
        let next = noted(
            Some(saved(100.0, 80.0, 1200.0, 780.0)),
            observed(1000.0, 650.0, false, false),
            Scope::Full,
        );
        assert_eq!(next, Some(saved(0.0, 33.0, 1000.0, 650.0)));
    }

    #[test]
    fn a_size_only_window_first_seen_maximized_keeps_nothing() {
        let next = noted(None, observed(1512.0, 875.0, true, false), Scope::SizeOnly);
        assert_eq!(next, None);
        let next = noted(None, observed(820.0, 680.0, false, false), Scope::SizeOnly);
        assert_eq!(
            next.map(|s| (s.width, s.height, s.x)),
            Some((820.0, 680.0, None))
        );
    }
}
