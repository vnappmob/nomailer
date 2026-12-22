//! Changes to emails, older pages and search (mail MVP slice 3): the core's
//! commands, queue and sync engine against the SQLite store and a backend
//! that keeps a small account in memory.

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailAddress, EmailChange, EmailPage, EmailSummary,
    Keyword, MailBackend, MailCapabilities, MailChanges, MailError, MailboxRole, PageRequest,
    RemoteEmailId, RemoteMailbox, RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, WriteCheckpoint,
    WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::model::{
    AccountId, EmailId, MailboxId, NewAccount, OperationState, SearchFilters,
};
use nomailer_core::queue::{self, QueueError};
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::{load_older, raw_message, sync_account};
use nomailer_core::{search, sync};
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

struct TestClock;

impl Clock for TestClock {
    fn now_unix_millis(&self) -> i64 {
        1_000_000
    }

    async fn sleep(&self, _duration: Duration) {}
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

fn summary(id: &str, mailboxes: &[&str], received_at: i64, subject: &str) -> EmailSummary {
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: mailboxes
            .iter()
            .map(|m| RemoteMailboxId((*m).into()))
            .collect(),
        message_id: None,
        thread_id: None,
        references: Vec::new(),
        subject: Some(subject.into()),
        from: vec![EmailAddress {
            name: Some("Nguyễn Văn An".into()),
            email: "an@example.org".into(),
        }],
        to: vec![EmailAddress {
            name: None,
            email: "alice@example.test".into(),
        }],
        received_at: Some(received_at),
        keywords: BTreeSet::new(),
        size: 10,
        preview: Some("preview text".into()),
        has_attachment: false,
    }
}

/// An account in memory. Changes are applied to it as a server would;
/// `refuse` and `get_fails` script failures.
struct Server {
    caps: MailCapabilities,
    mailboxes: Vec<RemoteMailbox>,
    emails: Vec<EmailSummary>,
    state: u32,
    refuse: RefCell<VecDeque<MailError>>,
    get_fails: bool,
    applied: Vec<(RemoteEmailId, EmailChange)>,
    /// Emails reported as updated by the next `changes` call.
    touched: Vec<RemoteEmailId>,
}

impl Server {
    fn new() -> Self {
        Self {
            caps: MailCapabilities {
                mailboxes: true,
                email_in_several_mailboxes: true,
                sync_scope: SyncScopeKind::Account,
                change_tracking: ChangeTracking::Exact,
                custom_keywords: true,
                stable_mailbox_ids: true,
                server_preview: true,
                server_threads: true,
                server_search: true,
                list_by_date: true,
                list_ids: false,
            },
            mailboxes: vec![
                mailbox("inbox", Some(MailboxRole::Inbox)),
                mailbox("archive", Some(MailboxRole::Archive)),
                mailbox("trash", Some(MailboxRole::Trash)),
                mailbox("project", None),
            ],
            emails: vec![
                summary("e1", &["inbox"], 100, "Quarterly report"),
                summary("e2", &["inbox", "project"], 200, "Project kickoff"),
                summary("e3", &["trash"], 50, "Old newsletter"),
            ],
            state: 1,
            refuse: RefCell::new(VecDeque::new()),
            get_fails: false,
            applied: Vec::new(),
            touched: Vec::new(),
        }
    }

    fn email(&self, id: &str) -> &EmailSummary {
        self.emails.iter().find(|e| e.id.0 == id).unwrap()
    }

    fn email_mut(&mut self, id: &str) -> &mut EmailSummary {
        self.emails.iter_mut().find(|e| e.id.0 == id).unwrap()
    }
}

impl MailBackend for Server {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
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
        let mut emails: Vec<_> = self
            .emails
            .iter()
            .filter(|e| e.mailboxes.contains(mailbox))
            .cloned()
            .collect();
        emails.sort_by_key(|e| std::cmp::Reverse(e.received_at));
        let more = emails.len() > page.limit as usize;
        emails.truncate(page.limit as usize);
        Ok(EmailPage {
            emails,
            next: more.then(|| nomailer_core::backend::mail::PageCursor("x".into())),
            total: None,
        })
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        if self.get_fails {
            return Err(MailError::Network("down".into()));
        }
        Ok(self
            .emails
            .iter()
            .filter(|e| ids.contains(&e.id))
            .cloned()
            .collect())
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Ok(
            b"Subject: x\r\nContent-Type: text/plain\r\n\r\nThe zanzibar budget is attached.\r\n"
                .to_vec(),
        )
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Ok(SyncToken(self.state.to_string()))
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        self.state += 1;
        let ids = std::mem::take(&mut self.touched);
        let (present, gone): (Vec<_>, Vec<_>) = ids
            .into_iter()
            .partition(|id| self.emails.iter().any(|e| &e.id == id));
        Ok(ChangesOutcome::Changes(Changes {
            created: Vec::new(),
            updated: present,
            removed: Removed::Listed(gone),
            new_state: SyncToken(self.state.to_string()),
        }))
    }

    async fn list_before(
        &mut self,
        mailbox: &RemoteMailboxId,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<EmailSummary>, MailError> {
        let mut emails: Vec<_> = self
            .emails
            .iter()
            .filter(|e| e.mailboxes.contains(mailbox))
            .filter(|e| before.is_none_or(|b| e.received_at.unwrap() <= b))
            .cloned()
            .collect();
        emails.sort_by_key(|e| std::cmp::Reverse(e.received_at));
        emails.truncate(limit as usize);
        Ok(emails)
    }

    async fn search(&mut self, text: &str, limit: u32) -> Result<Vec<EmailSummary>, MailError> {
        Ok(self
            .emails
            .iter()
            .filter(|e| e.subject.as_deref().unwrap().contains(text))
            .take(limit as usize)
            .cloned()
            .collect())
    }
}

