//! Remote images end to end against a JMAP test server (card ux-45, D52).
//! Synthetic HTML messages with remote images are created directly in the
//! test account's Inbox, Junk and Sent with `Email/set` (nothing is sent),
//! synced into a fresh store, fetched and rendered through the shell's own
//! decision (`mail::render_remembered`) under several settings. Prints
//! decisions and counts only. Ignored by default; needs the same variables
//! as `dev_server_test`. It deletes the messages it created.

use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::config::{ImageDecision, RemoteImages, Stored};
use crate::dev_server_send_test::setup;

/// A body with an https image, a plain-http one and a protocol-relative
/// one; the hosts are reserved test names and are never fetched here.
const BODY: &str = "<p>Remote pictures</p>\
    <img src=\"https://images.example.test/a.png\" alt=\"A\">\
    <img src=\"http://images.example.test/b.png\" alt=\"B\">\
    <img src=\"//images.example.test/c.png\" alt=\"C\">";

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_remote_images() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let outcome: Result<(), String> = async {
            let roles = env.store.mailboxes(env.account).map_err(|e| e.to_string())?;
            let id_of = |role: MailboxRole| {
                roles
                    .iter()
                    .find(|m| m.role == Some(role))
                    .map(|m| m.remote_id.0.clone())
            };
            let account = env.backend.client().session().account_id.clone();
            let mut create = serde_json::Map::new();
            for (key, role) in [
                ("inbox", MailboxRole::Inbox),
                ("junk", MailboxRole::Junk),
                ("sent", MailboxRole::Sent),
            ] {
                let Some(mailbox) = id_of(role) else {
                    println!("{key}: the test account has no such folder; skipped");
                    continue;
                };
                create.insert(
                    key.into(),
                    json!({
                        "mailboxIds": { mailbox: true },
                        "keywords": { "$seen": true },
                        "from": [{ "name": "News", "email": "news@shop.example.test" }],
                        "to": [{ "name": "Dev Test", "email": env.me }],
                        "subject": format!("nomailer test {} remote images {key}", env.tag),
                        "bodyValues": { "h": { "value": BODY } },
                        "htmlBody": [{ "partId": "h", "type": "text/html" }],
                    }),
                );
            }
            let made = env
                .backend
                .client()
                .call(&[("Email/set", json!({ "accountId": account, "create": create }))])
                .await
                .map_err(|e| format!("{e:?}"))?;
            let created = made[0].as_ref().map_err(|e| format!("{e:?}"))?["created"]
                .as_object()
                .cloned()
                .unwrap_or_default();
            println!("created {} synthetic messages", created.len());
            if !created.contains_key("inbox") {
                return Err("the Inbox message was not created".into());
            }
            sync_account(&mut env.backend, &env.store, env.account)
                .await
                .map_err(|e| format!("{e:?}"))?;

            let ask = Stored::default();
            assert_eq!(ask.remote_images, RemoteImages::Ask);
            let domain = Stored {
                allowed_domains: vec!["shop.example.test".into()],
                ..Stored::default()
            };
            let block = Stored {
                remote_images: RemoteImages::Block,
                ..domain.clone()
            };
            let mut problems = Vec::new();
            for (key, entry) in &created {
                let remote = nomailer_core::backend::mail::RemoteEmailId(
                    entry["id"].as_str().unwrap_or_default().into(),
                );
                let Some(email) = env
                    .store
                    .email_by_remote(env.account, &remote)
                    .map_err(|e| e.to_string())?
                else {
                    problems.push(format!("{key}: not in the store after a sync"));
                    continue;
                };
                let raw = raw_message(&mut env.backend, &env.store, email, 0)
                    .await
                    .map_err(|e| format!("{e:?}"))?;
                let open = |s: &Stored, show: bool| {
                    crate::mail::render_remembered(&env.store, s, email, &raw, show, false)
                };
                let first = open(&ask, false)?;
                let trusted = open(&domain, false)?;
                let never = open(&block, false)?;
                let upgraded = trusted.message.html.as_deref().is_some_and(|h| {
                    h.contains("https://images.example.test/b.png")
                        && h.contains("https://images.example.test/c.png")
                        && !h.contains("http://")
                });
                println!(
                    "{key}: ask {:?} (blocked {}), trusted domain {:?} (blocked {}, upgraded {upgraded}), never {:?}",
                    first.images,
                    first.message.blocked_remote,
                    trusted.images,
                    trusted.message.blocked_remote,
                    never.images,
                );
                let want = match key.as_str() {
                    "inbox" => (ImageDecision::Blocked, ImageDecision::Allowed),
                    "junk" => (ImageDecision::Junk, ImageDecision::Junk),
                    // Names no original (D116); the trust list is not asked.
                    _ => (ImageDecision::Blocked, ImageDecision::Blocked),
                };
                if (first.images, trusted.images) != want {
                    problems.push(format!("{key}: decisions {:?}", (first.images, trusted.images)));
                }
                if trusted.images == ImageDecision::Allowed
                    && (!upgraded || trusted.message.blocked_remote != 0)
                {
                    problems.push(format!("{key}: allowed images were not all kept over https"));
                }
                if first.images != ImageDecision::Allowed && first.message.blocked_remote != 3 {
                    problems.push(format!("{key}: {} blocked", first.message.blocked_remote));
                }
                if never.images == ImageDecision::Allowed {
                    problems.push(format!("{key}: loaded under Never load"));
                }
                // Show images on the Inbox message is remembered for it.
                if key != "junk" {
                    open(&ask, true)?;
                    let again = open(&ask, false)?;
                    if again.images != ImageDecision::Allowed {
                        problems.push(format!("{key}: Show images was not remembered"));
                    }
                }
            }
            if problems.is_empty() {
                Ok(())
            } else {
                Err(problems.join("; "))
            }
        }
        .await;
        env.cleanup().await;
        outcome.unwrap();
    });
}
