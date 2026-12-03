//! Rules that run on this computer on arrival (card p5-14, D82), through
//! the core's sync engine and queue on the SQLite store, with a scripted
//! backend that keeps state per mailbox and ids like IMAP's
//! (`<uidvalidity>.<uid>.<mailbox>`): the baseline, each message run once
//! also across a restart, a new `UIDVALIDITY`, the 7-day limit, Gmail-like
//! accounts left out by capability, the rules kept after the server gains
//! rules, a missing folder, catch-up, and Run rules now.

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_core::backend::mail::{
    ArrivalMark, ChangeTracking, Changes, ChangesOutcome, EmailAddress, EmailPage, EmailSummary,
    Keyword, MailBackend, MailCapabilities, MailError, MailboxRole, PageRequest, RemoteEmailId,
    RemoteMailbox, RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::model::{AccountId, ListSort, NewAccount, OperationKind, RulesScript};
use nomailer_core::queue::{self, SaveOutcome};
use nomailer_core::rules::local::LOCAL_EXTENSIONS;
use nomailer_core::rules::script::{Row, RulesEdit};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::rules_sync::{
    ARRIVAL_WINDOW_MS, ArrivalRun, apply_on_arrival, delete_local_rules, run_local_now,
};
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::{SyncReport, sync_account};
use nomailer_store_sqlite::SqliteStore;

const DAY: i64 = 24 * 60 * 60 * 1000;
const T0: i64 = 1_800_000_000_000;

fn now<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the scripted backend never waits"),
    }
}

struct TestClock(Cell<i64>);

impl Clock for TestClock {
    fn now_unix_millis(&self) -> i64 {
        self.0.get()
    }

    async fn sleep(&self, duration: Duration) {
        let ms = i64::try_from(duration.as_millis()).unwrap();
        self.0.set(self.0.get() + ms);
    }
}

fn mailbox(id: &str, name: &str, role: Option<MailboxRole>) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: name.into(),
        parent: None,
        role,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
    }
}

fn address(email: &str) -> Vec<EmailAddress> {
    vec![EmailAddress {
        name: None,
        email: email.into(),
    }]
}

/// One message on the server: its folder, UID and headers.
#[derive(Clone)]
struct Message {
    mailbox: String,
    uid: u32,
    from: String,
    cc: String,
    subject: String,
    received_at: i64,
}

/// A server with one state per mailbox, like IMAP: each mailbox has a
/// `UIDVALIDITY` and hands out UIDs in order.
struct Server {
    caps: MailCapabilities,
    validity: u32,
    messages: Vec<Message>,
    next_uid: u32,
    /// The account's rules run on this computer on arrival.
    on_arrival: bool,
}

impl Server {
    fn new() -> Self {
        Self {
            caps: MailCapabilities {
                mailboxes: true,
                email_in_several_mailboxes: false,
                sync_scope: SyncScopeKind::PerMailbox,
                change_tracking: ChangeTracking::Exact,
                custom_keywords: true,
                stable_mailbox_ids: true,
                server_preview: false,
                server_threads: false,
                server_search: false,
                list_by_date: false,
                list_ids: false,
            },
            validity: 7,
            messages: Vec::new(),
            next_uid: 1,
            on_arrival: true,
        }
    }

    /// A message arrives in the Inbox; returns its UID.
    fn deliver(&mut self, from: &str, subject: &str, received_at: i64) -> u32 {
        self.deliver_cc(from, "", subject, received_at)
    }

    fn deliver_cc(&mut self, from: &str, cc: &str, subject: &str, received_at: i64) -> u32 {
        let uid = self.next_uid;
        self.next_uid += 1;
        self.messages.push(Message {
            mailbox: "INBOX".into(),
            uid,
            from: from.into(),
            cc: cc.into(),
            subject: subject.into(),
            received_at,
        });
        uid
    }

