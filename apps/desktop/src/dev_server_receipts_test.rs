//! Receipts, categories and follow-up flags end to end against a JMAP test
//! server (cards p4-14, p4-23), through the shell's real HTTP client, the
//! core's queue and SQLite stores. Ignored by default. It needs two test
//! accounts on the same server: the variables of `dev_server_test` for the
//! sender, and `NOMAILER_DEV_USER2` and `NOMAILER_DEV_PASSWORD2` for the
//! recipient; without the second it prints that it was skipped. Mail goes
//! only between the two accounts.
//!
//! `dev_server_receipts` sends a tagged message asking for a read receipt
//! (and a delivery receipt when the server offers DSN) to the second
//! account, which answers it through the queue; the sender then receives
//! the read receipt (and the delivery report, if the server sends one) and
//! reads it with `report_summary`. A category and a follow-up date with a
//! reminder are set on the received message and read back by a fresh store.
//! Everything the test creates on both accounts is deleted. It prints only
//! booleans, counts and timings.

use std::collections::HashSet;
use std::time::{Duration, Instant};

use nomailer_core::backend::mail::{EmailAddress, Keyword, MailboxRole};
use nomailer_core::backend::submit::MailSubmission;
use nomailer_core::category;
use nomailer_core::followup::{self, DateContext, FollowUpTarget};
use nomailer_core::model::{EmailId, ListSort, OperationState, ReceiptRequests};
use nomailer_core::queue;
use nomailer_core::receipts::{self, ReportKind, ReportStatus};
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::{Env, setup, setup_as};
use crate::platform::{OsRandom, SystemClock};

const USER2: &str = "NOMAILER_DEV_USER2";
const PASSWORD2: &str = "NOMAILER_DEV_PASSWORD2";

/// A category name outside ASCII, to check the keyword encoding on the
/// server.
const CATEGORY: &str = "Khách hàng VIP";
/// A follow-up date and a reminder (2030-01-08 12:00 UTC) far ahead, so
/// the reminder never fires during the test.
const DUE: &str = "2030-01-15";
const REMIND_AT: i64 = 1_894_104_000;

/// The failures of the account's queue, as their user-facing texts (which
/// hold no addresses).
fn failures(env: &Env) -> Vec<String> {
    env.store
        .operations(env.account)
        .unwrap()
        .into_iter()
        .filter(|o| o.state == OperationState::Failed)
        .map(|o| o.last_error.unwrap_or_default())
        .collect()
}

/// The stored emails of the account's Inbox, after a sync, newest first.
async fn inbox(env: &mut Env) -> Vec<nomailer_core::model::EmailListItem> {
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
    env.store
        .emails_in_mailbox(inbox.id, ListSort::default(), 0, 100)
        .unwrap()
}

/// Waits up to `secs` seconds for a message of this run in the Inbox.
async fn wait_in_inbox(env: &mut Env, secs: u64) -> Option<EmailId> {
    let until = Instant::now() + Duration::from_secs(secs);
    loop {
        let found = inbox(env)
            .await
            .into_iter()
            .find(|e| e.subject.as_deref().is_some_and(|s| s.contains(&env.tag)))
            .map(|e| e.id);
        if found.is_some() || Instant::now() > until {
            return found;
        }
        SystemClock.sleep(Duration::from_secs(2)).await;
    }
}

/// The server's keywords of one email.
async fn server_keywords(env: &Env, id: &str) -> Vec<String> {
    let account = env.backend.client().session().account_id.clone();
    let results = env
        .backend
        .client()
        .call(&[(
            "Email/get",
            json!({ "accountId": account, "ids": [id], "properties": ["keywords"] }),
        )])
        .await
        .unwrap();
    results[0].as_ref().unwrap()["list"][0]["keywords"]
        .as_object()
        .map(|k| k.keys().cloned().collect())
        .unwrap_or_default()
}

