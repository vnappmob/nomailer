//! End to end against a JMAP test server with synthetic data, through
//! the shell's real HTTP client and an in-memory SQLite store. It skips the
//! Keychain. Ignored by default; run with
//! `NOMAILER_DEV_URL=… NOMAILER_DEV_USER=… NOMAILER_DEV_PASSWORD=…
//! cargo test -p nomailer-desktop -- --ignored dev_server`.

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::message::render;
use nomailer_core::model::NewAccount;
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;

use crate::http::ReqwestHttp;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_initial_and_incremental_sync() {
    let url = var("NOMAILER_DEV_URL");
    let credentials = Credentials {
        username: var("NOMAILER_DEV_USER"),
        password: var("NOMAILER_DEV_PASSWORD"),
    };
    tauri::async_runtime::block_on(async {
        let http = ReqwestHttp::new().unwrap();
        let mut backend = JmapMailBackend::connect(http, &url, &credentials)
            .await
            .unwrap();
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "dev".into(),
                session_url: url.clone(),
                username: credentials.username.clone(),
            })
            .unwrap();
        let first = sync_account(&mut backend, &store, account).await.unwrap();
        assert!(first.full && first.stored > 0);
        let second = sync_account(&mut backend, &store, account).await.unwrap();
        assert!(!second.full);
        assert_eq!((second.stored, second.removed), (0, 0));
        let inbox = store
            .mailboxes(account)
            .unwrap()
            .into_iter()
            .find(|m| m.name == "Inbox")
            .unwrap();
        let newest = store
            .emails_in_mailbox(inbox.id, nomailer_core::model::ListSort::default(), 0, 1)
            .unwrap()
            .remove(0);
        let raw = raw_message(&mut backend, &store, newest.id, 0)
            .await
            .unwrap();
        assert!(render(&raw).text.is_some());
    });
}
