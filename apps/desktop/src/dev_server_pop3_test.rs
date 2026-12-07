//! End to end against a POP3 and SMTP test mailbox, through the shell's real
//! connections, the app's own add, sync and queue functions, and a temporary
//! SQLite database. It logs in only as the test user, with messages left on
//! the server, sends one message with a tagged subject to the test address
//! itself, reads and flags it, and deletes it, which deletes only that
//! tagged message on the server; it touches nothing else on the server.
//! Ignored by default; every setting comes from these variables, and none is
//! printed:
//!
//! `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=…
//! NOMAILER_DEV_SMTP_HOST=… NOMAILER_DEV_SMTP_PORT=… [NOMAILER_DEV_POP_PORT=995]
//! cargo test -p nomailer-desktop -- --ignored dev_server_pop3`
//!
//! The POP3 host is the IMAP host and the user is the IMAP user, who is
//! also the sending address. The POP3 port (default 995) uses implicit TLS.
//! The SMTP port picks the mode: 587 (or 25) means STARTTLS, any other
//! implicit TLS. The first sync downloads the mailbox's existing messages
//! into the temporary database and leaves them on the server.

use std::time::Duration;

use nomailer_backend_imap::{Endpoint, Security};
use nomailer_backend_pop3::{Leave, Pop3Account, Pop3Address, Pop3Settings};
use nomailer_core::backend::mail::{EmailAddress, MailBackend, MailboxRole, SyncScope, SyncToken};
use nomailer_core::compose::new_message_id;
use nomailer_core::model::{AccountId, EmailId};
use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;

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

pub(crate) fn address() -> Pop3Address {
    let user = var("NOMAILER_DEV_IMAP_USER");
    let smtp_port = port("NOMAILER_DEV_SMTP_PORT");
    Pop3Address {
        pop: Endpoint {
            host: var("NOMAILER_DEV_IMAP_HOST"),
            port: std::env::var("NOMAILER_DEV_POP_PORT")
                .ok()
                .map_or(995, |p| p.parse().expect("NOMAILER_DEV_POP_PORT is a port")),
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
        address: user,
        // Never delete the existing messages of a production server.
        leave: Leave::Forever,
    }
}

/// How many of the tagged messages the server holds, looking only at the
/// newest few messages, which is where a message just sent arrives.
pub(crate) async fn on_server(subject: &str) -> usize {
    let a = address();
    let settings = Pop3Settings {
        user: a.address.clone(),
        password: var("NOMAILER_DEV_IMAP_PASSWORD"),
        address: a,
        name: None,
    };
    let mut backend = Pop3Account::connect(TcpConnector, settings, OsRandom, SystemClock)
        .await
        .unwrap();
    let nomailer_core::backend::mail::ChangesOutcome::Changes(all) = backend
        .changes(&SyncScope::Account, &SyncToken(String::from("pop3:1:")))
        .await
        .unwrap()
    else {
        panic!("a listing is not a reset");
    };
    let newest: Vec<_> = all.created.iter().rev().take(20).cloned().collect();
    let found = backend
        .get_emails(&newest)
        .await
        .unwrap()
        .into_iter()
        .filter(|s| s.subject.as_deref() == Some(subject))
        .count();
    backend.logout().await;
    found
}

pub(crate) fn find(
    store: &SqliteStore,
    account: AccountId,
    r: MailboxRole,
    subject: &str,
) -> Option<EmailId> {
    let mailbox = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(r))?;
    store
        .emails_in_mailbox(
            mailbox.id,
            nomailer_core::model::ListSort::default(),
            0,
            500,
        )
        .unwrap()
        .into_iter()
        .find(|e| e.subject.as_deref() == Some(subject))
        .map(|e| e.id)
}

/// Runs the account's due operations as the queue runner does; none may fail.
pub(crate) async fn run(app: &crate::mail::App, id: AccountId) {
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
}

