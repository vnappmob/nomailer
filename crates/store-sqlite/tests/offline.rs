//! P1 exit criterion: losing the network mid-operation loses no user action.
//!
//! One in-memory server stands in for the network. It can be down (the
//! request never leaves) or lose responses (the server applies the write,
//! the answer never arrives). Every queued operation kind is driven through
//! both, and through an app restart with a non-empty queue. In each case the
//! local state stays as the user left it, the queue drains once the network
//! is back, and nothing is applied twice.

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::collections::BTreeSet;
use std::future::Future;
use std::path::PathBuf;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailAddress, EmailChange, EmailPage, EmailSummary,
    Keyword, MailBackend, MailCapabilities, MailChanges, MailError, MailboxChange, MailboxRole,
    PageRequest, RemoteEmailId, RemoteMailbox, RemoteMailboxId, Removed, SyncScope, SyncScopeKind,
    SyncToken,
};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, RemoteIdentityId,
    WriteCheckpoint, WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::model::{AccountId, DraftContent, DraftId, EmailId, MailboxId, NewAccount};
use nomailer_core::shell::{Clock, Random, Store};
use nomailer_core::sync::sync_account;
use nomailer_core::{housekeeping, queue};
use nomailer_store_sqlite::SqliteStore;

fn now<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the test backend never waits"),
    }
}

struct TestClock(Cell<i64>);

impl TestClock {
    fn advance(&self, seconds: i64) {
        self.0.set(self.0.get() + seconds * 1000);
    }
}

impl Clock for TestClock {
    fn now_unix_millis(&self) -> i64 {
        self.0.get()
    }

    async fn sleep(&self, duration: Duration) {
        self.0
            .set(self.0.get() + i64::try_from(duration.as_millis()).unwrap());
    }
}

struct Counter(Cell<u8>);

impl Random for Counter {
    fn fill_bytes(&self, buf: &mut [u8]) {
        self.0.set(self.0.get() + 1);
        buf.fill(self.0.get());
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Net {
    Up,
    /// Requests fail before the server sees them.
    Down,
    /// The next `n` writes are applied by the server but never answered.
    LoseResponses(u32),
}

/// A draft copy on the server, with the attachments it arrived with.
struct HeldDraft {
    message_id: String,
    attachments: Vec<(String, Vec<u8>)>,
}

/// An account in memory behind a flaky network.
struct Server {
    net: Net,
    caps: MailCapabilities,
    mailboxes: Vec<RemoteMailbox>,
    emails: Vec<EmailSummary>,
    state: u32,
    drafts: Vec<HeldDraft>,
    /// `message_id` of every message the server delivered.
    sent: Vec<String>,
    signature: (String, String),
    auto_replies: AutoReplySettings,
    /// Write requests the server received, including repeated ones.
    requests: u32,
    serial: u32,
    /// Folder changes are refused (card p4-19).
    refuse_folders: bool,
}

fn mailbox(id: &str, role: Option<MailboxRole>) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: id.into(),
        parent: None,
        role,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
    }
}

fn summary(id: &str, mailboxes: &[&str], at: i64, thread: &str) -> EmailSummary {
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: mailboxes
            .iter()
            .map(|m| RemoteMailboxId((*m).into()))
            .collect(),
        message_id: None,
        thread_id: Some(thread.into()),
        references: Vec::new(),
        subject: Some(format!("Subject {id}")),
        from: vec![EmailAddress {
            name: None,
            email: "an@example.org".into(),
        }],
        to: vec![EmailAddress {
            name: None,
            email: "alice@example.test".into(),
        }],
        received_at: Some(at),
        keywords: BTreeSet::new(),
        size: 10,
        preview: Some("preview".into()),
        has_attachment: false,
    }
}

impl Server {
    fn new() -> Self {
        Self {
            net: Net::Up,
            caps: MailCapabilities {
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
            },
            mailboxes: vec![
                mailbox("inbox", Some(MailboxRole::Inbox)),
                mailbox("archive", Some(MailboxRole::Archive)),
                mailbox("trash", Some(MailboxRole::Trash)),
                mailbox("drafts", Some(MailboxRole::Drafts)),
                mailbox("sent", Some(MailboxRole::Sent)),
            ],
            emails: vec![
                summary("e1", &["inbox"], 100, "t1"),
                summary("e2", &["inbox"], 200, "t1"),
                summary("e3", &["inbox"], 300, "t2"),
            ],
            state: 1,
            drafts: Vec::new(),
            sent: Vec::new(),
            signature: (String::new(), String::new()),
            auto_replies: AutoReplySettings::default(),
            requests: 0,
            serial: 0,
            refuse_folders: false,
        }
    }

    /// Adds the user folders `Projects` > `2027` with one email each, and a
    /// read email that is in `Projects` and the Inbox (card p4-19).
    fn with_folders(mut self) -> Self {
        self.mailboxes.push(mailbox("projects", None));
        let mut child = mailbox("y2027", None);
        child.parent = Some(RemoteMailboxId("projects".into()));
        self.mailboxes.push(child);
        self.mailboxes
            .push(mailbox("junk", Some(MailboxRole::Junk)));
        self.emails.push(summary("p1", &["projects"], 400, "t3"));
        self.emails.push(summary("p2", &["y2027"], 500, "t4"));
        self.emails
            .push(summary("p3", &["projects", "inbox"], 600, "t5"));
        self.emails.push(summary("j1", &["junk"], 700, "t6"));
        self
    }

    fn folder(&self, id: &str) -> Option<&RemoteMailbox> {
        self.mailboxes.iter().find(|m| m.id.0 == id)
    }

    /// Removes a folder with the emails only in it.
    fn destroy_folder(&mut self, id: &RemoteMailboxId) {
        self.emails.retain_mut(|e| {
            e.mailboxes.retain(|m| m != id);
            !e.mailboxes.is_empty()
        });
        self.mailboxes.retain(|m| &m.id != id);
    }

