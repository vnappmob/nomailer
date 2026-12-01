//! Copying a mail folder to another of the user's accounts (card ux-61,
//! D66): the durable import job of D30 with the stored messages of the
//! source account as its source. A message whose content is not stored is
//! fetched from the source server just before its batch and held in memory
//! for that batch only. The source account is never changed. The plan of
//! the job is `nomailer_core::copy`.
//!
//! Log lines carry job ids and counts only; folder names, addresses and
//! message content are never logged.

use std::collections::HashMap;
use std::sync::Arc;

use nomailer_core::backend::import::MailImport as _;
use nomailer_core::backend::mail::{MailBackend as _, MailError, RemoteEmailId};
use nomailer_core::copy;
use nomailer_core::import::{
    self, ImportControl, ImportJob, ImportJobId, ImportSource, ImportStore as _, JobState,
    NewImportJob, RunEnd, RunOptions, SourceError, SourceItem, SourceMessage,
};
use nomailer_core::model::{Account, AccountId, Mailbox, MailboxId};
use nomailer_core::shell::{Clock, Store};
use tauri::AppHandle;

use crate::backend::AccountBackend;
use crate::import::Imports;
use crate::mail::{self, App, store_error};
use crate::platform::SystemClock;

/// Skipped: the message is gone from the source account.
const GONE: &str = "no longer in the source account";

/// The stored messages of the source account, as the source of a copy.
struct CopySource<'a> {
    app: &'a App,
    account: AccountId,
    /// Connected on the first message whose content is not stored.
    backend: Option<AccountBackend>,
    /// Contents fetched for the current batch, or why one could not be.
    fetched: HashMap<String, Result<Vec<u8>, String>>,
}

impl CopySource<'_> {
    fn remote(item: &str) -> RemoteEmailId {
        RemoteEmailId(item.to_owned())
    }

    fn stored_message_id(&self, item: &str) -> Option<String> {
        self.app
            .store
            .samples_by_remote(self.account, &[Self::remote(item)])
            .ok()?
            .pop()?
            .message_id
    }

    async fn fetch(&mut self, item: &str) -> Result<(), SourceError> {
        if self.backend.is_none() {
            match mail::connect_account(self.app, self.account).await {
                Ok(b) => self.backend = Some(b),
                Err(e) if e.transient => return Err(SourceError::Transient),
                Err(e) => {
                    return Err(SourceError::Fatal(format!(
                        "The account the folder is copied from cannot be used: {}",
                        e.message
                    )));
                }
            }
        }
        let Some(backend) = self.backend.as_mut() else {
            return Err(SourceError::Transient);
        };
        let outcome = match backend.fetch_raw(&Self::remote(item)).await {
            Ok(raw) => Ok(raw),
            Err(e) if e.is_transient() => {
                // The connection may be stale: connect again next time.
                self.backend = None;
                return Err(SourceError::Transient);
            }
            Err(MailError::Authentication) => {
                return Err(SourceError::Fatal(
                    "The server of the account the folder is copied from refused the username or password. Check them, then resume the copy.".into(),
                ));
            }
            Err(MailError::NotFound) => Err(GONE.to_owned()),
            Err(_) => Err("could not be downloaded from the source account".to_owned()),
        };
        self.fetched.insert(item.to_owned(), outcome);
        Ok(())
    }
}

