//! The core's operation queue running against the SQLite store with a
//! scripted submission backend: persistence across restarts, coalescing,
//! retries and the idempotency rule.

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_core::backend::mail::{
    ChangeTracking, ChangesOutcome, EmailAddress, EmailChange, EmailPage, EmailSummary, Keyword,
    MailBackend, MailCapabilities, MailChanges, MailError, MailboxRole, PageRequest, RemoteEmailId,
    RemoteMailbox, RemoteMailboxId, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::submit::{
    Earlier, Folders, HeldSend, MailSubmission, OutgoingMessage, OutgoingReport, RemoteIdentity,
    RemoteIdentityId, WriteCheckpoint, WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::compose::ReplyMode;
use nomailer_core::model::{AccountId, DraftContent, DraftId, DraftStatus, NewAccount};
use nomailer_core::queue::{self, QueueError};
use nomailer_core::shell::{Clock, Random, Store};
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

impl TestClock {
    fn advance(&self, seconds: i64) {
        self.0.set(self.0.get() + seconds * 1000);
    }
}

struct Counter(Cell<u8>);

impl Random for Counter {
    fn fill_bytes(&self, buf: &mut [u8]) {
        self.0.set(self.0.get() + 1);
        buf.fill(self.0.get());
    }
}

/// An attachment as the backend received it: name, content type, content.
type Attached = (String, String, Vec<u8>);

/// What the backend was asked to do.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Call {
    kind: &'static str,
    subject: Option<String>,
    known: Option<String>,
    since: Option<String>,
}

/// A submission backend that answers from a script. Without a scripted
/// answer, a write succeeds with a new id and checkpoint.
#[derive(Default)]
struct Fake<'a> {
    /// Runs while a save is in flight, before it answers.
    during_save: RefCell<Option<Box<dyn Fn() + 'a>>>,
    answers: RefCell<VecDeque<Result<(), MailError>>>,
    calls: RefCell<Vec<Call>>,
    serial: Cell<u32>,
    sent_already: Cell<bool>,
    /// The attachments of every write, as (name, content type, content).
    attached: RefCell<Vec<Vec<Attached>>>,
    /// The copy `take_sent_copy` hands over, for a backend with no Sent
    /// folder on a server.
    sent_copy: RefCell<Option<Vec<u8>>>,
    /// The HTML and Content-IDs of every write.
    inline: RefCell<Vec<(String, Vec<Option<String>>)>>,
    /// What `delayed_send_limit` answers: the longest hold in seconds.
    hold_limit: Cell<Option<u64>>,
    /// The release time of every held send.
    releases: RefCell<Vec<i64>>,
    /// Every report that reached the server.
    reports: RefCell<Vec<OutgoingReport>>,
    /// A report reached the server, whether or not its answer came back.
    report_sent: Cell<bool>,
}

impl Fake<'_> {
    fn fail_next(&self, e: MailError) {
        self.answers.borrow_mut().push_back(Err(e));
    }

    fn next(&self) -> u32 {
        self.serial.set(self.serial.get() + 1);
        self.serial.get()
    }

    fn record(&self, kind: &'static str, subject: Option<&str>, earlier: Earlier<'_>) {
        self.calls.borrow_mut().push(Call {
            kind,
            subject: subject.map(str::to_owned),
            known: earlier.known.map(|k| k.0.clone()),
            since: earlier.unconfirmed_since.map(|c| c.0.clone()),
        });
    }

    fn note_attachments(&self, message: &OutgoingMessage) {
        self.inline.borrow_mut().push((
            message.html.clone(),
            message
                .attachments
                .iter()
                .map(|a| a.content_id.clone())
                .collect(),
        ));
        self.attached.borrow_mut().push(
            message
                .attachments
                .iter()
                .map(|a| (a.name.clone(), a.content_type.clone(), a.data.clone()))
                .collect(),
        );
    }

    fn answer(&self) -> Result<(), MailError> {
        self.answers.borrow_mut().pop_front().unwrap_or(Ok(()))
    }

    fn kinds(&self) -> Vec<&'static str> {
        self.calls.borrow().iter().map(|c| c.kind).collect()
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
    server_threads: true,
    server_search: false,
    list_by_date: false,
    list_ids: false,
};

/// Only what the queue needs; email changes succeed. See `sync.rs` for
/// changes against a scripted server.
impl MailBackend for &Fake<'_> {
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

impl MailChanges for &Fake<'_> {
    async fn change_email(
        &mut self,
        _email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        if let EmailChange::Keyword { keyword, .. } = change {
            self.calls.borrow_mut().push(Call {
                kind: "keyword",
                subject: Some(keyword.as_str().to_owned()),
                known: None,
                since: None,
            });
        }
        Ok(())
    }
}

impl MailSubmission for &Fake<'_> {
    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        Ok(vec![RemoteIdentity {
            id: RemoteIdentityId("i1".into()),
            name: Some("Alice".into()),
            email: "alice@example.test".into(),
            text_signature: String::new(),
            html_signature: String::new(),
        }])
    }

    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        self.calls.borrow_mut().push(Call {
            kind: "checkpoint",
            subject: None,
            known: None,
            since: None,
        });
        Ok(WriteCheckpoint(format!("c{}", self.next())))
    }

    async fn save_draft(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        assert_eq!(folders.drafts, RemoteMailboxId("mb-drafts".into()));
        self.record("save", Some(&message.subject), earlier);
        self.note_attachments(message);
        if let Some(during) = self.during_save.borrow().as_ref() {
            during();
        }
        self.answer()?;
        let n = self.next();
        Ok(WriteOutcome {
            remote_id: Some(RemoteEmailId(format!("e{n}"))),
            checkpoint: WriteCheckpoint(format!("c{n}")),
            already_sent: false,
        })
    }

    async fn send(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        assert_eq!(folders.sent, Some(RemoteMailboxId("mb-sent".into())));
        assert_eq!(message.identity, Some(RemoteIdentityId("i1".into())));
        self.record("send", Some(&message.subject), earlier);
        self.note_attachments(message);
        if earlier.unconfirmed_since.is_some() && self.sent_already.get() {
            return Ok(WriteOutcome {
                remote_id: None,
                checkpoint: WriteCheckpoint("after".into()),
                already_sent: true,
            });
        }
        match self.answer() {
            // The request reached the server, the response did not come back.
            Err(MailError::Network(detail)) if detail == "lost" => {
                self.sent_already.set(true);
                Err(MailError::Network(detail))
            }
            Err(e) => Err(e),
            Ok(()) => {
                self.sent_already.set(true);
                Ok(WriteOutcome {
                    remote_id: None,
                    checkpoint: WriteCheckpoint("after".into()),
                    already_sent: false,
                })
            }
        }
    }

    fn delayed_send_limit(&self) -> Option<u64> {
        self.hold_limit.get()
    }

    async fn send_held(
        &mut self,
        message: &OutgoingMessage,
        _folders: &Folders,
        earlier: Earlier<'_>,
        release_at: i64,
    ) -> Result<HeldSend, MailError> {
        self.record("send_held", Some(&message.subject), earlier);
        self.releases.borrow_mut().push(release_at);
        if earlier.unconfirmed_since.is_some() && self.sent_already.get() {
            return Ok(HeldSend {
                submission: String::new(),
                checkpoint: WriteCheckpoint("after".into()),
            });
        }
        match self.answer() {
            Err(MailError::Network(detail)) if detail == "lost" => {
                self.sent_already.set(true);
                Err(MailError::Network(detail))
            }
            Err(e) => Err(e),
            Ok(()) => {
                self.sent_already.set(true);
                Ok(HeldSend {
                    submission: "sub-1".into(),
                    checkpoint: WriteCheckpoint("after".into()),
                })
            }
        }
    }

    async fn cancel_held(
        &mut self,
        submission: &str,
        _message_id: &str,
        _folders: &Folders,
    ) -> Result<RemoteEmailId, MailError> {
        self.calls.borrow_mut().push(Call {
            kind: "cancel_held",
            subject: Some(submission.to_owned()),
            known: None,
            since: None,
        });
        self.answer()?;
        Ok(RemoteEmailId("m-cancelled".into()))
    }

    async fn discard_draft(
        &mut self,
        _message_id: &str,
        earlier: Earlier<'_>,
    ) -> Result<(), MailError> {
        self.record("discard", None, earlier);
        self.answer()
    }

    async fn send_report(
        &mut self,
        report: &OutgoingReport,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        assert_eq!(folders.sent, Some(RemoteMailboxId("mb-sent".into())));
        self.record("report", None, earlier);
        if earlier.unconfirmed_since.is_some() && self.report_sent.get() {
            return Ok(WriteOutcome {
                remote_id: None,
                checkpoint: WriteCheckpoint("after".into()),
                already_sent: true,
            });
        }
        match self.answer() {
            Err(MailError::Network(detail)) if detail == "lost" => {
                self.report_sent.set(true);
                self.reports.borrow_mut().push(report.clone());
                Err(MailError::Network(detail))
            }
            Err(e) => Err(e),
            Ok(()) => {
                self.report_sent.set(true);
                self.reports.borrow_mut().push(report.clone());
                Ok(WriteOutcome {
                    remote_id: None,
                    checkpoint: WriteCheckpoint("after".into()),
                    already_sent: false,
                })
            }
        }
    }

    fn take_sent_copy(&mut self, _message_id: &str) -> Option<Vec<u8>> {
        self.sent_copy.borrow_mut().take()
    }
}

struct Env {
    store: SqliteStore,
    clock: TestClock,
    random: Counter,
    account: AccountId,
}

fn mailbox(id: &str, role: MailboxRole) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: id.into(),
        parent: None,
        role: Some(role),
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
    }
}

fn env_with(store: SqliteStore) -> Env {
    let account = match store.accounts().unwrap().first() {
        Some(a) => a.id,
        None => {
            let account = store
                .create_account(&NewAccount {
                    name: "alice".into(),
                    session_url: "https://mail.example.test/jmap/session".into(),
                    username: "alice@example.test".into(),
                })
                .unwrap();
            store
                .replace_mailboxes(
                    account,
                    &[
                        mailbox("mb-inbox", MailboxRole::Inbox),
                        mailbox("mb-drafts", MailboxRole::Drafts),
                        mailbox("mb-sent", MailboxRole::Sent),
                    ],
                )
                .unwrap();
            now(queue::sync_identities(
                &mut &Fake::default(),
                &store,
                account,
            ))
            .unwrap();
            account
        }
    };
    Env {
        store,
        clock: TestClock(Cell::new(1_000_000)),
        random: Counter(Cell::new(0)),
        account,
    }
}

fn env() -> Env {
    env_with(SqliteStore::open_in_memory().unwrap())
}

impl Env {
    fn draft(&self) -> DraftId {
        queue::create_draft(&self.store, &self.random, &self.clock, self.account).unwrap()
    }

