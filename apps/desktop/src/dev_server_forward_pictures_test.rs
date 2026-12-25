//! The original's remote pictures in a forward, end to end against a JMAP
//! test server (card ux-134, D115): two synthetic HTML messages with remote
//! pictures, one simple and one with a layout of its own, are created in the
//! test account's Inbox with `Email/set`, then forwarded through the queue to
//! the test account itself, and the addresses are read in the received
//! copies. Prints booleans only. Ignored by default; needs the same variables
//! as `dev_server_test`. It deletes the messages it created and sent.

use nomailer_core::backend::mail::{EmailAddress, MailboxRole, RemoteEmailId};
use nomailer_core::compose::ReplyMode;
use nomailer_core::message::render_with;
use nomailer_core::model::ListSort;
use nomailer_core::queue;
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::config::{ImageDecision, Stored};
use crate::dev_server_send_test::setup;
use crate::platform::{OsRandom, SystemClock};

/// The host is a reserved test name and is never fetched.
const PICTURE: &str = "<img src=\"https://images.example.test/logo.png?a=1&amp;b=2\" \
    alt=\"Shop logo\" width=\"200\" height=\"60\">";
const ADDRESS: &str = "https://images.example.test/logo.png?a=1&amp;b=2";
const BACKGROUND: &str = "https://images.example.test/background.png";
const TRACKER: &str = "https://track.example.test/open.gif";

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_forward_pictures() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let outcome: Result<(), String> = async {
            let inbox = env
                .store
                .mailboxes(env.account)
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|m| m.role == Some(MailboxRole::Inbox))
                .ok_or("no inbox")?;
            let tracker = format!("<img src=\"{TRACKER}\" width=\"1\" height=\"1\">");
            let bodies = [
                ("simple", format!("<p>Hello</p>{PICTURE}{tracker}")),
                (
                    "complex",
                    format!(
                        "<table align=\"center\"><tr><td \
                         style=\"background-image:url({BACKGROUND})\">{PICTURE}{tracker}\
                         </td></tr></table>"
                    ),
                ),
            ];
            let account = env.backend.client().session().account_id.clone();
            let mut problems = Vec::new();
            for (key, body) in bodies {
                let made = env
                    .backend
                    .client()
                    .call(&[(
                        "Email/set",
                        json!({ "accountId": account, "create": { "o": {
                            "mailboxIds": { inbox.remote_id.0.clone(): true },
                            "keywords": { "$seen": true },
                            "from": [{ "name": "Shop", "email": "news@shop.example.test" }],
                            "to": [{ "name": "Dev Test", "email": env.me }],
                            "subject": format!("nomailer test {} pictures {key}", env.tag),
                            "bodyValues": { "h": { "value": body } },
                            "htmlBody": [{ "partId": "h", "type": "text/html" }],
                        } } }),
                    )])
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                let id = made[0].as_ref().map_err(|e| format!("{e:?}"))?["created"]["o"]["id"]
                    .as_str()
                    .ok_or("the original was not created")?
                    .to_owned();
                sync_account(&mut env.backend, &env.store, env.account)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                let original = env
                    .store
                    .email_by_remote(env.account, &RemoteEmailId(id))
                    .map_err(|e| e.to_string())?
                    .ok_or("the original is not in the store after a sync")?;
                let raw = raw_message(&mut env.backend, &env.store, original, 0)
                    .await
                    .map_err(|e| format!("{e:?}"))?;

                let draft = queue::create_reply(
                    &env.store,
                    &OsRandom,
                    &SystemClock,
                    original,
                    &raw,
                    ReplyMode::Forward,
                )
                .map_err(|e| e.to_string())?;
                let stored = env
                    .store
                    .draft(draft)
                    .map_err(|e| e.to_string())?
                    .ok_or("no draft")?;
                let framed = stored.quote.is_some();
                let mut content = stored.content;
                content.to = vec![EmailAddress {
                    name: Some("Dev Test".into()),
                    email: env.me.clone(),
                }];
                let subject = content.subject.clone();
                queue::send_draft(&env.store, &SystemClock, draft, content)
                    .map_err(|e| e.to_string())?;
                // The run may also set the forwarded mark of the message before.
                let report = env.run().await;
                let left = env.store.draft(draft).map_err(|e| e.to_string())?;
                if report.failed + report.deferred + report.rolled_back != 0 || left.is_some() {
                    return Err(format!("{key}: the queue did not send the forward"));
                }

                // Delivery is asynchronous: sync until the copy is in the Inbox.
                let mut received = None;
                for _ in 0..30 {
                    sync_account(&mut env.backend, &env.store, env.account)
                        .await
                        .map_err(|e| format!("{e:?}"))?;
                    received = env
                        .store
                        .emails_in_mailbox(inbox.id, ListSort::default(), 0, 50)
                        .map_err(|e| e.to_string())?
                        .into_iter()
                        .find(|e| e.subject.as_deref() == Some(subject.as_str()));
                    if received.is_some() {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                // The copy in Sent takes the original's decision (D116).
                let sent = env
                    .store
                    .mailboxes(env.account)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .find(|m| m.role == Some(MailboxRole::Sent))
                    .ok_or("no Sent folder")?;
                let copy = env
                    .store
                    .emails_in_mailbox(sent.id, ListSort::default(), 0, 50)
                    .map_err(|e| e.to_string())?
                    .into_iter()
                    .find(|e| e.subject.as_deref() == Some(subject.as_str()))
                    .ok_or(format!("{key}: no copy in Sent"))?;
                let copy_raw = raw_message(&mut env.backend, &env.store, copy.id, 0)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                let decide = |settings: &Stored| {
                    crate::mail::render_remembered(&env.store, settings, copy.id, &copy_raw, false, false)
                        .map(|s| s.images)
                };
                let trusted = Stored {
                    allowed_domains: vec!["shop.example.test".into()],
                    ..Stored::default()
                };
                let follows = decide(&Stored::default())? == ImageDecision::Blocked
                    && decide(&trusted)? == ImageDecision::Allowed;

                let received = received.ok_or(format!("{key}: the forward was not delivered"))?;
                let raw = raw_message(&mut env.backend, &env.store, received.id, 0)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                let message = mail_parser::MessageParser::default()
                    .parse(&raw)
                    .ok_or("the received copy does not parse")?;
                let html = message.body_html(0).unwrap_or_default().into_owned();
                let shown = render_with(&raw, true).html.unwrap_or_default();

                let address = html.contains(&format!("src=\"{ADDRESS}\""))
                    && html.contains("alt=\"Shop logo\"")
                    && html.contains("width=\"200\"");
                let background = html.contains(BACKGROUND);
                let no_tracker = !html.contains(TRACKER);
                let no_marker = !html.contains("data-original-src");
                let readable = shown.contains(ADDRESS);
                println!(
                    "{key}: framed {framed}, picture {address}, background {background}, \
                     no tracker {no_tracker}, no marker {no_marker}, shown when allowed {readable}, \
                     Sent copy follows the original {follows}"
                );
                if framed != (key == "complex")
                    || background != framed
                    || !(address && no_tracker && no_marker && readable && follows)
                {
                    problems.push(key);
                }
            }
            if problems.is_empty() {
                Ok(())
            } else {
                Err(format!("wrong in: {}", problems.join(", ")))
            }
        }
        .await;
        env.cleanup().await;
        outcome.unwrap();
    });
}