impl ImportSource for CopySource<'_> {
    fn items(&mut self, folder: &str) -> Result<Vec<String>, String> {
        let id = copy::parse_folder_key(folder).ok_or("unknown folder")?;
        let store = &self.app.store;
        match store.mailbox(id) {
            Ok(Some(m)) if m.account == self.account => {}
            _ => return Err("the folder is no longer in the source account".into()),
        }
        Ok(store
            .remote_ids_in_mailbox(id)
            .map_err(|_| "the local store failed".to_owned())?
            .into_iter()
            .map(|r| r.0)
            .collect())
    }

    fn message_id(&mut self, item: &str) -> Option<String> {
        self.stored_message_id(item)
    }

    /// Reads each item's content now (stored, or fetched from the source
    /// server), so `read` never depends on the body cache staying put.
    async fn prepare(&mut self, items: &[String]) -> Result<(), SourceError> {
        let store_failed = |_| {
            SourceError::Fatal(
                "NoMailer could not read its local copy of the account the folder is copied from. Resume the copy; if this repeats, save a problem report.".into(),
            )
        };
        self.fetched.retain(|k, _| items.contains(k));
        let store = &self.app.store;
        if store.account(self.account).map_err(store_failed)?.is_none() {
            return Err(SourceError::Fatal(
                "The account the folder was copied from no longer exists. Discard this copy."
                    .into(),
            ));
        }
        for item in items {
            if self.fetched.contains_key(item) {
                continue;
            }
            let store = &self.app.store;
            let Some(email) = store
                .email_by_remote(self.account, &Self::remote(item))
                .map_err(store_failed)?
            else {
                self.fetched.insert(item.clone(), Err(GONE.to_owned()));
                continue;
            };
            if let Some(raw) = store.raw_body(email).map_err(store_failed)? {
                self.fetched.insert(item.clone(), Ok(raw));
                continue;
            }
            self.fetch(item).await?;
        }
        Ok(())
    }

    fn read(&mut self, item: &str) -> SourceItem {
        const STORE: &str = "the local store failed";
        let store = &self.app.store;
        let email = match store.email_by_remote(self.account, &Self::remote(item)) {
            Ok(Some(email)) => email,
            Ok(None) => return SourceItem::Skip(GONE.into()),
            Err(_) => return SourceItem::Failed(STORE.into()),
        };
        let raw = match self.fetched.remove(item) {
            Some(Ok(raw)) => raw,
            Some(Err(class)) if class == GONE => return SourceItem::Skip(class),
            Some(Err(class)) => return SourceItem::Failed(class),
            // `prepare` reads every item first; without it, only the store.
            None => match store.raw_body(email) {
                Ok(Some(raw)) => raw,
                Ok(None) => return SourceItem::Failed("the content is not stored".into()),
                Err(_) => return SourceItem::Failed(STORE.into()),
            },
        };
        let row = match store.email(email) {
            Ok(Some(row)) => row,
            Ok(None) => return SourceItem::Skip(GONE.into()),
            Err(_) => return SourceItem::Failed(STORE.into()),
        };
        let message_id = self
            .stored_message_id(item)
            .or_else(|| nomailer_core::message::identity(&raw).0)
            // The same every time the message is read, so a retried copy
            // of a message without an id is noticed as far as the server
            // lets it be.
            .unwrap_or_else(|| {
                format!("copy.{}.{}@copy.nomailer.invalid", self.account.0, email.0)
            });
        SourceItem::Mail(SourceMessage {
            raw,
            message_id,
            keywords: copy::kept_keywords(row.keywords.iter().map(|k| k.as_str())),
            received_at: row.received_at,
            left_out: Vec::new(),
        })
    }
}

/// Runs a copy job (called by the import thread).
pub(crate) fn work(
    app: &App,
    job: &ImportJob,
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
    let Some((source, parent)) = copy::parse_locator(&job.locator) else {
        return pause("This copy cannot be read. Discard it and start it again.");
    };
    if !matches!(app.store.account(source), Ok(Some(_))) {
        return pause(
            "The account the folder was copied from no longer exists. Discard this copy.",
        );
    }
    tauri::async_runtime::handle().block_on(async {
        let mut backend = match mail::connect_account(app, job.account).await {
            Ok(b) => b,
            Err(e) => return pause(&e.message),
        };
        let mut src = CopySource {
            app,
            account: source,
            backend: None,
            fetched: HashMap::new(),
        };
        import::run_with(
            &mut backend,
            &app.store,
            &mut src,
            &SystemClock,
            control,
            job.id,
            &RunOptions {
                top_parent: parent,
                skip_existing: true,
            },
        )
        .await
        .map_err(|e| store_error(&e))
    })
}

/// An own account (not linked) that provides mail.
fn own_mail_account(app: &App, id: AccountId) -> Option<Account> {
    app.store
        .account(id)
        .ok()
        .flatten()
        .filter(|a| !a.is_linked() && mail::has_mail(app, a.id))
}

