//! Opt-in measurement (cards p2-34, p2-35): the cost of an incremental
//! sync that finds nothing new, step by step, and of the syncs the app
//! runs: one with every side step (Sync, F9) and one whose side steps are
//! not due (a push sync, the IMAP poll of the folders IDLE does not watch,
//! the POP3 fallback), then the first sync of a new app run on the same
//! data, which must not read the ManageSieve server again (card p2-36).
//! Prints durations only. Temporary database and the
//! `.test` Keychain service; sends no mail and writes nothing to the
//! server. Run with `--test-threads=1`: the side-step schedule is shared by
//! the process and the temporary accounts get the same ids.

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use nomailer_core::model::AccountId;
use nomailer_core::shell::Clock;
use nomailer_store_sqlite::SqliteStore;

use crate::config::{self, Settings};
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::platform::SystemClock;
use crate::secrets::{CachedSecrets, Keychain};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn app(tag: &str) -> App {
    let dir = std::env::temp_dir().join(format!("nomailer-sync-cost-{tag}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let location = config::locate(dir.to_str(), "/never/used".into());
    assert_ne!(location.keychain_service, config::KEYCHAIN_SERVICE);
    let (wake, _woken) = mpsc::channel();
    std::mem::forget(_woken);
    App {
        store: SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap(),
        http: ReqwestHttp::new().unwrap(),
        sync_lock: Mutex::new(()),
        wake: Mutex::new(wake),
        secrets: CachedSecrets::new(Keychain::new(&location.keychain_service)),
        settings: Settings::load(&dir),
        handle: OnceLock::new(),
        imap_pools: crate::imap_pool::ImapPools::default(),
        oauth: crate::oauth::OAuth::default(),
    }
}

fn imap_address() -> nomailer_backend_imap::AccountAddress {
    use nomailer_backend_imap::{AccountAddress, Endpoint, Security};
    let p = |n: &str| var(n).parse::<u16>().unwrap();
    let smtp = p("NOMAILER_DEV_SMTP_PORT");
    AccountAddress {
        imap: Endpoint {
            host: var("NOMAILER_DEV_IMAP_HOST"),
            port: p("NOMAILER_DEV_IMAP_PORT"),
            security: Security::Tls,
        },
        smtp: Endpoint {
            host: var("NOMAILER_DEV_SMTP_HOST"),
            port: smtp,
            security: if matches!(smtp, 587 | 25) {
                Security::StartTls
            } else {
                Security::Tls
            },
        },
        address: var("NOMAILER_DEV_IMAP_USER"),
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

async fn steps(app: &App, id: AccountId, label: &str) {
    let mut rows: Vec<(&str, f64)> = Vec::new();
    let all = Instant::now();
    let t = Instant::now();
    let mut b = mail::connect_account(app, id)
        .await
        .map_err(|e| e.message)
        .unwrap();
    rows.push(("connect", ms(t.elapsed())));
    let t = Instant::now();
    let r = nomailer_core::sync::sync_account(&mut b, &app.store, id)
        .await
        .unwrap();
    rows.push(("mail sync", ms(t.elapsed())));
    assert_eq!(r.stored + r.removed, 0, "something new arrived; run again");
    let t = Instant::now();
    let _ = nomailer_core::queue::sync_identities(&mut b, &app.store, id).await;
    rows.push(("identities", ms(t.elapsed())));
    let t = Instant::now();
    let _ = nomailer_core::queue::sync_auto_replies(&mut b, &app.store, id).await;
    rows.push(("auto replies", ms(t.elapsed())));
    let t = Instant::now();
    let _ = nomailer_core::queue::sync_rules(&mut b, &app.store, &SystemClock, id).await;
    rows.push(("rules", ms(t.elapsed())));
    let t = Instant::now();
    let _ = nomailer_core::templates::sync(&mut b, &app.store, id).await;
    rows.push(("templates", ms(t.elapsed())));
    let t = Instant::now();
    let _ = nomailer_core::sync::refresh_quota(&mut b, &app.store, id).await;
    rows.push(("quota", ms(t.elapsed())));
    let t = Instant::now();
    let _ = nomailer_core::account_change::remember_fingerprint(&mut b, &app.store, id).await;
    rows.push(("fingerprint", ms(t.elapsed())));
    let t = Instant::now();
    let _ = nomailer_core::share::refresh_sharing(&mut b, &app.store, id).await;
    rows.push(("sharing", ms(t.elapsed())));
    let t = Instant::now();
    let _ = nomailer_core::directory::refresh(
        &mut b,
        &app.store,
        id,
        SystemClock.now_unix_millis(),
        false,
    )
    .await;
    rows.push(("directory (12 h)", ms(t.elapsed())));
    let t = Instant::now();
    let _ = nomailer_core::pim::sync::sync_calendars_and_contacts(&mut b, &app.store, id).await;
    rows.push(("calendars+contacts", ms(t.elapsed())));
    drop(b);
    let total = ms(all.elapsed());
    for (k, v) in rows {
        println!("cost {label} {k:<20} {v:>8.0} ms");
    }
    println!("cost {label} {:<20} {total:>8.0} ms", "sum of steps");
    for (all, name) in [(true, "every side step"), (false, "side steps not due")] {
        let mut whole = Vec::new();
        for _ in 0..5 {
            let t = Instant::now();
            mail::sync_checked(app, id, all)
                .await
                .map_err(|f| f.message)
                .unwrap();
            whole.push(ms(t.elapsed()));
        }
        whole.sort_by(f64::total_cmp);
        println!("cost {label} sync, {name} x5 (sorted ms) {whole:.0?}");
    }
}

/// The first sync, with every side step, of a new app run on the same data
/// directory: the ManageSieve probe (IMAP) or the server filters and quota
/// (POP3) of the run before stand (card p2-36). Returns the new run's app.
async fn restarted(tag: &str, id: AccountId, label: &str) -> App {
    let next = app(tag);
    let kept_at = |app: &App| {
        app.settings
            .get()
            .sieve_checks
            .get(&id.0.to_string())
            .map(|c| c.at)
    };
    let before = kept_at(&next);
    assert!(before.is_some(), "the probe was not kept");
    crate::side_steps::forget(id);
    let t = Instant::now();
    mail::sync_checked(&next, id, true)
        .await
        .map_err(|f| f.message)
        .unwrap();
    println!(
        "cost {label} first sync of a new run, every side step {:.0} ms",
        ms(t.elapsed())
    );
    // A new probe or read would have replaced the kept record.
    assert_eq!(kept_at(&next), before, "the new run probed again");
    next
}

#[test]
#[ignore = "opt-in: needs a test server"]
fn dev_server_sync_cost_jmap() {
    let app = app("jmap");
    tauri::async_runtime::block_on(async {
        let a = mail::add_account(
            &app,
            &var("NOMAILER_DEV_URL"),
            &var("NOMAILER_DEV_USER"),
            &var("NOMAILER_DEV_PASSWORD"),
        )
        .await
        .unwrap();
        crate::side_steps::forget(a.id);
        let t = Instant::now();
        mail::sync(&app, a.id).await.unwrap();
        println!("cost jmap first sync {:.0} ms", ms(t.elapsed()));
        mail::sync(&app, a.id).await.unwrap();
        steps(&app, a.id, "jmap").await;
        let _ = mail::remove_account(&app, a.id).await;
    });
}

#[test]
#[ignore = "opt-in: needs a test server"]
fn dev_server_sync_cost_imap() {
    let app = app("imap");
    tauri::async_runtime::block_on(async {
        let a = mail::add_imap_account(
            &app,
            imap_address(),
            &var("NOMAILER_DEV_IMAP_USER"),
            &var("NOMAILER_DEV_IMAP_PASSWORD"),
        )
        .await
        .unwrap();
        crate::side_steps::forget(a.id);
        let t = Instant::now();
        mail::sync(&app, a.id).await.unwrap();
        println!("cost imap first sync {:.0} ms", ms(t.elapsed()));
        mail::sync(&app, a.id).await.unwrap();
        steps(&app, a.id, "imap").await;
        let next = restarted("imap", a.id, "imap").await;
        let _ = mail::remove_account(&next, a.id).await;
    });
}

#[test]
#[ignore = "opt-in: needs a test server"]
fn dev_server_sync_cost_pop3() {
    let app = app("pop3");
    tauri::async_runtime::block_on(async {
        let a = mail::add_pop3_account(
            &app,
            crate::dev_server_pop3_test::address(),
            &var("NOMAILER_DEV_IMAP_USER"),
            &var("NOMAILER_DEV_IMAP_PASSWORD"),
        )
        .await
        .unwrap();
        crate::side_steps::forget(a.id);
        let t = Instant::now();
        mail::sync(&app, a.id).await.unwrap();
        println!("cost pop3 first sync {:.0} ms", ms(t.elapsed()));
        mail::sync(&app, a.id).await.unwrap();
        steps(&app, a.id, "pop3").await;
        let next = restarted("pop3", a.id, "pop3").await;
        let _ = mail::remove_account(&next, a.id).await;
    });
}
