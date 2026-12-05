//! Pictures dropped on a window from the Finder (card ux-30).
//!
//! The window's own drag-and-drop handler takes every drag that enters it, so
//! the page never sees an HTML5 `drop` for a file. The UI listens to the
//! shell's drop event through the bridge instead and asks for each picture's
//! bytes here. The drop event does carry the paths into the page, so the
//! command does not trust a path it is given: the shell records the paths of
//! each window's own drop events ([`Dropped`]) and reads only a recorded
//! path, once, within 30 seconds of the drop. A page that is made to ask for
//! any other path gets a refusal. Only files that start like a PNG, JPEG, GIF
//! or WebP picture are read, up to a size limit.

use std::collections::HashMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use tauri::Manager;

use crate::commands::blocking;

/// How long after a drop its paths may be read.
const DROP_TTL: Duration = Duration::from_secs(30);

/// The paths of the latest drop on each window, by window label.
#[derive(Default)]
pub struct Dropped {
    by_window: Mutex<HashMap<String, (Instant, Vec<PathBuf>)>>,
}

impl Dropped {
    /// Replaces the paths allowed for `window` with those of a new drop.
    pub fn record(&self, window: &str, paths: &[PathBuf], now: Instant) {
        if let Ok(mut map) = self.by_window.lock() {
            map.insert(window.to_owned(), (now, paths.to_vec()));
        }
    }

    /// Takes `path` out of the window's recorded drop; false when it is not
    /// there (never dropped, already taken, or the drop is older than the limit).
    pub fn take(&self, window: &str, path: &Path, now: Instant) -> bool {
        let Ok(mut map) = self.by_window.lock() else {
            return false;
        };
        let Some((at, paths)) = map.get_mut(window) else {
            return false;
        };
        if now.saturating_duration_since(*at) > DROP_TTL {
            map.remove(window);
            return false;
        }
        match paths.iter().position(|p| p == path) {
            Some(i) => {
                paths.swap_remove(i);
                true
            }
            None => false,
        }
    }
}

/// Called for every window event of the shell: notes what a drop carries.
pub fn note(window: &tauri::Window, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::DragDrop(tauri::DragDropEvent::Drop { paths, .. }) = event
        && let Some(dropped) = window.try_state::<Dropped>()
    {
        dropped.record(window.label(), paths, Instant::now());
    }
}

/// The largest picture read, in bytes. The composer places a smaller one in the
/// body and attaches a larger one, as for a pasted picture.
const MAX_PICTURE_BYTES: u64 = 25 * 1024 * 1024;

/// True when `head` starts like one of the picture types the composer accepts.
fn is_picture(head: &[u8]) -> bool {
    head.starts_with(&[0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a])
        || head.starts_with(&[0xff, 0xd8, 0xff])
        || head.starts_with(b"GIF87a")
        || head.starts_with(b"GIF89a")
        || (head.len() >= 12 && &head[0..4] == b"RIFF" && &head[8..12] == b"WEBP")
}

/// Reads one dropped picture, or says why it was not read.
fn read_picture(path: &Path) -> Result<Vec<u8>, String> {
    let unreadable = || "The picture could not be read.".to_owned();
    let file = std::fs::File::open(path).map_err(|_| unreadable())?;
    let meta = file.metadata().map_err(|_| unreadable())?;
    if !meta.is_file() {
        return Err(unreadable());
    }
    if meta.len() > MAX_PICTURE_BYTES {
        return Err("The picture is larger than 25 MB, so it was not read.".to_owned());
    }
    let mut bytes = Vec::with_capacity(usize::try_from(meta.len()).unwrap_or(0));
    file.take(MAX_PICTURE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| unreadable())?;
    if bytes.len() as u64 > MAX_PICTURE_BYTES || !is_picture(&bytes) {
        return Err("The file is not a PNG, JPEG, GIF or WebP picture.".to_owned());
    }
    Ok(bytes)
}

/// The bytes of a picture the user dropped on this window: only a path of the
/// window's latest drop, once, within 30 seconds (see the module comment).
#[tauri::command]
pub async fn read_dropped_picture(
    window: tauri::Window,
    dropped: tauri::State<'_, Dropped>,
    path: String,
) -> Result<tauri::ipc::Response, String> {
    if !dropped.take(window.label(), Path::new(&path), Instant::now()) {
        return Err("That file was not dropped on this window.".to_owned());
    }
    let bytes = blocking(move || read_picture(Path::new(&path))).await?;
    Ok(tauri::ipc::Response::new(bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, bytes: &[u8]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nomailer-drop-in-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }

    #[test]
    fn only_a_dropped_path_is_taken_and_only_once() {
        let d = Dropped::default();
        let t0 = Instant::now();
        let a = PathBuf::from("/x/a.png");
        let b = PathBuf::from("/x/b.png");
        assert!(!d.take("main", &a, t0), "never dropped");
        d.record("main", &[a.clone(), b.clone()], t0);
        assert!(!d.take("composer-1", &a, t0), "another window");
        assert!(
            !d.take("main", Path::new("/etc/other.png"), t0),
            "not in the drop"
        );
        assert!(d.take("main", &a, t0));
        assert!(!d.take("main", &a, t0), "second read");
        assert!(d.take("main", &b, t0 + Duration::from_secs(29)));
    }

    #[test]
    fn a_drop_expires_and_a_new_one_replaces_the_old() {
        let d = Dropped::default();
        let t0 = Instant::now();
        let a = PathBuf::from("/x/a.png");
        d.record("main", std::slice::from_ref(&a), t0);
        assert!(
            !d.take("main", &a, t0 + Duration::from_secs(31)),
            "too late"
        );
        d.record("main", std::slice::from_ref(&a), t0);
        d.record("main", &[PathBuf::from("/x/c.png")], t0);
        assert!(!d.take("main", &a, t0), "replaced by the newer drop");
    }

    #[test]
    fn reads_the_four_picture_types() {
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0];
        let jpeg = [0xff, 0xd8, 0xff, 0xe0, 0];
        let gif = *b"GIF89a\0\0";
        let webp = *b"RIFF\0\0\0\0WEBPVP8 ";
        for (name, bytes) in [
            ("a.png", &png[..]),
            ("a.jpg", &jpeg[..]),
            ("a.gif", &gif[..]),
            ("a.webp", &webp[..]),
        ] {
            let path = temp(name, bytes);
            assert_eq!(read_picture(&path).unwrap(), bytes, "{name}");
        }
    }

    #[test]
    fn refuses_other_content_whatever_the_name() {
        let path = temp("fake.png", b"<svg xmlns='http://www.w3.org/2000/svg'/>");
        assert!(read_picture(&path).is_err());
        let path = temp("empty.png", b"");
        assert!(read_picture(&path).is_err());
        assert!(read_picture(&std::env::temp_dir()).is_err());
        assert!(read_picture(Path::new("/nonexistent/nomailer/x.png")).is_err());
    }
}
