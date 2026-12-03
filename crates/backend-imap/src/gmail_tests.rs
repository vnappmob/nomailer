//! Gmail labels as views of All Mail (card p5-13, D81), against hand-written
//! transcripts (`fixtures/gmail-*.imap`; not recorded from Gmail) and the
//! in-memory store.

use std::borrow::Cow;
use std::collections::BTreeSet;

use async_imap::imap_proto::NameAttribute;
use nomailer_core::backend::mail::{
    EmailChange, EmailSummary, Keyword, MailBackend, MailChanges, MailboxRole, RemoteEmailId,
    RemoteMailbox, RemoteMailboxId,
};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::reconcile::{self, CheckMemo};
use nomailer_core::shell::Store;
use nomailer_core::sync::{
    BackfillStep, PER_MAILBOX_STATE, PER_MAILBOX_VIEWS_STATE, backfill_step, sync_account,
};
use nomailer_store_mem::MemStore;

use crate::backend::ImapMailBackend;
use crate::gmail::GmailFolders;
use crate::mock::MockStream;

const USER: &str = "user@example.test";
const PASSWORD: &str = "test-password";
const ALL: &str = "[Gmail]/All Mail";
const TRASH: &str = "[Gmail]/Trash";
const SPAM: &str = "[Gmail]/Spam";
const FIRST: &str = include_str!("../fixtures/gmail-first-sync.imap");
const SECOND: &str = include_str!("../fixtures/gmail-second-sync.imap");

fn mailbox(name: &str) -> RemoteMailboxId {
    RemoteMailboxId(name.into())
}

fn all_mail(uid: u32) -> RemoteEmailId {
    RemoteEmailId(format!("1700000010.{uid}.{ALL}"))
}

async fn open(transcript: &str) -> (ImapMailBackend<MockStream>, MockStream) {
    let stream = MockStream::from_transcript(transcript);
    let backend = ImapMailBackend::login(
        stream.clone(),
        USER,
        &crate::Credential::Password(PASSWORD.into()),
    )
    .await
    .unwrap();
    (backend, stream)
}

fn account(store: &MemStore) -> AccountId {
    store
        .create_account(&NewAccount {
            name: USER.into(),
            session_url: "imaps://imap.example.test".into(),
            username: USER.into(),
        })
        .unwrap()
}

/// The folders of the stored email with this server id, sorted.
fn folders_of(store: &MemStore, account: AccountId, id: &RemoteEmailId) -> Vec<String> {
    let email = store
        .email_by_remote(account, id)
        .unwrap()
        .unwrap_or_else(|| panic!("{} is not stored", id.0));
    let mut names: Vec<String> = store
        .email_mailboxes(email)
        .unwrap()
        .into_iter()
        .map(|m| m.0)
        .collect();
    names.sort();
    names
}

/// How many stored emails carry this `Message-ID`.
fn copies(store: &MemStore, account: AccountId, message_id: &str) -> usize {
    store
        .emails_by_message_id(account, message_id)
        .unwrap()
        .len()
}

fn names(list: &[&str]) -> Vec<String> {
    let mut v: Vec<String> = list.iter().map(|s| (*s).to_owned()).collect();
    v.sort();
    v
}

