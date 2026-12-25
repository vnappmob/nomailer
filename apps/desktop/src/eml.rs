//! `.eml` files in the desktop shell (card p4-20; "P4: files in and out" in
//! the architecture document): saving a stored message, opening a file in a
//! read-only viewer, and importing the opened message into a folder.
//!
//! The UI never sees a path (invariant 4): an opened file is kept here under a
//! token, with its bytes, and the UI works with the token and the rendered
//! message. Nothing is written to the store until the user imports it. Log
//! lines carry counts and classes only.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nomailer_core::export::eml_file_name;
use nomailer_core::message::render;
use nomailer_core::model::{EmailId, MailboxId};
use serde::Serialize;
use tauri::State;

use crate::commands::{MessageDto, block_on, blocking, message_dto};
use crate::config::{Placement, Stored};
use crate::files;
use crate::import::Imports;
use crate::mail::{self, App};

/// The largest message file opened, in bytes.
pub const MAX_EML_BYTES: u64 = 50 * 1024 * 1024;
/// How many files may be open in viewers at once; the oldest is dropped.
const MAX_OPEN: usize = 8;

struct Opened {
    name: String,
    path: PathBuf,
    raw: Arc<Vec<u8>>,
    order: u64,
}

/// Message files opened in viewers, by token.
#[derive(Default)]
pub struct EmlFiles {
    files: Mutex<HashMap<String, Opened>>,
    next: AtomicU64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenedDto {
    token: String,
    name: String,
    size: u64,
    message: MessageDto,
}

fn is_eml(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("eml"))
}

/// Reads a message file: only `.eml`, only up to [`MAX_EML_BYTES`], and
/// nothing that is not a message (it must have a header block).
fn read_eml(path: &Path) -> Result<Vec<u8>, String> {
    if !is_eml(path) {
        return Err("NoMailer opens message files with the extension .eml.".into());
    }
    let size = std::fs::metadata(path)
        .map_err(|_| "NoMailer cannot read this file.".to_owned())?
        .len();
    if size > MAX_EML_BYTES {
        return Err(format!(
            "This file is larger than {} MB, which is more than NoMailer opens as a message.",
            MAX_EML_BYTES / (1024 * 1024)
        ));
    }
    let raw = std::fs::read(path).map_err(|_| "NoMailer cannot read this file.".to_owned())?;
    if !looks_like_message(&raw) {
        return Err("This file does not look like an email message.".into());
    }
    Ok(raw)
}

/// A message starts with header lines (`Name: value`); a file that does not is
/// not one. This is not a validation, only a guard against opening any file.
fn looks_like_message(raw: &[u8]) -> bool {
    let head = &raw[..raw.len().min(4096)];
    let first = head.split(|b| *b == b'\n').next().unwrap_or(&[]);
    let colon = first.iter().position(|b| *b == b':');
    // A leading mbox separator line is skipped by the readers, not here.
    colon.is_some_and(|c| c > 0 && first[..c].iter().all(|b| b.is_ascii_graphic()))
}

fn file_name(path: &Path) -> String {
    path.file_name().and_then(|n| n.to_str()).map_or_else(
        || "message.eml".to_owned(),
        nomailer_core::attachment::safe_file_name,
    )
}

impl EmlFiles {
    fn insert(&self, path: &Path, raw: Vec<u8>) -> Result<(String, Arc<Vec<u8>>), String> {
        let mut files = self
            .files
            .lock()
            .map_err(|_| "NoMailer hit an internal error; restart it.".to_owned())?;
        while files.len() >= MAX_OPEN {
            let Some(oldest) = files
                .iter()
                .min_by_key(|(_, o)| o.order)
                .map(|(k, _)| k.clone())
            else {
                break;
            };
            files.remove(&oldest);
        }
        let order = self.next.fetch_add(1, Ordering::Relaxed);
        let token = format!("eml-{}-{order}", std::process::id());
        let raw = Arc::new(raw);
        files.insert(
            token.clone(),
            Opened {
                name: file_name(path),
                path: path.to_path_buf(),
                raw: Arc::clone(&raw),
                order,
            },
        );
        Ok((token, raw))
    }

    fn get(&self, token: &str) -> Result<(String, PathBuf, Arc<Vec<u8>>), String> {
        let files = self
            .files
            .lock()
            .map_err(|_| "NoMailer hit an internal error; restart it.".to_owned())?;
        files
            .get(token)
            .map(|o| (o.name.clone(), o.path.clone(), Arc::clone(&o.raw)))
            .ok_or_else(|| "This message file is no longer open. Open it again.".to_owned())
    }

