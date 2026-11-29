//! Templates and quick text through the core's queue and sync on the SQLite
//! store, with a scripted server holding a `Templates` folder: the queued
//! save, refusals, a save whose answer is lost, a second device reading the
//! folder, and the rule that a sync never undoes an edit not yet sent.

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
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, WriteCheckpoint,
    WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::queue::{self, QueueError};
use nomailer_core::shell::{Clock, Store};
use nomailer_core::templates::{self, TemplateId, TemplateInput, TemplateKind};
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

/// A server with a `Templates` folder (when `folder` is set) holding raw
/// messages, and a Drafts folder that the mail sync would list.
struct Server {
    folder: bool,
    messages: Vec<(String, Vec<u8>)>,
    next: u32,
    /// Answers for the next filings: an error before the message is kept, or
    /// a lost answer after it was kept.
    refuse: VecDeque<MailError>,
    lose_answer: VecDeque<bool>,
    supported: bool,
}

impl Server {
    fn new() -> Self {
        Self {
            folder: false,
            messages: Vec::new(),
            next: 1,
            refuse: VecDeque::new(),
            lose_answer: VecDeque::new(),
            supported: true,
        }
    }
}

impl nomailer_core::backend::sieve::SieveScripts for Server {}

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

impl MailSubmission for Server {
    fn templates_supported(&self) -> bool {
        self.supported
    }

    async fn add_template(&mut self, raw: &[u8]) -> Result<RemoteEmailId, MailError> {
        if let Some(e) = self.refuse.pop_front() {
            return Err(e);
        }
        self.folder = true;
        let id = format!("e{}", self.next);
        self.next += 1;
        self.messages.push((id.clone(), raw.to_vec()));
        if self.lose_answer.pop_front().unwrap_or(false) {
            return Err(MailError::Network("answer lost".into()));
        }
        Ok(RemoteEmailId(id))
    }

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

fn mailbox(id: &str, name: &str, role: Option<MailboxRole>) -> RemoteMailbox {
    RemoteMailbox {
        id: RemoteMailboxId(id.into()),
        name: name.into(),
        parent: None,
        role,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
        access: None,
    }
}

fn summary(id: &str) -> EmailSummary {
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: vec![RemoteMailboxId("t".into())],
        message_id: None,
        thread_id: None,
        references: Vec::new(),
        subject: None,
        from: Vec::new(),
        to: Vec::new(),
        received_at: None,
        keywords: Default::default(),
        size: 0,
        preview: None,
        has_attachment: false,
    }
}

impl MailBackend for Server {
    fn capabilities(&self) -> &MailCapabilities {
        &CAPS
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        let mut list = vec![mailbox("d", "Drafts", Some(MailboxRole::Drafts))];
        if self.folder {
            list.push(mailbox("t", "Templates", None));
        }
        Ok(list)
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        _page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        let emails = if mailbox.0 == "t" {
            self.messages.iter().map(|(id, _)| summary(id)).collect()
        } else {
            Vec::new()
        };
        Ok(EmailPage {
            emails,
            next: None,
            total: None,
        })
    }

    async fn get_emails(&mut self, _ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        self.messages
            .iter()
            .find(|(m, _)| m == &id.0)
            .map(|(_, raw)| raw.clone())
            .ok_or(MailError::NotFound)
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
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        assert_eq!(change, &EmailChange::Destroy);
        let before = self.messages.len();
        self.messages.retain(|(id, _)| id != &email.0);
        if self.messages.len() == before {
            return Err(MailError::NotFound);
        }
        Ok(())
    }
}

struct Env {
    store: SqliteStore,
    clock: TestClock,
    random: Random7,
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
        clock: TestClock(Cell::new(1_000_000_000)),
        random: Random7(Cell::new(0)),
        account,
    }
}

/// A different value on every call, so two items never share a uid.
struct Random7(Cell<u8>);
impl nomailer_core::shell::Random for Random7 {
    fn fill_bytes(&self, buf: &mut [u8]) {
        self.0.set(self.0.get().wrapping_add(1));
        buf.fill(self.0.get());
    }
}

fn input(name: &str, html: &str) -> TemplateInput {
    TemplateInput {
        kind: TemplateKind::Template,
        name: name.into(),
        subject: "Weekly status".into(),
        html: html.into(),
        to: "Team <team@example.test>".into(),
        cc: String::new(),
        bcc: String::new(),
        trigger: None,
    }
}

