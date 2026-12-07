//! Timings of an IMAP account through the shell's own functions, against
//! the IMAP and SMTP test mailbox (card p5-06). Prints durations and counts
//! only: no host, user, folder name, subject or address. Same variables as
//! `dev_server_imap_test`; temporary database and the `.test` Keychain
//! service. It sends one tagged message to the test address itself and
//! deletes it and its copy in Sent at the end.
//!
//! `NOMAILER_DEV_IMAP_HOST=… … cargo test -p nomailer-desktop -- --ignored
//! --nocapture dev_server_imap_bench`

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use nomailer_backend_imap::{AccountAddress, Endpoint, Security};
use nomailer_core::backend::mail::{EmailAddress, Keyword, MailboxRole};
use nomailer_core::compose::new_message_id;
use nomailer_core::model::{AccountId, DraftContent, EmailId};
use nomailer_core::queue;
use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;

use crate::config::{self, Settings};
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::platform::{OsRandom, SystemClock};
use crate::secrets::{CachedSecrets, Keychain};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn port(name: &str) -> u16 {
    var(name)
        .parse()
        .unwrap_or_else(|_| panic!("{name} is not a port number"))
}

fn address() -> AccountAddress {
    let smtp_port = port("NOMAILER_DEV_SMTP_PORT");
    AccountAddress {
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
        address: var("NOMAILER_DEV_IMAP_USER"),
    }
}

fn ms(d: Duration) -> String {
    format!("{:>7.0} ms", d.as_secs_f64() * 1000.0)
}

fn line(label: &str, d: Duration) {
    println!("bench {label:<44} {}", ms(d));
}

/// The operation queue's run for one account, as the runner does it: a
/// connection, the due operations, then a sync when the server changed.
async fn queue_run(app: &App, id: AccountId) -> Duration {
    let start = Instant::now();
    let mut backend = mail::connect_account(app, id)
        .await
        .map_err(|e| e.message)
        .unwrap();
    let report = queue::run_due(&mut backend, &app.store, &SystemClock, id)
        .await
        .unwrap();
    drop(backend);
    assert_eq!(report.failed, 0);
    if report.changed_server() {
        mail::sync(app, id).await.unwrap();
    }
    start.elapsed()
}

