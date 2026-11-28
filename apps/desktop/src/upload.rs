//! Uploading local mail to the server (card ux-41, D51, slice 5): the
//! durable import job of D30, with folders on this computer as its source
//! instead of a PST file. The job uploads each message with its keywords
//! and received time, skips one whose `Message-ID` and size the target
//! folder already holds, resumes after a restart, and reports counts per
//! folder in Settings, Import data files. Local copies are deleted only after the
//! server confirmed their upload, unless the user keeps them.
//!
//! Log lines carry counts only; folder names and message content are never
//! logged.

use std::collections::HashMap;
use std::sync::Arc;

use nomailer_core::backend::import::MailImport as _;
use nomailer_core::backend::mail::{MailboxRole, RemoteEmailId};
use nomailer_core::import::{
    self, FolderKind, ImportControl, ImportJob, ImportJobId, ImportSource, ImportStore, ItemState,
    JobState, NewImportJob, RunEnd, SourceFolder, SourceItem, SourceMessage,
};
use nomailer_core::model::{AccountId, EmailId, Mailbox, MailboxId, on_computer};
use nomailer_core::shell::{Clock, Store};
use serde::Serialize;
use tauri::{AppHandle, Manager};

use crate::import::Imports;
use crate::mail::{self, App, store_error};
use crate::platform::SystemClock;

/// Prefix of the locator of an upload job, followed by `keep` or `move`.
pub const LOCATOR: &str = "upload:";

/// Key of a source folder: a local folder by local id.
const FOLDER: &str = "folder:";
/// Key of a source folder made of chosen local messages, by local id.
const EMAILS: &str = "emails:";
/// Key of the top folder of an upload of everything on this computer; it
/// holds no messages of its own.
const ROOT: &str = "root";

/// The name of the server folder that receives local folders without a
/// counterpart there when everything is uploaded.
const ALL_TARGET: &str = "On this computer";

/// Local messages as the source of an import job.
struct LocalSource<'a> {
    app: &'a App,
    account: AccountId,
    /// The target folder (local id) of each source folder key.
    targets: HashMap<String, MailboxId>,
    /// The source folder key of each listed item.
    folder_of: HashMap<String, String>,
}

impl LocalSource<'_> {
    fn local_remote_ids(&self, key: &str) -> Result<Vec<RemoteEmailId>, String> {
        let store = &self.app.store;
        let failed = |_| "the local store failed".to_owned();
        if key == ROOT {
            return Ok(Vec::new());
        }
        if let Some(id) = key.strip_prefix(FOLDER) {
            let id = MailboxId(id.parse().map_err(|_| "unknown folder".to_owned())?);
            return Ok(store
                .remote_ids_in_mailbox(id)
                .map_err(failed)?
                .into_iter()
                .filter(|r| on_computer(&r.0))
                .collect());
        }
        if let Some(list) = key.strip_prefix(EMAILS) {
            let mut out = Vec::new();
            for id in list.split(',').filter_map(|i| i.parse().ok()) {
                if let Some(l) = store.email_locator(EmailId(id)).map_err(failed)?
                    && l.account == self.account
                    && on_computer(&l.remote_id.0)
                {
                    out.push(l.remote_id);
                }
            }
            return Ok(out);
        }
        Err("unknown folder".into())
    }

    /// Whether the target folder of `key` already holds a server message
    /// with this `Message-ID` and size.
    fn already_there(&self, key: &str, message_id: &str, size: u64) -> bool {
        let store = &self.app.store;
        let Some(target) = self
            .folder_of
            .get(key)
            .and_then(|f| self.targets.get(f))
            .and_then(|t| store.mailbox(*t).ok().flatten())
        else {
            return false;
        };
        let Ok(found) = store.emails_by_message_id(self.account, message_id) else {
            return false;
        };
        found.into_iter().any(|e| {
            let in_target = store
                .email_mailboxes(e)
                .is_ok_and(|m| m.contains(&target.remote_id));
            let same_size = store
                .email_locator(e)
                .ok()
                .flatten()
                .and_then(|l| {
                    store
                        .samples_by_remote(self.account, &[l.remote_id])
                        .ok()?
                        .pop()
                })
                .is_some_and(|s| s.size == size);
            in_target && same_size
        })
    }
}