    /// Opens the file at `path` in a viewer, under the remote-image
    /// settings (D52: the policy and the trust list; a file is in no folder).
    pub fn open_path(
        &self,
        path: &Path,
        settings: &Stored,
        text_links: bool,
    ) -> Result<OpenedDto, String> {
        let raw = read_eml(path)?;
        let size = raw.len() as u64;
        let (token, raw) = self.insert(path, raw)?;
        crate::logging::info("eml", &format!("opened a message file of {size} bytes"));
        Ok(OpenedDto {
            token,
            name: file_name(path),
            size,
            message: shown_dto(settings, &raw, false, text_links),
        })
    }

    /// Lets the user pick a file and opens it; `None` when the user cancels.
    pub fn pick(&self, settings: &Stored, text_links: bool) -> Result<Option<OpenedDto>, String> {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Message", &["eml"])
            .pick_file()
        else {
            return Ok(None);
        };
        self.open_path(&path, settings, text_links).map(Some)
    }

    /// The message again, with its remote images shown when asked and the
    /// policy allows it ("Show images" on a file is not remembered).
    pub fn render(
        &self,
        token: &str,
        show_images: bool,
        settings: &Stored,
        text_links: bool,
    ) -> Result<MessageDto, String> {
        let (_, _, raw) = self.get(token)?;
        Ok(shown_dto(settings, &raw, show_images, text_links))
    }

    /// Saves or opens an attachment of the open message.
    pub fn attachment(
        &self,
        token: &str,
        index: usize,
        open: bool,
    ) -> Result<Option<String>, String> {
        let (_, _, raw) = self.get(token)?;
        files::save_or_open(&raw, index, open)
    }

    /// Writes a copy of the opened message where the user chooses.
    pub fn save_copy(&self, token: &str) -> Result<Option<String>, String> {
        let (name, _, raw) = self.get(token)?;
        save_bytes(&raw, &name)
    }

    pub fn close(&self, token: &str) {
        if let Ok(mut files) = self.files.lock() {
            files.remove(token);
        }
    }

    /// The path and size the import job records for an opened message.
    pub fn source(&self, token: &str) -> Result<(PathBuf, Arc<Vec<u8>>), String> {
        let (_, path, raw) = self.get(token)?;
        Ok((path, raw))
    }
}

/// Asks where to save `raw` as `.eml` (suggesting `name`) and writes it.
/// Resolves to the file name used, or `None` when the user cancels.
pub fn save_bytes(raw: &[u8], name: &str) -> Result<Option<String>, String> {
    let Some(path) = rfd::FileDialog::new()
        .set_file_name(name)
        .add_filter("Message", &["eml"])
        .save_file()
    else {
        return Ok(None);
    };
    crate::files::write_untrusted(&path, raw).map_err(|e| format!("Cannot save the file: {e}"))?;
    Ok(Some(file_name(&path)))
}

/// Saves a stored message as `.eml`, named after its subject.
pub fn save_stored(raw: &[u8]) -> Result<Option<String>, String> {
    let subject = render(raw).subject.unwrap_or_default();
    save_bytes(raw, &eml_file_name(&subject))
}

