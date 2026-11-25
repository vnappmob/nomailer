//! Rules as Sieve through the core's queue on the SQLite store, with a
//! scripted backend holding scripts: the dialog's local state, the queued
//! save, foreign scripts, refusals and retries.

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_core::backend::mail::{
    ChangeTracking, ChangesOutcome, EmailChange, EmailPage, EmailSummary, MailBackend,
    MailCapabilities, MailChanges, MailError, PageRequest, RemoteEmailId, RemoteMailbox,
    RemoteMailboxId, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::sieve::{SieveScriptInfo, SieveScripts};
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, WriteCheckpoint,
    WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::housekeeping;
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::queue::{self, QueueError};
use nomailer_core::rules::{self, Condition, Disposition, Field, Rule, RuleSet};
use nomailer_core::shell::{Clock, Store};
use nomailer_store_sqlite::SqliteStore;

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

/// A server holding Sieve scripts.
struct Server {
    supported: bool,
    extensions: Vec<String>,
    /// (id, name, active, content)
    scripts: Vec<(String, String, bool, String)>,
    /// Answers for the next stores; a store without one succeeds.
    answers: VecDeque<Result<(), MailError>>,
    /// The `existing` id of every store call.
    stores: Vec<Option<String>>,
    /// Stores applied by the server whose answer is then lost.
    lose_answers: u32,
}

impl Server {
    fn new() -> Self {
        Self {
            supported: true,
            extensions: ["fileinto", "imap4flags", "mime"]
                .map(str::to_owned)
                .to_vec(),
            scripts: Vec::new(),
            answers: VecDeque::new(),
            stores: Vec::new(),
            lose_answers: 0,
        }
    }

    fn with_script(mut self, name: &str, active: bool, content: &str) -> Self {
        let id = format!("s{}", self.scripts.len() + 1);
        self.scripts.push((id, name.into(), active, content.into()));
        self
    }

    fn named(&self, name: &str) -> &(String, String, bool, String) {
        self.scripts.iter().find(|s| s.1 == name).unwrap()
    }
}

impl SieveScripts for Server {
    fn sieve_supported(&self) -> bool {
        self.supported
    }

    fn sieve_extensions(&self) -> Vec<String> {
        self.extensions.clone()
    }

    async fn sieve_scripts(&mut self) -> Result<Vec<SieveScriptInfo>, MailError> {
        Ok(self
            .scripts
            .iter()
            .map(|s| SieveScriptInfo {
                id: s.0.clone(),
                name: s.1.clone(),
                active: s.2,
            })
            .collect())
    }

    async fn sieve_content(&mut self, id: &str) -> Result<String, MailError> {
        self.scripts
            .iter()
            .find(|s| s.0 == id)
            .map(|s| s.3.clone())
            .ok_or(MailError::NotFound)
    }

    async fn store_sieve_script(
        &mut self,
        existing: Option<&str>,
        name: &str,
        content: &str,
    ) -> Result<(), MailError> {
        self.stores.push(existing.map(str::to_owned));
        self.answers.pop_front().unwrap_or(Ok(()))?;
        for s in &mut self.scripts {
            s.2 = false;
        }
        match existing {
            Some(id) => {
                let s = self.scripts.iter_mut().find(|s| s.0 == id).unwrap();
                s.2 = true;
                s.3 = content.into();
            }
            None => {
                let id = format!("s{}", self.scripts.len() + 1);
                self.scripts.push((id, name.into(), true, content.into()));
            }
        }
        if self.lose_answers > 0 {
            self.lose_answers -= 1;
            return Err(MailError::Network("connection reset".into()));
        }
        Ok(())
    }
}

// The queue's bounds ask for automatic replies too; this server has none.
impl AutoReplies for Server {
    fn auto_replies_supported(&self) -> bool {
        false
    }

    async fn get_auto_replies(&mut self) -> Result<AutoReplySettings, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn set_auto_replies(&mut self, _settings: &AutoReplySettings) -> Result<(), MailError> {
        Err(MailError::Unsupported("test"))
    }
}

const CAPS: MailCapabilities = MailCapabilities {
    mailboxes: true,
    email_in_several_mailboxes: true,
    sync_scope: SyncScopeKind::Account,
    change_tracking: ChangeTracking::Exact,
    custom_keywords: true,
    stable_mailbox_ids: true,
    server_preview: true,
    server_search: false,
    list_by_date: false,
    list_ids: false,
    server_threads: true,
};

// Only the automatic replies are exercised; the queue's bounds ask for the
// rest of the Mail group.
impl MailBackend for Server {
    fn capabilities(&self) -> &MailCapabilities {
        &CAPS
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn list_emails(
        &mut self,
        _mailbox: &RemoteMailboxId,
        _page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn get_emails(&mut self, _ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        Err(MailError::Unsupported("test"))
    }
}

impl MailChanges for Server {
    async fn change_email(
        &mut self,
        _email: &RemoteEmailId,
        _change: &EmailChange,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("test"))
    }
}

impl MailSubmission for Server {
    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        Ok(Vec::new())
    }

    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn save_draft(
        &mut self,
        _message: &OutgoingMessage,
        _folders: &Folders,
        _earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn send(
        &mut self,
        _message: &OutgoingMessage,
        _folders: &Folders,
        _earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn discard_draft(
        &mut self,
        _message_id: &str,
        _earlier: Earlier<'_>,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("test"))
    }
}

struct Env {
    store: SqliteStore,
    clock: TestClock,
    account: AccountId,
}

fn env() -> Env {
    let store = SqliteStore::open_in_memory().unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "alice".into(),
            session_url: "https://mail.example.test/jmap/session".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    Env {
        store,
        clock: TestClock(Cell::new(1_000_000)),
        account,
    }
}

fn test_rule() -> Rule {
    Rule {
        name: "Test".into(),
        enabled: true,
        conditions: vec![Condition::Contains {
            field: Field::Subject,
            text: "[rule-test]".into(),
        }],
        mark_read: true,
        flag: false,
        disposition: Disposition::MoveTo("Test".into()),
        stop: false,
    }
}

fn rules_of(list: Vec<Rule>) -> RuleSet {
    RuleSet {
        rules: list,
        ..RuleSet::default()
    }
}

const FOREIGN: &str = "require [\"fileinto\"];\r\nfileinto \"Other\";\r\n";

impl Env {
    fn sync(&self, server: &mut Server) {
        now(queue::sync_rules(
            server,
            &self.store,
            &self.clock,
            self.account,
        ))
        .unwrap();
    }

    fn save(&self, rules: RuleSet, replace: bool) -> Result<(), QueueError> {
        queue::save_rules(&self.store, &self.clock, self.account, rules, replace)
    }

    fn run(&self, server: &mut Server) -> queue::RunReport {
        now(queue::run_due(
            server,
            &self.store,
            &self.clock,
            self.account,
        ))
        .unwrap()
    }

    fn view(&self) -> queue::RulesView {
        queue::rules(&self.store, self.account).unwrap()
    }
}

#[test]
fn nothing_is_offered_before_the_first_sync() {
    let env = env();
    assert!(!env.view().supported);
    assert!(matches!(
        env.save(rules_of(vec![test_rule()]), false),
        Err(QueueError::Invalid(why)) if why.contains("does not offer")
    ));
}

#[test]
fn a_server_without_the_capability_hides_the_feature() {
    let env = env();
    let mut server = Server::new();
    server.supported = false;
    env.sync(&mut server);
    assert!(!env.view().supported);
    assert!(env.save(rules_of(vec![test_rule()]), false).is_err());
}

#[test]
fn a_new_account_has_no_rules() {
    let env = env();
    env.sync(&mut Server::new());
    let view = env.view();
    assert!(view.supported);
    assert_eq!(view.rules, RuleSet::default());
    assert_eq!(view.foreign, None);
}

#[test]
fn a_save_is_local_first_then_written_and_activated() {
    let env = env();
    let mut server = Server::new().with_script("vacation", false, FOREIGN);
    env.sync(&mut server);
    let rules = rules_of(vec![test_rule()]);
    env.save(rules.clone(), false).unwrap();
    let view = env.view();
    assert!(view.pending);
    assert_eq!(view.rules, rules);
    assert!(
        server.stores.is_empty(),
        "nothing is sent before the queue runs"
    );

    assert_eq!(env.run(&mut server).done, 1);
    let ours = server.named("nomailer-rules");
    assert!(ours.2, "our script is active");
    assert_eq!(ours.3, rules::generate(&rules, &server.extensions).unwrap());
    assert_eq!(server.stores, [None]);
    assert!(!env.view().pending);
    // The unrelated script is untouched.
    assert_eq!(server.named("vacation").3, FOREIGN);
}

#[test]
fn rules_are_read_back_from_the_server() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    let rules = rules_of(vec![test_rule()]);
    env.save(rules.clone(), false).unwrap();
    env.run(&mut server);
    // A second device sees the same rules.
    let other = self::env();
    other.sync(&mut server);
    assert_eq!(other.view().rules, rules);
    assert_eq!(other.view().foreign, None);
}

#[test]
fn the_second_save_updates_the_same_script() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(rules_of(vec![test_rule()]), false).unwrap();
    env.run(&mut server);
    let mut changed = test_rule();
    changed.flag = true;
    env.save(rules_of(vec![changed.clone()]), false).unwrap();
    env.run(&mut server);
    assert_eq!(server.scripts.len(), 1);
    assert_eq!(server.stores, [None, Some("s1".into())]);
    env.sync(&mut server);
    assert_eq!(env.view().rules, rules_of(vec![changed]));
}

#[test]
fn the_last_save_wins() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(rules_of(vec![test_rule()]), false).unwrap();
    let mut second = test_rule();
    second.name = "Second".into();
    env.save(rules_of(vec![second.clone()]), false).unwrap();
    assert_eq!(env.run(&mut server).done, 1);
    assert_eq!(server.stores.len(), 1);
    assert!(server.named("nomailer-rules").3.contains("# rule: Second"));
}

