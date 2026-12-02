//! Gmail labels (card p5-13, D81) against a Gmail test mailbox, through the
//! shell's real connections and an in-memory SQLite store. It skips the
//! Keychain and sends no mail: one synthetic message with a tagged subject
//! is appended to the Inbox, given two tagged labels (folders it creates),
//! and then has a label removed, is archived, deleted to Trash and deleted
//! for good. After each step the account is synced and the message must be
//! stored once, in the folders of its labels. The labels and the message
//! are removed at the end, also after a failed step. It prints booleans and
//! counts only. Ignored by default; the variables of `dev_server_imap`:
//!
//! `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_PORT=… NOMAILER_DEV_SMTP_HOST=…
//! NOMAILER_DEV_SMTP_PORT=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=…
//! cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_gmail_labels`
//!
//! It fails on a server without views (no `X-GM-EXT-1` or no `\All`).

use nomailer_backend_imap::ImapAccount;
use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
use nomailer_core::backend::mail::{
    EmailChange, MailBackend, MailChanges, MailboxChange, MailboxRole, RemoteMailboxId,
};
use nomailer_core::compose::new_message_id;
use nomailer_core::model::{AccountId, EmailId, NewAccount};
use nomailer_core::shell::Store;
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;

use crate::backend::ImapBackend;
use crate::connector::TcpConnector;
use crate::dev_server_imap_test::settings;
use crate::platform::{OsRandom, SystemClock};

fn role(store: &SqliteStore, account: AccountId, role: MailboxRole) -> Option<RemoteMailboxId> {
    store
        .mailboxes(account)
        .ok()?
        .into_iter()
        .find(|m| m.role == Some(role))
        .map(|m| m.remote_id)
}

/// The stored copies of the tagged message, and the folders of the first.
fn copies(
    store: &SqliteStore,
    account: AccountId,
    message_id: &str,
) -> Result<(Vec<EmailId>, Vec<RemoteMailboxId>), String> {
    let ids = store
        .emails_by_message_id(account, message_id)
        .map_err(|e| e.to_string())?;
    let folders = match ids.first() {
        Some(id) => store.email_mailboxes(*id).map_err(|e| e.to_string())?,
        None => Vec::new(),
    };
    Ok((ids, folders))
}

async fn sync(b: &mut ImapBackend, store: &SqliteStore, account: AccountId) -> Result<(), String> {
    sync_account(b, store, account)
        .await
        .map(|_| ())
        .map_err(|e| e.to_string())
}

struct Run<'a> {
    b: &'a mut ImapBackend,
    store: &'a SqliteStore,
    account: AccountId,
    message_id: &'a str,
}

impl Run<'_> {
    /// Syncs, then checks the message is stored once and in exactly
    /// `expected` (in any order).
    async fn check(&mut self, step: &str, expected: &[&RemoteMailboxId]) -> Result<(), String> {
        sync(self.b, self.store, self.account).await?;
        let (ids, folders) = copies(self.store, self.account, self.message_id)?;
        let once = ids.len() == 1;
        let same = folders.len() == expected.len() && expected.iter().all(|m| folders.contains(m));
        println!(
            "{step}: stored {} time(s), {} folder(s), folders as expected: {same}",
            ids.len(),
            folders.len()
        );
        if once && same {
            Ok(())
        } else {
            Err(format!("{step}: not as expected"))
        }
    }

    async fn change(&mut self, change: &EmailChange) -> Result<(), String> {
        let (ids, _) = copies(self.store, self.account, self.message_id)?;
        let id = ids.first().ok_or("the message is not stored")?;
        let remote = self
            .store
            .email_locator(*id)
            .map_err(|e| e.to_string())?
            .ok_or("no locator")?
            .remote_id;
        self.b
            .change_email(&remote, change)
            .await
            .map_err(|e| e.to_string())
    }
}

fn message(address: &str, message_id: &str, subject: &str) -> Vec<u8> {
    format!(
        "From: nomailer test <{address}>\r\nTo: <{address}>\r\nSubject: {subject}\r\n\
         Date: Wed, 02 Dec 2026 10:00:00 +0000\r\nMessage-ID: <{message_id}>\r\n\
         MIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
         Synthetic test message.\r\n"
    )
    .into_bytes()
}

