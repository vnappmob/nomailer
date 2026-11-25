//! Automatic replies through the core's queue on the SQLite store, with a
//! scripted backend: the dialog's local state, the queued save, refusals
//! and retries.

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
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, WriteCheckpoint,
    WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::model::{AccountId, NewAccount, OperationState};
use nomailer_core::queue::{self, QueueError};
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

/// A server holding one set of automatic reply settings.
struct Server {
    supported: bool,
    held: AutoReplySettings,
    /// Answers for the next saves; a save without one succeeds.
    answers: VecDeque<Result<(), MailError>>,
    saves: usize,
}

impl Server {
    fn new() -> Self {
        Self {
            supported: true,
            held: AutoReplySettings::default(),
            answers: VecDeque::new(),
            saves: 0,
        }
    }
}

impl nomailer_core::backend::sieve::SieveScripts for Server {}

impl AutoReplies for Server {
    fn auto_replies_supported(&self) -> bool {
        self.supported
    }

    async fn get_auto_replies(&mut self) -> Result<AutoReplySettings, MailError> {
        Ok(self.held.clone())
    }

    async fn set_auto_replies(&mut self, settings: &AutoReplySettings) -> Result<(), MailError> {
        self.saves += 1;
        self.answers.pop_front().unwrap_or(Ok(()))?;
        self.held = settings.clone();
        Ok(())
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

fn away() -> AutoReplySettings {
    AutoReplySettings {
        enabled: true,
        from: Some(1_795_219_200_000),
        until: Some(1_796_128_200_000),
        subject: Some("Out of office".into()),
        text: Some("I am away until December.".into()),
        html: None,
    }
}

impl Env {
    fn sync(&self, server: &mut Server) {
        now(queue::sync_auto_replies(server, &self.store, self.account)).unwrap();
    }

    fn save(&self, settings: AutoReplySettings) -> Result<(), QueueError> {
        queue::save_auto_replies(&self.store, &self.clock, self.account, settings)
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

    fn view(&self) -> queue::AutoRepliesView {
        queue::auto_replies(&self.store, self.account).unwrap()
    }
}

#[test]
fn nothing_is_offered_before_the_first_sync() {
    let env = env();
    let view = env.view();
    assert!(!view.supported);
    assert!(matches!(
        env.save(away()),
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
    assert!(env.save(away()).is_err());
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn sync_stores_the_servers_settings() {
    let env = env();
    let mut server = Server::new();
    server.held = away();
    env.sync(&mut server);
    let view = env.view();
    assert!(view.supported);
    assert_eq!(view.settings, away());
    assert!(!view.pending);
    assert_eq!(view.error, None);
}

#[test]
fn a_save_shows_at_once_and_reaches_the_server_through_the_queue() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(away()).unwrap();
    // Invariants 1 and 2: shown from the store, the server not yet touched.
    let view = env.view();
    assert_eq!(view.settings, away());
    assert!(view.pending);
    assert_eq!(server.saves, 0);
    let report = env.run(&mut server);
    assert_eq!(report.done, 1);
    assert_eq!(server.held, away());
    assert!(!env.view().pending);
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn saving_drops_the_html_part_and_tidies_the_text() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(AutoReplySettings {
        enabled: true,
        subject: Some("  Away\r\nBcc: x@example.test ".into()),
        text: Some("  Back soon.\r\n".into()),
        html: Some("<p>old</p>".into()),
        ..AutoReplySettings::default()
    })
    .unwrap();
    env.run(&mut server);
    assert_eq!(
        server.held.subject.as_deref(),
        Some("Away  Bcc: x@example.test")
    );
    assert_eq!(server.held.text.as_deref(), Some("Back soon."));
    assert_eq!(server.held.html, None);
}

#[test]
fn the_last_save_wins() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(away()).unwrap();
    let off = AutoReplySettings {
        enabled: false,
        ..away()
    };
    env.save(off.clone()).unwrap();
    assert_eq!(env.store.operations(env.account).unwrap().len(), 1);
    env.run(&mut server);
    assert_eq!(server.saves, 1);
    assert_eq!(server.held, off);
}

#[test]
fn settings_that_cannot_work_are_refused_before_queueing() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    let no_message = AutoReplySettings {
        text: None,
        ..away()
    };
    assert!(matches!(env.save(no_message), Err(QueueError::Invalid(_))));
    let backwards = AutoReplySettings {
        until: Some(1_795_219_200_000),
        ..away()
    };
    assert!(matches!(env.save(backwards), Err(QueueError::Invalid(_))));
    // Switching off needs no message.
    env.save(AutoReplySettings::default()).unwrap();
}

#[test]
fn a_sync_does_not_undo_a_save_that_is_waiting() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(away()).unwrap();
    env.sync(&mut server);
    assert_eq!(env.view().settings, away());
    env.run(&mut server);
    env.sync(&mut server);
    assert_eq!(env.view().settings, away());
}

#[test]
fn a_temporary_failure_keeps_the_save_and_retries_it() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(away()).unwrap();
    server
        .answers
        .push_back(Err(MailError::Network("down".into())));
    let report = env.run(&mut server);
    assert_eq!(report.deferred, 1);
    let view = env.view();
    assert!(view.pending);
    assert_eq!(view.settings, away());
    assert_eq!(view.error, None);
    env.clock.0.set(env.clock.0.get() + 10_000);
    assert_eq!(env.run(&mut server).done, 1);
    assert_eq!(server.held, away());
}

#[test]
fn a_refused_password_waits_instead_of_failing() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(away()).unwrap();
    server.answers.push_back(Err(MailError::Authentication));
    let report = env.run(&mut server);
    assert_eq!((report.deferred, report.failed), (1, 0));
    assert!(env.view().pending);
    assert_eq!(env.view().settings, away());
}

