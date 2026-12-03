//! Switching an account to a moved mailbox and another protocol, and
//! uploading local mail (card ux-41, D51, slices 3 to 5) against the test
//! servers, through the shell's own functions, with a temporary database
//! and the `.test` Keychain service (never the real one).
//!
//! - `dev_server_account_switch_imap`: the IMAP test mailbox gets one
//!   tagged synthetic message (appended with the IMAP import, nothing is
//!   sent); a flag change on it waits in the queue; the account is switched
//!   to the JMAP test account (another protocol: rebuilt, the change held by
//!   `Message-ID`), synced, and switched back to the IMAP mailbox (moved
//!   again), where the held change is made through the queue on the
//!   tagged message. The message is deleted afterwards.
//! - `dev_server_account_switch_pop3`: the same test mailbox as a POP3
//!   account (leave on the server, nothing downloaded or deleted there)
//!   with two tagged synthetic messages stored as downloaded; switched to
//!   the JMAP test account, they become "On this computer"; one is
//!   uploaded into a new tagged folder (its local copy then goes), the
//!   other with a copy kept, which then counts as a duplicate and is
//!   removed. The tagged folder is deleted with its messages afterwards.
//!
//! Prints booleans, counts and verdicts only; never a host, user name,
//! address or password. Sends no mail. Ignored by default; run with the
//! variables of `dev_server_accounts` (JMAP) and `dev_server_imap` (IMAP),
//! `cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_account_switch`.

use nomailer_backend_pop3::Pop3Address;
use nomailer_core::backend::import::{ImportRequest, MailImport as _};
use nomailer_core::backend::mail::{
    EmailAddress, EmailSummary, Keyword, MailBackend as _, MailboxChange, MailboxRole,
    RemoteEmailId,
};
use nomailer_core::import::{
    FolderKind, ImportControl, ImportProgress, ImportStore as _, SourceFolder,
};
use nomailer_core::model::{AccountId, EmailId, ListSort, on_computer};
use nomailer_core::queue;
use nomailer_core::shell::{Clock, Store};

use crate::account_settings::{self, ConnectionSettings, Kind, SaveChoices};
use crate::dev_server_account_settings_test::{clean_up, test_app, var};
use crate::mail::{self, App};
use crate::platform::SystemClock;

/// A tag no earlier run used: process id and time.
fn tag() -> String {
    format!(
        "nomailer-ux41-{}-{}",
        std::process::id(),
        SystemClock.now_unix_millis()
    )
}

/// A synthetic message in the test domain.
fn raw(tag: &str, part: &str) -> Vec<u8> {
    let now = SystemClock.now_unix_millis() / 1000;
    format!(
        "From: nomailer test <sender@example.test>\r\nTo: nomailer test <rcpt@example.test>\r\n\
         Subject: [{tag}] {part}\r\nMessage-ID: <{tag}-{part}@example.test>\r\n\
         Date: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
         Synthetic message for the account switch test.\r\n",
        nomailer_core::mime::rfc5322_date(now)
    )
    .into_bytes()
}

fn jmap_form() -> ConnectionSettings {
    ConnectionSettings {
        kind: Kind::Jmap,
        server: var("NOMAILER_DEV_URL"),
        username: var("NOMAILER_DEV_USER"),
        email: String::new(),
        incoming: None,
        outgoing: None,
        leave_on_server: false,
        leave_days: 0,
    }
}