    fn email(&self, id: &str) -> &EmailSummary {
        self.emails.iter().find(|e| e.id.0 == id).unwrap()
    }

    fn seen(&self, id: &str) -> bool {
        self.email(id)
            .keywords
            .contains(&Keyword::new(Keyword::SEEN))
    }

    /// For a read: fails while the network is down.
    fn read(&self) -> Result<(), MailError> {
        match self.net {
            Net::Down => Err(MailError::Network("down".into())),
            _ => Ok(()),
        }
    }

    /// For a write, called before the server acts. `Err` means the request
    /// never arrived. `Ok(true)` means the answer will be lost after the
    /// server applied the write.
    fn write(&mut self) -> Result<bool, MailError> {
        match self.net {
            Net::Down => Err(MailError::Network("down".into())),
            Net::Up => {
                self.requests += 1;
                Ok(false)
            }
            Net::LoseResponses(n) => {
                self.requests += 1;
                self.net = if n <= 1 {
                    Net::Up
                } else {
                    Net::LoseResponses(n - 1)
                };
                Ok(true)
            }
        }
    }

    fn answer<T>(lost: bool, value: T) -> Result<T, MailError> {
        if lost {
            Err(MailError::Network("lost".into()))
        } else {
            Ok(value)
        }
    }

    fn next(&mut self) -> u32 {
        self.serial += 1;
        self.serial
    }
}

impl MailBackend for Server {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        self.read()?;
        let mut list = self.mailboxes.clone();
        for m in &mut list {
            let inside = self.emails.iter().filter(|e| e.mailboxes.contains(&m.id));
            let (total, unread) = inside.fold((0, 0), |(t, u), e| {
                let seen = e.keywords.contains(&Keyword::new(Keyword::SEEN));
                (t + 1, u + u32::from(!seen))
            });
            m.total_emails = Some(total);
            m.unread_emails = Some(unread);
        }
        Ok(list)
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        self.read()?;
        let mut emails: Vec<_> = self
            .emails
            .iter()
            .filter(|e| e.mailboxes.contains(mailbox))
            .cloned()
            .collect();
        emails.truncate(page.limit as usize);
        Ok(EmailPage {
            emails,
            next: None,
            total: None,
        })
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        self.read()?;
        Ok(self
            .emails
            .iter()
            .filter(|e| ids.contains(&e.id))
            .cloned()
            .collect())
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        self.read()?;
        Ok(SyncToken(self.state.to_string()))
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        self.read()?;
        self.state += 1;
        Ok(ChangesOutcome::Changes(Changes {
            created: Vec::new(),
            updated: self.emails.iter().map(|e| e.id.clone()).collect(),
            removed: Removed::Listed(Vec::new()),
            new_state: SyncToken(self.state.to_string()),
        }))
    }
}

impl MailChanges for Server {
    async fn change_email(
        &mut self,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        let lost = self.write()?;
        // A change to an email that is already gone answers not-found, as
        // a repeated destroy would.
        let Some(index) = self.emails.iter().position(|e| &e.id == email) else {
            return Err(MailError::NotFound);
        };
        let e = &mut self.emails[index];
        let mut boxes: BTreeSet<_> = e.mailboxes.iter().cloned().collect();
        if change.apply(&mut e.keywords, &mut boxes) {
            e.mailboxes = boxes.into_iter().collect();
        } else {
            self.emails.remove(index);
        }
        Self::answer(lost, ())
    }

    async fn create_folder(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailbox, MailError> {
        let lost = self.write()?;
        // As a real server does, a second folder with the same parent and
        // name is refused.
        if self
            .mailboxes
            .iter()
            .any(|m| m.parent.as_ref() == parent && m.name.eq_ignore_ascii_case(name))
        {
            return Err(MailError::Rejected("alreadyExists".into()));
        }
        let n = self.next();
        let created = RemoteMailbox {
            access: None,
            id: RemoteMailboxId(format!("f{n}")),
            name: name.into(),
            parent: parent.cloned(),
            role: None,
            can_hold_emails: true,
            total_emails: Some(0),
            unread_emails: Some(0),
        };
        self.mailboxes.push(created.clone());
        Self::answer(lost, created)
    }

    async fn change_folder(&mut self, change: &MailboxChange) -> Result<(), MailError> {
        let lost = self.write()?;
        if self.refuse_folders {
            return Err(MailError::Rejected("forbidden".into()));
        }
        self.apply_folder_change(change)?;
        Self::answer(lost, ())
    }
}

impl Server {
    fn apply_folder_change(&mut self, change: &MailboxChange) -> Result<(), MailError> {
        match change {
            MailboxChange::Update {
                mailbox,
                name,
                parent,
            } => {
                let m = self
                    .mailboxes
                    .iter_mut()
                    .find(|m| &m.id == mailbox)
                    .ok_or(MailError::NotFound)?;
                m.name.clone_from(name);
                m.parent.clone_from(parent);
            }
            MailboxChange::Destroy { mailboxes, .. } => {
                for m in mailboxes {
                    self.destroy_folder(m);
                }
            }
            MailboxChange::MarkRead { mailbox, before } => {
                for e in &mut self.emails {
                    if e.mailboxes.contains(mailbox) && e.received_at.is_some_and(|t| t < *before) {
                        e.keywords.insert(Keyword::new(Keyword::SEEN));
                    }
                }
            }
            MailboxChange::Empty {
                mailbox,
                before,
                children,
                ..
            } => {
                self.emails.retain_mut(|e| {
                    if e.mailboxes.contains(mailbox) && e.received_at.is_some_and(|t| t < *before) {
                        e.mailboxes.retain(|m| m != mailbox);
                    }
                    !e.mailboxes.is_empty()
                });
                for m in children {
                    self.destroy_folder(m);
                }
            }
            MailboxChange::Share {
                mailbox,
                principal,
                rights,
            } => {
                let m = self
                    .mailboxes
                    .iter_mut()
                    .find(|m| &m.id == mailbox)
                    .ok_or(MailError::NotFound)?;
                let access = m
                    .access
                    .get_or_insert_with(nomailer_core::share::MailboxAccess::full);
                nomailer_core::share::apply_share(access, principal, rights.as_ref());
            }
        }
        Ok(())
    }
}

impl AutoReplies for Server {
    fn auto_replies_supported(&self) -> bool {
        true
    }

