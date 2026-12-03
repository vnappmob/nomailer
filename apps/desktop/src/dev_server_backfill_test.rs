//! The header backfill and the reconciliation against a test server (D49,
//! cards ux-33 and ux-34), through the shell's own functions: the account
//! is added and synced, every folder is listed to the end a page at a time
//! with a sync part way, the stored counts are compared with the server's,
//! and the repair is shown to put right a message removed from the store
//! and a message the server never had (both made in the local store only;
//! nothing is written to the server). Temporary database and the `.test`
//! Keychain service. Prints counts and timings only: no host, user,
//! folder name, subject or address.
//!
//! JMAP: `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=…
//! cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_backfill`
//!
//! IMAP: `dev_server_imap_backfill` in `dev_server_imap_test`, which runs
//! [`run`] with the variables of `dev_server_imap`.
//!
//! `NOMAILER_DEV_BACKFILL_PACE_MS` sets the wait between pages (default
//! 1000, as the background thread waits).

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, mpsc};
use std::time::{Duration, Instant};

use nomailer_core::backend::mail::{EmailSummary, RemoteEmailId};
use nomailer_core::model::{AccountId, MailboxId};
use nomailer_core::reconcile::{self, CheckMemo, Repair, RepairReport, RepairStep};
use nomailer_core::shell::Store;
use nomailer_core::sync::{BackfillStep, backfill_step};
use nomailer_store_sqlite::SqliteStore;

use crate::config::{self, Settings};
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::secrets::{CachedSecrets, Keychain};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

pub(crate) fn app(dir: &std::path::Path) -> App {
    let location = config::locate(dir.to_str(), "/never/used".into());
    assert_ne!(location.keychain_service, config::KEYCHAIN_SERVICE);
    let (wake, _woken) = mpsc::channel();
    App {
        store: SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap(),
        http: ReqwestHttp::new().unwrap(),
        sync_lock: Mutex::new(()),
        wake: Mutex::new(wake),
        secrets: CachedSecrets::new(Keychain::new(&location.keychain_service)),
        settings: Settings::load(dir),
        handle: OnceLock::new(),
        imap_pools: crate::imap_pool::ImapPools::default(),
        oauth: crate::oauth::OAuth::default(),
    }
}

