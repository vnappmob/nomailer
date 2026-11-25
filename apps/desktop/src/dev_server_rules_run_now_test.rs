//! "Run now" of a rule on stored mail end to end against a JMAP test server
//! (card p2-23), through the shell's real HTTP client, the core's queue and
//! sync engine and a SQLite store. Ignored by default; needs the same
//! variables as `dev_server_test`. The test sends one message to the test
//! account itself, creates one top-level folder with a tagged name, runs a
//! rule on the Inbox that marks the message read, flags it and moves it into
//! that folder, checks the server, and deletes the message and the folder.

use std::collections::BTreeSet;

use nomailer_core::backend::mail::{MailboxRole, RemoteEmailId};
use nomailer_core::queue;
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::shell::Store;
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::setup;
use crate::platform::{OsRandom, SystemClock};

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_rules_run_now() {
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
            env.content("run-now", "<p>Run now test.</p>"),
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

        let name = format!("nomailer-test-{}", env.tag);
        queue::create_mailbox(&env.store, &SystemClock, env.account, &name, None).unwrap();
        let rule = |text: &str| Rule {
            name: "Run now test".into(),
            enabled: true,
            conditions: vec![Condition::Contains {
                field: Field::Subject,
                text: text.to_owned(),
            }],
            mark_read: true,
            flag: true,
            disposition: Disposition::MoveTo(name.clone()),
            stop: false,
        };

        // A rule that matches nothing changes nothing; the count is read first.
        let none = rule("no-such-subject-text");
        assert!(
            queue::rule_matches(&env.store, inbox.id, &none)
                .unwrap()
                .is_empty()
        );
        let matching = rule(&env.tag);
        let found = queue::rule_matches(&env.store, inbox.id, &matching).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].id, email);

        let run = queue::run_rule(&env.store, &SystemClock, inbox.id, &matching).unwrap();
        assert_eq!((run.matched, run.changed, run.failed), (1, 1, 0));
        let report = env.run().await;
        assert_eq!(report.failed, 0, "the queue refused a change");

        let folder = env
            .store
            .mailboxes(env.account)
            .unwrap()
            .into_iter()
            .find(|m| m.name == name)
            .unwrap();
        assert!(!folder.remote_id.0.starts_with("local:"));
        let account = env.backend.client().session().account_id.clone();
        let results = env
            .backend
            .client()
            .call(&[(
                "Email/get",
                json!({
                    "accountId": account,
                    "ids": [remote.0],
                    "properties": ["mailboxIds", "keywords"],
                }),
            )])
            .await
            .unwrap();
        let on_server = &results[0].as_ref().unwrap()["list"][0];
        let boxes: BTreeSet<String> = on_server["mailboxIds"]
            .as_object()
            .unwrap()
            .keys()
            .cloned()
            .collect();
        assert_eq!(boxes, BTreeSet::from([folder.remote_id.0.clone()]));
        assert_eq!(on_server["keywords"]["$seen"], json!(true));
        assert_eq!(on_server["keywords"]["$flagged"], json!(true));

        // Running it again finds nothing left in the Inbox.
        assert!(
            queue::rule_matches(&env.store, inbox.id, &matching)
                .unwrap()
                .is_empty()
        );

        // Clean up: the message, then the folder.
        queue::delete_email(&env.store, &SystemClock, email).unwrap();
        env.run().await;
        queue::destroy_email(&env.store, &SystemClock, email).unwrap();
        env.run().await;
        env.backend
            .client()
            .call(&[(
                "Mailbox/set",
                json!({ "accountId": account, "destroy": [folder.remote_id.0] }),
            )])
            .await
            .unwrap();
        env.cleanup().await;
    });
}
