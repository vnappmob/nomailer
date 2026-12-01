//! The SQLite store, and the core's sync engine running against it with a
//! scripted mail backend.

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailAddress, EmailPage, EmailSummary, Keyword,
    MailBackend, MailCapabilities, MailError, MailboxRole, PageRequest, RemoteEmailId,
    RemoteMailbox, RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::model::{AccountId, NewAccount, QuotaStatus, QuotaUsage};
use nomailer_core::shell::Store;
use nomailer_core::sync::{SyncError, raw_message, refresh_quota, sync_account};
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

fn mailbox(id: &str, name: &str, role: Option<MailboxRole>) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: name.into(),
        parent: None,
        role,
        can_hold_emails: true,
        total_emails: Some(1),
        unread_emails: Some(0),
    }
}

fn email(id: &str, mailboxes: &[&str], received_at: i64, seen: bool) -> EmailSummary {
    let mut keywords = BTreeSet::new();
    if seen {
        keywords.insert(Keyword::new(Keyword::SEEN));
    }
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: mailboxes
            .iter()
            .map(|m| RemoteMailboxId((*m).into()))
            .collect(),
        message_id: Some(format!("{id}@example.test")),
        thread_id: None,
        references: Vec::new(),
        subject: Some(format!("Subject {id}")),
        from: vec![EmailAddress {
            name: Some("Carol Jones".into()),
            email: "carol@example.org".into(),
        }],
        to: vec![EmailAddress {
            name: None,
            email: "alice@example.test".into(),
        }],
        received_at: Some(received_at),
        keywords,
        size: 100,
        preview: Some("preview".into()),
        has_attachment: false,
    }
}

/// A backend that answers from a fixed account and a queue of change sets.
struct Scripted {
    caps: MailCapabilities,
    mailboxes: Vec<RemoteMailbox>,
    emails: Vec<EmailSummary>,
    state: String,
    changes: VecDeque<ChangesOutcome>,
    fetched: Vec<RemoteEmailId>,
    /// Mailboxes that appear from the second listing on, as if created on
    /// the server during a sync.
    created_later: Vec<RemoteMailbox>,
    listings: usize,
    quota: Result<QuotaStatus, MailError>,
}

impl Scripted {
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
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
            ],
            emails: vec![
                email("e1", &["a"], 100, true),
                email("e2", &["a", "h"], 200, false),
            ],
            state: "s1".into(),
            changes: VecDeque::new(),
            fetched: Vec::new(),
            created_later: Vec::new(),
            listings: 0,
            quota: Ok(QuotaStatus::Unsupported),
        }
    }
}

impl MailBackend for Scripted {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }

    async fn quota(&mut self) -> Result<QuotaStatus, MailError> {
        self.quota.clone()
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        self.listings += 1;
        let mut list = self.mailboxes.clone();
        if self.listings > 1 {
            list.extend(self.created_later.iter().cloned());
        }
        Ok(list)
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        let emails: Vec<_> = self
            .emails
            .iter()
            .filter(|e| e.mailboxes.contains(mailbox))
            .take(page.limit as usize)
            .cloned()
            .collect();
        Ok(EmailPage {
            emails,
            next: None,
            total: None,
        })
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Ok(self
            .emails
            .iter()
            .filter(|e| ids.contains(&e.id))
            .cloned()
            .collect())
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        self.fetched.push(id.clone());
        Ok(b"Subject: hi\r\n\r\nbody\r\n".to_vec())
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Ok(SyncToken(self.state.clone()))
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        self.changes
            .pop_front()
            .ok_or(MailError::Protocol("no scripted changes".into()))
    }
}

fn setup() -> (SqliteStore, AccountId) {
    let store = SqliteStore::open_in_memory().unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "alice@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    (store, account)
}

fn subjects(store: &SqliteStore, account: AccountId, mailbox: &str) -> Vec<String> {
    let mailbox = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.remote_id.0 == mailbox)
        .unwrap();
    store
        .emails_in_mailbox(mailbox.id, nomailer_core::model::ListSort::default(), 0, 50)
        .unwrap()
        .into_iter()
        .map(|e| e.subject.unwrap())
        .collect()
}

#[test]
fn initial_sync_stores_mailboxes_emails_and_state() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    let report = now(sync_account(&mut backend, &store, account)).unwrap();
    assert!(report.full);
    assert_eq!(report.stored, 3); // e2 is listed in both mailboxes
    assert_eq!(
        store
            .account(account)
            .unwrap()
            .unwrap()
            .mail_state
            .as_deref(),
        Some("s1")
    );
    let mailboxes = store.mailboxes(account).unwrap();
    assert_eq!(mailboxes.len(), 2);
    assert_eq!(mailboxes[0].role, Some(MailboxRole::Inbox));
    // Newest first; one email in two mailboxes (invariant 6).
    assert_eq!(subjects(&store, account, "a"), ["Subject e2", "Subject e1"]);
    assert_eq!(subjects(&store, account, "h"), ["Subject e2"]);
    let inbox = store.mailboxes(account).unwrap()[0].id;
    let rows = store
        .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
        .unwrap();
    assert!(rows[0].is_unread());
    assert!(!rows[1].is_unread());
    assert_eq!(rows[0].from[0].email, "carol@example.org");
}