impl MailChanges for Server {
    async fn change_email(
        &mut self,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        if let Some(e) = self.refuse.borrow_mut().pop_front() {
            return Err(e);
        }
        self.applied.push((email.clone(), change.clone()));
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
        Ok(())
    }

    async fn create_folder(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailbox, MailError> {
        self.make_folder(name, parent)
    }
}

impl Server {
    fn make_folder(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailbox, MailError> {
        if let Some(e) = self.refuse.borrow_mut().pop_front() {
            return Err(e);
        }
        let created = RemoteMailbox {
            id: RemoteMailboxId(format!("srv{}", self.mailboxes.len())),
            ..mailbox_named(name, parent)
        };
        self.mailboxes.push(created.clone());
        Ok(created)
    }
}

fn mailbox_named(name: &str, parent: Option<&RemoteMailboxId>) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(String::new()),
        name: name.into(),
        parent: parent.cloned(),
        role: None,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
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
    server: Server,
    account: AccountId,
}

impl Env {
    fn new() -> Self {
        Self::from_server(Server::new())
    }

    /// Three emails of one conversation: two in the Inbox (one also in
    /// `project`) and a reply in `archive`, plus the unrelated email in Trash.
    fn threaded() -> Self {
        let mut server = Server::new();
        server
            .emails
            .push(summary("e4", &["archive"], 300, "Re: Project kickoff"));
        for e in &mut server.emails {
            if ["e1", "e2", "e4"].contains(&e.id.0.as_str()) {
                e.thread_id = Some("t1".into());
            }
        }
        Self::from_server(server)
    }

    fn from_server(server: Server) -> Self {
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "alice@example.test".into(),
                session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
                username: "alice@example.test".into(),
            })
            .unwrap();
        let mut env = Self {
            store,
            server,
            account,
        };
        env.sync();
        env
    }

    fn sync(&mut self) {
        now(sync_account(&mut self.server, &self.store, self.account)).unwrap();
    }

    fn run(&mut self) -> queue::RunReport {
        now(queue::run_due(
            &mut self.server,
            &self.store,
            &TestClock,
            self.account,
        ))
        .unwrap()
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

    fn unread(&self, remote: &str) -> Option<u32> {
        self.store
            .mailbox(self.mailbox(remote))
            .unwrap()
            .unwrap()
            .unread
    }

    fn total(&self, remote: &str) -> Option<u32> {
        self.store
            .mailbox(self.mailbox(remote))
            .unwrap()
            .unwrap()
            .total
    }

    fn id(&self, remote: &str) -> EmailId {
        let ids = [RemoteEmailId(remote.into())];
        self.store.emails_by_remote(self.account, &ids).unwrap()[0].id
    }

    fn keywords(&self, remote: &str) -> Vec<String> {
        let ids = [RemoteEmailId(remote.into())];
        self.store.emails_by_remote(self.account, &ids).unwrap()[0]
            .keywords
            .iter()
            .map(|k| k.as_str().to_owned())
            .collect()
    }

    fn boxes(&self, remote: &str) -> Vec<String> {
        self.store
            .email_mailboxes(self.id(remote))
            .unwrap()
            .into_iter()
            .map(|m| m.0)
            .collect()
    }

    fn pending(&self) -> usize {
        self.store.operations(self.account).unwrap().len()
    }

    fn search(&self, text: &str) -> Vec<String> {
        search::local(&self.store, self.account, text, &SearchFilters::default())
            .unwrap()
            .into_iter()
            .map(|e| e.subject.unwrap())
            .collect()
    }
}