#[test]
fn a_refusal_shows_the_servers_settings_and_the_reason_until_dismissed() {
    let env = env();
    let mut server = Server::new();
    server.held = AutoReplySettings {
        enabled: false,
        text: Some("Earlier text.".into()),
        ..AutoReplySettings::default()
    };
    env.sync(&mut server);
    env.save(away()).unwrap();
    server
        .answers
        .push_back(Err(MailError::Rejected("invalidProperties".into())));
    let report = env.run(&mut server);
    assert_eq!((report.failed, report.rolled_back), (1, 1));
    let view = env.view();
    assert!(!view.pending);
    assert_eq!(
        view.settings, server.held,
        "the server's settings are shown again"
    );
    assert_eq!(
        view.error.as_deref(),
        Some("The server did not accept these automatic reply settings.")
    );
    let ops = env.store.operations(env.account).unwrap();
    assert_eq!(ops[0].state, OperationState::Failed);
    queue::dismiss_auto_replies_failure(&env.store, env.account).unwrap();
    assert_eq!(env.view().error, None);
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn saving_again_replaces_a_failed_save() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(away()).unwrap();
    server
        .answers
        .push_back(Err(MailError::Rejected("forbidden".into())));
    env.run(&mut server);
    assert!(env.view().error.is_some());
    env.save(away()).unwrap();
    assert_eq!(env.view().error, None);
    assert!(env.view().pending);
    env.run(&mut server);
    assert_eq!(server.held, away());
}

#[test]
fn removing_the_account_removes_its_settings_and_queued_save() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(away()).unwrap();
    env.store.delete_account(env.account).unwrap();
    assert_eq!(env.store.auto_replies(env.account).unwrap(), None);
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn a_queued_save_survives_reopening_the_database() {
    let dir = std::env::temp_dir().join(format!("nomailer-auto-replies-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("db.sqlite3");
    let _ = std::fs::remove_file(&path);
    let env;
    {
        let store = SqliteStore::open(&path).unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "alice".into(),
                session_url: "https://mail.example.test/jmap/session".into(),
                username: "alice@example.test".into(),
            })
            .unwrap();
        let mut server = Server::new();
        now(queue::sync_auto_replies(&mut server, &store, account)).unwrap();
        queue::save_auto_replies(&store, &TestClock(Cell::new(5)), account, away()).unwrap();
        env = account;
    }
    let store = SqliteStore::open(&path).unwrap();
    let view = queue::auto_replies(&store, env).unwrap();
    assert!(view.supported && view.pending);
    assert_eq!(view.settings, away());
    let mut server = Server::new();
    let report = now(queue::run_due(
        &mut server,
        &store,
        &TestClock(Cell::new(10)),
        env,
    ))
    .unwrap();
    assert_eq!(report.done, 1);
    assert_eq!(server.held, away());
    std::fs::remove_dir_all(&dir).unwrap();
}