    fn id(&self, m: &Message) -> RemoteEmailId {
        RemoteEmailId(format!("{}.{}.{}", self.validity, m.uid, m.mailbox))
    }

    fn summary(&self, m: &Message) -> EmailSummary {
        EmailSummary {
            importance: Default::default(),
            id: self.id(m),
            mailboxes: vec![RemoteMailboxId(m.mailbox.clone())],
            message_id: Some(format!("{}@example.test", m.uid)),
            thread_id: None,
            references: Vec::new(),
            subject: Some(m.subject.clone()),
            from: address(&m.from),
            to: address("minh@home.example.test"),
            cc: if m.cc.is_empty() {
                Vec::new()
            } else {
                address(&m.cc)
            },
            // In seconds, as servers give it.
            received_at: Some(m.received_at / 1000),
            keywords: BTreeSet::new(),
            size: 100,
            preview: None,
            has_attachment: false,
        }
    }

    fn token(&self, mailbox: &str) -> String {
        let max = self
            .messages
            .iter()
            .filter(|m| m.mailbox == mailbox)
            .map(|m| m.uid)
            .max()
            .unwrap_or(0);
        format!("{}:{max}", self.validity)
    }
}

impl MailBackend for Server {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(vec![
            mailbox("INBOX", "Inbox", Some(MailboxRole::Inbox)),
            mailbox("Receipts", "Receipts", None),
            mailbox("Trash", "Trash", Some(MailboxRole::Trash)),
        ])
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        let mut emails: Vec<_> = self
            .messages
            .iter()
            .filter(|m| m.mailbox == mailbox.0)
            .map(|m| self.summary(m))
            .collect();
        emails.reverse();
        emails.truncate(page.limit as usize);
        Ok(EmailPage {
            emails,
            next: None,
            total: None,
        })
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Ok(self
            .messages
            .iter()
            .filter(|m| ids.contains(&self.id(m)))
            .map(|m| self.summary(m))
            .collect())
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(MailError::Unsupported("bodies"))
    }

    async fn current_state(&mut self, scope: &SyncScope) -> Result<SyncToken, MailError> {
        let SyncScope::Mailbox(m) = scope else {
            return Err(MailError::Unsupported("account state"));
        };
        Ok(SyncToken(self.token(&m.0)))
    }

    async fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        let SyncScope::Mailbox(m) = scope else {
            return Err(MailError::Unsupported("account changes"));
        };
        let (validity, seen) = since.0.split_once(':').unwrap();
        let new_state = SyncToken(self.token(&m.0));
        if validity.parse::<u32>().unwrap() != self.validity {
            return Ok(ChangesOutcome::Reset { new_state });
        }
        let seen: u32 = seen.parse().unwrap();
        let created = self
            .messages
            .iter()
            .filter(|x| x.mailbox == m.0 && x.uid > seen)
            .map(|x| self.id(x))
            .collect();
        Ok(ChangesOutcome::Changes(Changes {
            created,
            updated: Vec::new(),
            removed: Removed::Listed(Vec::new()),
            new_state,
        }))
    }

    fn arrival_mark(&self, id: &RemoteEmailId) -> Option<ArrivalMark> {
        let mut parts = id.0.splitn(3, '.');
        let validity = parts.next()?;
        let uid = parts.next()?.parse().ok()?;
        let mailbox = parts.next()?;
        Some(ArrivalMark {
            epoch: format!("{validity}.{mailbox}"),
            place: uid,
        })
    }
}

impl SieveScripts for Server {
    fn rules_run_locally(&self) -> bool {
        self.on_arrival
    }

    fn rules_on_arrival(&self) -> bool {
        self.on_arrival
    }
}

struct Env {
    store: SqliteStore,
    account: AccountId,
    server: Server,
    clock: TestClock,
}

fn rule(name: &str, conditions: Vec<Condition>, disposition: Disposition) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        conditions,
        mark_read: false,
        flag: false,
        disposition,
        stop: false,
    }
}

