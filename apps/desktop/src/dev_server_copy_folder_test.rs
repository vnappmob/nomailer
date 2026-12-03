//! Copying a folder to another account (card ux-61, D66) against the IMAP
//! test mailbox and the JMAP test account, through the shell's own
//! functions, with a temporary database and the `.test` Keychain service.
//! A tagged folder with a tagged subfolder is created on the IMAP mailbox
//! with three synthetic messages (appended, nothing sent); the stored
//! bodies are evicted so the copy fetches them from the IMAP server; the
//! folder and its subfolder are copied to the top level of the JMAP
//! account; the copy is checked (counts, flags) and run again, when every
//! message must be skipped as a duplicate; the IMAP folder must be
//! unchanged. Both tagged folders are deleted afterwards, also after a
//! failed step. Prints counts only; never a host, user name or password.
//! Ignored by default; run with the JMAP variables of `dev_server_accounts`
//! and the IMAP variables of `dev_server_imap`, and
//! `cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_copy_folder`.

use std::time::Duration;

use nomailer_core::backend::import::{ImportRequest, MailImport as _};
use nomailer_core::backend::mail::Keyword;
use nomailer_core::housekeeping;
use nomailer_core::import::{ImportControl, ImportJobId, ImportProgress, ImportStore as _, RunEnd};
use nomailer_core::model::{AccountId, ListSort, MailboxId};
use nomailer_core::queue;
use nomailer_core::shell::persistence::Eviction;
use nomailer_core::shell::{Clock, Store};

use crate::dev_server_account_settings_test::{clean_up, test_app, var};
use crate::mail::{self, App};
use crate::platform::SystemClock;

fn tag() -> String {
    format!(
        "nomailer-ux61-{}-{}",
        std::process::id(),
        SystemClock.now_unix_millis()
    )
}

fn raw(tag: &str, part: &str) -> Vec<u8> {
    let now = SystemClock.now_unix_millis() / 1000;
    format!(
        "From: nomailer test <sender@example.test>\r\nTo: nomailer test <rcpt@example.test>\r\n\
         Subject: [{tag}] {part}\r\nMessage-ID: <{tag}-{part}@example.test>\r\n\
         Date: {}\r\nMIME-Version: 1.0\r\nContent-Type: text/plain; charset=utf-8\r\n\r\n\
         Synthetic message for the copy test.\r\n",
        nomailer_core::mime::rfc5322_date(now)
    )
    .into_bytes()
}

struct Quiet;

impl ImportControl for Quiet {
    fn stop_requested(&self) -> bool {
        false
    }

    fn progress(&self, _: &ImportProgress) {}
}

/// Runs a copy job on a thread of its own, as the import thread does (the
/// job drives the runtime itself). Returns (done, failed, skipped).
fn run_copy(app: &App, job: ImportJobId) -> (u32, u32, u32) {
    let info = app.store.import_job(job).unwrap().unwrap();
    let end = std::thread::scope(|s| {
        s.spawn(|| crate::copy::work(app, &info, &Quiet))
            .join()
            .unwrap()
    });
    assert_eq!(end, Ok(RunEnd::Done));
    let mut out = (0, 0, 0);
    for f in app.store.import_folders(job).unwrap() {
        let c = app.store.import_counts(f.id).unwrap();
        out.0 += c.done;
        out.1 += c.failed;
        out.2 += c.skipped;
    }
    out
}

fn folder_named(app: &App, account: AccountId, name: &str) -> Option<MailboxId> {
    app.store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.name == name)
        .map(|m| m.id)
}

/// (messages, seen, flagged, answered) of a folder in the store.
fn flags(app: &App, folder: MailboxId) -> (usize, usize, usize, usize) {
    let rows = app
        .store
        .emails_in_mailbox(folder, ListSort::default(), 0, 1000)
        .unwrap();
    let has = |k: &str| {
        rows.iter()
            .filter(|r| r.keywords.contains(&Keyword::new(k)))
            .count()
    };
    (
        rows.len(),
        has(Keyword::SEEN),
        has(Keyword::FLAGGED),
        has("$answered"),
    )
}

/// Deletes a tagged folder through the queue: into Deleted Items, then for
/// good, as the user would.
async fn delete_folder(app: &App, account: AccountId, name: &str) -> bool {
    for _ in 0..2 {
        let Some(id) = folder_named(app, account, name) else {
            return true;
        };
        if housekeeping::delete_mailbox(&app.store, &SystemClock, id).is_err() {
            return false;
        }
        if let Ok(mut backend) = mail::connect_account(app, account).await {
            let _ = queue::run_due(&mut backend, &app.store, &SystemClock, account).await;
        }
        let _ = mail::sync(app, account).await;
    }
    folder_named(app, account, name).is_none()
}

/// Runs `f` to its end; false when a step panicked, so the clean-up still runs.
fn block<F: std::future::Future<Output = ()>>(f: F) -> bool {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        tauri::async_runtime::block_on(f);
    }))
    .is_ok()
}