/// Tests `form` with `password` typed, expects a moved mailbox and saves it
/// with the switch confirmed. Prints the verdict and the sorted queue's
/// counts.
async fn switch_to(
    app: &App,
    id: AccountId,
    form: &ConnectionSettings,
    password: &str,
    choices: SaveChoices,
    label: &str,
) -> account_settings::TestReport {
    let report = account_settings::test(app, id, form, Some(password))
        .await
        .map_err(|f| f.message)
        .unwrap();
    let pending = report.pending.clone().unwrap_or_default();
    println!(
        "{label}: verdict={:?} because={:?} kept={} held={} not_made={} local={:?}",
        report.verdict,
        report.moved_because,
        pending.kept.len(),
        pending.held.len(),
        pending.not_made.len(),
        report.local_mail.as_ref().map(|l| l.count),
    );
    assert_eq!(report.verdict, Some("moved"), "{label}");
    // Not saved without the confirmation.
    let refused = account_settings::save(app, id, form, Some(password), &SaveChoices::default())
        .await
        .map_err(|f| f.message)
        .unwrap();
    assert!(!refused.saved, "{label}: saved without the confirmation");
    let started = std::time::Instant::now();
    let saved = account_settings::save(
        app,
        id,
        form,
        Some(password),
        &SaveChoices {
            switch_mailbox: true,
            ..choices
        },
    )
    .await
    .map_err(|f| f.message)
    .unwrap();
    assert!(saved.saved, "{label}: not saved");
    assert!(!app.store.pending_secret(id).unwrap());
    println!("{label}: switched in {} ms", started.elapsed().as_millis());
    report
}

fn stored_count(app: &App, id: AccountId) -> usize {
    let mut n = 0;
    for f in app.store.mailboxes(id).unwrap() {
        n += app
            .store
            .emails_in_mailbox(f.id, ListSort::default(), 0, 100_000)
            .unwrap()
            .len();
    }
    n
}

/// Runs the account's queue once against its server.
async fn run_queue(app: &App, id: AccountId) -> usize {
    let mut backend = mail::connect_account(app, id)
        .await
        .map_err(|e| e.message)
        .unwrap();
    let report = queue::run_due(&mut backend, &app.store, &SystemClock, id)
        .await
        .unwrap();
    report.done
}

