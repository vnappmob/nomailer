//! Rules as Sieve end to end against a JMAP test server, through the shell's
//! real HTTP client, the core's queue and a SQLite store. Ignored by
//! default; needs the same variables as `dev_server_test`. It refuses to run
//! when the account already has an active Sieve script. It creates a folder
//! and a rule, sends one message to the test account itself, and removes the
//! script, the folder and the messages at the end.

use std::time::Duration;

use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::compose::sanitize_composed;
use nomailer_core::queue;
use nomailer_core::rules::{Condition, Disposition, Field, Rule, RuleSet};
use nomailer_core::shell::{Clock, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Value, json};

use crate::dev_server_send_test::{Env, setup};
use crate::platform::{OsRandom, SystemClock};

/// The messages of this run: (subject, mailbox ids, keywords).
async fn messages(env: &Env) -> Vec<(String, Vec<String>, Vec<String>)> {
    let account = env.backend.client().session().account_id.clone();
    let results = env
        .backend
        .client()
        .call(&[
            (
                "Email/query",
                json!({ "accountId": account, "filter": { "subject": env.tag } }),
            ),
            (
                "Email/get",
                json!({
                    "accountId": account,
                    "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
                    "properties": ["subject", "keywords", "mailboxIds"],
                }),
            ),
        ])
        .await
        .unwrap();
    let keys = |v: &Value| -> Vec<String> {
        v.as_object()
            .map(|o| o.keys().cloned().collect())
            .unwrap_or_default()
    };
    results[1].as_ref().unwrap()["list"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            (
                e["subject"].as_str().unwrap_or_default().to_owned(),
                keys(&e["mailboxIds"]),
                keys(&e["keywords"]),
            )
        })
        .collect()
}

async fn send(env: &mut Env, subject: &str) {
    let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
    let content = env.content(subject, &sanitize_composed("<p>ping</p>"));
    queue::send_draft(&env.store, &SystemClock, draft, content).unwrap();
    assert_eq!(env.run().await.done, 1);
}

/// Waits until a message of this run with `marker` in its subject is in a
/// mailbox other than the Sent folder, then returns what the server holds.
async fn delivered(env: &Env, marker: &str, sent: &str) -> Vec<(String, Vec<String>, Vec<String>)> {
    for _ in 0..30 {
        let all = messages(env).await;
        if all
            .iter()
            .any(|m| m.0.contains(marker) && m.1.iter().any(|b| b != sent))
        {
            return all;
        }
        SystemClock.sleep(Duration::from_secs(1)).await;
    }
    messages(env).await
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_rules() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        queue::sync_rules(&mut env.backend, &env.store, &SystemClock, env.account)
            .await
            .unwrap();
        let view = queue::rules(&env.store, env.account).unwrap();
        assert!(view.supported, "the server must offer Sieve scripts");
        assert!(
            view.foreign.is_none(),
            "the account has an active script of its own; not touching it"
        );

        let account = env.backend.client().session().account_id.clone();
        let folder_name = format!("rule-test-{}", env.tag);
        let made = env
            .backend
            .client()
            .call(&[(
                "Mailbox/set",
                json!({ "accountId": account, "create": { "f": { "name": folder_name } } }),
            )])
            .await
            .unwrap();
        let folder_id = made[0].as_ref().unwrap()["created"]["f"]["id"]
            .as_str()
            .expect("the test folder was not created")
            .to_owned();

        let outcome: Result<(Vec<_>, Vec<_>), String> = async {
            nomailer_core::sync::sync_account(&mut env.backend, &env.store, env.account)
                .await
                .map_err(|e| format!("{e:?}"))?;
            let rules = RuleSet {
                rules: vec![Rule {
                    name: "Rule test".into(),
                    enabled: true,
                    conditions: vec![Condition::Contains {
                        field: Field::Subject,
                        text: "[rule-test]".into(),
                    }],
                    mark_read: true,
                    flag: true,
                    disposition: Disposition::MoveTo(folder_name.clone()),
                    stop: true,
                }],
                ..RuleSet::default()
            };
            queue::save_rules(&env.store, &SystemClock, env.account, rules.clone(), false)
                .map_err(|e| e.to_string())?;
            if env.run().await.done != 1 {
                return Err("the queue did not send the rules".into());
            }
            // A second device reads the same rules back.
            queue::sync_rules(&mut env.backend, &env.store, &SystemClock, env.account)
                .await
                .map_err(|e| e.to_string())?;
            let view = queue::rules(&env.store, env.account).map_err(|e| e.to_string())?;
            if view.rules != rules || view.foreign.is_some() {
                return Err(format!("rules read back differ: {view:?}"));
            }

            send(&mut env, "[rule-test] filed").await;
            send(&mut env, "plain").await;
            let sent = env
                .store
                .mailboxes(env.account)
                .map_err(|e| e.to_string())?
                .into_iter()
                .find(|m| m.role == Some(nomailer_core::backend::mail::MailboxRole::Sent))
                .map(|m| m.remote_id.0)
                .ok_or("no Sent folder")?;
            let filed = delivered(&env, "[rule-test]", &sent).await;
            let plain = delivered(&env, "plain", &sent).await;
            Ok((filed, plain))
        }
        .await;

        // Always remove what this test made, whatever happened above.
        let scripts = env.backend.sieve_scripts().await.unwrap();
        for script in scripts.iter().filter(|s| s.name == queue::RULES_SCRIPT) {
            env.backend.delete_sieve_script(&script.id).await.unwrap();
        }
        env.cleanup().await;
        env.backend
            .client()
            .call(&[(
                "Mailbox/set",
                json!({
                    "accountId": account,
                    "destroy": [folder_id],
                    "onDestroyRemoveEmails": true,
                }),
            )])
            .await
            .unwrap();
        let left = env.backend.sieve_scripts().await.unwrap();
        assert!(
            left.iter()
                .all(|s| s.name != queue::RULES_SCRIPT && !s.active),
            "the test's script must be gone: {left:?}"
        );

        let (filed, plain) = outcome.unwrap();
        let in_folder: Vec<_> = filed
            .iter()
            .filter(|m| m.0.contains("[rule-test]") && m.1.contains(&folder_id))
            .collect();
        assert_eq!(
            in_folder.len(),
            1,
            "the matching message is filed: {filed:?}"
        );
        let keywords = &in_folder[0].2;
        assert!(
            keywords.contains(&"$seen".to_owned()),
            "marked read: {keywords:?}"
        );
        assert!(
            keywords.contains(&"$flagged".to_owned()),
            "flagged: {keywords:?}"
        );
        assert!(
            !in_folder[0].1.iter().any(|b| b != &folder_id),
            "it is only in the folder"
        );
        let other: Vec<_> = plain
            .iter()
            .filter(|m| m.0.contains("plain") && !m.1.contains(&folder_id))
            .collect();
        assert!(
            !other.is_empty(),
            "the other message stays out of the folder"
        );
        println!("rule applied: filed in the test folder, read and flagged");
    });
}