#[test]
fn labels_map_to_folders_by_system_label_name_and_decoded_name() {
    let mut g = GmailFolders::default();
    g.add("INBOX", "INBOX".into(), &[]);
    g.add("Work", "Work".into(), &[]);
    g.add("Caf&AOk-", "Café".into(), &[]);
    g.add("Team \"A\"", "Team \"A\"".into(), &[]);
    g.add("[Gmail]", "[Gmail]".into(), &[NameAttribute::NoSelect]);
    g.add(ALL, ALL.into(), &[NameAttribute::All]);
    g.add(TRASH, TRASH.into(), &[NameAttribute::Trash]);
    g.add(SPAM, SPAM.into(), &[NameAttribute::Junk]);
    g.add(
        "[Gmail]/Starred",
        "[Gmail]/Starred".into(),
        &[NameAttribute::Flagged],
    );
    g.add(
        "[Gmail]/Important",
        "[Gmail]/Important".into(),
        &[NameAttribute::Extension("\\Important".into())],
    );
    g.add(
        "[Gmail]/Sent Mail",
        "[Gmail]/Sent Mail".into(),
        &[NameAttribute::Sent],
    );
    g.add(
        "[Gmail]/Drafts",
        "[Gmail]/Drafts".into(),
        &[NameAttribute::Drafts],
    );
    assert!(g.labels());

    // As imap-proto returns them: `"\\Important"` quoted on the wire (as
    // Gmail sends system labels) comes back with the escape in place.
    let labels: Vec<Cow<'_, str>> = [
        "\\\\Inbox",
        "\\\\IMPORTANT",
        "\\Starred",
        "\\Sent",
        "\\Draft",
        "Work",
        "Café",
        "Caf&AOk-",
        "Hidden",
        "\\Trash",
    ]
    .into_iter()
    .map(Cow::Borrowed)
    .collect();
    let got: Vec<String> = g
        .memberships(ALL, Some(&labels))
        .into_iter()
        .map(|m| m.0)
        .collect();
    assert_eq!(
        got,
        [
            ALL,
            "INBOX",
            "[Gmail]/Important",
            "[Gmail]/Starred",
            "[Gmail]/Sent Mail",
            "[Gmail]/Drafts",
            "Work",
            "Caf&AOk-"
        ]
    );
    // A message in Trash or Spam, or listed from a view, is in that folder
    // only, whatever its labels.
    assert_eq!(g.memberships(TRASH, Some(&labels)), [mailbox(TRASH)]);
    assert_eq!(g.memberships("Work", Some(&labels)), [mailbox("Work")]);
    assert_eq!(g.memberships(ALL, None), [mailbox(ALL)]);

    assert_eq!(g.label_of("INBOX").as_deref(), Some("\\Inbox"));
    assert_eq!(g.label_of("[Gmail]/Starred").as_deref(), Some("\\Starred"));
    assert_eq!(g.label_of("Work").as_deref(), Some("\"Work\""));
    assert_eq!(
        g.label_of("Team \"A\"").as_deref(),
        Some("\"Team \\\"A\\\"\"")
    );
    assert_eq!(g.label_of(ALL), None);
    assert_eq!(g.label_of(TRASH), None);
    assert!(g.is_bin(TRASH) && g.is_bin(SPAM) && !g.is_bin(ALL));

    let views: Vec<String> = g.views().into_iter().map(|m| m.0).collect();
    assert!(!views.contains(&ALL.to_owned()));
    assert!(!views.contains(&TRASH.to_owned()) && !views.contains(&SPAM.to_owned()));
    assert!(views.contains(&"INBOX".to_owned()) && views.contains(&"[Gmail]".to_owned()));
}

#[test]
fn without_an_all_folder_there_are_no_views() {
    let mut g = GmailFolders::default();
    g.add("INBOX", "INBOX".into(), &[]);
    g.add(TRASH, TRASH.into(), &[NameAttribute::Trash]);
    assert!(!g.labels());
    assert!(g.views().is_empty());
}

#[tokio::test]
async fn first_and_second_sync_store_each_message_once() {
    let transcript = format!("{FIRST}{SECOND}");
    let (mut b, stream) = open(&transcript).await;
    assert!(b.capabilities().email_in_several_mailboxes);
    let store = MemStore::new();
    let account = account(&store);

    let report = sync_account(&mut b, &store, account).await.unwrap();
    assert!(report.full);
    assert_eq!(report.stored, 6);
    assert_eq!(
        store
            .account(account)
            .unwrap()
            .unwrap()
            .mail_state
            .as_deref(),
        Some(PER_MAILBOX_VIEWS_STATE)
    );
    assert_eq!(
        folders_of(&store, account, &all_mail(10)),
        names(&[ALL, "INBOX", "[Gmail]/Important", "Work"])
    );
    assert_eq!(
        folders_of(&store, account, &all_mail(11)),
        names(&[ALL, "INBOX"])
    );
    assert_eq!(folders_of(&store, account, &all_mail(12)), names(&[ALL]));
    assert_eq!(
        folders_of(&store, account, &all_mail(13)),
        names(&[ALL, "[Gmail]/Sent Mail", "[Gmail]/Starred"])
    );
    assert_eq!(
        folders_of(&store, account, &all_mail(14)),
        names(&[ALL, "Caf&AOk-"])
    );
    assert_eq!(
        folders_of(
            &store,
            account,
            &RemoteEmailId(format!("1700000030.3.{TRASH}"))
        ),
        names(&[TRASH])
    );
    for m in ["m10@example.test", "m11@example.test", "m13@example.test"] {
        assert_eq!(copies(&store, account, m), 1, "{m}");
    }
    // All Mail is where Archive puts mail.
    let stored = store.mailboxes(account).unwrap();
    let role = |name: &str| stored.iter().find(|m| m.remote_id.0 == name).unwrap().role;
    assert_eq!(role(ALL), Some(MailboxRole::Archive));
    assert_eq!(role("INBOX"), Some(MailboxRole::Inbox));
    assert_eq!(role(TRASH), Some(MailboxRole::Trash));
    // Views follow the sources: listed to the end, nothing to backfill.
    assert!(stored.iter().all(|m| m.list_complete && m.backfill_done));
    assert_eq!(
        backfill_step(&mut b, &store, account, None).await.unwrap(),
        BackfillStep::Done
    );

    // Second sync: Spam and Trash are skipped by their status; the label
    // change, the removal and the new message come from All Mail.
    let report = sync_account(&mut b, &store, account).await.unwrap();
    assert!(!report.full);
    assert_eq!((report.stored, report.removed), (2, 1));
    assert_eq!(
        folders_of(&store, account, &all_mail(11)),
        names(&[ALL, "Work"])
    );
    assert_eq!(
        folders_of(&store, account, &all_mail(15)),
        names(&[ALL, "INBOX"])
    );
    assert!(
        store
            .email_by_remote(account, &all_mail(12))
            .unwrap()
            .is_none()
    );

    // Work's STATUS counts 3 while two messages carry the label: a view is
    // never counted or repaired.
    let mut memo = CheckMemo::default();
    let check = reconcile::check(&mut b, &store, account, &mut memo)
        .await
        .unwrap();
    assert_eq!((check.counted, check.differ.len()), (0, 0));
    assert!(stream.remaining().is_empty(), "{:?}", stream.remaining());
}