impl Env {
    fn save(
        &self,
        id: Option<TemplateId>,
        input: &TemplateInput,
    ) -> Result<TemplateId, QueueError> {
        self.clock.0.set(self.clock.0.get() + 1000);
        templates::save(
            &self.store,
            &self.clock,
            &self.random,
            self.account,
            id,
            input,
        )
    }

    fn run(&self, server: &mut Server) -> queue::RunReport {
        self.clock.0.set(self.clock.0.get() + 600_000);
        now(queue::run_due(
            server,
            &self.store,
            &self.clock,
            self.account,
        ))
        .unwrap()
    }

    fn sync(&self, server: &mut Server) {
        now(templates::sync(server, &self.store, self.account)).unwrap();
    }

    fn names(&self) -> Vec<String> {
        self.store
            .templates(self.account)
            .unwrap()
            .into_iter()
            .map(|t| t.name)
            .collect()
    }
}

#[test]
fn a_save_shows_at_once_and_is_filed_through_the_queue() {
    let env = env();
    let mut server = Server::new();
    let id = env
        .save(None, &input("Status", "<p>Hello <b>team</b></p>"))
        .unwrap();
    // Invariants 1 and 2: in the store, the server untouched.
    assert_eq!(env.names(), ["Status"]);
    assert!(server.messages.is_empty());
    assert_eq!(
        templates::view(&env.store, env.account).unwrap().pending,
        vec![id]
    );
    assert_eq!(env.run(&mut server).done, 1);
    assert_eq!(server.messages.len(), 1);
    let raw = String::from_utf8_lossy(&server.messages[0].1).into_owned();
    assert!(raw.contains("X-Nomailer-Template: template"), "{raw}");
    assert!(raw.contains("alice@example.test"));
    let row = env.store.template(id).unwrap().unwrap();
    assert_eq!(row.remote_id, Some(RemoteEmailId("e1".into())));
    assert!(
        templates::view(&env.store, env.account)
            .unwrap()
            .pending
            .is_empty()
    );
}

#[test]
fn an_edit_replaces_the_server_copy() {
    let env = env();
    let mut server = Server::new();
    let id = env.save(None, &input("Status", "<p>one</p>")).unwrap();
    env.run(&mut server);
    env.save(Some(id), &input("Status v2", "<p>two</p>"))
        .unwrap();
    env.run(&mut server);
    assert_eq!(server.messages.len(), 1);
    assert_eq!(server.messages[0].0, "e2");
    assert_eq!(env.names(), ["Status v2"]);
}

#[test]
fn deleting_removes_the_server_copy() {
    let env = env();
    let mut server = Server::new();
    let id = env.save(None, &input("Status", "<p>one</p>")).unwrap();
    env.run(&mut server);
    templates::delete(&env.store, &env.clock, id).unwrap();
    assert!(env.names().is_empty());
    assert_eq!(server.messages.len(), 1);
    env.run(&mut server);
    assert!(server.messages.is_empty());
    // A sync now finds nothing to bring back.
    env.sync(&mut server);
    assert!(env.names().is_empty());
}

#[test]
fn a_refused_save_is_reported_and_a_new_item_goes_with_the_dismissal() {
    let env = env();
    let mut server = Server::new();
    server
        .refuse
        .push_back(MailError::Rejected("overQuota".into()));
    env.save(None, &input("Status", "<p>one</p>")).unwrap();
    let report = env.run(&mut server);
    assert_eq!(report.failed, 1);
    let view = templates::view(&env.store, env.account).unwrap();
    assert!(view.error.is_some());
    assert_eq!(env.names(), ["Status"]);
    templates::dismiss_failure(&env.store, env.account).unwrap();
    assert!(env.names().is_empty());
    assert!(
        templates::view(&env.store, env.account)
            .unwrap()
            .error
            .is_none()
    );
}

#[test]
fn a_lost_answer_leaves_a_copy_that_the_next_sync_removes() {
    let env = env();
    let mut server = Server::new();
    server.lose_answer.push_back(true);
    let id = env.save(None, &input("Status", "<p>one</p>")).unwrap();
    env.run(&mut server);
    // The server kept it; the answer was lost; the operation retries later.
    assert_eq!(server.messages.len(), 1);
    env.run(&mut server);
    assert_eq!(server.messages.len(), 2);
    assert_eq!(
        env.store.template(id).unwrap().unwrap().remote_id,
        Some(RemoteEmailId("e2".into()))
    );
    env.sync(&mut server);
    assert_eq!(server.messages.len(), 1);
    assert_eq!(env.names(), ["Status"]);
}