fn from(text: &str) -> Condition {
    Condition::Contains {
        field: Field::From,
        text: text.into(),
    }
}

/// An account whose rules run on arrival, synced once (the baseline), with
/// `rules` saved as its local rules.
fn env(rules: Vec<Rule>, before_first_sync: impl FnOnce(&mut Server)) -> Env {
    env_in(
        SqliteStore::open_in_memory().unwrap(),
        rules,
        before_first_sync,
    )
}

fn env_in(
    store: SqliteStore,
    rules: Vec<Rule>,
    before_first_sync: impl FnOnce(&mut Server),
) -> Env {
    let account = store
        .create_account(&NewAccount {
            name: "Personal".into(),
            session_url: "imaps://imap.example.test:993".into(),
            username: "minh@home.example.test".into(),
        })
        .unwrap();
    let mut server = Server::new();
    before_first_sync(&mut server);
    let clock = TestClock(Cell::new(T0));
    let mut env = Env {
        store,
        account,
        server,
        clock,
    };
    // The rules step records the mode.
    let extensions: Vec<String> = LOCAL_EXTENSIONS.iter().map(|e| (*e).to_owned()).collect();
    env.store
        .replace_rules(
            account,
            true,
            &extensions,
            "/",
            &RulesScript::Local {
                server: None,
                arrival: true,
            },
        )
        .unwrap();
    let report = env.sync();
    assert!(report.inbox_listed);
    let run = env.apply(&report, true);
    assert_eq!(run, ArrivalRun::default(), "the baseline runs nothing");
    if !rules.is_empty() {
        let view = queue::rules(&env.store, account).unwrap();
        let edit = RulesEdit {
            rows: rules
                .into_iter()
                .map(|rule| Row::Rule { block: None, rule })
                .collect(),
            blocked: None,
        };
        let saved = queue::save_rules(
            &env.store,
            &env.clock,
            account,
            &view.base,
            view.expected.as_deref(),
            &edit,
            false,
        )
        .unwrap();
        assert_eq!(saved, SaveOutcome::Queued);
    }
    env
}

impl Env {
    fn sync(&mut self) -> SyncReport {
        now(sync_account(&mut self.server, &self.store, self.account)).unwrap()
    }

    fn apply(&self, report: &SyncReport, first: bool) -> ArrivalRun {
        apply_on_arrival(
            &self.server,
            &self.store,
            &self.clock,
            self.account,
            report,
            first,
        )
        .unwrap()
    }

    fn subjects(&self, folder: &str) -> Vec<String> {
        let m = self
            .store
            .mailboxes(self.account)
            .unwrap()
            .into_iter()
            .find(|m| m.remote_id.0 == folder)
            .unwrap();
        let mut out: Vec<String> = self
            .store
            .emails_in_mailbox(m.id, ListSort::default(), 0, 100)
            .unwrap()
            .into_iter()
            .map(|e| e.subject.unwrap())
            .collect();
        out.sort();
        out
    }

    fn keywords(&self, subject: &str) -> BTreeSet<Keyword> {
        self.store
            .search_ids(self.account)
            .into_iter()
            .find(|(s, _)| s == subject)
            .map(|(_, k)| k)
            .unwrap()
    }

    fn queued_changes(&self) -> usize {
        self.store
            .operations(self.account)
            .unwrap()
            .into_iter()
            .filter(|o| matches!(o.kind, OperationKind::ChangeEmail { .. }))
            .count()
    }

    fn mark(&self) -> u64 {
        self.store.arrival_mark(self.account).unwrap().unwrap().mark
    }
}

/// Reads subject and keywords of every stored message of the account.
trait SearchIds {
    fn search_ids(&self, account: AccountId) -> Vec<(String, BTreeSet<Keyword>)>;
}

impl SearchIds for SqliteStore {
    fn search_ids(&self, account: AccountId) -> Vec<(String, BTreeSet<Keyword>)> {
        let mut out = Vec::new();
        for m in self.mailboxes(account).unwrap() {
            for c in self.rule_candidates(m.id, 1000).unwrap() {
                out.push((c.subject, c.keywords));
            }
        }
        out
    }
}