#[test]
fn a_foreign_active_script_is_shown_and_not_replaced_silently() {
    let env = env();
    let mut server = Server::new().with_script("mine-by-hand", true, FOREIGN);
    env.sync(&mut server);
    let view = env.view();
    assert_eq!(view.foreign, Some(("mine-by-hand".into(), FOREIGN.into())));
    assert!(view.rules.rules.is_empty());
    assert!(matches!(
        env.save(rules_of(vec![test_rule()]), false),
        Err(QueueError::Invalid(why)) if why.contains("replace")
    ));
    assert!(server.stores.is_empty());

    // Agreed: ours is written and activated; the other is deactivated, kept.
    env.save(rules_of(vec![test_rule()]), true).unwrap();
    assert_eq!(env.run(&mut server).done, 1);
    assert!(server.named("nomailer-rules").2);
    let old = server.named("mine-by-hand");
    assert!(!old.2);
    assert_eq!(old.3, FOREIGN);
}

#[test]
fn a_script_that_appeared_after_the_dialog_was_filled_is_not_overwritten() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(rules_of(vec![test_rule()]), false).unwrap();
    // Another program activates its script before the queue runs.
    server = server.with_script("other", true, FOREIGN);
    let report = env.run(&mut server);
    assert_eq!(report.failed, 1);
    assert!(server.stores.is_empty());
    assert!(!server.scripts.iter().any(|s| s.1 == "nomailer-rules"));
    let view = env.view();
    assert!(view.error.unwrap().contains("Another Sieve script"));
    assert_eq!(view.foreign.unwrap().0, "other");
    assert!(view.rules.rules.is_empty(), "the server's state is shown");
    queue::dismiss_rules_failure(&env.store, env.account).unwrap();
    assert_eq!(env.view().error, None);
}

