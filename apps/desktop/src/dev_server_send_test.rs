//! Sending end to end against a JMAP test server, through the shell's real
//! HTTP client, the core's queue and a SQLite store. Ignored by default;
//! needs the same variables as `dev_server_test`. Every message goes to the
//! test account's own address and is deleted at the end.
//!
//! With `NOMAILER_RECORD_DIR` set, every response body is also written to
//! that directory, for recording fixtures (they then need anonymising).

use std::sync::Arc;
use std::sync::atomic::{AtomicU8, AtomicUsize, Ordering};
use std::time::Duration;

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::mail::{EmailAddress, MailboxRole};
use nomailer_core::compose::ReplyMode;
use nomailer_core::message::render;
use nomailer_core::model::{AccountId, DraftContent, DraftId, NewAccount};
use nomailer_core::queue::{self, RunReport};
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use nomailer_core::shell::{Clock, HttpClient, Store};
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Value, json};

use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};

pub(crate) const ONLINE: u8 = 0;
/// Every request fails before it is sent.
const OFFLINE: u8 = 1;
/// The next request that submits mail is sent, but its response is lost.
const LOSE_SUBMISSION: u8 = 2;
/// The next `Mailbox/set` or `Email/set` reaches the server; its answer is
/// lost (card p4-19).
pub(crate) const LOSE_SET: u8 = 3;

/// The real client, with switchable failures and optional recording.
#[derive(Clone)]
pub(crate) struct TestHttp {
    inner: ReqwestHttp,
    mode: Arc<AtomicU8>,
    record: Option<std::path::PathBuf>,
}

/// Numbers recorded responses across connections.
static RECORDED: AtomicUsize = AtomicUsize::new(0);

impl HttpClient for TestHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let mode = self.mode.load(Ordering::SeqCst);
        if mode == OFFLINE {
            return Err(HttpError::Network("offline (test)".into()));
        }
        let submits = request
            .body
            .windows(b"EmailSubmission/set".len())
            .any(|w| w == b"EmailSubmission/set");
        let names: Vec<String> = serde_json::from_slice::<Value>(&request.body)
            .ok()
            .and_then(|v| v.get("methodCalls").cloned())
            .and_then(|c| c.as_array().cloned())
            .map(|calls| {
                calls
                    .iter()
                    .filter_map(|c| c.get(0).and_then(Value::as_str))
                    .map(|n| n.replace('/', "-"))
                    .collect()
            })
            .unwrap_or_default();
        let response = self.inner.send(request).await?;
        if let Some(dir) = &self.record {
            let n = RECORDED.fetch_add(1, Ordering::SeqCst);
            let name = if names.is_empty() {
                "get".to_owned()
            } else {
                names.join("+")
            };
            std::fs::write(dir.join(format!("{n:03}-{name}.json")), &response.body).unwrap();
        }
        if mode == LOSE_SET && names.iter().any(|n| n == "Mailbox-set" || n == "Email-set") {
            self.mode.store(ONLINE, Ordering::SeqCst);
            return Err(HttpError::Network("response lost (test)".into()));
        }
        if mode == LOSE_SUBMISSION && submits {
            self.mode.store(ONLINE, Ordering::SeqCst);
            return Err(HttpError::Network("response lost (test)".into()));
        }
        Ok(response)
    }
}

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

pub(crate) struct Env {
    pub(crate) backend: JmapMailBackend<TestHttp>,
    pub(crate) mode: Arc<AtomicU8>,
    pub(crate) store: SqliteStore,
    pub(crate) account: AccountId,
    pub(crate) me: String,
    pub(crate) tag: String,
}

pub(crate) async fn setup(store: SqliteStore) -> Env {
    setup_as(store, "NOMAILER_DEV_USER", "NOMAILER_DEV_PASSWORD").await
}

