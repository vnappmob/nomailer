//! Signatures end to end against a JMAP test server, through the shell's real
//! HTTP client, the core's queue and a SQLite store. Ignored by default;
//! needs the same variables as `dev_server_test`. It sends one message to the
//! test account itself, deletes it at the end and always sets the account's
//! signature back to empty.

use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::backend::submit::MailSubmission;
use nomailer_core::compose::sanitize_composed;
use nomailer_core::message::render;
use nomailer_core::queue;
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;

use crate::dev_server_send_test::setup;
use crate::platform::{OsRandom, SystemClock};

const SIGNATURE: &str = "<p><strong>Alice Example</strong><br>Example Co.</p>";

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_signatures() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let identity = env.store.identities(env.account).unwrap()[0].clone();
        let subject = format!("nomailer test {} signature", env.tag);

        let outcome: Result<(), String> = async {
            // Saved locally at once, then sent through the queue.
            queue::save_signature(
                &env.store,
                &SystemClock,
                env.account,
                identity.id,
                SIGNATURE,
                None,
            )
            .map_err(|e| e.to_string())?;
            let view = queue::signatures(&env.store, env.account).map_err(|e| e.to_string())?;
            if view.pending != vec![identity.id] {
                return Err(format!("not pending after save: {view:?}"));
            }
            if env.run().await.done != 1 {
                return Err("the queue did not send the signature".into());
            }
            let held = env.backend.identities().await.map_err(|e| e.to_string())?;
            let held = &held[0];
            if held.html_signature != SIGNATURE || !held.text_signature.contains("Alice Example") {
                return Err(format!("server holds {held:?}"));
            }
            // A sync reads back what was saved.
            queue::sync_identities(&mut env.backend, &env.store, env.account)
                .await
                .map_err(|e| e.to_string())?;
            let local = &env.store.identities(env.account).unwrap()[0];
            if local.html_signature != SIGNATURE {
                return Err(format!("local after sync: {local:?}"));
            }

            // A message with the signature, as the composer builds it: an
            // empty line, the text, then the signature.
            let body = sanitize_composed(&format!("<p>Hello</p><p></p>{}", local.html_signature));
            let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account)
                .map_err(|e| e.to_string())?;
            let content = env.content(&subject, &body);
            queue::send_draft(&env.store, &SystemClock, draft, content)
                .map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                return Err("the queue did not send the message".into());
            }
            let copies = env.wait_until(|c| c.len() >= 2).await;
            if copies.len() < 2 {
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
            let text = rendered.text.unwrap_or_default().replace("\r\n", "\n");
            if !html.contains("<strong>Alice Example</strong>") {
                return Err(format!("html part: {html}"));
            }
            if !text.contains("Alice Example\nExample Co.") {
                return Err(format!("text part: {text}"));
            }
            Ok(())
        }
        .await;

        // Always set the signature back to empty.
        queue::save_signature(&env.store, &SystemClock, env.account, identity.id, "", None)
            .unwrap();
        assert_eq!(env.run().await.done, 1);
        let held = env.backend.identities().await.unwrap();
        env.cleanup().await;
        assert_eq!(
            held[0].html_signature, "",
            "the signature must be empty again"
        );
        assert_eq!(held[0].text_signature, "");
        outcome.unwrap();
    });
}

/// A one-pixel PNG, as the signature editor holds a picture (card p2-sig-01).
const PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_signature_images() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let identity = env.store.identities(env.account).unwrap()[0].clone();
        let subject = format!("nomailer test {} signature picture", env.tag);
        let signature = format!(
            "<p><img src=\"{PIXEL}\" alt=\"Logo\"> <span style=\"color: #c00000\">Alice Example</span></p>"
        );

        let outcome: Result<(), String> = async {
            // Pictures near the limit (two of 240 KB): the server gets the
            // signature without them (it refuses 2 KB or more), this device
            // keeps them.
            let mut filler = b"\x89PNG\r\n\x1a\n".to_vec();
            filler.resize(240 * 1024, 7);
            let picture = format!(
                "<img src=\"data:image/png;base64,{}\" alt=\"Big\">",
                nomailer_core::mime::base64(&filler)
            );
            queue::save_signature(
                &env.store,
                &SystemClock,
                env.account,
                identity.id,
                &format!("<p>{picture}{picture} Large</p>"),
                None,
            )
            .map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                let view = queue::signatures(&env.store, env.account).map_err(|e| e.to_string())?;
                return Err(format!("the large signature was refused: {:?}", view.error));
            }
            queue::save_signature(
                &env.store,
                &SystemClock,
                env.account,
                identity.id,
                &signature,
                None,
            )
            .map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                let view = queue::signatures(&env.store, env.account).map_err(|e| e.to_string())?;
                return Err(format!("the signature was refused: {:?}", view.error));
            }
            let held = env.backend.identities().await.map_err(|e| e.to_string())?;
            if held[0].html_signature.contains("<img")
                || !held[0].html_signature.contains("Alice Example")
            {
                return Err("the server should hold the signature without its picture".into());
            }
            // After a sync the identity still shows the picture.
            queue::sync_identities(&mut env.backend, &env.store, env.account)
                .await
                .map_err(|e| e.to_string())?;
            let local = env.store.identities(env.account).unwrap()[0].clone();
            if !local.html_signature.contains(PIXEL)
                || !local.html_signature.contains("color: #c00000")
            {
                return Err("the signature after a sync lost its picture or colour".into());
            }

            let body = sanitize_composed(&format!("<p>Hello</p><p></p>{}", local.html_signature));
            let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account)
                .map_err(|e| e.to_string())?;
            let message_id = env
                .store
                .draft(draft)
                .unwrap()
                .ok_or("no draft")?
                .message_id;
            queue::send_draft(
                &env.store,
                &SystemClock,
                draft,
                env.content(&subject, &body),
            )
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
            let parsed = mail_parser::MessageParser::default()
                .parse(&raw)
                .ok_or("the received message does not parse")?;
            let cid = format!("image1.{message_id}");
            let part = parsed
                .parts()
                .find(|p| p.content_id() == Some(cid.as_str()))
                .ok_or("no part with the picture's Content-ID")?;
            let kind = part
                .content_type()
                .map(|c| format!("{}/{}", c.ctype(), c.subtype().unwrap_or_default()));
            if kind.as_deref() != Some("image/png") {
                return Err(format!("picture part type {kind:?}"));
            }
            if part.decoded().get(..4) != Some(b"\x89PNG".as_slice()) {
                return Err("the picture's bytes changed".into());
            }
            let html = parsed.body_html(0).unwrap_or_default();
            if !html.contains(&format!("cid:{cid}")) || html.contains("data:image") {
                return Err("the HTML does not reference the picture by cid only".into());
            }
            let text = parsed.body_text(0).unwrap_or_default();
            if !text.contains("Logo Alice Example") {
                return Err("the text part lost the signature".into());
            }
            Ok(())
        }
        .await;

        // Always set the signature back to empty, whatever the local copy holds.
        let local = env.store.identities(env.account).unwrap()[0].clone();
        if !local.html_signature.is_empty() {
            queue::save_signature(&env.store, &SystemClock, env.account, identity.id, "", None)
                .unwrap();
            env.run().await;
        }
        let held = env.backend.identities().await.unwrap();
        env.cleanup().await;
        assert_eq!(
            held[0].html_signature, "",
            "the signature must be empty again"
        );
        outcome.unwrap();
    });
}