impl ImportSource for LocalSource<'_> {
    fn items(&mut self, folder: &str) -> Result<Vec<String>, String> {
        let keys: Vec<String> = self
            .local_remote_ids(folder)?
            .into_iter()
            .map(|r| r.0)
            .collect();
        for k in &keys {
            self.folder_of.insert(k.clone(), folder.to_owned());
        }
        Ok(keys)
    }

    fn read(&mut self, item: &str) -> SourceItem {
        let store = &self.app.store;
        let remote = RemoteEmailId(item.to_owned());
        let Ok(Some(email)) = store.email_by_remote(self.account, &remote) else {
            return SourceItem::Skip("no longer on this computer".into());
        };
        let Ok(Some(raw)) = store.raw_body(email) else {
            return SourceItem::Failed("no local copy".into());
        };
        let Ok(Some(row)) = store.email(email) else {
            return SourceItem::Skip("no longer on this computer".into());
        };
        let sample = store
            .samples_by_remote(self.account, std::slice::from_ref(&remote))
            .ok()
            .and_then(|mut s| s.pop());
        let size = sample.as_ref().map_or(raw.len() as u64, |s| s.size);
        let message_id = sample.and_then(|s| s.message_id);
        if self.folder_of.is_empty() {
            // A resumed job lists nothing again: find the item's folder.
            for key in self.targets.keys().cloned().collect::<Vec<_>>() {
                if let Ok(ids) = self.local_remote_ids(&key) {
                    for id in ids {
                        self.folder_of.insert(id.0, key.clone());
                    }
                }
            }
        }
        if let Some(id) = &message_id
            && self.already_there(item, id, size)
        {
            return SourceItem::Skip("already on the server".into());
        }
        SourceItem::Mail(SourceMessage {
            raw,
            // A message without an id gets one that is the same every time
            // it is read, so a retried upload is noticed.
            message_id: message_id
                .unwrap_or_else(|| format!("local.{}@upload.nomailer.invalid", email.0)),
            keywords: row.keywords.iter().map(|k| k.as_str().to_owned()).collect(),
            received_at: row.received_at,
            left_out: Vec::new(),
        })
    }
}

/// The server folder (local id) a job folder uploads into: the one the
/// job recorded for it.
fn targets_of(app: &App, job: &ImportJob) -> HashMap<String, MailboxId> {
    let mailboxes = app.store.mailboxes(job.account).unwrap_or_default();
    app.store
        .import_folders(job.id)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|f| {
            let remote = f.mailbox?;
            let local = mailboxes.iter().find(|m| m.remote_id == remote)?.id;
            Some((f.key, local))
        })
        .collect()
}

/// Runs an upload job (called by the import thread) and then deletes the
/// local copies the server confirmed, unless they are kept.
pub(crate) fn work(
    app: &App,
    job: &ImportJob,
    mode: &str,
    control: &impl ImportControl,
) -> Result<RunEnd, String> {
    let pause = |why: &str| {
        let _ = app.store.set_import_job_state(
            job.id,
            JobState::Paused,
            Some(why),
            SystemClock.now_unix_millis(),
        );
        Err(why.to_owned())
    };
    let end = tauri::async_runtime::handle().block_on(async {
        let mut backend = match mail::connect_account(app, job.account).await {
            Ok(b) => b,
            Err(e) => return pause(&e.message),
        };
        let mut source = LocalSource {
            app,
            account: job.account,
            targets: targets_of(app, job),
            folder_of: HashMap::new(),
        };
        import::run(
            &mut backend,
            &app.store,
            &mut source,
            &SystemClock,
            control,
            job.id,
        )
        .await
        .map_err(|e| store_error(&e))
    });
    if mode != "keep" {
        remove_uploaded(app, job);
    }
    end
}