/// [`setup`] for the account whose user name and password are in the
/// environment variables `user` and `password`.
pub(crate) async fn setup_as(store: SqliteStore, user: &str, password: &str) -> Env {
    let url = var("NOMAILER_DEV_URL");
    let credentials = Credentials {
        username: var(user),
        password: var(password),
    };
    let mode = Arc::new(AtomicU8::new(ONLINE));
    let http = TestHttp {
        inner: ReqwestHttp::new().unwrap(),
        mode: Arc::clone(&mode),
        record: std::env::var_os("NOMAILER_RECORD_DIR").map(Into::into),
    };
    let mut backend = JmapMailBackend::connect(http, &url, &credentials)
        .await
        .unwrap();
    let account = match store.accounts().unwrap().first() {
        Some(a) => a.id,
        None => store
            .create_account(&NewAccount {
                name: "dev".into(),
                session_url: url.clone(),
                username: credentials.username.clone(),
            })
            .unwrap(),
    };
    sync_account(&mut backend, &store, account).await.unwrap();
    queue::sync_identities(&mut backend, &store, account)
        .await
        .unwrap();
    let me = store.identities(account).unwrap()[0].email.clone();
    let mut tag = [0u8; 6];
    nomailer_core::shell::Random::fill_bytes(&OsRandom, &mut tag);
    let tag: String = tag.iter().map(|b| format!("{b:02x}")).collect();
    Env {
        backend,
        mode,
        store,
        account,
        me,
        tag,
    }
}

