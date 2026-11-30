//! Rules as Sieve through the core's queue on the SQLite store, with a
//! scripted backend holding scripts: the dialog's local state, the queued
//! save, editing the active script in place, scripts changed elsewhere
//! (D72), the automatic-reply script, refusals and retries.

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
    MailCapabilities, MailChanges, MailError, MailboxRole, PageRequest, RemoteEmailId,
    RemoteMailbox, RemoteMailboxId, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::sieve::{SieveScriptInfo, SieveScripts};
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, WriteCheckpoint,
    WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::housekeeping;
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::queue::{self, QueueError, SaveOutcome};
use nomailer_core::rules::script::{Row, RulesEdit};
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
    /// Scripts the server manages itself.
    reserved: Vec<String>,
    /// The account's rules run on this computer (card p6-02, D73).
    local: bool,
    /// The answer to reading the scripts, instead of the list.
    refuse_read: Option<MailError>,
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
            reserved: Vec::new(),
            local: false,
            refuse_read: None,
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

    fn named_mut(&mut self, name: &str) -> &mut (String, String, bool, String) {
        self.scripts.iter_mut().find(|s| s.1 == name).unwrap()
    }
}

impl SieveScripts for Server {
    fn sieve_supported(&self) -> bool {
        self.supported
    }

    fn sieve_extensions(&self) -> Vec<String> {
        self.extensions.clone()
    }

    fn sieve_reserved_scripts(&self) -> Vec<String> {
        self.reserved.clone()
    }

    fn rules_run_locally(&self) -> bool {
        self.local
    }