fn receipts_rule() -> Rule {
    let mut r = rule(
        "Receipts",
        vec![from("receipts@")],
        Disposition::MoveTo("Receipts".into()),
    );
    r.mark_read = true;
    r
}

#[test]
fn the_first_sync_sets_the_mark_and_files_nothing() {
    let env = env(vec![receipts_rule()], |s| {
        s.deliver("receipts@shop.example.test", "Old receipt", T0 - DAY);
        s.deliver("receipts@shop.example.test", "Older receipt", T0 - 2 * DAY);
    });
    assert_eq!(env.subjects("INBOX"), ["Old receipt", "Older receipt"]);
    assert_eq!(env.mark(), 2);
    assert_eq!(env.queued_changes(), 0);
}

#[test]
fn new_mail_is_filed_through_the_queue_once() {
    let mut env = env(vec![receipts_rule()], |s| {
        s.deliver("someone@example.test", "Hello", T0 - DAY);
    });
    env.server
        .deliver("receipts@shop.example.test", "Your order 5520", T0);
    env.server
        .deliver("friend@example.test", "Lunch Friday?", T0);
    env.clock.0.set(T0 + 60_000);
    let report = env.sync();
    assert_eq!(report.arrived.len(), 2);
    let run = env.apply(&report, false);
    assert_eq!(run.changed, 1);
    assert_eq!(run.moved_total(), 1);
    assert!(!run.catch_up, "a minute after the last step");
    // In the store at once, and on its way to the server.
    assert_eq!(env.subjects("Receipts"), ["Your order 5520"]);
    assert_eq!(env.subjects("INBOX"), ["Hello", "Lunch Friday?"]);
    assert!(
        env.keywords("Your order 5520")
            .contains(&Keyword::new(Keyword::SEEN))
    );
    assert_eq!(env.queued_changes(), 2, "read, then the move");
    assert_eq!(env.mark(), 3);
    // The same report again (a step repeated) does nothing more.
    let again = env.apply(&report, true);
    assert_eq!(again.changed, 0);
    assert_eq!(env.queued_changes(), 2);
}

