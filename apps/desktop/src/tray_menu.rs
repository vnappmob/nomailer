//! The native pieces of the tray (card ux-107, D102): the menu built from
//! `tray_model`'s items, the icon pictures and the coloured dots. Kept apart
//! from `tray.rs`, which reads the store, so the shell checks
//! (`tests/shell.rs`) build the same menu on AppKit's main thread without a
//! store and without showing an icon.

use tauri::image::Image;
use tauri::menu::{IconMenuItem, IsMenuItem, Menu, MenuItem, PredefinedMenuItem};
use tauri::{AppHandle, Wry};

use crate::tray_model::{self, Icon, Item, Platform};

/// The picture of an icon state.
pub fn image(icon: Icon) -> tauri::Result<Image<'static>> {
    let bytes: &'static [u8] = match icon {
        Icon::Template { unread: false } => include_bytes!("../icons/tray/macos.png"),
        Icon::Template { unread: true } => include_bytes!("../icons/tray/macos-unread.png"),
        Icon::Colour => include_bytes!("../icons/tray/colour.png"),
        Icon::ColourDot => include_bytes!("../icons/tray/colour-dot.png"),
        Icon::ColourMany => include_bytes!("../icons/tray/colour-9plus.png"),
        Icon::ColourCount(n) => match n {
            1 => include_bytes!("../icons/tray/colour-1.png"),
            2 => include_bytes!("../icons/tray/colour-2.png"),
            3 => include_bytes!("../icons/tray/colour-3.png"),
            4 => include_bytes!("../icons/tray/colour-4.png"),
            5 => include_bytes!("../icons/tray/colour-5.png"),
            6 => include_bytes!("../icons/tray/colour-6.png"),
            7 => include_bytes!("../icons/tray/colour-7.png"),
            8 => include_bytes!("../icons/tray/colour-8.png"),
            _ => include_bytes!("../icons/tray/colour-9.png"),
        },
    };
    Image::from_bytes(bytes)
}

/// A coloured dot for a menu item, 36 pixels square for an 18-point item.
pub fn dot(colour: [u8; 3]) -> Image<'static> {
    const SIZE: u32 = 36;
    let (centre, radius) = (18.0_f32, 8.0_f32);
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            // Coverage of the pixel's centre, softened over one pixel.
            let (dx, dy) = (x as f32 + 0.5 - centre, y as f32 + 0.5 - centre);
            let edge = radius - (dx * dx + dy * dy).sqrt();
            let alpha = (edge + 0.5).clamp(0.0, 1.0);
            rgba.extend_from_slice(&colour);
            rgba.push((alpha * 255.0).round() as u8);
        }
    }
    Image::new_owned(rgba, SIZE, SIZE)
}

/// The native menu of `items`.
pub fn native_menu(handle: &AppHandle, items: &[Item]) -> tauri::Result<Menu<Wry>> {
    let menu = Menu::new(handle)?;
    for (n, item) in items.iter().enumerate() {
        let built: Box<dyn IsMenuItem<Wry>> = match item {
            Item::Separator => Box::new(PredefinedMenuItem::separator(handle)?),
            Item::Label(text) => Box::new(MenuItem::with_id(
                handle,
                format!("{}label:{n}", tray_model::PREFIX),
                text,
                false,
                None::<&str>,
            )?),
            Item::Action {
                action,
                text,
                enabled,
                dot: colour,
                quit_key,
            } => {
                // Quit shows its key on macOS only; elsewhere Alt+F4
                // closes the window and does not quit.
                let key =
                    (*quit_key && Platform::current() == Platform::Mac).then_some("CmdOrCtrl+Q");
                match colour {
                    Some(c) => Box::new(IconMenuItem::with_id(
                        handle,
                        action.id(),
                        text,
                        *enabled,
                        Some(dot(*c)),
                        key,
                    )?),
                    None => Box::new(MenuItem::with_id(handle, action.id(), text, *enabled, key)?),
                }
            }
        };
        menu.append(built.as_ref())?;
    }
    Ok(menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_state_has_a_picture() {
        let mut states = vec![
            Icon::Template { unread: false },
            Icon::Template { unread: true },
            Icon::Colour,
            Icon::ColourDot,
            Icon::ColourMany,
        ];
        states.extend((1..=9).map(Icon::ColourCount));
        for s in states {
            let picture = image(s).unwrap_or_else(|e| panic!("{s:?}: {e}"));
            let expected = if matches!(s, Icon::Template { .. }) {
                36
            } else {
                32
            };
            assert_eq!(
                (picture.width(), picture.height()),
                (expected, expected),
                "{s:?}"
            );
        }
    }

    #[test]
    fn a_dot_is_opaque_in_the_middle_and_clear_at_the_corner() {
        let d = dot([1, 2, 3]);
        let alpha = |x: u32, y: u32| d.rgba()[((y * 36 + x) * 4 + 3) as usize];
        assert_eq!(alpha(18, 18), 255);
        assert_eq!(alpha(0, 0), 0);
        assert_eq!(&d.rgba()[..3], &[1, 2, 3]);
    }
}
