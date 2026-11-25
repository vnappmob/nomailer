//! Folder creation and filtered search end to end against a JMAP test
//! server (cards p2-20 and p2-22), through the shell's real HTTP client, the
//! core's queue and sync engine and a SQLite store. Ignored by default;
//! needs the same variables as `dev_server_test`. The test sends one message
//! to the test account itself, creates one top-level folder with a tagged
//! name, moves the message into it while the folder is still a placeholder,
//! and deletes the message and the folder at the end.

use std::collections::BTreeSet;

use nomailer_core::backend::mail::{MailboxRole, RemoteEmailId};
use nomailer_core::model::SearchFilters;
use nomailer_core::queue;
use nomailer_core::search;
use nomailer_core::shell::Store;
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::setup;
use crate::platform::{OsRandom, SystemClock};

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_folders() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        env.cleanup().await;
        let inbox = env
            .store
            .mailboxes(env.account)
            .unwrap()
            .into_iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .unwrap();

        let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        queue::send_draft(
            &env.store,
            &SystemClock,
            draft,
            env.content("folders", "<p>Folder test.</p>"),
        )
        .unwrap();
        assert_eq!(env.run().await.done, 1);
        let copies = env
            .wait_until(|c| c.iter().any(|c| !c.2 && c.3.contains(&MailboxRole::Inbox)))
            .await;
        let remote = RemoteEmailId(
            copies
                .iter()
                .find(|c| c.3.contains(&MailboxRole::Inbox))
                .unwrap()
                .0
                .clone(),
        );
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        let email = env
            .store
            .emails_by_remote(env.account, std::slice::from_ref(&remote))
            .unwrap()[0]
            .id;

        // The folder exists locally at once; mail is moved into it before
        // the server has it.
        let name = format!("nomailer-test-{}", env.tag);
        let folder =
            queue::create_mailbox(&env.store, &SystemClock, env.account, &name, None).unwrap();
        assert!(folder.remote_id.0.starts_with("local:"));
        queue::move_email(&env.store, &SystemClock, email, Some(inbox.id), folder.id).unwrap();
        let report = env.run().await;
        assert_eq!((report.done, report.failed), (2, 0));

        let stored = env.store.mailbox(folder.id).unwrap().unwrap();
        assert!(!stored.remote_id.0.starts_with("local:"));
        assert_eq!(
            env.store.email_mailboxes(email).unwrap(),
            std::slice::from_ref(&stored.remote_id)
        );
        let account = env.backend.client().session().account_id.clone();
        let results = env
            .backend
            .client()
            .call(&[(
                "Email/get",
                json!({ "accountId": account, "ids": [remote.0], "properties": ["mailboxIds"] }),
            )])
            .await
            .unwrap();
        let on_server: BTreeSet<String> = results[0].as_ref().unwrap()["list"][0]["mailboxIds"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(on_server, BTreeSet::from([stored.remote_id.0.clone()]));

        // A sync keeps the folder and its mail.
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        assert_eq!(
            env.store
                .mailboxes(env.account)
                .unwrap()
                .iter()
                .filter(|m| m.name == name)
                .count(),
            1
        );

        // The folder filter narrows a search to it.
        let in_folder = SearchFilters {
            mailbox: Some(folder.id),
            ..SearchFilters::default()
        };
        let found = search::local(&env.store, env.account, &env.tag, &in_folder).unwrap();
        assert_eq!(found.len(), 1);
        let in_inbox = SearchFilters {
            mailbox: Some(inbox.id),
            ..SearchFilters::default()
        };
        assert!(
            search::local(&env.store, env.account, &env.tag, &in_inbox)
                .unwrap()
                .is_empty()
        );

        // A second folder with the same name is refused before anything is queued.
        assert!(queue::create_mailbox(&env.store, &SystemClock, env.account, &name, None).is_err());

        // Clean up: the message, then the folder.
        queue::delete_email(&env.store, &SystemClock, email).unwrap();
        env.run().await;
        queue::destroy_email(&env.store, &SystemClock, email).unwrap();
        env.run().await;
        env.backend
            .client()
            .call(&[(
                "Mailbox/set",
                json!({ "accountId": account, "destroy": [stored.remote_id.0] }),
            )])
            .await
            .unwrap();
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        assert!(
            env.store
                .mailboxes(env.account)
                .unwrap()
                .iter()
                .all(|m| m.name != name)
        );
        env.cleanup().await;
    });
}