#[test]
#[ignore = "needs a Gmail test mailbox"]
fn dev_server_gmail_labels() {
    tauri::async_runtime::block_on(async {
        let mut b = ImapAccount::connect(TcpConnector, settings(), OsRandom, SystemClock)
            .await
            .expect("IMAP login");
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "gmail".into(),
                session_url: settings().address.to_url(),
                username: settings().user,
            })
            .unwrap();
        sync(&mut b, &store, account).await.expect("first sync");
        let views = b.views().await.expect("views");
        println!("views: {}", views.len());
        assert!(!views.is_empty(), "the server has no views (not Gmail?)");

        let address = settings().address.address;
        let message_id = new_message_id(&OsRandom, &address);
        let tag = message_id[..8].to_owned();
        let subject = format!("nomailer gmail labels {tag}");
        let mut labels: Vec<RemoteMailboxId> = Vec::new();

        let outcome: Result<(), String> = async {
            let inbox = role(&store, account, MailboxRole::Inbox).ok_or("no Inbox")?;
            let all = role(&store, account, MailboxRole::Archive).ok_or("no All Mail")?;
            let trash = role(&store, account, MailboxRole::Trash).ok_or("no Trash")?;
            for suffix in ["a", "b"] {
                let id = b
                    .create_mailbox(&format!("nomailer-{tag}-{suffix}"), None)
                    .await
                    .map_err(|e| e.to_string())?;
                labels.push(id);
            }
            let imported = b
                .import_emails(vec![ImportRequest {
                    raw: message(&address, &message_id, &subject),
                    mailbox: inbox.clone(),
                    keywords: Vec::new(),
                    received_at: None,
                }])
                .await
                .map_err(|e| e.to_string())?;
            if !matches!(imported.first(), Some(ImportResult::Created(_))) {
                return Err("the append was refused".into());
            }
            let (a, l2) = (labels[0].clone(), labels[1].clone());
            let mut run = Run {
                b: &mut b,
                store: &store,
                account,
                message_id: &message_id,
            };
            run.check("appended", &[&all, &inbox]).await?;

            for label in [&a, &l2] {
                run.change(&EmailChange::Mailboxes {
                    remove: Vec::new(),
                    add: label.clone(),
                    replace: false,
                })
                .await?;
            }
            run.check("two labels", &[&all, &inbox, &a, &l2]).await?;

            // Moving out of one label folder into the other.
            run.change(&EmailChange::Mailboxes {
                remove: vec![a.clone()],
                add: l2.clone(),
                replace: false,
            })
            .await?;
            run.check("label removed", &[&all, &inbox, &l2]).await?;

            run.change(&EmailChange::Mailboxes {
                remove: vec![inbox.clone()],
                add: all.clone(),
                replace: false,
            })
            .await?;
            run.check("archived", &[&all, &l2]).await?;

            run.change(&EmailChange::Mailboxes {
                remove: vec![all.clone(), l2.clone()],
                add: trash.clone(),
                replace: true,
            })
            .await?;
            run.check("deleted to Trash", &[&trash]).await?;

            run.change(&EmailChange::Destroy).await?;
            sync(run.b, &store, account).await?;
            let (left, _) = copies(&store, account, &message_id)?;
            println!("deleted for good: stored {} time(s)", left.len());
            if left.is_empty() {
                Ok(())
            } else {
                Err("still stored after delete for good".into())
            }
        }
        .await;

        // Clean up whatever is left, also after a failed step.
        let mut cleaned = true;
        if sync(&mut b, &store, account).await.is_ok() {
            for id in store
                .emails_by_message_id(account, &message_id)
                .unwrap_or_default()
            {
                if let Ok(Some(l)) = store.email_locator(id) {
                    cleaned &= b
                        .change_email(&l.remote_id, &EmailChange::Destroy)
                        .await
                        .is_ok();
                }
            }
        } else {
            cleaned = false;
        }
        if !labels.is_empty() {
            cleaned &= b
                .change_folder(&MailboxChange::Destroy {
                    mailboxes: labels,
                    emails: Vec::new(),
                })
                .await
                .is_ok();
        }
        println!("cleaned up: {cleaned}");
        b.logout().await;
        outcome.unwrap();
        assert!(cleaned, "clean-up failed");
    });
}
