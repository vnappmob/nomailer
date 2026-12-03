//! The problem report against a JMAP test server: the log and the report
//! must hold none of the account name, server name or password. Ignored by
//! default; run with `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=…
//! NOMAILER_DEV_PASSWORD=… cargo test -p nomailer-desktop -- --ignored
//! dev_server_report`. `NOMAILER_DEV_REPORT_OUT` names a file to keep the
//! report in for inspection.

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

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
fn dev_server_report_has_no_identifying_text() {
    let dir = std::env::temp_dir().join(format!("nomailer-report-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    crate::logging::init(&dir);
    let location = config::locate(dir.to_str(), "/never/used".into());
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
    let (url, user, password) = (
        var("NOMAILER_DEV_URL"),
        var("NOMAILER_DEV_USER"),
        var("NOMAILER_DEV_PASSWORD"),
    );
    let text = tauri::async_runtime::block_on(async {
        // A refused login puts a library error with the server name in the log.
        let refused = mail::add_account(&app, &url, &user, "not-the-password-0xBAD").await;
        assert!(refused.is_err());
        let account = mail::add_account(&app, &url, &user, &password)
            .await
            .unwrap();
        mail::sync(&app, account.id).await.unwrap();
        let text = crate::report::build(&app).unwrap();
        mail::remove_account(&app, account.id).await.unwrap();
        text
    });
    if let Ok(out) = std::env::var("NOMAILER_DEV_REPORT_OUT") {
        std::fs::write(out, &text).unwrap();
    }
    let host = url
        .split_once("://")
        .map_or(url.as_str(), |(_, r)| r)
        .split('/')
        .next()
        .unwrap()
        .to_owned();
    let (local, domain) = user.split_once('@').unwrap();
    let lower = text.to_lowercase();
    for needle in [local, domain, host.as_str(), password.as_str(), "0xbad"] {
        assert!(
            !lower.contains(&needle.to_lowercase()),
            "report contains a forbidden string"
        );
    }
    assert!(text.contains("== Accounts (1) =="));
    assert!(text.contains("sync"));
    let log = std::fs::read_to_string(dir.join("nomailer.log")).unwrap();
    for needle in [local, domain, host.as_str(), password.as_str()] {
        assert!(!log.to_lowercase().contains(&needle.to_lowercase()));
    }
    std::fs::remove_dir_all(&dir).unwrap();
}