    async fn get_auto_replies(&mut self) -> Result<AutoReplySettings, MailError> {
        self.read()?;
        Ok(self.auto_replies.clone())
    }

    async fn set_auto_replies(&mut self, settings: &AutoReplySettings) -> Result<(), MailError> {
        let lost = self.write()?;
        self.auto_replies = settings.clone();
        Self::answer(lost, ())
    }
}

// Rules are not exercised here; the defaults report no Sieve support.
impl SieveScripts for Server {}

impl MailSubmission for Server {
    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        self.read()?;
        Ok(vec![RemoteIdentity {
            id: RemoteIdentityId("i1".into()),
            name: Some("Alice".into()),
            email: "alice@example.test".into(),
            text_signature: self.signature.0.clone(),
            html_signature: self.signature.1.clone(),
        }])
    }

    async fn set_identity_signature(
        &mut self,
        _id: &RemoteIdentityId,
        text: &str,
        html: &str,
    ) -> Result<(), MailError> {
        let lost = self.write()?;
        self.signature = (text.into(), html.into());
        Self::answer(lost, ())
    }

    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        self.read()?;
        let n = self.next();
        Ok(WriteCheckpoint(format!("c{n}")))
    }

    async fn save_draft(
        &mut self,
        message: &OutgoingMessage,
        _folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let lost = self.write()?;
        let attachments = message
            .attachments
            .iter()
            .map(|a| (a.name.clone(), a.data.clone()))
            .collect();
        // The backend contract: a save that knows an earlier copy, or that
        // may have created one, replaces it instead of adding another.
        let may_exist = earlier.known.is_some() || earlier.unconfirmed_since.is_some();
        let existing = self
            .drafts
            .iter_mut()
            .find(|d| may_exist && d.message_id == message.message_id);
        match existing {
            Some(d) => d.attachments = attachments,
            None => self.drafts.push(HeldDraft {
                message_id: message.message_id.clone(),
                attachments,
            }),
        }
        let n = self.next();
        Self::answer(
            lost,
            WriteOutcome {
                remote_id: Some(RemoteEmailId(format!("d{n}"))),
                checkpoint: WriteCheckpoint(format!("c{n}")),
                already_sent: false,
            },
        )
    }

    async fn send(
        &mut self,
        message: &OutgoingMessage,
        _folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let lost = self.write()?;
        let n = self.next();
        let outcome = WriteOutcome {
            remote_id: None,
            checkpoint: WriteCheckpoint(format!("c{n}")),
            already_sent: false,
        };
        if earlier.unconfirmed_since.is_some() && self.sent.contains(&message.message_id) {
            return Self::answer(
                lost,
                WriteOutcome {
                    already_sent: true,
                    ..outcome
                },
            );
        }
        self.sent.push(message.message_id.clone());
        self.drafts.retain(|d| d.message_id != message.message_id);
        Self::answer(lost, outcome)
    }

    async fn discard_draft(
        &mut self,
        message_id: &str,
        _earlier: Earlier<'_>,
    ) -> Result<(), MailError> {
        let lost = self.write()?;
        self.drafts.retain(|d| d.message_id != message_id);
        Self::answer(lost, ())
    }
}

struct Env {
    store: SqliteStore,
    clock: TestClock,
    random: Counter,
    account: AccountId,
}