#[test]
#[ignore = "needs a JMAP and an IMAP test server and the Keychain"]
#[allow(clippy::too_many_lines)]
fn dev_server_account_switch_imap() {
    let (app, dir) = test_app("switch-imap");
    let app = std::sync::Arc::new(app);
    let shared = std::sync::Arc::clone(&app);
    let s = crate::dev_server_imap_test::settings();
    let outcome = std::thread::spawn(move || {
        tauri::async_runtime::block_on(async move {
            let app = shared;
            let tag = tag();
            let account = mail::add_imap_account(&app, s.address.clone(), &s.user, s.credential.password().unwrap_or_default())
                .await
                .unwrap();
            let id = account.id;
            app.store.set_account_colour(id, Some(6)).unwrap();
            mail::sync(&app, id).await.unwrap();
            let imap_form = account_settings::form(&app, id).unwrap().settings;
            // One tagged synthetic message, appended to the Inbox.
            let inbox = app
                .store
                .mailboxes(id)
                .unwrap()
                .into_iter()
                .find(|m| m.role == Some(MailboxRole::Inbox))
                .unwrap();
            let message_id = format!("{tag}-imap@example.test");
            {
                let mut backend = mail::connect_account(&app, id).await.map_err(|e| e.message).unwrap();
                let results = backend
                    .import_emails(vec![ImportRequest {
                        raw: raw(&tag, "imap"),
                        mailbox: inbox.remote_id.clone(),
                        keywords: vec![Keyword::new(Keyword::SEEN)],
                        received_at: Some(SystemClock.now_unix_millis() / 1000),
                    }])
                    .await
                    .unwrap();
                println!("imap: appended={}", results.len());
            }
            mail::sync(&app, id).await.unwrap();
            let found = app.store.emails_by_message_id(id, &message_id).unwrap();
            assert_eq!(found.len(), 1, "the tagged message is stored");
            // A flag change that waits in the queue (no runner here).
            queue::set_keyword(&app.store, &SystemClock, found[0], Keyword::FLAGGED, true)
                .unwrap();

            // To the JMAP test account: another protocol, rebuilt.
            let report = switch_to(
                &app,
                id,
                &jmap_form(),
                &var("NOMAILER_DEV_PASSWORD"),
                SaveChoices::default(),
                "imap to jmap",
            )
            .await;
            assert_eq!(report.moved_because, Some("protocol"));
            assert_eq!(report.pending.as_ref().map(|p| p.held.len()), Some(1));
            let after = app.store.account(id).unwrap().unwrap();
            assert_eq!(after.colour, Some(6), "the colour stays");
            assert!(app.store.mailboxes(id).unwrap().is_empty());
            assert_eq!(app.store.held_changes(id).unwrap().len(), 1);
            let sync = mail::sync(&app, id).await.unwrap();
            let held = app.store.held_changes(id).unwrap();
            println!(
                "imap to jmap: sync full={} stored={} messages={} fingerprint={} held={} dropped={}",
                sync.full,
                sync.stored,
                stored_count(&app, id),
                app.store
                    .server_fingerprint(id)
                    .unwrap()
                    .is_some_and(|f| f.starts_with("jmap1:")),
                held.len(),
                held.iter().filter(|h| h.dropped).count()
            );
            assert!(sync.full);

            // Back to the IMAP mailbox: moved again.
            switch_to(
                &app,
                id,
                &imap_form,
                s.credential.password().unwrap_or_default(),
                SaveChoices::default(),
                "jmap to imap",
            )
            .await;
            let sync = mail::sync(&app, id).await.unwrap();
            let found = app.store.emails_by_message_id(id, &message_id).unwrap();
            let flagged = found.first().is_some_and(|e| {
                app.store
                    .email(*e)
                    .unwrap()
                    .is_some_and(|row| row.keywords.contains(&Keyword::new(Keyword::FLAGGED)))
            });
            let held_left = app.store.held_changes(id).unwrap().len();
            println!(
                "jmap to imap: sync full={} found={} held change made={flagged} held left={held_left}",
                sync.full,
                found.len()
            );
            assert_eq!(found.len(), 1);
            if held.iter().all(|h| !h.dropped) {
                assert!(flagged, "the held flag change was made again");
                assert_eq!(held_left, 0);
                let done = run_queue(&app, id).await;
                println!("jmap to imap: queue done={done}");
                assert!(done >= 1);
            }
            // Clean up: the tagged message goes for good.
            let remote = app.store.email_locator(found[0]).unwrap().unwrap().remote_id;
            app.store
                .queue_email_change(
                    id,
                    &remote,
                    &nomailer_core::backend::mail::EmailChange::Destroy,
                    SystemClock.now_unix_millis(),
                )
                .unwrap();
            let done = run_queue(&app, id).await;
            mail::sync(&app, id).await.unwrap();
            let left = app.store.emails_by_message_id(id, &message_id).unwrap().len();
            println!("imap: clean-up queue done={done} tagged left={left}");
            assert_eq!(left, 0);
            mail::remove_account(&app, id).await.unwrap();
        })
    })
    .join();
    clean_up(&app, &dir, outcome.is_ok());
}

struct Quiet;

impl ImportControl for Quiet {
    fn stop_requested(&self) -> bool {
        false
    }

    fn progress(&self, _: &ImportProgress) {}
}