/// The mailbox through the shell's own functions, as the app uses them: the
/// account is added with `mail::add_pop3_account` (POP3 login and SMTP
/// sign-in), synced with `mail::sync`, read with `mail::load_message`, and
/// changed and sent through the core's queue on a connection from
/// `mail::connect_account`. Temporary database and the `.test` Keychain
/// service; the account is removed at the end.
#[test]
#[ignore = "needs a POP3 and SMTP test mailbox and the Keychain"]
fn dev_server_pop3() {
    use std::sync::mpsc;
    use std::sync::{Mutex, OnceLock};

    use nomailer_core::backend::mail::Keyword;
    use nomailer_core::model::DraftContent;
    use nomailer_core::queue;

    use crate::config::{self, Settings};
    use crate::http::ReqwestHttp;
    use crate::mail::{self, App};
    use crate::secrets::{CachedSecrets, Keychain};

    let dir = std::env::temp_dir().join(format!("nomailer-pop3-app-{}", std::process::id()));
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
    let a = address();
    let password = var("NOMAILER_DEV_IMAP_PASSWORD");
    tauri::async_runtime::block_on(async {
        let account = mail::add_pop3_account(&app, a.clone(), &a.address, &password)
            .await
            .unwrap();
        let id = account.id;
        let first = mail::sync(&app, id).await.unwrap();
        assert!(first.full);
        let inbox = app
            .store
            .mailboxes(id)
            .unwrap()
            .into_iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .expect("an Inbox");
        assert!(inbox.total.is_some(), "counts come from the store");
        let again = mail::sync(&app, id).await.unwrap();
        assert!(!again.full);
        assert_eq!(again.stored, 0, "nothing downloaded twice");

        // Send to the test address itself through the queue.
        let draft = queue::create_draft(&app.store, &OsRandom, &SystemClock, id).unwrap();
        let identity = app.store.identities(id).unwrap().remove(0).id;
        let tag = new_message_id(&OsRandom, &a.address);
        let subject = format!("nomailer pop3 app test {}", &tag[..8]);
        let content = DraftContent {
            plain_text: false,
            sensitivity: Default::default(),
            importance: Default::default(),
            on_behalf_of: None,
            identity: Some(identity),
            to: vec![EmailAddress {
                name: None,
                email: a.address.clone(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.clone(),
            body_html: "<p>Synthetic test message.</p>".into(),
            receipts: Default::default(),
        };
        queue::send_draft(&app.store, &SystemClock, draft, content).unwrap();
        run(&app, id).await;
        let sent_copy = find(&app.store, id, MailboxRole::Sent, &subject)
            .expect("a copy in the local Sent folder");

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
        let shown = mail::load_message(&app, email, false).await.unwrap();
        assert!(
            shown
                .text
                .unwrap_or_default()
                .contains("Synthetic test message")
        );
        assert_eq!(on_server(&subject).await, 1, "left on the server");

        // Flag and read stay local and survive a sync.
        queue::set_keyword(&app.store, &SystemClock, email, Keyword::FLAGGED, true).unwrap();
        queue::set_keyword(&app.store, &SystemClock, email, Keyword::SEEN, true).unwrap();
        run(&app, id).await;
        mail::sync(&app, id).await.unwrap();
        let after = app.store.email(email).unwrap().unwrap();
        assert!(after.keywords.contains(&Keyword::new(Keyword::FLAGGED)));
        assert!(after.keywords.contains(&Keyword::new(Keyword::SEEN)));
        assert_eq!(
            on_server(&subject).await,
            1,
            "a flag does not touch the server"
        );

        // Delete to Trash (local), then for good: the tagged message goes
        // from the server too; the Sent copy has no server copy.
        queue::delete_email(&app.store, &SystemClock, email).unwrap();
        queue::delete_email(&app.store, &SystemClock, sent_copy).unwrap();
        run(&app, id).await;
        assert_eq!(on_server(&subject).await, 1, "Trash is local");
        let trash = app
            .store
            .mailboxes(id)
            .unwrap()
            .into_iter()
            .find(|m| m.role == Some(MailboxRole::Trash))
            .expect("a Trash folder");
        let trashed: Vec<EmailId> = app
            .store
            .emails_in_mailbox(trash.id, nomailer_core::model::ListSort::default(), 0, 500)
            .unwrap()
            .into_iter()
            .filter(|e| e.subject.as_deref() == Some(subject.as_str()))
            .map(|e| e.id)
            .collect();
        assert_eq!(trashed.len(), 2, "both copies in Trash");
        for e in trashed {
            queue::destroy_email(&app.store, &SystemClock, e).unwrap();
        }
        run(&app, id).await;
        assert_eq!(on_server(&subject).await, 0, "deleted on the server");
        mail::sync(&app, id).await.unwrap();
        assert!(find(&app.store, id, MailboxRole::Inbox, &subject).is_none());
        assert!(find(&app.store, id, MailboxRole::Trash, &subject).is_none());

        mail::remove_account(&app, id).await.unwrap();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}
