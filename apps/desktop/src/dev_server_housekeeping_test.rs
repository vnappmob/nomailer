//! Folder and list housekeeping end to end against a JMAP test server
//! (card p4-19), through the shell's real HTTP client, the core's queue and
//! sync engine and a SQLite store. Ignored by default; needs the same
//! variables as `dev_server_test`.
//!
//! The test creates a tagged top-level folder with a child, sends two tagged
//! messages to the test account itself, then renames and moves the folders,
//! marks a folder read, marks a message as junk and not junk, empties a
//! folder of its own, deletes the folder into Deleted Items and for good,
//! with the answer to each folder write lost once on the way. It never
//! empties the account's own Deleted Items or Junk. It prints what the
//! server did with `$junk` and `$notjunk` (keyword names only) and deletes
//! everything it created.

use std::collections::BTreeSet;
use std::sync::atomic::Ordering;

use nomailer_core::backend::mail::{
    MailChanges, MailboxChange, MailboxRole, RemoteEmailId, RemoteMailboxId,
};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::housekeeping::{self, FolderDeletion};
use nomailer_core::model::{EmailId, MailboxId};
use nomailer_core::queue;
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Value, json};

use crate::dev_server_send_test::{Env, LOSE_SET, ONLINE, setup};
use crate::platform::{OsRandom, SystemClock};

/// Prefix of every folder this test creates, so a failed run's leftovers
/// are found and removed by the next.
const PREFIX: &str = "nomailer-hk-";

impl Env {
    async fn call(&self, method: &str, args: Value) -> Value {
        let account = self.backend.client().session().account_id.clone();
        let mut args = args;
        args["accountId"] = json!(account);
        let results = self.backend.client().call(&[(method, args)]).await.unwrap();
        results[0].as_ref().unwrap().clone()
    }

    async fn server_mailbox(&self, id: &RemoteMailboxId) -> Option<Value> {
        let got = self
            .call(
                "Mailbox/get",
                json!({ "ids": [id.0], "properties": ["name", "parentId"] }),
            )
            .await;
        got["list"].as_array().unwrap().first().cloned()
    }

    async fn server_email(&self, id: &RemoteEmailId) -> Option<Value> {
        let got = self
            .call(
                "Email/get",
                json!({ "ids": [id.0], "properties": ["keywords", "mailboxIds"] }),
            )
            .await;
        got["list"].as_array().unwrap().first().cloned()
    }

    /// Removes folders left by an earlier run that failed. A folder with
    /// children is refused until they are gone, so it takes a few passes.
    async fn remove_leftover_folders(&self) {
        for _ in 0..4 {
            let got = self
                .call(
                    "Mailbox/get",
                    json!({ "ids": null, "properties": ["name"] }),
                )
                .await;
            let ours: Vec<String> = got["list"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|m| m["name"].as_str().is_some_and(|n| n.starts_with(PREFIX)))
                .map(|m| m["id"].as_str().unwrap().to_owned())
                .collect();
            if ours.is_empty() {
                return;
            }
            for id in ours {
                self.call(
                    "Mailbox/set",
                    json!({ "destroy": [id], "onDestroyRemoveEmails": true }),
                )
                .await;
            }
        }
    }

    /// Runs the queue with the answer to the first write lost, then again
    /// online; returns (done in the first run, done in the second).
    async fn run_losing_one_answer(&mut self) -> (usize, usize) {
        self.mode.store(LOSE_SET, Ordering::SeqCst);
        let first = self.run().await;
        assert_eq!(first.failed, 0, "a lost answer must not fail the change");
        self.mode.store(ONLINE, Ordering::SeqCst);
        self.store
            .wake_operations(self.account, SystemClock.now_unix_millis())
            .unwrap();
        let second = self.run().await;
        assert_eq!(second.failed, 0);
        (first.done, second.done)
    }

    fn folder(&self, id: MailboxId) -> nomailer_core::model::Mailbox {
        self.store.mailbox(id).unwrap().unwrap()
    }

    fn role(&self, role: MailboxRole) -> nomailer_core::model::Mailbox {
        self.store
            .mailboxes(self.account)
            .unwrap()
            .into_iter()
            .find(|m| m.role == Some(role))
            .unwrap()
    }

    async fn sync(&mut self) {
        sync_account(&mut self.backend, &self.store, self.account)
            .await
            .unwrap();
    }
}

fn keywords(email: &Value) -> BTreeSet<String> {
    email["keywords"]
        .as_object()
        .map(|k| k.keys().cloned().collect())
        .unwrap_or_default()
}