#[test]
fn mark_read_is_local_at_once_and_reaches_the_server() {
    let mut env = Env::new();
    assert_eq!(env.unread("inbox"), Some(2));
    queue::set_keyword(&env.store, &TestClock, env.id("e1"), Keyword::SEEN, true).unwrap();
    assert_eq!(env.keywords("e1"), ["$seen"]);
    assert_eq!(env.unread("inbox"), Some(1));
    assert!(env.server.email("e1").keywords.is_empty());

    let report = env.run();
    assert_eq!((report.done, report.failed), (1, 0));
    assert!(report.changed_server());
    assert_eq!(env.pending(), 0);
    assert!(
        env.server
            .email("e1")
            .keywords
            .contains(&Keyword::new(Keyword::SEEN))
    );
    env.sync();
    assert_eq!(env.unread("inbox"), Some(1));
}

#[test]
fn toggling_a_keyword_sends_one_request() {
    let mut env = Env::new();
    let e1 = env.id("e1");
    for set in [true, false, true] {
        queue::set_keyword(&env.store, &TestClock, e1, Keyword::FLAGGED, set).unwrap();
    }
    queue::set_keyword(&env.store, &TestClock, e1, Keyword::SEEN, true).unwrap();
    assert_eq!(env.pending(), 2);
    env.run();
    assert_eq!(env.server.applied.len(), 2);
    assert_eq!(env.keywords("e1"), ["$flagged", "$seen"]);
}

#[test]
fn moving_keeps_other_mailboxes_and_adjusts_counts() {
    let mut env = Env::new();
    let (inbox, archive) = (env.mailbox("inbox"), env.mailbox("archive"));
    queue::move_email(&env.store, &TestClock, env.id("e2"), Some(inbox), archive).unwrap();
    assert_eq!(env.boxes("e2"), ["archive", "project"]);
    assert_eq!(
        (env.total("inbox"), env.unread("inbox")),
        (Some(1), Some(1))
    );
    assert_eq!(
        (env.total("archive"), env.unread("archive")),
        (Some(1), Some(1))
    );
    assert_eq!(env.unread("project"), Some(1));

    // The email is no longer in the Inbox.
    let again = queue::move_email(&env.store, &TestClock, env.id("e2"), Some(inbox), archive);
    assert!(matches!(again, Err(QueueError::Invalid(_))));

    env.run();
    let mut on_server: Vec<_> = env.server.email("e2").mailboxes.clone();
    on_server.sort();
    assert_eq!(
        on_server,
        [
            RemoteMailboxId("archive".into()),
            RemoteMailboxId("project".into())
        ]
    );
}

#[test]
fn moving_from_search_results_replaces_every_mailbox() {
    let env = Env::new();
    let archive = env.mailbox("archive");
    queue::move_email(&env.store, &TestClock, env.id("e2"), None, archive).unwrap();
    assert_eq!(env.boxes("e2"), ["archive"]);
}

#[test]
fn delete_moves_to_trash_and_only_trash_deletes_permanently() {
    let mut env = Env::new();
    let e2 = env.id("e2");
    assert!(matches!(
        queue::destroy_email(&env.store, &TestClock, e2),
        Err(QueueError::Invalid(_))
    ));
    queue::delete_email(&env.store, &TestClock, e2).unwrap();
    assert_eq!(env.boxes("e2"), ["trash"]);
    assert_eq!(env.total("project"), Some(0));
    assert!(matches!(
        queue::delete_email(&env.store, &TestClock, e2),
        Err(QueueError::Invalid(_))
    ));
    queue::destroy_email(&env.store, &TestClock, e2).unwrap();
    assert!(env.store.email(e2).unwrap().is_none());
    assert_eq!(env.total("trash"), Some(1));
    assert!(env.search("kickoff").is_empty());

    env.run();
    assert!(env.server.emails.iter().all(|e| e.id.0 != "e2"));
    env.sync();
    assert_eq!(env.total("trash"), Some(1));
}

#[test]
fn a_change_waits_for_an_older_change_of_the_same_email() {
    let mut env = Env::new();
    let (inbox, archive) = (env.mailbox("inbox"), env.mailbox("archive"));
    let e1 = env.id("e1");
    queue::move_email(&env.store, &TestClock, e1, Some(inbox), archive).unwrap();
    env.server
        .refuse
        .borrow_mut()
        .push_back(MailError::Network("down".into()));
    assert_eq!(env.run().deferred, 1);
    // The move now waits out its backoff; the delete must not overtake it.
    queue::delete_email(&env.store, &TestClock, e1).unwrap();
    queue::set_keyword(&env.store, &TestClock, env.id("e2"), Keyword::SEEN, true).unwrap();
    let report = env.run();
    assert_eq!(report.done, 1, "only the other email's change runs");
    assert!(
        env.server
            .email("e1")
            .mailboxes
            .contains(&RemoteMailboxId("inbox".into()))
    );
    let ops = env.store.operations(env.account).unwrap();
    assert_eq!(ops.len(), 2);
    assert!(ops[1].next_attempt_at >= ops[0].next_attempt_at);
    assert_eq!(ops[1].attempts, 0);
    assert_eq!(env.boxes("e1"), ["trash"]);
}