/// A server folder of `account` that copies may go into.
fn target_folder(app: &App, account: AccountId, id: MailboxId) -> Result<Mailbox, String> {
    app.store
        .mailbox(id)
        .map_err(|e| store_error(&e))?
        .filter(|m| m.account == account && !m.local && !m.remote_id.0.starts_with("local:"))
        .ok_or_else(|| "Choose a folder on that account's server.".to_owned())
        .and_then(|m| {
            // Rights are known only for shared folders; a folder without them
            // is the user's own.
            let may_create = m.access.as_ref().is_none_or(|a| {
                a.rights
                    .iter()
                    .any(|r| r == nomailer_core::share::mailbox::CREATE_CHILD)
            });
            if may_create {
                Ok(m)
            } else {
                Err("You cannot create folders in that folder. Choose another.".into())
            }
        })
}

/// Checks the copy and creates its job without running it.
///
/// # Errors
///
/// User-facing text when the folder or the target cannot be used, a folder
/// is still being listed, another import is unfinished, or the store fails.
pub(crate) fn prepare(
    app: &App,
    folder: MailboxId,
    subfolders: bool,
    target: AccountId,
    target_parent: Option<MailboxId>,
) -> Result<ImportJobId, String> {
    let source_folder = app
        .store
        .mailbox(folder)
        .map_err(|e| store_error(&e))?
        .ok_or("That folder no longer exists.")?;
    let source = source_folder.account;
    if own_mail_account(app, source).is_none() {
        return Err("Only folders of your own mail accounts can be copied.".into());
    }
    if target == source {
        return Err("Choose another account to copy the folder to.".into());
    }
    if own_mail_account(app, target).is_none() {
        return Err("Choose one of your own mail accounts to copy the folder to.".into());
    }
    let parent = match target_parent {
        Some(id) => Some(target_folder(app, target, id)?.remote_id),
        None => None,
    };
    let mailboxes = app.store.mailboxes(source).map_err(|e| store_error(&e))?;
    let plan = copy::plan(&mailboxes, folder, subfolders).ok_or("That folder no longer exists.")?;
    let listing = copy::incomplete(&mailboxes, &plan, mail::backfills(app, source));
    if !listing.is_empty() {
        return Err(format!(
            "“{}” {} still downloading {} message list. Copy it when the list is complete.",
            listing.join("”, “"),
            if listing.len() == 1 { "is" } else { "are" },
            if listing.len() == 1 { "its" } else { "their" },
        ));
    }
    import::create_job(
        &app.store,
        SystemClock.now_unix_millis(),
        &NewImportJob {
            account: target,
            locator: copy::locator(source, parent.as_ref()),
            name: source_folder.name.clone(),
            size: 0,
            fingerprint: "copy".into(),
            target: source_folder.name.clone(),
            calendar_target: None,
            contacts_target: None,
        },
        &plan,
    )
    .map_err(|e| match e {
        import::ImportError::Store(e) => store_error(&e),
        import::ImportError::Invalid(why) => why,
    })
}