    fn content(&self, subject: &str) -> DraftContent {
        DraftContent {
            plain_text: false,
            sensitivity: Default::default(),
            importance: Default::default(),
            on_behalf_of: None,
            identity: Some(self.store.identities(self.account).unwrap()[0].id),
            to: vec![EmailAddress {
                name: None,
                email: "bob@example.org".into(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject.into(),
            body_html: "<p onclick=\"x()\">Hi <img src=\"https://t.example.net/x\"></p>".into(),
            receipts: Default::default(),
        }
    }

    fn run(&self, fake: &Fake<'_>) -> queue::RunReport {
        now(queue::run_due(
            &mut &*fake,
            &self.store,
            &self.clock,
            self.account,
        ))
        .unwrap()
    }
}

struct TempDb(PathBuf);

impl TempDb {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "nomailer-queue-{name}-{}.sqlite3",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        Self(path)
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

#[test]
fn a_draft_and_its_queued_save_survive_a_restart() {
    let db = TempDb::new("restart");
    let draft = {
        let env = env_with(SqliteStore::open(&db.0).unwrap());
        let draft = env.draft();
        queue::save_draft(&env.store, &env.clock, draft, env.content("Kept")).unwrap();
        draft
    };
    let env = env_with(SqliteStore::open(&db.0).unwrap());
    let stored = env.store.draft(draft).unwrap().unwrap();
    assert_eq!(stored.content.subject, "Kept");
    assert_eq!(stored.content.to[0].email, "bob@example.org");
    // The editor's HTML is stored sanitized.
    assert_eq!(stored.content.body_html, "<p>Hi </p>");
    assert_eq!(stored.status, DraftStatus::Editing);
    let fake = Fake::default();
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.kinds(), ["checkpoint", "save"]);
}

#[test]
fn repeated_saves_share_one_operation() {
    let env = env();
    let draft = env.draft();
    for subject in ["a", "b", "c"] {
        queue::save_draft(&env.store, &env.clock, draft, env.content(subject)).unwrap();
    }
    assert_eq!(env.store.operations(env.account).unwrap().len(), 1);
    let fake = Fake::default();
    env.run(&fake);
    let calls = fake.calls.borrow();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[1].subject.as_deref(), Some("c"));
    // Confirmed: the next save replaces the known copy and needs no search.
    let saved = env.store.draft(draft).unwrap().unwrap();
    assert_eq!(saved.remote_id, Some(RemoteEmailId("e2".into())));
    assert_eq!(saved.checkpoint, Some(WriteCheckpoint("c2".into())));
    assert!(!saved.unconfirmed);
    drop(calls);
    queue::save_draft(&env.store, &env.clock, draft, env.content("d")).unwrap();
    env.run(&fake);
    let last = fake.calls.borrow().last().cloned().unwrap();
    assert_eq!(last.kind, "save");
    assert_eq!(last.known.as_deref(), Some("e2"));
    assert_eq!(last.since, None);
}

#[test]
fn sending_drops_waiting_saves_and_freezes_the_draft() {
    let env = env();
    let draft = env.draft();
    queue::save_draft(&env.store, &env.clock, draft, env.content("a")).unwrap();
    queue::send_draft(&env.store, &env.clock, draft, env.content("final")).unwrap();
    let ops = env.store.operations(env.account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(
        queue::save_draft(&env.store, &env.clock, draft, env.content("late")),
        Err(QueueError::NotEditable)
    );
    let outbox = queue::outbox(&env.store, &env.clock, env.account).unwrap();
    assert_eq!(outbox.len(), 1);
    assert!(outbox[0].sending && !outbox[0].failed);
    let fake = Fake::default();
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.kinds(), ["checkpoint", "send"]);
    assert!(env.store.draft(draft).unwrap().is_none());
    assert!(
        queue::outbox(&env.store, &env.clock, env.account)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn a_send_needs_a_recipient_and_an_identity() {
    let env = env();
    let draft = env.draft();
    let mut content = env.content("x");
    content.to.clear();
    assert!(matches!(
        queue::send_draft(&env.store, &env.clock, draft, content),
        Err(QueueError::Invalid(_))
    ));
    let mut content = env.content("x");
    content.identity = None;
    assert!(matches!(
        queue::send_draft(&env.store, &env.clock, draft, content),
        Err(QueueError::Invalid(_))
    ));
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn offline_sends_wait_with_backoff_and_go_out_once() {
    let env = env();
    let draft = env.draft();
    queue::send_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
    let fake = Fake::default();
    // The checkpoint succeeds, the send does not reach the server.
    fake.fail_next(MailError::Network("offline".into()));
    let report = env.run(&fake);
    assert_eq!((report.done, report.deferred), (0, 1));
    let op = &env.store.operations(env.account).unwrap()[0];
    assert_eq!(op.next_attempt_at, 1_000_000 + 5_000);
    assert!(op.last_error.as_deref().unwrap().contains("offline"));
    // Not due yet.
    assert_eq!(env.run(&fake), queue::RunReport::default());
    env.clock.advance(5);
    assert_eq!(env.run(&fake).done, 1);
    let calls = fake.calls.borrow();
    assert_eq!(calls.iter().filter(|c| c.kind == "send").count(), 2);
    // The second attempt looks for what the first may have left.
    assert_eq!(calls.last().unwrap().since.as_deref(), Some("c1"));
}

#[test]
fn a_backend_without_a_sent_folder_gets_the_copy_in_the_local_sent_folder() {
    let env = env();
    let draft = env.draft();
    queue::send_draft(&env.store, &env.clock, draft, env.content("Local copy")).unwrap();
    let fake = Fake::default();
    let raw =
        b"From: alice@example.test\r\nTo: bob@example.org\r\nSubject: Local copy\r\n\r\nHi\r\n"
            .to_vec();
    *fake.sent_copy.borrow_mut() = Some(raw.clone());
    assert_eq!(env.run(&fake).done, 1);

    let sent = env
        .store
        .mailboxes(env.account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Sent))
        .unwrap();
    let listed = env
        .store
        .emails_in_mailbox(sent.id, nomailer_core::model::ListSort::default(), 0, 10)
        .unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].subject.as_deref(), Some("Local copy"));
    assert!(listed[0].keywords.iter().any(|k| k.as_str() == "$seen"));
    assert_eq!(env.store.raw_body(listed[0].id).unwrap(), Some(raw));
    // A backend that files the copy itself leaves the folder alone.
    let other = env.draft();
    queue::send_draft(
        &env.store,
        &env.clock,
        other,
        env.content("Filed by server"),
    )
    .unwrap();
    assert_eq!(env.run(&Fake::default()).done, 1);
    assert_eq!(
        env.store
            .emails_in_mailbox(sent.id, nomailer_core::model::ListSort::default(), 0, 10)
            .unwrap()
            .len(),
        1
    );
}

#[test]
fn a_lost_response_does_not_send_twice_even_after_a_crash() {
    let db = TempDb::new("lost");
    let fake = Fake::default();
    let draft = {
        let env = env_with(SqliteStore::open(&db.0).unwrap());
        let draft = env.draft();
        queue::send_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
        fake.fail_next(MailError::Network("lost".into()));
        assert_eq!(env.run(&fake).deferred, 1);
        // The app stops while the retry is in flight.
        let op = env.store.operations(env.account).unwrap()[0].id;
        assert!(env.store.begin_attempt(op).unwrap());
        draft
    };
    let env = env_with(SqliteStore::open(&db.0).unwrap());
    let fake_ops = env.store.operations(env.account).unwrap();
    assert_eq!(
        fake_ops[0].state,
        nomailer_core::model::OperationState::InFlight
    );
    env.store.reset_in_flight().unwrap();
    env.clock.advance(60);
    assert_eq!(env.run(&fake).done, 1);
    assert!(env.store.draft(draft).unwrap().is_none());
    let calls = fake.calls.borrow();
    let sends: Vec<&Call> = calls.iter().filter(|c| c.kind == "send").collect();
    assert_eq!(sends.len(), 2);
    assert_eq!(sends[1].since.as_deref(), Some("c1"));
}

#[test]
fn refusals_fail_and_wait_for_retry() {
    let env = env();
    let draft = env.draft();
    queue::send_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
    let fake = Fake::default();
    fake.fail_next(MailError::Rejected("forbiddenFrom".into()));
    assert_eq!(env.run(&fake).failed, 1);
    let outbox = queue::outbox(&env.store, &env.clock, env.account).unwrap();
    assert!(outbox[0].failed);
    assert!(
        outbox[0]
            .error
            .as_deref()
            .unwrap()
            .contains("sending from this address")
    );
    env.clock.advance(600);
    assert_eq!(env.run(&fake), queue::RunReport::default());
    queue::retry(&env.store, &env.clock, draft).unwrap();
    assert_eq!(env.run(&fake).done, 1);
}

#[test]
fn an_unconfirmed_send_waits_for_the_user_and_then_starts_afresh() {
    let env = env();
    let draft = env.draft();
    queue::send_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
    let fake = Fake::default();
    fake.fail_next(MailError::Unconfirmed);
    assert_eq!(env.run(&fake).failed, 1);
    let stored = env.store.draft(draft).unwrap().unwrap();
    assert_eq!((stored.checkpoint, stored.unconfirmed), (None, false));
    assert!(
        queue::outbox(&env.store, &env.clock, env.account).unwrap()[0]
            .error
            .as_deref()
            .unwrap()
            .contains("Sent Items")
    );
    queue::retry(&env.store, &env.clock, draft).unwrap();
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.calls.borrow().last().unwrap().since, None);
}

#[test]
fn a_failed_send_can_be_edited_again() {
    let env = env();
    let draft = env.draft();
    // Nothing queued: there is no send to take back.
    assert!(matches!(
        queue::reopen_draft(&env.store, draft),
        Err(QueueError::NotEditable)
    ));
    // A send that is still waiting can be taken back (Outbox: Edit, Cancel sending).
    queue::send_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
    queue::reopen_draft(&env.store, draft).unwrap();
    queue::send_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
    let fake = Fake::default();
    fake.fail_next(MailError::Rejected("tooLarge".into()));
    env.run(&fake);
    queue::reopen_draft(&env.store, draft).unwrap();
    assert_eq!(
        env.store.draft(draft).unwrap().unwrap().status,
        DraftStatus::Editing
    );
    assert!(env.store.operations(env.account).unwrap().is_empty());
    queue::save_draft(&env.store, &env.clock, draft, env.content("y")).unwrap();
}

#[test]
fn discarding_removes_server_copies_only_when_there_may_be_some() {
    let env = env();
    let fake = Fake::default();

    let never_saved = env.draft();
    queue::discard_draft(&env.store, &env.clock, never_saved).unwrap();
    assert!(env.store.draft(never_saved).unwrap().is_none());
    assert!(env.store.operations(env.account).unwrap().is_empty());

    let saved = env.draft();
    queue::save_draft(&env.store, &env.clock, saved, env.content("x")).unwrap();
    env.run(&fake);
    queue::discard_draft(&env.store, &env.clock, saved).unwrap();
    assert_eq!(env.run(&fake).done, 1);
    let last = fake.calls.borrow().last().cloned().unwrap();
    assert_eq!(last.kind, "discard");
    assert_eq!(last.known.as_deref(), Some("e2"));
    assert_eq!(last.since, None);

    // A save whose outcome is unknown: the discard searches from the
    // checkpoint taken before it.
    let unsure = env.draft();
    queue::save_draft(&env.store, &env.clock, unsure, env.content("y")).unwrap();
    fake.fail_next(MailError::Network("lost".into()));
    env.run(&fake);
    queue::discard_draft(&env.store, &env.clock, unsure).unwrap();
    env.run(&fake);
    let last = fake.calls.borrow().last().cloned().unwrap();
    assert_eq!(last.kind, "discard");
    assert_eq!(last.known, None);
    assert_eq!(last.since.as_deref(), Some("c3"));
}

#[test]
fn saves_wait_until_the_drafts_folder_is_known() {
    let env = env();
    env.store.replace_mailboxes(env.account, &[]).unwrap();
    let draft = env.draft();
    queue::save_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
    let fake = Fake::default();
    let report = env.run(&fake);
    assert_eq!((report.deferred, report.failed), (1, 0));
    assert!(fake.calls.borrow().is_empty());
}

#[test]
fn forward_as_attachment_attaches_the_original_unquoted() {
    let env = env();
    // The user's own sent copy keeps its Bcc; the attached original must not
    // show those recipients to the new ones.
    let raw = b"From: Carol <carol@example.org>\r\nTo: alice@example.test\r\n\
        BCC: hidden@example.test,\r\n  other@example.test\r\n\
        Subject: Q3 / plans\r\nMessage-ID: <m3@example.org>\r\nContent-Type: text/plain\r\n\r\n\
        Bcc: in the body stays\r\n";
    let expected = b"From: Carol <carol@example.org>\r\nTo: alice@example.test\r\n\
        Subject: Q3 / plans\r\nMessage-ID: <m3@example.org>\r\nContent-Type: text/plain\r\n\r\n\
        Bcc: in the body stays\r\n";
    let summary = EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId("orig".into()),
        mailboxes: vec![RemoteMailboxId("mb-inbox".into())],
        message_id: Some("m3@example.org".into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Q3 / plans".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(1),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    env.store.upsert_emails(env.account, &[summary]).unwrap();
    let inbox = env.store.mailboxes(env.account).unwrap()[0].id;
    let original = env
        .store
        .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 1)
        .unwrap()[0]
        .id;
    let draft = queue::create_reply(
        &env.store,
        &env.random,
        &env.clock,
        original,
        raw,
        ReplyMode::ForwardAttachment,
    )
    .unwrap();
    let stored = env.store.draft(draft).unwrap().unwrap();
    assert_eq!(stored.content.subject, "Fwd: Q3 / plans");
    assert!(stored.content.to.is_empty());
    assert!(
        stored.quote.is_none(),
        "the original is attached, not quoted"
    );
    let attachments = env.store.draft_attachments(draft).unwrap();
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].content_type, "message/rfc822");
    assert!(attachments[0].name.ends_with(".eml"));
    assert!(!attachments[0].name.contains('/'));
    let data = env
        .store
        .draft_attachment_data(attachments[0].id)
        .unwrap()
        .unwrap();
    assert_eq!(data, expected.to_vec());
}