#[test]
fn permanent_delete_of_an_email_in_other_folders_only_leaves_trash() {
    let mut env = Env::new();
    env.server.email_mut("e3").mailboxes = vec![
        RemoteMailboxId("project".into()),
        RemoteMailboxId("trash".into()),
    ];
    env.server.touched.push(RemoteEmailId("e3".into()));
    env.sync();
    queue::destroy_email(&env.store, &TestClock, env.id("e3")).unwrap();
    assert_eq!(env.boxes("e3"), ["project"]);
    env.run();
    assert_eq!(
        env.server.email("e3").mailboxes,
        [RemoteMailboxId("project".into())]
    );
}

#[test]
fn delete_needs_a_trash_mailbox() {
    let mut env = Env::new();
    env.server.mailboxes.retain(|m| m.id.0 != "trash");
    env.server.email_mut("e3").mailboxes = vec![RemoteMailboxId("archive".into())];
    env.server.touched.push(RemoteEmailId("e3".into()));
    env.sync();
    assert!(matches!(
        queue::delete_email(&env.store, &TestClock, env.id("e1")),
        Err(QueueError::Invalid(_))
    ));
    assert_eq!(env.pending(), 0);
}

#[test]
fn a_refused_change_is_rolled_back_to_the_server_state_and_listed() {
    let mut env = Env::new();
    let (inbox, archive) = (env.mailbox("inbox"), env.mailbox("archive"));
    queue::move_email(&env.store, &TestClock, env.id("e1"), Some(inbox), archive).unwrap();
    // Another client flagged it meanwhile; the server's state wins.
    env.server
        .email_mut("e1")
        .keywords
        .insert(Keyword::new(Keyword::FLAGGED));
    env.server
        .refuse
        .borrow_mut()
        .push_back(MailError::Rejected("forbidden".into()));
    let report = env.run();
    assert_eq!((report.failed, report.rolled_back), (1, 1));
    assert!(report.changed_server());
    assert_eq!(env.boxes("e1"), ["inbox"]);
    assert_eq!(env.keywords("e1"), ["$flagged"]);

    let failed = queue::failed_changes(&env.store, env.account).unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(failed[0].action, "Move");
    assert_eq!(failed[0].subject.as_deref(), Some("Quarterly report"));
    assert_eq!(
        failed[0].error.as_deref(),
        Some("The server does not allow this change.")
    );
    // A failed change is not applied again by a sync.
    env.sync();
    assert_eq!(env.boxes("e1"), ["inbox"]);
    queue::dismiss_change(&env.store, env.account, failed[0].operation).unwrap();
    assert_eq!(env.pending(), 0);
    assert!(queue::dismiss_change(&env.store, env.account, failed[0].operation).is_err());
}

#[test]
fn a_refused_change_is_undone_locally_when_the_server_cannot_be_read() {
    let mut env = Env::new();
    let e2 = env.id("e2");
    queue::delete_email(&env.store, &TestClock, e2).unwrap();
    queue::set_keyword(&env.store, &TestClock, e2, Keyword::SEEN, true).unwrap();
    env.server
        .refuse
        .borrow_mut()
        .push_back(MailError::Rejected("overQuota".into()));
    env.server.get_fails = true;
    let report = env.run();
    assert_eq!((report.failed, report.done), (1, 1));
    assert_eq!(env.boxes("e2"), ["inbox", "project"]);
    assert_eq!(env.keywords("e2"), ["$seen"]);
    let failed = queue::failed_changes(&env.store, env.account).unwrap();
    assert_eq!(failed[0].action, "Delete");
}

#[test]
fn pending_changes_survive_a_sync_that_reports_the_server_state() {
    let mut env = Env::new();
    let e1 = env.id("e1");
    queue::set_keyword(&env.store, &TestClock, e1, Keyword::FLAGGED, true).unwrap();
    queue::set_keyword(&env.store, &TestClock, e1, Keyword::SEEN, true).unwrap();
    // Another client changed something else on the same email.
    env.server
        .email_mut("e1")
        .keywords
        .insert(Keyword::new("$answered"));
    env.server.touched.push(RemoteEmailId("e1".into()));
    env.sync();
    assert_eq!(env.keywords("e1"), ["$answered", "$flagged", "$seen"]);
    // Counts come from the server and are adjusted again for the change.
    assert_eq!(env.unread("inbox"), Some(1));
    env.run();
    env.sync();
    assert_eq!(env.keywords("e1"), ["$answered", "$flagged", "$seen"]);
}

