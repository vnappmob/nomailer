//! Send later and the mailbox quota end to end against a JMAP test server
//! (cards p4-13, p4-15), through the shell's real HTTP client, the core's
//! queue and a SQLite store. Ignored by default; needs the same variables as
//! `dev_server_test`. Messages go to the test account itself; the server must
//! advertise `FUTURERELEASE` for the send-later test, which skips otherwise.
//!
//! `dev_server_send_later` sends two messages to be released about 100
//! seconds ahead. The first must not reach the Inbox before then and must
//! after it; the second is cancelled and must never arrive, and is a draft
//! again. It takes about two and a half minutes. Everything the test creates
//! is deleted.

use std::time::Duration;

use nomailer_core::backend::mail::{MailBackend, MailboxRole};
use nomailer_core::backend::submit::MailSubmission;
use nomailer_core::model::QuotaStatus;
use nomailer_core::queue;
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::refresh_quota;
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::setup;
use crate::platform::{OsRandom, SystemClock};

/// Seconds ahead of now the messages are released: above the 60 seconds
/// below which the core keeps a send in its own queue.
const AHEAD: i64 = 100;

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_send_later() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let Some(limit) = env.backend.delayed_send_limit() else {
            eprintln!("the server does not advertise delayed send; nothing to check");
            return;
        };
        assert!(limit > u64::try_from(AHEAD).unwrap());
        // No global cleanup: other runs share the account and delete by prefix.
        let release = SystemClock.now_unix_millis().div_euclid(1000) + AHEAD;
        let send = |env: &crate::dev_server_send_test::Env, subject: &str| {
            let draft =
                queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
            queue::send_draft_at(
                &env.store,
                &SystemClock,
                draft,
                env.content(subject, "<p>Send later test.</p>"),
                Some(release),
            )
            .unwrap();
            draft
        };
        let kept = send(&env, "later delivered");
        let cancelled = send(&env, "later cancelled");
        assert_eq!(env.run().await.done, 2);
        for draft in [kept, cancelled] {
            let d = env.store.draft(draft).unwrap().unwrap();
            assert!(d.held.is_some(), "the server accepted and holds it");
            assert_eq!(d.send_at, Some(release));
        }

        // The second one is taken back at once.
        assert_eq!(
            queue::unschedule(&env.store, &SystemClock, cancelled).unwrap(),
            queue::Unscheduled::Queued
        );
        assert_eq!(env.run().await.done, 1);
        let d = env.store.draft(cancelled).unwrap().unwrap();
        assert!(d.held.is_none() && d.send_at.is_none());
        assert!(d.remote_id.is_some(), "its copy is a draft on the server");

        // Well before the time, neither message is in the Inbox; the first
        // is in Sent, the second back in Drafts.
        SystemClock.sleep(Duration::from_secs(10)).await;
        let early = env.copies().await;
        let in_inbox = |c: &[(String, String, bool, Vec<MailboxRole>)]| {
            c.iter()
                .filter(|c| c.3.contains(&MailboxRole::Inbox))
                .count()
        };
        assert_eq!(in_inbox(&early), 0, "nothing is delivered early");
        assert!(early.iter().any(|c| c.3.contains(&MailboxRole::Sent)));
        assert!(
            early
                .iter()
                .any(|c| c.2 && c.3.contains(&MailboxRole::Drafts))
        );
        assert!(
            !early
                .iter()
                .any(|c| c.3.contains(&MailboxRole::Sent) && c.3.contains(&MailboxRole::Drafts))
        );

        // After the time, the first arrives, and only the first.
        let wait_until = release + 90;
        let mut delivered = 0;
        while SystemClock.now_unix_millis().div_euclid(1000) < wait_until {
            delivered = in_inbox(&env.copies().await);
            if delivered > 0 {
                break;
            }
            SystemClock.sleep(Duration::from_secs(3)).await;
        }
        assert_eq!(delivered, 1, "the message arrives after its time, once");
        let arrived = SystemClock.now_unix_millis().div_euclid(1000);
        assert!(arrived >= release - 2, "not before its time");
        // The cancelled one never does: give it a little longer.
        SystemClock.sleep(Duration::from_secs(20)).await;
        assert_eq!(
            in_inbox(&env.copies().await),
            1,
            "the cancelled one never arrives"
        );

        // Clean up: the messages and the submissions that name them.
        let ids: Vec<String> = env.copies().await.into_iter().map(|c| c.0).collect();
        let account = env.backend.client().session().account_id.clone();
        let results = env
            .backend
            .client()
            .call(&[
                ("EmailSubmission/query", json!({ "accountId": account })),
                (
                    "EmailSubmission/get",
                    json!({
                        "accountId": account,
                        "#ids": { "resultOf": "0", "name": "EmailSubmission/query", "path": "/ids" },
                        "properties": ["emailId"],
                    }),
                ),
            ])
            .await
            .unwrap();
        let submissions: Vec<String> = results[1].as_ref().unwrap()["list"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|s| {
                ids.iter()
                    .any(|i| Some(i.as_str()) == s["emailId"].as_str())
            })
            .filter_map(|s| s["id"].as_str().map(str::to_owned))
            .collect();
        env.backend
            .client()
            .call(&[
                (
                    "EmailSubmission/set",
                    json!({ "accountId": account, "destroy": submissions }),
                ),
                ("Email/set", json!({ "accountId": account, "destroy": ids })),
            ])
            .await
            .unwrap();
    });
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_quota() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let read = env.backend.quota().await.unwrap();
        refresh_quota(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        let stored = env.store.quota(env.account).unwrap();
        assert_eq!(stored, read, "what was read is what is stored");
        match read {
            QuotaStatus::Unsupported => eprintln!("quota: the server does not report quota"),
            QuotaStatus::Unlimited => eprintln!("quota: the account has no limit set"),
            QuotaStatus::Limited(q) => {
                assert!(q.hard_limit > 0);
                eprintln!("quota: {} percent of the limit used", q.percent());
            }
        }
    });
}