#[test]
fn a_script_edited_by_hand_is_foreign() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(rules_of(vec![test_rule()]), false).unwrap();
    env.run(&mut server);
    let edited = server
        .named("nomailer-rules")
        .3
        .replace("fileinto", "discard #");
    server.scripts[0].3 = edited;
    env.sync(&mut server);
    let view = env.view();
    assert_eq!(
        view.foreign.as_ref().map(|f| f.0.as_str()),
        Some("nomailer-rules")
    );
    assert!(env.save(rules_of(vec![test_rule()]), false).is_err());
}

#[test]
fn a_missing_extension_is_refused_before_queueing() {
    let env = env();
    let mut server = Server::new();
    server.extensions = vec!["fileinto".into()];
    env.sync(&mut server);
    let mut rule = test_rule();
    rule.mark_read = false;
    rule.conditions = vec![Condition::HasAttachment];
    let result = env.save(rules_of(vec![rule]), false);
    assert!(matches!(result, Err(QueueError::Invalid(why)) if why.contains("mime")));
    assert!(!env.view().pending);
}

#[test]
fn an_unusable_rule_is_refused() {
    let env = env();
    env.sync(&mut Server::new());
    let mut rule = test_rule();
    rule.name = "two\nlines".into();
    assert!(env.save(rules_of(vec![rule]), false).is_err());
}

