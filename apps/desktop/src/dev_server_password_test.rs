//! Updating a stored password through the shell's own function (card ux-05)
//! against the test servers, with a temporary database and the `.test`
//! Keychain service (never the real one). The password is only ever set to
//! the account's own password; the JMAP test also tries one wrong password,
//! which must change nothing. Ignored by default; run with the variables of
//! `dev_server_accounts` (JMAP) or `dev_server_imap` (IMAP and POP3) and
//! `cargo test -p nomailer-desktop -- --ignored dev_server_password`.

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

use nomailer_core::backend::mail::ErrorKind;
use nomailer_core::model::{AccountId, secret_key};
use nomailer_core::shell::{SecretStore, Store};
use nomailer_store_sqlite::SqliteStore;

use crate::config::{self, Settings};
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::secrets::{CachedSecrets, Keychain};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn test_app(name: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nomailer-{name}-{}", std::process::id()));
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
    (app, dir)
}

/// Whether the stored password equals `expected`, without printing either.
async fn stored_is(app: &App, id: AccountId, expected: &str) -> bool {
    app.secrets.get(&secret_key(id)).await.unwrap().as_deref() == Some(expected)
}

/// Updates the password and syncs with it; the queue survives.
async fn update_then_sync(app: &App, id: AccountId, password: &str) {
    let operations = app.store.operations(id).unwrap().len();
    mail::update_password(app, id, password)
        .await
        .map_err(|f| f.message)
        .unwrap();
    assert!(stored_is(app, id, password).await);
    mail::sync(app, id).await.unwrap();
    assert_eq!(app.store.operations(id).unwrap().len(), operations);
    assert!(!app.store.mailboxes(id).unwrap().is_empty());
}

#[test]
#[ignore = "needs a JMAP test server and the Keychain"]
fn dev_server_password_jmap() {
    let (app, dir) = test_app("password-jmap");
    let (url, user, password) = (
        var("NOMAILER_DEV_URL"),
        var("NOMAILER_DEV_USER"),
        var("NOMAILER_DEV_PASSWORD"),
    );
    tauri::async_runtime::block_on(async {
        let account = mail::add_account(&app, &url, &user, &password)
            .await
            .unwrap();
        let id = account.id;
        mail::sync(&app, id).await.unwrap();
        // The stored password went stale: sync fails with the kind auth.
        let stale = "nomailer-test-not-the-password";
        app.secrets.set(&secret_key(id), stale).await.unwrap();
        let failure = mail::sync_checked(&app, id, true).await.unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Auth);
        // A wrong new password changes nothing.
        let refused = mail::update_password(&app, id, "nomailer-test-also-wrong")
            .await
            .unwrap_err();
        assert_eq!(refused.kind, ErrorKind::Auth);
        assert!(stored_is(&app, id, stale).await);
        assert!(!refused.message.contains("also-wrong"));
        // The right one is stored and works.
        update_then_sync(&app, id, &password).await;
        mail::remove_account(&app, id).await.unwrap();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "needs an IMAP and SMTP test server and the Keychain"]
fn dev_server_password_imap() {
    let (app, dir) = test_app("password-imap");
    let s = crate::dev_server_imap_test::settings();
    tauri::async_runtime::block_on(async {
        let account = mail::add_imap_account(
            &app,
            s.address.clone(),
            &s.user,
            s.credential.password().unwrap_or_default(),
        )
        .await
        .unwrap();
        mail::sync(&app, account.id).await.unwrap();
        update_then_sync(
            &app,
            account.id,
            s.credential.password().unwrap_or_default(),
        )
        .await;
        mail::remove_account(&app, account.id).await.unwrap();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
#[ignore = "needs a POP3 and SMTP test server and the Keychain"]
fn dev_server_password_pop3() {
    let (app, dir) = test_app("password-pop3");
    let address = crate::dev_server_pop3_test::address();
    let (user, password) = (
        var("NOMAILER_DEV_IMAP_USER"),
        var("NOMAILER_DEV_IMAP_PASSWORD"),
    );
    tauri::async_runtime::block_on(async {
        let account = mail::add_pop3_account(&app, address, &user, &password)
            .await
            .unwrap();
        mail::sync(&app, account.id).await.unwrap();
        update_then_sync(&app, account.id, &password).await;
        mail::remove_account(&app, account.id).await.unwrap();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}
