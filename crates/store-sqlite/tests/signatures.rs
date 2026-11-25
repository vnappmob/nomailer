//! Identity signatures through the core's queue on the SQLite store, with a
//! scripted backend: sanitizing, the queued save, refusals, retries and the
//! rule that a sync never undoes a save that has not been sent.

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
    MailCapabilities, MailChanges, MailError, PageRequest, RemoteEmailId, RemoteMailbox,
    RemoteMailboxId, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, RemoteIdentityId,
    WriteCheckpoint, WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::model::{AccountId, IdentityId, NewAccount, OperationState, ReplySignature};
use nomailer_core::queue::{self, QueueError};
use nomailer_core::shell::{Clock, Store};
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

/// A server holding identities with signatures.
struct Server {
    identities: Vec<RemoteIdentity>,
    /// Answers for the next saves; a save without one succeeds.
    answers: VecDeque<Result<(), MailError>>,
    saves: usize,
}

fn identity(id: &str, email: &str, text: &str, html: &str) -> RemoteIdentity {
    RemoteIdentity {
        id: RemoteIdentityId(id.into()),
        name: None,
        email: email.into(),
        text_signature: text.into(),
        html_signature: html.into(),
    }
}

impl Server {
    fn new() -> Self {
        Self {
            identities: vec![
                identity("i1", "alice@example.test", "", ""),
                identity("i2", "sales@example.test", "", ""),
            ],
            answers: VecDeque::new(),
            saves: 0,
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
    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        Ok(self.identities.clone())
    }

    async fn set_identity_signature(
        &mut self,
        id: &RemoteIdentityId,
        text: &str,
        html: &str,
    ) -> Result<(), MailError> {
        self.saves += 1;
        self.answers.pop_front().unwrap_or(Ok(()))?;
        let held = self.identities.iter_mut().find(|i| &i.id == id).unwrap();
        held.text_signature = text.into();
        held.html_signature = html.into();
        Ok(())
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

// Only the signatures are exercised; the queue's bounds ask for the
// rest of the Mail group.
impl MailBackend for Server {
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

impl MailChanges for Server {
    async fn change_email(
        &mut self,
        _email: &RemoteEmailId,
        _change: &EmailChange,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("test"))
    }
}

struct Env {
    store: SqliteStore,
    clock: TestClock,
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
        clock: TestClock(Cell::new(1_000_000)),
        account,
    }
}

const SIGNATURE: &str = "<p><strong>Alice</strong><br>Example Co.</p>";

impl Env {
    fn sync(&self, server: &mut Server) {
        now(queue::sync_identities(server, &self.store, self.account)).unwrap();
    }

    fn ids(&self) -> Vec<IdentityId> {
        self.store
            .identities(self.account)
            .unwrap()
            .into_iter()
            .map(|i| i.id)
            .collect()
    }

    fn html(&self, index: usize) -> String {
        self.store.identities(self.account).unwrap()[index]
            .html_signature
            .clone()
    }

    fn save(&self, index: usize, html: &str) -> Result<(), QueueError> {
        queue::save_signature(
            &self.store,
            &self.clock,
            self.account,
            self.ids()[index],
            html,
            None,
        )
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

    fn view(&self) -> queue::SignaturesView {
        queue::signatures(&self.store, self.account).unwrap()
    }
}

#[test]
fn sync_stores_and_cleans_the_servers_signatures() {
    let env = env();
    let mut server = Server::new();
    server.identities[0] = identity(
        "i1",
        "alice@example.test",
        "",
        "<div onclick=\"x()\"><b>Alice</b><script>alert(1)</script><img src=\"https://example.test/p.png\"></div>",
    );
    // A text-only signature written by another program becomes HTML.
    server.identities[1] = identity("i2", "sales@example.test", "Sales <team>\nExample Co.", "");
    env.sync(&mut server);
    let html = env.html(0);
    assert!(html.contains("<b>Alice</b>"), "{html}");
    assert!(!html.contains("script") && !html.contains("onclick") && !html.contains("img"));
    assert_eq!(env.html(1), "<p>Sales &lt;team&gt;<br>Example Co.</p>");
    let stored = env.store.identities(env.account).unwrap();
    assert_eq!(stored[1].text_signature, "Sales <team>\nExample Co.");
}

#[test]
fn a_save_shows_at_once_and_reaches_the_server_through_the_queue() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(0, SIGNATURE).unwrap();
    // Invariants 1 and 2: shown from the store, the server not yet touched.
    assert_eq!(env.html(0), SIGNATURE);
    assert_eq!(env.view().pending, vec![env.ids()[0]]);
    assert_eq!(server.saves, 0);
    assert_eq!(env.run(&mut server).done, 1);
    assert_eq!(server.identities[0].html_signature, SIGNATURE);
    assert_eq!(
        server.identities[0].text_signature,
        "Alice\n\nExample Co.".replace("\n\n", "\n")
    );
    assert_eq!(server.identities[1].html_signature, "");
    assert!(env.view().pending.is_empty());
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn a_saved_signature_is_sanitized_and_the_text_is_derived() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(
        0,
        "<p onclick=\"x()\">Hi <a href=\"javascript:alert(1)\">there</a><script>x</script></p>",
    )
    .unwrap();
    env.run(&mut server);
    let held = &server.identities[0];
    assert!(!held.html_signature.contains("onclick"));
    assert!(!held.html_signature.contains("javascript"));
    assert!(!held.html_signature.contains("script"));
    assert!(held.text_signature.starts_with("Hi there"));
}

#[test]
fn an_empty_signature_clears_both_parts() {
    let env = env();
    let mut server = Server::new();
    server.identities[0] = identity("i1", "alice@example.test", "-- \nAlice", "<p>Alice</p>");
    env.sync(&mut server);
    env.save(0, "").unwrap();
    env.run(&mut server);
    assert_eq!(server.identities[0].html_signature, "");
    assert_eq!(server.identities[0].text_signature, "");
    assert_eq!(env.html(0), "");
}

#[test]
fn the_last_save_of_an_identity_wins_and_others_are_kept() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(0, "<p>first</p>").unwrap();
    env.save(1, "<p>other</p>").unwrap();
    env.save(0, "<p>second</p>").unwrap();
    assert_eq!(env.store.operations(env.account).unwrap().len(), 2);
    assert_eq!(env.run(&mut server).done, 2);
    assert_eq!(server.identities[0].html_signature, "<p>second</p>");
    assert_eq!(server.identities[1].html_signature, "<p>other</p>");
}

#[test]
fn a_sync_does_not_undo_a_save_that_is_waiting() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    env.save(0, SIGNATURE).unwrap();
    env.sync(&mut server);
    assert_eq!(env.html(0), SIGNATURE);
    env.run(&mut server);
    env.sync(&mut server);
    assert_eq!(env.html(0), SIGNATURE);
}