#[test]
#[ignore = "needs a JMAP test server and the Keychain"]
fn dev_server_backfill() {
    let dir = std::env::temp_dir().join(format!("nomailer-backfill-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let app = app(&dir);
    tauri::async_runtime::block_on(async {
        let id = mail::add_account(
            &app,
            &var("NOMAILER_DEV_URL"),
            &var("NOMAILER_DEV_USER"),
            &var("NOMAILER_DEV_PASSWORD"),
        )
        .await
        .unwrap()
        .id;
        run(&app, id, true, &dir).await;
        mail::remove_account(&app, id).await.unwrap();
    });
    let _ = std::fs::remove_dir_all(&dir);
}

pub(crate) async fn run(app: &App, id: AccountId, totals_exact: bool, dir: &std::path::Path) {
    let pace = std::env::var("NOMAILER_DEV_BACKFILL_PACE_MS")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(1000);
    let t0 = Instant::now();
    mail::sync(app, id).await.unwrap();
    println!("first sync: {} ms", t0.elapsed().as_millis());
    assert!(mail::backfills(app, id), "the backend lists ids");
    let mut backend = mail::connect_account(app, id)
        .await
        .unwrap_or_else(|e| panic!("connect: {}", e.message));

    let start = Instant::now();
    let (mut pages, mut stored_total, mut slowest) = (0usize, 0usize, 0u128);
    let mut window: Vec<Instant> = Vec::new();
    let mut max_per_minute = 0usize;
    loop {
        let page = Instant::now();
        let step = backfill_step(&mut backend, &app.store, id, None)
            .await
            .unwrap_or_else(|e| panic!("backfill failed: {e} (kind {:?})", e.kind()));
        slowest = slowest.max(page.elapsed().as_millis());
        match step {
            BackfillStep::More { stored, done, .. } => {
                pages += 1;
                stored_total += stored;
                // The ids, and the summaries when some were missing.
                for _ in 0..(1 + usize::from(stored > 0)) {
                    window.push(Instant::now());
                }
                let cut = Instant::now() - Duration::from_secs(60);
                window.retain(|t| *t > cut);
                max_per_minute = max_per_minute.max(window.len());
                if pages % 20 == 0 || done {
                    println!(
                        "page {pages}: {} ms stored={stored} done={done} after {} s",
                        page.elapsed().as_millis(),
                        start.elapsed().as_secs()
                    );
                }
            }
            BackfillStep::Done => break,
            BackfillStep::Waiting => panic!("waiting after the first sync"),
        }
        // A sync part way, as push or the timer would start one.
        if pages == 30 {
            let s = Instant::now();
            mail::sync(app, id).await.unwrap();
            println!("sync part way: {} ms", s.elapsed().as_millis());
        }
        std::thread::sleep(Duration::from_millis(pace));
    }
    println!(
        "backfill: {pages} pages, {stored_total} stored, {} s, slowest page {slowest} ms, \
         at most {max_per_minute} requests (JMAP) or commands in a minute",
        start.elapsed().as_secs()
    );

    mail::sync(app, id).await.unwrap();
    let mut backend = mail::connect_account(app, id)
        .await
        .unwrap_or_else(|e| panic!("connect: {}", e.message));
    let (memberships, mismatches) = report_counts(app, id, totals_exact);
    let size = std::fs::metadata(dir.join("nomailer.sqlite3")).map_or(0, |m| m.len());
    println!(
        "stored memberships {memberships}, folders whose total differs {mismatches}, db {} MB",
        size / 1_000_000
    );
    if totals_exact {
        assert_eq!(mismatches, 0);
    }
    let mut memo = CheckMemo::default();
    let c = Instant::now();
    let check = reconcile::check(&mut backend, &app.store, id, &mut memo)
        .await
        .unwrap();
    println!(
        "check: {} folders counted, {} differ, {} inconclusive, {} ms",
        check.counted,
        check.differ.len(),
        check.inconclusive,
        c.elapsed().as_millis()
    );
    assert!(check.differ.is_empty(), "a complete folder differs");

    // Faults made in the local store only: a stored message forgotten and
    // a message the server never had.
    let Some((folder, forgotten)) = largest_folder(app, id) else {
        println!("repair: not run, no complete folder holds mail");
        return;
    };
    let fake = fake_summary(app, folder, &forgotten);
    assert_eq!(
        app.store
            .remove_emails(id, std::slice::from_ref(&forgotten))
            .unwrap(),
        1
    );
    app.store
        .upsert_emails(id, std::slice::from_ref(&fake))
        .unwrap();
    // The faults leave the count equal; remove a second stored message so
    // the counts differ as a lost message would make them.
    let (_, second) = largest_folder(app, id).expect("a second stored message");
    app.store
        .remove_emails(id, std::slice::from_ref(&second))
        .unwrap();
    let mut memo = CheckMemo::default();
    let check = reconcile::check(&mut backend, &app.store, id, &mut memo)
        .await
        .unwrap();
    // A JMAP message also in another folder makes that one differ too;
    // repairing this folder fetches it with every membership.
    assert!(check.differ.contains(&folder));
    let r = Instant::now();
    let mut repair = Repair::start(&app.store, folder).unwrap();
    let mut steps = 0;
    let report = loop {
        steps += 1;
        match reconcile::repair_step(&mut backend, &app.store, &mut repair)
            .await
            .unwrap()
        {
            RepairStep::More => {}
            RepairStep::Done(report) => break report,
        }
    };
    println!(
        "repair: {steps} pages, fetched={} removed={} kept={}, {} ms",
        report.fetched,
        report.removed,
        report.kept,
        r.elapsed().as_millis()
    );
    assert_eq!(
        report,
        RepairReport {
            fetched: 2,
            removed: 1,
            kept: 0
        }
    );
    let check = reconcile::check(&mut backend, &app.store, id, &mut memo)
        .await
        .unwrap();
    assert!(check.differ.is_empty());
    // A repair that made the counts agree leaves none to remember (card
    // ux-39).
    assert!(app.store.repaired_counts(id).unwrap().is_empty());
    assert!(
        app.store
            .emails_by_remote(id, &[forgotten, second])
            .unwrap()
            .len()
            == 2
    );
    assert!(
        app.store
            .emails_by_remote(id, &[fake.id])
            .unwrap()
            .is_empty()
    );
}

/// Stored memberships, and the folders whose stored count differs from the
/// total of the folder list; prints one line per folder (role and counts).
fn report_counts(app: &App, id: AccountId, print: bool) -> (u64, usize) {
    let counts: HashMap<MailboxId, u32> = app
        .store
        .mailbox_stored_counts(id)
        .unwrap()
        .into_iter()
        .collect();
    let (mut all, mut differ) = (0u64, 0usize);
    for m in app.store.mailboxes(id).unwrap() {
        let stored = counts.get(&m.id).copied().unwrap_or(0);
        all += u64::from(stored);
        let same = m.total.is_none_or(|t| t == stored);
        differ += usize::from(!same);
        if print || !same {
            println!(
                "folder {:>3} role={:?} done={} stored={stored} server={:?}",
                m.id.0, m.role, m.backfill_done, m.total
            );
        }
    }
    (all, differ)
}

/// The complete folder holding the most stored messages, and the server
/// id of one of them.
fn largest_folder(app: &App, id: AccountId) -> Option<(MailboxId, RemoteEmailId)> {
    let counts = app.store.mailbox_stored_counts(id).unwrap();
    let (folder, _) = counts
        .into_iter()
        .filter(|(m, _)| {
            app.store
                .mailbox(*m)
                .unwrap()
                .is_some_and(|m| m.backfill_done)
        })
        .filter(|(_, n)| *n >= 2)
        .max_by_key(|(_, n)| *n)?;
    let one = app
        .store
        .remote_ids_in_mailbox(folder)
        .unwrap()
        .into_iter()
        .next()?;
    Some((folder, one))
}

/// A summary in `folder` under a server id of the same form the server
/// never gave out.
fn fake_summary(app: &App, folder: MailboxId, like: &RemoteEmailId) -> EmailSummary {
    let remote = app.store.mailbox(folder).unwrap().unwrap().remote_id;
    // IMAP ids are `<uidvalidity>.<uid>.<mailbox>`; JMAP ids are opaque.
    let id = match like.0.split_once('.') {
        Some((validity, rest)) => {
            let mailbox = rest.split_once('.').map_or("", |(_, m)| m);
            RemoteEmailId(format!("{validity}.4294967000.{mailbox}"))
        }
        None => RemoteEmailId("Mnomailerfake0000".into()),
    };
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id,
        mailboxes: vec![remote],
        message_id: Some("<fake@example.test>".into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Synthetic".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(0),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: false,
    }
}