#[test]
fn changes_to_emails_gone_from_the_server_finish() {
    let mut env = Env::new();
    queue::set_keyword(&env.store, &TestClock, env.id("e1"), Keyword::SEEN, true).unwrap();
    env.server.emails.retain(|e| e.id.0 != "e1");
    let report = env.run();
    assert_eq!((report.done, report.failed), (1, 0));
    env.server.touched.push(RemoteEmailId("e1".into()));
    env.sync();
    assert!(
        env.store
            .emails_by_remote(env.account, &[RemoteEmailId("e1".into())])
            .unwrap()
            .is_empty()
    );
}

#[test]
fn changes_wait_for_credentials_and_for_the_network() {
    let mut env = Env::new();
    queue::set_keyword(&env.store, &TestClock, env.id("e1"), Keyword::SEEN, true).unwrap();
    env.server
        .refuse
        .borrow_mut()
        .push_back(MailError::Authentication);
    let report = env.run();
    assert_eq!((report.deferred, report.rolled_back), (1, 0));
    assert_eq!(env.keywords("e1"), ["$seen"]);
    queue::postpone_due(&env.store, &TestClock, env.account, "no password", false).unwrap();
    let ops = env.store.operations(env.account).unwrap();
    assert_eq!(ops[0].state, OperationState::Pending);
    assert_eq!(env.keywords("e1"), ["$seen"]);
}

#[test]
fn changes_survive_a_restart() {
    let path = std::env::temp_dir().join(format!("nomailer-changes-{}.db", std::process::id()));
    let _ = std::fs::remove_file(&path);
    let mut server = Server::new();
    let account = {
        let store = SqliteStore::open(&path).unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "a".into(),
                session_url: "http://127.0.0.1:1/".into(),
                username: "a".into(),
            })
            .unwrap();
        now(sync_account(&mut server, &store, account)).unwrap();
        let ids = [RemoteEmailId("e2".into())];
        let e2 = store.emails_by_remote(account, &ids).unwrap()[0].id;
        queue::delete_email(&store, &TestClock, e2).unwrap();
        account
    };
    let store = SqliteStore::open(&path).unwrap();
    now(queue::run_due(&mut server, &store, &TestClock, account)).unwrap();
    assert_eq!(
        server.email("e2").mailboxes,
        [RemoteMailboxId("trash".into())]
    );
    drop(store);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn local_search_finds_subjects_addresses_and_bodies() {
    let mut env = Env::new();
    assert_eq!(env.search("quarter"), ["Quarterly report"]);
    assert_eq!(env.search("REPORT quarterly"), ["Quarterly report"]);
    assert_eq!(
        env.search("nguyen"),
        ["Project kickoff", "Quarterly report", "Old newsletter"]
    );
    assert_eq!(env.search("an@example.org").len(), 3);
    assert_eq!(env.search("alice").len(), 3);
    assert!(env.search("zanzibar").is_empty());
    let e1 = env.id("e1");
    now(raw_message(&mut env.server, &env.store, e1, 0)).unwrap();
    assert_eq!(env.search("zanzibar"), ["Quarterly report"]);
    for hostile in [
        "\"",
        "subject:report",
        "report OR x",
        "NEAR(a b)",
        "*",
        "a\"b",
        "^x",
        "-x",
        "(",
        "AND",
    ] {
        search::local(&env.store, env.account, hostile, &SearchFilters::default()).unwrap();
    }
    // FTS5 column filters are searched as words; `subject:` is the
    // operator of card p4-19, a filter on the subject.
    assert!(env.search("addresses:report").is_empty());
    assert_eq!(env.search("subject:report"), ["Quarterly report"]);
    assert_eq!(
        env.search("SUBJECT:\"quarterly rep\""),
        ["Quarterly report"]
    );
}