/// Stores a synthetic message as one the POP3 account downloaded.
fn store_downloaded(app: &App, id: AccountId, tag: &str, part: &str, flagged: bool) -> EmailId {
    let raw = raw(tag, part);
    let inbox = app
        .store
        .mailboxes(id)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
        .unwrap();
    let mut keywords = std::collections::BTreeSet::new();
    keywords.insert(Keyword::new(Keyword::SEEN));
    if flagged {
        keywords.insert(Keyword::new(Keyword::FLAGGED));
    }
    let remote = RemoteEmailId(format!("u:{tag}-{part}"));
    app.store
        .upsert_emails(
            id,
            &[EmailSummary {
                importance: Default::default(),
                cc: Vec::new(),
                id: remote.clone(),
                mailboxes: vec![inbox.remote_id],
                message_id: Some(format!("{tag}-{part}@example.test")),
                thread_id: None,
                references: Vec::new(),
                subject: Some(format!("[{tag}] {part}")),
                from: vec![EmailAddress {
                    name: Some("nomailer test".into()),
                    email: "sender@example.test".into(),
                }],
                to: Vec::new(),
                received_at: Some(SystemClock.now_unix_millis() / 1000),
                keywords,
                size: raw.len() as u64,
                preview: None,
                has_attachment: false,
            }],
        )
        .unwrap();
    let email = app.store.email_by_remote(id, &remote).unwrap().unwrap();
    app.store.set_raw_body(email, &raw, 1).unwrap();
    app.store.recount_mailboxes(id).unwrap();
    email
}

/// Runs an upload job to its end on a thread of its own, as the import
/// thread does (the job drives its own runtime).
fn run_upload(app: &App, job: nomailer_core::import::ImportJobId, mode: &str) {
    let info = app.store.import_job(job).unwrap().unwrap();
    let end = std::thread::scope(|s| {
        s.spawn(|| crate::upload::work(app, &info, mode, &Quiet))
            .join()
            .unwrap()
    })
    .unwrap();
    assert_eq!(end, nomailer_core::import::RunEnd::Done);
}

fn job_counts(app: &App, job: nomailer_core::import::ImportJobId) -> (u32, u32, u32) {
    let mut out = (0, 0, 0);
    for f in app.store.import_folders(job).unwrap() {
        let c = app.store.import_counts(f.id).unwrap();
        out.0 += c.done;
        out.1 += c.failed;
        out.2 += c.skipped;
    }
    out
}