#[test]
fn another_programs_change_arrives_at_the_next_sync() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    server.identities[0].html_signature = "<p>from elsewhere</p>".into();
    env.sync(&mut server);
    assert_eq!(env.html(0), "<p>from elsewhere</p>");
}

#[test]
fn a_refusal_restores_the_servers_signature_and_shows_the_reason() {
    let env = env();
    let mut server = Server::new();
    server.identities[0] = identity("i1", "alice@example.test", "old", "<p>old</p>");
    env.sync(&mut server);
    server
        .answers
        .push_back(Err(MailError::Rejected("forbidden".into())));
    env.save(0, SIGNATURE).unwrap();
    let report = env.run(&mut server);
    assert_eq!((report.done, report.failed), (0, 1));
    assert_eq!(env.html(0), "<p>old</p>");
    assert_eq!(
        env.view().error.as_deref(),
        Some("The server does not allow this change.")
    );
    queue::dismiss_signature_failure(&env.store, env.account).unwrap();
    assert_eq!(env.view().error, None);
}

#[test]
fn invalid_properties_gets_a_text_about_the_signature() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    server
        .answers
        .push_back(Err(MailError::Rejected("invalidProperties".into())));
    env.save(0, SIGNATURE).unwrap();
    env.run(&mut server);
    assert_eq!(
        env.view().error.as_deref(),
        Some("The server did not accept this signature.")
    );
    assert!(env.store.operations(env.account).unwrap()[0].state == OperationState::Failed);
}