fn in_role(app: &App, id: AccountId, role: MailboxRole, subject: &str) -> Option<EmailId> {
    let mailbox = app
        .store
        .mailboxes(id)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(role))?;
    app.store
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
#[ignore = "needs an IMAP and SMTP test server and the Keychain"]
fn dev_server_imap_bench() {
    let dir = std::env::temp_dir().join(format!("nomailer-imap-bench-{}", std::process::id()));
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
    let address = address();
    let user = var("NOMAILER_DEV_IMAP_USER");
    let password = var("NOMAILER_DEV_IMAP_PASSWORD");
    tauri::async_runtime::block_on(async {
        let start = Instant::now();
        let account = mail::add_imap_account(&app, address.clone(), &user, &password)
            .await
            .unwrap();
        line("add account (IMAP login + SMTP check)", start.elapsed());
        let id = account.id;

        for i in 0..3 {
            let start = Instant::now();
            let backend = mail::connect_account(&app, id)
                .await
                .map_err(|e| e.message)
                .unwrap();
            line(&format!("connect_account #{i}"), start.elapsed());
            drop(backend);
        }

        let start = Instant::now();
        let first = mail::sync(&app, id).await.unwrap();
        line("first sync", start.elapsed());
        let mailboxes = app.store.mailboxes(id).unwrap();
        let mut stored = 0;
        for m in &mailboxes {
            stored += app
                .store
                .emails_in_mailbox(m.id, nomailer_core::model::ListSort::default(), 0, 10_000)
                .unwrap()
                .len();
        }
        println!(
            "bench   first sync stored {} emails in {} mailboxes (full={})",
            stored,
            mailboxes.len(),
            first.full
        );
        for i in 0..3 {
            let start = Instant::now();
            mail::sync(&app, id).await.unwrap();
            line(
                &format!("incremental sync, no change #{i}"),
                start.elapsed(),
            );
        }

        // Bodies of the newest Inbox messages not yet stored.
        let inbox = mailboxes
            .iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .expect("an Inbox");
        let rows = app
            .store
            .emails_in_mailbox(inbox.id, nomailer_core::model::ListSort::default(), 0, 5)
            .unwrap();
        for (i, row) in rows.iter().enumerate() {
            let cached = app.store.raw_body(row.id).unwrap().is_some();
            let start = Instant::now();
            mail::load_message(&app, row.id, false).await.unwrap();
            line(
                &format!("open message #{i} (cached before: {cached})"),
                start.elapsed(),
            );
        }
        if let Some(row) = rows.first() {
            let start = Instant::now();
            mail::load_message(&app, row.id, false).await.unwrap();
            line("open message #0 again", start.elapsed());
        }

        // One tagged message to the test address itself.
        let draft = queue::create_draft(&app.store, &OsRandom, &SystemClock, id).unwrap();
        let identity = app.store.identities(id).unwrap().remove(0).id;
        let tag = new_message_id(&OsRandom, &address.address);
        let subject = format!("nomailer imap bench {}", &tag[..8]);
        queue::send_draft(
            &app.store,
            &SystemClock,
            draft,
            DraftContent {
                plain_text: false,
                sensitivity: Default::default(),
                importance: Default::default(),
                on_behalf_of: None,
                identity: Some(identity),
                to: vec![EmailAddress {
                    name: None,
                    email: address.address.clone(),
                }],
                cc: Vec::new(),
                bcc: Vec::new(),
                subject: subject.clone(),
                body_html: "<p>Synthetic test message.</p>".into(),
                receipts: Default::default(),
            },
        )
        .unwrap();
        line("queue run: send + sync", queue_run(&app, id).await);
        let mut arrived = None;
        for _ in 0..30 {
            mail::sync(&app, id).await.unwrap();
            arrived = in_role(&app, id, MailboxRole::Inbox, &subject);
            if arrived.is_some() {
                break;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        let email = arrived.expect("the message arrived");
        let cached = app.store.raw_body(email).unwrap().is_some();
        let start = Instant::now();
        mail::load_message(&app, email, false).await.unwrap();
        line(
            &format!("open new message (cached before: {cached})"),
            start.elapsed(),
        );
        // As the background thread does after a sync: the backfill and
        // the bodies within the window, until nothing is left (D49).
        let start = Instant::now();
        crate::backfill::run_to_done(&app, id, Duration::from_secs(1))
            .await
            .unwrap();
        line("background backfill and prefetch", start.elapsed());

        queue::set_keyword(&app.store, &SystemClock, email, Keyword::FLAGGED, true).unwrap();
        line("queue run: flag + sync", queue_run(&app, id).await);
        queue::set_keyword(&app.store, &SystemClock, email, Keyword::SEEN, true).unwrap();
        line("queue run: mark read + sync", queue_run(&app, id).await);

        // Clean up: both copies to Trash, then for good.
        queue::delete_email(&app.store, &SystemClock, email).unwrap();
        if let Some(sent) = in_role(&app, id, MailboxRole::Sent, &subject) {
            queue::delete_email(&app.store, &SystemClock, sent).unwrap();
        }
        line(
            "queue run: delete 2 to Trash + sync",
            queue_run(&app, id).await,
        );
        let trash = mailboxes
            .iter()
            .find(|m| m.role == Some(MailboxRole::Trash))
            .expect("a Trash folder");
        for e in app
            .store
            .emails_in_mailbox(trash.id, nomailer_core::model::ListSort::default(), 0, 500)
            .unwrap()
        {
            if e.subject.as_deref() == Some(subject.as_str()) {
                queue::destroy_email(&app.store, &SystemClock, e.id).unwrap();
            }
        }
        line("queue run: destroy + sync", queue_run(&app, id).await);
        assert!(in_role(&app, id, MailboxRole::Trash, &subject).is_none());

        mail::remove_account(&app, id).await.unwrap();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}
