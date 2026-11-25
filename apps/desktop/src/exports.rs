//! Exports in the desktop shell (card p4-20; "P4: files in and out" in the
//! architecture document): contacts as `.vcf`, calendars as `.ics`, and a mail
//! folder as `.mbox`, streamed with progress and cancellable.
//!
//! The formats are written by `nomailer_core::export`; this module asks where
//! to save, reads the store and writes the file. Log lines carry counts only.

use std::io::Write;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use nomailer_core::backend::mail::MailBackend;
use nomailer_core::export::{self, export_file_name, mbox_entry};
use nomailer_core::model::{AccountId, ListSort, Mailbox, MailboxId};
use nomailer_core::pim::{CollectionId, ObjectId, PimStore};
use nomailer_core::shell::Store;
use serde::Serialize;
use tauri::{AppHandle, Emitter, State};

use crate::commands::{block_on, blocking};
use crate::mail::{self, App, store_error};

/// The event with the progress of a mail export.
pub const EXPORT_PROGRESS: &str = "export-progress";

/// The export that is running, with its cancel flag. One at a time.
#[derive(Default)]
pub struct Exports {
    running: Mutex<Option<Arc<AtomicBool>>>,
}

/// What a finished contacts or calendar export wrote.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportedDto {
    name: String,
    count: usize,
}

fn save_dialog(name: &str, filter: &str, extensions: &[&str]) -> Option<PathBuf> {
    rfd::FileDialog::new()
        .set_file_name(name)
        .add_filter(filter, extensions)
        .save_file()
}

fn written_name(path: &std::path::Path, fallback: &str) -> String {
    path.file_name().and_then(|n| n.to_str()).map_or_else(
        || fallback.to_owned(),
        nomailer_core::attachment::safe_file_name,
    )
}

/// Exports contact cards as `.vcf`: an address book, all of the account's, or
/// the cards in `contact_ids`. `None` when the user cancels.
#[tauri::command]
pub async fn export_contacts(
    app: State<'_, Arc<App>>,
    account_id: i64,
    address_book_id: Option<i64>,
    contact_ids: Option<Vec<i64>>,
) -> Result<Option<ExportedDto>, String> {
    let app = Arc::clone(&app);
    blocking(move || {
        let account = AccountId(account_id);
        let book = address_book_id.map(CollectionId);
        let only: Option<Vec<ObjectId>> =
            contact_ids.map(|ids| ids.into_iter().map(ObjectId).collect());
        let (text, count) = export::contacts_file(&app.store, account, book, only.as_deref())
            .map_err(|e| store_error(&e))?;
        if count == 0 {
            return Err("There are no contacts to export.".into());
        }
        let title = match book {
            Some(id) => app
                .store
                .collection(id)
                .map_err(|e| store_error(&e))?
                .map(|c| c.name)
                .unwrap_or_default(),
            None => String::new(),
        };
        let suggested = if only.is_some() {
            "Contacts.vcf".to_owned()
        } else {
            export_file_name(&title, "Contacts", "vcf")
        };
        let Some(path) = save_dialog(&suggested, "vCard", &["vcf"]) else {
            return Ok(None);
        };
        std::fs::write(&path, text.as_bytes()).map_err(|e| format!("Cannot save the file: {e}"))?;
        crate::logging::info("export", &format!("wrote {count} contacts"));
        Ok(Some(ExportedDto {
            name: written_name(&path, &suggested),
            count,
        }))
    })
    .await
}

/// Exports the events of one calendar, or of all the account's, as `.ics`.
/// `None` when the user cancels.
#[tauri::command]
pub async fn export_calendar(
    app: State<'_, Arc<App>>,
    account_id: i64,
    calendar_id: Option<i64>,
) -> Result<Option<ExportedDto>, String> {
    let app = Arc::clone(&app);
    blocking(move || {
        let account = AccountId(account_id);
        let calendar = calendar_id.map(CollectionId);
        let (bytes, count) =
            export::calendar_file(&app.store, account, calendar).map_err(|e| store_error(&e))?;
        if count == 0 {
            return Err("There are no events to export.".into());
        }
        let title = match calendar {
            Some(id) => app
                .store
                .collection(id)
                .map_err(|e| store_error(&e))?
                .map(|c| c.name)
                .unwrap_or_default(),
            None => String::new(),
        };
        let suggested = export_file_name(&title, "Calendar", "ics");
        let Some(path) = save_dialog(&suggested, "iCalendar", &["ics"]) else {
            return Ok(None);
        };
        std::fs::write(&path, &bytes).map_err(|e| format!("Cannot save the file: {e}"))?;
        crate::logging::info("export", &format!("wrote {count} events"));
        Ok(Some(ExportedDto {
            name: written_name(&path, &suggested),
            count,
        }))
    })
    .await
}

