//! Dragging messages and attachments out of the window as files (card
//! p4-20; "P4: files in and out" in the architecture document).
//!
//! A page cannot start a file drag in WKWebView or WebView2, so the UI asks the
//! shell, which writes the files to a private temporary folder and starts a
//! native drag session of them with the `drag` crate. Nothing here reads a
//! path from the UI. The temporary folders of earlier drags are removed when a
//! new one starts, once they are an hour old, since the receiving program may
//! still be copying.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use nomailer_core::attachment::{extract, safe_file_name};
use nomailer_core::export::eml_file_name;
use nomailer_core::message::render;
use nomailer_core::model::EmailId;
use tauri::{State, WebviewWindow};

use crate::commands::{block_on, blocking};
use crate::mail::{self, App};

/// Most messages dragged at once.
const MAX_MESSAGES: usize = 50;
/// How long a dragged file is kept.
const KEEP: Duration = Duration::from_secs(60 * 60);

fn root() -> PathBuf {
    std::env::temp_dir().join("nomailer-drag")
}

/// Removes the folders of earlier drags that are old enough.
fn clean(root: &Path) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return;
    };
    for entry in entries.flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| SystemTime::now().duration_since(t).ok())
            .is_some_and(|age| age > KEEP);
        if old {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// A new folder for one drag.
fn fresh_dir() -> Result<PathBuf, String> {
    let root = root();
    clean(&root);
    let mut tag = [0_u8; 8];
    // The time and the process make the name unguessable enough for a
    // private folder in the user's own temporary directory.
    let now = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    tag.copy_from_slice(&(now as u64 ^ u64::from(std::process::id())).to_le_bytes());
    let dir = root.join(tag.iter().map(|b| format!("{b:02x}")).collect::<String>());
    std::fs::create_dir_all(&dir).map_err(|e| format!("Cannot prepare the files: {e}"))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
    }
    Ok(dir)
}

/// A file name not yet taken in `dir`: `a.eml`, `a 2.eml`, `a 3.eml`…
fn unique_name(dir: &Path, name: &str) -> String {
    if !dir.join(name).exists() {
        return name.to_owned();
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s, format!(".{e}")),
        None => (name, String::new()),
    };
    (2..)
        .map(|n| format!("{stem} {n}{ext}"))
        .find(|candidate| !dir.join(candidate).exists())
        .unwrap_or_else(|| name.to_owned())
}

/// Writes the files and starts the native drag on the main thread.
fn start(window: &WebviewWindow, paths: Vec<PathBuf>) -> Result<(), String> {
    if paths.is_empty() {
        return Err("There is nothing to drag.".into());
    }
    let target = window.clone();
    window
        .run_on_main_thread(move || {
            let icon = drag::Image::Raw(include_bytes!("../icons/32x32.png").to_vec());
            // On Linux the drag starts from the GTK window, not the webview window.
            #[cfg(target_os = "linux")]
            let target = match target.gtk_window() {
                Ok(gtk) => gtk,
                Err(e) => {
                    crate::logging::warn("drag", &format!("could not start a drag: {e}"));
                    return;
                }
            };
            let result = drag::start_drag(
                &target,
                drag::DragItem::Files(paths),
                icon,
                |_, _| {},
                drag::Options::default(),
            );
            if let Err(e) = result {
                crate::logging::warn("drag", &format!("could not start a drag: {e}"));
            }
        })
        .map_err(|e| format!("Cannot start the drag: {e}"))
}

/// Starts dragging stored messages out as `.eml` files.
#[tauri::command]
pub async fn drag_messages(
    app: State<'_, Arc<App>>,
    window: WebviewWindow,
    email_ids: Vec<i64>,
) -> Result<(), String> {
    let app = Arc::clone(&app);
    let paths = blocking(move || {
        if email_ids.is_empty() || email_ids.len() > MAX_MESSAGES {
            return Err(format!(
                "Drag between 1 and {MAX_MESSAGES} messages at a time."
            ));
        }
        let dir = fresh_dir()?;
        let mut paths = Vec::new();
        for id in email_ids {
            let raw = block_on(mail::raw(&app, EmailId(id)))?;
            let subject = render(&raw).subject.unwrap_or_default();
            let name = unique_name(&dir, &eml_file_name(&subject));
            let path = dir.join(name);
            crate::files::write_untrusted(&path, &raw)
                .map_err(|e| format!("Cannot prepare the file: {e}"))?;
            paths.push(path);
        }
        Ok(paths)
    })
    .await?;
    start(&window, paths)
}

/// Starts dragging one attachment of a stored message out as a file. Programs
/// and scripts are dragged like any other file: dragging saves, it never
/// opens.
#[tauri::command]
pub async fn drag_attachment(
    app: State<'_, Arc<App>>,
    window: WebviewWindow,
    email_id: i64,
    index: usize,
) -> Result<(), String> {
    crate::windows::own_message(window.label(), email_id)?;
    let app = Arc::clone(&app);
    let path = blocking(move || {
        let raw = block_on(mail::raw(&app, EmailId(email_id)))?;
        let (info, bytes) = extract(&raw, index).ok_or("The attachment no longer exists.")?;
        let dir = fresh_dir()?;
        let path = dir.join(safe_file_name(&info.name));
        crate::files::write_untrusted(&path, &bytes)
            .map_err(|e| format!("Cannot prepare the file: {e}"))?;
        Ok(path)
    })
    .await?;
    start(&window, vec![path])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_do_not_collide_in_a_folder() {
        let dir = fresh_dir().unwrap();
        std::fs::write(dir.join("Report.eml"), b"x").unwrap();
        assert_eq!(unique_name(&dir, "Other.eml"), "Other.eml");
        assert_eq!(unique_name(&dir, "Report.eml"), "Report 2.eml");
        std::fs::write(dir.join("Report 2.eml"), b"x").unwrap();
        assert_eq!(unique_name(&dir, "Report.eml"), "Report 3.eml");
        std::fs::write(dir.join("noext"), b"x").unwrap();
        assert_eq!(unique_name(&dir, "noext"), "noext 2");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