/// A synced account, as the app has it after the first sync.
fn env_with(store: SqliteStore, server: &mut Server) -> Env {
    let account = store
        .create_account(&NewAccount {
            name: "alice".into(),
            session_url: "https://mail.example.test/jmap/session".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    now(sync_account(server, &store, account)).unwrap();
    now(queue::sync_identities(server, &store, account)).unwrap();
    now(queue::sync_auto_replies(server, &store, account)).unwrap();
    reopen(store, account)
}

fn reopen(store: SqliteStore, account: AccountId) -> Env {
    Env {
        store,
        clock: TestClock(Cell::new(1_000_000)),
        random: Counter(Cell::new(0)),
        account,
    }
}

impl Env {
    fn email(&self, remote: &str) -> EmailId {
        let ids = [RemoteEmailId(remote.into())];
        self.store.emails_by_remote(self.account, &ids).unwrap()[0].id
    }

    fn mailbox(&self, remote: &str) -> MailboxId {
        self.store
            .mailboxes(self.account)
            .unwrap()
            .into_iter()
            .find(|m| m.remote_id.0 == remote)
            .unwrap()
            .id
    }

    fn seen(&self, remote: &str) -> bool {
        let ids = [RemoteEmailId(remote.into())];
        self.store.emails_by_remote(self.account, &ids).unwrap()[0]
            .keywords
            .iter()
            .any(|k| k.as_str() == Keyword::SEEN)
    }

    fn boxes(&self, remote: &str) -> Vec<String> {
        self.store
            .email_mailboxes(self.email(remote))
            .unwrap()
            .into_iter()
            .map(|m| m.0)
            .collect()
    }

    fn pending(&self) -> usize {
        self.store.operations(self.account).unwrap().len()
    }

    fn draft(&self, subject: &str) -> DraftId {
        let id = queue::create_draft(&self.store, &self.random, &self.clock, self.account).unwrap();
        queue::save_draft(&self.store, &self.clock, id, self.content(subject)).unwrap();
        id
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
            body_html: "<p>Hi</p>".into(),
            receipts: Default::default(),
        }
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

    /// Runs the queue until it is empty, waiting out every backoff; fails
    /// the test if it does not drain.
    fn drain(&self, server: &mut Server) {
        if server.net == Net::Down {
            server.net = Net::Up;
        }
        for _ in 0..20 {
            if self.pending() == 0 {
                return;
            }
            self.run(server);
            self.clock.advance(300);
        }
        panic!(
            "the queue did not drain: {:?}",
            self.store.operations(self.account).unwrap()
        );
    }
}

struct TempDb(PathBuf);

impl TempDb {
    fn new(name: &str) -> Self {
        let path = std::env::temp_dir().join(format!(
            "nomailer-offline-{name}-{}.sqlite3",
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

fn memory(server: &mut Server) -> Env {
    env_with(SqliteStore::open_in_memory().unwrap(), server)
}

const BOTH: [Net; 2] = [Net::Down, Net::LoseResponses(1)];

// ---- email changes ----

#[test]
fn an_address_in_a_message_starts_a_draft_of_its_account() {
    let mut server = Server::new();
    let env = memory(&mut server);
    let email = env.email("e1");
    let make = |address: &str| {
        queue::create_address_draft(
            &env.store,
            &env.random,
            &env.clock,
            queue::AddressIn::Email(email),
            address,
        )
    };
    let id = make(
        "mailto:ann@example.test?cc=bob@example.test&bcc=eve@example.test&attach=/etc/hosts\
         &subject=Hi%0D%0ABcc:%20eve@example.test&body=%3Cimg%20src=x%3E%0A%0ATwo",
    )
    .unwrap();
    let draft = env.store.draft(id).unwrap().unwrap();
    assert_eq!(draft.account, env.account);
    let content = draft.content;
    assert!(content.identity.is_some());
    assert_eq!(content.to.len(), 1);
    assert_eq!(content.to[0].email, "ann@example.test");
    assert_eq!(content.cc[0].email, "bob@example.test");
    assert!(content.bcc.is_empty());
    assert_eq!(content.subject, "Hi  Bcc: eve@example.test");
    assert_eq!(content.body_html, "<p>&lt;img src=x&gt;</p><p>Two</p>");
    // Nothing goes to the server until the composer saves or sends it.
    assert_eq!(env.pending(), 0);
    // An address without anything valid still starts a message.
    assert!(make("mailto:nobody").is_ok());
    assert!(make("https://example.test/").is_err());
}

#[test]
fn read_state_and_flags_survive_a_failing_network() {
    for net in BOTH {
        let mut server = Server::new();
        let env = memory(&mut server);
        queue::set_keyword(&env.store, &env.clock, env.email("e1"), Keyword::SEEN, true).unwrap();
        queue::set_keyword(&env.store, &env.clock, env.email("e2"), "$flagged", true).unwrap();
        server.net = net;
        let report = env.run(&mut server);
        assert_eq!(report.rolled_back, 0, "{net:?}");
        // The user's action stays visible and queued while the network fails.
        assert!(env.seen("e1"), "{net:?}");
        assert!(env.pending() > 0, "{net:?}");
        env.drain(&mut server);
        assert!(server.seen("e1"), "{net:?}");
        assert!(env.seen("e1"), "{net:?}");
        assert!(
            server
                .email("e2")
                .keywords
                .contains(&Keyword::new("$flagged")),
            "{net:?}"
        );
    }
}

#[test]
fn unread_after_read_keeps_the_last_action_when_the_network_flaps() {
    for net in BOTH {
        let mut server = Server::new();
        let env = memory(&mut server);
        let e1 = env.email("e1");
        queue::set_keyword(&env.store, &env.clock, e1, Keyword::SEEN, true).unwrap();
        queue::set_keyword(&env.store, &env.clock, e1, Keyword::SEEN, false).unwrap();
        server.net = net;
        env.run(&mut server);
        assert!(!env.seen("e1"), "{net:?}");
        env.drain(&mut server);
        assert!(!server.seen("e1"), "{net:?}");
        assert!(!env.seen("e1"), "{net:?}");
    }
}

#[test]
fn move_and_delete_survive_a_failing_network() {
    for net in BOTH {
        let mut server = Server::new();
        let env = memory(&mut server);
        let archive = env.mailbox("archive");
        let inbox = env.mailbox("inbox");
        queue::move_email(
            &env.store,
            &env.clock,
            env.email("e1"),
            Some(inbox),
            archive,
        )
        .unwrap();
        queue::delete_email(&env.store, &env.clock, env.email("e3")).unwrap();
        server.net = net;
        env.run(&mut server);
        assert_eq!(env.boxes("e1"), ["archive"], "{net:?}");
        assert_eq!(env.boxes("e3"), ["trash"], "{net:?}");
        env.drain(&mut server);
        assert_eq!(
            server.email("e1").mailboxes,
            [RemoteMailboxId("archive".into())]
        );
        assert_eq!(
            server.email("e3").mailboxes,
            [RemoteMailboxId("trash".into())]
        );
        assert_eq!(env.boxes("e1"), ["archive"], "{net:?}");
    }
}

#[test]
fn permanent_delete_survives_a_lost_response() {
    // The retry of a destroy finds the email gone; that counts as done.
    let mut server = Server::new();
    let env = memory(&mut server);
    queue::delete_email(&env.store, &env.clock, env.email("e3")).unwrap();
    env.drain(&mut server);
    now(sync_account(&mut server, &env.store, env.account)).unwrap();
    queue::destroy_email(&env.store, &env.clock, env.email("e3")).unwrap();
    server.net = Net::LoseResponses(1);
    let report = env.run(&mut server);
    assert_eq!(report.deferred, 1);
    env.drain(&mut server);
    assert!(server.emails.iter().all(|e| e.id.0 != "e3"));
    assert_eq!(server.requests, 3);
    assert_eq!(env.pending(), 0);
}

#[test]
fn conversation_actions_survive_a_failing_network() {
    for net in BOTH {
        let mut server = Server::new();
        let env = memory(&mut server);
        let inbox = env.mailbox("inbox");
        let archive = env.mailbox("archive");
        let e1 = env.email("e1");
        let n =
            queue::set_conversation_keyword(&env.store, &env.clock, e1, inbox, Keyword::SEEN, true)
                .unwrap();
        assert_eq!(n, 2);
        queue::move_conversation(&env.store, &env.clock, e1, inbox, archive).unwrap();
        queue::delete_conversation(&env.store, &env.clock, env.email("e3"), inbox).unwrap();
        server.net = net;
        env.run(&mut server);
        assert!(env.seen("e1") && env.seen("e2"), "{net:?}");
        assert_eq!(env.boxes("e2"), ["archive"], "{net:?}");
        env.drain(&mut server);
        for id in ["e1", "e2"] {
            assert!(server.seen(id), "{net:?}");
            assert_eq!(
                server.email(id).mailboxes,
                [RemoteMailboxId("archive".into())]
            );
        }
        assert_eq!(
            server.email("e3").mailboxes,
            [RemoteMailboxId("trash".into())]
        );
    }
}

// ---- folders ----

#[test]
fn a_new_folder_and_mail_moved_into_it_survive_a_failing_network() {
    // A lost answer to the creation used to be retried as a second create,
    // which the server refused as a duplicate: the folder and the move into
    // it were undone although the folder existed on the server.
    for net in [Net::Down, Net::LoseResponses(1), Net::LoseResponses(2)] {
        let mut server = Server::new();
        let env = memory(&mut server);
        let inbox = env.mailbox("inbox");
        let folder =
            queue::create_mailbox(&env.store, &env.clock, env.account, "Vendors", None).unwrap();
        queue::move_email(
            &env.store,
            &env.clock,
            env.email("e1"),
            Some(inbox),
            folder.id,
        )
        .unwrap();
        server.net = net;
        let report = env.run(&mut server);
        assert_eq!(report.rolled_back, 0, "{net:?}");
        // The folder and the moved mail stay as the user left them.
        assert!(env.store.mailbox(folder.id).unwrap().is_some(), "{net:?}");
        assert_eq!(
            env.boxes("e1"),
            std::slice::from_ref(&folder.remote_id.0),
            "{net:?}"
        );
        env.drain(&mut server);
        let created: Vec<_> = server
            .mailboxes
            .iter()
            .filter(|m| m.name == "Vendors")
            .collect();
        assert_eq!(created.len(), 1, "{net:?}");
        let id = created[0].id.clone();
        assert_eq!(
            server.email("e1").mailboxes,
            std::slice::from_ref(&id),
            "{net:?}"
        );
        let stored = env.store.mailbox(folder.id).unwrap().unwrap();
        assert_eq!(stored.remote_id, id, "{net:?}");
        assert_eq!(env.boxes("e1"), std::slice::from_ref(&id.0), "{net:?}");
        assert!(
            queue::failed_changes(&env.store, env.account)
                .unwrap()
                .is_empty(),
            "{net:?}"
        );
    }
}

#[test]
fn folder_changes_survive_a_failing_network() {
    // Card p4-19: rename, move, delete into Deleted Items, delete for good,
    // mark all as read and empty, each with the request lost before it
    // reached the server and with the answer lost after.
    for net in [Net::Down, Net::LoseResponses(1), Net::LoseResponses(3)] {
        let mut server = Server::new().with_folders();
        let env = memory(&mut server);
        let projects = env.mailbox("projects");
        let child = env.mailbox("y2027");
        let archive = env.mailbox("archive");
        housekeeping::rename_mailbox(&env.store, &env.clock, projects, "Clients").unwrap();
        housekeeping::move_mailbox(&env.store, &env.clock, child, Some(archive)).unwrap();
        housekeeping::mark_mailbox_read(&env.store, &env.clock, env.mailbox("inbox")).unwrap();
        housekeeping::empty_mailbox(&env.store, &env.clock, env.mailbox("junk")).unwrap();
        assert_eq!(
            housekeeping::delete_mailbox(&env.store, &env.clock, projects).unwrap(),
            housekeeping::FolderDeletion::ToDeletedItems
        );
        server.net = net;
        let report = env.run(&mut server);
        assert_eq!(report.rolled_back, 0, "{net:?}");
        // The user's changes stay visible while the network fails.
        let local = env.store.mailbox(projects).unwrap().unwrap();
        assert_eq!(local.name, "Clients", "{net:?}");
        assert_eq!(local.parent.as_ref().map(|p| p.0.as_str()), Some("trash"));
        assert_eq!(
            env.store.mailbox(child).unwrap().unwrap().parent,
            Some(RemoteMailboxId("archive".into()))
        );
        assert!(env.seen("e1") && env.seen("e3"), "{net:?}");
        assert!(
            env.store
                .emails_by_remote(env.account, &[RemoteEmailId("j1".into())])
                .unwrap()
                .is_empty()
        );
        // A sync while the changes wait does not undo them.
        if net != Net::Down {
            server.net = Net::Up;
            now(sync_account(&mut server, &env.store, env.account)).unwrap();
            assert_eq!(
                env.store.mailbox(projects).unwrap().unwrap().name,
                "Clients"
            );
        }
        env.drain(&mut server);
        let p = server.folder("projects").unwrap();
        assert_eq!(
            (p.name.as_str(), p.parent.as_ref().map(|x| x.0.as_str())),
            ("Clients", Some("trash")),
            "{net:?}"
        );
        assert_eq!(
            server.folder("y2027").unwrap().parent,
            Some(RemoteMailboxId("archive".into()))
        );
        assert!(server.seen("e1") && server.seen("e2") && server.seen("e3") && server.seen("p3"));
        assert!(!server.seen("p1"), "{net:?}: only the Inbox was marked");
        assert!(server.emails.iter().all(|e| e.id.0 != "j1"), "{net:?}");
        assert!(
            queue::failed_changes(&env.store, env.account)
                .unwrap()
                .is_empty()
        );

        // Now for good: the folder is in Deleted Items.
        now(sync_account(&mut server, &env.store, env.account)).unwrap();
        assert_eq!(
            housekeeping::deletion(&env.store, projects).unwrap(),
            housekeeping::FolderDeletion::Permanently
        );
        housekeeping::delete_mailbox(&env.store, &env.clock, projects).unwrap();
        assert!(env.store.mailbox(projects).unwrap().is_none());
        // p3 is also in the Inbox and stays; p1 was only in the folder.
        assert_eq!(env.boxes("p3"), ["inbox"], "{net:?}");
        server.net = net;
        env.run(&mut server);
        env.drain(&mut server);
        assert!(server.folder("projects").is_none(), "{net:?}");
        assert!(server.emails.iter().all(|e| e.id.0 != "p1"), "{net:?}");
        assert_eq!(
            server.email("p3").mailboxes,
            [RemoteMailboxId("inbox".into())]
        );
        now(sync_account(&mut server, &env.store, env.account)).unwrap();
        assert!(env.store.mailbox(projects).unwrap().is_none(), "{net:?}");
    }
}

#[test]
fn a_refused_folder_change_is_undone_and_listed() {
    let mut server = Server::new().with_folders();
    let env = memory(&mut server);
    let projects = env.mailbox("projects");
    housekeeping::rename_mailbox(&env.store, &env.clock, projects, "Clients").unwrap();
    housekeeping::delete_mailbox(&env.store, &env.clock, env.mailbox("y2027")).unwrap();
    server.refuse_folders = true;
    let report = env.run(&mut server);
    assert_eq!(report.rolled_back, 2);
    // The server's state wins again.
    assert_eq!(
        env.store.mailbox(projects).unwrap().unwrap().name,
        "projects"
    );
    assert_eq!(
        env.store
            .mailbox(env.mailbox("y2027"))
            .unwrap()
            .unwrap()
            .parent,
        Some(RemoteMailboxId("projects".into()))
    );
    let failed = queue::failed_changes(&env.store, env.account).unwrap();
    let actions: Vec<_> = failed
        .iter()
        .map(|f| (f.action, f.subject.clone()))
        .collect();
    assert_eq!(
        actions,
        [
            ("Rename folder", Some("Clients".to_owned())),
            ("Delete folder", Some("y2027".to_owned()))
        ]
    );
    // Retry makes the change again once the server accepts it.
    server.refuse_folders = false;
    queue::retry_change(&env.store, &env.clock, env.account, failed[0].operation).unwrap();
    queue::dismiss_change(&env.store, env.account, failed[1].operation).unwrap();
    env.drain(&mut server);
    assert_eq!(server.folder("projects").unwrap().name, "Clients");
}

#[test]
fn junk_and_not_junk_survive_a_failing_network() {
    for net in BOTH {
        let mut server = Server::new().with_folders();
        let env = memory(&mut server);
        let inbox = env.mailbox("inbox");
        housekeeping::mark_junk(&env.store, &env.clock, env.email("e1"), Some(inbox), true)
            .unwrap();
        // p3 is in Projects and the Inbox; from Projects it leaves only that.
        housekeeping::mark_junk(
            &env.store,
            &env.clock,
            env.email("p3"),
            Some(env.mailbox("projects")),
            true,
        )
        .unwrap();
        housekeeping::mark_junk(&env.store, &env.clock, env.email("j1"), None, false).unwrap();
        server.net = net;
        env.run(&mut server);
        assert_eq!(env.boxes("e1"), ["junk"], "{net:?}");
        assert_eq!(env.boxes("p3"), ["inbox", "junk"], "{net:?}");
        assert_eq!(env.boxes("j1"), ["inbox"], "{net:?}");
        env.drain(&mut server);
        let has = |id: &str, k: &str| server.email(id).keywords.contains(&Keyword::new(k));
        assert!(has("e1", "$junk") && !has("e1", "$notjunk"), "{net:?}");
        assert!(has("j1", "$notjunk") && !has("j1", "$junk"), "{net:?}");
        assert_eq!(
            server.email("e1").mailboxes,
            [RemoteMailboxId("junk".into())]
        );
        assert_eq!(
            server.email("j1").mailboxes,
            [RemoteMailboxId("inbox".into())]
        );
    }
}

#[test]
fn standard_folders_are_protected() {
    let mut server = Server::new().with_folders();
    let env = memory(&mut server);
    let inbox = env.mailbox("inbox");
    let projects = env.mailbox("projects");
    assert!(housekeeping::rename_mailbox(&env.store, &env.clock, inbox, "In").is_err());
    assert!(housekeeping::delete_mailbox(&env.store, &env.clock, inbox).is_err());
    assert!(housekeeping::move_mailbox(&env.store, &env.clock, inbox, Some(projects)).is_err());
    // Not into itself or a folder under it; not onto a sibling's name.
    let child = env.mailbox("y2027");
    assert!(housekeeping::move_mailbox(&env.store, &env.clock, projects, Some(child)).is_err());
    // A sibling's name, compared without regard to case.
    assert!(housekeeping::rename_mailbox(&env.store, &env.clock, projects, "JUNK").is_err());
    assert!(housekeeping::rename_mailbox(&env.store, &env.clock, projects, "Clients").is_ok());
    assert!(housekeeping::move_mailbox(&env.store, &env.clock, child, None).is_ok());
    assert!(housekeeping::rename_mailbox(&env.store, &env.clock, child, "junk").is_err());
    // Only Deleted Items and Junk can be emptied.
    assert!(housekeeping::empty_mailbox(&env.store, &env.clock, inbox).is_err());
    assert_eq!(env.pending(), 2);
}

// ---- drafts, attachments, send ----

#[test]
fn a_draft_save_with_attachments_is_not_duplicated_by_a_lost_response() {
    for (net, saves) in [(Net::Down, 1), (Net::LoseResponses(1), 1)] {
        let mut server = Server::new();
        let env = memory(&mut server);
        let draft = env.draft("Plans");
        queue::add_attachment(&env.store, &env.clock, draft, "a.txt", b"data").unwrap();
        server.net = net;
        env.run(&mut server);
        // The draft and its attachment are still held locally.
        assert!(env.store.draft(draft).unwrap().is_some(), "{net:?}");
        assert_eq!(queue::attachments(&env.store, draft).unwrap().len(), 1);
        env.drain(&mut server);
        assert_eq!(server.drafts.len(), saves, "{net:?}");
        assert_eq!(
            server.drafts[0].attachments,
            [("a.txt".to_owned(), b"data".to_vec())],
            "{net:?}"
        );
    }
}

#[test]
fn a_send_goes_out_once_whatever_the_network_does() {
    for net in [Net::Down, Net::LoseResponses(1), Net::LoseResponses(2)] {
        let mut server = Server::new();
        let env = memory(&mut server);
        let draft = env.draft("Contract");
        queue::add_attachment(&env.store, &env.clock, draft, "c.pdf", b"pdf").unwrap();
        env.drain(&mut server);
        queue::send_draft(&env.store, &env.clock, draft, env.content("Contract")).unwrap();
        server.net = net;
        env.run(&mut server);
        // Waiting in the outbox, not lost.
        assert!(env.store.draft(draft).unwrap().is_some(), "{net:?}");
        env.drain(&mut server);
        assert_eq!(server.sent.len(), 1, "{net:?}");
        assert!(env.store.draft(draft).unwrap().is_none(), "{net:?}");
        assert!(
            server.drafts.is_empty(),
            "{net:?}: a draft copy is left behind"
        );
    }
}

#[test]
fn discarding_a_draft_survives_a_failing_network() {
    for net in BOTH {
        let mut server = Server::new();
        let env = memory(&mut server);
        let draft = env.draft("Scratch");
        env.drain(&mut server);
        assert_eq!(server.drafts.len(), 1);
        queue::discard_draft(&env.store, &env.clock, draft).unwrap();
        server.net = net;
        env.run(&mut server);
        assert!(env.store.draft(draft).unwrap().is_none(), "{net:?}");
        env.drain(&mut server);
        assert!(server.drafts.is_empty(), "{net:?}");
    }
}

// ---- settings ----

#[test]
fn automatic_replies_and_signatures_survive_a_failing_network() {
    for net in BOTH {
        let mut server = Server::new();
        let env = memory(&mut server);
        let settings = AutoReplySettings {
            enabled: true,
            from: None,
            until: None,
            subject: Some("Away".into()),
            text: Some("Back soon.".into()),
            html: None,
        };
        queue::save_auto_replies(&env.store, &env.clock, env.account, settings.clone()).unwrap();
        let identity = env.store.identities(env.account).unwrap()[0].id;
        queue::save_signature(
            &env.store,
            &env.clock,
            env.account,
            identity,
            "<p>Alice</p>",
            None,
        )
        .unwrap();
        server.net = net;
        let report = env.run(&mut server);
        assert_eq!(report.rolled_back, 0, "{net:?}");
        // Still what the user saved, and still marked as waiting.
        let view = queue::auto_replies(&env.store, env.account).unwrap();
        assert_eq!(view.settings, settings, "{net:?}");
        assert!(view.pending, "{net:?}");
        assert!(
            !queue::signatures(&env.store, env.account)
                .unwrap()
                .pending
                .is_empty()
        );
        env.drain(&mut server);
        assert_eq!(server.auto_replies, settings, "{net:?}");
        assert!(server.signature.1.contains("Alice"), "{net:?}");
        assert_eq!(
            env.store.identities(env.account).unwrap()[0].html_signature,
            server.signature.1
        );
    }
}

// ---- restart with a non-empty queue ----

#[test]
fn every_kind_of_operation_survives_a_restart() {
    let db = TempDb::new("restart");
    let mut server = Server::new().with_folders();
    let (account, draft_send) = {
        let env = env_with(SqliteStore::open(&db.0).unwrap(), &mut server);
        let inbox = env.mailbox("inbox");
        let archive = env.mailbox("archive");
        queue::set_keyword(&env.store, &env.clock, env.email("e1"), Keyword::SEEN, true).unwrap();
        queue::move_conversation(&env.store, &env.clock, env.email("e2"), inbox, archive).unwrap();
        queue::delete_email(&env.store, &env.clock, env.email("e3")).unwrap();
        let saving = env.draft("Saved");
        queue::add_attachment(&env.store, &env.clock, saving, "s.txt", b"s").unwrap();
        let sending = env.draft("Sent");
        env.drain(&mut server);
        // Everything above is now on the server; queue the rest offline.
        // The send comes first, so the lost response hits it.
        server.net = Net::Down;
        queue::send_draft(&env.store, &env.clock, sending, env.content("Sent")).unwrap();
        queue::set_keyword(
            &env.store,
            &env.clock,
            env.email("e1"),
            Keyword::SEEN,
            false,
        )
        .unwrap();
        queue::set_keyword(&env.store, &env.clock, env.email("e1"), "$flagged", true).unwrap();
        let identity = env.store.identities(env.account).unwrap()[0].id;
        queue::save_signature(
            &env.store,
            &env.clock,
            env.account,
            identity,
            "<p>Sig</p>",
            None,
        )
        .unwrap();
        let away = AutoReplySettings {
            enabled: true,
            subject: Some("Away".into()),
            text: Some("Back soon.".into()),
            ..AutoReplySettings::default()
        };
        queue::save_auto_replies(&env.store, &env.clock, env.account, away).unwrap();
        // Folder changes (card p4-19).
        housekeeping::rename_mailbox(&env.store, &env.clock, env.mailbox("projects"), "Clients")
            .unwrap();
        housekeeping::mark_mailbox_read(&env.store, &env.clock, env.mailbox("y2027")).unwrap();
        housekeeping::empty_mailbox(&env.store, &env.clock, env.mailbox("junk")).unwrap();
        env.run(&mut server);
        assert!(env.pending() >= 8);
        // The network returns; the send reaches the server but its response
        // is lost, and the app dies during the next attempt.
        server.net = Net::LoseResponses(1);
        env.clock.advance(300);
        assert_eq!(env.run(&mut server).deferred, 1);
        assert_eq!(server.sent.len(), 1);
        env.clock.advance(300);
        let send_op = env
            .store
            .operations(env.account)
            .unwrap()
            .into_iter()
            .find(|o| matches!(o.kind, nomailer_core::model::OperationKind::Send(_)))
            .unwrap();
        assert!(env.store.begin_attempt(send_op.id).unwrap());
        (env.account, sending)
    };
    server.net = Net::Up;
    let env = reopen(SqliteStore::open(&db.0).unwrap(), account);
    env.store.reset_in_flight().unwrap();
    // The user's actions are all still shown.
    assert!(!env.seen("e1"));
    assert!(env.store.draft(draft_send).unwrap().is_some());
    env.clock.advance(3600);
    env.drain(&mut server);
    assert_eq!(server.sent.len(), 1, "the send went out twice");
    assert!(env.store.draft(draft_send).unwrap().is_none());
    assert!(!server.seen("e1"));
    assert!(
        server
            .email("e1")
            .keywords
            .contains(&Keyword::new("$flagged"))
    );
    assert!(server.signature.1.contains("Sig"));
    assert!(server.auto_replies.enabled);
    assert_eq!(server.folder("projects").unwrap().name, "Clients");
    assert!(server.seen("p2"));
    assert!(server.emails.iter().all(|e| e.id.0 != "j1"));
    assert_eq!(server.emails.iter().filter(|e| e.id.0 == "e3").count(), 1);
    assert_eq!(server.drafts.len(), 1, "the saved draft appears once");
}

// ---- shares (cards p4-16, p4-17) ---------------------------------------------

fn shares_of(env: &Env, mailbox: MailboxId) -> nomailer_core::share::ShareWith {
    env.store
        .mailbox(mailbox)
        .unwrap()
        .unwrap()
        .access
        .and_then(|a| a.share_with)
        .unwrap_or_default()
}

#[test]
fn folder_shares_survive_a_failing_network() {
    use nomailer_core::share::{self, MailboxAccess, SharePreset, ShareTarget};
    let editor = share::preset_rights(ShareTarget::Mailbox, SharePreset::Editor);
    let reviewer = share::preset_rights(ShareTarget::Mailbox, SharePreset::Reviewer);
    for net in [Net::Down, Net::LoseResponses(1), Net::LoseResponses(3)] {
        let mut server = Server::new().with_folders();
        for m in &mut server.mailboxes {
            m.access = Some(MailboxAccess::full());
        }
        let env = memory(&mut server);
        let projects = env.mailbox("projects");
        share::share_mailbox(&env.store, &env.clock, projects, "g", Some(&reviewer)).unwrap();
        share::share_mailbox(&env.store, &env.clock, projects, "k", Some(&reviewer)).unwrap();
        // Changed and removed again before anything was sent.
        share::share_mailbox(&env.store, &env.clock, projects, "g", Some(&editor)).unwrap();
        share::share_mailbox(&env.store, &env.clock, projects, "k", None).unwrap();
        server.net = net;
        let report = env.run(&mut server);
        assert_eq!(report.rolled_back, 0, "{net:?}");
        // The user's shares stay visible while the network fails.
        let local = shares_of(&env, projects);
        assert_eq!(local.keys().collect::<Vec<_>>(), ["g"], "{net:?}");
        assert_eq!(local.get("g"), Some(&editor));
        // A sync while the changes wait does not undo them.
        if net != Net::Down {
            server.net = Net::Up;
            now(sync_account(&mut server, &env.store, env.account)).unwrap();
            assert_eq!(shares_of(&env, projects).get("g"), Some(&editor), "{net:?}");
        }
        env.drain(&mut server);
        let on_server = server
            .folder("projects")
            .unwrap()
            .access
            .clone()
            .and_then(|a| a.share_with)
            .unwrap_or_default();
        assert_eq!(on_server.keys().collect::<Vec<_>>(), ["g"], "{net:?}");
        assert_eq!(on_server.get("g"), Some(&editor), "{net:?}");
        assert!(
            queue::failed_changes(&env.store, env.account)
                .unwrap()
                .is_empty()
        );
        now(sync_account(&mut server, &env.store, env.account)).unwrap();
        assert_eq!(shares_of(&env, projects), on_server, "{net:?}");
    }
}

#[test]
fn a_refused_share_is_undone_and_listed() {
    use nomailer_core::share::{self, MailboxAccess, SharePreset, ShareTarget};
    let mut server = Server::new().with_folders();
    for m in &mut server.mailboxes {
        m.access = Some(MailboxAccess::full());
    }
    let env = memory(&mut server);
    let projects = env.mailbox("projects");
    let owner = share::preset_rights(ShareTarget::Mailbox, SharePreset::Owner);
    share::share_mailbox(&env.store, &env.clock, projects, "g", Some(&owner)).unwrap();
    server.refuse_folders = true;
    let report = env.run(&mut server);
    assert_eq!(report.rolled_back, 1);
    // The server's shares win again.
    assert!(shares_of(&env, projects).is_empty());
    let failed = queue::failed_changes(&env.store, env.account).unwrap();
    assert_eq!(
        failed
            .iter()
            .map(|f| (f.action, f.subject.clone()))
            .collect::<Vec<_>>(),
        [("Share folder", Some("projects".to_owned()))]
    );
}
