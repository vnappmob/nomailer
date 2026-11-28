//! Attachments end to end against a JMAP test server: attach files to a
//! draft, save it, send it to the test account itself, sync, list the
//! attachments of the delivered message and compare their bytes with what
//! was attached. Ignored by default; needs the variables of
//! `dev_server_test`. Messages are deleted at the end.

use nomailer_core::attachment;
use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::model::DraftId;
use nomailer_core::queue;
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::setup;
use crate::platform::{OsRandom, SystemClock};

/// Every byte value several times, so any encoding mistake shows.
fn binary() -> Vec<u8> {
    (0..300_000_u32).map(|i| (i % 251) as u8).collect()
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_attachments_round_trip() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let binary = binary();
        let text = "Báo cáo: caf\u{e9} \u{1f600}\r\nline two\r\n"
            .as_bytes()
            .to_vec();

        let draft: DraftId =
            queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        let mid = env.store.draft(draft).unwrap().unwrap().message_id;
        queue::save_draft(
            &env.store,
            &SystemClock,
            draft,
            env.content("attach", "<p>See attached.</p>"),
        )
        .unwrap();
        queue::add_attachment(&env.store, &SystemClock, draft, "data file.bin", &binary).unwrap();
        queue::add_attachment(&env.store, &SystemClock, draft, "Báo cáo.txt", &text).unwrap();
        assert_eq!(env.run().await.done, 1);

        // The saved draft carries both parts.
        let copies = env.wait_until(|c| c.iter().any(|c| c.1 == mid)).await;
        let draft_copy = copies.iter().find(|c| c.1 == mid).unwrap().0.clone();
        let account = env.backend.client().session().account_id.clone();
        let got = env
            .backend
            .client()
            .call(&[(
                "Email/get",
                json!({
                    "accountId": account,
                    "ids": [draft_copy],
                    "properties": ["hasAttachment", "attachments"],
                }),
            )])
            .await
            .unwrap();
        let got = got[0].as_ref().unwrap()["list"][0].clone();
        assert_eq!(got["hasAttachment"], true, "{got}");
        assert_eq!(got["attachments"].as_array().unwrap().len(), 2, "{got}");

        // Send; the delivered copy has the same bytes.
        queue::send_draft(
            &env.store,
            &SystemClock,
            draft,
            env.content("attach", "<p>See attached.</p>"),
        )
        .unwrap();
        assert_eq!(env.run().await.done, 1);
        let copies = env
            .wait_until(|c| {
                c.iter()
                    .any(|c| c.1 == mid && c.3.contains(&MailboxRole::Inbox))
            })
            .await;
        assert!(
            copies
                .iter()
                .any(|c| c.1 == mid && c.3.contains(&MailboxRole::Sent)),
            "{copies:?}"
        );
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
        let received = env
            .store
            .emails_in_mailbox(inbox.id, nomailer_core::model::ListSort::default(), 0, 50)
            .unwrap()
            .into_iter()
            .find(|e| e.subject.as_deref().is_some_and(|s| s.contains(&env.tag)))
            .unwrap();
        let raw = raw_message(&mut env.backend, &env.store, received.id, 0)
            .await
            .unwrap();
        let listed = attachment::list(&raw);
        assert_eq!(listed.len(), 2, "{listed:?}");
        assert_eq!(listed[0].name, "data file.bin");
        assert_eq!(listed[0].content_type, "application/octet-stream");
        assert_eq!(listed[0].size, binary.len());
        assert_eq!(listed[1].name, "Báo cáo.txt");
        assert!(listed[1].content_type.starts_with("text/plain"));
        let (_, first) = attachment::extract(&raw, 0).unwrap();
        let (_, second) = attachment::extract(&raw, 1).unwrap();
        assert!(first == binary, "binary attachment differs");
        assert_eq!(second, text);
        // The body is still readable next to the attachments.
        assert!(
            nomailer_core::message::render(&raw)
                .text
                .unwrap()
                .contains("See attached.")
        );

        env.cleanup().await;
    });
}