#[test]
fn a_reply_threads_and_is_matched_to_its_draft_folder_copy() {
    let env = env();
    let raw = b"From: Carol <carol@example.org>\r\nTo: alice@example.test\r\n\
        Subject: Plans\r\nMessage-ID: <m2@example.org>\r\nContent-Type: text/plain\r\n\r\nHi\r\n";
    let summary = EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId("orig".into()),
        mailboxes: vec![RemoteMailboxId("mb-inbox".into())],
        message_id: Some("m2@example.org".into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Plans".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(1),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    env.store.upsert_emails(env.account, &[summary]).unwrap();
    let inbox = env.store.mailboxes(env.account).unwrap()[0].id;
    let original = env
        .store
        .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 1)
        .unwrap()[0]
        .id;
    let reply = queue::create_reply(
        &env.store,
        &env.random,
        &env.clock,
        original,
        raw,
        ReplyMode::Reply,
    )
    .unwrap();
    let stored = env.store.draft(reply).unwrap().unwrap();
    assert_eq!(stored.content.subject, "Re: Plans");
    assert_eq!(stored.in_reply_to, ["m2@example.org"]);
    assert!(stored.content.identity.is_some());
    assert!(stored.message_id.ends_with("@example.test"));
    // The original is in the body, Outlook's way (card ux-91, D89).
    assert!(stored.quote.is_none());
    assert!(
        stored
            .content
            .body_html
            .starts_with("<hr><p><strong>From:</strong> Carol &lt;carol@example.org&gt;<br>"),
        "{}",
        stored.content.body_html
    );
    assert!(stored.content.body_html.ends_with("<p>Hi</p>"));

    // The server's copy of the draft, once synced, leads back to it.
    let copy = EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId("copy".into()),
        mailboxes: vec![RemoteMailboxId("mb-drafts".into())],
        message_id: Some(stored.message_id.clone()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Re: Plans".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(2),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    env.store.upsert_emails(env.account, &[copy]).unwrap();
    let drafts = env.store.mailboxes(env.account).unwrap()[1].id;
    let listed = env
        .store
        .emails_in_mailbox(drafts, nomailer_core::model::ListSort::default(), 0, 1)
        .unwrap()[0]
        .id;
    assert_eq!(env.store.draft_for_email(listed).unwrap(), Some(reply));
    assert_eq!(env.store.draft_for_email(original).unwrap(), None);

    // Once sent, the original is marked as answered (card p4-19), and the
    // change is queued for the server.
    let answered = |id| {
        env.store
            .email(id)
            .unwrap()
            .unwrap()
            .keywords
            .contains(&Keyword::new(Keyword::ANSWERED))
    };
    assert!(!answered(original));
    let content = env.store.draft(reply).unwrap().unwrap().content;
    queue::send_draft(&env.store, &env.clock, reply, content).unwrap();
    let fake = Fake::default();
    env.run(&fake);
    assert!(env.store.draft(reply).unwrap().is_none());
    assert!(answered(original));
    let queued = env.store.operations(env.account).unwrap();
    assert!(queued.iter().any(|o| matches!(
        &o.kind,
        nomailer_core::model::OperationKind::ChangeEmail { email, .. } if email.0 == "orig"
    )));
}

#[test]
fn a_draft_discarded_during_its_first_save_leaves_nothing_behind() {
    let env = env();
    for lost in [false, true] {
        let draft = env.draft();
        queue::save_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
        let fake = Fake::default();
        if lost {
            fake.fail_next(MailError::Network("lost".into()));
        }
        *fake.during_save.borrow_mut() = Some(Box::new(|| {
            queue::discard_draft(&env.store, &env.clock, draft).unwrap();
        }));
        env.run(&fake);
        *fake.during_save.borrow_mut() = None;
        assert!(env.store.draft(draft).unwrap().is_none());
        // The copy the save made (or may have made) is removed next.
        assert_eq!(env.run(&fake).done, 1, "lost: {lost}");
        let last = fake.calls.borrow().last().cloned().unwrap();
        assert_eq!(last.kind, "discard");
        if lost {
            assert_eq!((last.known, last.since.is_some()), (None, true));
        } else {
            assert_eq!((last.known.is_some(), last.since), (true, None));
        }
        assert!(env.store.operations(env.account).unwrap().is_empty());
    }
}

#[test]
fn a_jpeg_xl_picture_named_jpg_is_attached_as_a_jpeg() {
    let env = env();
    let draft = env.draft();
    let picture = include_bytes!("../../core/tests/pictures/colours.jxl");
    let kept = queue::add_attachment(&env.store, &env.clock, draft, "a.jxl", picture).unwrap();
    let made = queue::add_attachment(&env.store, &env.clock, draft, "b.png", picture).unwrap();
    let listed = queue::attachments(&env.store, draft).unwrap();
    assert_eq!(
        listed.iter().map(|a| a.id).collect::<Vec<_>>(),
        [kept, made]
    );
    assert_eq!(listed[0].size, picture.len());
    assert_eq!(
        (listed[1].name.as_str(), listed[1].content_type.as_str()),
        ("b.jpg", "image/jpeg")
    );
    assert_ne!(listed[1].size, picture.len());
}

#[test]
fn attachments_queue_a_save_and_go_with_the_save_and_the_send() {
    let env = env();
    let draft = env.draft();
    queue::save_draft(&env.store, &env.clock, draft, env.content("With file")).unwrap();
    let first =
        queue::add_attachment(&env.store, &env.clock, draft, "../Report.pdf", b"%PDF-1").unwrap();
    queue::add_attachment(&env.store, &env.clock, draft, "notes.txt", b"hello").unwrap();
    // The two additions and the content save share one queued save.
    assert_eq!(env.store.operations(env.account).unwrap().len(), 1);
    let listed = queue::attachments(&env.store, draft).unwrap();
    assert_eq!(listed.len(), 2);
    assert_eq!(listed[0].name, "Report.pdf");
    assert_eq!(listed[0].content_type, "application/pdf");
    assert_eq!(listed[0].size, 6);

    let fake = Fake::default();
    env.run(&fake);
    let attached = fake.attached.borrow().clone();
    assert_eq!(attached.len(), 1);
    assert_eq!(
        attached[0][0],
        (
            "Report.pdf".into(),
            "application/pdf".into(),
            b"%PDF-1".to_vec()
        )
    );
    assert_eq!(attached[0][1].0, "notes.txt");

    // Removing one queues a new save without it; the send carries the rest.
    queue::remove_attachment(&env.store, &env.clock, draft, first).unwrap();
    queue::send_draft(&env.store, &env.clock, draft, env.content("With file")).unwrap();
    env.run(&fake);
    let attached = fake.attached.borrow().clone();
    assert_eq!(fake.kinds().last(), Some(&"send"));
    assert_eq!(attached.last().unwrap().len(), 1);
    assert_eq!(attached.last().unwrap()[0].0, "notes.txt");
    // A sent draft takes its attachments with it.
    assert!(env.store.draft(draft).unwrap().is_none());
    assert!(env.store.draft_attachments(draft).unwrap().is_empty());
}

#[test]
fn the_servers_attachment_limit_replaces_the_default() {
    let env = env();
    let draft = env.draft();
    // A server that accepts 10 kB: the first file fits, the second does not,
    // and the message names the file, the limit and what the draft would hold.
    queue::add_attachment_within(&env.store, &env.clock, draft, "a.bin", &[1; 6_000], 10_000)
        .unwrap();
    let err =
        queue::add_attachment_within(&env.store, &env.clock, draft, "b.bin", &[1; 6_000], 10_000)
            .unwrap_err();
    match err {
        QueueError::Invalid(text) => {
            assert!(text.starts_with("b.bin is too large"), "{text}");
            assert!(text.contains("10 KB") && text.contains("12 KB"), "{text}");
        }
        other => panic!("{other:?}"),
    }
    // A larger limit takes what the default would not.
    let big = vec![0_u8; queue::MAX_ATTACHMENT_BYTES];
    queue::add_attachment_within(
        &env.store,
        &env.clock,
        draft,
        "big.bin",
        &big,
        queue::MAX_ATTACHMENT_BYTES * 2,
    )
    .unwrap();
}

#[test]
fn sizes_are_told_in_decimal_units() {
    assert_eq!(queue::size_text(999), "1 KB");
    assert_eq!(queue::size_text(37_250_000), "37 MB");
    assert_eq!(queue::size_text(26_214_400), "26 MB");
}

#[test]
fn attachments_are_limited_and_only_editable_drafts_take_them() {
    let env = env();
    let draft = env.draft();
    assert!(matches!(
        queue::add_attachment(&env.store, &env.clock, draft, "empty.txt", b""),
        Err(QueueError::Invalid(_))
    ));
    let big = vec![0_u8; queue::MAX_ATTACHMENT_BYTES];
    queue::add_attachment(&env.store, &env.clock, draft, "big.bin", &big).unwrap();
    assert!(matches!(
        queue::add_attachment(&env.store, &env.clock, draft, "one-more.bin", b"x"),
        Err(QueueError::Invalid(_))
    ));
    queue::send_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
    assert_eq!(
        queue::add_attachment(&env.store, &env.clock, draft, "late.txt", b"x"),
        Err(QueueError::NotEditable)
    );
    assert_eq!(
        queue::add_attachment(&env.store, &env.clock, DraftId(999), "x.txt", b"x"),
        Err(QueueError::NotFound)
    );
}

#[test]
fn discarding_a_draft_deletes_its_attachments() {
    let env = env();
    let draft = env.draft();
    queue::add_attachment(&env.store, &env.clock, draft, "a.txt", b"a").unwrap();
    queue::discard_draft(&env.store, &env.clock, draft).unwrap();
    assert!(env.store.draft_attachments(draft).unwrap().is_empty());
}

impl nomailer_core::backend::sieve::SieveScripts for &Fake<'_> {}

impl AutoReplies for &Fake<'_> {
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

#[test]
fn a_new_password_retries_sends_refused_for_the_credentials_only() {
    use nomailer_core::backend::mail::ErrorKind;
    let env = env();
    let (refused, rejected) = (env.draft(), env.draft());
    queue::send_draft(&env.store, &env.clock, refused, env.content("a")).unwrap();
    queue::send_draft(&env.store, &env.clock, rejected, env.content("b")).unwrap();
    let fake = Fake::default();
    fake.fail_next(MailError::Authentication);
    fake.fail_next(MailError::Rejected("forbiddenFrom".into()));
    assert_eq!(env.run(&fake).failed, 2);
    let kinds: Vec<_> = queue::outbox(&env.store, &env.clock, env.account)
        .unwrap()
        .into_iter()
        .map(|o| (o.draft, o.error_kind))
        .collect();
    assert!(kinds.contains(&(refused, Some(ErrorKind::Auth))));
    assert!(kinds.contains(&(rejected, Some(ErrorKind::Server))));

    assert_eq!(
        queue::retry_after_sign_in(&env.store, &env.clock, env.account).unwrap(),
        1
    );
    assert_eq!(env.run(&fake).done, 1);
    let left = queue::outbox(&env.store, &env.clock, env.account).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].draft, rejected);
    assert!(left[0].failed);
}

