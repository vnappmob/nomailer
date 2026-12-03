//! Rules that run on this computer on arrival for an IMAP account whose
//! server keeps no rules (card p5-14, D82): the account's capability, no
//! ManageSieve session, the arrival order read from IMAP ids, and the core's
//! sync, rules step and arrival step on a scripted session
//! (`fixtures/rules-on-arrival.imap`) with the in-memory store.

use std::time::Duration;

use nomailer_core::backend::mail::{MailBackend, MailError, RemoteEmailId};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::model::{AccountId, ListSort, NewAccount, OperationKind, RulesScript};
use nomailer_core::queue::{self, SaveOutcome};
use nomailer_core::rules::script::{Row, RulesEdit};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::rules_sync::apply_on_arrival;
use nomailer_core::shell::{Clock, Random, Store};
use nomailer_core::sync::sync_account;
use nomailer_store_mem::MemStore;

use crate::mock::MockStream;
use crate::test_connector::TestConnector;
use crate::{AccountAddress, ImapAccount, ImapSettings, SieveProbe};

const TRANSCRIPT: &str = include_str!("../fixtures/rules-on-arrival.imap");

/// 2026-12-03 09:00 UTC, after the messages of the second sync.
const NOW: i64 = 1_796_288_400_000;

struct Fixed;
impl Random for Fixed {
    fn fill_bytes(&self, buf: &mut [u8]) {
        buf.fill(7);
    }
}
impl Clock for Fixed {
    fn now_unix_millis(&self) -> i64 {
        NOW
    }
    async fn sleep(&self, _: Duration) {}
}

/// 2026-12-02 12:00 UTC: the first sync, before the messages of the second.
struct Early;
impl Clock for Early {
    fn now_unix_millis(&self) -> i64 {
        1_796_212_800_000
    }
    async fn sleep(&self, _: Duration) {}
}

fn settings() -> ImapSettings {
    ImapSettings {
        address: AccountAddress::parse(
            "imaps://imap.example.test/?smtp=submissions://smtp.example.test&address=user%40example.test",
        )
        .unwrap(),
        user: "user@example.test".into(),
        credential: crate::Credential::Password("test-password".into()),
        name: None,
    }
}

/// An account on the scripted session; no ManageSieve server answers, so
/// any attempt to reach one fails.
async fn account(transcript: &str) -> ImapAccount<TestConnector, Fixed, Fixed> {
    let connector = TestConnector {
        imap: Some(MockStream::from_transcript(transcript)),
        smtp: None,
        sieve: None,
    };
    ImapAccount::connect(connector, settings(), Fixed, Fixed)
        .await
        .unwrap()
}

#[tokio::test]
async fn the_mode_follows_the_shells_answer_and_reads_no_scripts() {
    let mut a = account(TRANSCRIPT).await;
    // No answer yet: no mode.
    assert!(!a.rules_run_locally() && !a.rules_on_arrival());
    a.set_rules_on_arrival(true);
    assert!(a.rules_run_locally() && a.rules_on_arrival());
    assert!(!a.sieve_supported());
    // No ManageSieve session is opened (the connector has none to give).
    assert_eq!(
        a.sieve_scripts().await,
        Err(MailError::Unsupported("sieve scripts"))
    );
    // A server that keeps rules wins over a stale answer.
    a.set_sieve(SieveProbe {
        offered: true,
        extensions: vec!["fileinto".into(), "imap4flags".into()],
    });
    assert!(!a.rules_run_locally() && !a.rules_on_arrival());
}

#[tokio::test]
async fn a_gmail_server_never_runs_rules_on_arrival() {
    let transcript = "S: * OK Test server ready
C: LOGIN \"user@example.test\" \"test-password\"
S: {tag} OK Logged in
C: CAPABILITY
S: * CAPABILITY IMAP4rev1 X-GM-EXT-1 SPECIAL-USE
S: {tag} OK CAPABILITY completed
";
    let mut a = account(transcript).await;
    a.set_rules_on_arrival(true);
    assert!(!a.rules_run_locally() && !a.rules_on_arrival());
}