fn mailbox_ids(email: &Value) -> BTreeSet<String> {
    email["mailboxIds"]
        .as_object()
        .map(|k| k.keys().cloned().collect())
        .unwrap_or_default()
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_housekeeping() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        env.cleanup().await;
        env.remove_leftover_folders().await;
        env.sync().await;
        let inbox = env.role(MailboxRole::Inbox);
        let trash = env.role(MailboxRole::Trash);
        let junk = env.role(MailboxRole::Junk);

        // Two folders: A at the top, B under it.
        let a_name = format!("{PREFIX}{}", env.tag);
        let a = queue::create_mailbox(&env.store, &SystemClock, env.account, &a_name, None)
            .unwrap()
            .id;
        let b = queue::create_mailbox(
            &env.store,
            &SystemClock,
            env.account,
            &format!("{PREFIX}child"),
            Some(a),
        )
        .unwrap()
        .id;
        assert_eq!(env.run().await.done, 2);

        // Two messages to the test account itself.
        for subject in ["one", "two"] {
            let draft =
                queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
            queue::send_draft(
                &env.store,
                &SystemClock,
                draft,
                env.content(subject, "<p>Housekeeping test.</p>"),
            )
            .unwrap();
        }
        assert_eq!(env.run().await.done, 2);
        let copies = env
            .wait_until(|c| {
                c.iter()
                    .filter(|c| !c.2 && c.3.contains(&MailboxRole::Inbox))
                    .count()
                    >= 2
            })
            .await;
        let received: Vec<RemoteEmailId> = copies
            .iter()
            .filter(|c| c.3.contains(&MailboxRole::Inbox))
            .map(|c| RemoteEmailId(c.0.clone()))
            .collect();
        assert_eq!(received.len(), 2);
        env.sync().await;
        let local = |env: &Env, r: &RemoteEmailId| -> EmailId {
            env.store
                .emails_by_remote(env.account, std::slice::from_ref(r))
                .unwrap()[0]
                .id
        };
        let (m1, m2) = (local(&env, &received[0]), local(&env, &received[1]));
        // m1 goes into A, unread; m2 stays in the Inbox.
        queue::move_email(&env.store, &SystemClock, m1, Some(inbox.id), a).unwrap();
        queue::set_keyword(&env.store, &SystemClock, m1, "$seen", false).unwrap();
        assert_eq!(env.run().await.failed, 0);

        // Rename A, with the answer lost once.
        let renamed = format!("{PREFIX}{}-renamed", env.tag);
        housekeeping::rename_mailbox(&env.store, &SystemClock, a, &renamed).unwrap();
        let (lost, done) = env.run_losing_one_answer().await;
        assert_eq!((lost, done), (0, 1));
        let a_remote = env.folder(a).remote_id;
        let b_remote = env.folder(b).remote_id;
        assert_eq!(
            env.server_mailbox(&a_remote).await.unwrap()["name"],
            json!(renamed)
        );

        // Move B to the top level and back under A.
        housekeeping::move_mailbox(&env.store, &SystemClock, b, None).unwrap();
        env.run_losing_one_answer().await;
        assert_eq!(
            env.server_mailbox(&b_remote).await.unwrap()["parentId"],
            Value::Null
        );
        housekeeping::move_mailbox(&env.store, &SystemClock, b, Some(a)).unwrap();
        env.run_losing_one_answer().await;
        assert_eq!(
            env.server_mailbox(&b_remote).await.unwrap()["parentId"],
            json!(a_remote.0)
        );
        env.sync().await;
        assert_eq!(env.folder(a).name, renamed);

        // Mark all as read in A, with the answer to Email/set lost once.
        assert!(!keywords(&env.server_email(&received[0]).await.unwrap()).contains("$seen"));
        housekeeping::mark_mailbox_read(&env.store, &SystemClock, a).unwrap();
        env.run_losing_one_answer().await;
        assert!(keywords(&env.server_email(&received[0]).await.unwrap()).contains("$seen"));

        // What the server does by itself when mail is only moved into Junk
        // and back, without the keywords.
        queue::move_email(&env.store, &SystemClock, m2, Some(inbox.id), junk.id).unwrap();
        assert_eq!(env.run().await.failed, 0);
        let moved_in = keywords(&env.server_email(&received[1]).await.unwrap());
        queue::move_email(&env.store, &SystemClock, m2, Some(junk.id), inbox.id).unwrap();
        assert_eq!(env.run().await.failed, 0);
        let moved_out = keywords(&env.server_email(&received[1]).await.unwrap());
        println!(
            "HOUSEKEEPING keywords after a plain move into Junk: {:?}; back out: {:?}",
            moved_in
                .iter()
                .filter(|k| k.starts_with('$'))
                .collect::<Vec<_>>(),
            moved_out
                .iter()
                .filter(|k| k.starts_with('$'))
                .collect::<Vec<_>>()
        );

        // Junk and Not junk on m2.
        housekeeping::mark_junk(&env.store, &SystemClock, m2, Some(inbox.id), true).unwrap();
        assert_eq!(env.run().await.failed, 0);
        let as_junk = env.server_email(&received[1]).await.unwrap();
        assert_eq!(
            mailbox_ids(&as_junk),
            BTreeSet::from([junk.remote_id.0.clone()])
        );
        let junk_keywords = keywords(&as_junk);
        housekeeping::mark_junk(&env.store, &SystemClock, m2, Some(junk.id), false).unwrap();
        assert_eq!(env.run().await.failed, 0);
        let not_junk = env.server_email(&received[1]).await.unwrap();
        assert_eq!(
            mailbox_ids(&not_junk),
            BTreeSet::from([inbox.remote_id.0.clone()])
        );
        let not_junk_keywords = keywords(&not_junk);
        println!(
            "HOUSEKEEPING keywords after Junk: {:?}; after Not junk: {:?}",
            junk_keywords
                .iter()
                .filter(|k| k.starts_with('$'))
                .collect::<Vec<_>>(),
            not_junk_keywords
                .iter()
                .filter(|k| k.starts_with('$'))
                .collect::<Vec<_>>()
        );
        assert!(junk_keywords.contains("$junk") && !junk_keywords.contains("$notjunk"));
        assert!(not_junk_keywords.contains("$notjunk") && !not_junk_keywords.contains("$junk"));
        env.sync().await;
        assert!(
            env.store
                .email(m2)
                .unwrap()
                .unwrap()
                .keywords
                .iter()
                .any(|k| k.as_str() == "$notjunk")
        );

        // Empty our own folder A through the backend (the account's Deleted
        // Items and Junk are never emptied by this test): m1 is destroyed,
        // B goes with it. Repeating it finds nothing left.
        let empty = MailboxChange::Empty {
            mailbox: a_remote.clone(),
            before: SystemClock.now_unix_millis() / 1000 + 1,
            children: vec![b_remote.clone()],
            emails: Vec::new(),
        };
        env.backend.change_folder(&empty).await.unwrap();
        env.backend.change_folder(&empty).await.unwrap();
        assert!(env.server_email(&received[0]).await.is_none());
        assert!(env.server_mailbox(&b_remote).await.is_none());
        env.sync().await;
        assert!(env.store.mailbox(b).unwrap().is_none());

        // Delete A into Deleted Items, then for good.
        assert_eq!(
            housekeeping::delete_mailbox(&env.store, &SystemClock, a).unwrap(),
            FolderDeletion::ToDeletedItems
        );
        env.run_losing_one_answer().await;
        assert_eq!(
            env.server_mailbox(&a_remote).await.unwrap()["parentId"],
            json!(trash.remote_id.0)
        );
        env.sync().await;
        assert_eq!(
            housekeeping::delete_mailbox(&env.store, &SystemClock, a).unwrap(),
            FolderDeletion::Permanently
        );
        env.run_losing_one_answer().await;
        assert!(env.server_mailbox(&a_remote).await.is_none());
        env.sync().await;
        assert!(env.store.mailbox(a).unwrap().is_none());
        assert!(
            queue::failed_changes(&env.store, env.account)
                .unwrap()
                .is_empty()
        );

        // Block a synthetic sender: the script is accepted and active and
        // reads back with the list; unblocking removes the test. Skipped
        // while another run's rules are on the account.
        queue::sync_rules(&mut env.backend, &env.store, &SystemClock, env.account)
            .await
            .unwrap();
        let view = queue::rules(&env.store, env.account).unwrap();
        if !view.supported || view.script.is_some() || view.reserved.is_some() {
            println!("HOUSEKEEPING block sender skipped: the account has rules of its own");
        } else {
            let blocked = format!("blocked-{}@example.test", env.tag);
            housekeeping::block_sender(&env.store, &SystemClock, env.account, &blocked).unwrap();
            let report = env.run().await;
            let outcome = async {
                if report.failed != 0 {
                    return Err(format!("the block was refused: {report:?}"));
                }
                let scripts = env
                    .backend
                    .sieve_scripts()
                    .await
                    .map_err(|e| e.to_string())?;
                let ours = scripts
                    .iter()
                    .find(|s| s.name == queue::RULES_SCRIPT)
                    .ok_or("no script")?;
                if !ours.active {
                    return Err("the script is not active".into());
                }
                let text = env
                    .backend
                    .sieve_content(&ours.id)
                    .await
                    .map_err(|e| e.to_string())?;
                if !text.contains(&format!("if address :is \"from\" \"{blocked}\"")) {
                    return Err("the script has no blocked-sender test".into());
                }
                queue::sync_rules(&mut env.backend, &env.store, &SystemClock, env.account)
                    .await
                    .map_err(|e| e.to_string())?;
                let back = queue::rules(&env.store, env.account).map_err(|e| e.to_string())?;
                if back.blocked != [blocked.clone()] {
                    return Err("the list did not read back".into());
                }
                housekeeping::unblock_sender(&env.store, &SystemClock, env.account, &blocked)
                    .map_err(|e| e.to_string())?;
                if env.run().await.failed != 0 {
                    return Err("unblocking was refused".into());
                }
                Ok(())
            }
            .await;
            for script in env
                .backend
                .sieve_scripts()
                .await
                .unwrap()
                .iter()
                .filter(|s| s.name == queue::RULES_SCRIPT)
            {
                env.backend.delete_sieve_script(&script.id).await.unwrap();
            }
            outcome.unwrap();
            println!("HOUSEKEEPING block sender: script accepted, active and read back");
        }

        env.cleanup().await;
        env.remove_leftover_folders().await;
    });
}
