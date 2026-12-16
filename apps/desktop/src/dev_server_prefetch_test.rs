//! The body prefetch and the body cache against a JMAP test server (card
//! ux-35, D49), through the shell's own functions: the account is added and
//! synced, its background work runs to the end with a one-month window
//! (headers of every folder, then bodies), then again with a 1 MiB limit,
//! which must evict down to it and stop the prefetch at a cut; an evicted
//! message is opened again. Temporary database and the `.test` Keychain
//! service. Prints counts only: no host, user, folder name, subject or
//! address. SENDS NO MAIL and writes nothing to the server.
//!
//! `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=…
//! cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_prefetch`
//!
//! `NOMAILER_DEV_BACKFILL_PACE_MS` sets the wait between steps (default
//! 1000, as the background thread waits).

use std::time::{Duration, Instant};

use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::prefetch::{MAX_PREFETCH_SIZE, window_start};
use nomailer_core::shell::Store;
use nomailer_core::shell::persistence::BodyQuery;
use nomailer_core::sync::raw_message;

use crate::dev_server_backfill_test::app;
use crate::mail;
use crate::platform::unix_seconds;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

#[test]
#[ignore = "needs a JMAP test server and the Keychain"]
fn dev_server_prefetch() {
    let dir = std::env::temp_dir().join(format!("nomailer-prefetch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let app = app(&dir);
    let pace = Duration::from_millis(
        std::env::var("NOMAILER_DEV_BACKFILL_PACE_MS")
            .ok()
            .and_then(|v| v.parse().ok())
            .unwrap_or(1000),
    );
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
        mail::sync_checked(&app, id, true).await.unwrap();
        let missing = |since: Option<i64>| {
            app.store
                .emails_without_body(
                    id,
                    &BodyQuery {
                        received_since: since,
                        skip_roles: vec![MailboxRole::Junk, MailboxRole::Trash],
                        max_size: MAX_PREFETCH_SIZE,
                        limit: 100_000,
                        mailbox: None,
                    },
                )
                .unwrap()
                .len()
        };

        // One month, the default limit: every body in the window comes.
        app.store.set_body_policy(id, 1, 2048).unwrap();
        let started = Instant::now();
        let (stored, evicted) = crate::backfill::run_to_done(&app, id, pace).await.unwrap();
        let window = window_start(unix_seconds(), 1);
        let usage = app.store.body_usage(id).unwrap();
        println!(
            "one month: stored={stored} evicted={evicted} usage_kib={} missing_in_window={} \
             missing_all={} in {} s",
            usage / 1024,
            missing(window),
            missing(None),
            started.elapsed().as_secs()
        );
        assert_eq!(missing(window), 0, "every body in the window is stored");
        assert_eq!(evicted, 0);

        // 1 MiB: evicted down to it, the prefetch stops at a cut.
        app.store.set_body_policy(id, 1, 1).unwrap();
        let (stored, evicted) = crate::backfill::run_to_done(&app, id, pace).await.unwrap();
        let usage = app.store.body_usage(id).unwrap();
        let cut = app.store.body_policy(id).unwrap().cut;
        println!(
            "1 MiB: stored={stored} evicted={evicted} usage_kib={} cut_set={}",
            usage / 1024,
            cut.is_some()
        );
        assert!(usage <= 1024 * 1024, "within the limit");

        // An evicted message opens again from the server.
        let evicted_one = app
            .store
            .emails_without_body(
                id,
                &BodyQuery {
                    received_since: window,
                    skip_roles: vec![MailboxRole::Junk, MailboxRole::Trash],
                    max_size: MAX_PREFETCH_SIZE,
                    limit: 1,
                    mailbox: None,
                },
            )
            .unwrap();
        if let Some(c) = evicted_one.first() {
            let Ok(mut backend) = mail::connect_account(&app, id).await else {
                panic!("could not connect again");
            };
            let raw = raw_message(&mut backend, &app.store, c.email, unix_seconds())
                .await
                .unwrap();
            println!("reopened: octets={}", raw.len());
            assert!(app.store.raw_body(c.email).unwrap().is_some());
        } else {
            println!("reopened: nothing was evicted inside the window");
        }
        mail::remove_account(&app, id).await.unwrap();
    });
    let _ = std::fs::remove_dir_all(&dir);
}