#[tokio::test]
async fn arrival_marks_are_uids_within_uidvalidity_and_folder() {
    let a = account(TRANSCRIPT).await;
    let mark = a
        .arrival_mark(&RemoteEmailId("1700000101.42.INBOX".into()))
        .unwrap();
    assert_eq!((mark.epoch.as_str(), mark.place), ("1700000101.INBOX", 42));
    // A folder name may hold the separator.
    let nested = a
        .arrival_mark(&RemoteEmailId("9.7.INBOX.Projects".into()))
        .unwrap();
    assert_eq!(nested.epoch, "9.INBOX.Projects");
    assert_eq!(a.arrival_mark(&RemoteEmailId("not-an-id".into())), None);
}

fn rule(name: &str, field: Field, text: &str, folder: &str) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        conditions: vec![Condition::Contains {
            field,
            text: text.into(),
        }],
        mark_read: true,
        flag: false,
        disposition: Disposition::MoveTo(folder.into()),
        stop: false,
    }
}

fn subjects(store: &MemStore, account: AccountId, folder: &str) -> Vec<String> {
    let m = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.remote_id.0 == folder)
        .unwrap();
    let mut out: Vec<String> = store
        .emails_in_mailbox(m.id, ListSort::default(), 0, 50)
        .unwrap()
        .into_iter()
        .map(|e| e.subject.unwrap_or_default())
        .collect();
    out.sort();
    out
}

#[tokio::test]
async fn new_inbox_mail_is_filed_through_the_queue() {
    let mut a = account(TRANSCRIPT).await;
    a.set_rules_on_arrival(true);
    let store = MemStore::new();
    let id = store
        .create_account(&NewAccount {
            name: "Personal".into(),
            session_url: "imaps://imap.example.test".into(),
            username: "user@example.test".into(),
        })
        .unwrap();

    // First sync, then the rules step records the mode; the arrival step
    // sets the mark on the stored Inbox and runs nothing.
    let report = sync_account(&mut a, &store, id).await.unwrap();
    assert!(report.inbox_listed);
    queue::sync_rules(&mut a, &store, &Fixed, id).await.unwrap();
    let state = store.rules(id).unwrap().unwrap();
    assert!(state.supported);
    assert_eq!(
        state.script,
        RulesScript::Local {
            server: None,
            arrival: true
        }
    );
    assert_eq!(state.folder_separator, "/");
    let run = apply_on_arrival(&a, &store, &Early, id, &report, true).unwrap();
    assert_eq!(run.changed, 0);
    assert_eq!(subjects(&store, id, "INBOX"), ["Hello", "Older receipt"]);

    // The user saves two rules: one on the sender, one on Cc.
    let view = queue::rules(&store, id).unwrap();
    assert!(view.local && view.arrival);
    let edit = RulesEdit {
        rows: vec![
            Row::Rule {
                block: None,
                rule: rule("Receipts", Field::From, "receipts@", "Receipts"),
            },
            Row::Rule {
                block: None,
                rule: rule("Team", Field::Cc, "team@", "Receipts"),
            },
        ],
        blocked: None,
    };
    let saved = queue::save_rules(
        &store,
        &Fixed,
        id,
        &view.base,
        view.expected.as_deref(),
        &edit,
        false,
    )
    .unwrap();
    assert_eq!(saved, SaveOutcome::Queued);
    // Saving local rules queues nothing.
    assert!(store.operations(id).unwrap().is_empty());

    // Second sync: two new messages; both rules file one each.
    let report = sync_account(&mut a, &store, id).await.unwrap();
    assert!(!report.inbox_listed);
    assert_eq!(report.arrived.len(), 2);
    let run = apply_on_arrival(&a, &store, &Fixed, id, &report, false).unwrap();
    assert_eq!((run.changed, run.moved_total(), run.failed), (2, 2, 0));
    assert_eq!(subjects(&store, id, "INBOX"), ["Hello", "Older receipt"]);
    assert_eq!(
        subjects(&store, id, "Receipts"),
        ["Plan for Friday", "Your order 5520 has shipped"]
    );
    // Each one marked read and moved through the queue.
    let changes = store
        .operations(id)
        .unwrap()
        .into_iter()
        .filter(|o| matches!(o.kind, OperationKind::ChangeEmail { .. }))
        .count();
    assert_eq!(changes, 4);
    assert_eq!(store.arrival_mark(id).unwrap().unwrap().mark, 4);
}