impl Env {
    pub(crate) fn content(&self, subject: &str, body: &str) -> DraftContent {
        DraftContent {
            plain_text: false,
            sensitivity: Default::default(),
            importance: Default::default(),
            on_behalf_of: None,
            identity: Some(self.store.identities(self.account).unwrap()[0].id),
            to: vec![EmailAddress {
                name: Some("Dev Test".into()),
                email: self.me.clone(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: format!("nomailer test {} {subject}", self.tag),
            body_html: body.into(),
            receipts: Default::default(),
        }
    }

    pub(crate) async fn run(&mut self) -> RunReport {
        queue::run_due(&mut self.backend, &self.store, &SystemClock, self.account)
            .await
            .unwrap()
    }

    fn wake(&self) {
        self.store
            .wake_operations(self.account, SystemClock.now_unix_millis())
            .unwrap();
    }

    /// The server's emails whose subject contains this run's tag:
    /// (id, messageId, is draft, mailbox roles).
    pub(crate) async fn copies(&self) -> Vec<(String, String, bool, Vec<MailboxRole>)> {
        self.copies_matching(&self.tag).await
    }

    pub(crate) async fn copies_matching(
        &self,
        subject: &str,
    ) -> Vec<(String, String, bool, Vec<MailboxRole>)> {
        let account = self.backend.client().session().account_id.clone();
        let results = self
            .backend
            .client()
            .call(&[
                (
                    "Email/query",
                    json!({ "accountId": account, "filter": { "subject": subject } }),
                ),
                (
                    "Email/get",
                    json!({
                        "accountId": account,
                        "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
                        "properties": ["messageId", "keywords", "mailboxIds"],
                    }),
                ),
            ])
            .await
            .unwrap();
        let mailboxes = self.store.mailboxes(self.account).unwrap();
        results[1].as_ref().unwrap()["list"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let roles = e["mailboxIds"]
                    .as_object()
                    .unwrap()
                    .keys()
                    .filter_map(|k| {
                        mailboxes
                            .iter()
                            .find(|m| m.remote_id.0 == *k)
                            .and_then(|m| m.role)
                    })
                    .collect();
                (
                    e["id"].as_str().unwrap().to_owned(),
                    e["messageId"][0].as_str().unwrap_or_default().to_owned(),
                    e["keywords"].get("$draft").is_some(),
                    roles,
                )
            })
            .collect()
    }

    /// Waits until the server shows `n` copies (delivery and indexing are
    /// asynchronous), then returns them.
    async fn wait_for(&self, n: usize) -> Vec<(String, String, bool, Vec<MailboxRole>)> {
        self.wait_until(|c| c.len() >= n).await
    }

    pub(crate) async fn wait_until(
        &self,
        done: impl Fn(&[(String, String, bool, Vec<MailboxRole>)]) -> bool,
    ) -> Vec<(String, String, bool, Vec<MailboxRole>)> {
        for _ in 0..30 {
            let copies = self.copies().await;
            if done(&copies) {
                return copies;
            }
            SystemClock.sleep(Duration::from_secs(1)).await;
        }
        self.copies().await
    }

    /// Deletes this run's messages, and those of earlier runs that failed
    /// before cleaning up.
    pub(crate) async fn cleanup(&self) {
        let ids: Vec<String> = self
            .copies_matching("nomailer test")
            .await
            .into_iter()
            .map(|c| c.0)
            .collect();
        let account = self.backend.client().session().account_id.clone();
        self.backend
            .client()
            .call(&[("Email/set", json!({ "accountId": account, "destroy": ids }))])
            .await
            .unwrap();
    }

    fn draft_message_id(&self, draft: DraftId) -> String {
        self.store.draft(draft).unwrap().unwrap().message_id
    }
}

fn count(
    copies: &[(String, String, bool, Vec<MailboxRole>)],
    mid: &str,
    role: MailboxRole,
) -> usize {
    copies
        .iter()
        .filter(|c| c.1 == mid && c.3.contains(&role))
        .count()
}

const BODY: &str = "<p>Hello <strong>bold</strong> and <em>italic</em>.</p>\
    <ul><li><p>first</p></li><li><p>second</p></li></ul>\
    <p><a href=\"https://www.example.org/\">a link</a></p>";

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_drafts_send_reply_forward() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;

        // A draft saved twice leaves one copy in Drafts.
        let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        let mid = env.draft_message_id(draft);
        queue::save_draft(
            &env.store,
            &SystemClock,
            draft,
            env.content("send", "<p>v1</p>"),
        )
        .unwrap();
        assert_eq!(env.run().await.done, 1);
        let first = env.store.draft(draft).unwrap().unwrap().remote_id.unwrap();
        queue::save_draft(&env.store, &SystemClock, draft, env.content("send", BODY)).unwrap();
        assert_eq!(env.run().await.done, 1);
        let second = env.store.draft(draft).unwrap().unwrap().remote_id.unwrap();
        assert_ne!(first, second);
        let copies = env
            .wait_until(|c| c.iter().any(|c| c.1 == mid && c.0 == second.0))
            .await;
        assert_eq!(count(&copies, &mid, MailboxRole::Drafts), 1, "{copies:?}");

        // Sending moves it to Sent and delivers it once to the Inbox.
        queue::send_draft(&env.store, &SystemClock, draft, env.content("send", BODY)).unwrap();
        assert_eq!(env.run().await.done, 1);
        assert!(env.store.draft(draft).unwrap().is_none());
        let copies = env
            .wait_until(|c| {
                count(c, &mid, MailboxRole::Inbox) == 1 && count(c, &mid, MailboxRole::Drafts) == 0
            })
            .await;
        assert_eq!(count(&copies, &mid, MailboxRole::Drafts), 0, "{copies:?}");
        assert_eq!(count(&copies, &mid, MailboxRole::Sent), 1, "{copies:?}");
        assert_eq!(count(&copies, &mid, MailboxRole::Inbox), 1, "{copies:?}");
        assert!(copies.iter().all(|c| !c.2), "{copies:?}");

        // The delivered message has both parts.
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        let inbox = env
            .store
            .mailboxes(env.account)
            .unwrap()
            .into_iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .unwrap();
        let received = env
            .store
            .emails_in_mailbox(inbox.id, nomailer_core::model::ListSort::default(), 0, 50)
            .unwrap()
            .into_iter()
            .find(|e| e.subject.as_deref().is_some_and(|s| s.contains(&env.tag)))
            .unwrap();
        let raw = raw_message(&mut env.backend, &env.store, received.id, 0)
            .await
            .unwrap();
        let raw_text = String::from_utf8_lossy(&raw);
        assert!(raw_text.contains("multipart/alternative"), "no alternative");
        assert!(!raw_text.contains("Bcc:"));
        let rendered = render(&raw);
        assert!(rendered.html.unwrap().contains("<strong>bold</strong>"));
        let text = rendered.text.unwrap().replace("\r\n", "\n");
        assert!(text.contains("- first\n- second"), "{text}");
        assert!(text.contains("a link <https://www.example.org/>"), "{text}");

        // Reply all and forward keep the thread.
        for (mode, subject_prefix, threaded) in [
            (ReplyMode::ReplyAll, "Re: ", true),
            (ReplyMode::Forward, "Fwd: ", false),
        ] {
            let reply =
                queue::create_reply(&env.store, &OsRandom, &SystemClock, received.id, &raw, mode)
                    .unwrap();
            let stored = env.store.draft(reply).unwrap().unwrap();
            assert!(stored.content.subject.starts_with(subject_prefix));
            assert_eq!(stored.references.last(), Some(&mid));
            let mut content = stored.content.clone();
            // The original is in the body after Outlook's header block
            // (card ux-91, D89); the answer goes above it.
            assert!(
                stored
                    .content
                    .body_html
                    .starts_with("<hr><p><strong>From:</strong>"),
                "{mode:?}"
            );
            content.body_html = format!("<p>Answer</p>{}", stored.content.body_html);
            if content.to.is_empty() {
                content.to = env.content("", "").to;
            }
            let reply_mid = stored.message_id.clone();
            queue::send_draft(&env.store, &SystemClock, reply, content).unwrap();
            // The send, then the answered or forwarded keyword on the
            // original (p4-19); the change may run in the same pass or the next.
            let first = env.run().await.done;
            assert_eq!(first + env.run().await.done, 2);
            let copies = env
                .wait_until(|c| {
                    c.iter()
                        .any(|c| c.1 == reply_mid && c.3.contains(&MailboxRole::Sent))
                })
                .await;
            let copy = copies
                .iter()
                .find(|c| c.1 == reply_mid && c.3.contains(&MailboxRole::Sent))
                .unwrap()
                .0
                .clone();
            let raw = env
                .backend
                .client()
                .download(&blob_of(&env, &copy).await, "m.eml", "message/rfc822")
                .await
                .unwrap();
            let text = String::from_utf8_lossy(&raw).to_string();
            assert!(text.contains(&format!("References: <{mid}>")), "{mode:?}");
            assert_eq!(
                text.contains(&format!("In-Reply-To: <{mid}>")),
                threaded,
                "{mode:?}"
            );
            assert!(text.contains("Sent: "), "{mode:?}");
            assert!(text.contains("Hello"), "{mode:?}");
        }

        // A discarded draft leaves nothing on the server.
        let gone = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        let gone_mid = env.draft_message_id(gone);
        queue::save_draft(
            &env.store,
            &SystemClock,
            gone,
            env.content("discard", "<p>x</p>"),
        )
        .unwrap();
        assert_eq!(env.run().await.done, 1);
        queue::discard_draft(&env.store, &SystemClock, gone).unwrap();
        assert_eq!(env.run().await.done, 1);
        SystemClock.sleep(Duration::from_secs(2)).await;
        assert!(env.copies().await.iter().all(|c| c.1 != gone_mid));

        env.cleanup().await;
    });
}