/// A one-pixel PNG as the composer holds it (card p2-sig-01).
const PIXEL: &str = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNk+M9QDwADhgGAWjR9awAAAABJRU5ErkJggg==";

#[test]
fn signature_pictures_go_out_as_inline_parts_after_the_files() {
    let env = env();
    let draft = env.draft();
    let mut content = env.content("Logo");
    content.body_html = format!("<p>Hi</p><p><img src=\"{PIXEL}\" alt=\"Logo\"></p>");
    queue::add_attachment(&env.store, &env.clock, draft, "notes.txt", b"hello").unwrap();
    queue::send_draft(&env.store, &env.clock, draft, content).unwrap();
    // The stored draft keeps the picture as the editor had it.
    let stored = env.store.draft(draft).unwrap().unwrap();
    assert!(stored.content.body_html.contains(PIXEL));
    let fake = Fake::default();
    env.run(&fake);
    let (html, ids) = fake.inline.borrow().last().unwrap().clone();
    let message_id = &stored.message_id;
    let cid = format!("image1.{message_id}");
    assert!(html.contains(&format!("src=\"cid:{cid}\"")), "{html}");
    assert!(!html.contains("data:"), "{html}");
    assert_eq!(ids, vec![None, Some(cid)]);
    let attached = fake.attached.borrow().last().unwrap().clone();
    assert_eq!(attached[1].0, "image1.png");
    assert_eq!(attached[1].1, "image/png");
    assert_eq!(&attached[1].2[..4], b"\x89PNG");
}

// ---- moving a draft to another account (card ux-10) ----------------------

impl Env {
    /// A second account with the same folders and identity, as a server
    /// would report them.
    fn second_account(&self) -> AccountId {
        let account = self
            .store
            .create_account(&NewAccount {
                name: "work".into(),
                session_url: "https://work.example.test/jmap/session".into(),
                username: "alice@work.example.test".into(),
            })
            .unwrap();
        self.store
            .replace_mailboxes(
                account,
                &[
                    mailbox("mb-inbox", MailboxRole::Inbox),
                    mailbox("mb-drafts", MailboxRole::Drafts),
                    mailbox("mb-sent", MailboxRole::Sent),
                ],
            )
            .unwrap();
        now(queue::sync_identities(
            &mut &Fake::default(),
            &self.store,
            account,
        ))
        .unwrap();
        account
    }

    fn content_for(&self, account: AccountId, subject: &str) -> DraftContent {
        DraftContent {
            identity: Some(self.store.identities(account).unwrap()[0].id),
            ..self.content(subject)
        }
    }

    fn run_on(&self, fake: &Fake<'_>, account: AccountId) -> queue::RunReport {
        now(queue::run_due(
            &mut &*fake,
            &self.store,
            &self.clock,
            account,
        ))
        .unwrap()
    }

    fn all_drafts(&self, other: AccountId) -> Vec<DraftId> {
        let mut all = self.store.drafts(self.account).unwrap();
        all.extend(self.store.drafts(other).unwrap());
        all.into_iter().map(|d| d.id).collect()
    }
}

#[test]
fn a_moved_draft_is_saved_on_the_new_account_and_removed_from_the_old_one() {
    let env = env();
    let work = env.second_account();
    let home = Fake::default();
    let away = Fake::default();
    let draft = env.draft();
    queue::save_draft(&env.store, &env.clock, draft, env.content("Plans")).unwrap();
    queue::add_attachment(&env.store, &env.clock, draft, "notes.txt", b"hello").unwrap();
    env.run_on(&home, env.account);
    let old = env.store.draft(draft).unwrap().unwrap();

    let moved = queue::move_draft(
        &env.store,
        &env.random,
        &env.clock,
        draft,
        work,
        env.content_for(work, "Plans, moved"),
    )
    .unwrap();
    assert_ne!(moved, draft);
    assert_eq!(env.all_drafts(work), [moved]);
    let new = env.store.draft(moved).unwrap().unwrap();
    assert_eq!(new.account, work);
    assert_ne!(new.message_id, old.message_id);
    // The body is sanitized like any save.
    assert!(!new.content.body_html.contains("onclick"));

    assert_eq!(env.run_on(&away, work).done, 1);
    assert_eq!(away.kinds(), ["checkpoint", "save"]);
    let saved = away.calls.borrow()[1].clone();
    assert_eq!(saved.subject.as_deref(), Some("Plans, moved"));
    assert_eq!((saved.known, saved.since), (None, None));
    // The attachment goes to the new account's server with the save.
    assert_eq!(away.attached.borrow()[0][0].2, b"hello".to_vec());

    assert_eq!(env.run_on(&home, env.account).done, 1);
    let last = home.calls.borrow().last().cloned().unwrap();
    assert_eq!(last.kind, "discard");
    assert_eq!(last.known, old.remote_id.map(|r| r.0));
    assert!(env.store.operations(env.account).unwrap().is_empty());
    assert!(env.store.operations(work).unwrap().is_empty());
}

#[test]
fn a_move_survives_network_loss_on_both_accounts() {
    let env = env();
    let work = env.second_account();
    let home = Fake::default();
    let away = Fake::default();
    let draft = env.draft();
    queue::save_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
    env.run_on(&home, env.account);
    let moved = queue::move_draft(
        &env.store,
        &env.random,
        &env.clock,
        draft,
        work,
        env.content_for(work, "x"),
    )
    .unwrap();

    // Both servers are out of reach: the old copy stays where it is, the
    // new save may or may not have reached the server.
    home.fail_next(MailError::Network("down".into()));
    away.fail_next(MailError::Network("lost".into()));
    assert_eq!(env.run_on(&home, env.account).deferred, 1);
    assert_eq!(env.run_on(&away, work).deferred, 1);
    // One local draft, on the new account, waiting; the discard of the old
    // copy waits too.
    assert_eq!(env.all_drafts(work), [moved]);
    assert_eq!(env.store.operations(env.account).unwrap().len(), 1);
    assert_eq!(env.store.operations(work).unwrap().len(), 1);

    env.clock.advance(5);
    assert_eq!(env.run_on(&away, work).done, 1);
    assert_eq!(env.run_on(&home, env.account).done, 1);
    // The retried save looks for what the lost attempt may have left, so
    // the new account gets one copy.
    let saves: Vec<Call> = away
        .calls
        .borrow()
        .iter()
        .filter(|c| c.kind == "save")
        .cloned()
        .collect();
    assert_eq!(saves.len(), 2);
    assert!(saves[1].since.is_some());
    assert_eq!(home.kinds().last(), Some(&"discard"));
    assert_eq!(env.all_drafts(work), [moved]);
    assert!(env.store.draft(moved).unwrap().unwrap().remote_id.is_some());
    assert!(env.store.operations(env.account).unwrap().is_empty());
    assert!(env.store.operations(work).unwrap().is_empty());
}

#[test]
fn a_draft_moved_during_its_save_leaves_nothing_on_the_old_account() {
    let env = env();
    let work = env.second_account();
    for lost in [false, true] {
        let draft = env.draft();
        queue::save_draft(&env.store, &env.clock, draft, env.content("x")).unwrap();
        let moved = Cell::new(None);
        let home = Fake::default();
        if lost {
            home.fail_next(MailError::Network("lost".into()));
        }
        *home.during_save.borrow_mut() = Some(Box::new(|| {
            moved.set(Some(
                queue::move_draft(
                    &env.store,
                    &env.random,
                    &env.clock,
                    draft,
                    work,
                    env.content_for(work, "x"),
                )
                .unwrap(),
            ));
        }));
        env.run_on(&home, env.account);
        *home.during_save.borrow_mut() = None;
        let moved = moved.take().unwrap();
        assert!(env.store.draft(draft).unwrap().is_none());
        assert_eq!(env.store.draft(moved).unwrap().unwrap().account, work);
        // What the save made, or may have made, on the old account goes.
        assert_eq!(env.run_on(&home, env.account).done, 1, "lost: {lost}");
        let last = home.calls.borrow().last().cloned().unwrap();
        assert_eq!(last.kind, "discard");
        if lost {
            assert_eq!((last.known, last.since.is_some()), (None, true));
        } else {
            assert_eq!((last.known.is_some(), last.since), (true, None));
        }
        assert!(env.store.operations(env.account).unwrap().is_empty());
        queue::discard_draft(&env.store, &env.clock, moved).unwrap();
    }
}