#[test]
fn local_search_filters_narrow_the_results() {
    let mut server = Server::new();
    for e in &mut server.emails {
        match e.id.0.as_str() {
            "e1" => {
                e.keywords.insert(Keyword::new(Keyword::SEEN));
            }
            "e2" => e.has_attachment = true,
            "e3" => {
                e.from = vec![EmailAddress {
                    name: Some("Bao Tran".into()),
                    email: "bao_tran@example.net".into(),
                }];
            }
            _ => {}
        }
    }
    let env = Env::from_server(server);
    let run = |text: &str, f: SearchFilters| -> Vec<String> {
        search::local(&env.store, env.account, text, &f)
            .unwrap()
            .into_iter()
            .map(|e| e.subject.unwrap())
            .collect()
    };
    let none = SearchFilters::default();
    // Filters alone select emails; nothing at all selects nothing.
    assert!(run("", none.clone()).is_empty());
    let unread = SearchFilters {
        unread: true,
        ..none.clone()
    };
    assert_eq!(
        run("", unread.clone()),
        ["Project kickoff", "Old newsletter"]
    );
    assert_eq!(run("kickoff", unread.clone()), ["Project kickoff"]);
    assert!(run("quarterly", unread).is_empty());
    let attached = SearchFilters {
        has_attachment: true,
        ..none.clone()
    };
    assert_eq!(run("", attached), ["Project kickoff"]);
    // Sender: name or address, any case; LIKE wildcards are plain text.
    let from = |t: &str| SearchFilters {
        from: Some(t.into()),
        ..none.clone()
    };
    assert_eq!(run("", from("BAO")), ["Old newsletter"]);
    assert_eq!(run("", from("example.net")), ["Old newsletter"]);
    assert_eq!(run("", from("b_o")), Vec::<String>::new());
    assert_eq!(run("", from("%")), Vec::<String>::new());
    assert_eq!(run("", from("an@example.org")).len(), 2);
    // Folder: an email in two folders is found in each.
    let in_box = |m: &str| SearchFilters {
        mailbox: Some(env.mailbox(m)),
        ..none.clone()
    };
    assert_eq!(run("", in_box("project")), ["Project kickoff"]);
    assert_eq!(run("nguyen", in_box("inbox")).len(), 2);
    assert_eq!(run("", in_box("trash")), ["Old newsletter"]);
    // Dates: from inclusive, to exclusive.
    let between = |a: Option<i64>, b: Option<i64>| SearchFilters {
        after: a,
        before: b,
        ..none.clone()
    };
    assert_eq!(run("", between(Some(100), Some(200))), ["Quarterly report"]);
    assert_eq!(run("", between(Some(101), None)), ["Project kickoff"]);
    assert_eq!(run("", between(None, Some(100))), ["Old newsletter"]);
    // Everything together.
    let all = SearchFilters {
        mailbox: Some(env.mailbox("inbox")),
        from: Some("an@".into()),
        has_attachment: true,
        unread: true,
        after: Some(150),
        before: Some(250),
        within: None,
        ..SearchFilters::default()
    };
    assert_eq!(run("project", all.clone()), ["Project kickoff"]);
    assert!(run("report", all).is_empty());
}

#[test]
fn local_search_stays_in_the_account() {
    let env = Env::new();
    let other = env
        .store
        .create_account(&NewAccount {
            name: "b".into(),
            session_url: "http://127.0.0.1:1/".into(),
            username: "b".into(),
        })
        .unwrap();
    assert!(
        search::local(&env.store, other, "report", &SearchFilters::default())
            .unwrap()
            .is_empty()
    );
    env.store.delete_account(env.account).unwrap();
    assert!(
        search::local(&env.store, env.account, "report", &SearchFilters::default())
            .unwrap()
            .is_empty()
    );
}

#[test]
fn server_search_stores_what_it_finds() {
    let mut env = Env::new();
    env.server
        .emails
        .push(summary("old", &["archive"], 10, "Report from 2019"));
    assert!(env.search("2019").is_empty());
    let found = now(search::server(
        &mut env.server,
        &env.store,
        env.account,
        "Report",
        &SearchFilters::default(),
    ))
    .unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].subject.as_deref(), Some("Report from 2019"));
    assert_eq!(env.search("2019"), ["Report from 2019"]);
}

#[test]
fn server_search_results_are_narrowed_by_the_filters() {
    let mut env = Env::new();
    env.server
        .emails
        .push(summary("old", &["archive"], 10, "Report from 2019"));
    let recent = SearchFilters {
        after: Some(50),
        ..SearchFilters::default()
    };
    let found = now(search::server(
        &mut env.server,
        &env.store,
        env.account,
        "Report",
        &recent,
    ))
    .unwrap();
    // The old email is stored but does not pass the date filter.
    assert!(found.is_empty());
    assert_eq!(env.search("2019"), ["Report from 2019"]);
}

#[test]
fn a_folder_is_created_through_the_queue_and_mail_can_be_moved_into_it() {
    let mut env = Env::new();
    let inbox = env.mailbox("inbox");
    let folder = queue::create_mailbox(
        &env.store,
        &TestClock,
        env.account,
        " Vendors ",
        Some(inbox),
    )
    .unwrap();
    assert_eq!(folder.name, "Vendors");
    assert!(folder.remote_id.0.starts_with("local:"));
    // A sync before the server has the folder keeps the placeholder.
    env.sync();
    assert!(
        env.store
            .mailboxes(env.account)
            .unwrap()
            .iter()
            .any(|m| m.id == folder.id)
    );
    // The same name twice under one parent is refused before anything is queued.
    assert!(matches!(
        queue::create_mailbox(&env.store, &TestClock, env.account, "vendors", Some(inbox)),
        Err(QueueError::Invalid(_))
    ));
    assert!(matches!(
        queue::create_mailbox(&env.store, &TestClock, env.account, "  ", None),
        Err(QueueError::Invalid(_))
    ));
    // Mail moved into the placeholder before it exists on the server.
    let e1 = env.id("e1");
    queue::move_email(&env.store, &TestClock, e1, Some(inbox), folder.id).unwrap();
    assert_eq!(env.pending(), 2);
    env.run();
    let created = env
        .server
        .mailboxes
        .iter()
        .find(|m| m.name == "Vendors")
        .unwrap()
        .clone();
    assert_eq!(created.parent, Some(RemoteMailboxId("inbox".into())));
    assert_eq!(env.boxes("e1"), std::slice::from_ref(&created.id.0));
    assert_eq!(
        env.server.email("e1").mailboxes,
        std::slice::from_ref(&created.id)
    );
    let stored = env.store.mailbox(folder.id).unwrap().unwrap();
    assert_eq!(stored.remote_id, created.id);
    assert_eq!(env.pending(), 0);
}