/// Deletes the local copies of the job's messages the server confirmed.
fn remove_uploaded(app: &App, job: &ImportJob) {
    let mut confirmed: Vec<EmailId> = Vec::new();
    for folder in app.store.import_folders(job.id).unwrap_or_default() {
        for item in app
            .store
            .import_items(folder.id, ItemState::Done, usize::MAX)
            .unwrap_or_default()
        {
            if let Ok(Some(email)) = app
                .store
                .email_by_remote(job.account, &RemoteEmailId(item.key))
            {
                confirmed.push(email);
            }
        }
    }
    match app.store.delete_local_emails(job.account, &confirmed) {
        Ok(n) if n > 0 => crate::logging::info(
            "upload",
            &format!("job {}: {n} local copies removed after upload", job.id.0),
        ),
        Ok(_) => {}
        Err(e) => crate::logging::warn(
            "upload",
            &format!("job {}: local copies kept: {}", job.id.0, store_error(&e)),
        ),
    }
}

/// What to upload.
pub enum Source {
    /// One local folder (its subfolders are uploaded on their own).
    Folder(MailboxId),
    /// Chosen local messages, for example dragged onto a server folder.
    Emails(Vec<EmailId>),
}

fn server_folder(app: &App, account: AccountId, id: MailboxId) -> Result<Mailbox, String> {
    let m = app
        .store
        .mailbox(id)
        .map_err(|e| store_error(&e))?
        .ok_or("That folder no longer exists.")?;
    if m.account != account || m.local || m.remote_id.0.starts_with("local:") {
        return Err("Choose a folder on the server of the same account.".into());
    }
    Ok(m)
}

/// Whether the account's server can take uploaded messages.
fn check_supported(app: &App, account: AccountId) -> Result<(), String> {
    let supported = tauri::async_runtime::handle()
        .block_on(async {
            mail::connect_account(app, account)
                .await
                .map(|b| b.import_supported())
        })
        .map_err(|e| e.message)?;
    if supported {
        Ok(())
    } else {
        Err("This account's server cannot take uploaded messages.".into())
    }
}

/// Starts an upload of `source` into the server folder `target` (card
/// ux-41, D51, slice 5). Returns the job's id; progress follows as the
/// import job's.
///
/// # Errors
///
/// Fails when another import or upload is unfinished, the folders are not
/// a local source and a server folder of the account, the server cannot
/// take messages, or the store fails.
pub fn start(
    app: &Arc<App>,
    imports: &Arc<Imports>,
    handle: &AppHandle,
    account: AccountId,
    source: &Source,
    target: MailboxId,
    keep_copy: bool,
) -> Result<i64, String> {
    check_supported(app, account)?;
    let job = prepare(app, account, source, target, keep_copy)?;
    crate::import::spawn(Arc::clone(app), Arc::clone(imports), handle.clone(), job)?;
    Ok(job.0)
}

/// Creates the job of [`start`] without running it.
pub(crate) fn prepare(
    app: &App,
    account: AccountId,
    source: &Source,
    target: MailboxId,
    keep_copy: bool,
) -> Result<ImportJobId, String> {
    let target = server_folder(app, account, target)?;
    let (key, name, items) = match source {
        Source::Folder(id) => {
            let folder = app
                .store
                .mailbox(*id)
                .map_err(|e| store_error(&e))?
                .filter(|m| m.account == account && m.local)
                .ok_or("Choose a folder on this computer.")?;
            (
                format!("{FOLDER}{}", id.0),
                folder.name,
                folder.total.unwrap_or(0),
            )
        }
        Source::Emails(ids) => {
            let local: Vec<String> = ids
                .iter()
                .filter(|e| {
                    app.store
                        .email_locator(**e)
                        .ok()
                        .flatten()
                        .is_some_and(|l| l.account == account && on_computer(&l.remote_id.0))
                })
                .map(|e| e.0.to_string())
                .collect();
            if local.is_empty() {
                return Err("Choose messages on this computer.".into());
            }
            let count = u32::try_from(local.len()).unwrap_or(u32::MAX);
            (
                format!("{EMAILS}{}", local.join(",")),
                target.name.clone(),
                count,
            )
        }
    };
    let folders = [SourceFolder {
        key,
        parent: None,
        name: target.name.clone(),
        items,
        selected: true,
        kind: FolderKind::Mail,
    }];
    let job = create(app, account, &name, &target.name, &folders, keep_copy)?;
    // The job's one folder is the server folder the user chose.
    let created = app.store.import_folders(job).map_err(|e| store_error(&e))?;
    let first = created.first().ok_or("The upload has no folder.")?;
    app.store
        .set_import_folder_mailbox(first.id, &target.remote_id)
        .map_err(|e| store_error(&e))?;
    Ok(job)
}