#[test]
fn a_move_needs_an_identity_of_the_new_account_and_an_editable_draft() {
    let env = env();
    let work = env.second_account();
    let draft = env.draft();
    // The identity of the old account is refused.
    assert!(matches!(
        queue::move_draft(
            &env.store,
            &env.random,
            &env.clock,
            draft,
            work,
            env.content("x")
        ),
        Err(QueueError::Invalid(_))
    ));
    // Moving to its own account is a save.
    assert_eq!(
        queue::move_draft(
            &env.store,
            &env.random,
            &env.clock,
            draft,
            env.account,
            env.content("y")
        ),
        Ok(draft)
    );
    assert_eq!(
        env.store.draft(draft).unwrap().unwrap().content.subject,
        "y"
    );
    queue::send_draft(&env.store, &env.clock, draft, env.content("y")).unwrap();
    assert_eq!(
        queue::move_draft(
            &env.store,
            &env.random,
            &env.clock,
            draft,
            work,
            env.content_for(work, "y")
        ),
        Err(QueueError::NotEditable)
    );
    assert_eq!(
        queue::move_draft(
            &env.store,
            &env.random,
            &env.clock,
            DraftId(999),
            work,
            env.content_for(work, "y")
        ),
        Err(QueueError::NotFound)
    );
}

// ---- send later and undo send (card p4-13) --------------------------------------

fn at(env: &Env, seconds_ahead: i64) -> i64 {
    env.clock.now_unix_millis().div_euclid(1000) + seconds_ahead
}

#[test]
fn a_send_later_waits_in_the_local_queue_until_its_time() {
    let env = env();
    let draft = env.draft();
    let release = at(&env, 3600);
    queue::send_draft_at(
        &env.store,
        &env.clock,
        draft,
        env.content("Later"),
        Some(release),
    )
    .unwrap();
    let fake = Fake::default();
    let report = env.run(&fake);
    assert_eq!((report.done, report.deferred), (0, 1));
    assert!(fake.kinds().is_empty(), "nothing reaches the server early");
    let entry = &queue::outbox(&env.store, &env.clock, env.account).unwrap()[0];
    assert_eq!(
        (entry.send_at, entry.held, entry.failed),
        (Some(release), false, false)
    );
    assert_eq!(entry.error, None, "waiting is not an error");
    assert_eq!(entry.attempts, 0);
    // Still early, one second before the time.
    env.clock.advance(3599);
    assert_eq!(env.run(&fake).done, 0);
    assert!(fake.kinds().is_empty());
    // At the time it is sent, once.
    env.clock.advance(2);
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.kinds(), ["checkpoint", "send"]);
    assert!(env.store.draft(draft).unwrap().is_none());
}

#[test]
fn a_send_later_survives_a_restart_and_is_not_sent_early() {
    let db = TempDb::new("later");
    let (draft, release) = {
        let env = env_with(SqliteStore::open(&db.0).unwrap());
        let draft = env.draft();
        let release = at(&env, 600);
        queue::send_draft_at(
            &env.store,
            &env.clock,
            draft,
            env.content("Kept"),
            Some(release),
        )
        .unwrap();
        (draft, release)
    };
    let env = env_with(SqliteStore::open(&db.0).unwrap());
    assert_eq!(
        env.store.draft(draft).unwrap().unwrap().send_at,
        Some(release)
    );
    let fake = Fake::default();
    env.run(&fake);
    assert!(fake.kinds().is_empty());
    // The app was not running at the time: the message goes at the next run.
    env.clock.advance(7200);
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.kinds(), ["checkpoint", "send"]);
}

#[test]
fn undo_send_stays_local_even_when_the_server_could_hold_it() {
    let env = env();
    let draft = env.draft();
    let fake = Fake::default();
    fake.hold_limit.set(Some(86_400));
    queue::send_draft_at(
        &env.store,
        &env.clock,
        draft,
        env.content("Oops"),
        Some(at(&env, 10)),
    )
    .unwrap();
    env.run(&fake);
    assert!(fake.kinds().is_empty());
    assert_eq!(
        queue::unschedule(&env.store, &env.clock, draft).unwrap(),
        queue::Unscheduled::Editable
    );
    let stored = env.store.draft(draft).unwrap().unwrap();
    assert_eq!(
        (stored.status, stored.send_at),
        (DraftStatus::Editing, None)
    );
    env.clock.advance(60);
    env.run(&fake);
    assert!(fake.kinds().is_empty(), "undone: never sent");
}

#[test]
fn a_release_time_that_has_passed_sends_at_once() {
    let env = env();
    let draft = env.draft();
    queue::send_draft_at(
        &env.store,
        &env.clock,
        draft,
        env.content("Now"),
        Some(at(&env, -5)),
    )
    .unwrap();
    assert_eq!(env.store.draft(draft).unwrap().unwrap().send_at, None);
    let fake = Fake::default();
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.kinds(), ["checkpoint", "send"]);
}

#[test]
fn a_server_that_can_hold_takes_a_far_send_at_once_and_it_can_be_cancelled() {
    let env = env();
    let draft = env.draft();
    let fake = Fake::default();
    fake.hold_limit.set(Some(86_400));
    let release = at(&env, 7200);
    queue::send_draft_at(
        &env.store,
        &env.clock,
        draft,
        env.content("Held"),
        Some(release),
    )
    .unwrap();
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.kinds(), ["checkpoint", "send_held"]);
    assert_eq!(*fake.releases.borrow(), [release]);
    // The draft stays for the Scheduled view.
    let entry = &queue::outbox(&env.store, &env.clock, env.account).unwrap()[0];
    assert_eq!(
        (entry.send_at, entry.held, entry.cancelling),
        (Some(release), true, false)
    );
    assert!(env.store.operations(env.account).unwrap().is_empty());
    // A held send is not taken back locally; the server cancels it.
    assert!(matches!(
        queue::reopen_draft(&env.store, draft),
        Err(QueueError::NotEditable)
    ));
    assert_eq!(
        queue::unschedule(&env.store, &env.clock, draft).unwrap(),
        queue::Unscheduled::Queued
    );
    assert!(queue::outbox(&env.store, &env.clock, env.account).unwrap()[0].cancelling);
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.kinds()[2..], ["cancel_held"]);
    assert_eq!(fake.calls.borrow()[2].subject.as_deref(), Some("sub-1"));
    let stored = env.store.draft(draft).unwrap().unwrap();
    assert_eq!(stored.status, DraftStatus::Editing);
    assert_eq!((stored.send_at, stored.held), (None, None));
    assert_eq!(stored.remote_id, Some(RemoteEmailId("m-cancelled".into())));
    // Edited and sent again, now, it replaces that copy.
    queue::send_draft(&env.store, &env.clock, draft, env.content("Held, edited")).unwrap();
    assert_eq!(env.run(&fake).done, 1);
    assert_eq!(fake.kinds()[3..], ["checkpoint", "send"]);
    assert_eq!(fake.calls.borrow()[4].known.as_deref(), Some("m-cancelled"));
}

#[test]
fn a_send_beyond_what_the_server_holds_waits_locally() {
    let env = env();
    let draft = env.draft();
    let fake = Fake::default();
    fake.hold_limit.set(Some(3600));
    queue::send_draft_at(
        &env.store,
        &env.clock,
        draft,
        env.content("Far"),
        Some(at(&env, 7200)),
    )
    .unwrap();
    env.run(&fake);
    assert!(fake.kinds().is_empty());
    let entry = &queue::outbox(&env.store, &env.clock, env.account).unwrap()[0];
    assert!(!entry.held);
}

#[test]
fn a_lost_answer_for_a_held_send_does_not_submit_twice() {
    let env = env();
    let draft = env.draft();
    let fake = Fake::default();
    fake.hold_limit.set(Some(86_400));
    fake.fail_next(MailError::Network("lost".into()));
    let release = at(&env, 7200);
    queue::send_draft_at(
        &env.store,
        &env.clock,
        draft,
        env.content("Held"),
        Some(release),
    )
    .unwrap();
    let report = env.run(&fake);
    assert_eq!((report.done, report.deferred), (0, 1));
    assert!(env.store.draft(draft).unwrap().unwrap().held.is_none());
    // The retry looks for the copy the lost attempt created.
    env.clock.advance(10);
    assert_eq!(env.run(&fake).done, 1);
    let calls = fake.calls.borrow();
    let held: Vec<_> = calls.iter().filter(|c| c.kind == "send_held").collect();
    assert_eq!(held.len(), 2);
    assert!(
        held[1].since.is_some(),
        "the retry checks for an earlier submission"
    );
    assert_eq!(
        *fake.releases.borrow(),
        [release, release],
        "same release time"
    );
    drop(calls);
    assert!(env.store.draft(draft).unwrap().unwrap().held.is_some());
}