#[test]
fn a_refused_folder_creation_removes_the_placeholder() {
    let mut env = Env::new();
    let folder = queue::create_mailbox(&env.store, &TestClock, env.account, "Taken", None).unwrap();
    env.server
        .refuse
        .borrow_mut()
        .push_back(MailError::Rejected("alreadyExists".into()));
    let report = env.run();
    assert_eq!(report.failed, 1);
    assert!(env.store.mailbox(folder.id).unwrap().is_none());
}

#[test]
fn older_pages_continue_where_the_listing_stopped() {
    let mut env = Env::new();
    for i in 0..150 {
        env.server.emails.push(summary(
            &format!("a{i}"),
            &["archive"],
            1000 - i,
            &format!("Archived {i}"),
        ));
    }
    let store = SqliteStore::open_in_memory().unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "a".into(),
            session_url: "http://127.0.0.1:1/".into(),
            username: "a".into(),
        })
        .unwrap();
    now(sync_account(&mut env.server, &store, account)).unwrap();
    let archive = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.remote_id.0 == "archive")
        .unwrap();
    assert_eq!(
        (archive.list_before, archive.list_complete),
        (Some(901), false)
    );
    assert_eq!(
        store
            .emails_in_mailbox(
                archive.id,
                nomailer_core::model::ListSort::default(),
                0,
                500
            )
            .unwrap()
            .len(),
        100
    );

    let (stored, complete) = now(load_older(&mut env.server, &store, archive.id)).unwrap();
    assert_eq!((stored, complete), (51, true));
    assert_eq!(
        store
            .emails_in_mailbox(
                archive.id,
                nomailer_core::model::ListSort::default(),
                0,
                500
            )
            .unwrap()
            .len(),
        150
    );
    let (stored, complete) = now(load_older(&mut env.server, &store, archive.id)).unwrap();
    assert_eq!((stored, complete), (0, true));
    let inbox = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.remote_id.0 == "inbox")
        .unwrap();
    assert!(inbox.list_complete);
}

