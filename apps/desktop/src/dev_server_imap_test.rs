//! End to end against an IMAP and SMTP test server, through the shell's
//! real connections and an in-memory SQLite store. It skips the Keychain.
//! It logs in only as the test user, sends one message with a tagged
//! subject to the test address itself, flags it, moves it to Trash and
//! deletes it, and deletes its copy in Sent; it creates no folders. Ignored
//! by default; every setting comes from these variables, and none is
//! printed:
//!
//! `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_PORT=… NOMAILER_DEV_SMTP_HOST=…
//! NOMAILER_DEV_SMTP_PORT=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=…
//! cargo test -p nomailer-desktop -- --ignored dev_server_imap`
//!
//! The IMAP port uses implicit TLS. The SMTP port picks the mode: 587 (or
//! 25) means STARTTLS, any other implicit TLS. The user name is the
//! sending address.

use std::time::Duration;

use nomailer_backend_imap::{AccountAddress, Endpoint, ImapAccount, ImapSettings, Security};
use nomailer_core::backend::mail::{
    EmailAddress, EmailChange, Keyword, MailBackend, MailChanges, MailboxRole,
};
use nomailer_core::backend::submit::{Earlier, Folders, MailSubmission, OutgoingMessage};
use nomailer_core::compose::new_message_id;
use nomailer_core::model::{AccountId, EmailId, NewAccount};
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;

use crate::backend::ImapBackend;
use crate::connector::TcpConnector;
use crate::platform::{OsRandom, SystemClock};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn port(name: &str) -> u16 {
    var(name)
        .parse()
        .unwrap_or_else(|_| panic!("{name} is not a port number"))
}

pub(crate) fn settings() -> ImapSettings {
    let user = var("NOMAILER_DEV_IMAP_USER");
    let smtp_port = port("NOMAILER_DEV_SMTP_PORT");
    ImapSettings {
        address: AccountAddress {
            imap: Endpoint {
                host: var("NOMAILER_DEV_IMAP_HOST"),
                port: port("NOMAILER_DEV_IMAP_PORT"),
                security: Security::Tls,
            },
            smtp: Endpoint {
                host: var("NOMAILER_DEV_SMTP_HOST"),
                port: smtp_port,
                security: if matches!(smtp_port, 587 | 25) {
                    Security::StartTls
                } else {
                    Security::Tls
                },
            },
            address: user.clone(),
        },
        user,
        credential: nomailer_backend_imap::Credential::Password(var("NOMAILER_DEV_IMAP_PASSWORD")),
        name: Some("nomailer test".into()),
    }
}

async fn connect() -> ImapBackend {
    ImapAccount::connect(TcpConnector, settings(), OsRandom, SystemClock)
        .await
        .unwrap()
}

fn role(
    store: &SqliteStore,
    account: AccountId,
    role: MailboxRole,
) -> Option<nomailer_core::model::Mailbox> {
    store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(role))
}

/// The stored email with `subject` in the mailbox with `role`, if any.
fn find(store: &SqliteStore, account: AccountId, r: MailboxRole, subject: &str) -> Option<EmailId> {
    let mailbox = role(store, account, r)?;
    store
        .emails_in_mailbox(
            mailbox.id,
            nomailer_core::model::ListSort::default(),
            0,
            200,
        )
        .unwrap()
        .into_iter()
        .find(|e| e.subject.as_deref() == Some(subject))
        .map(|e| e.id)
}

