//! The last window closing (card ux-144, D103; architecture document,
//! "Tray").
//!
//! The runtime then asks to exit, whichever window it was and however it
//! went (a close request or `destroy`). The exit is held and handed to
//! `quit`, which asks first while mail waits to be sent. A module of its
//! own so that the shell checks run it.

use tauri::{AppHandle, RunEvent};

/// Holds the runtime's own exit. A quit through `AppHandle::exit` carries a
/// code and goes ahead.
pub fn on_run_event(handle: &AppHandle, event: &RunEvent) {
    if let RunEvent::ExitRequested {
        code: None, api, ..
    } = event
    {
        api.prevent_exit();
        crate::quit::last_window_closed(handle);
    }
}