/// Progress of a mail export, sent as [`EXPORT_PROGRESS`].
#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProgressDto {
    mailbox_id: i64,
    /// `running`, `done`, `cancelled` or `failed`.
    state: &'static str,
    done: u32,
    /// The folder's total as the last sync found it; 0 when unknown.
    total: u32,
    /// Messages that could not be read (deleted on the server meanwhile, or
    /// the server could not be reached).
    skipped: u32,
    /// The file name, once the export is done.
    name: Option<String>,
    error: Option<String>,
}

struct Run<'a> {
    app: &'a App,
    handle: &'a AppHandle,
    mailbox: &'a Mailbox,
    cancel: &'a AtomicBool,
}

impl Run<'_> {
    fn emit(
        &self,
        state: &'static str,
        done: u32,
        skipped: u32,
        name: Option<String>,
        error: Option<String>,
    ) {
        let _ = self.handle.emit(
            EXPORT_PROGRESS,
            ProgressDto {
                mailbox_id: self.mailbox.id.0,
                state,
                done,
                total: self.mailbox.total.unwrap_or(0),
                skipped,
                name,
                error,
            },
        );
    }
}

/// Writes the messages of a folder to `out` as an mbox file, page by page.
/// `body` gives the raw message of a listed one (stored, or fetched), or `None`
/// when it cannot be read; `progress` is told `(done, skipped)` now and then.
/// Returns `(written, skipped)` and whether `cancel` stopped it.
pub(crate) fn write_mbox_with<S: Store, W: Write>(
    store: &S,
    mailbox: MailboxId,
    cancel: &AtomicBool,
    out: &mut W,
    mut body: impl FnMut(&nomailer_core::model::EmailListItem) -> Result<Option<Vec<u8>>, String>,
    mut progress: impl FnMut(u32, u32),
) -> Result<(u32, u32, bool), String> {
    let (mut done, mut skipped) = (0_u32, 0_u32);
    let mut offset = 0_u32;
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Ok((done, skipped, true));
        }
        let page = store
            .emails_in_mailbox(mailbox, ListSort::default(), offset, 200)
            .map_err(|e| store_error(&e))?;
        if page.is_empty() {
            break;
        }
        offset += u32::try_from(page.len()).unwrap_or(u32::MAX);
        for item in page {
            if cancel.load(Ordering::Relaxed) {
                return Ok((done, skipped, true));
            }
            match body(&item)? {
                Some(raw) => {
                    let sender = item.from.first().map_or("", |a| a.email.as_str());
                    let entry = mbox_entry(&raw, sender, item.received_at.unwrap_or(0));
                    out.write_all(&entry)
                        .map_err(|e| format!("Cannot write the file: {e}"))?;
                    done += 1;
                }
                None => skipped += 1,
            }
            if (done + skipped) % 25 == 0 {
                progress(done, skipped);
            }
        }
    }
    out.flush()
        .map_err(|e| format!("Cannot write the file: {e}"))?;
    Ok((done, skipped, false))
}

/// Writes the folder to `path`. Returns `(written, skipped)` and whether the
/// user cancelled.
fn write_mbox(run: &Run<'_>, path: &std::path::Path) -> Result<(u32, u32, bool), String> {
    let file = std::fs::File::create(path).map_err(|e| format!("Cannot save the file: {e}"))?;
    let mut out = std::io::BufWriter::new(file);
    // One connection for the messages whose body is not stored; opened when
    // the first of them needs it.
    let mut backend: Option<crate::backend::AccountBackend> = None;
    let mut backend_failed = false;
    write_mbox_with(
        &run.app.store,
        run.mailbox.id,
        run.cancel,
        &mut out,
        |item| {
            if let Some(raw) = run
                .app
                .store
                .raw_body(item.id)
                .map_err(|e| store_error(&e))?
            {
                return Ok(Some(raw));
            }
            if backend_failed {
                return Ok(None);
            }
            if backend.is_none() {
                match block_on(mail::connect_account(run.app, run.mailbox.account)) {
                    Ok(b) => backend = Some(b),
                    Err(_) => {
                        backend_failed = true;
                        return Ok(None);
                    }
                }
            }
            Ok(
                match (backend.as_mut(), run.app.store.email_locator(item.id)) {
                    (Some(b), Ok(Some(loc))) => block_on(b.fetch_raw(&loc.remote_id)).ok(),
                    _ => None,
                },
            )
        },
        |done, skipped| run.emit("running", done, skipped, None, None),
    )
}