/// Copies `folder` (with its subfolders when asked) into the account
/// `target`, under `target_parent` or at its top level (card ux-61, D66).
/// Returns the job's id; progress follows as the import job's.
///
/// # Errors
///
/// As [`prepare`], and when the target's server cannot take messages.
pub fn start(
    app: &Arc<App>,
    imports: &Arc<Imports>,
    handle: &AppHandle,
    folder: MailboxId,
    subfolders: bool,
    target: AccountId,
    target_parent: Option<MailboxId>,
) -> Result<i64, String> {
    // The cheap checks first, so a wrong choice is not a network round.
    if own_mail_account(app, target).is_none() {
        return Err("Choose one of your own mail accounts to copy the folder to.".into());
    }
    let supported = tauri::async_runtime::handle()
        .block_on(async {
            mail::connect_account(app, target)
                .await
                .map(|b| b.import_supported())
        })
        .map_err(|e| e.message)?;
    if !supported {
        return Err("That account's server cannot take copied messages.".into());
    }
    let job = prepare(app, folder, subfolders, target, target_parent)?;
    crate::import::spawn(Arc::clone(app), Arc::clone(imports), handle.clone(), job)?;
    crate::logging::info("copy", &format!("job {}: copy started", job.0));
    Ok(job.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use nomailer_core::backend::mail::{MailboxRole, RemoteMailbox, RemoteMailboxId};
    use nomailer_core::model::NewAccount;

    fn account(app: &App, name: &str, session_url: &str) -> AccountId {
        app.store
            .create_account(&NewAccount {
                name: name.into(),
                session_url: session_url.into(),
                username: format!("{name}@example.test"),
            })
            .unwrap()
    }

    fn folders(app: &App, account: AccountId, list: &[(&str, &str, Option<&str>)]) {
        let remote: Vec<RemoteMailbox> = list
            .iter()
            .map(|(id, name, parent)| RemoteMailbox {
                access: None,
                id: RemoteMailboxId((*id).into()),
                name: (*name).into(),
                parent: parent.map(|p| RemoteMailboxId(p.into())),
                role: (*name == "Inbox").then_some(MailboxRole::Inbox),
                can_hold_emails: true,
                total_emails: Some(0),
                unread_emails: Some(0),
            })
            .collect();
        app.store.replace_mailboxes(account, &remote).unwrap();
    }

    fn id_of(app: &App, account: AccountId, remote: &str) -> MailboxId {
        app.store
            .mailboxes(account)
            .unwrap()
            .into_iter()
            .find(|m| m.remote_id.0 == remote)
            .unwrap()
            .id
    }

    #[test]
    fn a_copy_is_checked_and_planned_with_its_subfolders() {
        let (app, dir) = crate::dev_server_account_settings_test::test_app("copy-checks");
        let old = account(&app, "old", "imap://imap.example.test");
        let new = account(&app, "new", "https://mail.example.test/.well-known/jmap");
        folders(
            &app,
            old,
            &[
                ("i", "Inbox", None),
                ("p", "Projects", None),
                ("s", "Sub", Some("p")),
            ],
        );
        folders(&app, new, &[("n1", "Inbox", None), ("a", "Archive", None)]);
        let projects = id_of(&app, old, "p");
        let archive = id_of(&app, new, "a");

        // Same account, or a parent of another account: refused.
        assert!(prepare(&app, projects, true, old, None).is_err());
        assert_eq!(
            prepare(&app, projects, true, new, Some(id_of(&app, old, "i"))),
            Err("Choose a folder on that account's server.".into())
        );

        let job = prepare(&app, projects, true, new, Some(archive)).unwrap();
        let info = app.store.import_job(job).unwrap().unwrap();
        assert_eq!(info.account, new);
        assert_eq!(
            copy::parse_locator(&info.locator),
            Some((old, Some(RemoteMailboxId("a".into()))))
        );
        let planned: Vec<String> = app
            .store
            .import_folders(job)
            .unwrap()
            .into_iter()
            .map(|f| f.name)
            .collect();
        assert_eq!(planned, vec!["Projects", "Sub"]);
        // One unfinished import at a time.
        assert!(prepare(&app, projects, false, new, None).is_err());
        app.store.delete_import_job(job).unwrap();

        // A folder still being listed is refused while the account backfills.
        app.settings
            .update(|s| s.backfill_accounts.push(old.0))
            .unwrap();
        let refused = prepare(&app, projects, true, new, None).unwrap_err();
        assert!(refused.contains("still downloading"), "{refused}");

        // A linked account is neither source nor target.
        let linked = app
            .store
            .replace_linked_accounts(
                new,
                &[nomailer_core::model::LinkedAccount {
                    remote_account: "shared-1".into(),
                    name: "Shared".into(),
                    owner_email: Some("owner@example.test".into()),
                }],
            )
            .unwrap()[0];
        folders(&app, linked, &[("l1", "Inbox", None)]);
        assert!(prepare(&app, projects, false, linked, None).is_err());
        assert_eq!(
            prepare(&app, id_of(&app, linked, "l1"), false, old, None),
            Err("Only folders of your own mail accounts can be copied.".into())
        );
        let _ = std::fs::remove_dir_all(dir);
    }
}
