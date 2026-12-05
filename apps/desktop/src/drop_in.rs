//! Pictures dropped on a window from the Finder (card ux-30).
//!
//! The window's own drag-and-drop handler takes every drag that enters it, so
//! the page never sees an HTML5 `drop` for a file. The UI listens to the
//! shell's drop event through the bridge instead (the paths never reach page
//! code, invariant 4) and asks for each picture's bytes here. Only files that
//! start like a PNG, JPEG, GIF or WebP picture are read, up to a size limit.

use std::io::Read;
use std::path::Path;

use crate::commands::blocking;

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

/// The bytes of a picture the user dropped on the window. The path comes from
/// the shell's own drop event through the bridge, never from page content.
#[tauri::command]
pub async fn read_dropped_picture(path: String) -> Result<tauri::ipc::Response, String> {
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