async fn blob_of(env: &Env, id: &str) -> String {
    let account = env.backend.client().session().account_id.clone();
    let results = env
        .backend
        .client()
        .call(&[(
            "Email/get",
            json!({ "accountId": account, "ids": [id], "properties": ["blobId"] }),
        )])
        .await
        .unwrap();
    results[0].as_ref().unwrap()["list"][0]["blobId"]
        .as_str()
        .unwrap()
        .to_owned()
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_send_is_exactly_once() {
    let path = std::env::temp_dir().join(format!(
        "nomailer-send-test-{}.sqlite3",
        SystemClock.now_unix_millis()
    ));
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open(&path).unwrap()).await;

        // Offline: nothing reaches the server and the send waits.
        let offline =
            queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        let offline_mid = env.draft_message_id(offline);
        queue::send_draft(
            &env.store,
            &SystemClock,
            offline,
            env.content("offline", BODY),
        )
        .unwrap();
        env.mode.store(OFFLINE, Ordering::SeqCst);
        let report = env.run().await;
        assert_eq!((report.done, report.deferred), (0, 1));
        let entry = &queue::outbox(&env.store, &SystemClock, env.account).unwrap()[0];
        assert!(entry.sending && !entry.failed && entry.error.is_some());

        // Back online: it goes out once.
        env.mode.store(ONLINE, Ordering::SeqCst);
        env.wake();
        assert_eq!(env.run().await.done, 1);

        // The submission's response is lost, then the app "crashes" with the
        // operation in flight and starts again.
        let lost = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        let lost_mid = env.draft_message_id(lost);
        queue::send_draft(&env.store, &SystemClock, lost, env.content("lost", BODY)).unwrap();
        env.mode.store(LOSE_SUBMISSION, Ordering::SeqCst);
        assert_eq!(env.run().await.deferred, 1);
        let op = env.store.operations(env.account).unwrap()[0].id;
        assert!(env.store.begin_attempt(op).unwrap());
        let Env {
            backend,
            store,
            tag,
            ..
        } = env;
        drop(backend);
        drop(store);
        let mut env = setup(SqliteStore::open(&path).unwrap()).await;
        env.tag = tag;
        env.store.reset_in_flight().unwrap();
        assert!(env.store.draft(lost).unwrap().unwrap().unconfirmed);
        env.wake();
        assert_eq!(env.run().await.done, 1);
        assert!(env.store.draft(lost).unwrap().is_none());

        env.wait_for(4).await;
        // Give a duplicate, if there were one, time to arrive.
        SystemClock.sleep(Duration::from_secs(5)).await;
        let copies = env.copies().await;
        for mid in [&offline_mid, &lost_mid] {
            assert_eq!(count(&copies, mid, MailboxRole::Sent), 1, "{copies:?}");
            assert_eq!(count(&copies, mid, MailboxRole::Inbox), 1, "{copies:?}");
            assert_eq!(count(&copies, mid, MailboxRole::Drafts), 0, "{copies:?}");
        }
        assert_eq!(copies.len(), 4, "{copies:?}");

        env.cleanup().await;
    });
    let _ = std::fs::remove_file(&path);
}

