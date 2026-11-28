//! Snooze and pin end to end against a JMAP test server (card ux-56, D61),
//! through the shell's real HTTP client, the core's queue and sync engine
//! and in-memory SQLite stores (no Keychain item, no data directory).
//! Ignored by default; needs the same variables as `dev_server_test`. The
//! test sends one tagged message to the test account itself, pins it,
//! snoozes it (creating the Snoozed folder when the account has none),
//! checks the keywords and folders on the server and in a second store
//! synced from the server, wakes it, and deletes the message, and the
//! Snoozed folder when the test created it. Prints booleans only.

use std::collections::BTreeSet;

use nomailer_core::backend::mail::{MailboxRole, RemoteEmailId};
use nomailer_core::model::ListSort;
use nomailer_core::queue;
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::sync_account;
use nomailer_core::{pin, snooze};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Value, json};

use crate::dev_server_send_test::{Env, setup};
use crate::platform::{OsRandom, SystemClock};

/// The message's keywords and mailbox ids on the server.
async fn on_server(env: &Env, remote: &RemoteEmailId) -> (BTreeSet<String>, BTreeSet<String>) {
    let account = env.backend.client().session().account_id.clone();
    let results = env
        .backend
        .client()
        .call(&[(
            "Email/get",
            json!({ "accountId": account, "ids": [remote.0], "properties": ["keywords", "mailboxIds"] }),
        )])
        .await
        .unwrap();
    let email = &results[0].as_ref().unwrap()["list"][0];
    let keys = |v: &Value| -> BTreeSet<String> {
        v.as_object()
            .map(|o| o.keys().map(|k| k.to_lowercase()).collect())
            .unwrap_or_default()
    };
    (keys(&email["keywords"]), keys(&email["mailboxIds"]))
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_snooze_pin() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        env.cleanup().await;
        let mailboxes = env.store.mailboxes(env.account).unwrap();
        let inbox = mailboxes
            .iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .unwrap()
            .clone();
        let had_folder = snooze::folder(&env.store, env.account).unwrap().is_some();
        println!("the account had a Snoozed folder: {had_folder}");

        let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        queue::send_draft(
            &env.store,
            &SystemClock,
            draft,
            env.content("snooze", "<p>Snooze and pin test.</p>"),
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

        // Pin: the keyword reaches the server and the message leads the Inbox.
        assert!(pin::set(&env.store, &SystemClock, email, true).unwrap());
        assert_eq!(env.run().await.failed, 0);
        let (keywords, _) = on_server(&env, &remote).await;
        let pinned_on_server = keywords.contains(pin::PINNED);
        println!("pin keyword kept by the server: {pinned_on_server}");
        assert!(pinned_on_server);
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        let first = env
            .store
            .emails_in_mailbox(inbox.id, ListSort::default(), 0, 1)
            .unwrap();
        assert_eq!(first.first().map(|e| e.id), Some(email));

        // Snooze two minutes ahead: the time keyword and the move reach the
        // server (the folder is created first when missing).
        let until = SystemClock.now_unix_millis() / 1000 + 120;
        snooze::snooze(&env.store, &SystemClock, email, Some(inbox.id), until).unwrap();
        let report = env.run().await;
        assert_eq!(report.failed, 0);
        let folder = snooze::folder(&env.store, env.account).unwrap().unwrap();
        assert!(!folder.remote_id.0.starts_with("local:"));
        let (keywords, places) = on_server(&env, &remote).await;
        let keyword = snooze::until_keyword(until);
        println!(
            "snooze keyword on the server: {}; only in the Snoozed folder: {}",
            keywords.contains(keyword.as_str()),
            places == BTreeSet::from([folder.remote_id.0.clone()])
        );
        assert!(keywords.contains(keyword.as_str()));
        assert_eq!(places, BTreeSet::from([folder.remote_id.0.clone()]));

        // Another device reads the time from the server.
        let other = setup(SqliteStore::open_in_memory().unwrap()).await;
        let seen_elsewhere = snooze::next_wake(&other.store).unwrap();
        println!(
            "a second store reads the wake-up time: {}",
            seen_elsewhere == Some(until - until.rem_euclid(60))
        );
        assert_eq!(seen_elsewhere, Some(until - until.rem_euclid(60)));
        drop(other);

        // The time comes (passed in, rather than waited for): back in the
        // Inbox, unread, without the snooze keyword; the pin stays.
        let woken = snooze::wake(
            &env.store,
            &SystemClock,
            Some(env.account),
            (until + 60) * 1000,
        )
        .unwrap();
        assert_eq!(woken.len(), 1);
        assert_eq!(env.run().await.failed, 0);
        let (keywords, places) = on_server(&env, &remote).await;
        let back = places == BTreeSet::from([inbox.remote_id.0.clone()]);
        let unread = !keywords.contains("$seen");
        let cleared = !keywords.iter().any(|k| k.starts_with(snooze::UNTIL_PREFIX));
        println!("woken: in the Inbox {back}, unread {unread}, time removed {cleared}");
        assert!(back && unread && cleared);
        assert!(keywords.contains(pin::PINNED));

        // Clean up: the message, then the folder if this test made it.
        queue::delete_email(&env.store, &SystemClock, email).unwrap();
        env.run().await;
        queue::destroy_email(&env.store, &SystemClock, email).unwrap();
        env.run().await;
        env.cleanup().await;
        if !had_folder {
            let account = env.backend.client().session().account_id.clone();
            env.backend
                .client()
                .call(&[(
                    "Mailbox/set",
                    json!({ "accountId": account, "destroy": [folder.remote_id.0] }),
                )])
                .await
                .unwrap();
        }
    });
}