/// Deletes the emails `ids` of the account and the submissions that name
/// them.
async fn destroy(env: &Env, ids: &[String]) {
    if ids.is_empty() {
        return;
    }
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
    let submissions: Vec<String> = results[1]
        .as_ref()
        .map(|r| r["list"].as_array().cloned().unwrap_or_default())
        .unwrap_or_default()
        .iter()
        .filter(|s| {
            ids.iter()
                .any(|i| Some(i.as_str()) == s["emailId"].as_str())
        })
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect();
    let results = env
        .backend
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
    let destroyed = results[1].as_ref().unwrap()["destroyed"]
        .as_array()
        .map_or(0, Vec::len);
    assert_eq!(destroyed, ids.len(), "every email is deleted");
}

/// The undo status and, per recipient, whether it was delivered and the
/// code of the SMTP reply, of every submission of this run's emails.
async fn submission_status(env: &Env) -> Vec<String> {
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
                    "properties": ["emailId", "undoStatus", "deliveryStatus"],
                }),
            ),
        ])
        .await
        .unwrap();
    results[1]
        .as_ref()
        .map(|r| r["list"].as_array().cloned().unwrap_or_default())
        .unwrap_or_default()
        .iter()
        .filter(|s| {
            ids.iter()
                .any(|i| Some(i.as_str()) == s["emailId"].as_str())
        })
        .map(|s| {
            let recipients: Vec<String> = s["deliveryStatus"]
                .as_object()
                .map(|d| {
                    d.values()
                        .map(|r| {
                            let code: String = r["smtpReply"]
                                .as_str()
                                .unwrap_or_default()
                                .chars()
                                .take(9)
                                .collect();
                            format!("delivered {} reply {code}", r["delivered"])
                        })
                        .collect()
                })
                .unwrap_or_default();
            format!("{}: {}", s["undoStatus"], recipients.join("; "))
        })
        .collect()
}

/// The server id of a stored email.
fn remote(env: &Env, email: EmailId) -> String {
    env.store.email_locator(email).unwrap().unwrap().remote_id.0
}

/// Deletes what earlier runs that failed before cleaning up left behind:
/// tagged messages on both accounts and the reports about them in the
/// sender's Inbox.
async fn leftovers(sender: &mut Env, reader: &Env) {
    reader.cleanup().await;
    sender.cleanup().await;
    let mut ids = Vec::new();
    for e in inbox(sender).await {
        let raw = raw_message(&mut sender.backend, &sender.store, e.id, 0)
            .await
            .unwrap();
        if String::from_utf8_lossy(&raw).contains("nomailer test")
            && receipts::report_summary(&raw).is_some()
        {
            ids.push(remote(sender, e.id));
        }
    }
    if !ids.is_empty() {
        eprintln!(
            "receipts: deleting {} report(s) left by earlier runs",
            ids.len()
        );
    }
    destroy(sender, &ids).await;
}

