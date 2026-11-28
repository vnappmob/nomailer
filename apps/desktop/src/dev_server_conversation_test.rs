//! Conversation grouping end to end against a JMAP test server: a message
//! and two replies to it, sent to the test account itself, must form one
//! conversation in the store. Ignored by default; needs the variables of
//! `dev_server_test`. Every message goes to the test account's own address
//! and is deleted at the end.

use nomailer_core::backend::mail::{MailboxRole, RemoteMailboxId};
use nomailer_core::compose::ReplyMode;
use nomailer_core::queue;
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;

use crate::dev_server_send_test::setup;
use crate::platform::{OsRandom, SystemClock};

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_reply_chain_is_one_conversation() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;

        let first = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        let mid = env.store.draft(first).unwrap().unwrap().message_id;
        queue::send_draft(
            &env.store,
            &SystemClock,
            first,
            env.content("conversation", "<p>Start</p>"),
        )
        .unwrap();
        assert_eq!(env.run().await.done, 1);

        // Two replies, each to the newest message received.
        let mut previous = mid;
        for n in 1..=2 {
            let wanted = previous.clone();
            env.wait_until(|c| {
                c.iter()
                    .any(|c| c.1 == wanted && c.3.contains(&MailboxRole::Inbox))
            })
            .await;
            sync_account(&mut env.backend, &env.store, env.account)
                .await
                .unwrap();
            let inbox = env
                .store
                .mailboxes(env.account)
                .unwrap()
                .into_iter()
                .find(|m| m.role == Some(MailboxRole::Inbox))
                .unwrap();
            let rows = env.store.conversations_in_mailbox(inbox.id, 0, 50).unwrap();
            let latest = rows
                .iter()
                .find(|c| {
                    c.latest
                        .subject
                        .as_deref()
                        .is_some_and(|s| s.contains(&env.tag))
                })
                .unwrap()
                .latest
                .id;
            let raw = raw_message(&mut env.backend, &env.store, latest, 0)
                .await
                .unwrap();
            let reply = queue::create_reply(
                &env.store,
                &OsRandom,
                &SystemClock,
                latest,
                &raw,
                ReplyMode::Reply,
            )
            .unwrap();
            let stored = env.store.draft(reply).unwrap().unwrap();
            let mut content = stored.content.clone();
            content.body_html = format!("<p>Reply {n}</p>");
            if content.to.is_empty() {
                content.to = env.content("", "").to;
            }
            previous = stored.message_id.clone();
            queue::send_draft(&env.store, &SystemClock, reply, content).unwrap();
            // The send, then the answered keyword on the original (p4-19); the
            // keyword change may run in the same pass or the next.
            let first = env.run().await.done;
            assert_eq!(first + env.run().await.done, 2);
        }
        let wanted = previous.clone();
        env.wait_until(|c| {
            c.iter()
                .any(|c| c.1 == wanted && c.3.contains(&MailboxRole::Inbox))
        })
        .await;
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();

        let mailboxes = env.store.mailboxes(env.account).unwrap();
        let role = |r| mailboxes.iter().find(|m| m.role == Some(r)).unwrap().id;
        let mine = |c: &nomailer_core::model::Conversation| {
            c.latest
                .subject
                .as_deref()
                .is_some_and(|s| s.contains(&env.tag))
        };

        // Inbox: the three received copies are one row. Sent: the three sent
        // copies are one row. Both have the same conversation id, so the
        // whole conversation has six messages.
        let inbox = env
            .store
            .conversations_in_mailbox(role(MailboxRole::Inbox), 0, 100)
            .unwrap();
        let row = inbox.iter().find(|c| mine(c)).unwrap();
        assert_eq!(inbox.iter().filter(|c| mine(c)).count(), 1, "{inbox:?}");
        assert_eq!(row.count, 3);
        let sent = env
            .store
            .conversations_in_mailbox(role(MailboxRole::Sent), 0, 100)
            .unwrap();
        let sent_row = sent.iter().find(|c| mine(c)).unwrap();
        assert_eq!(sent_row.count, 3);
        let all = env.store.conversation_of(row.latest.id).unwrap();
        assert_eq!(all.len(), 6);
        assert!(all.windows(2).all(|w| w[0].received_at <= w[1].received_at));
        assert!(
            env.store
                .emails_without_thread(env.account, 1000)
                .unwrap()
                .is_empty()
        );

        // Actions on the whole conversation: move to a test folder and back, then
        // delete. Only the three messages in the Inbox move; the sent copies
        // stay in Sent. Each step is run through the queue and read back
        // from the server by a sync.
        let inbox_id = role(MailboxRole::Inbox);
        // The test account's Archive folder has no role; use the emptiest
        // folder without one as the test folder.
        let test_folder = mailboxes
            .iter()
            .filter(|m| m.role.is_none())
            .min_by_key(|m| m.total.unwrap_or(u32::MAX))
            .unwrap();
        let (folder_id, folder_remote) = (test_folder.id, test_folder.remote_id.clone());
        let anchor = row.latest.id;
        let count_remote = |env: &crate::dev_server_send_test::Env, remote: &RemoteMailboxId| {
            env.store
                .conversation_of(anchor)
                .unwrap()
                .iter()
                .filter(|e| env.store.email_mailboxes(e.id).unwrap().contains(remote))
                .count()
        };
        let count_in = |env: &crate::dev_server_send_test::Env, r: MailboxRole| {
            let remote = &mailboxes
                .iter()
                .find(|m| m.role == Some(r))
                .unwrap()
                .remote_id;
            count_remote(env, remote)
        };
        let count_folder =
            |env: &crate::dev_server_send_test::Env| count_remote(env, &folder_remote);
        let moved =
            queue::move_conversation(&env.store, &SystemClock, row.latest.id, inbox_id, folder_id)
                .unwrap();
        assert_eq!(moved, 3);
        assert_eq!(count_in(&env, MailboxRole::Inbox), 0, "local at once");
        assert_eq!(env.run().await.done, 3);
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        assert_eq!(count_folder(&env), 3, "on the server");
        assert_eq!(count_in(&env, MailboxRole::Inbox), 0);
        assert_eq!(count_in(&env, MailboxRole::Sent), 3);

        let back =
            queue::move_conversation(&env.store, &SystemClock, row.latest.id, folder_id, inbox_id)
                .unwrap();
        assert_eq!(back, 3);
        assert_eq!(env.run().await.done, 3);
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        assert_eq!(count_in(&env, MailboxRole::Inbox), 3);
        assert_eq!(count_folder(&env), 0);

        let deleted =
            queue::delete_conversation(&env.store, &SystemClock, row.latest.id, inbox_id).unwrap();
        assert_eq!(deleted, 3);
        assert_eq!(env.run().await.done, 3);
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        assert_eq!(count_in(&env, MailboxRole::Trash), 3);
        assert_eq!(count_in(&env, MailboxRole::Inbox), 0);
        assert_eq!(count_in(&env, MailboxRole::Sent), 3, "sent copies stay");

        env.cleanup().await;
    });
}