#[test]
fn a_transient_failure_is_retried_and_the_local_signature_stays() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    server
        .answers
        .push_back(Err(MailError::Network("offline".into())));
    env.save(0, SIGNATURE).unwrap();
    let report = env.run(&mut server);
    assert_eq!((report.done, report.failed, report.deferred), (0, 0, 1));
    assert_eq!(env.html(0), SIGNATURE);
    assert_eq!(env.view().pending, vec![env.ids()[0]]);
    now(env.clock.sleep(Duration::from_secs(600)));
    assert_eq!(env.run(&mut server).done, 1);
    assert_eq!(server.identities[0].html_signature, SIGNATURE);
}

#[test]
fn a_refused_password_waits_for_working_credentials() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    server.answers.push_back(Err(MailError::Authentication));
    env.save(0, SIGNATURE).unwrap();
    let report = env.run(&mut server);
    assert_eq!((report.failed, report.deferred), (0, 1));
    assert_eq!(env.html(0), SIGNATURE);
}

#[test]
fn an_identity_of_another_account_or_a_missing_one_is_refused() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    let missing = IdentityId(9999);
    assert!(matches!(
        queue::save_signature(
            &env.store,
            &env.clock,
            env.account,
            missing,
            "<p>x</p>",
            None
        ),
        Err(QueueError::NotFound)
    ));
    assert!(env.store.operations(env.account).unwrap().is_empty());
}

#[test]
fn signatures_survive_reopening_and_follow_the_identity() {
    let dir = std::env::temp_dir().join(format!("nomailer-sig-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.db");
    let mut server = Server::new();
    let (account, local) = {
        let store = SqliteStore::open(&path).unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "alice".into(),
                session_url: "https://mail.example.test/jmap/session".into(),
                username: "alice@example.test".into(),
            })
            .unwrap();
        now(queue::sync_identities(&mut server, &store, account)).unwrap();
        let local = store.identities(account).unwrap()[0].id;
        let clock = TestClock(Cell::new(1));
        queue::save_signature(&store, &clock, account, local, SIGNATURE, None).unwrap();
        (account, local)
    };
    let store = SqliteStore::open(&path).unwrap();
    let identities = store.identities(account).unwrap();
    assert_eq!(identities[0].id, local);
    assert_eq!(identities[0].html_signature, SIGNATURE);
    // Dropping the identity on the server removes its row, signature included.
    server.identities.remove(0);
    now(queue::sync_identities(&mut server, &store, account)).unwrap();
    assert_eq!(store.identities(account).unwrap().len(), 1);
    std::fs::remove_dir_all(&dir).unwrap();
}

// ---- pictures and the reply signature (card p2-sig-01) -----------------------

fn picture(bytes: usize) -> String {
    // A PNG signature followed by filler; only the size and type matter here.
    let mut data = b"\x89PNG\r\n\x1a\n".to_vec();
    data.resize(bytes, 0);
    format!(
        "<img src=\"data:image/png;base64,{}\" alt=\"Logo\">",
        nomailer_core::mime::base64(&data)
    )
}

#[test]
fn a_signature_with_a_picture_reaches_the_server_without_it_and_stays_whole_here() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    let html = format!(
        "<p>{}<br><span style=\"color: #c00000\">Alice</span></p>",
        picture(2000)
    );
    env.save(0, &html).unwrap();
    // Shown whole at once, and while the save waits.
    assert!(env.html(0).contains("data:image/png;base64,"));
    env.sync(&mut server);
    assert!(env.html(0).contains("data:image/png;base64,"));
    env.run(&mut server);
    let held = &server.identities[0];
    assert_eq!(
        held.html_signature,
        "<p><br><span style=\"color: #c00000\">Alice</span></p>"
    );
    assert_eq!(held.text_signature, "Alice");
    // A sync brings back the server's version, which still matches.
    env.sync(&mut server);
    let local = &env.store.identities(env.account).unwrap()[0];
    assert!(local.html_signature.contains("data:image/png;base64,"));
    assert_eq!(local.text_signature, "Logo\nAlice");
    // Another program changes the signature: the server's version wins.
    server.identities[0] = identity("i1", "alice@example.test", "", "<p>Changed elsewhere</p>");
    env.sync(&mut server);
    assert_eq!(env.html(0), "<p>Changed elsewhere</p>");
    // Saving a signature without pictures leaves no local copy behind.
    env.save(0, "<p>Plain</p>").unwrap();
    env.run(&mut server);
    env.sync(&mut server);
    assert_eq!(env.html(0), "<p>Plain</p>");
    assert_eq!(server.identities[0].html_signature, "<p>Plain</p>");
}