/// The fingerprint a job records for a message file: its length and a hash
/// of its bytes, so a resumed job notices a changed file.
pub fn fingerprint(raw: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in raw {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

/// A message file rendered under the remote-image settings; with
/// `text_links`, addresses in its text become links (card ux-140).
fn shown_dto(settings: &Stored, raw: &[u8], show_images: bool, text_links: bool) -> MessageDto {
    let shown =
        crate::mail::render_under(settings, raw, Placement::default(), show_images, text_links);
    message_dto(shown, settings.remote_images.name())
}

// ---- commands ----------------------------------------------------------------------

type AppState<'a> = State<'a, Arc<crate::mail::App>>;

type Files<'a> = State<'a, Arc<EmlFiles>>;

/// Lets the user pick a message file and opens it in a viewer. `None` when
/// the user cancels.
#[tauri::command]
pub async fn eml_pick(
    files: Files<'_>,
    app: AppState<'_>,
    text_links: Option<bool>,
) -> Result<Option<OpenedDto>, String> {
    let files = Arc::clone(&files);
    let settings = app.settings.get();
    blocking(move || files.pick(&settings, text_links.unwrap_or(false))).await
}

/// Opens a message file the user dropped on the window. The path comes from
/// the shell's own drop event through the bridge, never from page content.
#[tauri::command]
pub async fn eml_open_path(
    files: Files<'_>,
    app: AppState<'_>,
    path: String,
    text_links: Option<bool>,
) -> Result<OpenedDto, String> {
    let files = Arc::clone(&files);
    let settings = app.settings.get();
    blocking(move || files.open_path(Path::new(&path), &settings, text_links.unwrap_or(false)))
        .await
}

#[tauri::command]
pub async fn eml_render(
    files: Files<'_>,
    app: AppState<'_>,
    token: String,
    show_images: bool,
    text_links: Option<bool>,
) -> Result<MessageDto, String> {
    let files = Arc::clone(&files);
    let settings = app.settings.get();
    blocking(move || files.render(&token, show_images, &settings, text_links.unwrap_or(false)))
        .await
}

#[tauri::command]
pub async fn eml_attachment(
    files: Files<'_>,
    token: String,
    index: usize,
    open: bool,
) -> Result<Option<String>, String> {
    let files = Arc::clone(&files);
    blocking(move || files.attachment(&token, index, open)).await
}

#[tauri::command]
pub async fn eml_save_copy(files: Files<'_>, token: String) -> Result<Option<String>, String> {
    let files = Arc::clone(&files);
    blocking(move || files.save_copy(&token)).await
}

#[tauri::command]
pub fn eml_close(files: Files<'_>, token: String) {
    files.close(&token);
}

/// Imports an opened message file into a folder of an account.
#[tauri::command]
pub async fn eml_import(
    app: State<'_, Arc<App>>,
    imports: State<'_, Arc<Imports>>,
    files: Files<'_>,
    handle: tauri::AppHandle,
    token: String,
    mailbox_id: i64,
) -> Result<crate::import::EmlImportDto, String> {
    let (app, imports, files) = (Arc::clone(&app), Arc::clone(&imports), Arc::clone(&files));
    blocking(move || {
        let (path, raw) = files.source(&token)?;
        crate::import::import_eml(&app, &imports, &handle, &path, &raw, MailboxId(mailbox_id))
    })
    .await
}

/// Saves a stored message as `.eml` where the user chooses. Resolves to the
/// file name, or `None` when the user cancels.
#[tauri::command]
pub async fn save_eml(
    webview: tauri::Webview,
    app: State<'_, Arc<App>>,
    email_id: i64,
) -> Result<Option<String>, String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let app = Arc::clone(&app);
    blocking(move || {
        let raw = block_on(mail::raw(&app, EmailId(email_id)))?;
        save_stored(&raw)
    })
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str, content: &[u8]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nomailer-eml-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(name);
        std::fs::write(&path, content).unwrap();
        path
    }

    const MESSAGE: &[u8] =
        b"From: a@example.test\r\nTo: b@example.test\r\nSubject: Hello\r\n\r\nBody\r\n";

    #[test]
    fn a_message_file_opens_under_a_token_and_closes() {
        let files = EmlFiles::default();
        let path = temp("hello.eml", MESSAGE);
        let opened = files.open_path(&path, &Stored::default(), false).unwrap();
        assert_eq!(opened.name, "hello.eml");
        assert_eq!(opened.size, MESSAGE.len() as u64);
        assert!(opened.token.starts_with("eml-"));
        assert!(
            files
                .render(&opened.token, true, &Stored::default(), false)
                .is_ok()
        );
        files.close(&opened.token);
        assert!(
            files
                .render(&opened.token, false, &Stored::default(), false)
                .is_err()
        );
    }

    #[test]
    fn other_files_are_refused() {
        let files = EmlFiles::default();
        assert!(
            files
                .open_path(&temp("a.txt", MESSAGE), &Stored::default(), false)
                .is_err()
        );
        assert!(
            files
                .open_path(
                    &temp("junk.eml", b"\x00\x01 binary"),
                    &Stored::default(),
                    false
                )
                .is_err()
        );
        assert!(
            files
                .open_path(&temp("empty.eml", b""), &Stored::default(), false)
                .is_err()
        );
        assert!(
            files
                .open_path(Path::new("/nonexistent/x.eml"), &Stored::default(), false)
                .is_err()
        );
    }

    #[test]
    fn at_most_eight_files_stay_open_and_the_oldest_goes() {
        let files = EmlFiles::default();
        let path = temp("many.eml", MESSAGE);
        let tokens: Vec<String> = (0..10)
            .map(|_| {
                files
                    .open_path(&path, &Stored::default(), false)
                    .unwrap()
                    .token
            })
            .collect();
        assert!(
            files
                .render(&tokens[0], false, &Stored::default(), false)
                .is_err()
        );
        assert!(
            files
                .render(&tokens[1], false, &Stored::default(), false)
                .is_err()
        );
        assert!(
            files
                .render(&tokens[9], false, &Stored::default(), false)
                .is_ok()
        );
    }

    #[test]
    fn the_fingerprint_follows_the_content() {
        assert_eq!(fingerprint(MESSAGE), fingerprint(MESSAGE));
        assert_ne!(fingerprint(MESSAGE), fingerprint(b"X-Other: 1\r\n\r\n"));
    }
}