#[test]
#[ignore = "needs an IMAP and SMTP test server"]
fn dev_server_imap_sync_send_change_and_idle() {
    tauri::async_runtime::block_on(async {
        let mut backend = connect().await;
        backend.check_submission().await.unwrap();
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "dev".into(),
                session_url: settings().address.to_url(),
                username: settings().user,
            })
            .unwrap();
        let first = sync_account(&mut backend, &store, account).await.unwrap();
        assert!(first.full);
        let inbox = role(&store, account, MailboxRole::Inbox).expect("an Inbox");
        let drafts = role(&store, account, MailboxRole::Drafts).expect("a Drafts folder");
        let sent = role(&store, account, MailboxRole::Sent);
        let trash = role(&store, account, MailboxRole::Trash).expect("a Trash folder");
        let second = sync_account(&mut backend, &store, account).await.unwrap();
        assert!(!second.full);

        // A message to the account itself, with a tagged subject.
        let address = settings().address.address;
        let message_id = new_message_id(&OsRandom, &address);
        let subject = format!("nomailer imap test {}", &message_id[..8]);
        let message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: message_id.clone(),
            identity: None,
            from: EmailAddress {
                name: Some("nomailer test".into()),
                email: address.clone(),
            },
            to: vec![EmailAddress {
                name: None,
                email: address.clone(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.clone(),
            html: "<p>Synthetic test message.</p>".into(),
            text: "Synthetic test message.".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: Vec::new(),
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let folders = Folders {
            drafts: drafts.remote_id.clone(),
            sent: sent.as_ref().map(|m| m.remote_id.clone()),
        };
        let none = Earlier {
            known: None,
            unconfirmed_since: None,
        };
        backend.save_draft(&message, &folders, none).await.unwrap();
        backend.send(&message, &folders, none).await.unwrap();

        let mut arrived = None;
        for _ in 0..30 {
            sync_account(&mut backend, &store, account).await.unwrap();
            arrived = find(&store, account, MailboxRole::Inbox, &subject);
            if arrived.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        let email = arrived.expect("the message arrived in the Inbox");
        assert!(
            find(&store, account, MailboxRole::Drafts, &subject).is_none(),
            "the draft is gone"
        );
        let raw = raw_message(&mut backend, &store, email, 0).await.unwrap();
        assert!(String::from_utf8_lossy(&raw).contains(&message_id));

        // Flag, then move to Trash, then delete for good.
        let remote = store.email_locator(email).unwrap().unwrap().remote_id;
        let flag = EmailChange::Keyword {
            keyword: Keyword::new(Keyword::FLAGGED),
            set: true,
        };
        backend.change_email(&remote, &flag).await.unwrap();
        sync_account(&mut backend, &store, account).await.unwrap();
        let flagged = store.email(email).unwrap().unwrap();
        assert!(flagged.keywords.contains(&Keyword::new(Keyword::FLAGGED)));
        let to_trash = EmailChange::Mailboxes {
            remove: vec![inbox.remote_id.clone()],
            add: trash.remote_id.clone(),
            replace: true,
        };
        backend.change_email(&remote, &to_trash).await.unwrap();
        sync_account(&mut backend, &store, account).await.unwrap();
        let in_trash = find(&store, account, MailboxRole::Trash, &subject).expect("in Trash");
        assert!(find(&store, account, MailboxRole::Inbox, &subject).is_none());
        let trashed = store.email_locator(in_trash).unwrap().unwrap().remote_id;
        backend
            .change_email(&trashed, &EmailChange::Destroy)
            .await
            .unwrap();
        if let Some(copy) = find(&store, account, MailboxRole::Sent, &subject) {
            let copy = store.email_locator(copy).unwrap().unwrap().remote_id;
            backend
                .change_email(&copy, &EmailChange::Destroy)
                .await
                .unwrap();
        }
        sync_account(&mut backend, &store, account).await.unwrap();
        assert!(find(&store, account, MailboxRole::Trash, &subject).is_none());

        // IDLE on a second connection answers and ends cleanly.
        if backend.supports_idle() {
            let mut watch = connect().await.watch_inbox().await.unwrap();
            watch.wait(Duration::from_secs(2)).await.unwrap();
        }
        assert!(backend.capabilities().mailboxes);
        backend.logout().await;
    });
}

/// Runs the account's due operations as the queue runner does; no
/// operation may fail.
async fn run(app: &crate::mail::App, id: AccountId) -> nomailer_core::queue::RunReport {
    use nomailer_core::queue;
    let mut backend = crate::mail::connect_account(app, id)
        .await
        .map_err(|e| e.message)
        .unwrap();
    let report = queue::run_due(&mut backend, &app.store, &SystemClock, id)
        .await
        .unwrap();
    let failed: Vec<String> = queue::failed_changes(&app.store, id)
        .unwrap()
        .into_iter()
        .map(|c| format!("{c:?}"))
        .collect();
    assert_eq!(report.failed, 0, "failed changes: {failed:?}");
    report
}

/// The same mailbox through the shell's own functions, as the app uses
/// them: the account is added with `mail::add_imap_account` (IMAP login and
/// SMTP sign-in), synced with `mail::sync`, read with `mail::load_message`,
/// and changed and sent through the core's queue on a connection from
/// `mail::connect_account`. Temporary database and the `.test` Keychain
/// service; the account is removed at the end.
#[test]
#[ignore = "needs an IMAP and SMTP test server and the Keychain"]
fn dev_server_imap_app_add_read_send_change() {
    use std::sync::mpsc;
    use std::sync::{Mutex, OnceLock};

    use nomailer_core::model::DraftContent;
    use nomailer_core::queue;

    use crate::config::{self, Settings};
    use crate::http::ReqwestHttp;
    use crate::mail::{self, App};
    use crate::secrets::{CachedSecrets, Keychain};

    let dir = std::env::temp_dir().join(format!("nomailer-imap-app-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let location = config::locate(dir.to_str(), "/never/used".into());
    assert_ne!(location.keychain_service, config::KEYCHAIN_SERVICE);
    let (wake, _woken) = mpsc::channel();
    let app = App {
        store: SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap(),
        http: ReqwestHttp::new().unwrap(),
        sync_lock: Mutex::new(()),
        wake: Mutex::new(wake),
        secrets: CachedSecrets::new(Keychain::new(&location.keychain_service)),
        settings: Settings::load(&dir),
        handle: OnceLock::new(),
        imap_pools: crate::imap_pool::ImapPools::default(),
        oauth: crate::oauth::OAuth::default(),
    };
    let s = settings();
    tauri::async_runtime::block_on(async {
        let account = mail::add_imap_account(
            &app,
            s.address.clone(),
            &s.user,
            s.credential.password().unwrap_or_default(),
        )
        .await
        .unwrap();
        let id = account.id;
        let first = mail::sync(&app, id).await.unwrap();
        assert!(first.full);
        assert!(!app.store.identities(id).unwrap().is_empty());
        let inbox = role(&app.store, id, MailboxRole::Inbox).expect("an Inbox");
        assert!(inbox.total.is_some(), "STATUS counts");

        // Send to the test address itself through the queue.
        let draft = queue::create_draft(&app.store, &OsRandom, &SystemClock, id).unwrap();
        let identity = app.store.identities(id).unwrap().remove(0).id;
        let tag = new_message_id(&OsRandom, &s.address.address);
        let subject = format!("nomailer imap app test {}", &tag[..8]);
        let content = DraftContent {
            plain_text: false,
            sensitivity: Default::default(),
            importance: Default::default(),
            on_behalf_of: None,
            identity: Some(identity),
            to: vec![EmailAddress {
                name: None,
                email: s.address.address.clone(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.clone(),
            body_html: "<p>Synthetic test message.</p>".into(),
            receipts: Default::default(),
        };
        queue::send_draft(&app.store, &SystemClock, draft, content).unwrap();
        assert_eq!(run(&app, id).await.done, 1);

        let mut arrived = None;
        for _ in 0..30 {
            mail::sync(&app, id).await.unwrap();
            arrived = find(&app.store, id, MailboxRole::Inbox, &subject);
            if arrived.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(2)).await;
        }
        let email = arrived.expect("the message arrived in the Inbox");
        assert!(
            find(&app.store, id, MailboxRole::Sent, &subject).is_some(),
            "copy in Sent"
        );
        let shown = mail::load_message(&app, email, false).await.unwrap();
        assert!(
            shown
                .text
                .unwrap_or_default()
                .contains("Synthetic test message")
        );

        // Flag, read, then delete to Trash and for good, each through the queue.
        queue::set_keyword(&app.store, &SystemClock, email, Keyword::FLAGGED, true).unwrap();
        queue::set_keyword(&app.store, &SystemClock, email, Keyword::SEEN, true).unwrap();
        run(&app, id).await;
        mail::sync(&app, id).await.unwrap();
        let after = app.store.email(email).unwrap().unwrap();
        assert!(after.keywords.contains(&Keyword::new(Keyword::FLAGGED)));
        assert!(after.keywords.contains(&Keyword::new(Keyword::SEEN)));
        queue::delete_email(&app.store, &SystemClock, email).unwrap();
        let sent_copy = find(&app.store, id, MailboxRole::Sent, &subject).unwrap();
        queue::delete_email(&app.store, &SystemClock, sent_copy).unwrap();
        run(&app, id).await;
        mail::sync(&app, id).await.unwrap();
        assert!(find(&app.store, id, MailboxRole::Inbox, &subject).is_none());
        let mut in_trash = Vec::new();
        let trash = role(&app.store, id, MailboxRole::Trash).expect("a Trash folder");
        for e in app
            .store
            .emails_in_mailbox(trash.id, nomailer_core::model::ListSort::default(), 0, 200)
            .unwrap()
        {
            if e.subject.as_deref() == Some(subject.as_str()) {
                in_trash.push(e.id);
            }
        }
        assert_eq!(in_trash.len(), 2, "both copies in Trash");
        for e in in_trash {
            queue::destroy_email(&app.store, &SystemClock, e).unwrap();
        }
        run(&app, id).await;
        mail::sync(&app, id).await.unwrap();
        assert!(find(&app.store, id, MailboxRole::Trash, &subject).is_none());

        mail::remove_account(&app, id).await.unwrap();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

/// The header backfill and the reconciliation of `dev_server_backfill`
/// against the IMAP test mailbox (card ux-34). Writes nothing to the server.
#[test]
#[ignore = "needs an IMAP test mailbox and the Keychain"]
fn dev_server_imap_backfill() {
    let dir = std::env::temp_dir().join(format!("nomailer-imap-backfill-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let app = crate::dev_server_backfill_test::app(&dir);
    let s = settings();
    tauri::async_runtime::block_on(async {
        let id = crate::mail::add_imap_account(
            &app,
            s.address.clone(),
            &s.user,
            s.credential.password().unwrap_or_default(),
        )
        .await
        .unwrap()
        .id;
        // STATUS counts messages marked \Deleted, which the listing leaves
        // out, so the folder list's total is not compared directly.
        crate::dev_server_backfill_test::run(&app, id, false, &dir).await;
        crate::mail::remove_account(&app, id).await.unwrap();
    });
    let _ = std::fs::remove_dir_all(&dir);
}