pub(crate) fn create(
    app: &App,
    account: AccountId,
    name: &str,
    target: &str,
    folders: &[SourceFolder],
    keep_copy: bool,
) -> Result<ImportJobId, String> {
    let (_, bytes) = app
        .store
        .local_mail_usage(account)
        .map_err(|e| store_error(&e))?;
    import::create_job(
        &app.store,
        SystemClock.now_unix_millis(),
        &NewImportJob {
            account,
            locator: format!("{LOCATOR}{}", if keep_copy { "keep" } else { "move" }),
            name: name.to_owned(),
            size: bytes,
            fingerprint: "local".into(),
            target: target.to_owned(),
            calendar_target: None,
            contacts_target: None,
        },
        folders,
    )
    .map_err(|e| match e {
        import::ImportError::Store(e) => store_error(&e),
        import::ImportError::Invalid(why) => why,
    })
}

/// Uploads everything on this computer after a switch where the user chose
/// so (D51, "Choice at the switch"), once the new server's folders are
/// listed: each local folder into the server folder with the role it had,
/// the others into a new server folder "On this computer". Local copies go
/// once confirmed. Tried again after the next sync while another import
/// runs.
pub fn start_pending(app: &App, account: AccountId) {
    if !app.settings.get().pending_uploads.contains(&account.0) {
        return;
    }
    let Some(handle) = app.handle.get() else {
        return;
    };
    let result = (|| -> Result<i64, String> {
        let mailboxes = app.store.mailboxes(account).map_err(|e| store_error(&e))?;
        let root = mailboxes
            .iter()
            .find(|m| m.remote_id.0 == nomailer_core::model::ON_COMPUTER_ROOT)
            .ok_or("Nothing is on this computer.")?;
        let server_role = |role: MailboxRole| {
            mailboxes
                .iter()
                .find(|m| !m.local && m.role == Some(role))
                .map(|m| m.remote_id.clone())
        };
        let inbox =
            server_role(MailboxRole::Inbox).ok_or("The server's folders are not listed yet.")?;
        let locals: Vec<&Mailbox> = mailboxes
            .iter()
            .filter(|m| m.local && m.parent.as_ref() == Some(&root.remote_id))
            .filter(|m| m.total.unwrap_or(0) > 0)
            .collect();
        if locals.is_empty() {
            return Err("Nothing is on this computer.".into());
        }
        let mut folders = vec![SourceFolder {
            key: ROOT.into(),
            parent: None,
            name: ALL_TARGET.into(),
            items: 0,
            selected: false,
            kind: FolderKind::Mail,
        }];
        folders.extend(locals.iter().map(|m| SourceFolder {
            key: format!("{FOLDER}{}", m.id.0),
            parent: Some(ROOT.into()),
            name: m.name.clone(),
            items: m.total.unwrap_or(0),
            selected: true,
            kind: FolderKind::Mail,
        }));
        let job = create(app, account, ALL_TARGET, ALL_TARGET, &folders, false)?;
        let created = app.store.import_folders(job).map_err(|e| store_error(&e))?;
        let mut all_placed = true;
        for f in &created {
            let Some(local) = locals
                .iter()
                .find(|m| f.key == format!("{FOLDER}{}", m.id.0))
            else {
                continue;
            };
            match local.local_role.and_then(server_role) {
                Some(remote) => app
                    .store
                    .set_import_folder_mailbox(f.id, &remote)
                    .map_err(|e| store_error(&e))?,
                None => all_placed = false,
            }
        }
        if all_placed && let Some(top) = created.iter().find(|f| f.key == ROOT) {
            // Holds no messages and every folder has its place: no server
            // folder is created for it.
            app.store
                .set_import_folder_mailbox(top.id, &inbox)
                .map_err(|e| store_error(&e))?;
        }
        let app_arc = Arc::clone(&*handle.state::<Arc<App>>());
        let imports = Arc::clone(&*handle.state::<Arc<Imports>>());
        crate::import::spawn(app_arc, imports, handle.clone(), job)?;
        Ok(job.0)
    })();
    match result {
        Ok(job) => {
            let _ = app
                .settings
                .update(|s| s.pending_uploads.retain(|a| *a != account.0));
            crate::logging::info(
                "upload",
                &format!(
                    "account {}: upload of local mail started (job {job})",
                    account.0
                ),
            );
        }
        Err(why) => crate::logging::debug(
            "upload",
            &format!("account {}: upload of local mail waits: {why}", account.0),
        ),
    }
}