    async fn sieve_scripts(&mut self) -> Result<Vec<SieveScriptInfo>, MailError> {
        if let Some(e) = &self.refuse_read {
            return Err(e.clone());
        }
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
        activate: bool,
    ) -> Result<(), MailError> {
        self.stores.push(existing.map(str::to_owned));
        self.answers.pop_front().unwrap_or(Ok(()))?;
        let id = match existing {
            Some(id) => {
                let s = self.scripts.iter_mut().find(|s| s.0 == id).unwrap();
                s.3 = content.into();
                id.to_owned()
            }
            None => {
                let id = format!("s{}", self.scripts.len() + 1);
                self.scripts
                    .push((id.clone(), name.into(), false, content.into()));
                id
            }
        };
        if activate {
            for s in &mut self.scripts {
                s.2 = s.0 == id;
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

fn folder(id: &str, name: &str, role: Option<MailboxRole>) -> RemoteMailbox {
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

/// An account with the folders the test rules file into, and Junk.
fn env() -> Env {
    let env = bare_env();
    env.store
        .replace_mailboxes(
            env.account,
            &[
                folder("mb-test", "Test", None),
                folder("mb-pilot", "Pilot users", None),
                folder("mb-junk", "Junk Email", Some(MailboxRole::Junk)),
            ],
        )
        .unwrap();
    env
}

fn bare_env() -> Env {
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

/// A script as Roundcube writes it, with one rule nomailer can edit and
/// one it cannot (forwarding).
const ROUNDCUBE: &str = "require [\"copy\",\"fileinto\",\"imap4flags\"];\r\n\
# rule:[Pilot Users Group]\r\n\
if header :contains \"to\" \"pilot@example.test\"\r\n\
{\r\n\
\taddflag \"\\\\Seen\";\r\n\
\tfileinto \"Pilot users\";\r\n\
}\r\n\
# rule:[Forward deliveries]\r\n\
if header :contains \"subject\" \"delivery\"\r\n\
{\r\n\
\tredirect :copy \"duc@example.test\";\r\n\
}\r\n";

const FORWARD: &str = "# rule:[Forward deliveries]\r\n\
if header :contains \"subject\" \"delivery\"\r\n\
{\r\n\
\tredirect :copy \"duc@example.test\";\r\n\
}\r\n";

const VACATION: &str = "require [\"vacation\"];\r\nvacation \"I am away.\";\r\n";

fn keep_all(view: &queue::RulesView) -> Vec<Row> {
    view.rows
        .iter()
        .map(|r| Row::Keep {
            block: r.block,
            enabled: r.enabled,
        })
        .collect()
}

fn with_new(view: &queue::RulesView, rule: Rule) -> RulesEdit {
    let mut rows = keep_all(view);
    rows.push(Row::Rule { block: None, rule });
    RulesEdit {
        rows,
        blocked: None,
    }
}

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

    fn save_on(
        &self,
        view: &queue::RulesView,
        edit: &RulesEdit,
        replace: bool,
    ) -> Result<SaveOutcome, QueueError> {
        queue::save_rules(
            &self.store,
            &self.clock,
            self.account,
            &view.base,
            view.expected.as_deref(),
            edit,
            replace,
        )
    }

    fn save(&self, edit: &RulesEdit) -> Result<SaveOutcome, QueueError> {
        self.save_on(&self.view(), edit, false)
    }

    fn add(&self, rule: Rule) {
        let view = self.view();
        assert_eq!(
            self.save_on(&view, &with_new(&view, rule), false).unwrap(),
            SaveOutcome::Queued
        );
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

fn names(view: &queue::RulesView) -> Vec<String> {
    view.rows.iter().map(|r| r.name.clone()).collect()
}

#[test]
fn nothing_is_offered_before_the_first_sync() {
    let env = env();
    assert!(!env.view().supported);
    assert!(matches!(
        env.save(&RulesEdit::default()),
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
    assert!(env.save(&RulesEdit::default()).is_err());
}

#[test]
fn a_new_account_has_no_rules() {
    let env = env();
    env.sync(&mut Server::new());
    let view = env.view();
    assert!(view.supported);
    assert!(view.rows.is_empty());
    assert_eq!(view.script, None);
    assert_eq!(view.expected, None);
    assert_eq!(view.reserved, None);
}

#[test]
fn a_first_save_creates_nomailer_rules_and_activates_it() {
    let env = env();
    let mut server = Server::new().with_script("old", false, VACATION);
    env.sync(&mut server);
    env.add(test_rule());
    let view = env.view();
    assert!(view.pending);
    assert_eq!(view.rows[0].rule.as_ref(), Some(&test_rule()));
    assert!(
        server.stores.is_empty(),
        "nothing is sent before the queue runs"
    );
    assert_eq!(env.run(&mut server).done, 1);
    let ours = server.named("nomailer-rules");
    assert!(ours.2, "our script is active");
    assert!(
        ours.3
            .contains("# rule:[Test]\r\nif header :contains \"subject\" \"[rule-test]\"\r\n{")
    );
    assert_eq!(server.stores, [None]);
    assert!(!env.view().pending);
    // The unrelated inactive script is untouched.
    assert_eq!(server.named("old").3, VACATION);
    assert!(!server.named("old").2);
    // A second device sees the same rules.
    let other = self::env();
    other.sync(&mut server);
    assert_eq!(other.view().rows[0].rule.as_ref(), Some(&test_rule()));
}

#[test]
fn the_active_webmail_script_is_edited_in_place() {
    let env = env();
    let mut server = Server::new().with_script("roundcube", true, ROUNDCUBE);
    env.sync(&mut server);
    let view = env.view();
    assert_eq!(view.script.as_deref(), Some("roundcube"));
    assert_eq!(names(&view), ["Pilot Users Group", "Forward deliveries"]);
    assert!(view.rows[0].rule.is_some() && !view.rows[0].webmail);
    assert!(view.rows[1].rule.is_none() && view.rows[1].webmail && view.rows[1].can_toggle);
    assert_eq!(
        view.rows[1].reason.as_deref(),
        Some("Forwarding is set up in webmail.")
    );
    let mut pilot = view.rows[0].rule.clone().unwrap();
    pilot.flag = true;
    let mut rows = keep_all(&view);
    rows[0] = Row::Rule {
        block: Some(view.rows[0].block),
        rule: pilot,
    };
    assert_eq!(
        env.save_on(
            &view,
            &RulesEdit {
                rows,
                blocked: None
            },
            false
        )
        .unwrap(),
        SaveOutcome::Queued
    );
    assert_eq!(env.run(&mut server).done, 1);
    assert_eq!(server.scripts.len(), 1, "no script of our own");
    let rc = server.named("roundcube");
    assert!(rc.2, "still active");
    assert!(rc.3.contains("\taddflag \"\\\\Flagged\";"));
    assert!(
        rc.3.ends_with(FORWARD),
        "the read-only rule is kept byte for byte"
    );
    assert_eq!(server.stores, [Some("s1".to_owned())]);
    assert!(!env.view().pending);
}

#[test]
fn a_script_changed_in_webmail_is_not_overwritten() {
    let env = env();
    let mut server = Server::new().with_script("roundcube", true, ROUNDCUBE);
    env.sync(&mut server);
    env.add(test_rule());
    // Webmail changes the forward while the save waits.
    let changed = ROUNDCUBE.replace("duc@", "an@");
    server.named_mut("roundcube").3 = changed.clone();
    assert_eq!(env.run(&mut server).done, 0);
    assert_eq!(server.named("roundcube").3, changed, "nothing was written");
    let view = env.view();
    assert!(!view.pending);
    assert_eq!(view.error, None, "shown as a conflict, not an error");
    assert_eq!(view.base, changed, "the list is the server's");
    let conflict = view.conflict.clone().unwrap();
    assert_eq!(conflict.mine.added, ["Test"]);
    let flagged: Vec<_> = conflict
        .rows
        .iter()
        .filter(|r| r.changed)
        .map(|r| r.name.as_str())
        .collect();
    assert_eq!(flagged, ["Forward deliveries"]);
    assert_eq!(
        conflict
            .rows
            .iter()
            .map(|r| r.name.as_str())
            .collect::<Vec<_>>(),
        ["Pilot Users Group", "Forward deliveries", "Test"]
    );
    // Apply my changes again: the user checks the list and confirms.
    let edit = RulesEdit {
        rows: conflict
            .rows
            .iter()
            .map(|r| Row::Keep {
                block: r.block,
                enabled: r.enabled,
            })
            .collect(),
        blocked: None,
    };
    let applied = queue::save_rules(
        &env.store,
        &env.clock,
        env.account,
        &conflict.base,
        conflict.expected.as_deref(),
        &edit,
        false,
    )
    .unwrap();
    assert_eq!(applied, SaveOutcome::Queued);
    assert_eq!(env.run(&mut server).done, 1);
    let text = &server.named("roundcube").3;
    assert!(text.contains("an@example.test") && text.contains("# rule:[Test]"));
    assert!(env.view().conflict.is_none());
}

#[test]
fn keep_the_webmail_version_drops_my_changes() {
    let env = env();
    let mut server = Server::new().with_script("roundcube", true, ROUNDCUBE);
    env.sync(&mut server);
    env.add(test_rule());
    server.named_mut("roundcube").3 = ROUNDCUBE.replace("pilot@", "team@");
    env.run(&mut server);
    assert!(env.view().conflict.is_some());
    queue::dismiss_rules_failure(&env.store, env.account).unwrap();
    let view = env.view();
    assert!(view.conflict.is_none() && !view.pending);
    assert_eq!(names(&view), ["Pilot Users Group", "Forward deliveries"]);
    assert!(view.base.contains("team@"));
}

#[test]
fn a_dialog_older_than_the_stored_script_is_answered_at_once() {
    let env = env();
    let mut server = Server::new().with_script("roundcube", true, ROUNDCUBE);
    env.sync(&mut server);
    let opened = env.view();
    server.named_mut("roundcube").3 = ROUNDCUBE.replace("duc@", "an@");
    env.sync(&mut server);
    let outcome = env
        .save_on(&opened, &with_new(&opened, test_rule()), false)
        .unwrap();
    let SaveOutcome::Changed(conflict) = outcome else {
        panic!("expected a conflict");
    };
    assert!(conflict.base.contains("an@") && conflict.base.contains("# rule:[Test]"));
    assert!(
        env.store.operations(env.account).unwrap().is_empty(),
        "nothing queued"
    );
}

#[test]
fn a_change_of_the_active_script_elsewhere_is_a_conflict() {
    let env = env();
    let mut server = Server::new()
        .with_script("roundcube", true, ROUNDCUBE)
        .with_script("other", false, VACATION);
    env.sync(&mut server);
    env.add(test_rule());
    // Webmail switches to another filter set.
    server.named_mut("roundcube").2 = false;
    server.named_mut("other").2 = true;
    assert_eq!(env.run(&mut server).done, 0);
    assert_eq!(server.named("roundcube").3, ROUNDCUBE);
    assert!(env.view().conflict.is_some());
}

#[test]
fn saves_made_offline_are_compared_with_what_the_server_held_before_either() {
    let env = env();
    let mut server = Server::new().with_script("roundcube", true, ROUNDCUBE);
    env.sync(&mut server);
    env.add(test_rule());
    let mut second = test_rule();
    second.name = "Second".into();
    env.add(second);
    let ops = env.store.operations(env.account).unwrap();
    assert_eq!(ops.len(), 1, "the last save wins");
    assert_eq!(env.run(&mut server).done, 1);
    let text = &server.named("roundcube").3;
    assert!(text.contains("# rule:[Test]") && text.contains("# rule:[Second]"));
    assert!(text.ends_with("}\r\n") && text.starts_with("require ["));
}

#[test]
fn a_sync_does_not_undo_a_save_that_is_waiting() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.add(test_rule());
    env.sync(&mut server);
    assert_eq!(names(&env.view()), ["Test"]);
}

#[test]
fn a_missing_extension_or_folder_is_refused_before_queueing() {
    let env = env();
    let mut server = Server::new();
    server.extensions = vec!["fileinto".into()];
    env.sync(&mut server);
    let view = env.view();
    assert!(matches!(
        env.save_on(&view, &with_new(&view, test_rule()), false),
        Err(QueueError::Invalid(why)) if why.contains("imap4flags")
    ));
    let mut bad = test_rule();
    bad.name = "Bad\nname".into();
    assert!(env.save_on(&view, &with_new(&view, bad), false).is_err());
    let mut nowhere = test_rule();
    nowhere.mark_read = false;
    nowhere.disposition = Disposition::MoveTo("Missing".into());
    assert!(matches!(
        env.save_on(&view, &with_new(&view, nowhere), false),
        Err(QueueError::Invalid(why)) if why.contains("does not exist")
    ));
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn a_refusal_shows_the_reason_and_the_servers_state() {
    let env = env();
    let mut server = Server::new().with_script("roundcube", true, ROUNDCUBE);
    env.sync(&mut server);
    env.add(test_rule());
    server
        .answers
        .push_back(Err(MailError::Rejected("invalidScript".into())));
    env.run(&mut server);
    let view = env.view();
    assert!(!view.pending);
    assert_eq!(
        view.error.as_deref(),
        Some("The server did not accept the rules.")
    );
    assert!(view.conflict.is_none());
    assert_eq!(view.base, ROUNDCUBE);
}

#[test]
fn network_trouble_retries_and_a_bad_password_waits() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.add(test_rule());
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
    // lost; the retry finds the script already holding the new text and
    // finishes without a second script or a conflict.
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.add(test_rule());
    server.lose_answers = 1;
    assert_eq!(env.run(&mut server).done, 0);
    now(env.clock.sleep(Duration::from_secs(600)));
    env.run(&mut server);
    let ours: Vec<_> = server
        .scripts
        .iter()
        .filter(|s| s.1 == "nomailer-rules")
        .collect();
    assert_eq!(ours.len(), 1, "{:?}", server.stores);
    assert!(ours[0].2);
    let view = env.view();
    assert!(
        !view.pending && view.conflict.is_none() && view.error.is_none(),
        "{view:?}"
    );
    assert_eq!(names(&view), ["Test"]);
}

#[test]
fn the_server_vacation_script_keeps_the_behaviour_of_p2_03() {
    let env = env();
    let mut server = Server::new().with_script("vacation", true, VACATION);
    server.reserved = vec!["vacation".into()];
    env.sync(&mut server);
    let view = env.view();
    assert_eq!(
        view.reserved.as_ref().map(|r| r.0.as_str()),
        Some("vacation")
    );
    assert!(
        view.rows.is_empty(),
        "the automatic reply is not shown as rules"
    );
    // Saving needs the user's agreement to replace it.
    assert!(
        env.save_on(&view, &with_new(&view, test_rule()), false)
            .is_err()
    );
    assert_eq!(
        env.save_on(&view, &with_new(&view, test_rule()), true)
            .unwrap(),
        SaveOutcome::Queued
    );
    env.run(&mut server);
    assert!(server.named("nomailer-rules").2);
    assert!(!server.named("vacation").2, "deactivated, not deleted");
    assert_eq!(server.named("vacation").3, VACATION);

    // Switching the reply on and off again: the server activates its own
    // script, then leaves nothing active; a sync activates ours again.
    server.named_mut("nomailer-rules").2 = false;
    server.named_mut("vacation").2 = true;
    env.sync(&mut server);
    assert_eq!(
        names(&env.view()),
        ["Test"],
        "our rules are shown, inactive"
    );
    assert!(
        !env.view().pending,
        "another script is active: nothing to repair"
    );
    server.named_mut("vacation").2 = false;
    env.sync(&mut server);
    assert!(env.view().pending, "reactivation is queued");
    assert_eq!(env.run(&mut server).done, 1);
    assert!(server.named("nomailer-rules").2);
    assert!(!server.named("vacation").2);
}

#[test]
fn an_earlier_nomailer_script_loads_and_moves_to_the_new_format() {
    let env = env();
    let mut off = test_rule();
    off.name = "Off".into();
    off.enabled = false;
    let set = RuleSet {
        rules: vec![test_rule(), off],
        ..RuleSet::default()
    };
    let old = rules::generate(&set, &Server::new().extensions).unwrap();
    let mut server = Server::new().with_script("nomailer-rules", true, &old);
    env.sync(&mut server);
    let view = env.view();
    assert_eq!(names(&view), ["Test", "Off"]);
    assert!(!view.rows[1].enabled && view.rows[1].rule.is_some());
    assert_eq!(view.expected.as_deref(), Some(old.as_str()));
    assert_eq!(
        env.save_on(
            &view,
            &RulesEdit {
                rows: keep_all(&view),
                blocked: None
            },
            false
        )
        .unwrap(),
        SaveOutcome::Queued
    );
    env.run(&mut server);
    let text = &server.named("nomailer-rules").3;
    assert!(!text.contains("nomailer-rules-json"));
    assert!(text.contains("# rule:[Off]\r\nif false # header"));
}

#[test]
fn a_script_nomailer_cannot_read_is_read_only() {
    let env = env();
    let mut server = Server::new().with_script("hand", true, "if true { stop;");
    env.sync(&mut server);
    let view = env.view();
    assert_eq!(view.unreadable.as_ref().map(|u| u.0.as_str()), Some("hand"));
    assert!(view.rows.is_empty());
    assert!(env.save(&with_new(&view, test_rule())).is_err());
}

// ---- blocked senders (card p4-19) ----

#[test]
fn blocking_a_sender_edits_the_active_script_in_place() {
    let env = env();
    let mut server = Server::new().with_script("roundcube", true, ROUNDCUBE);
    env.sync(&mut server);
    housekeeping::block_sender(&env.store, &env.clock, env.account, " Spam@Example.ORG ").unwrap();
    housekeeping::block_sender(&env.store, &env.clock, env.account, "spam@example.org").unwrap();
    assert!(
        housekeeping::block_sender(&env.store, &env.clock, env.account, "not an address").is_err()
    );
    let view = env.view();
    assert_eq!(view.blocked, ["spam@example.org"]);
    assert_eq!(names(&view), ["Pilot Users Group", "Forward deliveries"]);
    env.run(&mut server);
    let script = server.named("roundcube").3.clone();
    assert!(script.contains("# rule:[Blocked senders]\r\nif address :is \"from\" \"spam@example.org\"\r\n{\r\n\tfileinto \"Junk Email\";\r\n\tstop;\r\n}\r\n# rule:[Pilot Users Group]"));
    assert!(script.ends_with(FORWARD));
    // A second device reads the list back.
    let other = self::env();
    other.sync(&mut server);
    assert_eq!(other.view().blocked, ["spam@example.org"]);
    housekeeping::unblock_sender(&env.store, &env.clock, env.account, "SPAM@example.org").unwrap();
    env.run(&mut server);
    assert!(env.view().blocked.is_empty());
    assert_eq!(server.named("roundcube").3, ROUNDCUBE);
}

#[test]
fn blocking_needs_a_junk_folder() {
    let env = bare_env();
    let mut server = Server::new().with_script("other", true, ROUNDCUBE);
    env.sync(&mut server);
    assert!(
        housekeeping::block_sender(&env.store, &env.clock, env.account, "a@example.org").is_err()
    );
}

/// Two saves made before the first one reaches the server, on an account
/// with no script yet. The second save is made on the stored script, which
/// the first queued as active, so it carries "nothing to activate" and an
/// active script that the server does not have; the run then reports a
/// conflict nobody caused, and would not activate the script anyway.
#[test]
fn qa_two_offline_saves_on_an_account_without_a_script_still_create_and_activate_it() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.add(test_rule());
    let mut second = test_rule();
    second.name = "Second".into();
    env.add(second);
    assert_eq!(env.store.operations(env.account).unwrap().len(), 1);
    let report = env.run(&mut server);
    assert_eq!(report.done, 1, "failed={}", report.failed);
    let ours = server.named("nomailer-rules");
    assert!(ours.2, "the script must be active");
    assert!(ours.3.contains("# rule:[Test]") && ours.3.contains("# rule:[Second]"));
}

// ---- rules that run on this computer (card p6-02, D73) ----------------------

/// A POP3 account's server: no rules of its own, webmail filters readable.
fn pop_server() -> Server {
    let mut server = Server::new().with_script("roundcube", true, ROUNDCUBE);
    server.supported = false;
    server.local = true;
    server
}

#[test]
fn local_rules_are_saved_on_this_computer_and_never_sent() {
    let env = env();
    let mut server = pop_server();
    env.sync(&mut server);
    let view = env.view();
    assert!(view.supported && view.local);
    assert!(
        view.rows.is_empty(),
        "webmail's rules are not the account's"
    );
    assert_eq!(view.script, None);
    // Pilot Users Group files mail away; forwarding with :copy keeps it.
    let filters: Vec<(&str, &str)> = view
        .webmail_filters
        .iter()
        .map(|f| (f.name.as_str(), f.summary.as_str()))
        .collect();
    assert_eq!(
        filters,
        [(
            "Pilot Users Group",
            "To contains \"pilot@example.test\" \u{b7} mark as read, move to Pilot users"
        )]
    );

    env.add(test_rule());
    assert!(env.store.operations(env.account).unwrap().is_empty());
    let view = env.view();
    assert_eq!(names(&view), ["Test"]);
    assert_eq!(view.rows[0].rule.as_ref(), Some(&test_rule()));
    let text = env.store.local_rules(env.account).unwrap().unwrap();
    assert!(text.contains("# rule:[Test]"), "{text}");
    // Nothing went to the server, and its script is unchanged.
    env.run(&mut server);
    assert!(server.stores.is_empty());
    assert_eq!(server.named("roundcube").3, ROUNDCUBE);

    // Editing again keeps one rule; a sync keeps the local rules.
    let view = env.view();
    let mut changed = test_rule();
    changed.flag = true;
    let edit = RulesEdit {
        rows: vec![Row::Rule {
            block: Some(view.rows[0].block),
            rule: changed.clone(),
        }],
        blocked: None,
    };
    assert_eq!(env.save(&edit).unwrap(), SaveOutcome::Queued);
    env.sync(&mut server);
    let view = env.view();
    assert_eq!(view.rows.len(), 1);
    assert_eq!(view.rows[0].rule.as_ref(), Some(&changed));
}

#[test]
fn the_warning_stands_until_read_again_and_goes_when_unreadable() {
    let env = env();
    let mut server = pop_server();
    env.sync(&mut server);
    assert_eq!(env.view().webmail_filters.len(), 1);
    // Not read in this sync: the last answer stands.
    server.refuse_read = Some(MailError::Unsupported("not now"));
    env.sync(&mut server);
    assert_eq!(env.view().webmail_filters.len(), 1);
    // A passing failure keeps it too.
    server.refuse_read = Some(MailError::Network("timed out".into()));
    env.sync(&mut server);
    assert_eq!(env.view().webmail_filters.len(), 1);
    // Unreadable (nothing listening, sign-in refused): no warning, no error.
    server.refuse_read = Some(MailError::Network("refused".into()));
    env.sync(&mut server);
    let view = env.view();
    assert!(view.webmail_filters.is_empty());
    assert!(view.supported && view.error.is_none());
    // No active script: nothing to warn about.
    server.refuse_read = None;
    server.scripts[0].2 = false;
    env.sync(&mut server);
    assert!(env.view().webmail_filters.is_empty());
}

#[test]
fn local_rules_refuse_a_folder_the_account_does_not_have() {
    let env = env();
    let mut server = pop_server();
    env.sync(&mut server);
    let mut rule = test_rule();
    rule.disposition = Disposition::MoveTo("Elsewhere".into());
    assert!(matches!(
        env.save(&with_new(&env.view(), rule)),
        Err(QueueError::Invalid(why)) if why.contains("does not exist")
    ));
    assert_eq!(env.store.local_rules(env.account).unwrap(), None);
}

#[test]
fn blocking_a_sender_on_a_pop_account_edits_the_local_rules() {
    let env = env();
    let mut server = pop_server();
    env.sync(&mut server);
    housekeeping::block_sender(&env.store, &env.clock, env.account, "Spam@Example.test").unwrap();
    assert!(env.store.operations(env.account).unwrap().is_empty());
    assert_eq!(env.view().blocked, ["spam@example.test"]);
    assert!(server.stores.is_empty());
    housekeeping::unblock_sender(&env.store, &env.clock, env.account, "spam@example.test").unwrap();
    assert!(env.view().blocked.is_empty());
}

#[test]
fn switching_to_server_rules_keeps_the_local_ones_unused() {
    let env = env();
    let mut server = pop_server();
    env.sync(&mut server);
    env.add(test_rule());
    let kept = env.store.local_rules(env.account).unwrap();
    // The account now reaches a server that keeps rules (card ux-41).
    let mut imap = Server::new().with_script("roundcube", true, ROUNDCUBE);
    env.sync(&mut imap);
    let view = env.view();
    assert!(!view.local);
    assert_eq!(names(&view), ["Pilot Users Group", "Forward deliveries"]);
    assert_eq!(env.store.local_rules(env.account).unwrap(), kept);
    // And back to POP3: they show again.
    env.sync(&mut server);
    assert_eq!(names(&env.view()), ["Test"]);
}