/// Card ux-92: a message with a file is sent to the test account itself, then
/// forwarded; the forward draft starts with the file as an attachment and the
/// delivered forward carries its exact bytes. Mail only to the account itself;
/// everything is deleted at the end.
#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_forward_attachments() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let file: Vec<u8> = (0..4000_u32).map(|n| (n % 251) as u8).collect();

        let draft = queue::create_draft(&env.store, &OsRandom, &SystemClock, env.account).unwrap();
        let mid = env.draft_message_id(draft);
        queue::save_draft(
            &env.store,
            &SystemClock,
            draft,
            env.content("fwdatt", "<p>with a file</p>"),
        )
        .unwrap();
        queue::add_attachment(&env.store, &SystemClock, draft, "data.bin", &file).unwrap();
        queue::send_draft(
            &env.store,
            &SystemClock,
            draft,
            env.content("fwdatt", "<p>with a file</p>"),
        )
        .unwrap();
        env.run().await;
        env.wait_until(|c| count(c, &mid, MailboxRole::Inbox) == 1)
            .await;
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        let inbox = env
            .store
            .mailboxes(env.account)
            .unwrap()
            .into_iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .unwrap();
        let received = env
            .store
            .emails_in_mailbox(inbox.id, nomailer_core::model::ListSort::default(), 0, 50)
            .unwrap()
            .into_iter()
            .find(|e| e.subject.as_deref().is_some_and(|s| s.contains(&env.tag)))
            .unwrap();
        let raw = raw_message(&mut env.backend, &env.store, received.id, 0)
            .await
            .unwrap();

        let made = queue::create_reply_within(
            &env.store,
            &OsRandom,
            &SystemClock,
            received.id,
            &raw,
            ReplyMode::Forward,
            |_| queue::MAX_ATTACHMENT_BYTES,
        )
        .unwrap();
        assert!(made.notice.is_none());
        let chips = env.store.draft_attachments(made.draft).unwrap();
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].name, "data.bin");
        let stored = env.store.draft(made.draft).unwrap().unwrap();
        let fwd_mid = stored.message_id.clone();
        let mut content = stored.content.clone();
        content.body_html = "<p>Forwarded</p>".into();
        content.to = env.content("", "").to;
        queue::send_draft(&env.store, &SystemClock, made.draft, content).unwrap();
        env.run().await;
        env.wait_until(|c| count(c, &fwd_mid, MailboxRole::Inbox) == 1)
            .await;
        sync_account(&mut env.backend, &env.store, env.account)
            .await
            .unwrap();
        let delivered = env
            .store
            .emails_in_mailbox(inbox.id, nomailer_core::model::ListSort::default(), 0, 50)
            .unwrap()
            .into_iter()
            .find(|e| {
                e.subject
                    .as_deref()
                    .is_some_and(|s| s.starts_with("Fwd:") && s.contains(&env.tag))
            })
            .unwrap();
        let raw = raw_message(&mut env.backend, &env.store, delivered.id, 0)
            .await
            .unwrap();
        let (info, bytes) = nomailer_core::attachment::extract(&raw, 0).unwrap();
        println!(
            "forward delivered with attachment, bytes equal: {}",
            bytes == file
        );
        assert_eq!(info.name, "data.bin");
        assert_eq!(bytes, file);

        env.cleanup().await;
    });
}