#[test]
fn another_device_reads_the_folder_and_ignores_foreign_messages() {
    let first = env();
    let mut server = Server::new();
    first.save(None, &input("Status", "<p>one</p>")).unwrap();
    let mut quick = input("Thanks", "<p>Thank you!</p>");
    quick.kind = TemplateKind::QuickText;
    quick.trigger = Some(";ty".into());
    first.save(None, &quick).unwrap();
    first.run(&mut server);
    server.messages.push((
        "foreign".into(),
        b"From: a@example.test\r\nSubject: Other\r\n\r\nhello\r\n".to_vec(),
    ));
    let second = env();
    second.sync(&mut server);
    let list = second.store.templates(second.account).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].name, "Status");
    assert_eq!(list[0].subject, "Weekly status");
    assert_eq!(list[1].trigger.as_deref(), Some(";ty"));
    assert!(list.iter().all(|t| t.remote_id.is_some()));
    // The foreign message is still there, untouched.
    assert!(server.messages.iter().any(|(id, _)| id == "foreign"));
    // Removed on the server, gone locally.
    server.messages.clear();
    second.sync(&mut server);
    assert!(second.names().is_empty());
}

#[test]
fn a_sync_never_undoes_an_edit_that_has_not_been_sent() {
    let env = env();
    let mut server = Server::new();
    let id = env.save(None, &input("Status", "<p>one</p>")).unwrap();
    env.run(&mut server);
    env.save(Some(id), &input("Edited", "<p>two</p>")).unwrap();
    env.sync(&mut server);
    assert_eq!(env.names(), ["Edited"]);
    // Nor does it remove an item whose server copy is gone while a save waits.
    server.messages.clear();
    env.sync(&mut server);
    assert_eq!(env.names(), ["Edited"]);
}

#[test]
fn a_device_only_account_keeps_the_local_row() {
    let env = env();
    let mut server = Server::new();
    server.supported = false;
    env.save(None, &input("Status", "<p>one</p>")).unwrap();
    assert_eq!(env.run(&mut server).done, 1);
    assert!(server.messages.is_empty());
    env.sync(&mut server);
    assert_eq!(env.names(), ["Status"]);
}

#[test]
fn import_and_export_round_trip_and_foreign_files_become_templates() {
    let env = env();
    let id = env.save(None, &input("Status", "<p>Hello</p>")).unwrap();
    let file = templates::export(&env.store, id).unwrap();
    let other = self::env();
    let report = templates::import(
        &other.store,
        &other.clock,
        &other.random,
        other.account,
        &[
            file,
            b"From: a@example.test\r\nSubject: Imported one\r\nTo: b@example.test\r\n\r\nHi there\r\n"
                .to_vec(),
            b"not a message at all".to_vec(),
        ],
    )
    .unwrap();
    // The text that is not a message has no body to keep and is skipped.
    assert_eq!(report.imported, 2);
    assert_eq!(report.skipped, 1);
    let names = other.names();
    assert!(names.contains(&"Status".to_owned()));
    assert!(names.contains(&"Imported one".to_owned()));
}

#[test]
fn invalid_input_is_refused_with_a_sentence() {
    let env = env();
    let mut bad = input("", "<p>x</p>");
    assert!(matches!(env.save(None, &bad), Err(QueueError::Invalid(_))));
    bad.name = "ok".into();
    bad.to = "not an address".into();
    assert!(matches!(env.save(None, &bad), Err(QueueError::Invalid(_))));
    // Two quick texts cannot share a trigger.
    let mut a = input("A", "<p>a</p>");
    a.kind = TemplateKind::QuickText;
    a.trigger = Some(";x".into());
    env.save(None, &a).unwrap();
    let mut b = input("B", "<p>b</p>");
    b.kind = TemplateKind::QuickText;
    b.trigger = Some(";X".into());
    assert!(matches!(env.save(None, &b), Err(QueueError::Invalid(_))));
}

#[test]
fn an_edit_made_on_another_device_replaces_the_row_and_does_not_remove_it() {
    let first = env();
    let mut server = Server::new();
    let id = first.save(None, &input("Status", "<p>one</p>")).unwrap();
    first.run(&mut server);
    let second = env();
    second.sync(&mut server);
    assert_eq!(second.names(), ["Status"]);
    // The first device edits: a new message replaces the old one.
    first
        .save(Some(id), &input("Status v2", "<p>two</p>"))
        .unwrap();
    first.run(&mut server);
    assert_eq!(server.messages.len(), 1);
    second.sync(&mut server);
    assert_eq!(second.names(), ["Status v2"]);
}