#[test]
fn incremental_sync_applies_created_updated_and_removed() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    now(sync_account(&mut backend, &store, account)).unwrap();

    backend.emails = vec![
        email("e2", &["h"], 200, true), // moved out of the inbox and read
        email("e3", &["a"], 300, false),
    ];
    backend.mailboxes.pop(); // Projects deleted on the server...
    backend
        .mailboxes
        .push(mailbox("k", "Archive", Some(MailboxRole::Archive)));
    backend.changes.push_back(ChangesOutcome::Changes(Changes {
        created: vec![RemoteEmailId("e3".into())],
        updated: vec![RemoteEmailId("e2".into())],
        removed: Removed::Listed(vec![RemoteEmailId("e1".into())]),
        new_state: SyncToken("s2".into()),
    }));
    let report = now(sync_account(&mut backend, &store, account)).unwrap();
    assert!(!report.full);
    assert_eq!((report.stored, report.removed), (2, 1));
    assert_eq!(subjects(&store, account, "a"), ["Subject e3"]);
    let names: Vec<_> = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, ["Inbox", "Archive"]);
    assert_eq!(
        store
            .account(account)
            .unwrap()
            .unwrap()
            .mail_state
            .as_deref(),
        Some("s2")
    );
}

#[test]
fn reset_drops_emails_and_lists_again() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    now(sync_account(&mut backend, &store, account)).unwrap();
    let e1 = store
        .emails_in_mailbox(
            store.mailboxes(account).unwrap()[0].id,
            nomailer_core::model::ListSort::default(),
            1,
            1,
        )
        .unwrap()[0]
        .id;
    store.set_raw_body(e1, b"old", 0).unwrap();

    backend.emails = vec![email("x9", &["a"], 50, true)];
    backend.state = "s9".into();
    backend.changes.push_back(ChangesOutcome::Reset {
        new_state: SyncToken("s9".into()),
    });
    let report = now(sync_account(&mut backend, &store, account)).unwrap();
    assert!(report.full);
    assert_eq!(subjects(&store, account, "a"), ["Subject x9"]);
    assert_eq!(store.raw_body(e1).unwrap(), None);
    assert_eq!(
        store
            .account(account)
            .unwrap()
            .unwrap()
            .mail_state
            .as_deref(),
        Some("s9")
    );
}

#[test]
fn failed_sync_keeps_the_previous_state() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    now(sync_account(&mut backend, &store, account)).unwrap();
    // No scripted changes: the backend fails.
    assert!(now(sync_account(&mut backend, &store, account)).is_err());
    assert_eq!(
        store
            .account(account)
            .unwrap()
            .unwrap()
            .mail_state
            .as_deref(),
        Some("s1")
    );
}

#[test]
fn unsupported_capabilities_are_refused() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    // Account-wide state with inexact change tracking: no backend has it.
    backend.caps.change_tracking = ChangeTracking::Scan;
    assert_eq!(
        now(sync_account(&mut backend, &store, account)),
        Err(SyncError::Unsupported("inexact change tracking"))
    );
}

#[test]
fn bodies_are_fetched_once() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    now(sync_account(&mut backend, &store, account)).unwrap();
    let id = store
        .emails_in_mailbox(
            store.mailboxes(account).unwrap()[0].id,
            nomailer_core::model::ListSort::default(),
            0,
            1,
        )
        .unwrap()[0]
        .id;
    let first = now(raw_message(&mut backend, &store, id, 0)).unwrap();
    let second = now(raw_message(&mut backend, &store, id, 0)).unwrap();
    assert_eq!(first, second);
    assert_eq!(backend.fetched, [RemoteEmailId("e2".into())]);
}

#[test]
fn deleting_an_account_removes_its_data() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    now(sync_account(&mut backend, &store, account)).unwrap();
    store.delete_account(account).unwrap();
    assert!(store.accounts().unwrap().is_empty());
    assert!(store.mailboxes(account).unwrap().is_empty());
}