#[test]
#[ignore = "needs a JMAP and a POP3 test server and the Keychain"]
#[allow(clippy::too_many_lines)]
fn dev_server_account_switch_pop3() {
    let (app, dir) = test_app("switch-pop3");
    let app = std::sync::Arc::new(app);
    let shared = std::sync::Arc::clone(&app);
    let address: Pop3Address = crate::dev_server_pop3_test::address();
    let password = var("NOMAILER_DEV_IMAP_PASSWORD");
    let outcome = std::thread::spawn(move || {
        tauri::async_runtime::block_on(async move {
            let app = shared;
            let tag = tag();
            let account =
                mail::add_pop3_account(&app, address.clone(), &address.address, &password)
                    .await
                    .unwrap();
            let id = account.id;
            // The POP3 folders without a download: nothing on the test
            // mailbox is read or deleted.
            {
                let mut backend = mail::connect_account(&app, id)
                    .await
                    .map_err(|e| e.message)
                    .unwrap();
                let folders = backend.list_mailboxes().await.unwrap();
                app.store.replace_mailboxes(id, &folders).unwrap();
            }
            let a = store_downloaded(&app, id, &tag, "a", true);
            let b = store_downloaded(&app, id, &tag, "b", false);

            let report = switch_to(
                &app,
                id,
                &jmap_form(),
                &var("NOMAILER_DEV_PASSWORD"),
                SaveChoices::default(),
                "pop3 to jmap",
            )
            .await;
            assert_eq!(report.moved_because, Some("protocol"));
            assert!(
                report
                    .local_mail
                    .as_ref()
                    .is_some_and(|l| l.from_downloads && l.count == 2)
            );
            let folders = app.store.mailboxes(id).unwrap();
            let local: Vec<_> = folders.iter().filter(|m| m.local).collect();
            println!(
                "pop3 to jmap: local folders={} local messages={}",
                local.len(),
                app.store.local_mail_usage(id).unwrap().0
            );
            assert!(local.iter().any(|m| on_computer(&m.remote_id.0)));
            assert_eq!(app.store.local_mail_usage(id).unwrap().0, 2);
            assert!(app.store.raw_body(a).unwrap().is_some(), "the body stays");
            let sync = mail::sync(&app, id).await.unwrap();
            println!(
                "pop3 to jmap: sync full={} stored={} local kept={}",
                sync.full,
                sync.stored,
                app.store.local_mail_usage(id).unwrap().0
            );
            assert_eq!(app.store.local_mail_usage(id).unwrap().0, 2);
            assert!(app.store.local_duplicates(id).unwrap().is_empty());

            // Message a into a new tagged folder; its local copy goes.
            let job = crate::upload::create(
                &app,
                id,
                &tag,
                &tag,
                &[SourceFolder {
                    key: format!("emails:{}", a.0),
                    parent: None,
                    name: tag.clone(),
                    items: 1,
                    selected: true,
                    kind: FolderKind::Mail,
                }],
                false,
            )
            .unwrap();
            run_upload(&app, job, "move");
            let counts = job_counts(&app, job);
            println!(
                "upload move: done={} failed={} skipped={}",
                counts.0, counts.1, counts.2
            );
            assert_eq!(counts, (1, 0, 0));
            assert!(app.store.email(a).unwrap().is_none(), "the local copy went");
            app.store.delete_import_job(job).unwrap();
            mail::sync(&app, id).await.unwrap();
            let target = app
                .store
                .mailboxes(id)
                .unwrap()
                .into_iter()
                .find(|m| !m.local && m.name == tag)
                .expect("the tagged folder");
            // Message b with a copy kept: it then counts as a duplicate.
            let job = crate::upload::prepare(
                &app,
                id,
                &crate::upload::Source::Emails(vec![b]),
                target.id,
                true,
            )
            .unwrap();
            run_upload(&app, job, "keep");
            let counts = job_counts(&app, job);
            println!(
                "upload keep: done={} failed={} skipped={}",
                counts.0, counts.1, counts.2
            );
            assert_eq!(counts, (1, 0, 0));
            app.store.delete_import_job(job).unwrap();
            mail::sync(&app, id).await.unwrap();
            let on_server = app
                .store
                .emails_in_mailbox(target.id, ListSort::default(), 0, 100)
                .unwrap();
            let flagged = on_server
                .iter()
                .filter(|e| e.keywords.contains(&Keyword::new(Keyword::FLAGGED)))
                .count();
            let duplicates = app.store.local_duplicates(id).unwrap().len();
            println!(
                "server folder: messages={} flagged={flagged}; duplicates={duplicates}",
                on_server.len()
            );
            assert_eq!(on_server.len(), 2);
            assert_eq!(flagged, 1, "the flag went up with the message");
            // The duplicate count needs complete folders; the tagged folder
            // was listed to its end by the sync, the account's others may
            // not be, so the store is asked directly.
            assert_eq!(duplicates, 1);
            let removed = app
                .store
                .delete_local_emails(id, &app.store.local_duplicates(id).unwrap())
                .unwrap();
            assert_eq!(removed, 1);
            assert_eq!(app.store.local_mail_usage(id).unwrap().0, 0);

            // Clean up: the tagged folder goes with its messages.
            app.store
                .queue_mailbox_change(
                    id,
                    &MailboxChange::Destroy {
                        mailboxes: vec![target.remote_id.clone()],
                        emails: Vec::new(),
                    },
                    SystemClock.now_unix_millis(),
                )
                .unwrap();
            let done = run_queue(&app, id).await;
            mail::sync(&app, id).await.unwrap();
            let left = app
                .store
                .mailboxes(id)
                .unwrap()
                .iter()
                .any(|m| m.name == tag);
            println!("pop3: clean-up queue done={done} tagged folder left={left}");
            assert!(!left);
            mail::remove_account(&app, id).await.unwrap();
        })
    })
    .join();
    clean_up(&app, &dir, outcome.is_ok());
}