#[test]
fn a_sync_does_not_undo_a_save_that_is_waiting() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    let rules = rules_of(vec![test_rule()]);
    env.save(rules.clone(), false).unwrap();
    env.sync(&mut server);
    assert_eq!(env.view().rules, rules);
    assert!(env.view().pending);
}

#[test]
fn a_refusal_shows_the_reason_and_the_servers_state() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    server
        .answers
        .push_back(Err(MailError::Rejected("invalidScript".into())));
    env.save(rules_of(vec![test_rule()]), false).unwrap();
    assert_eq!(env.run(&mut server).failed, 1);
    let view = env.view();
    assert!(!view.pending);
    assert_eq!(
        view.error.as_deref(),
        Some("The server did not accept the rules.")
    );
    assert!(view.rules.rules.is_empty());
}

#[test]
fn network_trouble_retries_and_a_bad_password_waits() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(rules_of(vec![test_rule()]), false).unwrap();
    server
        .answers
        .push_back(Err(MailError::Network("down".into())));
    assert_eq!(env.run(&mut server).done, 0);
    assert!(env.view().pending);
    assert_eq!(env.view().error, None);
    now(env.clock.sleep(Duration::from_secs(600)));
    server.answers.push_back(Err(MailError::Authentication));
    env.run(&mut server);
    assert!(
        env.view().pending,
        "a refused password keeps the change waiting"
    );
    now(env.clock.sleep(Duration::from_secs(600)));
    assert_eq!(env.run(&mut server).done, 1);
    assert!(server.named("nomailer-rules").2);
}

#[test]
fn a_lost_answer_to_saving_rules_leaves_one_script() {
    // The first save creates the script on the server and the answer is
    // lost; the retry must replace that script, not add a second one.
    for lost in [1, 2] {
        let env = env();
        let mut server = Server::new();
        env.sync(&mut server);
        let rules = rules_of(vec![test_rule()]);
        env.save(rules.clone(), false).unwrap();
        server.lose_answers = lost;
        for _ in 0..lost {
            assert_eq!(env.run(&mut server).done, 0, "lost: {lost}");
            assert!(env.view().pending, "lost: {lost}");
            assert_eq!(env.view().rules, rules, "lost: {lost}");
            now(env.clock.sleep(Duration::from_secs(600)));
        }
        assert_eq!(env.run(&mut server).done, 1, "lost: {lost}");
        let ours: Vec<_> = server
            .scripts
            .iter()
            .filter(|s| s.1 == "nomailer-rules")
            .collect();
        assert_eq!(ours.len(), 1, "lost: {lost}: {:?}", server.stores);
        assert!(ours[0].2, "lost: {lost}");
        let view = env.view();
        assert!(!view.pending && view.error.is_none(), "lost: {lost}");
        assert_eq!(view.rules, rules, "lost: {lost}");
    }
}