#[test]
#[ignore = "needs two accounts on a JMAP test server"]
fn dev_server_receipts() {
    if std::env::var_os(USER2).is_none() || std::env::var_os(PASSWORD2).is_none() {
        eprintln!("receipts: {USER2} and {PASSWORD2} are not set; skipped");
        return;
    }
    tauri::async_runtime::block_on(async {
        let start = Instant::now();
        let started_at = SystemClock.now_unix_millis().div_euclid(1000);
        let mut sender = setup(SqliteStore::open_in_memory().unwrap()).await;
        let mut reader = setup_as(SqliteStore::open_in_memory().unwrap(), USER2, PASSWORD2).await;
        reader.tag = sender.tag.clone();
        assert!(
            !sender.me.eq_ignore_ascii_case(&reader.me),
            "two different accounts"
        );
        leftovers(&mut sender, &reader).await;
        let dsn = sender.backend.delivery_receipts();
        eprintln!("receipts: the server advertises DSN: {dsn}");

        // (a) A message asking for a read receipt, and a delivery receipt
        // when the server offers one.
        let mut content = sender.content("receipts", "<p>Receipts test.</p>");
        content.to = vec![EmailAddress {
            name: Some("Dev Test 2".into()),
            email: reader.me.clone(),
        }];
        content.receipts = ReceiptRequests {
            read: true,
            delivery: dsn,
        };
        let draft =
            queue::create_draft(&sender.store, &OsRandom, &SystemClock, sender.account).unwrap();
        queue::send_draft(&sender.store, &SystemClock, draft, content).unwrap();
        let run = sender.run().await;
        assert_eq!(
            (run.done, run.failed),
            (1, 0),
            "the submission is accepted: {:?}",
            failures(&sender)
        );
        eprintln!(
            "receipts: submission accepted (DSN parameters sent: {dsn}) after {:?}",
            start.elapsed()
        );

        // (b) The recipient finds the request and sends the receipt.
        let received = wait_in_inbox(&mut reader, 60)
            .await
            .expect("the message reaches the second account");
        eprintln!("receipts: delivered after {:?}", start.elapsed());
        let raw = raw_message(&mut reader.backend, &reader.store, received, 0)
            .await
            .unwrap();
        let item = reader.store.email(received).unwrap().unwrap();
        let request = receipts::request_of(&raw, &item.keywords).expect("a read receipt is asked");
        assert_eq!(request.notify.len(), 1);
        assert!(request.notify[0].email.eq_ignore_ascii_case(&sender.me));
        eprintln!(
            "receipts: request found; Return-Path present: {}",
            request.return_path.is_some()
        );
        queue::answer_receipt(
            &reader.store,
            &OsRandom,
            &SystemClock,
            received,
            true,
            false,
        )
        .unwrap();
        let run = reader.run().await;
        let failed = failures(&reader);
        assert_eq!(
            (run.done, run.failed),
            (2, 0),
            "the mark and the receipt go out: {failed:?}"
        );
        let received_remote = remote(&reader, received);
        let keywords = server_keywords(&reader, &received_remote).await;
        let mdn_sent = keywords.iter().any(|k| k == receipts::MDN_SENT);
        eprintln!("receipts: $mdnsent on the server: {mdn_sent}");
        assert!(mdn_sent);
        // Asked again, nothing more is queued.
        queue::answer_receipt(
            &reader.store,
            &OsRandom,
            &SystemClock,
            received,
            true,
            false,
        )
        .unwrap();
        assert_eq!(reader.run().await.done, 0, "a receipt is sent once");
        let reader_copies = reader.copies().await;
        let report_in_sent = reader_copies
            .iter()
            .filter(|c| c.3.contains(&MailboxRole::Sent) && !c.2)
            .count();
        eprintln!("receipts: copies of the receipt in Sent: {report_in_sent}");
        assert_eq!(report_in_sent, 1);

        // (c) The sender receives the read receipt, and a delivery report
        // when the server sends one; both carry the original's headers.
        let until = Instant::now() + Duration::from_secs(60);
        let mut checked: HashSet<EmailId> = HashSet::new();
        let mut reports: Vec<(EmailId, ReportKind)> = Vec::new();
        let mut mdn_at = None;
        let mut dsn_at = None;
        loop {
            for e in inbox(&mut sender).await {
                if e.received_at.is_some_and(|t| t < started_at - 60) || !checked.insert(e.id) {
                    continue;
                }
                let raw = raw_message(&mut sender.backend, &sender.store, e.id, 0)
                    .await
                    .unwrap();
                if !String::from_utf8_lossy(&raw).contains(&sender.tag) {
                    continue;
                }
                let Some(summary) = receipts::report_summary(&raw) else {
                    continue;
                };
                match summary.kind {
                    ReportKind::Read => {
                        assert_eq!(summary.lines.len(), 1);
                        let line = &summary.lines[0];
                        assert_eq!(line.status, ReportStatus::Read);
                        assert!(line.recipient.eq_ignore_ascii_case(&reader.me));
                        assert!(line.at.is_some());
                        mdn_at.get_or_insert(start.elapsed());
                    }
                    ReportKind::Delivery => {
                        let delivered = summary.lines.iter().any(|l| {
                            l.status == ReportStatus::Delivered
                                && l.recipient.eq_ignore_ascii_case(&reader.me)
                        });
                        eprintln!(
                            "receipts: delivery report with {} line(s), delivered: {delivered}",
                            summary.lines.len()
                        );
                        dsn_at.get_or_insert(start.elapsed());
                    }
                }
                reports.push((e.id, summary.kind));
            }
            let waiting_dsn = dsn && dsn_at.is_none();
            if (mdn_at.is_some() && !waiting_dsn) || Instant::now() > until {
                break;
            }
            SystemClock.sleep(Duration::from_secs(3)).await;
        }
        eprintln!("receipts: read receipt received and parsed after {mdn_at:?}");
        eprintln!("receipts: delivery report received after {dsn_at:?}");

        // (d) A category and a follow-up through the queue, read back by a
        // fresh store.
        let keyword = category::keyword_for(CATEGORY).unwrap();
        queue::set_keyword(
            &reader.store,
            &SystemClock,
            received,
            keyword.as_str(),
            true,
        )
        .unwrap();
        queue::set_follow_up(
            &reader.store,
            &SystemClock,
            received,
            &FollowUpTarget::Custom {
                due: Some(DUE.into()),
                remind_at: Some(REMIND_AT),
            },
            &DateContext {
                today: "2026-11-22".into(),
                offset_minutes: 0,
                reminders: true,
            },
        )
        .unwrap();
        let run = reader.run().await;
        assert_eq!(run.failed, 0, "{:?}", failures(&reader));
        let fresh = setup_as(SqliteStore::open_in_memory().unwrap(), USER2, PASSWORD2).await;
        let again = fresh
            .store
            .email_by_remote(
                fresh.account,
                &nomailer_core::backend::mail::RemoteEmailId(received_remote.clone()),
            )
            .unwrap()
            .expect("the fresh store has the message");
        let item = fresh.store.email(again).unwrap().unwrap();
        let names = category::names(&item.keywords);
        assert_eq!(names, vec![CATEGORY.to_lowercase()]);
        assert_eq!(
            category::name_of(&keyword).as_deref(),
            Some(CATEGORY.to_lowercase().as_str())
        );
        let state = followup::state(&item.keywords);
        assert!(state.flagged && !state.complete);
        assert_eq!(state.due.as_deref(), Some(DUE));
        assert_eq!(state.remind_at, Some(REMIND_AT));
        assert!(item.keywords.contains(&Keyword::new(receipts::MDN_SENT)));
        eprintln!("receipts: category and follow-up read back by a fresh store: true");

        // What the server says about the receipt's submission: status and
        // SMTP reply codes only.
        for line in submission_status(&reader).await {
            eprintln!("receipts: receipt submission {line}");
        }

        // Clean up both accounts: the message, its copy in Sent, the
        // receipt and its copy, the delivery report.
        let reader_ids: Vec<String> = reader.copies().await.into_iter().map(|c| c.0).collect();
        destroy(&reader, &reader_ids).await;
        let mut ids: Vec<String> = sender.copies().await.into_iter().map(|c| c.0).collect();
        for (id, _) in &reports {
            let remote_id = remote(&sender, *id);
            if !ids.contains(&remote_id) {
                ids.push(remote_id);
            }
        }
        destroy(&sender, &ids).await;
        eprintln!(
            "receipts: deleted {} email(s) of the sender and {} of the recipient; total {:?}",
            ids.len(),
            reader_ids.len(),
            start.elapsed()
        );
        assert!(mdn_at.is_some(), "the read receipt arrives within a minute");
    });
}