fn summary(id: &RemoteEmailId, folder: &str, message_id: &str) -> EmailSummary {
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: id.clone(),
        mailboxes: vec![mailbox(folder)],
        message_id: Some(message_id.into()),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Plan".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(1_796_000_000),
        keywords: BTreeSet::new(),
        size: 300,
        preview: None,
        has_attachment: false,
    }
}

fn folder(name: &str, role: Option<MailboxRole>) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: mailbox(name),
        name: name.rsplit('/').next().unwrap_or(name).into(),
        parent: None,
        role,
        can_hold_emails: true,
        total_emails: Some(1),
        unread_emails: Some(0),
    }
}

#[tokio::test]
async fn an_account_stored_with_a_copy_per_folder_is_cleaned_up() {
    let store = MemStore::new();
    let account = account(&store);
    // As synced before D81: the same message in INBOX, Work and All Mail,
    // each a message of its own, and a change queued on the Inbox copy.
    store
        .replace_mailboxes(
            account,
            &[
                folder("INBOX", Some(MailboxRole::Inbox)),
                folder("Work", None),
                folder(ALL, None),
                folder(TRASH, Some(MailboxRole::Trash)),
            ],
        )
        .unwrap();
    let inbox_copy = RemoteEmailId("1700000001.21.INBOX".into());
    let work_copy = RemoteEmailId("1700000002.4.Work".into());
    store
        .upsert_emails(
            account,
            &[
                summary(&inbox_copy, "INBOX", "m10@example.test"),
                summary(&work_copy, "Work", "m10@example.test"),
                summary(&all_mail(10), ALL, "m10@example.test"),
            ],
        )
        .unwrap();
    for m in store.mailboxes(account).unwrap() {
        store
            .set_mailbox_sync_state(m.id, Some("imap2:1:2:3:1"))
            .unwrap();
        store.set_mailbox_backfill(m.id, None, true).unwrap();
    }
    store
        .set_mail_state(account, Some(PER_MAILBOX_STATE))
        .unwrap();
    assert_eq!(copies(&store, account, "m10@example.test"), 3);
    let seen = EmailChange::Keyword {
        keyword: Keyword::new(Keyword::SEEN),
        set: true,
    };
    assert!(
        store
            .queue_email_change(account, &inbox_copy, &seen, 1_796_000_000_000)
            .unwrap()
    );

    let (mut b, stream) = open(FIRST).await;
    let report = sync_account(&mut b, &store, account).await.unwrap();
    assert!(report.full);
    assert_eq!(copies(&store, account, "m10@example.test"), 1);
    assert!(
        store
            .email_by_remote(account, &inbox_copy)
            .unwrap()
            .is_none()
    );
    assert!(
        store
            .email_by_remote(account, &work_copy)
            .unwrap()
            .is_none()
    );
    assert_eq!(
        folders_of(&store, account, &all_mail(10)),
        names(&[ALL, "INBOX", "[Gmail]/Important", "Work"])
    );
    assert_eq!(
        store
            .account(account)
            .unwrap()
            .unwrap()
            .mail_state
            .as_deref(),
        Some(PER_MAILBOX_VIEWS_STATE)
    );
    // The queued change stays, still naming the copy it was made on; the
    // backend resolves it there (see `changes_are_label_changes`).
    let ops = store.operations(account).unwrap();
    assert_eq!(ops.len(), 1);
    assert!(matches!(
        &ops[0].kind,
        nomailer_core::model::OperationKind::ChangeEmail { email, .. } if *email == inbox_copy
    ));
    assert!(stream.remaining().is_empty(), "{:?}", stream.remaining());
}

