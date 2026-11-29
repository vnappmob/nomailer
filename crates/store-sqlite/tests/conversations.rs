//! Conversation queries of the SQLite store (P1, conversation view).

#![allow(clippy::unwrap_used)]

use std::collections::BTreeSet;

use nomailer_core::backend::mail::{
    EmailSummary, Keyword, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
};
use nomailer_core::model::{AccountId, EmailId, MailboxId, NewAccount};
use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;

fn mailbox(id: &str) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: id.into(),
        parent: None,
        role: None,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
    }
}

fn email(
    id: &str,
    thread: Option<&str>,
    mailboxes: &[&str],
    received_at: i64,
    seen: bool,
) -> EmailSummary {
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
        thread_id: thread.map(Into::into),
        references: Vec::new(),
        subject: Some(format!("Subject {id}")),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(received_at),
        keywords,
        size: 1,
        preview: None,
        has_attachment: false,
    }
}

fn setup(emails: &[EmailSummary]) -> (SqliteStore, AccountId) {
    let store = SqliteStore::open_in_memory().unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "alice@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    store
        .replace_mailboxes(
            account,
            &[mailbox("inbox"), mailbox("sent"), mailbox("other")],
        )
        .unwrap();
    store.upsert_emails(account, emails).unwrap();
    (store, account)
}

fn mailbox_id(store: &SqliteStore, account: AccountId, remote: &str) -> MailboxId {
    store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.remote_id.0 == remote)
        .unwrap()
        .id
}

fn email_id(store: &SqliteStore, account: AccountId, remote: &str) -> EmailId {
    let inbox = ["inbox", "sent", "other"]
        .into_iter()
        .map(|m| mailbox_id(store, account, m));
    for m in inbox {
        for e in store
            .emails_in_mailbox(m, nomailer_core::model::ListSort::default(), 0, 100)
            .unwrap()
        {
            if e.subject.as_deref() == Some(&format!("Subject {remote}")) {
                return e.id;
            }
        }
    }
    panic!("no email {remote}");
}

fn subjects(rows: &[nomailer_core::model::Conversation]) -> Vec<String> {
    rows.iter()
        .map(|c| c.latest.subject.clone().unwrap())
        .collect()
}

#[test]
fn a_conversation_is_one_row_with_its_newest_email_and_counts() {
    let (store, account) = setup(&[
        email("a1", Some("t1"), &["inbox"], 100, true),
        email("a2", Some("t1"), &["inbox"], 300, false),
        email("a3", Some("t1"), &["sent"], 400, true), // a reply, in Sent only
        email("b1", Some("t2"), &["inbox"], 200, true),
        email("c1", None, &["inbox"], 150, false),
        email("c2", None, &["inbox"], 120, false), // no thread id: not grouped
    ]);
    let inbox = mailbox_id(&store, account, "inbox");
    let rows = store.conversations_in_mailbox(inbox, 0, 10).unwrap();
    // Newest first by the conversation's newest email in this mailbox: the
    // reply in Sent does not move or count in the Inbox row.
    assert_eq!(
        subjects(&rows),
        ["Subject a2", "Subject b1", "Subject c1", "Subject c2"]
    );
    assert_eq!((rows[0].count, rows[0].unread), (2, 1));
    assert_eq!((rows[1].count, rows[1].unread), (1, 0));
    assert_eq!((rows[2].count, rows[2].unread), (1, 1));

    // Paging works on conversations.
    let page = store.conversations_in_mailbox(inbox, 1, 2).unwrap();
    assert_eq!(subjects(&page), ["Subject b1", "Subject c1"]);

    // The Sent folder shows the conversation through its reply (invariant 6:
    // a conversation is listed where at least one of its emails is).
    let sent = mailbox_id(&store, account, "sent");
    let rows = store.conversations_in_mailbox(sent, 0, 10).unwrap();
    assert_eq!(subjects(&rows), ["Subject a3"]);
    assert_eq!(rows[0].count, 1);

    // A folder with none of its emails has no row for it.
    let other = mailbox_id(&store, account, "other");
    assert!(
        store
            .conversations_in_mailbox(other, 0, 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_email_in_two_mailboxes_counts_once_in_each() {
    let (store, account) = setup(&[
        email("a1", Some("t1"), &["inbox", "other"], 100, false),
        email("a2", Some("t1"), &["inbox"], 200, true),
    ]);
    let inbox = store
        .conversations_in_mailbox(mailbox_id(&store, account, "inbox"), 0, 10)
        .unwrap();
    assert_eq!((inbox.len(), inbox[0].count, inbox[0].unread), (1, 2, 1));
    let other = store
        .conversations_in_mailbox(mailbox_id(&store, account, "other"), 0, 10)
        .unwrap();
    assert_eq!(subjects(&other), ["Subject a1"]);
    assert_eq!(other[0].count, 1);
}

#[test]
fn the_whole_conversation_is_listed_oldest_first_across_mailboxes() {
    let (store, account) = setup(&[
        email("a2", Some("t1"), &["inbox"], 300, false),
        email("a1", Some("t1"), &["inbox"], 100, true),
        email("a3", Some("t1"), &["sent"], 400, true),
        email("b1", Some("t2"), &["inbox"], 200, true),
        email("c1", None, &["inbox"], 150, false),
    ]);
    let ids = store
        .conversation_of(email_id(&store, account, "a2"))
        .unwrap();
    let subjects: Vec<_> = ids.iter().map(|e| e.subject.clone().unwrap()).collect();
    assert_eq!(subjects, ["Subject a1", "Subject a2", "Subject a3"]);
    // Without a thread id the email is alone.
    let single = store
        .conversation_of(email_id(&store, account, "c1"))
        .unwrap();
    assert_eq!(single.len(), 1);
}

#[test]
fn threads_of_different_accounts_do_not_mix() {
    let (store, first) = setup(&[email("a1", Some("t1"), &["inbox"], 100, true)]);
    let second = store
        .create_account(&NewAccount {
            name: "bob@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "bob@example.test".into(),
        })
        .unwrap();
    store
        .replace_mailboxes(second, &[mailbox("inbox")])
        .unwrap();
    store
        .upsert_emails(second, &[email("a1", Some("t1"), &["inbox"], 200, true)])
        .unwrap();
    let id = email_id(&store, first, "a1");
    assert_eq!(store.conversation_of(id).unwrap().len(), 1);
}

#[test]
fn emails_without_a_thread_are_listed_for_backfill_until_they_get_one() {
    let (store, account) = setup(&[
        email("a1", None, &["inbox"], 100, true),
        email("a2", Some("t1"), &["inbox"], 200, true),
    ]);
    let missing = store.emails_without_thread(account, 10).unwrap();
    assert_eq!(missing, [RemoteEmailId("a1".into())]);
    store
        .upsert_emails(account, &[email("a1", Some("t1"), &["inbox"], 100, true)])
        .unwrap();
    assert!(store.emails_without_thread(account, 10).unwrap().is_empty());
    let inbox = mailbox_id(&store, account, "inbox");
    let rows = store.conversations_in_mailbox(inbox, 0, 10).unwrap();
    assert_eq!((rows.len(), rows[0].count), (1, 2));
}