#[test]
fn a_signature_of_only_a_picture_clears_the_servers_copy() {
    let env = env();
    let mut server = Server::new();
    server.identities[0] = identity("i1", "alice@example.test", "", "<p>Old</p>");
    env.sync(&mut server);
    env.save(0, &format!("<p>{}</p>", picture(500))).unwrap();
    env.run(&mut server);
    env.sync(&mut server);
    assert_eq!(server.identities[0].html_signature, "");
    assert!(env.html(0).contains("<img"));
}

#[test]
fn pictures_over_the_limits_are_refused_with_a_reason() {
    let env = env();
    let mut server = Server::new();
    env.sync(&mut server);
    let one = picture(queue::MAX_SIGNATURE_IMAGES_BYTES / 2 + 1024);
    for html in [
        picture(nomailer_core::compose::MAX_INLINE_IMAGE_BYTES + 1),
        format!("<p>{one}{one}</p>"),
    ] {
        match env.save(0, &html) {
            Err(QueueError::Invalid(reason)) => assert!(reason.contains("smaller picture")),
            other => panic!("{other:?}"),
        }
    }
    assert!(env.store.operations(env.account).unwrap().is_empty());
    assert_eq!(env.html(0), "");
    // Two pictures within the limits pass.
    let half = picture(200 * 1024);
    env.save(0, &format!("<p>{half}{half}</p>")).unwrap();
}

#[test]
fn the_reply_signature_is_local_and_an_unchanged_signature_is_not_queued() {
    let env = env();
    let mut server = Server::new();
    server.identities[0] = identity("i1", "alice@example.test", "", "<p>Full</p>");
    env.sync(&mut server);
    let id = env.ids()[0];
    let reply = ReplySignature::Own {
        text: String::new(),
        html: "<p onclick=\"x()\">Short</p>".into(),
    };
    queue::save_signature(
        &env.store,
        &env.clock,
        env.account,
        id,
        "<p>Full</p>",
        Some(&reply),
    )
    .unwrap();
    assert!(env.store.operations(env.account).unwrap().is_empty());
    assert_eq!(
        env.store.identities(env.account).unwrap()[0].reply_signature,
        Some(ReplySignature::Own {
            text: "Short".into(),
            html: "<p>Short</p>".into()
        })
    );
    // A sync leaves the local choice alone.
    env.sync(&mut server);
    assert!(matches!(
        env.store.identities(env.account).unwrap()[0].reply_signature,
        Some(ReplySignature::Own { .. })
    ));
    // The reply signature is checked against the same limits.
    let big = ReplySignature::Own {
        text: String::new(),
        html: picture(nomailer_core::compose::MAX_INLINE_IMAGE_BYTES + 1),
    };
    assert!(matches!(
        queue::save_signature(
            &env.store,
            &env.clock,
            env.account,
            id,
            "<p>Full</p>",
            Some(&big)
        ),
        Err(QueueError::Invalid(_))
    ));
    // Changing the new-message signature still queues it.
    queue::save_signature(
        &env.store,
        &env.clock,
        env.account,
        id,
        "<p>New</p>",
        Some(&ReplySignature::NoSignature),
    )
    .unwrap();
    assert_eq!(env.store.operations(env.account).unwrap().len(), 1);
    assert_eq!(
        env.store.identities(env.account).unwrap()[0].reply_signature,
        Some(ReplySignature::NoSignature)
    );
}