/// Local mail of an account and what a switch left to report.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalStatus {
    pub count: u32,
    pub bytes: u64,
    /// Local messages that are also on the server (D51, "Duplicates");
    /// counted once the server's folders are complete.
    pub duplicates: u32,
    /// Held keyword changes still waiting for their message.
    pub held_waiting: u32,
    /// Held keyword changes whose message never appeared.
    pub held_dropped: u32,
    /// An upload of everything waits for the first sync.
    pub upload_pending: bool,
}

/// The account's local mail and held changes, for Settings and the folder
/// pane.
///
/// # Errors
///
/// Fails if the store does.
pub fn status(app: &App, account: AccountId) -> Result<LocalStatus, String> {
    let (count, bytes) = app
        .store
        .local_mail_usage(account)
        .map_err(|e| store_error(&e))?;
    let complete = nomailer_core::account_change::folders_complete(&app.store, account)
        .map_err(|e| store_error(&e))?;
    let duplicates = if complete && count > 0 {
        app.store
            .local_duplicates(account)
            .map_err(|e| store_error(&e))?
            .len()
    } else {
        0
    };
    let held = app
        .store
        .held_changes(account)
        .map_err(|e| store_error(&e))?;
    let dropped = held.iter().filter(|h| h.dropped).count();
    Ok(LocalStatus {
        count,
        bytes,
        duplicates: u32::try_from(duplicates).unwrap_or(u32::MAX),
        held_waiting: u32::try_from(held.len() - dropped).unwrap_or(u32::MAX),
        held_dropped: u32::try_from(dropped).unwrap_or(u32::MAX),
        upload_pending: app.settings.get().pending_uploads.contains(&account.0),
    })
}

/// Deletes the local copies of messages the server also holds, after the
/// user confirmed the count (D51, "Duplicates"). Returns how many went.
///
/// # Errors
///
/// Fails if the store does.
pub fn remove_duplicates(app: &App, account: AccountId) -> Result<u32, String> {
    if !nomailer_core::account_change::folders_complete(&app.store, account)
        .map_err(|e| store_error(&e))?
    {
        return Err(
            "The server's folders are still downloading. Try again when they are complete.".into(),
        );
    }
    let ids = app
        .store
        .local_duplicates(account)
        .map_err(|e| store_error(&e))?;
    let n = app
        .store
        .delete_local_emails(account, &ids)
        .map_err(|e| store_error(&e))?;
    crate::logging::info(
        "upload",
        &format!("account {}: {n} local duplicates removed", account.0),
    );
    Ok(u32::try_from(n).unwrap_or(u32::MAX))
}

/// Forgets the held changes whose message never appeared, after the user
/// read the notice.
///
/// # Errors
///
/// Fails if the store does.
pub fn dismiss_dropped(app: &App, account: AccountId) -> Result<(), String> {
    let ids: Vec<i64> = app
        .store
        .held_changes(account)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .filter(|h| h.dropped)
        .map(|h| h.id)
        .collect();
    app.store
        .remove_held_changes(&ids)
        .map_err(|e| store_error(&e))
}
