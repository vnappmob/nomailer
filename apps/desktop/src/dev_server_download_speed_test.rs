//! Download speed and batched contents against a JMAP test server (card
//! perf-07, D109), through the shell's own functions. Temporary database
//! and the `.test` Keychain service. Prints counts, sizes and timings only:
//! no host, user, folder name, subject or address. SENDS NO MAIL and writes
//! nothing to the server.
//!
//! First, a sample of messages (`NOMAILER_DEV_SPEED_SAMPLE`, default 200)
//! is fetched in groups with `Blob/get` and again one blob download at a
//! time; every message must be byte for byte the same. Then, for each speed
//! in `NOMAILER_DEV_SPEEDS` (default `fast,standard,slow`), a fresh copy of
//! the account runs its background work to the end as the background
//! thread paces it, and the time, the requests the core counted, the
//! requests a minute overall and in the busiest minute are printed.
//!
//! `NOMAILER_DEV_SPEED_HOLD_S=<n>` keeps the store open n seconds after each
//! speed's run, for a reading of the process's memory from outside.
//!
//! `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=…
//! cargo test -p nomailer-desktop --bin nomailer-desktop -- --ignored
//! --nocapture dev_server_download_speed`

use std::time::{Duration, Instant};

use nomailer_core::backend::mail::{MailBackend, MailboxRole, RemoteEmailId};
use nomailer_core::model::DownloadSpeed;
use nomailer_core::prefetch::MAX_PREFETCH_SIZE;
use nomailer_core::shell::Store;
use nomailer_core::shell::persistence::BodyQuery;