#[test]
fn the_mark_survives_a_restart() {
    let path = std::env::temp_dir().join(format!(
        "nomailer-rules-arrival-{}.sqlite",
        std::process::id()
    ));
    let _ = std::fs::remove_file(&path);
    let mut env = env_in(
        SqliteStore::open(&path).unwrap(),
        vec![receipts_rule()],
        |_| {},
    );
    env.server
        .deliver("receipts@shop.example.test", "Before restart", T0);
    let report = env.sync();
    assert_eq!(env.apply(&report, false).changed, 1);
    // The app quits and starts again: a new store handle on the same file.
    let Env {
        store,
        account,
        server,
        clock,
    } = env;
    drop(store);
    let mut env = Env {
        store: SqliteStore::open(&path).unwrap(),
        account,
        server,
        clock,
    };
    assert_eq!(env.mark(), 1);
    // A message reported as new again (an answer replayed after the
    // restart) is not run a second time.
    let replay = SyncReport {
        arrived: report.arrived.clone(),
        ..SyncReport::default()
    };
    assert_eq!(env.apply(&replay, true).changed, 0);
    env.server
        .deliver("receipts@shop.example.test", "After restart", T0);
    env.clock.0.set(T0 + 60_000);
    let report = env.sync();
    let run = env.apply(&report, true);
    assert_eq!(run.changed, 1);
    assert!(run.catch_up, "the first step of the new run");
    assert_eq!(
        env.subjects("Receipts"),
        ["After restart", "Before restart"]
    );
    drop(env);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn a_new_uidvalidity_starts_again_without_running() {
    let mut env = env(vec![receipts_rule()], |s| {
        s.deliver("receipts@shop.example.test", "Kept", T0 - DAY);
    });
    env.server.validity = 8;
    env.server
        .deliver("receipts@shop.example.test", "After reset", T0);
    let report = env.sync();
    assert!(report.inbox_listed);
    assert!(report.arrived.is_empty());
    let run = env.apply(&report, false);
    assert_eq!(run.changed, 0);
    assert_eq!(env.subjects("INBOX"), ["After reset", "Kept"]);
    let state = env.store.arrival_mark(env.account).unwrap().unwrap();
    assert_eq!(state.epoch, "8.INBOX");
    assert_eq!(state.mark, 2);
    // Mail after the new baseline runs again.
    env.server
        .deliver("receipts@shop.example.test", "Next receipt", T0);
    let report = env.sync();
    assert_eq!(env.apply(&report, false).changed, 1);
    assert_eq!(env.subjects("Receipts"), ["Next receipt"]);
}

#[test]
fn mail_older_than_seven_days_stays_in_the_inbox() {
    let mut env = env(vec![receipts_rule()], |_| {});
    env.clock.0.set(T0 + 10 * DAY);
    env.server.deliver(
        "receipts@shop.example.test",
        "Week-old receipt",
        T0 + 10 * DAY - ARRIVAL_WINDOW_MS - 1,
    );
    env.server
        .deliver("receipts@shop.example.test", "Fresh receipt", T0 + 9 * DAY);
    let report = env.sync();
    let run = env.apply(&report, true);
    assert_eq!(run.changed, 1);
    assert_eq!(env.subjects("INBOX"), ["Week-old receipt"]);
    assert_eq!(env.subjects("Receipts"), ["Fresh receipt"]);
    assert_eq!(env.mark(), 2, "the old one is past the mark too");
}

#[test]
fn an_account_whose_mail_is_in_several_folders_never_runs_them() {
    let mut env = env(vec![receipts_rule()], |_| {});
    // A Gmail-like account: the capability, not the provider.
    env.server.caps.email_in_several_mailboxes = true;
    env.server
        .deliver("receipts@shop.example.test", "Labelled receipt", T0);
    let report = env.sync();
    assert_eq!(env.apply(&report, true), ArrivalRun::default());
    assert_eq!(env.subjects("INBOX"), ["Labelled receipt"]);
    assert_eq!(env.store.arrival_mark(env.account).unwrap(), None);
}

#[test]
fn rules_are_kept_read_only_once_the_server_keeps_rules() {
    let mut env = env(vec![receipts_rule()], |_| {});
    // The server now offers ManageSieve: the backend no longer runs rules
    // here and the rules step records the server's (empty) rules.
    env.server.on_arrival = false;
    env.server
        .deliver("receipts@shop.example.test", "Receipt after", T0);
    let report = env.sync();
    assert_eq!(env.apply(&report, false), ArrivalRun::default());
    assert_eq!(env.subjects("INBOX"), ["Receipt after"]);
    assert_eq!(env.store.arrival_mark(env.account).unwrap(), None);
    env.store
        .replace_rules(env.account, true, &[], "/", &RulesScript::None)
        .unwrap();
    let view = queue::rules(&env.store, env.account).unwrap();
    assert!(!view.local);
    assert_eq!(view.kept.len(), 1);
    assert_eq!(view.kept[0].name, "Receipts");
    assert!(
        run_local_now(
            &env.store,
            &env.clock,
            env.account,
            &[0],
            "Inbox",
            false,
            false
        )
        .is_err(),
        "Run rules now is for accounts whose rules run on arrival"
    );
    delete_local_rules(&env.store, env.account).unwrap();
    assert!(
        queue::rules(&env.store, env.account)
            .unwrap()
            .kept
            .is_empty()
    );
    // Coming back to rules on arrival starts from a new mark.
    env.server.on_arrival = true;
    env.server
        .deliver("receipts@shop.example.test", "While away", T0);
    let report = env.sync();
    assert_eq!(env.apply(&report, false).changed, 0);
    assert_eq!(env.mark(), 2);
}

#[test]
fn a_missing_folder_leaves_mail_in_the_inbox() {
    let mut club = rule(
        "Club notices",
        vec![Condition::Contains {
            field: Field::Subject,
            text: "[Club]".into(),
        }],
        Disposition::MoveTo("Club".into()),
    );
    club.flag = true;
    let mut env = env(vec![], |_| {});
    // Saved while Club existed; the folder was deleted elsewhere since.
    let text = format!(
        "require [\"fileinto\",\"imap4flags\"];\r\n# rule:[{}]\r\nif header :contains \"subject\" \"[Club]\"\r\n{{\r\n\taddflag \"\\\\Flagged\";\r\n\tfileinto \"Club\";\r\n}}\r\n",
        club.name
    );
    env.store.set_local_rules(env.account, &text).unwrap();
    env.server
        .deliver("club@example.test", "[Club] Training moves", T0);
    let report = env.sync();
    let run = env.apply(&report, false);
    assert_eq!(run.changed, 1, "flagged, not moved");
    assert_eq!(run.moved_total(), 0);
    assert_eq!(env.subjects("INBOX"), ["[Club] Training moves"]);
    assert!(
        env.keywords("[Club] Training moves")
            .contains(&Keyword::new(Keyword::FLAGGED))
    );
}

#[test]
fn a_catch_up_reports_what_moved() {
    let mut env = env(vec![receipts_rule()], |_| {});
    env.server
        .deliver("receipts@shop.example.test", "Overnight 1", T0);
    env.server
        .deliver("receipts@shop.example.test", "Overnight 2", T0);
    env.clock.0.set(T0 + 8 * 60 * 60 * 1000);
    let report = env.sync();
    let run = env.apply(&report, false);
    assert!(run.catch_up, "hours after the last step");
    assert_eq!(run.moved.len(), 1);
    assert_eq!(run.moved[0].1, 2);
    env.clock.0.set(env.clock.0.get() + 60_000);
    let now = env.clock.0.get();
    env.server
        .deliver("receipts@shop.example.test", "While open", now);
    let report = env.sync();
    let quiet = env.apply(&report, false);
    assert_eq!(quiet.moved_total(), 1);
    assert!(!quiet.catch_up, "mail arriving while the app runs");
}

#[test]
fn cc_counts_on_arrival() {
    let cc = rule(
        "Team",
        vec![Condition::Contains {
            field: Field::Cc,
            text: "team@".into(),
        }],
        Disposition::MoveTo("Receipts".into()),
    );
    let mut env = env(vec![cc], |_| {});
    env.server
        .deliver_cc("boss@example.test", "team@example.test", "Plan", T0);
    let report = env.sync();
    assert_eq!(env.apply(&report, false).changed, 1);
    assert_eq!(env.subjects("Receipts"), ["Plan"]);
}

#[test]
fn an_empty_inbox_takes_its_epoch_from_the_first_message() {
    let mut env = env(vec![receipts_rule()], |_| {});
    let state = env.store.arrival_mark(env.account).unwrap().unwrap();
    assert_eq!((state.epoch.as_str(), state.mark), ("", 0));
    env.server
        .deliver("receipts@shop.example.test", "First ever", T0);
    let report = env.sync();
    assert_eq!(env.apply(&report, false).changed, 1);
    assert_eq!(env.subjects("Receipts"), ["First ever"]);
    assert_eq!(
        env.store.arrival_mark(env.account).unwrap().unwrap().epoch,
        "7.INBOX"
    );
}

#[test]
fn run_rules_now_counts_then_queues() {
    let team = rule(
        "Team",
        vec![Condition::Contains {
            field: Field::Cc,
            text: "team@".into(),
        }],
        Disposition::MoveTo("Receipts".into()),
    );
    let env = env(vec![receipts_rule(), team], |s| {
        s.deliver("receipts@shop.example.test", "Old receipt", T0 - DAY);
        s.deliver("friend@example.test", "Hello", T0 - DAY);
    });
    // Block 1 is the receipts rule (block 0 is the header), block 2 looks
    // at Cc, which stored mail does not keep, so it is left out.
    let blocks = queue::rules(&env.store, env.account)
        .unwrap()
        .rows
        .iter()
        .map(|r| r.block)
        .collect::<Vec<_>>();
    let counted = run_local_now(
        &env.store,
        &env.clock,
        env.account,
        &blocks,
        "Inbox",
        false,
        false,
    )
    .unwrap();
    assert_eq!((counted.total, counted.matched, counted.changed), (2, 1, 0));
    assert_eq!(env.queued_changes(), 0);
    let ran = run_local_now(
        &env.store,
        &env.clock,
        env.account,
        &blocks,
        "Inbox",
        true,
        true,
    )
    .unwrap();
    assert_eq!((ran.matched, ran.changed, ran.failed), (1, 1, 0));
    assert_eq!(env.subjects("Receipts"), ["Old receipt"]);
    assert_eq!(env.subjects("INBOX"), ["Hello"]);
    assert!(
        run_local_now(
            &env.store,
            &env.clock,
            env.account,
            &blocks,
            "Nowhere",
            false,
            false
        )
        .is_err()
    );
}

#[test]
fn mail_a_failed_sync_stored_is_filed_at_the_next_step() {
    let mut env = env(vec![receipts_rule()], |_| {});
    env.clock.0.set(T0 + 60_000);
    let now = env.clock.0.get();
    env.server.deliver(
        "receipts@shop.example.test",
        "Stored, then the sync failed",
        now,
    );
    // The Inbox is stored, a later folder fails: the rules step never runs.
    let _lost = env.sync();
    env.clock.0.set(now + 60_000);
    let later = env.clock.0.get();
    env.server
        .deliver("receipts@shop.example.test", "Next sync", later);
    let report = env.sync();
    assert_eq!(
        report.arrived.len(),
        1,
        "the report has only the newer message"
    );
    let run = env.apply(&report, false);
    assert_eq!(run.moved_total(), 2);
    assert!(env.subjects("INBOX").is_empty());
    // Nothing runs twice.
    let report = env.sync();
    assert_eq!(env.apply(&report, false).changed, 0);
}

#[test]
fn mail_moved_back_into_the_inbox_is_not_filed_again() {
    let mut env = env(vec![receipts_rule()], |_| {});
    env.clock.0.set(T0 + 60 * 60 * 1000);
    let report = env.sync();
    env.apply(&report, false);
    // A new UID in the Inbox with the date the server first received it:
    // the user moved it back from Receipts (IMAP MOVE keeps INTERNALDATE).
    env.server.deliver(
        "receipts@shop.example.test",
        "Moved back",
        T0 - 2 * 60 * 60 * 1000,
    );
    let now = env.clock.0.get();
    env.server
        .deliver("receipts@shop.example.test", "Really new", now);
    env.clock.0.set(now + 60_000);
    let report = env.sync();
    let run = env.apply(&report, false);
    assert_eq!(run.moved_total(), 1);
    assert_eq!(env.subjects("INBOX"), ["Moved back"]);
}

#[test]
fn a_clock_set_back_does_not_hold_new_mail_back() {
    let mut env = env(vec![receipts_rule()], |_| {});
    env.clock.0.set(T0 + 2 * 60 * 60 * 1000);
    let report = env.sync();
    env.apply(&report, false);
    // The clock goes back an hour; mail arrives at the new time.
    env.clock.0.set(T0 + 60 * 60 * 1000);
    let now = env.clock.0.get();
    env.server
        .deliver("receipts@shop.example.test", "After the clock change", now);
    let report = env.sync();
    assert_eq!(env.apply(&report, false).moved_total(), 1);
}
