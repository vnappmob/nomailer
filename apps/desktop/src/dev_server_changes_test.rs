//! Changes to emails and search end to end against a JMAP test server
//! (mail MVP slice 3), through the shell's real HTTP client, the core's
//! queue and sync engine and a SQLite store. Ignored by default; needs the
//! same variables as `dev_server_test`. Every change acts only on a
//! message this test sends to the test account itself, and every message
//! it sent is deleted at the end.

use std::collections::BTreeSet;
use std::time::Duration;

use nomailer_core::backend::mail::{
    EmailChange, Keyword, MailboxRole, RemoteEmailId, RemoteMailboxId,
};
use nomailer_core::model::{EmailId, MailboxId};
use nomailer_core::queue;
use nomailer_core::search;
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::{load_older, sync_account};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::{Env, setup};
use crate::platform::{OsRandom, SystemClock};

/// The server's keywords and mailbox ids of one email; `None` if it is gone.
async fn on_server(env: &Env, id: &RemoteEmailId) -> Option<(BTreeSet<String>, BTreeSet<String>)> {
    let account = env.backend.client().session().account_id.clone();
    let results = env
        .backend
        .client()
        .call(&[(
            "Email/get",
            json!({ "accountId": account, "ids": [id.0], "properties": ["keywords", "mailboxIds"] }),
        )])
        .await
        .unwrap();
    let list = results[0].as_ref().unwrap()["list"]
        .as_array()
        .unwrap()
        .clone();
    let e = list.first()?;
    let keys = |k: &str| -> BTreeSet<String> {
        e[k].as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default()
    };
    Some((keys("keywords"), keys("mailboxIds")))
}

fn mailbox(env: &Env, role: MailboxRole) -> (MailboxId, String) {
    let m = env
        .store
        .mailboxes(env.account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(role))
        .unwrap();
    (m.id, m.remote_id.0)
}

async fn sync(env: &mut Env) {
    sync_account(&mut env.backend, &env.store, env.account)
        .await
        .unwrap();
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_read_flag_move_delete_search() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        env.cleanup().await;
        let (inbox, inbox_remote) = mailbox(&env, MailboxRole::Inbox);
        // The test account's Archive folder has no role; any folder without
        // a role will do, an empty one preferably.
        let folders = env.store.mailboxes(env.account).unwrap();
        let target = folders
            .iter()
            .filter(|m| m.role.is_none())
            .min_by_key(|m| m.total.unwrap_or(u32::MAX))
            .unwrap();
        let (archive, archive_remote) = (target.id, target.remote_id.0.clone());
        let (_, trash_remote) = mailbox(&env, MailboxRole::Trash);

        // A message to ourselves to change.
        let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        queue::send_draft(
            &env.store,
            &SystemClock,
            draft,
            env.content("changes", "<p>The zanzibar budget.</p>"),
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
        sync(&mut env).await;

        // Local search finds it by a word of its subject, and so does the
        // server.
        let local = search::local(&env.store, env.account, &env.tag, &Default::default()).unwrap();
        assert!(!local.is_empty(), "local search");
        // The server indexes new mail asynchronously.
        let mut by_server = false;
        for _ in 0..30 {
            let found = search::server(
                &mut env.backend,
                &env.store,
                env.account,
                &env.tag,
                &Default::default(),
            )
            .await
            .unwrap();
            if found
                .iter()
                .any(|e| e.id == local[0].id || e.subject == local[0].subject)
            {
                by_server = true;
                break;
            }
            SystemClock.sleep(Duration::from_secs(1)).await;
        }
        assert!(by_server, "server search");
        let email: EmailId = env
            .store
            .emails_by_remote(env.account, std::slice::from_ref(&remote))
            .unwrap()[0]
            .id;

        // Read, unread, flag, unflag.
        queue::set_keyword(&env.store, &SystemClock, email, Keyword::SEEN, true).unwrap();
        env.run().await;
        assert!(on_server(&env, &remote).await.unwrap().0.contains("$seen"));
        queue::set_keyword(&env.store, &SystemClock, email, Keyword::SEEN, false).unwrap();
        queue::set_keyword(&env.store, &SystemClock, email, Keyword::FLAGGED, true).unwrap();
        env.run().await;
        let (keywords, _) = on_server(&env, &remote).await.unwrap();
        assert!(!keywords.contains("$seen") && keywords.contains("$flagged"));
        queue::set_keyword(&env.store, &SystemClock, email, Keyword::FLAGGED, false).unwrap();
        env.run().await;
        assert!(
            !on_server(&env, &remote)
                .await
                .unwrap()
                .0
                .contains("$flagged")
        );

        // A change made on the server shows up after a sync.
        let account = env.backend.client().session().account_id.clone();
        env.backend
            .client()
            .call(&[(
                "Email/set",
                json!({ "accountId": account, "update": { remote.0.clone(): { "keywords/$flagged": true } } }),
            )])
            .await
            .unwrap();
        sync(&mut env).await;
        assert!(env.store.email(email).unwrap().unwrap().is_flagged());

        // A change the server refuses is rolled back to the server's state.
        assert!(
            env.store
                .queue_email_change(
                    env.account,
                    &remote,
                    &EmailChange::Mailboxes {
                        remove: vec![RemoteMailboxId(inbox_remote.clone())],
                        add: RemoteMailboxId("nomailer-no-such-mailbox".into()),
                        replace: false,
                    },
                    0,
                )
                .unwrap()
        );
        let report = env.run().await;
        assert_eq!((report.failed, report.rolled_back), (1, 1));
        let boxes = env.store.email_mailboxes(email).unwrap();
        assert_eq!(boxes, [RemoteMailboxId(inbox_remote.clone())]);
        let failed = queue::failed_changes(&env.store, env.account).unwrap();
        assert_eq!(failed.len(), 1);
        queue::dismiss_change(&env.store, env.account, failed[0].operation).unwrap();

        // Move to Archive.
        queue::move_email(&env.store, &SystemClock, email, Some(inbox), archive).unwrap();
        env.run().await;
        let (_, boxes) = on_server(&env, &remote).await.unwrap();
        assert_eq!(boxes, BTreeSet::from([archive_remote]));

        // Delete to Trash, then permanently.
        queue::delete_email(&env.store, &SystemClock, email).unwrap();
        env.run().await;
        let (_, boxes) = on_server(&env, &remote).await.unwrap();
        assert_eq!(boxes, BTreeSet::from([trash_remote]));
        queue::destroy_email(&env.store, &SystemClock, email).unwrap();
        env.run().await;
        assert!(on_server(&env, &remote).await.is_none());
        sync(&mut env).await;
        assert!(env.store.email(email).unwrap().is_none());

        // Older pages of the seeded Inbox (read only).
        let before = env.store.mailbox(inbox).unwrap().unwrap().list_before;
        let (stored, _) = load_older(&mut env.backend, &env.store, inbox)
            .await
            .unwrap();
        assert!(stored > 0);
        assert!(env.store.mailbox(inbox).unwrap().unwrap().list_before < before);

        env.cleanup().await;
    });
}
