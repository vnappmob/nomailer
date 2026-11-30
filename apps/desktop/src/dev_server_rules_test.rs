//! Rules as Sieve end to end against a JMAP test server, through the shell's
//! real HTTP client, the core's queue and a SQLite store. Ignored by
//! default; needs the same variables as `dev_server_test`.
//!
//! First (only when no script is active): it creates a folder and a rule,
//! which creates and activates `nomailer-rules`, sends one message to the
//! test account itself, and removes the script, the folder and the messages
//! at the end. Then (card p5-09, D72): it makes a tagged synthetic script in
//! Roundcube's format active, with one rule nomailer can edit and one it
//! cannot, loads it, edits the first rule, saves, and checks that the script
//! is still the active one, that the second rule is byte-identical and that
//! no other script was written. Afterwards exactly what was active before is
//! active again and the tagged script is deleted, also after a failed step.
//! Prints booleans and counts only, never script text.

use std::time::Duration;

use nomailer_backend_jmap::client::CAP_SIEVE;
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::compose::sanitize_composed;
use nomailer_core::queue;
use nomailer_core::rules::script::{Row, RulesEdit, Script};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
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
        let before = env.backend.sieve_scripts().await.unwrap();
        println!(
            "before: scripts={} active={}",
            before.len(),
            before.iter().any(|s| s.active)
        );
        assert!(
            !before.iter().any(|s| s.name == queue::RULES_SCRIPT),
            "the account already has a script named nomailer-rules; remove it first"
        );
        webmail_script(&mut env, &before).await;
        if before.iter().any(|s| s.active) {
            println!("first part skipped: a script is active");
            return;
        }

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
            let rule = Rule {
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
            };
            let view = queue::rules(&env.store, env.account).map_err(|e| e.to_string())?;
            let edit = RulesEdit {
                rows: vec![Row::Rule {
                    block: None,
                    rule: rule.clone(),
                }],
                blocked: None,
            };
            let outcome = queue::save_rules(
                &env.store,
                &SystemClock,
                env.account,
                &view.base,
                view.expected.as_deref(),
                &edit,
                false,
            )
            .map_err(|e| e.to_string())?;
            if outcome != queue::SaveOutcome::Queued || env.run().await.done != 1 {
                return Err("the queue did not send the rules".into());
            }
            // A second device reads the same rules back.
            queue::sync_rules(&mut env.backend, &env.store, &SystemClock, env.account)
                .await
                .map_err(|e| e.to_string())?;
            let view = queue::rules(&env.store, env.account).map_err(|e| e.to_string())?;
            let back = view.rows.first().and_then(|r| r.rule.as_ref());
            if back != Some(&rule) || view.rows.len() != 1 || view.reserved.is_some() {
                return Err("the rules read back differ".into());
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

/// The script a Roundcube user might have: one rule nomailer can edit and
/// one it cannot. Neither matches real mail (tagged subjects and a header
/// no message has); the second only keeps the message.
fn webmail_text(tag: &str) -> (String, String) {
    let opaque = format!(
        "# rule:[webmail only {tag}]\r\n\
         if anyof (header :matches \"subject\" \"*{tag}-never*\", header :contains \"x-nomailer-test\" \"{tag}\")\r\n\
         {{\r\n\tkeep;\r\n}}\r\n"
    );
    let text = format!(
        "require [\"imap4flags\"];\r\n\
         # rule:[editable {tag}]\r\n\
         if header :contains \"subject\" \"[{tag}-never]\"\r\n\
         {{\r\n\taddflag \"\\\\Seen\";\r\n}}\r\n{opaque}"
    );
    (text, opaque)
}

/// Activates `id`, or nothing when `None`, without changing any script.
async fn activate(env: &Env, id: Option<&str>) -> bool {
    let account = env.backend.client().session().account_id.clone();
    let args = match id {
        Some(id) => json!({ "accountId": account, "onSuccessActivateScript": id }),
        None => json!({ "accountId": account, "onSuccessDeactivateScript": true }),
    };
    env.backend
        .client()
        .call_using(&[CAP_SIEVE], &[("SieveScript/set", args)])
        .await
        .is_ok_and(|r| r.first().is_some_and(Result::is_ok))
}

/// D72 against the server: the active webmail script is edited in place.
async fn webmail_script(env: &mut Env, before: &[nomailer_core::backend::sieve::SieveScriptInfo]) {
    let tag = format!("p509{}", &env.tag[..8.min(env.tag.len())]);
    let name = format!("nomailer-test-webmail-{tag}");
    let (text, opaque) = webmail_text(&tag);
    let was_active = before.iter().find(|s| s.active).map(|s| s.id.clone());

    let outcome: Result<(), String> = async {
        env.backend
            .store_sieve_script(None, &name, &text, true)
            .await
            .map_err(|e| format!("{e:?}"))?;
        queue::sync_rules(&mut env.backend, &env.store, &SystemClock, env.account)
            .await
            .map_err(|e| e.to_string())?;
        let view = queue::rules(&env.store, env.account).map_err(|e| e.to_string())?;
        let shown = view.script.as_deref() == Some(name.as_str());
        let kinds: Vec<bool> = view.rows.iter().map(|r| r.rule.is_some()).collect();
        println!(
            "webmail script: shown={shown} rows={} editable={:?} reason={}",
            view.rows.len(),
            kinds,
            view.rows.get(1).is_some_and(|r| r.reason.is_some())
        );
        if !shown || kinds != [true, false] {
            return Err("the webmail script was not read as expected".into());
        }
        let mut edited = view.rows[0].rule.clone().ok_or("no rule")?;
        edited.flag = true;
        let edit = RulesEdit {
            rows: vec![
                Row::Rule {
                    block: Some(view.rows[0].block),
                    rule: edited.clone(),
                },
                Row::Keep {
                    block: view.rows[1].block,
                    enabled: true,
                },
            ],
            blocked: None,
        };
        let saved = queue::save_rules(
            &env.store,
            &SystemClock,
            env.account,
            &view.base,
            view.expected.as_deref(),
            &edit,
            false,
        )
        .map_err(|e| e.to_string())?;
        let report = env.run().await;
        println!(
            "save: queued={} done={} failed={}",
            saved == queue::SaveOutcome::Queued,
            report.done,
            report.failed
        );
        if report.done != 1 {
            return Err("the edit was not saved".into());
        }
        let scripts = env.backend.sieve_scripts().await.map_err(|e| format!("{e:?}"))?;
        let ours = scripts.iter().find(|s| s.name == name).ok_or("the script is gone")?;
        let server = env.backend.sieve_content(&ours.id).await.map_err(|e| format!("{e:?}"))?;
        let parsed = Script::parse(&server).map_err(|e| format!("{e:?}"))?;
        let rule_back = parsed.rules().next().and_then(|(_, r)| r.rule.clone());
        let opaque_kept = server.ends_with(&opaque);
        let still_active = ours.active;
        let no_other = !scripts.iter().any(|s| s.name == queue::RULES_SCRIPT)
            && scripts.len() == before.len() + 1;
        println!(
            "server: still_active={still_active} opaque_byte_identical={opaque_kept} edit_read_back={} no_other_script={no_other}",
            rule_back.as_ref() == Some(&edited)
        );
        if !(still_active && opaque_kept && rule_back == Some(edited) && no_other) {
            return Err("the script on the server is not as expected".into());
        }
        Ok(())
    }
    .await;

    // Restore exactly what was active, then remove the tagged script.
    let restored = activate(env, was_active.as_deref()).await;
    let mut deleted = false;
    if let Ok(scripts) = env.backend.sieve_scripts().await {
        for s in scripts
            .iter()
            .filter(|s| s.name == name || s.name == queue::RULES_SCRIPT)
        {
            deleted |= env.backend.delete_sieve_script(&s.id).await.is_ok();
        }
    }
    let after = env.backend.sieve_scripts().await.unwrap_or_default();
    let same = after == before;
    println!("restored: active_restored={restored} deleted={deleted} same_as_before={same}");
    // The store follows the server again for the first part.
    for op in env.store.operations(env.account).unwrap_or_default() {
        let _ = env.store.finish_operation(op.id);
    }
    queue::sync_rules(&mut env.backend, &env.store, &SystemClock, env.account)
        .await
        .unwrap();
    assert!(same, "the scripts are as they were");
    outcome.unwrap();
}
