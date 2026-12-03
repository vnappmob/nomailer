//! Adding, syncing and removing accounts through the shell's own functions,
//! against a JMAP test server, with a temporary database and the `.test`
//! Keychain service (never the real one). Ignored by default; run with
//! `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=…
//! cargo test -p nomailer-desktop -- --ignored dev_server_accounts`.

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

use nomailer_core::model::secret_key;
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
fn dev_server_accounts_add_sync_and_remove() {
    let dir = std::env::temp_dir().join(format!("nomailer-accounts-{}", std::process::id()));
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
    let (url, user, password) = (
        var("NOMAILER_DEV_URL"),
        var("NOMAILER_DEV_USER"),
        var("NOMAILER_DEV_PASSWORD"),
    );
    tauri::async_runtime::block_on(async {
        let first = mail::add_account(&app, &url, &user, &password)
            .await
            .unwrap();
        let second = mail::add_account(&app, &url, &user, &password)
            .await
            .unwrap();
        assert_ne!(first.id, second.id);
        assert_eq!(app.store.accounts().unwrap().len(), 2);
        mail::sync(&app, first.id).await.unwrap();
        assert!(!app.store.mailboxes(first.id).unwrap().is_empty());
        assert!(!app.store.identities(first.id).unwrap().is_empty());

        mail::remove_account(&app, first.id).await.unwrap();
        assert!(app.store.account(first.id).unwrap().is_none());
        assert!(app.store.mailboxes(first.id).unwrap().is_empty());
        assert_eq!(app.secrets.get(&secret_key(first.id)).await.unwrap(), None);
        // The other account and its password are untouched.
        assert!(app.store.account(second.id).unwrap().is_some());
        assert!(
            app.secrets
                .get(&secret_key(second.id))
                .await
                .unwrap()
                .is_some()
        );
        mail::remove_account(&app, second.id).await.unwrap();
        assert!(app.store.accounts().unwrap().is_empty());
    });
    std::fs::remove_dir_all(&dir).unwrap();
}
