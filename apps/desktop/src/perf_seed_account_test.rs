//! Prepares a data directory for one run of the comparison with other mail
//! apps (D107, D108): adds the JMAP test account through the shell's own
//! function, as Settings does, and optionally sets its download speed (D109).
//! Syncs nothing: the app started on the directory makes the first sync.
//! The password it stores goes to a Keychain service of its own and is
//! deleted again: an item this test wrote would make the app ask for access,
//! so the app reads the item it wrote itself when the account was once added
//! in its Settings (`account-1` of the `.test` service, kept between runs).
//! Ignored by default; run with the variables of the end-to-end tests and
//! `NOMAILER_PERF_SEED_DIR=<empty dir> [NOMAILER_PERF_SEED_SPEED=fast]
//! cargo test -p nomailer-desktop --bin nomailer-desktop -- --ignored --exact
//! perf_seed_account_test::perf_seed_account`. Prints nothing about the account.

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

use nomailer_core::model::{DownloadSpeed, secret_key};
use nomailer_core::shell::{SecretStore, Store};
use nomailer_store_sqlite::SqliteStore;

use crate::config::{self, Settings};
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::secrets::{CachedSecrets, Keychain};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

#[test]
#[ignore = "needs a JMAP test server and the Keychain"]
fn perf_seed_account() {
    let dir = std::path::PathBuf::from(var("NOMAILER_PERF_SEED_DIR"));
    std::fs::create_dir_all(&dir).unwrap();
    assert!(
        std::fs::read_dir(&dir).unwrap().next().is_none(),
        "the directory must be empty"
    );
    let location = config::locate(dir.to_str(), "/never/used".into());
    assert_ne!(location.keychain_service, config::KEYCHAIN_SERVICE);
    let (wake, _woken) = mpsc::channel();
    let app = App {
        store: SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap(),
        http: ReqwestHttp::new().unwrap(),
        sync_lock: Mutex::new(()),
        wake: Mutex::new(wake),
        secrets: CachedSecrets::new(Keychain::new(&format!(
            "{}.perfseed",
            location.keychain_service
        ))),
        settings: Settings::load(&dir),
        handle: OnceLock::new(),
        imap_pools: crate::imap_pool::ImapPools::default(),
        oauth: crate::oauth::OAuth::default(),
    };
    let speed = match std::env::var("NOMAILER_PERF_SEED_SPEED").as_deref() {
        Ok("fast") => Some(DownloadSpeed::Fast),
        Ok("slow") => Some(DownloadSpeed::Slow),
        Ok("standard") | Err(_) => None,
        Ok(other) => panic!("unknown speed {other}"),
    };
    let account = tauri::async_runtime::block_on(mail::add_account(
        &app,
        &var("NOMAILER_DEV_URL"),
        &var("NOMAILER_DEV_USER"),
        &var("NOMAILER_DEV_PASSWORD"),
    ))
    .unwrap();
    // Set the speed first but check it only after the password is deleted, so
    // a failure never leaves the password behind in the Keychain.
    let speed_set = speed.map(|speed| app.store.set_download_speed(account.id, speed));
    tauri::async_runtime::block_on(app.secrets.delete(&secret_key(account.id))).unwrap();
    if let Some(result) = speed_set {
        result.unwrap();
    }
    println!(
        "seeded account {}; speed {:?}",
        account.id.0,
        speed.unwrap_or_default()
    );
}
