//! Mail the user deleted must not come back to the list while a sync and
//! the operation queue run at the same time.

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::BTreeSet;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailPage, EmailSummary, MailBackend,
    MailCapabilities, MailError, MailboxRole, PageRequest, RemoteEmailId, RemoteMailbox,
    RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::model::{AccountId, EmailId, ListSort, NewAccount};
use nomailer_core::queue;
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;

fn now<F: Future>(future: F) -> F::Output {
    match pin!(future)
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the scripted backend never waits"),
    }
}

struct At;

impl Clock for At {
    fn now_unix_millis(&self) -> i64 {
        1_000
    }

    async fn sleep(&self, _duration: std::time::Duration) {}
}

fn mailbox(id: &str, role: MailboxRole) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: id.into(),
        parent: None,
        role: Some(role),
        can_hold_emails: true,
        total_emails: Some(2),
        unread_emails: Some(2),
    }
}

fn email(id: &str, at: i64) -> EmailSummary {
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: vec![RemoteMailboxId("inbox".into())],
        message_id: Some(format!("{id}@example.test")),
        thread_id: Some(format!("t-{id}")),
        references: Vec::new(),
        subject: Some(id.into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(at),
        keywords: BTreeSet::new(),
        size: 100,
        preview: None,
        has_attachment: false,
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
    server_search: true,
    list_by_date: true,
    list_ids: false,
};

/// A server that still has every email in the Inbox. `meanwhile` runs while
/// the answer to `get_emails` is on its way.
struct Server<'a> {
    updated: Vec<RemoteEmailId>,
    meanwhile: Box<dyn Fn() + 'a>,
}

impl MailBackend for Server<'_> {
    fn capabilities(&self) -> &MailCapabilities {
        &CAPS
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(vec![
            mailbox("inbox", MailboxRole::Inbox),
            mailbox("trash", MailboxRole::Trash),
        ])
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        _page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        let emails = if mailbox.0 == "inbox" {
            vec![email("e1", 100), email("e2", 200)]
        } else {
            Vec::new()
        };
        Ok(EmailPage {
            emails,
            next: None,
            total: None,
        })
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        let answer = [email("e1", 100), email("e2", 200)]
            .into_iter()
            .filter(|e| ids.contains(&e.id))
            .collect();
        (self.meanwhile)();
        Ok(answer)
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Ok(SyncToken("s".into()))
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        Ok(ChangesOutcome::Changes(Changes {
            created: Vec::new(),
            updated: self.updated.clone(),
            removed: Removed::Listed(Vec::new()),
            new_state: SyncToken("s2".into()),
        }))
    }
}

fn inbox(store: &SqliteStore, account: AccountId) -> Vec<(EmailId, String)> {
    let inbox = store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
        .unwrap();
    store
        .emails_in_mailbox(inbox.id, ListSort::default(), 0, 50)
        .unwrap()
        .into_iter()
        .map(|e| (e.id, e.subject.unwrap()))
        .collect()
}

/// Two synced emails, the first deleted by the user and still queued.
fn deleted_one() -> (SqliteStore, AccountId) {
    let store = SqliteStore::open_in_memory().unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "alice@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    let mut server = Server {
        updated: Vec::new(),
        meanwhile: Box::new(|| {}),
    };
    now(sync_account(&mut server, &store, account)).unwrap();
    let e1 = inbox(&store, account)
        .into_iter()
        .find(|(_, s)| s == "e1")
        .unwrap()
        .0;
    queue::delete_email(&store, &At, e1).unwrap();
    assert_eq!(names(&store, account), ["e2"]);
    (store, account)
}

fn names(store: &SqliteStore, account: AccountId) -> Vec<String> {
    inbox(store, account).into_iter().map(|(_, s)| s).collect()
}

/// The server reports an earlier change of the same email (it was marked
/// read before it was deleted), so the sync stores the email again.
#[test]
fn a_deleted_email_stays_out_of_the_list_during_a_sync() {
    let (store, account) = deleted_one();
    let shown = RefCell::new(Vec::new());
    let mut server = Server {
        updated: vec![RemoteEmailId("e1".into())],
        meanwhile: Box::new(|| shown.borrow_mut().push(names(&store, account))),
    };
    now(sync_account(&mut server, &store, account)).unwrap();
    drop(server);
    assert!(
        shown.borrow().iter().all(|rows| rows == &["e2"]),
        "{:?}",
        shown.borrow()
    );
}

/// The queue finishes the delete after the server answered the sync with
/// the older state and before the sync stores that answer.
#[test]
fn a_delete_finished_during_a_sync_is_not_undone_by_its_older_answer() {
    let (store, account) = deleted_one();
    let mut server = Server {
        updated: Vec::new(),
        meanwhile: Box::new(|| {
            for op in store.operations(account).unwrap() {
                store.begin_attempt(op.id).unwrap();
                store.finish_operation(op.id).unwrap();
            }
        }),
    };
    now(sync_account(&mut server, &store, account)).unwrap();
    drop(server);
    assert_eq!(names(&store, account), ["e2"]);
}
