//! Helpers for the unit tests of the web bridge's calendar functions, which
//! run natively against the in-memory store with a fixed clock.

use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nomailer_core::backend::mail::{EmailAddress, EmailSummary, RemoteEmailId, RemoteMailboxId};
use nomailer_core::backend::mail::{MailboxRole, RemoteMailbox};
use nomailer_core::backend::pim::{PimKind, RemoteCollection, RemoteCollectionId};
use nomailer_core::backend::submit::{RemoteIdentity, RemoteIdentityId};
use nomailer_core::model::{AccountId, EmailId, NewAccount};
use nomailer_core::pim::PimStore;
use nomailer_core::shell::Store;

use crate::app::{App, app};

/// 2027-01-15T09:50:00Z in milliseconds.
pub const NOW: i64 = 1_800_006_600_000;

/// Runs a future that never waits on anything outside the test.
pub fn block_on<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut cx = Context::from_waker(Waker::noop());
    loop {
        if let Poll::Ready(v) = future.as_mut().poll(&mut cx) {
            return v;
        }
    }
}

/// A fresh account `me@example.test` with a writable default calendar and
/// one identity. The clock is set to [`NOW`].
pub fn account() -> (std::rc::Rc<App>, AccountId) {
    crate::shell::tests::set_now(NOW);
    let app = app();
    let id = app
        .store
        .create_account(&NewAccount {
            name: "me@example.test".into(),
            session_url: "https://example.test/jmap/session".into(),
            username: "me@example.test".into(),
        })
        .unwrap();
    app.store
        .replace_collections(
            id,
            PimKind::Calendar,
            &[RemoteCollection {
                may_share: false,
                share_with: None,
                id: RemoteCollectionId("c1".into()),
                name: "Calendar".into(),
                color: None,
                sort_order: 0,
                is_default: true,
                is_visible: true,
                may_write: true,
                may_delete: true,
            }],
        )
        .unwrap();
    app.store
        .replace_identities(
            id,
            &[RemoteIdentity {
                id: RemoteIdentityId("i1".into()),
                name: Some("Me".into()),
                email: "me@example.test".into(),
                text_signature: String::new(),
                html_signature: String::new(),
            }],
        )
        .unwrap();
    (app, id)
}

pub fn calendar_id(app: &App, account: AccountId) -> i64 {
    app.store.collections(account, PimKind::Calendar).unwrap()[0]
        .id
        .0
}

/// Stores a message with `raw` as its body and returns its local id.
pub fn message(app: &App, account: AccountId, raw: &[u8]) -> EmailId {
    app.store
        .replace_mailboxes(
            account,
            &[RemoteMailbox {
                access: None,
                id: RemoteMailboxId("m1".into()),
                name: "Inbox".into(),
                parent: None,
                role: Some(MailboxRole::Inbox),
                can_hold_emails: true,
                total_emails: Some(1),
                unread_emails: Some(1),
            }],
        )
        .unwrap();
    app.store
        .upsert_emails(
            account,
            &[EmailSummary {
                importance: Default::default(),
                cc: Vec::new(),
                id: RemoteEmailId("e1".into()),
                mailboxes: vec![RemoteMailboxId("m1".into())],
                message_id: Some("e1@example.test".into()),
                thread_id: None,
                references: Vec::new(),
                subject: Some("Invitation".into()),
                from: vec![EmailAddress {
                    name: None,
                    email: "organizer@example.test".into(),
                }],
                to: Vec::new(),
                received_at: Some(1),
                keywords: Default::default(),
                size: 100,
                preview: None,
                has_attachment: false,
            }],
        )
        .unwrap();
    let email = app
        .store
        .emails_by_remote(account, &[RemoteEmailId("e1".into())])
        .unwrap()[0]
        .id;
    app.store.set_raw_body(email, raw, 0).unwrap();
    email
}
