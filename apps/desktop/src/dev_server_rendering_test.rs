//! Mail rendering fidelity end to end against a JMAP test server (card
//! p4-18): a message with a picture placed in the body and a table, sent
//! through the queue to the test account itself, read back through the
//! reading pane's `render`. Ignored by default; needs the same variables as
//! `dev_server_test`. It deletes the messages it sent.

use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::compose::sanitize_composed;
use nomailer_core::message::render;
use nomailer_core::queue;
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;

use crate::dev_server_send_test::setup;
use crate::platform::{OsRandom, SystemClock};

/// A one-pixel PNG, as the composer holds a pasted picture.
const PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_rendering_fidelity() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let subject = format!("nomailer test {} rendering", env.tag);

        let outcome: Result<(), String> = async {
            // As the editor writes it (see the composer's e2e tests).
            let body = sanitize_composed(&format!(
                "<p style=\"text-align: center\">Plan <img src=\"{PIXEL}\" alt=\"Dot\"></p>\
                 <table border=\"1\" cellpadding=\"6\" style=\"border-collapse: collapse; min-width: 75px;\">\
                 <tbody><tr><th><p>Time</p></th><th><p>Task</p></th></tr>\
                 <tr><td><p>07:00</p></td><td><p>Shelving</p></td></tr></tbody></table>"
            ));
            if !body.contains("<img") || !body.contains("<table") {
                return Err(format!("the composer's sanitizer dropped content: {body}"));
            }
            let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account)
                .map_err(|e| e.to_string())?;
            queue::send_draft(&env.store, &SystemClock, draft, env.content(&subject, &body))
                .map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                return Err("the queue did not send the message".into());
            }
            if env.wait_until(|c| c.len() >= 2).await.len() < 2 {
                return Err("the message was not delivered".into());
            }
            sync_account(&mut env.backend, &env.store, env.account)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let inbox = env
                .store
                .mailboxes(env.account)
                .unwrap()
                .into_iter()
                .find(|m| m.role == Some(MailboxRole::Inbox))
                .ok_or("no inbox")?;
            let received = env
                .store
                .emails_in_mailbox(inbox.id, nomailer_core::model::ListSort::default(), 0, 50)
                .unwrap()
                .into_iter()
                .find(|e| e.subject.as_deref().is_some_and(|s| s.contains(&env.tag)))
                .ok_or("not in the inbox")?;
            let raw = raw_message(&mut env.backend, &env.store, received.id, 0)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let rendered = render(&raw);
            let html = rendered.html.unwrap_or_default();
            // The picture travelled as a cid: part and is shown again from it.
            if !html.contains(PIXEL) || html.contains("cid:") {
                return Err("the received picture is not shown in the body".into());
            }
            let picture = rendered
                .attachments
                .iter()
                .find(|a| a.content_type == "image/png")
                .ok_or("no picture part")?;
            if !picture.shown_in_body {
                return Err("the picture part is not marked as shown in the body".into());
            }
            if rendered.blocked_remote != 0 {
                return Err(format!("{} remote references blocked", rendered.blocked_remote));
            }
            for needle in ["<table", "border=\"1\"", "Shelving", "text-align:center"] {
                if !html.contains(needle) {
                    return Err(format!("the received body lost {needle}"));
                }
            }
            let text = rendered.text.unwrap_or_default();
            if !text.contains("07:00\tShelving") {
                return Err("the text part lost the table's cells".into());
            }
            Ok(())
        }
        .await;

        env.cleanup().await;
        outcome.unwrap();
    });
}
