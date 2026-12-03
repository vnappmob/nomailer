//! The core's header backfill and reconciliation against scripted IMAP
//! sessions and the in-memory store (D49, card ux-34).

use std::collections::BTreeSet;

use nomailer_core::backend::mail::{
    EmailSummary, MailboxRole, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
};
use nomailer_core::model::{AccountId, MailboxId, NewAccount};
use nomailer_core::reconcile::{self, CheckMemo, Repair, RepairReport, RepairStep};
use nomailer_core::shell::Store;
use nomailer_core::sync::{BackfillStep, PER_MAILBOX_STATE, backfill_step};
use nomailer_store_mem::MemStore;

use crate::backend::ImapMailBackend;
use crate::mock::MockStream;

const VALIDITY: u32 = 1_700_000_001;

fn id(uid: u32) -> RemoteEmailId {
    RemoteEmailId(format!("{VALIDITY}.{uid}.INBOX"))
}

fn summary(uid: u32) -> EmailSummary {
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: id(uid),
        mailboxes: vec![RemoteMailboxId("INBOX".into())],
        message_id: Some(format!("<m{uid}@example.org>")),
        thread_id: None,
        references: Vec::new(),
        subject: Some("Synthetic".into()),
        from: Vec::new(),
        to: Vec::new(),
        received_at: Some(1_793_000_000 + i64::from(uid)),
        keywords: BTreeSet::new(),
        size: 300,
        preview: None,
        has_attachment: false,
    }
}

fn inbox(total: u32) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId("INBOX".into()),
        name: "Inbox".into(),
        parent: None,
        role: Some(MailboxRole::Inbox),
        can_hold_emails: true,
        total_emails: Some(total),
        unread_emails: Some(0),
    }
}

/// An account after its first sync stored UID 5, the newest message, and
/// the Inbox's state.
fn synced_store() -> (MemStore, AccountId, MailboxId) {
    let store = MemStore::new();
    let account = store
        .create_account(&NewAccount {
            name: "user@example.org".into(),
            session_url: "imaps://imap.example.org".into(),
            username: "user@example.org".into(),
        })
        .unwrap();
    store.replace_mailboxes(account, &[inbox(4)]).unwrap();
    let mailbox = store.mailboxes(account).unwrap()[0].id;
    store.upsert_emails(account, &[summary(5)]).unwrap();
    store
        .set_mailbox_sync_state(mailbox, Some(&format!("imap2:{VALIDITY}:6:20:4")))
        .unwrap();
    store.set_mailbox_backfill(mailbox, None, false).unwrap();
    store
        .set_mail_state(account, Some(PER_MAILBOX_STATE))
        .unwrap();
    (store, account, mailbox)
}

fn stored(store: &MemStore, mailbox: MailboxId) -> Vec<RemoteEmailId> {
    let mut ids = store.remote_ids_in_mailbox(mailbox).unwrap();
    ids.sort();
    ids
}

#[tokio::test]
async fn an_icloud_like_server_is_backfilled_checked_and_repaired() {
    let stream = MockStream::from_transcript(include_str!("../fixtures/list-ids-icloud.imap"));
    let mut b = ImapMailBackend::login(
        stream.clone(),
        "user@example.org",
        &crate::Credential::Password("test-password".into()),
    )
    .await
    .unwrap();
    let (store, account, mailbox) = synced_store();

    // One page lists 5, 3, 2; only 3 and 2 are fetched.
    let step = backfill_step(&mut b, &store, account, None).await.unwrap();
    assert_eq!(
        step,
        BackfillStep::More {
            mailbox,
            stored: 2,
            done: true
        }
    );
    assert_eq!(stored(&store, mailbox), [id(2), id(3), id(5)]);
    assert_eq!(
        backfill_step(&mut b, &store, account, None).await.unwrap(),
        BackfillStep::Done
    );

    // STATUS said 4 (a message marked \Deleted); the count at the stored
    // state is 3, as stored: consistent, and remembered.
    let mut memo = CheckMemo::default();
    let check = reconcile::check(&mut b, &store, account, &mut memo)
        .await
        .unwrap();
    assert_eq!((check.counted, check.differ.len()), (1, 0));
    let again = reconcile::check(&mut b, &store, account, &mut memo)
        .await
        .unwrap();
    assert_eq!(again.counted, 0);

    // A fault the changes missed: the store holds UID 4, which the server
    // expunged, and STATUS now says 3.
    // A sync stored the state with the new count (card p2-35).
    store.upsert_emails(account, &[summary(4)]).unwrap();
    store.replace_mailboxes(account, &[inbox(3)]).unwrap();
    store
        .set_mailbox_sync_state(mailbox, Some(&format!("imap2:{VALIDITY}:6:20:3")))
        .unwrap();
    let check = reconcile::check(&mut b, &store, account, &mut memo)
        .await
        .unwrap();
    assert_eq!(check.differ, [mailbox]);
    let mut repair = Repair::start(&store, mailbox).unwrap();
    let report = loop {
        match reconcile::repair_step(&mut b, &store, &mut repair)
            .await
            .unwrap()
        {
            RepairStep::More => {}
            RepairStep::Done(report) => break report,
        }
    };
    assert_eq!(
        report,
        RepairReport {
            fetched: 0,
            removed: 1,
            kept: 0
        }
    );
    assert_eq!(stored(&store, mailbox), [id(2), id(3), id(5)]);
    assert!(stream.remaining().is_empty());
}