#[test]
fn an_intact_script_that_was_deactivated_is_activated_again() {
    // The reference server deactivates our script when automatic replies
    // are switched on, and does not restore it when they are switched off.
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    let rules = rules_of(vec![test_rule()]);
    env.save(rules.clone(), false).unwrap();
    env.run(&mut server);
    server.scripts[0].2 = false;
    server = server.with_script("vacation", true, FOREIGN);
    env.sync(&mut server);
    assert_eq!(env.view().foreign.unwrap().0, "vacation");
    assert!(
        !env.view().pending,
        "another script is active: nothing to repair"
    );

    server.scripts[1].2 = false;
    env.sync(&mut server);
    let view = env.view();
    assert!(view.pending, "reactivation is queued");
    assert_eq!(view.rules, rules);
    assert_eq!(env.run(&mut server).done, 1);
    assert!(server.named("nomailer-rules").2);
    assert!(!server.named("vacation").2);
}

// ---- blocked senders (card p4-19) ----

#[test]
fn blocking_a_sender_writes_the_script_and_keeps_the_rules() {
    let env = env();
    env.store
        .replace_mailboxes(
            env.account,
            &[nomailer_core::backend::mail::RemoteMailbox {
                access: None,
                id: nomailer_core::backend::mail::RemoteMailboxId("mb-junk".into()),
                name: "Junk Email".into(),
                parent: None,
                role: Some(nomailer_core::backend::mail::MailboxRole::Junk),
                can_hold_emails: true,
                total_emails: None,
                unread_emails: None,
            }],
        )
        .unwrap();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(rules_of(vec![test_rule()]), false).unwrap();
    env.run(&mut server);
    housekeeping::block_sender(&env.store, &env.clock, env.account, " Spam@Example.ORG ").unwrap();
    housekeeping::block_sender(&env.store, &env.clock, env.account, "spam@example.org").unwrap();
    assert!(
        housekeeping::block_sender(&env.store, &env.clock, env.account, "not an address").is_err()
    );
    let view = env.view();
    assert_eq!(view.rules.blocked, ["spam@example.org"]);
    assert_eq!(view.rules.junk, "Junk Email");
    assert_eq!(view.rules.rules, [test_rule()]);
    env.run(&mut server);
    let script = server.named("nomailer-rules").3.clone();
    assert!(script.contains("if address :all :is \"from\" [\"spam@example.org\"] {"));
    assert!(script.contains("fileinto \"Junk Email\";"));
    // A save from the Rules dialog keeps the list.
    let kept =
        housekeeping::keeping_blocked(&env.store, env.account, rules_of(Vec::new())).unwrap();
    assert_eq!(kept.blocked, ["spam@example.org"]);
    // A second device reads the list back.
    env.sync(&mut server);
    assert_eq!(env.view().rules.blocked, ["spam@example.org"]);
    housekeeping::unblock_sender(&env.store, &env.clock, env.account, "SPAM@example.org").unwrap();
    env.run(&mut server);
    assert!(env.view().rules.blocked.is_empty());
    assert!(!server.named("nomailer-rules").3.contains("address"));
}

#[test]
fn blocking_waits_for_a_foreign_script_to_be_replaced() {
    let env = env();
    let mut server = Server::new().with_script("other", true, FOREIGN);
    env.sync(&mut server);
    assert!(
        housekeeping::block_sender(&env.store, &env.clock, env.account, "a@example.org").is_err()
    );
}
