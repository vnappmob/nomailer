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
use std::sync::Mutex;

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

/// The remembered states, by key, and where they are written.
pub struct WindowStates {
    path: PathBuf,
    states: Mutex<BTreeMap<String, Saved>>,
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
            path,
            states: Mutex::new(states),
        }
    }

    fn get(&self, key: &str) -> Option<Saved> {
        self.states.lock().ok()?.get(key).copied()
    }

    fn set(&self, key: &str, change: impl FnOnce(Option<Saved>) -> Option<Saved>) {
        if let Ok(mut states) = self.states.lock()
            && let Some(next) = change(states.get(key).copied())
        {
            states.insert(key.to_owned(), next);
        }
    }

    /// Writes the file; best effort, since a lost window position must never
    /// stop the app.
    pub fn flush(&self) {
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
    builder
}

/// Starts remembering a window under `key`; the state is written when the
/// window closes and when the app exits.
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

/// Notes the window's present geometry. The size and position are those of the
/// window when it is neither maximized nor full screen, so that leaving the
/// state later brings back the size the user chose.
fn record<R: Runtime>(window: &WebviewWindow<R>, states: &WindowStates, key: &str, scope: Scope) {
    // A minimized window reports positions that mean nothing (Windows
    // reports -32000), so nothing is noted.
    if window.is_minimized().unwrap_or(false) {
        return;
    }
    let maximized = window.is_maximized().unwrap_or(false);
    let fullscreen = window.is_fullscreen().unwrap_or(false);
    let geometry = if maximized || fullscreen {
        None
    } else {
        let scale = window.scale_factor().unwrap_or(1.0);
        let size = window.inner_size().ok().map(|s| s.to_logical::<f64>(scale));
        let position = window
            .outer_position()
            .ok()
            .map(|p| p.to_logical::<f64>(scale));
        size.map(|s| (s, position))
    };
    states.set(key, |old| {
        let base = old.or(geometry.map(|(s, _)| Saved {
            width: s.width,
            height: s.height,
            x: None,
            y: None,
            maximized: false,
            fullscreen: false,
        }))?;
        let mut next = base;
        if let Some((s, p)) = geometry {
            next.width = s.width;
            next.height = s.height;
            if scope == Scope::Full {
                next.x = p.map(|p: LogicalPosition<f64>| p.x);
                next.y = p.map(|p: LogicalPosition<f64>| p.y);
            }
        }
        if scope == Scope::Full {
            next.maximized = maximized;
            next.fullscreen = fullscreen;
        }
        Some(next)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn states_are_kept_in_the_data_directory_and_survive_a_bad_file() {
        let dir = std::env::temp_dir().join(format!("nomailer-winstate-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let _ = std::fs::remove_file(dir.join(FILE));
        let s = WindowStates::load(&dir);
        assert_eq!(s.get("main"), None);
        s.set("main", |_| Some(saved(1.0, 2.0, 900.0, 600.0)));
        s.flush();
        assert!(dir.join(FILE).exists());
        assert_eq!(
            WindowStates::load(&dir).get("main"),
            Some(saved(1.0, 2.0, 900.0, 600.0))
        );
        std::fs::write(dir.join(FILE), b"not json").unwrap();
        assert_eq!(WindowStates::load(&dir).get("main"), None);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