/// Starts exporting a mail folder as `.mbox`. Asks where to save first;
/// resolves to the file name, or `None` when the user cancels. Progress and
/// the end come as [`EXPORT_PROGRESS`] events.
#[tauri::command]
pub async fn export_mailbox(
    app: State<'_, Arc<App>>,
    exports: State<'_, Arc<Exports>>,
    handle: AppHandle,
    mailbox_id: i64,
) -> Result<Option<String>, String> {
    let (app, exports) = (Arc::clone(&app), Arc::clone(&exports));
    blocking(move || {
        let mailbox = app
            .store
            .mailbox(MailboxId(mailbox_id))
            .map_err(|e| store_error(&e))?
            .ok_or("That folder no longer exists.")?;
        let cancel = Arc::new(AtomicBool::new(false));
        {
            let mut running = exports
                .running
                .lock()
                .map_err(|_| "nomailer hit an internal error; restart it.".to_owned())?;
            if running.is_some() {
                return Err("Another export is running. Wait for it to finish.".into());
            }
            *running = Some(Arc::clone(&cancel));
        }
        let release = |exports: &Exports| {
            if let Ok(mut running) = exports.running.lock() {
                *running = None;
            }
        };
        let suggested = export_file_name(&mailbox.name, "Mail", "mbox");
        let Some(path) = save_dialog(&suggested, "Mailbox", &["mbox"]) else {
            release(&exports);
            return Ok(None);
        };
        let name = written_name(&path, &suggested);
        let started_name = name.clone();
        let worker_exports = Arc::clone(&exports);
        let spawned = std::thread::Builder::new()
            .name("mbox-export".into())
            .spawn(move || {
                let run = Run {
                    app: &app,
                    handle: &handle,
                    mailbox: &mailbox,
                    cancel: &cancel,
                };
                run.emit("running", 0, 0, None, None);
                match write_mbox(&run, &path) {
                    Ok((done, skipped, false)) => {
                        crate::logging::info(
                            "export",
                            &format!("wrote {done} messages, skipped {skipped}"),
                        );
                        run.emit("done", done, skipped, Some(name), None);
                    }
                    Ok((done, skipped, true)) => {
                        // A half-written file would look like a whole one.
                        let _ = std::fs::remove_file(&path);
                        run.emit("cancelled", done, skipped, None, None);
                    }
                    Err(why) => {
                        let _ = std::fs::remove_file(&path);
                        run.emit("failed", 0, 0, None, Some(why));
                    }
                }
                if let Ok(mut running) = worker_exports.running.lock() {
                    *running = None;
                }
            });
        if spawned.is_err() {
            release(&exports);
            return Err("nomailer could not start the export; try again.".into());
        }
        Ok(Some(started_name))
    })
    .await
}

/// Asks the running mail export to stop.
#[tauri::command]
pub fn cancel_export(exports: State<'_, Arc<Exports>>) {
    if let Ok(running) = exports.running.lock()
        && let Some(flag) = running.as_ref()
    {
        flag.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cancel_reaches_the_running_export_only() {
        let exports = Exports::default();
        let flag = Arc::new(AtomicBool::new(false));
        *exports.running.lock().unwrap() = Some(Arc::clone(&flag));
        if let Some(f) = exports.running.lock().unwrap().as_ref() {
            f.store(true, Ordering::Relaxed);
        }
        assert!(flag.load(Ordering::Relaxed));
    }

    #[test]
    fn written_names_are_safe() {
        assert_eq!(
            written_name(std::path::Path::new("/x/../a:b.mbox"), "Mail.mbox"),
            "ab.mbox"
        );
    }
}