#[tokio::test]
async fn changes_are_label_changes() {
    let (mut b, stream) = open(include_str!("../fixtures/gmail-changes.imap")).await;
    let move_to = |remove: &[&str], add: &str, replace: bool| EmailChange::Mailboxes {
        remove: remove.iter().map(|m| mailbox(m)).collect(),
        add: mailbox(add),
        replace,
    };
    // Inbox to Work.
    b.change_email(&all_mail(10), &move_to(&["INBOX"], "Work", false))
        .await
        .unwrap();
    // Archive.
    b.change_email(&all_mail(11), &move_to(&["INBOX"], ALL, false))
        .await
        .unwrap();
    // Copy to Starred.
    b.change_email(&all_mail(11), &move_to(&[], "[Gmail]/Starred", false))
        .await
        .unwrap();
    // Mark read.
    b.change_email(
        &all_mail(11),
        &EmailChange::Keyword {
            keyword: Keyword::new(Keyword::SEEN),
            set: true,
        },
    )
    .await
    .unwrap();
    // Delete to Trash: every membership goes.
    b.change_email(&all_mail(12), &move_to(&[ALL, "INBOX"], TRASH, true))
        .await
        .unwrap();
    // Delete for good from All Mail.
    b.change_email(&all_mail(13), &EmailChange::Destroy)
        .await
        .unwrap();
    // Restore from Trash.
    b.change_email(
        &RemoteEmailId(format!("1700000030.3.{TRASH}")),
        &move_to(&[TRASH], "INBOX", false),
    )
    .await
    .unwrap();
    // Delete for good in Spam.
    b.change_email(
        &RemoteEmailId(format!("1700000020.2.{SPAM}")),
        &EmailChange::Destroy,
    )
    .await
    .unwrap();
    // Queued before D81 on the Inbox copy.
    b.change_email(
        &RemoteEmailId("1700000001.21.INBOX".into()),
        &move_to(&["INBOX"], "Caf&AOk-", false),
    )
    .await
    .unwrap();
    // Junk.
    b.change_email(&all_mail(14), &move_to(&["INBOX"], SPAM, false))
        .await
        .unwrap();
    assert!(stream.remaining().is_empty(), "{:?}", stream.remaining());
}

#[tokio::test]
async fn gmail_with_all_mail_hidden_keeps_a_copy_per_folder() {
    let (mut b, stream) = open(include_str!("../fixtures/gmail-no-all.imap")).await;
    assert!(b.views().await.unwrap().is_empty());
    let got = b
        .get_emails(&[RemoteEmailId("1700000001.2.INBOX".into())])
        .await
        .unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(got[0].mailboxes, [mailbox("INBOX")]);
    // A move is a move, not a label change.
    b.change_email(
        &RemoteEmailId("1700000001.2.INBOX".into()),
        &EmailChange::Mailboxes {
            remove: vec![mailbox("INBOX")],
            add: mailbox("Work"),
            replace: false,
        },
    )
    .await
    .unwrap();
    assert!(stream.remaining().is_empty(), "{:?}", stream.remaining());
}

#[tokio::test]
async fn a_server_without_gmail_extensions_has_no_views_and_sends_nothing_for_them() {
    let stream = MockStream::from_transcript(include_str!("../fixtures/login-condstore.imap"));
    let mut b = ImapMailBackend::login(
        stream.clone(),
        "user@example.org",
        &crate::Credential::Password(PASSWORD.into()),
    )
    .await
    .unwrap();
    let before = stream.remaining();
    assert!(!b.capabilities().email_in_several_mailboxes);
    assert!(b.views().await.unwrap().is_empty());
    assert_eq!(stream.remaining(), before);
}