#[test]
fn laying_pending_changes_over_the_server_again_is_idempotent() {
    let mut env = Env::new();
    let (inbox, archive) = (env.mailbox("inbox"), env.mailbox("archive"));
    queue::move_email(&env.store, &TestClock, env.id("e2"), Some(inbox), archive).unwrap();
    for _ in 0..3 {
        now(sync::sync_account(&mut env.server, &env.store, env.account)).unwrap();
    }
    assert_eq!(env.boxes("e2"), ["archive", "project"]);
    assert_eq!(env.total("archive"), Some(1));
    assert_eq!(env.total("inbox"), Some(1));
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

#[test]
fn moving_a_conversation_moves_its_emails_in_that_mailbox_only() {
    let mut env = Env::threaded();
    let (inbox, archive) = (env.mailbox("inbox"), env.mailbox("archive"));
    let moved =
        queue::move_conversation(&env.store, &TestClock, env.id("e2"), inbox, archive).unwrap();
    assert_eq!(moved, 2);
    // The membership of the current mailbox is replaced; others stay (invariant 6).
    assert_eq!(env.boxes("e1"), ["archive"]);
    assert_eq!(env.boxes("e2"), ["archive", "project"]);
    assert_eq!(env.boxes("e4"), ["archive"]);
    assert_eq!(env.total("inbox"), Some(0));
    env.run();
    assert!(
        env.server
            .email("e1")
            .mailboxes
            .contains(&RemoteMailboxId("archive".into()))
    );
    assert!(
        env.server
            .email("e2")
            .mailboxes
            .contains(&RemoteMailboxId("project".into()))
    );

    // Nothing of the conversation is left in the Inbox any more.
    let again = queue::move_conversation(&env.store, &TestClock, env.id("e2"), inbox, archive);
    assert!(matches!(again, Err(QueueError::Invalid(_))));
}

#[test]
fn deleting_a_conversation_trashes_its_emails_in_that_mailbox_only() {
    let mut env = Env::threaded();
    let inbox = env.mailbox("inbox");
    let n = queue::delete_conversation(&env.store, &TestClock, env.id("e1"), inbox).unwrap();
    assert_eq!(n, 2);
    assert_eq!(env.boxes("e1"), ["trash"]);
    assert_eq!(env.boxes("e2"), ["trash"]);
    assert_eq!(env.boxes("e4"), ["archive"], "the reply in Archive stays");
    env.run();
    assert_eq!(
        env.server.email("e2").mailboxes,
        [RemoteMailboxId("trash".into())]
    );
}

#[test]
fn flagging_a_conversation_flags_its_emails_in_that_mailbox_only() {
    let mut env = Env::threaded();
    let inbox = env.mailbox("inbox");
    let e2 = env.id("e2");
    let n =
        queue::set_conversation_keyword(&env.store, &TestClock, e2, inbox, Keyword::FLAGGED, true)
            .unwrap();
    assert_eq!(n, 2);
    assert_eq!(env.keywords("e1"), ["$flagged"]);
    assert_eq!(env.keywords("e2"), ["$flagged"]);
    assert!(env.keywords("e4").is_empty());
    queue::set_conversation_keyword(&env.store, &TestClock, e2, inbox, Keyword::FLAGGED, false)
        .unwrap();
    assert!(env.keywords("e1").is_empty() && env.keywords("e2").is_empty());
    env.run();
}

#[test]
fn a_message_without_a_conversation_id_is_a_conversation_of_one() {
    let env = Env::new();
    let inbox = env.mailbox("inbox");
    let n = queue::delete_conversation(&env.store, &TestClock, env.id("e1"), inbox).unwrap();
    assert_eq!(n, 1);
    assert_eq!(env.boxes("e1"), ["trash"]);
    assert_eq!(env.boxes("e2"), ["inbox", "project"]);
}

#[test]
fn a_refused_change_can_be_made_again() {
    let mut env = Env::new();
    let (inbox, archive) = (env.mailbox("inbox"), env.mailbox("archive"));
    queue::move_email(&env.store, &TestClock, env.id("e1"), Some(inbox), archive).unwrap();
    env.server
        .refuse
        .borrow_mut()
        .push_back(MailError::Rejected("forbidden".into()));
    env.run();
    let failed = queue::failed_changes(&env.store, env.account).unwrap();
    assert_eq!(failed.len(), 1);
    assert_eq!(
        failed[0].error_kind,
        Some(nomailer_core::backend::mail::ErrorKind::Server)
    );
    assert_eq!(env.boxes("e1"), ["inbox"]);

    queue::retry_change(&env.store, &TestClock, env.account, failed[0].operation).unwrap();
    // Applied locally at once, and the refused one is gone.
    assert_eq!(env.boxes("e1"), ["archive"]);
    assert!(
        queue::failed_changes(&env.store, env.account)
            .unwrap()
            .is_empty()
    );
    let report = env.run();
    assert_eq!(report.done, 1);
    assert_eq!(
        env.server.email("e1").mailboxes,
        [RemoteMailboxId("archive".into())]
    );
    // It is no longer a refused change.
    assert!(matches!(
        queue::retry_change(&env.store, &TestClock, env.account, failed[0].operation),
        Err(QueueError::NotFound)
    ));
}

#[test]
fn a_refused_change_is_not_made_again_when_its_target_is_gone() {
    let mut env = Env::new();
    let (inbox, project) = (env.mailbox("inbox"), env.mailbox("project"));
    queue::move_email(&env.store, &TestClock, env.id("e1"), Some(inbox), project).unwrap();
    queue::set_keyword(&env.store, &TestClock, env.id("e3"), Keyword::FLAGGED, true).unwrap();
    for _ in 0..2 {
        env.server
            .refuse
            .borrow_mut()
            .push_back(MailError::Rejected("forbidden".into()));
    }
    env.run();
    let failed = queue::failed_changes(&env.store, env.account).unwrap();
    assert_eq!(failed.len(), 2);
    // The destination folder and the other message disappear on the server.
    env.server.mailboxes.retain(|m| m.id.0 != "project");
    env.server.email_mut("e2").mailboxes = vec![RemoteMailboxId("inbox".into())];
    env.server.emails.retain(|e| e.id.0 != "e3");
    env.server.touched.push(RemoteEmailId("e2".into()));
    env.server.touched.push(RemoteEmailId("e3".into()));
    env.sync();
    for f in &failed {
        assert!(matches!(
            queue::retry_change(&env.store, &TestClock, env.account, f.operation),
            Err(QueueError::Invalid(_))
        ));
    }
    // Both stay listed, so Discard remains.
    assert_eq!(
        queue::failed_changes(&env.store, env.account)
            .unwrap()
            .len(),
        2
    );
}
