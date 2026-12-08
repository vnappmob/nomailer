//! The overlay title bar every window with its own title bar uses on macOS
//! (main, Settings, composer; "Window chrome" in docs/06-design-system.md).
//!
//! The UI draws a title bar row of `--titlebar-h` at the top of each of these
//! windows and centres its controls or title in it; the system's window
//! buttons (close, minimise, zoom) sit over that row. Every window uses the
//! same values, so the buttons line up with the UI in each of them.

/// Height of the title bar row the UI draws, in points (`--titlebar-h` in
/// `ui/src/app.css`), including its 1 pt bottom border.
// Only macOS draws the overlay title bar; other systems keep their own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TITLE_BAR_HEIGHT: f64 = 40.0;

/// Where the UI centres the controls of the title bar row, in points from the
/// top of the window: the middle of the row above its bottom border.
// Only macOS draws the overlay title bar; other systems keep their own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TITLE_BAR_CENTRE: f64 = (TITLE_BAR_HEIGHT - 1.0) / 2.0;

/// Left edge of the close button, in points (`--traffic-light-x`).
pub const TRAFFIC_LIGHT_X: f64 = 16.0;

/// Room the title bar row leaves for the window buttons, in points
/// (`--traffic-light-inset`): the buttons with as much space after the zoom
/// button as before the close button. macOS 27 draws 14 pt buttons 23 pt
/// apart, 60 pt in all (measured by the shell checks). The UI holds it as a
/// token; the checks compare the two.
#[allow(dead_code)]
pub const TRAFFIC_LIGHT_INSET: f64 = TRAFFIC_LIGHT_X + 60.0 + TRAFFIC_LIGHT_X;

/// How far the window buttons' centre sits above the `y` of Tauri's
/// `trafficLightPosition`, in points.
///
/// tao (`inset_traffic_lights` in `platform_impl/macos/view.rs`) makes the
/// title bar container as tall as the close button plus `y`, pinned to the top
/// of the window, and moves the buttons only sideways, so they keep their
/// distance from the container's bottom edge. With the 14 pt buttons of
/// macOS 27 that puts their centre at `y - 2`; measured by the shell checks
/// (`tests/shell.rs`), which read the frames back from a window.
// Only macOS draws the overlay title bar; other systems keep their own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TRAFFIC_LIGHT_OFFSET: f64 = 2.0;

/// The `y` of Tauri's `trafficLightPosition`, in points: the buttons' centre
/// on [`TITLE_BAR_CENTRE`].
// Only macOS draws the overlay title bar; other systems keep their own.
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub const TRAFFIC_LIGHT_Y: f64 = TITLE_BAR_CENTRE + TRAFFIC_LIGHT_OFFSET;

/// The canvas colour of the UI (`--canvas` in `ui/src/app.css`), light and
/// dark: the background of a window until its page has painted.
pub fn canvas(dark: bool) -> tauri::window::Color {
    if dark {
        tauri::window::Color(0x0c, 0x13, 0x12, 0xff)
    } else {
        tauri::window::Color(0xf3, 0xf6, 0xf6, 0xff)
    }
}

/// Gives a window the overlay title bar with the window buttons in place.
#[cfg(target_os = "macos")]
pub fn overlay<'a, R: tauri::Runtime, M: tauri::Manager<R>>(
    builder: tauri::WebviewWindowBuilder<'a, R, M>,
) -> tauri::WebviewWindowBuilder<'a, R, M> {
    builder
        .title_bar_style(tauri::TitleBarStyle::Overlay)
        .hidden_title(true)
        .traffic_light_position(tauri::LogicalPosition::new(
            TRAFFIC_LIGHT_X,
            TRAFFIC_LIGHT_Y,
        ))
}

/// Leaves the builder as it is: other systems keep their native title bar.
#[cfg(not(target_os = "macos"))]
pub fn overlay<'a, R: tauri::Runtime, M: tauri::Manager<R>>(
    builder: tauri::WebviewWindowBuilder<'a, R, M>,
) -> tauri::WebviewWindowBuilder<'a, R, M> {
    builder
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_canvas_colours_are_the_ui_tokens() {
        let css = include_str!("../../../ui/src/app.css");
        let hex =
            |c: tauri::window::Color| format!("--canvas: #{:02x}{:02x}{:02x};", c.0, c.1, c.2);
        assert!(css.contains(&hex(canvas(false))), "light --canvas changed");
        assert!(css.contains(&hex(canvas(true))), "dark --canvas changed");
    }

    #[test]
    fn the_buttons_are_centred_on_the_title_bar_row() {
        assert_eq!(TITLE_BAR_CENTRE, 19.5);
        assert_eq!(TRAFFIC_LIGHT_Y - TRAFFIC_LIGHT_OFFSET, TITLE_BAR_CENTRE);
    }

    /// The UI's tokens say the same as the shell.
    #[test]
    fn the_ui_tokens_match() {
        let css = include_str!("../../../ui/src/app.css");
        let token = |name: &str| -> Option<f64> {
            let at = css.find(&format!("{name}:"))? + name.len() + 1;
            css[at..].trim_start().split("px").next()?.parse().ok()
        };
        assert_eq!(token("--titlebar-h"), Some(TITLE_BAR_HEIGHT));
        assert_eq!(token("--traffic-light-x"), Some(TRAFFIC_LIGHT_X));
        assert_eq!(token("--traffic-light-inset"), Some(TRAFFIC_LIGHT_INSET));
    }
}