#[test]
fn schema_is_reopened_without_migrating_twice() {
    let dir = std::env::temp_dir().join(format!("nomailer-store-test-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.sqlite3");
    let _ = std::fs::remove_file(&path);
    {
        let store = SqliteStore::open(&path).unwrap();
        store
            .create_account(&NewAccount {
                name: "a".into(),
                session_url: "u".into(),
                username: "a".into(),
            })
            .unwrap();
    }
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(store.accounts().unwrap().len(), 1);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn mailbox_created_during_sync_keeps_its_email() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    now(sync_account(&mut backend, &store, account)).unwrap();

    // Between the mailbox listing and Email/get, folder "x" is created on
    // the server and e1 is moved into it.
    backend.created_later = vec![mailbox("x", "New folder", None)];
    backend.emails = vec![
        email("e1", &["x"], 100, true),
        email("e2", &["a", "h"], 200, false),
    ];
    backend.changes.push_back(ChangesOutcome::Changes(Changes {
        created: Vec::new(),
        updated: vec![RemoteEmailId("e1".into())],
        removed: Removed::Listed(Vec::new()),
        new_state: SyncToken("s2".into()),
    }));
    now(sync_account(&mut backend, &store, account)).unwrap();
    assert_eq!(subjects(&store, account, "x"), ["Subject e1"]);
    assert_eq!(subjects(&store, account, "a"), ["Subject e2"]);
}

#[test]
fn stored_emails_without_a_thread_id_get_one_on_the_next_sync() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    now(sync_account(&mut backend, &store, account)).unwrap();
    let inbox = store.mailboxes(account).unwrap()[0].id;
    // As stored before schema version 5: no thread ids.
    assert_eq!(store.emails_without_thread(account, 10).unwrap().len(), 2);
    let rows = store.conversations_in_mailbox(inbox, 0, 10).unwrap();
    assert_eq!(rows.len(), 2);

    // The server groups them; the next sync reports no change at all.
    for e in &mut backend.emails {
        e.thread_id = Some("t1".into());
    }
    backend.changes.push_back(ChangesOutcome::Changes(Changes {
        created: Vec::new(),
        updated: Vec::new(),
        removed: Removed::Listed(Vec::new()),
        new_state: SyncToken("s2".into()),
    }));
    now(sync_account(&mut backend, &store, account)).unwrap();
    assert!(store.emails_without_thread(account, 10).unwrap().is_empty());
    let rows = store.conversations_in_mailbox(inbox, 0, 10).unwrap();
    assert_eq!((rows.len(), rows[0].count), (1, 2));
}

/// Card ux-57 (D62): the folder that holds templates and quick text, and
/// the messages in it, never reach the mail store.
#[test]
fn the_templates_folder_and_its_messages_stay_out_of_the_mail_store() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    backend.mailboxes.push(mailbox("t", "Templates", None));
    let mut marked = email("t1", &["t"], 150, true);
    marked
        .keywords
        .insert(Keyword::new(nomailer_core::templates::KEYWORD));
    // A message of another program in the same folder, and one that is
    // marked but also in the Inbox.
    let unmarked = email("t2", &["t"], 160, true);
    backend.emails.extend([marked, unmarked]);
    now(sync_account(&mut backend, &store, account)).unwrap();
    let names: Vec<_> = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, ["Inbox", "Projects"]);
    // Incremental: both are created on the server after the first sync.
    backend.emails.push(email("t3", &["t"], 170, false));
    let mut marked_later = email("t4", &["t"], 180, false);
    marked_later
        .keywords
        .insert(Keyword::new(nomailer_core::templates::KEYWORD));
    backend.emails.push(marked_later);
    backend.changes.push_back(ChangesOutcome::Changes(Changes {
        created: ["t3", "t4"].map(|i| RemoteEmailId(i.into())).to_vec(),
        updated: Vec::new(),
        removed: Removed::Listed(Vec::new()),
        new_state: SyncToken("s2".into()),
    }));
    now(sync_account(&mut backend, &store, account)).unwrap();
    for hidden in ["t1", "t2", "t3", "t4"] {
        assert!(
            store
                .email_by_remote(account, &RemoteEmailId(hidden.into()))
                .unwrap()
                .is_none(),
            "{hidden} reached the mail store"
        );
    }
    let names: Vec<_> = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(names, ["Inbox", "Projects"]);
}

#[test]
fn the_quota_is_stored_as_limited_unlimited_or_unsupported_and_a_failed_read_keeps_it() {
    let (store, account) = setup();
    let mut backend = Scripted::new();
    backend.quota = Ok(QuotaStatus::Unlimited);
    assert_eq!(store.quota(account).unwrap(), QuotaStatus::Unsupported);

    now(refresh_quota(&mut backend, &store, account)).unwrap();
    assert_eq!(store.quota(account).unwrap(), QuotaStatus::Unlimited);

    backend.quota = Err(MailError::Network("offline".into()));
    now(refresh_quota(&mut backend, &store, account)).unwrap();
    assert_eq!(
        store.quota(account).unwrap(),
        QuotaStatus::Unlimited,
        "a failed read keeps what is stored"
    );

    let limited = QuotaStatus::Limited(QuotaUsage {
        used: 1,
        hard_limit: 10,
        soft_limit: None,
        warn_limit: None,
    });
    backend.quota = Ok(limited);
    now(refresh_quota(&mut backend, &store, account)).unwrap();
    assert_eq!(store.quota(account).unwrap(), limited);

    backend.quota = Ok(QuotaStatus::Unsupported);
    now(refresh_quota(&mut backend, &store, account)).unwrap();
    assert_eq!(store.quota(account).unwrap(), QuotaStatus::Unsupported);
}