#[test]
fn cancelling_a_send_the_server_already_released_removes_the_entry() {
    let env = env();
    let draft = env.draft();
    let fake = Fake::default();
    fake.hold_limit.set(Some(86_400));
    queue::send_draft_at(
        &env.store,
        &env.clock,
        draft,
        env.content("Gone"),
        Some(at(&env, 7200)),
    )
    .unwrap();
    env.run(&fake);
    queue::unschedule(&env.store, &env.clock, draft).unwrap();
    fake.fail_next(MailError::Rejected("cannotUnsend".into()));
    assert_eq!(env.run(&fake).done, 1);
    assert!(env.store.draft(draft).unwrap().is_none(), "it was sent");
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn a_released_held_send_leaves_the_outbox_and_the_store() {
    let env = env();
    let draft = env.draft();
    let fake = Fake::default();
    fake.hold_limit.set(Some(86_400));
    let release = at(&env, 7200);
    queue::send_draft_at(
        &env.store,
        &env.clock,
        draft,
        env.content("Gone"),
        Some(release),
    )
    .unwrap();
    env.run(&fake);
    env.clock.advance(7200 + 30);
    assert_eq!(
        queue::outbox(&env.store, &env.clock, env.account)
            .unwrap()
            .len(),
        1
    );
    env.clock.advance(60);
    assert!(
        queue::outbox(&env.store, &env.clock, env.account)
            .unwrap()
            .is_empty()
    );
    // Any queue run drops it from the store.
    queue::create_draft(&env.store, &env.random, &env.clock, env.account).unwrap();
    env.run(&fake);
    assert!(env.store.draft(draft).unwrap().is_none());
}

// ---- read receipts (card p4-14) ------------------------------------------------

const ASKS_FOR_RECEIPT: &[u8] = b"Return-Path: <carol@example.org>\r\n\
    From: Carol <carol@example.org>\r\nTo: alice@example.test\r\n\
    Subject: Plans\r\nMessage-ID: <m3@example.org>\r\n\
    Disposition-Notification-To: carol@example.org\r\n\
    Content-Type: text/plain\r\n\r\nHi\r\n";

fn receipt_request(env: &Env) -> nomailer_core::model::EmailId {
    stored(env, "asks", ASKS_FOR_RECEIPT)
}

fn stored(env: &Env, id: &str, raw: &[u8]) -> nomailer_core::model::EmailId {
    let summary = EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: vec![RemoteMailboxId("mb-inbox".into())],
        message_id: Some("m3@example.org".into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Plans".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(1),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    env.store.upsert_emails(env.account, &[summary]).unwrap();
    let email = env
        .store
        .email_by_remote(env.account, &RemoteEmailId(id.into()))
        .unwrap()
        .unwrap();
    env.store.set_raw_body(email, raw, 0).unwrap();
    email
}

#[test]
fn a_read_receipt_follows_its_mark_and_is_sent_once_after_a_lost_answer() {
    let env = env();
    let email = receipt_request(&env);
    queue::answer_receipt(&env.store, &env.random, &env.clock, email, true, false).unwrap();
    let mdn_sent = Keyword::new("$mdnsent");
    assert!(
        env.store
            .email(email)
            .unwrap()
            .unwrap()
            .keywords
            .contains(&mdn_sent)
    );
    // Answering again queues nothing more.
    queue::answer_receipt(&env.store, &env.random, &env.clock, email, true, false).unwrap();
    assert_eq!(env.store.operations(env.account).unwrap().len(), 2);

    let fake = Fake::default();
    fake.fail_next(MailError::Network("lost".into()));
    let first = env.run(&fake);
    assert_eq!((first.done, first.deferred), (1, 1));
    assert_eq!(fake.kinds(), ["keyword", "checkpoint", "report"]);
    assert_eq!(fake.calls.borrow()[0].subject.as_deref(), Some("$mdnsent"));
    env.clock.advance(10);
    let second = env.run(&fake);
    assert_eq!(second.done, 1);
    // The retry looked for the copy since the same checkpoint and did not
    // send again.
    let calls = fake.calls.borrow();
    assert_eq!(calls.last().unwrap().kind, "report");
    assert_eq!(calls.last().unwrap().since.as_deref(), Some("c1"));
    drop(calls);
    assert_eq!(fake.reports.borrow().len(), 1);
    assert!(env.store.operations(env.account).unwrap().is_empty());

    let report = fake.reports.borrow()[0].clone();
    assert_eq!(report.identity, Some(RemoteIdentityId("i1".into())));
    assert_eq!(report.from.email, "alice@example.test");
    assert_eq!(report.to[0].email, "carol@example.org");
    let text = String::from_utf8(report.raw).unwrap();
    assert!(text.contains("Original-Message-ID: <m3@example.org>"));
    assert!(text.contains("Final-Recipient: rfc822;alice@example.test"));
    assert!(text.contains("manual-action/MDN-sent-manually"));
}

#[test]
fn declining_a_receipt_only_marks_the_message() {
    let env = env();
    let email = receipt_request(&env);
    queue::answer_receipt(&env.store, &env.random, &env.clock, email, false, false).unwrap();
    let fake = Fake::default();
    env.run(&fake);
    assert_eq!(fake.kinds(), ["keyword"]);
    assert!(fake.reports.borrow().is_empty());
    // A message that asks for nothing cannot be answered with a receipt.
    let raw = String::from_utf8_lossy(ASKS_FOR_RECEIPT)
        .replace("Disposition-Notification-To: carol@example.org\r\n", "");
    let plain = stored(&env, "plain", raw.as_bytes());
    assert!(matches!(
        queue::answer_receipt(&env.store, &env.random, &env.clock, plain, true, false),
        Err(QueueError::Invalid(_))
    ));
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

// ---- follow-up flags (card p4-23) ----------------------------------------------

#[test]
fn a_follow_up_reminder_comes_due_and_is_dismissed_or_snoozed_through_the_queue() {
    use nomailer_core::followup::{self, DateContext, FollowUpTarget};

    let env = env();
    let email = stored(&env, "f1", b"Subject: Plans\r\n\r\nHi\r\n");
    let context = DateContext {
        today: "1970-01-01".into(),
        offset_minutes: 0,
        reminders: true,
    };
    queue::set_follow_up(
        &env.store,
        &env.clock,
        email,
        &FollowUpTarget::Today,
        &context,
    )
    .unwrap();
    let keywords = env.store.email(email).unwrap().unwrap().keywords;
    let names: Vec<&str> = keywords.iter().map(Keyword::as_str).collect();
    assert_eq!(
        names,
        [
            "$flagged",
            "followup:due:1970-01-01",
            "followup:remind:19700101t0900z"
        ]
    );
    // Three keyword changes are queued.
    assert_eq!(env.store.operations(env.account).unwrap().len(), 3);
    // Not before 09:00, then due; a shell waits until 09:00 (card p2-37).
    assert_eq!(
        followup::next(&env.store, 8 * 3600 * 1000).unwrap(),
        Some(9 * 3600)
    );
    assert_eq!(followup::next(&env.store, 9 * 3600 * 1000).unwrap(), None);
    assert!(
        followup::due(&env.store, None, 8 * 3600 * 1000)
            .unwrap()
            .is_empty()
    );
    let due = followup::due(&env.store, Some(env.account), 9 * 3600 * 1000).unwrap();
    assert_eq!(due.len(), 1);
    assert_eq!(due[0].email, email);
    assert_eq!(due[0].due.as_deref(), Some("1970-01-01"));
    // Snoozed to 10:00: not due at 09:30.
    followup::snooze(&env.store, &env.clock, email, 10 * 3600).unwrap();
    assert_eq!(
        followup::next(&env.store, 9 * 3600 * 1000 + 1_800_000).unwrap(),
        Some(10 * 3600)
    );
    assert!(
        followup::due(&env.store, None, 9 * 3600 * 1000 + 1_800_000)
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        followup::due(&env.store, None, 10 * 3600 * 1000)
            .unwrap()
            .len(),
        1
    );
    // Dismissed: the flag and date stay.
    followup::dismiss(&env.store, &env.clock, email).unwrap();
    assert!(
        followup::due(&env.store, None, 11 * 3600 * 1000)
            .unwrap()
            .is_empty()
    );
    let state = followup::state(&env.store.email(email).unwrap().unwrap().keywords);
    assert!(state.flagged);
    assert_eq!(state.due.as_deref(), Some("1970-01-01"));
    // The changes reach the server.
    let fake = Fake::default();
    env.run(&fake);
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

fn threaded(id: &str, mailbox: &str, thread: &str, keywords: &[&str], at: i64) -> EmailSummary {
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: vec![RemoteMailboxId(mailbox.into())],
        message_id: Some(format!("{id}@example.org")),
        thread_id: Some(thread.into()),
        references: Vec::new(),
        subject: Some("Lunch".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(at),
        keywords: keywords.iter().map(|k| Keyword::new(k)).collect(),
        size: 1,
        preview: None,
        has_attachment: false,
    }
}

fn local(env: &Env, remote: &str) -> nomailer_core::model::EmailId {
    env.store
        .emails_by_remote(env.account, &[RemoteEmailId(remote.into())])
        .unwrap()[0]
        .id
}

fn has(env: &Env, remote: &str, keyword: &str) -> bool {
    env.store
        .email(local(env, remote))
        .unwrap()
        .unwrap()
        .keywords
        .contains(&Keyword::new(keyword))
}

#[test]
fn muting_marks_the_conversation_and_files_new_messages_in_archive() {
    use nomailer_core::mute;
    let env = env();
    env.store
        .replace_mailboxes(
            env.account,
            &[
                mailbox("mb-inbox", MailboxRole::Inbox),
                mailbox("mb-drafts", MailboxRole::Drafts),
                mailbox("mb-sent", MailboxRole::Sent),
                mailbox("mb-archive", MailboxRole::Archive),
            ],
        )
        .unwrap();
    env.store
        .upsert_emails(
            env.account,
            &[
                threaded("a", "mb-inbox", "t1", &["$seen"], 1),
                threaded("b", "mb-sent", "t1", &["$seen"], 2),
                threaded("other", "mb-inbox", "t2", &[], 3),
            ],
        )
        .unwrap();
    assert!(!mute::is_muted(&env.store, local(&env, "a")).unwrap());
    assert_eq!(
        mute::set(&env.store, &env.clock, local(&env, "a"), true).unwrap(),
        2
    );
    assert!(has(&env, "a", "$muted") && has(&env, "b", "$muted"));
    assert!(!has(&env, "other", "$muted"));
    assert!(mute::is_muted(&env.store, local(&env, "b")).unwrap());

    // A new reply arrives in the Inbox, and the header backfill stores an
    // older message of the conversation that was not stored when it was
    // muted (D49).
    env.store
        .upsert_emails(
            env.account,
            &[
                threaded("c", "mb-inbox", "t1", &[], 4),
                threaded("old", "mb-inbox", "t1", &[], 0),
            ],
        )
        .unwrap();
    let applied = mute::apply(&env.store, &env.clock, env.account).unwrap();
    assert_eq!(
        applied,
        mute::Applied {
            archived: 1,
            marked_read: 0
        }
    );
    assert!(has(&env, "c", "$muted") && has(&env, "c", "$seen"));
    assert_eq!(
        env.store.email_mailboxes(local(&env, "c")).unwrap(),
        [RemoteMailboxId("mb-archive".into())]
    );
    // The muted message the user left in the Inbox is not moved, and the
    // other conversation is untouched.
    assert_eq!(
        env.store.email_mailboxes(local(&env, "a")).unwrap(),
        [RemoteMailboxId("mb-inbox".into())]
    );
    assert!(!has(&env, "other", "$seen"));
    // The backfilled message is old mail: not filed, not marked.
    assert!(!has(&env, "old", "$muted") && !has(&env, "old", "$seen"));
    assert_eq!(
        env.store.email_mailboxes(local(&env, "old")).unwrap(),
        [RemoteMailboxId("mb-inbox".into())]
    );
    // Nothing more to do the second time.
    let again = mute::apply(&env.store, &env.clock, env.account).unwrap();
    assert_eq!(again, mute::Applied::default());

    // Unmuting removes the keyword from every message.
    assert_eq!(
        mute::set(&env.store, &env.clock, local(&env, "c"), false).unwrap(),
        3
    );
    assert!(!mute::is_muted(&env.store, local(&env, "a")).unwrap());
}

#[test]
fn without_an_archive_folder_new_muted_messages_are_only_marked_read() {
    use nomailer_core::mute;
    let env = env();
    env.store
        .upsert_emails(
            env.account,
            &[
                threaded("a", "mb-inbox", "t1", &["$seen", "$muted"], 1),
                threaded("c", "mb-inbox", "t1", &[], 2),
            ],
        )
        .unwrap();
    let applied = mute::apply(&env.store, &env.clock, env.account).unwrap();
    assert_eq!(
        applied,
        mute::Applied {
            archived: 0,
            marked_read: 1
        }
    );
    assert!(has(&env, "c", "$seen") && has(&env, "c", "$muted"));
    assert_eq!(
        env.store.email_mailboxes(local(&env, "c")).unwrap(),
        [RemoteMailboxId("mb-inbox".into())]
    );
}

fn places(env: &Env, remote: &str) -> Vec<String> {
    let mailboxes = env.store.mailboxes(env.account).unwrap();
    env.store
        .email_mailboxes(local(env, remote))
        .unwrap()
        .into_iter()
        .map(|r| {
            mailboxes
                .iter()
                .find(|m| m.remote_id == r)
                .map_or(r.0.clone(), |m| m.name.clone())
        })
        .collect()
}

#[test]
fn snoozing_moves_to_a_snoozed_folder_and_waking_brings_mail_back_unread() {
    use nomailer_core::snooze;
    let env = env();
    env.store
        .upsert_emails(
            env.account,
            &[
                threaded("a", "mb-inbox", "t1", &["$seen"], 1),
                threaded("b", "mb-inbox", "t1", &["$seen"], 2),
                threaded("c", "mb-inbox", "t2", &["$seen"], 3),
            ],
        )
        .unwrap();
    let now = env.clock.now_unix_millis() / 1000;
    let inbox = env
        .store
        .mailboxes(env.account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
        .unwrap()
        .id;
    // A time that has passed is refused.
    assert!(matches!(
        snooze::snooze(
            &env.store,
            &env.clock,
            local(&env, "c"),
            Some(inbox),
            now - 60
        ),
        Err(QueueError::Invalid(_))
    ));
    assert!(snooze::folder(&env.store, env.account).unwrap().is_none());

    // Snoozing creates the folder (a placeholder until the server has it),
    // sets the time and moves the conversation's messages there.
    let at = now + 3600;
    assert_eq!(
        snooze::snooze_conversation(&env.store, &env.clock, local(&env, "a"), inbox, at).unwrap(),
        2
    );
    let folder = snooze::folder(&env.store, env.account).unwrap().unwrap();
    assert_eq!(folder.name, "Snoozed");
    assert_eq!(places(&env, "a"), ["Snoozed"]);
    assert_eq!(places(&env, "b"), ["Snoozed"]);
    let item = env.store.email(local(&env, "a")).unwrap().unwrap();
    assert_eq!(snooze::until(&item.keywords), Some(at - at.rem_euclid(60)));
    // A second snooze uses the same folder.
    snooze::snooze(
        &env.store,
        &env.clock,
        local(&env, "c"),
        Some(inbox),
        at + 60,
    )
    .unwrap();
    assert_eq!(
        env.store
            .mailboxes(env.account)
            .unwrap()
            .iter()
            .filter(|m| m.name == "Snoozed")
            .count(),
        1
    );
    // Snoozing again from the Snoozed folder only changes the time.
    snooze::snooze(
        &env.store,
        &env.clock,
        local(&env, "c"),
        Some(folder.id),
        at + 7200,
    )
    .unwrap();
    assert_eq!(places(&env, "c"), ["Snoozed"]);
    let item = env.store.email(local(&env, "c")).unwrap().unwrap();
    let keys: Vec<_> = item
        .keywords
        .iter()
        .filter(|k| k.as_str().starts_with(snooze::UNTIL_PREFIX))
        .collect();
    assert_eq!(keys.len(), 1);
    assert_eq!(
        snooze::next_wake(&env.store).unwrap(),
        Some(at - at.rem_euclid(60))
    );

    // Nothing is due yet.
    assert!(
        snooze::wake(&env.store, &env.clock, None, env.clock.now_unix_millis())
            .unwrap()
            .is_empty()
    );
    // Unsnoozing brings a message back as it is.
    assert!(snooze::unsnooze(&env.store, &env.clock, local(&env, "b")).unwrap());
    assert_eq!(places(&env, "b"), ["mb-inbox"]);
    assert!(has(&env, "b", "$seen"));
    assert_eq!(
        snooze::until(&env.store.email(local(&env, "b")).unwrap().unwrap().keywords),
        None
    );

    // The time comes: the message returns to the Inbox, unread.
    env.clock.advance(3600);
    let woken = snooze::wake(&env.store, &env.clock, None, env.clock.now_unix_millis()).unwrap();
    assert_eq!(woken.len(), 1);
    assert_eq!(woken[0].email, local(&env, "a"));
    assert_eq!(places(&env, "a"), ["mb-inbox"]);
    assert!(!has(&env, "a", "$seen"));
    assert_eq!(
        snooze::until(&env.store.email(local(&env, "a")).unwrap().unwrap().keywords),
        None
    );
    // The other one is still waiting.
    assert_eq!(places(&env, "c"), ["Snoozed"]);
    // A snoozed message the user moved out by hand only loses its time.
    let elsewhere = env
        .store
        .mailboxes(env.account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Sent))
        .unwrap()
        .id;
    queue::move_email(
        &env.store,
        &env.clock,
        local(&env, "c"),
        Some(folder.id),
        elsewhere,
    )
    .unwrap();
    env.clock.advance(7200);
    let woken = snooze::wake(&env.store, &env.clock, None, env.clock.now_unix_millis()).unwrap();
    assert_eq!(woken.len(), 1);
    assert_eq!(places(&env, "c"), ["mb-sent"]);
    assert!(has(&env, "c", "$seen"));
    assert_eq!(snooze::next_wake(&env.store).unwrap(), None);
}

#[test]
fn a_folder_with_the_snoozed_role_is_used_whatever_its_name() {
    use nomailer_core::snooze;
    let env = env();
    let mut snoozed = mailbox("mb-later", MailboxRole::Snoozed);
    snoozed.name = "Later".into();
    env.store
        .replace_mailboxes(
            env.account,
            &[
                mailbox("mb-inbox", MailboxRole::Inbox),
                mailbox("mb-drafts", MailboxRole::Drafts),
                mailbox("mb-sent", MailboxRole::Sent),
                snoozed,
            ],
        )
        .unwrap();
    env.store
        .upsert_emails(env.account, &[threaded("a", "mb-inbox", "t1", &[], 1)])
        .unwrap();
    let now = env.clock.now_unix_millis() / 1000;
    snooze::snooze(&env.store, &env.clock, local(&env, "a"), None, now + 600).unwrap();
    assert_eq!(places(&env, "a"), ["Later"]);
}

#[test]
fn pinning_marks_one_message_and_unpinning_clears_the_conversation() {
    use nomailer_core::pin;
    let env = env();
    env.store
        .upsert_emails(
            env.account,
            &[
                threaded("a", "mb-inbox", "t1", &[pin::PINNED], 1),
                threaded("b", "mb-inbox", "t1", &[], 2),
                threaded("c", "mb-inbox", "t2", &[], 3),
            ],
        )
        .unwrap();
    let inbox = env
        .store
        .mailboxes(env.account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
        .unwrap()
        .id;
    // Already pinned through one of its messages: nothing to do.
    assert_eq!(
        pin::set_conversation(&env.store, &env.clock, local(&env, "b"), inbox, true).unwrap(),
        0
    );
    assert_eq!(
        pin::set_conversation(&env.store, &env.clock, local(&env, "b"), inbox, false).unwrap(),
        1
    );
    assert!(!has(&env, "a", pin::PINNED));
    // Pinning a conversation marks its newest message in the folder.
    assert_eq!(
        pin::set_conversation(&env.store, &env.clock, local(&env, "a"), inbox, true).unwrap(),
        1
    );
    assert!(has(&env, "b", pin::PINNED) && !has(&env, "a", pin::PINNED));
    assert!(pin::set(&env.store, &env.clock, local(&env, "c"), true).unwrap());
    assert!(!pin::set(&env.store, &env.clock, local(&env, "c"), true).unwrap());
    let rows: Vec<_> = env
        .store
        .emails_in_mailbox(inbox, Default::default(), 0, 10)
        .unwrap()
        .into_iter()
        .map(|e| e.id)
        .collect();
    assert_eq!(rows, [local(&env, "c"), local(&env, "b"), local(&env, "a")]);
}

// ---- unsubscribe by mail (card ux-59) -----------------------------------------

const LIST_MESSAGE: &[u8] = b"From: News <news@example.org>\r\n\
To: alice@example.test\r\n\
Subject: Weekly news\r\n\
List-Unsubscribe: <http://example.org/u>, <mailto:leave@example.org?subject=unsubscribe%20weekly&body=please%0D%0Aremove&bcc_not=x>\r\n\
\r\n\
News\r\n";

#[test]
fn unsubscribing_by_mail_queues_one_message_to_the_list() {
    let env = env();
    let email = stored(&env, "list", LIST_MESSAGE);
    queue::unsubscribe_by_mail(&env.store, &env.random, &env.clock, email).unwrap();
    let fake = Fake::default();
    env.run(&fake);
    assert_eq!(fake.kinds(), ["checkpoint", "send"]);
    assert_eq!(
        fake.calls.borrow()[1].subject.as_deref(),
        Some("unsubscribe weekly")
    );
    let (html, _) = fake.inline.borrow()[0].clone();
    assert!(html.contains("please<br>remove"), "{html}");
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn unsubscribing_by_mail_is_refused_for_junk_and_without_a_mail_target() {
    let env = env();
    // Marked as junk.
    let summary = EmailSummary {
        importance: Default::default(),
        id: RemoteEmailId("junk".into()),
        mailboxes: vec![RemoteMailboxId("mb-inbox".into())],
        message_id: Some("j@example.org".into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Weekly news".into()),
        from: Vec::new(),
        to: Vec::new(),
        cc: Vec::new(),
        received_at: Some(1),
        keywords: [Keyword::new("$junk")].into_iter().collect(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    env.store.upsert_emails(env.account, &[summary]).unwrap();
    let junk = env
        .store
        .email_by_remote(env.account, &RemoteEmailId("junk".into()))
        .unwrap()
        .unwrap();
    env.store.set_raw_body(junk, LIST_MESSAGE, 0).unwrap();
    assert!(matches!(
        queue::unsubscribe_by_mail(&env.store, &env.random, &env.clock, junk),
        Err(QueueError::Invalid(_))
    ));
    // Only a web page to unsubscribe on.
    let page = stored(
        &env,
        "page",
        b"From: news@example.org\r\nList-Unsubscribe: <https://example.org/u>\r\n\r\nx\r\n",
    );
    assert!(matches!(
        queue::unsubscribe_by_mail(&env.store, &env.random, &env.clock, page),
        Err(QueueError::Invalid(_))
    ));
    assert!(env.store.operations(env.account).unwrap().is_empty());
    assert!(env.store.drafts(env.account).unwrap().is_empty());
}

#[test]
fn unsubscribing_by_mail_is_refused_in_deleted_items() {
    let env = env();
    let mut boxes: Vec<RemoteMailbox> = Vec::new();
    for (id, role) in [
        ("mb-inbox", MailboxRole::Inbox),
        ("mb-drafts", MailboxRole::Drafts),
        ("mb-sent", MailboxRole::Sent),
        ("mb-trash", MailboxRole::Trash),
    ] {
        boxes.push(mailbox(id, role));
    }
    env.store.replace_mailboxes(env.account, &boxes).unwrap();
    let summary = EmailSummary {
        importance: Default::default(),
        id: RemoteEmailId("trashed".into()),
        mailboxes: vec![RemoteMailboxId("mb-trash".into())],
        message_id: Some("t@example.org".into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Weekly news".into()),
        from: Vec::new(),
        to: Vec::new(),
        cc: Vec::new(),
        received_at: Some(1),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    env.store.upsert_emails(env.account, &[summary]).unwrap();
    let email = env
        .store
        .email_by_remote(env.account, &RemoteEmailId("trashed".into()))
        .unwrap()
        .unwrap();
    env.store.set_raw_body(email, LIST_MESSAGE, 0).unwrap();
    assert!(matches!(
        queue::unsubscribe_by_mail(&env.store, &env.random, &env.clock, email),
        Err(QueueError::Invalid(_))
    ));
}

// ---- forward carries the original's attachments (card ux-92) -------------------

/// An original with a picture shown in its body through `cid:` and two real
/// attachments, stored as the message of the Inbox. Returns its id.
fn stored_original_with_attachments(env: &Env) -> (nomailer_core::model::EmailId, Vec<u8>) {
    // "first file" and "second file, a bit longer" in base64.
    let raw = b"From: Carol <carol@example.org>\r\nTo: alice@example.test\r\n\
Subject: Files\r\nMessage-ID: <fw1@example.org>\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/mixed; boundary=m\r\n\r\n\
--m\r\nContent-Type: multipart/related; boundary=r\r\n\r\n\
--r\r\nContent-Type: text/html\r\n\r\n<p>Hi <img src=\"cid:logo@x\"></p>\r\n\
--r\r\nContent-Type: image/png; name=\"logo.png\"\r\nContent-ID: <logo@x>\r\n\
Content-Disposition: inline; filename=\"logo.png\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=\r\n--r--\r\n\
--m\r\nContent-Type: text/plain; name=\"a.txt\"\r\n\
Content-Disposition: attachment; filename=\"a.txt\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\nZmlyc3QgZmlsZQ==\r\n\
--m\r\nContent-Type: application/pdf; name=\"b.pdf\"\r\n\
Content-Disposition: attachment; filename=\"b.pdf\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\nc2Vjb25kIGZpbGUsIGEgYml0IGxvbmdlcg==\r\n--m--\r\n"
        .to_vec();
    let summary = EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId("orig-files".into()),
        mailboxes: vec![RemoteMailboxId("mb-inbox".into())],
        message_id: Some("fw1@example.org".into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Files".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(1),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: true,
    };
    env.store.upsert_emails(env.account, &[summary]).unwrap();
    let inbox = env.store.mailboxes(env.account).unwrap()[0].id;
    let id = env
        .store
        .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 1)
        .unwrap()[0]
        .id;
    (id, raw)
}

#[test]
fn a_forward_starts_with_the_originals_attachments_but_not_its_body_pictures() {
    let env = env();
    let (original, raw) = stored_original_with_attachments(&env);
    let draft = queue::create_reply(
        &env.store,
        &env.random,
        &env.clock,
        original,
        &raw,
        ReplyMode::Forward,
    )
    .unwrap();
    let chips = env.store.draft_attachments(draft).unwrap();
    let names: Vec<&str> = chips.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["a.txt", "b.pdf"], "the cid: picture is not a chip");
    assert_eq!(chips[1].content_type, "application/pdf");
    let data = env
        .store
        .draft_attachment_data(chips[0].id)
        .unwrap()
        .unwrap();
    assert_eq!(data, b"first file");
}

#[test]
fn a_reply_or_forward_keeps_the_originals_sensitivity() {
    use nomailer_core::sensitivity::Sensitivity;
    let env = env();
    let (original, raw) = stored_original_with_attachments(&env);
    let mut marked = b"Sensitivity: Company-Confidential\r\n".to_vec();
    marked.extend_from_slice(&raw);
    for mode in [ReplyMode::Reply, ReplyMode::ReplyAll, ReplyMode::Forward] {
        let draft =
            queue::create_reply(&env.store, &env.random, &env.clock, original, &marked, mode)
                .unwrap();
        let content = env.store.draft(draft).unwrap().unwrap().content;
        assert_eq!(content.sensitivity, Sensitivity::Confidential);
    }
    let draft = queue::create_reply(
        &env.store,
        &env.random,
        &env.clock,
        original,
        &raw,
        ReplyMode::Reply,
    )
    .unwrap();
    let content = env.store.draft(draft).unwrap().unwrap().content;
    assert_eq!(content.sensitivity, Sensitivity::Normal);
}

#[test]
fn a_reply_does_not_carry_the_originals_attachments() {
    let env = env();
    let (original, raw) = stored_original_with_attachments(&env);
    for mode in [ReplyMode::Reply, ReplyMode::ReplyAll] {
        let draft =
            queue::create_reply(&env.store, &env.random, &env.clock, original, &raw, mode).unwrap();
        assert!(env.store.draft_attachments(draft).unwrap().is_empty());
    }
}

#[test]
fn a_forward_adds_what_fits_and_says_what_did_not() {
    let env = env();
    let (original, raw) = stored_original_with_attachments(&env);
    // a.txt is 10 bytes and b.pdf 26; a limit of 20 holds only the first.
    let made = queue::create_reply_within(
        &env.store,
        &env.random,
        &env.clock,
        original,
        &raw,
        ReplyMode::Forward,
        |_| 20,
    )
    .unwrap();
    let chips = env.store.draft_attachments(made.draft).unwrap();
    assert_eq!(chips.len(), 1);
    assert_eq!(chips[0].name, "a.txt");
    assert_eq!(
        made.notice.as_deref(),
        Some(queue::attachment_limit_message("b.pdf", 36, 20).as_str())
    );
}

// ---- the original in the body (card ux-91, D89) --------------------------------

fn bob() -> Vec<EmailAddress> {
    vec![EmailAddress {
        name: None,
        email: "bob@example.net".into(),
    }]
}

#[test]
fn a_forward_sends_the_originals_body_picture_as_an_inline_part() {
    let env = env();
    let (original, raw) = stored_original_with_attachments(&env);
    let draft = queue::create_reply(
        &env.store,
        &env.random,
        &env.clock,
        original,
        &raw,
        ReplyMode::Forward,
    )
    .unwrap();
    let stored = env.store.draft(draft).unwrap().unwrap();
    assert!(
        stored
            .content
            .body_html
            .contains("<img src=\"data:image/png;base64,iVBORw0KGgo=\">"),
        "{}",
        stored.content.body_html
    );
    let mut content = stored.content;
    content.to = bob();
    queue::send_draft(&env.store, &env.clock, draft, content).unwrap();
    let fake = Fake::default();
    env.run(&fake);
    let inline = fake.inline.borrow();
    let (html, ids) = inline.last().unwrap();
    assert!(html.contains("src=\"cid:image1."), "{html}");
    assert!(!html.contains("data:"), "{html}");
    let pictures: Vec<&String> = ids.iter().flatten().collect();
    assert_eq!(pictures.len(), 1);
    assert!(pictures[0].starts_with("image1."));
}

#[test]
fn edit_original_moves_a_complex_original_into_the_body() {
    let env = env();
    let raw = b"From: News <news@example.org>\r\nTo: alice@example.test\r\n\
Subject: Offers\r\nMessage-ID: <nl@example.org>\r\nMIME-Version: 1.0\r\n\
Content-Type: text/html\r\n\r\n\
<table><tr><td><table bgcolor=\"#1e3a5f\"><tr><td>Pallets</td></tr></table></td></tr></table>\r\n";
    let summary = EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId("nl".into()),
        mailboxes: vec![RemoteMailboxId("mb-inbox".into())],
        message_id: Some("nl@example.org".into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Offers".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(1),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    env.store.upsert_emails(env.account, &[summary]).unwrap();
    let inbox = env.store.mailboxes(env.account).unwrap()[0].id;
    let original = env
        .store
        .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 1)
        .unwrap()[0]
        .id;
    let draft = queue::create_reply(
        &env.store,
        &env.random,
        &env.clock,
        original,
        raw,
        ReplyMode::Reply,
    )
    .unwrap();
    let stored = env.store.draft(draft).unwrap().unwrap();
    // Complex: the header block in the body, the newsletter as the quote.
    assert!(
        stored
            .content
            .body_html
            .starts_with("<hr><p><strong>From:</strong>")
    );
    assert!(!stored.content.body_html.contains("Pallets"));
    let quote = stored.quote.clone().unwrap();
    assert!(quote.html.contains("Pallets"));

    // Edit original: the body now holds it and the quote is gone.
    let mut content = stored.content;
    content.body_html.push_str("<p>Pallets</p>");
    queue::save_draft_dropping_quote(&env.store, &env.clock, draft, content.clone()).unwrap();
    let edited = env.store.draft(draft).unwrap().unwrap();
    assert!(edited.quote.is_none());
    assert!(edited.content.body_html.ends_with("<p>Pallets</p>"));

    // Sent once, not twice.
    content.to = bob();
    queue::send_draft(&env.store, &env.clock, draft, content).unwrap();
    let fake = Fake::default();
    env.run(&fake);
    let inline = fake.inline.borrow();
    let (html, _) = inline.last().unwrap();
    assert_eq!(html.matches("Pallets").count(), 1, "{html}");

    // A draft being sent keeps its content.
    assert!(matches!(
        queue::save_draft_dropping_quote(&env.store, &env.clock, DraftId(9999), edited.content),
        Err(QueueError::NotFound)
    ));
}

// ---- the original's remote pictures (card ux-134, D115) ------------------------

/// Forwards, saves, reopens and sends a stored original with `html` as its
/// body; returns the draft as reopened, and the HTML of the server draft and
/// of the sent message.
fn forward_of(html: &str) -> (nomailer_core::model::Draft, String, String) {
    let env = env();
    let (original, _) = stored_original_with_attachments(&env);
    let raw = format!(
        "From: Shop <shop@example.org>\r\nTo: alice@example.test\r\nSubject: Offers\r\n\
         Message-ID: <fw1@example.org>\r\nContent-Type: text/html\r\n\r\n{html}\r\n"
    );
    let draft = queue::create_reply(
        &env.store,
        &env.random,
        &env.clock,
        original,
        raw.as_bytes(),
        ReplyMode::Forward,
    )
    .unwrap();
    // Saved as the composer does, stored on the server, then opened again.
    let content = env.store.draft(draft).unwrap().unwrap().content;
    queue::save_draft(&env.store, &env.clock, draft, content).unwrap();
    let fake = Fake::default();
    env.run(&fake);
    let saved = fake.inline.borrow().last().unwrap().0.clone();
    let reopened = env.store.draft(draft).unwrap().unwrap();
    let mut content = reopened.content.clone();
    content.to = bob();
    queue::send_draft(&env.store, &env.clock, draft, content).unwrap();
    env.run(&fake);
    let sent = fake.inline.borrow().last().unwrap().0.clone();
    (reopened, saved, sent)
}

#[test]
fn a_forward_carries_remote_pictures_through_saving_reopening_and_sending() {
    let picture =
        "<img src=\"https://img.example.test/a.png?x=1&amp;y=2\" alt=\"Logo\" width=\"120\">";
    let (draft, saved, sent) = forward_of(&format!("<p>Hi</p>{picture}"));
    assert!(draft.quote.is_none());
    assert!(!draft.content.body_html.contains(" src="));
    assert!(
        draft.content.body_html.contains(
            "data-original-src=\"https://img.example.test/a.png?x=1&amp;y=2\" alt=\"Logo\""
        ),
        "{}",
        draft.content.body_html
    );
    for html in [&saved, &sent] {
        assert!(html.contains(picture), "{html}");
        assert!(!html.contains("data-original-src"), "{html}");
    }

    let (draft, saved, sent) = forward_of(&format!(
        "<table align=\"center\"><tr><td style=\"background-image:url(https://img.example.test/bg.png)\">\
         {picture}</td></tr></table>"
    ));
    assert!(draft.quote.is_some());
    for html in [&saved, &sent] {
        assert!(
            html.contains("a.png?x=1&amp;y=2") && html.contains("bg.png"),
            "{html}"
        );
    }
}