use crate::backend::AccountBackend;
use crate::dev_server_backfill_test::app;
use crate::mail::{self, App};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn temp_dir(tag: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("nomailer-speed-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

async fn add(app: &App) -> nomailer_core::model::AccountId {
    let id = mail::add_account(
        app,
        &var("NOMAILER_DEV_URL"),
        &var("NOMAILER_DEV_USER"),
        &var("NOMAILER_DEV_PASSWORD"),
    )
    .await
    .unwrap()
    .id;
    mail::sync_checked(app, id, true).await.unwrap();
    id
}

/// The most requests counted in any 60 seconds.
fn busiest_minute(steps: &[(Duration, u32)]) -> u32 {
    let mut most = 0;
    let mut sum = 0;
    let mut first = 0;
    for (at, n) in steps {
        sum += n;
        while *at - steps[first].0 > Duration::from_secs(60) {
            sum -= steps[first].1;
            first += 1;
        }
        most = most.max(sum);
    }
    most
}

#[test]
#[ignore = "needs a JMAP test server and the Keychain"]
fn dev_server_download_speed() {
    let sample: usize = std::env::var("NOMAILER_DEV_SPEED_SAMPLE")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(200);
    let speeds: Vec<DownloadSpeed> = std::env::var("NOMAILER_DEV_SPEEDS")
        .unwrap_or_else(|_| "fast,standard,slow".into())
        .split(',')
        .map(|s| DownloadSpeed::parse(s.trim()).expect("a speed"))
        .collect();

    tauri::async_runtime::block_on(async {
        // Blob/get against single downloads.
        if sample > 0 {
            let dir = temp_dir("bytes");
            let app = app(&dir);
            let id = add(&app).await;
            let candidates = app
                .store
                .emails_without_body(
                    id,
                    &BodyQuery {
                        received_since: None,
                        skip_roles: vec![MailboxRole::Junk, MailboxRole::Trash],
                        max_size: MAX_PREFETCH_SIZE,
                        limit: u32::try_from(sample).unwrap_or(u32::MAX),
                        mailbox: None,
                    },
                )
                .unwrap();
            let mut remote: Vec<RemoteEmailId> = Vec::new();
            for c in &candidates {
                if let Some(l) = app.store.email_locator(c.email).unwrap() {
                    remote.push(l.remote_id);
                }
            }
            let groups: Vec<Vec<RemoteEmailId>> = remote.chunks(25).map(<[_]>::to_vec).collect();
            let AccountBackend::Jmap(mut backend) = mail::connect_account(&app, id)
                .await
                .map_err(|e| e.message)
                .unwrap()
            else {
                panic!("the test account is a JMAP account");
            };
            let fetch = backend.raw_fetch();
            println!(
                "blob_get={} max_parallel={} sample={}",
                fetch.batched,
                fetch.max_parallel,
                remote.len()
            );
            assert!(
                fetch.batched,
                "the test server offers urn:ietf:params:jmap:blob"
            );
            let started = Instant::now();
            let batched = backend.fetch_raw_groups(&groups, u64::MAX).await;
            let batched_ms = started.elapsed().as_millis();
            backend.set_blob_get(false);
            let started = Instant::now();
            let single = backend.fetch_raw_groups(&groups, u64::MAX).await;
            let single_ms = started.elapsed().as_millis();
            println!(
                "requests: blob_get={} downloads={}",
                batched.requests, single.requests
            );
            let (mut same, mut differ, mut bytes) = (0usize, 0usize, 0usize);
            for (a, b) in batched.groups.into_iter().zip(single.groups) {
                let a = a.expect("Blob/get group");
                let b = b.expect("download group");
                let mut b: std::collections::HashMap<_, _> = b.into_iter().collect();
                for (rid, raw) in a {
                    match b.remove(&rid) {
                        Some(other) if other == raw => {
                            same += 1;
                            bytes += raw.len();
                        }
                        _ => differ += 1,
                    }
                }
                differ += b.len();
            }
            println!(
                "bytes: same={same} differ={differ} kib={} blob_get_ms={batched_ms} \
                 downloads_ms={single_ms}",
                bytes / 1024
            );
            mail::remove_account(&app, id).await.unwrap();
            drop(app);
            let _ = std::fs::remove_dir_all(&dir);
            assert_eq!(differ, 0, "Blob/get must give the same bytes");
        }

        for speed in speeds {
            let dir = temp_dir(speed.as_str());
            let app = app(&dir);
            let added = Instant::now();
            let id = add(&app).await;
            let first_sync = added.elapsed();
            app.store.set_download_speed(id, speed).unwrap();
            let run = crate::backfill::run_paced(&app, id).await.unwrap();
            let requests: u32 = run.steps.iter().map(|(_, n)| n).sum();
            let minutes = run.elapsed.as_secs_f64() / 60.0;
            println!(
                "speed={} elapsed_s={:.1} recent_s={:.1} steps={} pages={} bodies={} \
                 requests={requests} per_minute={:.0} busiest_minute={} failures={}",
                speed.as_str(),
                run.elapsed.as_secs_f64(),
                run.recent_until.map_or(0.0, |d| d.as_secs_f64()),
                run.steps.len(),
                run.pages,
                run.bodies,
                f64::from(requests) / minutes.max(1.0 / 60.0),
                busiest_minute(&run.steps),
                run.failures,
            );
            println!(
                "speed={} add_and_sync_s={:.1} headers_until_s={:.1} in_backfill_s={:.1} \
                 in_bodies_s={:.1} asleep_s={:.1} body_mib={:.1}",
                speed.as_str(),
                first_sync.as_secs_f64(),
                run.headers_until.map_or(0.0, |d| d.as_secs_f64()),
                run.in_backfill.as_secs_f64(),
                run.in_bodies.as_secs_f64(),
                run.asleep.as_secs_f64(),
                run.body_bytes as f64 / 1_048_576.0,
            );
            // `NOMAILER_DEV_SPEED_HOLD_S=<n>` keeps the account and its
            // store open for n seconds after the run, so that the process's
            // memory can be read from outside (card perf-08).
            if let Some(hold) = std::env::var("NOMAILER_DEV_SPEED_HOLD_S")
                .ok()
                .and_then(|v| v.parse::<u64>().ok())
            {
                println!("holding pid={} for {hold} s", std::process::id());
                tokio::time::sleep(Duration::from_secs(hold)).await;
            }
            mail::remove_account(&app, id).await.unwrap();
            drop(app);
            let _ = std::fs::remove_dir_all(&dir);
        }
    });
}