#[test]
#[ignore = "needs a JMAP and an IMAP test server and the Keychain"]
#[allow(clippy::too_many_lines)]
fn dev_server_copy_folder() {
    let (app, dir) = test_app("copy-folder");
    let tag = tag();
    let top = format!("{tag}-top");
    let sub = format!("{tag}-sub");
    let s = crate::dev_server_imap_test::settings();
    let mut ids: Option<(AccountId, AccountId)> = None;
    let mut ok = block(async {
        let imap = mail::add_imap_account(
            &app,
            s.address.clone(),
            &s.user,
            s.credential.password().unwrap_or_default(),
        )
        .await
        .unwrap()
        .id;
        let jmap = mail::add_account(
            &app,
            &var("NOMAILER_DEV_URL"),
            &var("NOMAILER_DEV_USER"),
            &var("NOMAILER_DEV_PASSWORD"),
        )
        .await
        .unwrap()
        .id;
        ids = Some((imap, jmap));
        mail::sync(&app, jmap).await.unwrap();
        let mut backend = mail::connect_account(&app, imap)
            .await
            .map_err(|e| e.message)
            .unwrap();
        let parent = backend.create_mailbox(&top, None).await.unwrap();
        let child = backend.create_mailbox(&sub, Some(&parent)).await.unwrap();
        let now = SystemClock.now_unix_millis() / 1000;
        let request = |part: &str, keywords: &[&str], mailbox| ImportRequest {
            raw: raw(&tag, part),
            mailbox,
            keywords: keywords.iter().map(|k| Keyword::new(k)).collect(),
            received_at: Some(now),
        };
        let results = backend
            .import_emails(vec![
                request("one", &[Keyword::SEEN, Keyword::FLAGGED], parent.clone()),
                request("two", &[Keyword::SEEN, "$answered"], parent.clone()),
                request("three", &[], child.clone()),
            ])
            .await
            .unwrap();
        println!("imap: appended={}", results.len());
        mail::sync(&app, imap).await.unwrap();
        if mail::backfills(&app, imap) {
            crate::backfill::run_to_done(&app, imap, Duration::from_millis(200))
                .await
                .unwrap();
        }
        let evicted = app
            .store
            .evict_bodies(
                imap,
                &Eviction {
                    target: 0,
                    window_start: None,
                    in_window_before: None,
                    keep: &[],
                },
            )
            .unwrap();
        println!("imap: bodies evicted={}", evicted.count);
    });
    if let (true, Some((imap, jmap))) = (ok, ids) {
        let source = folder_named(&app, imap, &top).expect("the tagged folder is stored");
        let before = flags(&app, source);
        println!(
            "imap: folder messages={} seen={} flagged={} answered={}",
            before.0, before.1, before.2, before.3
        );
        let stored_bodies = app
            .store
            .emails_in_mailbox(source, ListSort::default(), 0, 1000)
            .unwrap()
            .iter()
            .filter(|r| matches!(app.store.raw_body(r.id), Ok(Some(_))))
            .count();
        println!("imap: bodies stored before the copy={stored_bodies}");

        let job = crate::copy::prepare(&app, source, true, jmap, None).unwrap();
        let first = run_copy(&app, job);
        println!(
            "copy 1: done={} failed={} skipped={}",
            first.0, first.1, first.2
        );
        ok &= first == (3, 0, 0);

        let checked = block(async {
            mail::sync(&app, jmap).await.unwrap();
        });
        ok &= checked;
        let copied_top = folder_named(&app, jmap, &top);
        let copied_sub = folder_named(&app, jmap, &sub);
        let top_flags = copied_top.map(|f| flags(&app, f));
        let sub_flags = copied_sub.map(|f| flags(&app, f));
        let sub_parent_ok = copied_sub
            .and_then(|f| app.store.mailbox(f).unwrap())
            .zip(copied_top.and_then(|f| app.store.mailbox(f).unwrap()))
            .is_some_and(|(s, t)| s.parent == Some(t.remote_id));
        println!(
            "jmap: top={:?} sub={:?} sub under top={sub_parent_ok}",
            top_flags, sub_flags
        );
        ok &= top_flags == Some((2, 2, 1, 1)) && sub_flags == Some((1, 0, 0, 0)) && sub_parent_ok;

        // Again: everything is already there.
        app.store.delete_import_job(job).unwrap();
        let job = crate::copy::prepare(&app, source, true, jmap, None).unwrap();
        let second = run_copy(&app, job);
        println!(
            "copy 2: done={} failed={} skipped={}",
            second.0, second.1, second.2
        );
        ok &= second == (0, 0, 3);
        app.store.delete_import_job(job).unwrap();

        // The source is unchanged.
        let synced = block(async {
            mail::sync(&app, imap).await.unwrap();
        });
        let after = flags(&app, source);
        println!("imap: unchanged={}", synced && after == before);
        ok &= synced && after == before;
    }
    // Clean up, also after a failed step.
    if let Some((imap, jmap)) = ids {
        let cleaned = block(async {
            let jmap_gone = delete_folder(&app, jmap, &top).await;
            let imap_gone = delete_folder(&app, imap, &top).await;
            println!("clean-up: jmap folder gone={jmap_gone} imap folder gone={imap_gone}");
            assert!(jmap_gone && imap_gone);
            mail::remove_account(&app, imap).await.unwrap();
            mail::remove_account(&app, jmap).await.unwrap();
        });
        ok &= cleaned;
    }
    clean_up(&app, &dir, ok);
}
