//! The JMAP backend against responses recorded from the reference server
//! (see `fixtures/README.md`), through a scripted `HttpClient`.

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::mail::{
    ChangeTracking, ChangesOutcome, EmailChange, Keyword, MailBackend, MailChanges, MailError,
    MailboxRole, PageAsk, PageCursor, PageRequest, RawFetch, RemoteEmailId, RemoteMailboxId,
    Removed, ServerBudget, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::model::QuotaStatus;
use nomailer_core::shell::HttpClient;
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use serde_json::Value;

const SERVER: &str = "http://127.0.0.1:18080";

/// A recorded response, embedded at compile time.
macro_rules! fixture {
    ($name:literal) => {
        include_bytes!(concat!("../fixtures/", $name)).as_slice()
    };
}

fn now<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the scripted client never waits"),
    }
}

/// Answers requests in order from a script and keeps what was sent.
#[derive(Default)]
struct Scripted {
    responses: RefCell<VecDeque<Result<HttpResponse, HttpError>>>,
    sent: RefCell<Vec<HttpRequest>>,
}

impl Scripted {
    fn with(responses: &[(u16, &[u8])]) -> Self {
        let s = Self::default();
        for (status, body) in responses {
            s.push(*status, body);
        }
        s
    }

    fn push(&self, status: u16, body: &[u8]) {
        self.responses.borrow_mut().push_back(Ok(HttpResponse {
            status,
            headers: Vec::new(),
            body: body.to_vec(),
        }));
    }

    fn body(&self, index: usize) -> Value {
        serde_json::from_slice(&self.sent.borrow()[index].body).unwrap()
    }
}

impl HttpClient for &Scripted {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.sent.borrow_mut().push(request);
        self.responses
            .borrow_mut()
            .pop_front()
            .unwrap_or(Err(HttpError::Network("no scripted response".into())))
    }
}

fn credentials() -> Credentials {
    Credentials {
        username: "alice@example.test".into(),
        password: "not-a-real-password".into(),
    }
}

fn connect(http: &Scripted) -> JmapMailBackend<&Scripted> {
    http.push(200, fixture!("session.json"));
    now(JmapMailBackend::connect(http, SERVER, &credentials())).unwrap()
}

#[test]
fn an_access_token_is_sent_as_a_bearer_credential() {
    let http = Scripted::default();
    http.push(200, fixture!("session.json"));
    let backend = now(JmapMailBackend::connect_bearer(
        &http,
        SERVER,
        "not-a-real-token",
    ))
    .unwrap();
    assert_eq!(backend.client().session().account_id, "c");
    let sent = http.sent.borrow();
    let auth = sent[0]
        .headers
        .iter()
        .find(|(k, _)| k == "Authorization")
        .unwrap();
    assert_eq!(auth.1, "Bearer not-a-real-token");
}

#[test]
fn the_fingerprint_is_the_mail_account_id_and_sends_nothing() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    let before = http.sent.borrow().len();
    assert_eq!(
        now(backend.fingerprint()).unwrap().as_deref(),
        Some("jmap1:c")
    );
    assert_eq!(http.sent.borrow().len(), before);
}

#[test]
fn session_discovery_and_capabilities() {
    let http = Scripted::default();
    let backend = connect(&http);
    let sent = http.sent.borrow();
    assert_eq!(sent[0].method, "GET");
    assert_eq!(sent[0].url, "http://127.0.0.1:18080/.well-known/jmap");
    let auth = sent[0]
        .headers
        .iter()
        .find(|(k, _)| k == "Authorization")
        .unwrap();
    assert!(auth.1.starts_with("Basic "));
    // The recorded session names https://mail.example.test; requests stay
    // on the origin the user gave.
    let session = backend.client().session();
    assert_eq!(session.api_url, "http://127.0.0.1:18080/jmap/");
    assert_eq!(session.account_id, "c");
    let caps = backend.capabilities();
    assert_eq!(caps.sync_scope, SyncScopeKind::Account);
    assert_eq!(caps.change_tracking, ChangeTracking::Exact);
    assert!(caps.email_in_several_mailboxes);
}

#[test]
fn refused_credentials() {
    let http = Scripted::with(&[(401, b"")]);
    let result = now(JmapMailBackend::connect(&http, SERVER, &credentials()));
    assert_eq!(result.unwrap_err(), MailError::Authentication);
}

#[test]
fn plain_http_to_a_remote_host_is_refused_before_sending() {
    let http = Scripted::default();
    let result = now(JmapMailBackend::connect(
        &http,
        "http://mail.example.com",
        &credentials(),
    ));
    assert!(matches!(result, Err(MailError::InvalidReference(_))));
    assert!(http.sent.borrow().is_empty());
}

#[test]
fn session_without_mail_is_refused() {
    let http = Scripted::with(&[(
        200,
        br#"{"capabilities":{"urn:ietf:params:jmap:core":{}},"accounts":{},"primaryAccounts":{},"username":"u","apiUrl":"/jmap/","downloadUrl":"/d","uploadUrl":"/u","eventSourceUrl":"/e","state":"1"}"#,
    )]);
    let result = now(JmapMailBackend::connect(&http, SERVER, &credentials()));
    assert!(matches!(result, Err(MailError::Unsupported(_))));
}

#[test]
fn mailboxes() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("mailbox-get.json"));
    let list = now(backend.list_mailboxes()).unwrap();
    let request = http.body(1);
    assert_eq!(request["methodCalls"][0][0], "Mailbox/get");
    assert_eq!(request["methodCalls"][0][1]["accountId"], "c");
    let inbox = list
        .iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
        .unwrap();
    assert_eq!(inbox.name, "Inbox");
    assert_eq!(inbox.total_emails, Some(60));
    assert!(inbox.unread_emails.is_some());
    let trash = list
        .iter()
        .find(|m| m.role == Some(MailboxRole::Trash))
        .unwrap();
    assert_eq!(trash.name, "Deleted Items");
    assert!(
        list.iter()
            .any(|m| m.name == "Projects" && m.role.is_none())
    );
}

#[test]
fn first_page_of_the_inbox() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-query-get.json"));
    let page = now(backend.list_emails(
        &RemoteMailboxId("a".into()),
        &PageRequest {
            limit: 3,
            after: None,
        },
    ))
    .unwrap();
    let request = http.body(1);
    assert_eq!(request["methodCalls"][0][0], "Email/query");
    assert_eq!(request["methodCalls"][0][1]["filter"]["inMailbox"], "a");
    assert_eq!(request["methodCalls"][1][1]["#ids"]["resultOf"], "0");
    assert_eq!(page.total, Some(60));
    assert_eq!(page.next, Some(PageCursor("3".into())));
    assert_eq!(page.emails.len(), 3);
    let first = &page.emails[0];
    assert_eq!(
        first.subject.as_deref(),
        Some("Newsletter with remote images")
    );
    assert_eq!(first.mailboxes, [RemoteMailboxId("a".into())]);
    assert_eq!(first.from[0].email, "carol.jones@example.org");
    assert_eq!(first.received_at, Some(1_795_167_535)); // 2026-11-20T09:38:55Z
    assert!(!first.keywords.contains(&Keyword::new(Keyword::SEEN)));
    assert!(first.preview.is_some());
    // Newest first, as the query returned them.
    assert!(page.emails[0].received_at > page.emails[2].received_at);

    http.push(200, fixture!("email-query-get.json"));
    now(backend.list_emails(
        &RemoteMailboxId("a".into()),
        &PageRequest {
            limit: 3,
            after: page.next.clone(),
        },
    ))
    .unwrap();
    assert_eq!(http.body(2)["methodCalls"][0][1]["position"], 3);
}

#[test]
fn summaries_by_id() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-get.json"));
    let ids = [
        RemoteEmailId("eaaaaab".into()),
        RemoteEmailId("iaaaaac".into()),
    ];
    let list = now(backend.get_emails(&ids)).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(http.body(1)["methodCalls"][0][1]["ids"][1], "iaaaaac");
}

/// Summaries by id are asked for at most `maxObjectsInGet` at a time
/// (card ux-39): the repair of a folder may ask for thousands of unlisted
/// ids at once, which one `Email/get` could not hold.
#[test]
fn summaries_by_id_follow_the_session_limit() {
    let http = Scripted::default();
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace("\"maxObjectsInGet\":500", "\"maxObjectsInGet\":2");
    assert!(session.contains("\"maxObjectsInGet\":2"));
    http.push(200, session.as_bytes());
    let mut backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    http.push(200, fixture!("email-get.json"));
    http.push(200, fixture!("email-get.json"));
    let ids: Vec<RemoteEmailId> = ["eaaaaab", "iaaaaac", "zaaaaad"]
        .map(|i| RemoteEmailId(i.into()))
        .to_vec();
    let list = now(backend.get_emails(&ids)).unwrap();
    assert_eq!(http.sent.borrow().len(), 3);
    assert_eq!(
        http.body(1)["methodCalls"][0][1]["ids"],
        serde_json::json!(["eaaaaab", "iaaaaac"])
    );
    assert_eq!(
        http.body(2)["methodCalls"][0][1]["ids"],
        serde_json::json!(["zaaaaad"])
    );
    // Each answer holds the two recorded emails.
    assert_eq!(list.len(), 4);
    // Nothing to ask for, nothing sent.
    assert!(now(backend.get_emails(&[])).unwrap().is_empty());
    assert_eq!(http.sent.borrow().len(), 3);
}

#[test]
fn raw_message_download() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-get-blob.json"));
    http.push(200, fixture!("message-0.eml"));
    let raw = now(backend.fetch_raw(&RemoteEmailId("eaaaaab".into()))).unwrap();
    assert_eq!(raw, fixture!("message-0.eml"));
    let sent = http.sent.borrow();
    assert!(
        sent[2]
            .url
            .starts_with("http://127.0.0.1:18080/jmap/download/c/"),
        "{}",
        sent[2].url
    );
    assert!(
        sent[2]
            .url
            .ends_with("/message.eml?accept=message%2Frfc822")
    );
}

/// Several bodies for the prefetch (card ux-35): one `Email/get` of the blob
/// ids, then the downloads in the order asked; an id the server no longer
/// has is left out. Synthetic response in the shape of `email-get-blob.json`.
#[test]
fn raw_messages_in_one_get() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    // The path of a server without blob management (card perf-07).
    backend.set_blob_get(false);
    assert!(!backend.raw_fetch().batched);
    http.push(
        200,
        br#"{"methodResponses":[["Email/get",{"accountId":"c","state":"saq","list":[{"blobId":"b2","id":"e2"},{"blobId":"b1","id":"e1"}],"notFound":["e3"]},"0"]],"sessionState":"e6a7c6e2"}"#,
    );
    http.push(200, b"Subject: one\r\n\r\nfirst");
    http.push(200, b"Subject: three\r\n\r\nsecond");
    let ids: Vec<RemoteEmailId> = ["e1", "e3", "e2"]
        .iter()
        .map(|i| RemoteEmailId((*i).into()))
        .collect();
    let got = now(backend.fetch_raws(&ids, 8 * 1024 * 1024)).unwrap();
    assert_eq!(
        got,
        vec![
            (ids[0].clone(), b"Subject: one\r\n\r\nfirst".to_vec()),
            (ids[2].clone(), b"Subject: three\r\n\r\nsecond".to_vec()),
        ]
    );
    let sent = http.sent.borrow();
    assert_eq!(sent.len(), 4, "the session, one get and two downloads");
    drop(sent);
    assert_eq!(
        http.body(1)["methodCalls"][0][1]["ids"],
        serde_json::json!(["e1", "e3", "e2"])
    );
    let sent = http.sent.borrow();
    assert!(
        sent[2].url.contains("/jmap/download/c/b1/"),
        "{}",
        sent[2].url
    );
    assert!(
        sent[3].url.contains("/jmap/download/c/b2/"),
        "{}",
        sent[3].url
    );
}

/// Once `max_bytes` octets came, the rest is left for the next call.
#[test]
fn raw_messages_stop_at_the_byte_limit() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    backend.set_blob_get(false);
    http.push(
        200,
        br#"{"methodResponses":[["Email/get",{"accountId":"c","state":"saq","list":[{"blobId":"b1","id":"e1"},{"blobId":"b2","id":"e2"}],"notFound":[]},"0"]],"sessionState":"e6a7c6e2"}"#,
    );
    http.push(200, b"0123456789");
    let ids: Vec<RemoteEmailId> = ["e1", "e2"]
        .iter()
        .map(|i| RemoteEmailId((*i).into()))
        .collect();
    let got = now(backend.fetch_raws(&ids, 10)).unwrap();
    assert_eq!(got.len(), 1);
    assert_eq!(http.sent.borrow().len(), 3);
}

/// The session of `session.json` without blob management (RFC 9404).
fn connect_without_blob(http: &Scripted) -> JmapMailBackend<&Scripted> {
    let mut session: Value = serde_json::from_slice(fixture!("session.json")).unwrap();
    let blob = "urn:ietf:params:jmap:blob";
    session["capabilities"]
        .as_object_mut()
        .unwrap()
        .remove(blob);
    session["accounts"]["c"]["accountCapabilities"]
        .as_object_mut()
        .unwrap()
        .remove(blob);
    http.push(200, &serde_json::to_vec(&session).unwrap());
    now(JmapMailBackend::connect(http, SERVER, &credentials())).unwrap()
}

/// What the prefetch is told (card perf-07, D109): with blob management a
/// group is one request; the groups run up to `maxConcurrentRequests` at
/// once (4 in the session). Without it, one request per message.
#[test]
fn raw_fetch_follows_the_session() {
    let http = Scripted::default();
    let backend = connect(&http);
    assert_eq!(
        backend.raw_fetch(),
        RawFetch {
            batched: true,
            max_parallel: 4,
            budget: ServerBudget::Measured,
        }
    );
    let http = Scripted::default();
    let mut without = connect_without_blob(&http);
    assert_eq!(
        without.raw_fetch(),
        RawFetch {
            batched: false,
            max_parallel: 4,
            budget: ServerBudget::Measured,
        }
    );
    // Asking for `Blob/get` cannot turn it on where the server lacks it.
    without.set_blob_get(true);
    assert!(!without.raw_fetch().batched);
}

/// A group through `Blob/get` (card perf-07, D109): one request with
/// `Email/get` of the blob ids and `Blob/get` by a result reference, the
/// blob capability named in `using`. A blob returned whole is decoded; one
/// returned truncated is downloaded on its own; one the server does not
/// return is left out. Synthetic answers in the shape of RFC 9404.
#[test]
fn raw_messages_through_blob_get() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    // "Subject: one\r\n\r\nfirst" in base64.
    http.push(
        200,
        br#"{"methodResponses":[["Email/get",{"accountId":"c","state":"saq","list":[{"blobId":"b1","id":"e1"},{"blobId":"b2","id":"e2"},{"blobId":"b3","id":"e3"}],"notFound":["e4"]},"0"],["Blob/get",{"accountId":"c","list":[{"id":"b1","data:asBase64":"U3ViamVjdDogb25lDQoNCmZpcnN0","size":21},{"id":"b2","data:asBase64":"U3Vi","isTruncated":true,"size":23}],"notFound":["b3"]},"1"]],"sessionState":"e6a7c6e2"}"#,
    );
    http.push(200, b"Subject: two\r\n\r\nsecond");
    let ids: Vec<RemoteEmailId> = ["e1", "e2", "e3", "e4"]
        .iter()
        .map(|i| RemoteEmailId((*i).into()))
        .collect();
    let got = now(backend.fetch_raws(&ids, 8 * 1024 * 1024)).unwrap();
    assert_eq!(
        got,
        vec![
            (ids[0].clone(), b"Subject: one\r\n\r\nfirst".to_vec()),
            (ids[1].clone(), b"Subject: two\r\n\r\nsecond".to_vec()),
        ]
    );
    assert_eq!(
        http.sent.borrow().len(),
        3,
        "the session, one call, one download"
    );
    let body = http.body(1);
    assert!(
        body["using"]
            .as_array()
            .unwrap()
            .contains(&Value::from("urn:ietf:params:jmap:blob"))
    );
    assert_eq!(methods(&http, 1), ["Email/get", "Blob/get"]);
    let blob = &body["methodCalls"][1][1];
    assert_eq!(blob["#ids"]["resultOf"], "0");
    assert_eq!(blob["#ids"]["path"], "/list/*/blobId");
    assert_eq!(
        blob["properties"],
        serde_json::json!(["data:asBase64", "size"])
    );
    assert!(http.sent.borrow()[2].url.contains("/jmap/download/c/b2/"));
}

/// A server that refuses `Blob/get` still gives the blob ids: the group is
/// downloaded one message at a time.
#[test]
fn a_refused_blob_get_falls_back_to_downloads() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(
        200,
        br#"{"methodResponses":[["Email/get",{"accountId":"c","state":"saq","list":[{"blobId":"b1","id":"e1"}],"notFound":[]},"0"],["error",{"type":"unknownMethod"},"1"]],"sessionState":"e6a7c6e2"}"#,
    );
    http.push(200, b"Subject: one\r\n\r\nfirst");
    let ids = vec![RemoteEmailId("e1".into())];
    let got = now(backend.fetch_raw_groups(std::slice::from_ref(&ids), 8 * 1024 * 1024));
    assert_eq!(
        got.groups[0].as_ref().unwrap(),
        &vec![(ids[0].clone(), b"Subject: one\r\n\r\nfirst".to_vec())]
    );
    assert!(http.sent.borrow()[2].url.contains("/jmap/download/c/b1/"));
    // The download counts against the speed's requests a minute (D109).
    assert_eq!(got.requests, 2);
}

/// Groups are answered each on its own (card perf-07): a group whose
/// request fails does not lose the one that came, with or without blob
/// management.
#[test]
fn groups_are_answered_each_on_their_own() {
    for blob in [true, false] {
        let http = Scripted::default();
        let mut backend = if blob {
            connect(&http)
        } else {
            connect_without_blob(&http)
        };
        if blob {
            http.push(
                200,
                br#"{"methodResponses":[["Email/get",{"accountId":"c","state":"saq","list":[{"blobId":"b1","id":"e1"}],"notFound":[]},"0"],["Blob/get",{"accountId":"c","list":[{"id":"b1","data:asBase64":"U3ViamVjdDogb25lDQoNCmZpcnN0","size":21}],"notFound":[]},"1"]],"sessionState":"e6a7c6e2"}"#,
            );
        } else {
            http.push(
                200,
                br#"{"methodResponses":[["Email/get",{"accountId":"c","state":"saq","list":[{"blobId":"b1","id":"e1"}],"notFound":[]},"0"]],"sessionState":"e6a7c6e2"}"#,
            );
            http.push(200, b"Subject: one\r\n\r\nfirst");
        }
        http.push(500, b"");
        let groups = vec![
            vec![RemoteEmailId("e1".into())],
            vec![RemoteEmailId("e2".into())],
        ];
        let answers = now(backend.fetch_raw_groups(&groups, 8 * 1024 * 1024));
        assert_eq!(answers.groups.len(), 2);
        assert_eq!(
            answers.groups[0].as_ref().unwrap(),
            &vec![(groups[0][0].clone(), b"Subject: one\r\n\r\nfirst".to_vec())]
        );
        assert!(answers.groups[1].is_err(), "{blob}");
        // Blob/get: one request a group; downloads: the Email/get and the
        // download of the first group, the failed Email/get of the second.
        assert_eq!(answers.requests, if blob { 2 } else { 3 });
    }
}

#[test]
fn current_state() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-get-state.json"));
    let state = now(backend.current_state(&SyncScope::Account)).unwrap();
    assert_eq!(state, SyncToken("saq".into()));
    assert!(now(backend.current_state(&SyncScope::Mailbox(RemoteMailboxId("a".into())))).is_err());
}

#[test]
fn changes_over_two_pages() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-changes-page1.json"));
    http.push(200, fixture!("email-changes-page2.json"));
    let outcome = now(backend.changes(&SyncScope::Account, &SyncToken("saq".into()))).unwrap();
    assert_eq!(http.body(1)["methodCalls"][0][1]["sinceState"], "saq");
    assert_eq!(http.body(2)["methodCalls"][0][1]["sinceState"], "raubae");
    let ChangesOutcome::Changes(changes) = outcome else {
        panic!("expected changes");
    };
    assert_eq!(changes.created, [RemoteEmailId("huaaaab0".into())]);
    assert_eq!(
        changes.updated,
        [
            RemoteEmailId("eaaaaab".into()),
            RemoteEmailId("iaaaaac".into())
        ]
    );
    assert_eq!(
        changes.removed,
        Removed::Listed(vec![RemoteEmailId("biaaaaak".into())])
    );
    assert_eq!(changes.new_state, SyncToken("sa2".into()));
}

#[test]
fn paged_changes_match_one_call() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-changes-all.json"));
    let one = now(backend.changes(&SyncScope::Account, &SyncToken("saq".into()))).unwrap();
    http.push(200, fixture!("email-changes-page1.json"));
    http.push(200, fixture!("email-changes-page2.json"));
    let paged = now(backend.changes(&SyncScope::Account, &SyncToken("saq".into()))).unwrap();
    assert_eq!(one, paged);
}

#[test]
fn cannot_calculate_changes_is_a_reset() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-changes-cannot-calculate.json"));
    http.push(200, fixture!("email-get-state.json"));
    let outcome = now(backend.changes(&SyncScope::Account, &SyncToken("old".into()))).unwrap();
    assert_eq!(
        outcome,
        ChangesOutcome::Reset {
            new_state: SyncToken("saq".into())
        }
    );
}

#[test]
fn other_method_errors_and_http_failures() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(
        200,
        br#"{"methodResponses":[["error",{"type":"invalidArguments"},"0"]],"sessionState":"x"}"#,
    );
    assert!(matches!(
        now(backend.changes(&SyncScope::Account, &SyncToken("bad".into()))),
        Err(MailError::Protocol(_))
    ));
    // A server error may pass; the queue retries it (slice 2).
    http.push(500, b"");
    assert!(matches!(
        now(backend.list_mailboxes()),
        Err(MailError::Network(_))
    ));
    http.push(400, b"");
    assert!(matches!(
        now(backend.list_mailboxes()),
        Err(MailError::Protocol(_))
    ));
    http.push(429, b"");
    assert!(matches!(
        now(backend.list_mailboxes()),
        Err(MailError::Network(_))
    ));
    http.push(200, b"not json");
    assert!(matches!(
        now(backend.list_mailboxes()),
        Err(MailError::Protocol(_))
    ));
}

// ---- drafts and submission (slice 2) -------------------------------------------

use nomailer_core::backend::mail::EmailAddress;
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, OutgoingReport, RemoteIdentityId,
    WriteCheckpoint,
};

fn methods(http: &Scripted, index: usize) -> Vec<String> {
    http.body(index)["methodCalls"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| c[0].as_str().unwrap().to_owned())
        .collect()
}

fn outgoing() -> OutgoingMessage {
    OutgoingMessage {
        importance: Default::default(),
        sensitivity: Default::default(),
        sender: None,
        message_id: "4d499ce7768e934a0f62082a7e248add@example.test".into(),
        identity: Some(RemoteIdentityId("b".into())),
        from: EmailAddress {
            name: None,
            email: "alice@example.test".into(),
        },
        to: vec![EmailAddress {
            name: Some("Alice".into()),
            email: "alice@example.test".into(),
        }],
        cc: Vec::new(),
        bcc: vec![EmailAddress {
            name: None,
            email: "alice@example.test".into(),
        }],
        subject: "Hello".into(),
        html: "<!doctype html><html><body><p>Hi</p></body></html>".into(),
        text: "Hi".into(),
        in_reply_to: vec!["m1@example.org".into()],
        references: vec!["m0@example.org".into(), "m1@example.org".into()],
        attachments: Vec::new(),
        read_receipt_to: None,
        delivery_receipt: false,
    }
}

fn folders() -> Folders {
    Folders {
        drafts: RemoteMailboxId("d".into()),
        sent: Some(RemoteMailboxId("e".into())),
    }
}

const NOTHING_EARLIER: Earlier<'static> = Earlier {
    known: None,
    unconfirmed_since: None,
};

#[test]
fn identity_signatures_are_read() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("identity-get-signature.json"));
    let list = now(backend.identities()).unwrap();
    assert_eq!(list[0].text_signature, "Alice Example\nExample Co.");
    assert_eq!(
        list[0].html_signature,
        "<p><strong>Alice Example</strong><br>Example Co.</p>"
    );
    // An empty or missing signature reads as none.
    http.push(200, fixture!("identity-get.json"));
    let list = now(backend.identities()).unwrap();
    assert_eq!(list[0].text_signature, "");
    assert_eq!(list[0].html_signature, "");
}

#[test]
fn a_signature_is_saved_with_identity_set() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("identity-set-signature.json"));
    now(backend.set_identity_signature(&RemoteIdentityId("b".into()), "Alice", "<p>Alice</p>"))
        .unwrap();
    let body = http.body(1);
    assert_eq!(body["methodCalls"][0][0], "Identity/set");
    assert_eq!(
        body["methodCalls"][0][1]["update"]["b"],
        serde_json::json!({ "textSignature": "Alice", "htmlSignature": "<p>Alice</p>" })
    );
    assert!(
        body["using"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "urn:ietf:params:jmap:submission")
    );
}

#[test]
fn a_refused_signature_is_reported_by_kind() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("identity-set-invalid.json"));
    let refused = now(backend.set_identity_signature(&RemoteIdentityId("b".into()), "x", "x"));
    assert_eq!(
        refused,
        Err(MailError::Rejected("invalidProperties".into()))
    );
}

#[test]
fn a_signature_of_an_identity_that_is_gone_is_not_an_error() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("identity-set-not-found.json"));
    now(backend.set_identity_signature(&RemoteIdentityId("zz".into()), "x", "x")).unwrap();
}

#[test]
fn identities() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("identity-get.json"));
    let list = now(backend.identities()).unwrap();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].id, RemoteIdentityId("b".into()));
    assert_eq!(list[0].email, "alice@example.test");
    let body = http.body(1);
    assert_eq!(body["methodCalls"][0][0], "Identity/get");
    assert!(
        body["using"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "urn:ietf:params:jmap:submission")
    );
}

#[test]
fn checkpoint_is_the_email_state() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-get-state.json"));
    assert_eq!(
        now(backend.checkpoint()).unwrap(),
        WriteCheckpoint("saq".into())
    );
}

#[test]
fn first_save_creates_one_draft() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-set-draft.json"));
    let outcome = now(backend.save_draft(&outgoing(), &folders(), NOTHING_EARLIER)).unwrap();
    assert_eq!(outcome.remote_id, Some(RemoteEmailId("lxceaac0yr".into())));
    assert_eq!(outcome.checkpoint, WriteCheckpoint("s9mmq".into()));
    let body = http.body(1);
    let args = &body["methodCalls"][0][1];
    let email = &args["create"]["draft"];
    assert_eq!(email["mailboxIds"], serde_json::json!({ "d": true }));
    assert_eq!(
        email["keywords"],
        serde_json::json!({ "$draft": true, "$seen": true })
    );
    assert_eq!(email["messageId"][0], outgoing().message_id);
    assert_eq!(email["inReplyTo"][0], "m1@example.org");
    assert_eq!(email["references"][1], "m1@example.org");
    assert_eq!(email["bcc"][0]["email"], "alice@example.test");
    assert_eq!(email["bodyStructure"]["type"], "multipart/alternative");
    assert_eq!(email["bodyValues"]["text"]["value"], "Hi");
    assert_eq!(args["destroy"], serde_json::json!([]));
}

#[test]
fn later_save_replaces_the_known_copy() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-set-draft-replace.json"));
    let known = RemoteEmailId("lxceaac0yr".into());
    let earlier = Earlier {
        known: Some(&known),
        unconfirmed_since: None,
    };
    let outcome = now(backend.save_draft(&outgoing(), &folders(), earlier)).unwrap();
    assert_eq!(outcome.remote_id, Some(RemoteEmailId("lxceaac0ys".into())));
    assert_eq!(
        http.body(1)["methodCalls"][0][1]["destroy"],
        serde_json::json!(["lxceaac0yr"])
    );
}

#[test]
fn refused_draft_is_rejected() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-set-not-created.json"));
    let result = now(backend.save_draft(&outgoing(), &folders(), NOTHING_EARLIER));
    assert_eq!(result, Err(MailError::Rejected("invalidProperties".into())));
}

#[test]
fn send_creates_submits_and_files_in_sent() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-submission-set.json"));
    let known = RemoteEmailId("lxceaac0ys".into());
    let earlier = Earlier {
        known: Some(&known),
        unconfirmed_since: None,
    };
    let outcome = now(backend.send(&outgoing(), &folders(), earlier)).unwrap();
    assert!(!outcome.already_sent);
    assert_eq!(outcome.remote_id, None);
    assert_eq!(outcome.checkpoint, WriteCheckpoint("s92mq".into()));
    assert_eq!(methods(&http, 1), ["Email/set", "EmailSubmission/set"]);
    let body = http.body(1);
    assert_eq!(
        body["methodCalls"][0][1]["destroy"],
        serde_json::json!(["lxceaac0ys"])
    );
    let submit = &body["methodCalls"][1][1];
    assert_eq!(submit["create"]["submission"]["emailId"], "#message");
    assert_eq!(submit["create"]["submission"]["identityId"], "b");
    assert_eq!(
        submit["onSuccessUpdateEmail"]["#submission"],
        serde_json::json!({ "keywords/$draft": null, "mailboxIds/d": null, "mailboxIds/e": true })
    );
}

#[test]
fn send_after_a_lost_response_does_not_send_again() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-changes-copies.json"));
    http.push(200, fixture!("email-get-copies.json"));
    http.push(200, fixture!("email-get-state.json"));
    let since = WriteCheckpoint("s1qmq".into());
    let earlier = Earlier {
        known: None,
        unconfirmed_since: Some(&since),
    };
    let outcome = now(backend.send(&outgoing(), &folders(), earlier)).unwrap();
    assert!(outcome.already_sent);
    assert_eq!(methods(&http, 1), ["Email/changes"]);
    assert_eq!(http.body(1)["methodCalls"][0][1]["sinceState"], "s1qmq");
    assert_eq!(methods(&http, 2), ["Email/get"]);
    assert_eq!(methods(&http, 3), ["Email/get"]);
    assert_eq!(http.sent.borrow().len(), 4, "nothing was submitted");
}

#[test]
fn send_after_a_failed_submission_replaces_the_leftover_draft() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-changes-copies.json"));
    http.push(200, fixture!("email-get-copies-draft.json"));
    http.push(200, fixture!("email-submission-set.json"));
    let since = WriteCheckpoint("s1qmq".into());
    let earlier = Earlier {
        known: None,
        unconfirmed_since: Some(&since),
    };
    let outcome = now(backend.send(&outgoing(), &folders(), earlier)).unwrap();
    assert!(!outcome.already_sent);
    assert_eq!(methods(&http, 3), ["Email/set", "EmailSubmission/set"]);
    assert_eq!(
        http.body(3)["methodCalls"][0][1]["destroy"],
        serde_json::json!(["lxeaaac0za"])
    );
}

#[test]
fn unknown_checkpoint_leaves_the_send_unconfirmed() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-changes-cannot-calculate.json"));
    let since = WriteCheckpoint("old".into());
    let earlier = Earlier {
        known: None,
        unconfirmed_since: Some(&since),
    };
    let result = now(backend.send(&outgoing(), &folders(), earlier));
    assert_eq!(result, Err(MailError::Unconfirmed));
    assert_eq!(http.sent.borrow().len(), 2, "nothing was submitted");
}

#[test]
fn discard_destroys_the_known_copy() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-set-destroy.json"));
    let known = RemoteEmailId("lxdeaac0yz".into());
    let earlier = Earlier {
        known: Some(&known),
        unconfirmed_since: None,
    };
    now(backend.discard_draft("x@example.test", earlier)).unwrap();
    assert_eq!(
        http.body(1)["methodCalls"][0][1]["destroy"],
        serde_json::json!(["lxdeaac0yz"])
    );
    // Nothing known and nothing unconfirmed: no request at all.
    now(backend.discard_draft("x@example.test", NOTHING_EARLIER)).unwrap();
    assert_eq!(http.sent.borrow().len(), 2);
}

#[test]
fn server_errors_are_transient() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(503, b"");
    let result = now(backend.save_draft(&outgoing(), &folders(), NOTHING_EARLIER));
    assert!(result.unwrap_err().is_transient());
}

#[test]
fn temporary_method_errors_while_checking_are_retried() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    // Hand-written: a temporary method error (RFC 8620 section 3.6.2).
    http.push(
        200,
        br#"{"methodResponses":[["error",{"type":"serverUnavailable"},"0"]],"sessionState":"x"}"#,
    );
    let since = WriteCheckpoint("s1qmq".into());
    let earlier = Earlier {
        known: None,
        unconfirmed_since: Some(&since),
    };
    let error = now(backend.send(&outgoing(), &folders(), earlier)).unwrap_err();
    assert!(error.is_transient(), "{error:?}");
}

// ---- changes to emails and search (slice 3) ------------------------------------

/// Connects, then answers one change with `response`.
fn change(
    http: &Scripted,
    response: &[u8],
    email: &str,
    change: &EmailChange,
) -> Result<(), MailError> {
    let mut backend = connect(http);
    http.push(200, response);
    now(backend.change_email(&RemoteEmailId(email.into()), change))
}

#[test]
fn keyword_and_mailbox_changes_are_patches() {
    let http = Scripted::default();
    http.push(200, fixture!("session.json"));
    let mut backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    let email = RemoteEmailId("lxhqaac0z0".into());
    http.push(200, fixture!("email-set-update.json"));
    let seen = EmailChange::Keyword {
        keyword: Keyword::new(Keyword::SEEN),
        set: true,
    };
    now(backend.change_email(&email, &seen)).unwrap();
    assert_eq!(
        http.body(1)["methodCalls"][0],
        serde_json::json!(["Email/set", {
            "accountId": "c",
            "update": { "lxhqaac0z0": { "keywords/$seen": true } },
        }, "0"])
    );
    http.push(200, fixture!("email-set-update.json"));
    let moved = EmailChange::Mailboxes {
        remove: vec![RemoteMailboxId("a".into())],
        add: RemoteMailboxId("h".into()),
        replace: false,
    };
    now(backend.change_email(&email, &moved)).unwrap();
    assert_eq!(
        http.body(2)["methodCalls"][0][1]["update"]["lxhqaac0z0"],
        serde_json::json!({ "mailboxIds/a": null, "mailboxIds/h": true })
    );
}

#[test]
fn a_refused_change_is_rejected_with_its_type() {
    let http = Scripted::default();
    let moved = EmailChange::Mailboxes {
        remove: vec![RemoteMailboxId("a".into())],
        add: RemoteMailboxId("nomailer-no-such-mailbox".into()),
        replace: false,
    };
    assert_eq!(
        change(
            &http,
            fixture!("email-set-not-updated.json"),
            "lxhqaac0z0",
            &moved
        ),
        Err(MailError::Rejected("invalidProperties".into()))
    );
}

#[test]
fn destroying_an_email() {
    let http = Scripted::default();
    change(
        &http,
        fixture!("email-set-destroy-email.json"),
        "lxhqaac0z0",
        &EmailChange::Destroy,
    )
    .unwrap();
    assert_eq!(
        http.body(1)["methodCalls"][0][1]["destroy"],
        serde_json::json!(["lxhqaac0z0"])
    );
    // An email that is already gone is reported as not found.
    let http = Scripted::default();
    let gone = br#"{"methodResponses":[["Email/set",{"accountId":"c","oldState":"1","newState":"1","notDestroyed":{"x":{"type":"notFound"}}},"0"]],"sessionState":"s"}"#;
    assert_eq!(
        change(&http, gone, "x", &EmailChange::Destroy),
        Err(MailError::NotFound)
    );
}

#[test]
fn temporary_method_errors_are_transient_for_changes() {
    let http = Scripted::default();
    let busy =
        br#"{"methodResponses":[["error",{"type":"serverUnavailable"},"0"]],"sessionState":"s"}"#;
    let e = change(&http, busy, "x", &EmailChange::Destroy).unwrap_err();
    assert!(e.is_transient());
}

#[test]
fn server_search_uses_the_text_filter() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    assert!(backend.capabilities().server_search);
    http.push(200, fixture!("email-query-text.json"));
    let found = now(backend.search("6e9840801555", 50)).unwrap();
    let request = http.body(1);
    assert_eq!(
        request["methodCalls"][0][1]["filter"],
        serde_json::json!({ "text": "6e9840801555" })
    );
    assert_eq!(request["methodCalls"][0][1]["limit"], 50);
    assert_eq!(found.len(), 2);
    assert_eq!(found[0].to[0].email, "alice@example.test");
    assert_eq!(found[0].preview.as_deref(), Some("The zanzibar budget."));
}

#[test]
fn older_pages_are_listed_by_date() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-query-get.json"));
    let older =
        now(backend.list_before(&RemoteMailboxId("a".into()), Some(1_795_165_200), 3)).unwrap();
    assert_eq!(older.len(), 3);
    assert_eq!(
        http.body(1)["methodCalls"][0][1]["filter"],
        serde_json::json!({ "inMailbox": "a", "before": "2026-11-20T09:00:01Z" })
    );
    assert_eq!(http.body(1)["methodCalls"][0][1]["position"], 0);
}

/// The header backfill's id listing (D49): ids only, newest first, with a
/// cursor that continues inside a second shared by several messages.
#[test]
fn ids_are_listed_in_pages_across_a_shared_second() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    assert!(backend.capabilities().list_ids);
    let inbox = RemoteMailboxId("a".into());
    http.push(200, fixture!("email-query-ids-page1.json"));
    let first = now(backend.list_ids(&inbox, None, 3)).unwrap();
    assert_eq!(ids(&first.ids), ["eaaaaaf", "eaaaaae", "eaaaaad"]);
    assert_eq!(first.total, Some(6));
    let query = &http.body(1)["methodCalls"][0][1];
    assert_eq!(query["filter"], serde_json::json!({ "inMailbox": "a" }));
    assert_eq!(query["position"], 0);
    assert_eq!(query["limit"], 3);
    assert_eq!(
        http.body(1)["methodCalls"][1][1]["properties"],
        serde_json::json!(["id", "receivedAt"])
    );
    // 2026-11-20T09:00:02Z, with two ids of that second listed.
    let next = first.next.unwrap();
    assert_eq!(next.0, "1795165202:2");

    http.push(200, fixture!("email-query-ids-page2.json"));
    let second = now(backend.list_ids(&inbox, Some(&next), 3)).unwrap();
    assert_eq!(ids(&second.ids), ["eaaaaac", "eaaaaab"]);
    let query = &http.body(2)["methodCalls"][0][1];
    assert_eq!(
        query["filter"],
        serde_json::json!({ "inMailbox": "a", "before": "2026-11-20T09:00:03Z" })
    );
    assert_eq!(query["position"], 2);
    // Still inside the same second: the skip grows.
    let next = second.next.unwrap();
    assert_eq!(next.0, "1795165202:4");

    http.push(200, fixture!("email-query-ids-page3.json"));
    let last = now(backend.list_ids(&inbox, Some(&next), 3)).unwrap();
    assert_eq!(ids(&last.ids), ["eaaaaaa"]);
    assert_eq!(http.body(3)["methodCalls"][0][1]["position"], 4);
    assert_eq!(last.next, None);
}

/// A page never asks for more objects than the session's
/// `maxObjectsInGet`, and a cursor the backend did not write is refused
/// before anything is sent.
#[test]
fn id_pages_follow_the_session_limit_and_refuse_foreign_cursors() {
    let http = Scripted::default();
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace("\"maxObjectsInGet\":500", "\"maxObjectsInGet\":2");
    assert!(session.contains("\"maxObjectsInGet\":2"));
    http.push(200, session.as_bytes());
    let mut backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    http.push(200, fixture!("email-query-ids-page1.json"));
    let page = now(backend.list_ids(&RemoteMailboxId("a".into()), None, 500)).unwrap();
    assert_eq!(http.body(1)["methodCalls"][0][1]["limit"], 2);
    // The server answered three ids although two were asked for; the
    // total still says more remain.
    assert!(page.next.is_some());
    let sent = http.sent.borrow().len();
    let e = now(backend.list_ids(
        &RemoteMailboxId("a".into()),
        Some(&PageCursor("7".into())),
        500,
    ))
    .unwrap_err();
    assert!(matches!(e, MailError::InvalidReference(_)), "{e:?}");
    assert_eq!(http.sent.borrow().len(), sent);
}

/// The reconciliation count (card ux-34, D49): the folder's total and the
/// Email state it belongs to, in one request.
#[test]
fn a_folder_is_counted_with_the_state_of_the_count() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-query-count.json"));
    let counted = now(backend.count_ids(&RemoteMailboxId("a".into()))).unwrap();
    assert_eq!(counted.count, 6);
    assert_eq!(counted.state, Some(SyncToken("sbq".into())));
    let calls = &http.body(1)["methodCalls"];
    assert_eq!(
        calls[0][1]["filter"],
        serde_json::json!({ "inMailbox": "a" })
    );
    assert_eq!(calls[0][1]["calculateTotal"], true);
    assert_eq!(calls[1][0], "Email/get");
    assert_eq!(calls[1][1]["ids"], serde_json::json!([]));
}

fn ids(list: &[RemoteEmailId]) -> Vec<&str> {
    list.iter().map(|id| id.0.as_str()).collect()
}

/// A backend whose session allows `per_get` objects in one get.
fn connect_with_get_limit(http: &Scripted, per_get: u32) -> JmapMailBackend<&Scripted> {
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace(
            "\"maxObjectsInGet\":500",
            &format!("\"maxObjectsInGet\":{per_get}"),
        );
    http.push(200, session.as_bytes());
    now(JmapMailBackend::connect(http, SERVER, &credentials())).unwrap()
}

/// Synthetic id `n` of a folder of 40, `e40` the newest; each a second
/// older than the one before.
fn page_id(n: usize) -> String {
    format!("e{n:02}")
}

/// The answer to one page request of `list_pages`: `Email/query` listing
/// `listed` (newest first) of `total`, and `Email/get` of their summaries.
fn summary_page(listed: &[usize], total: usize, position: usize) -> Vec<u8> {
    let ids: Vec<String> = listed.iter().map(|n| page_id(*n)).collect();
    let list: Vec<Value> = listed
        .iter()
        .map(|n| {
            serde_json::json!({
                "id": page_id(*n),
                "mailboxIds": { "a": true },
                "subject": "Synthetic",
                "receivedAt": format!("2026-11-20T09:{:02}:{:02}Z", n / 60, n % 60),
                "size": 100,
            })
        })
        .collect();
    serde_json::to_vec(&serde_json::json!({
        "methodResponses": [
            ["Email/query", { "accountId": "c", "ids": ids, "total": total, "position": position, "queryState": "q" }, "0"],
            ["Email/get", { "accountId": "c", "state": "s", "list": list, "notFound": [] }, "1"],
        ],
        "sessionState": "e6a7c6e2",
    }))
    .unwrap()
}

/// Ids `from` to `to` of the synthetic folder, newest first (40 down).
fn span(from: usize, to: usize) -> Vec<usize> {
    (to..=from).rev().collect()
}

/// Several pages at once (card perf-08): each one request with the
/// summaries, sent from the same place ten ids apart from each other's
/// ends; the repeated ids are dropped, and the last page found ends the
/// folder.
#[test]
fn pages_are_listed_at_once_with_their_summaries() {
    let http = Scripted::default();
    let mut backend = connect_with_get_limit(&http, 25);
    assert!(backend.lists_pages_at_once());
    http.push(200, &summary_page(&span(40, 16), 40, 0));
    http.push(200, &summary_page(&span(25, 1), 40, 15));
    http.push(200, &summary_page(&span(10, 1), 40, 30));
    let ask = PageAsk {
        mailbox: RemoteMailboxId("a".into()),
        cursor: None,
        pages: 3,
    };
    let listed = now(backend.list_pages(&[ask], 500));
    assert_eq!(listed.requests, 3);
    for (i, position) in [0, 15, 30].into_iter().enumerate() {
        let call = &http.body(i + 1)["methodCalls"][0][1];
        assert_eq!(call["position"], position);
        assert_eq!(call["limit"], 25);
        assert_eq!(call["filter"], serde_json::json!({ "inMailbox": "a" }));
    }
    let pages = listed.mailboxes.into_iter().next().unwrap().unwrap();
    // The second page reaches the end; the third is not needed.
    assert_eq!(pages.len(), 2);
    let first: Vec<String> = span(40, 16).into_iter().map(page_id).collect();
    assert_eq!(ids(&pages[0].page.ids), first);
    assert_eq!(pages[0].summaries.as_ref().unwrap().len(), 25);
    // e16 at 09:00:16: one id of that second listed.
    let next = pages[0].page.next.clone().unwrap();
    assert_eq!(next.0, "1795165216:1");
    let second: Vec<String> = span(15, 1).into_iter().map(page_id).collect();
    assert_eq!(ids(&pages[1].page.ids), second);
    let summaries = pages[1].summaries.as_ref().unwrap();
    assert_eq!(summaries.len(), 15);
    assert!(summaries.iter().all(|s| second.contains(&s.id.0)));
    assert_eq!(pages[1].page.next, None);

    // The cursor continues as `list_ids` would.
    http.push(200, &summary_page(&span(15, 1), 15, 1));
    let ask = PageAsk {
        mailbox: RemoteMailboxId("a".into()),
        cursor: Some(next),
        pages: 1,
    };
    let listed = now(backend.list_pages(&[ask], 500));
    let call = &http.body(4)["methodCalls"][0][1];
    assert_eq!(
        call["filter"],
        serde_json::json!({ "inMailbox": "a", "before": "2026-11-20T09:00:17Z" })
    );
    assert_eq!(call["position"], 1);
    assert_eq!(listed.mailboxes[0].as_ref().unwrap().len(), 1);
}

/// A page that does not hold the last id of the page before it (messages
/// removed between the requests) could hide a message: it and the pages
/// after it are dropped, and the listing continues from the page before.
#[test]
fn a_page_that_does_not_follow_on_is_dropped() {
    let http = Scripted::default();
    let mut backend = connect_with_get_limit(&http, 25);
    http.push(200, &summary_page(&span(40, 16), 40, 0));
    // Eleven ids removed: the page at position 15 now starts at e14.
    http.push(200, &summary_page(&span(14, 1), 29, 15));
    http.push(200, &summary_page(&[], 29, 30));
    let ask = PageAsk {
        mailbox: RemoteMailboxId("a".into()),
        cursor: None,
        pages: 3,
    };
    let listed = now(backend.list_pages(&[ask], 500));
    let pages = listed.mailboxes.into_iter().next().unwrap().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].page.next.as_ref().unwrap().0, "1795165216:1");
}

/// Mailboxes are answered each on their own; a page after the first that
/// failed keeps the pages before it.
#[test]
fn listed_mailboxes_fail_on_their_own() {
    let http = Scripted::default();
    let mut backend = connect_with_get_limit(&http, 25);
    http.push(200, &summary_page(&span(40, 16), 40, 0));
    http.push(500, b"");
    http.push(500, b"");
    let asks = [
        PageAsk {
            mailbox: RemoteMailboxId("a".into()),
            cursor: None,
            pages: 2,
        },
        PageAsk {
            mailbox: RemoteMailboxId("b".into()),
            cursor: None,
            pages: 1,
        },
    ];
    let listed = now(backend.list_pages(&asks, 500));
    assert_eq!(listed.requests, 3);
    assert_eq!(listed.mailboxes[0].as_ref().unwrap().len(), 1);
    assert!(listed.mailboxes[1].is_err());
}

#[test]
fn http_404_and_temporary_set_errors_do_not_drop_a_change() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(404, b"");
    let e =
        now(backend.change_email(&RemoteEmailId("x".into()), &EmailChange::Destroy)).unwrap_err();
    assert!(e.is_transient(), "{e:?}");
    let http = Scripted::default();
    let busy = br#"{"methodResponses":[["Email/set",{"accountId":"c","oldState":"1","newState":"1","notUpdated":{"x":{"type":"serverFail"}}},"0"]],"sessionState":"s"}"#;
    let seen = EmailChange::Keyword {
        keyword: Keyword::new(Keyword::SEEN),
        set: true,
    };
    assert!(change(&http, busy, "x", &seen).unwrap_err().is_transient());
}

#[test]
fn event_source_request() {
    let http = Scripted::with(&[(200, fixture!("session.json"))]);
    let backend = connect(&http);
    let request = backend
        .client()
        .event_source_request(&["Email", "Mailbox"], 60)
        .unwrap();
    assert_eq!(request.method, "GET");
    // Moved to the session's origin, like the API URL.
    assert_eq!(
        request.url,
        format!("{SERVER}/jmap/eventsource/?types=Email,Mailbox&closeafter=no&ping=60")
    );
    let header = |name: &str| {
        request
            .headers
            .iter()
            .find(|(k, _)| k == name)
            .map(|(_, v)| v.as_str())
    };
    assert_eq!(header("Accept"), Some("text/event-stream"));
    assert!(header("Authorization").unwrap().starts_with("Basic "));
}

fn attachment(name: &str, data: &[u8]) -> nomailer_core::backend::submit::OutgoingAttachment {
    nomailer_core::backend::submit::OutgoingAttachment {
        name: name.into(),
        content_type: "application/octet-stream".into(),
        data: data.to_vec(),
        content_id: None,
    }
}

#[test]
fn a_draft_with_attachments_uploads_blobs_and_refers_to_them() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("upload.json"));
    http.push(200, fixture!("upload.json"));
    http.push(200, fixture!("email-set-draft-attachments.json"));
    let mut message = outgoing();
    message.attachments = vec![
        attachment("a.bin", b"first"),
        attachment("b.bin", b"second"),
    ];
    let outcome = now(backend.save_draft(&message, &folders(), NOTHING_EARLIER)).unwrap();
    assert_eq!(outcome.remote_id, Some(RemoteEmailId("lxluaac070".into())));

    // Session, two uploads, then the Email/set.
    let sent = http.sent.borrow();
    assert_eq!(sent.len(), 4);
    for (request, content) in [
        (&sent[1], b"first".as_slice()),
        (&sent[2], b"second".as_slice()),
    ] {
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "http://127.0.0.1:18080/jmap/upload/c/");
        assert_eq!(request.body, content);
        assert!(
            request
                .headers
                .iter()
                .any(|(k, v)| k == "Content-Type" && v == "application/octet-stream")
        );
    }
    drop(sent);
    let body = http.body(3);
    let structure = &body["methodCalls"][0][1]["create"]["draft"]["bodyStructure"];
    assert_eq!(structure["type"], "multipart/mixed");
    assert_eq!(structure["subParts"][0]["type"], "multipart/alternative");
    let blob = "ebwmtxhalvgp3dc900ofujdidzblcpyd2nfaxrpgn0s7shkizfcpuawst7cnqbq";
    for (i, name) in [(1, "a.bin"), (2, "b.bin")] {
        assert_eq!(structure["subParts"][i]["blobId"], blob);
        assert_eq!(structure["subParts"][i]["name"], name);
        assert_eq!(structure["subParts"][i]["disposition"], "attachment");
    }
}

#[test]
fn an_attachment_over_the_servers_limit_is_refused_before_it_is_sent() {
    let http = Scripted::default();
    let small = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace("\"maxSizeUpload\":50000000", "\"maxSizeUpload\":4");
    http.push(200, small.as_bytes());
    let mut backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    let mut message = outgoing();
    message.attachments = vec![attachment("a.bin", b"too long")];
    let result = now(backend.save_draft(&message, &folders(), NOTHING_EARLIER));
    assert!(matches!(result, Err(MailError::Rejected(kind)) if kind == "tooLarge"));
    // Only the session was fetched.
    assert_eq!(http.sent.borrow().len(), 1);
}

#[test]
fn http_413_on_upload_means_too_large() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(413, b"");
    let mut message = outgoing();
    message.attachments = vec![attachment("a.bin", b"x")];
    let result = now(backend.save_draft(&message, &folders(), NOTHING_EARLIER));
    assert!(matches!(result, Err(MailError::Rejected(kind)) if kind == "tooLarge"));
}

#[test]
fn summaries_carry_the_thread_id() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-get-thread.json"));
    let emails = now(backend.get_emails(&[
        RemoteEmailId("lxmyaac09k".into()),
        RemoteEmailId("lxmyaac09l".into()),
    ]))
    .unwrap();
    let properties = http.body(1)["methodCalls"][0][1]["properties"].clone();
    assert!(
        properties
            .as_array()
            .unwrap()
            .iter()
            .any(|p| p == "threadId")
    );
    // The Sent copy and the delivered copy are in one conversation.
    assert_eq!(emails.len(), 2);
    assert_eq!(emails[0].thread_id.as_deref(), Some("c09g"));
    assert_eq!(emails[0].thread_id, emails[1].thread_id);
    assert!(backend.capabilities().server_threads);
}

#[test]
fn summaries_carry_the_importance_from_the_header_fields() {
    use nomailer_core::importance::Importance;
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-get-importance.json"));
    let ids: Vec<_> = ["imp1", "imp2", "imp3", "imp4"]
        .into_iter()
        .map(|id| RemoteEmailId(id.into()))
        .collect();
    let emails = now(backend.get_emails(&ids)).unwrap();
    let properties = http.body(1)["methodCalls"][0][1]["properties"].clone();
    for field in [
        "header:Importance:asText",
        "header:X-Priority:asText",
        "header:Priority:asText",
    ] {
        assert!(properties.as_array().unwrap().iter().any(|p| p == field));
    }
    // Importance wins over X-Priority (a message that says both); the
    // fields are tried in order; a message with none is normal.
    let levels: Vec<_> = emails.iter().map(|e| e.importance).collect();
    assert_eq!(
        levels,
        [
            Importance::High,
            Importance::Low,
            Importance::High,
            Importance::Normal
        ]
    );
}

#[test]
fn auto_replies_need_the_capability_in_session_and_account() {
    let http = Scripted::default();
    assert!(connect(&http).auto_replies_supported());
    // Only the account capability removed: the account may not use it.
    let session = String::from_utf8(fixture!("session.json").to_vec()).unwrap();
    let marker =
        r#""urn:ietf:params:jmap:vacationresponse":{},"urn:ietf:params:jmap:contacts":{"max"#;
    assert!(session.contains(marker));
    let session = session.replace(marker, r#""urn:ietf:params:jmap:contacts":{"max"#);
    let http = Scripted::default();
    http.push(200, session.as_bytes());
    let backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    assert!(!backend.auto_replies_supported());
    // And the session capability removed.
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace(
            r#""urn:ietf:params:jmap:submission":{},"urn:ietf:params:jmap:vacationresponse":{},"#,
            r#""urn:ietf:params:jmap:submission":{},"#,
        );
    let http = Scripted::default();
    http.push(200, session.as_bytes());
    let backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    assert!(!backend.auto_replies_supported());
}

#[test]
fn auto_replies_not_offered_are_not_requested() {
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace(
            r#""urn:ietf:params:jmap:submission":{},"urn:ietf:params:jmap:vacationresponse":{},"#,
            r#""urn:ietf:params:jmap:submission":{},"#,
        );
    let http = Scripted::default();
    http.push(200, session.as_bytes());
    let mut backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    assert!(matches!(
        now(backend.get_auto_replies()),
        Err(MailError::Unsupported(_))
    ));
    assert_eq!(http.sent.borrow().len(), 1, "only the session was fetched");
}

#[test]
fn auto_replies_off_as_a_new_account_has_them() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("vacation-get-off.json"));
    let settings = now(backend.get_auto_replies()).unwrap();
    assert_eq!(settings, AutoReplySettings::default());
    let body = http.body(1);
    assert_eq!(body["methodCalls"][0][0], "VacationResponse/get");
    assert_eq!(body["methodCalls"][0][1]["ids"][0], "singleton");
    assert!(
        body["using"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c == "urn:ietf:params:jmap:vacationresponse")
    );
}

#[test]
fn auto_replies_with_a_window() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("vacation-get-enabled.json"));
    let settings = now(backend.get_auto_replies()).unwrap();
    assert!(settings.enabled);
    // 2026-11-21T00:00:00Z and 2026-12-01T12:30:00Z, in milliseconds.
    assert_eq!(settings.from, Some(1_795_219_200_000));
    assert_eq!(settings.until, Some(1_796_128_200_000));
    assert_eq!(settings.subject.as_deref(), Some("Out of office"));
    assert_eq!(settings.text.as_deref(), Some("I am away until December."));
    assert_eq!(settings.html, None);
}

#[test]
fn saving_auto_replies_updates_the_singleton() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("vacation-set.json"));
    let settings = AutoReplySettings {
        enabled: true,
        from: Some(1_795_219_200_000),
        until: None,
        subject: Some("Out of office".into()),
        text: Some("I am away until December.".into()),
        html: None,
    };
    now(backend.set_auto_replies(&settings)).unwrap();
    let body = http.body(1);
    assert_eq!(body["methodCalls"][0][0], "VacationResponse/set");
    let update = &body["methodCalls"][0][1]["update"]["singleton"];
    assert_eq!(update["isEnabled"], true);
    assert_eq!(update["fromDate"], "2026-11-21T00:00:00Z");
    assert!(update["toDate"].is_null(), "no end date is sent as null");
    assert_eq!(update["subject"], "Out of office");
    assert_eq!(update["textBody"], "I am away until December.");
    assert!(update["htmlBody"].is_null());
    assert!(body["methodCalls"][0][1].get("create").is_none());
}

#[test]
fn a_refused_save_is_rejected_with_its_type() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("vacation-set-invalid.json"));
    let e = now(backend.set_auto_replies(&AutoReplySettings::default())).unwrap_err();
    assert_eq!(e, MailError::Rejected("invalidProperties".into()));
}

#[test]
fn a_server_error_while_saving_is_transient() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(503, b"");
    let e = now(backend.set_auto_replies(&AutoReplySettings::default())).unwrap_err();
    assert!(e.is_transient());
}

const SIEVE_SCRIPT: &str = "require [\"fileinto\"];\r\nif header :contains \"subject\" \"[rule-test]\" {\r\n  fileinto \"Test\";\r\n}\r\n";

fn has_capability(body: &Value, capability: &str) -> bool {
    body["using"]
        .as_array()
        .unwrap()
        .iter()
        .any(|c| c == capability)
}

#[test]
fn sieve_needs_the_capability_in_session_and_account_and_lists_extensions() {
    let http = Scripted::default();
    let backend = connect(&http);
    assert!(backend.sieve_supported());
    let extensions = backend.sieve_extensions();
    for needed in ["fileinto", "imap4flags", "mime"] {
        assert!(extensions.iter().any(|e| e == needed), "{needed}");
    }
    // The session capability removed.
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace(
            r#""urn:ietf:params:jmap:sieve":{"implementation":"Stalwart v1.0.0"},"#,
            "",
        );
    let http = Scripted::default();
    http.push(200, session.as_bytes());
    let mut backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    assert!(!backend.sieve_supported());
    assert!(backend.sieve_extensions().is_empty());
    assert!(matches!(
        now(backend.sieve_scripts()),
        Err(MailError::Unsupported(_))
    ));
    assert!(matches!(
        now(backend.store_sieve_script(None, "nomailer-rules", "keep;", true)),
        Err(MailError::Unsupported(_))
    ));
    assert_eq!(http.sent.borrow().len(), 1, "only the session was fetched");
}

#[test]
fn scripts_are_listed_with_their_active_flag() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-list-two.json"));
    let scripts = now(backend.sieve_scripts()).unwrap();
    assert_eq!(scripts.len(), 2);
    assert_eq!(scripts[0].name, "vacation");
    assert!(!scripts[0].active);
    assert_eq!(scripts[1].name, "nomailer-rules-recording");
    assert!(scripts[1].active);
    let body = http.body(1);
    assert_eq!(body["methodCalls"][0][0], "SieveScript/get");
    assert!(body["methodCalls"][0][1]["ids"].is_null());
    assert!(has_capability(&body, "urn:ietf:params:jmap:sieve"));
}

#[test]
fn a_scripts_text_is_downloaded_through_its_blob() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-get-blobid.json"));
    http.push(200, fixture!("sieve-script.sieve"));
    let text = now(backend.sieve_content("d")).unwrap();
    assert_eq!(text, SIEVE_SCRIPT);
    let sent = http.sent.borrow();
    assert_eq!(sent[2].method, "GET");
    assert!(sent[2].url.contains("B02xxxxxxxxxxxxxxxxxxxx"));
}

#[test]
fn a_new_script_is_uploaded_created_and_activated() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-upload.json"));
    http.push(200, fixture!("sieve-set-create.json"));
    now(backend.store_sieve_script(None, "nomailer-rules", SIEVE_SCRIPT, true)).unwrap();
    {
        let sent = http.sent.borrow();
        assert_eq!(sent[1].method, "POST");
        assert!(sent[1].url.contains("/upload/"));
        assert!(
            sent[1]
                .headers
                .iter()
                .any(|(k, v)| k == "Content-Type" && v == "application/sieve")
        );
        assert_eq!(sent[1].body, SIEVE_SCRIPT.as_bytes());
    }
    let body = http.body(2);
    assert!(has_capability(&body, "urn:ietf:params:jmap:sieve"));
    let args = &body["methodCalls"][0][1];
    assert_eq!(body["methodCalls"][0][0], "SieveScript/set");
    assert_eq!(args["create"]["rules"]["name"], "nomailer-rules");
    assert_eq!(args["create"]["rules"]["blobId"], "B01xxxxxxxxxxxxxxxxxxxx");
    assert_eq!(args["onSuccessActivateScript"], "#rules");
}

#[test]
fn an_existing_script_is_updated_and_stays_active() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-upload.json"));
    http.push(200, fixture!("sieve-set-update.json"));
    now(backend.store_sieve_script(Some("d"), "nomailer-rules", SIEVE_SCRIPT, true)).unwrap();
    let args = http.body(2)["methodCalls"][0][1].clone();
    assert_eq!(args["update"]["d"]["blobId"], "B01xxxxxxxxxxxxxxxxxxxx");
    assert!(args.get("create").is_none());
    assert_eq!(args["onSuccessActivateScript"], "d");
}

#[test]
fn another_program_s_active_script_is_updated_without_activating() {
    // D72: the active script is edited in place under its own name.
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-upload.json"));
    http.push(200, fixture!("sieve-set-update.json"));
    now(backend.store_sieve_script(Some("d"), "roundcube", SIEVE_SCRIPT, false)).unwrap();
    let args = http.body(2)["methodCalls"][0][1].clone();
    assert_eq!(args["update"]["d"]["blobId"], "B01xxxxxxxxxxxxxxxxxxxx");
    assert!(args.get("onSuccessActivateScript").is_none());
    assert!(args.get("onSuccessDeactivateScript").is_none());
}

#[test]
fn a_script_the_server_cannot_parse_is_rejected_with_its_type() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-upload.json"));
    http.push(200, fixture!("sieve-set-invalid.json"));
    let result = now(backend.store_sieve_script(None, "nomailer-rules", "if {", true));
    assert_eq!(result, Err(MailError::Rejected("invalidScript".into())));
}

#[test]
fn an_active_script_is_deactivated_before_it_is_destroyed() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-list-two.json"));
    http.push(200, fixture!("sieve-deactivate.json"));
    http.push(200, fixture!("sieve-destroy.json"));
    now(backend.delete_sieve_script("d")).unwrap();
    assert_eq!(
        http.body(2)["methodCalls"][0][1]["onSuccessDeactivateScript"],
        true
    );
    assert_eq!(http.body(3)["methodCalls"][0][1]["destroy"][0], "d");
    // An inactive script is destroyed without deactivating anything.
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-list-two.json"));
    http.push(200, fixture!("sieve-destroy.json"));
    now(backend.delete_sieve_script("b")).unwrap();
    assert_eq!(http.sent.borrow().len(), 3);
}

#[test]
fn destroying_an_active_script_is_refused_by_the_server() {
    // Something reactivated the script between the deactivation and the
    // destroy; the server's refusal is passed on.
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("sieve-list-two.json"));
    http.push(200, fixture!("sieve-deactivate.json"));
    http.push(200, fixture!("sieve-destroy-active.json"));
    let result = now(backend.delete_sieve_script("d"));
    assert_eq!(result, Err(MailError::Rejected("scriptIsActive".into())));
}

// ---- import (P2: PST import) ----------------------------------------------
// The `Email/import` and `Mailbox/set` answers below are written from RFC
// 8621 sections 2.5 and 4.8, not recorded; the end-to-end run against the
// reference server is described in the architecture document.

use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};

fn import_request(raw: &[u8]) -> ImportRequest {
    ImportRequest {
        raw: raw.to_vec(),
        mailbox: RemoteMailboxId("mb1".into()),
        keywords: vec![Keyword::new("$seen"), Keyword::new("$flagged")],
        received_at: Some(1_700_000_000),
    }
}

#[test]
fn messages_are_uploaded_and_imported_in_one_call() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("upload.json"));
    http.push(413, b"");
    http.push(200, fixture!("upload.json"));
    http.push(
        200,
        br#"{"methodResponses":[["Email/import",{"accountId":"c","created":{"i0":{"id":"e1","blobId":"b","threadId":"t","size":10}},"notCreated":{"i2":{"type":"alreadyExists","existingId":"e0"}}},"0"]],"sessionState":"1"}"#,
    );
    let results = now(backend.import_emails(vec![
        import_request(b"one"),
        import_request(b"two"),
        import_request(b"three"),
    ]))
    .unwrap();
    assert_eq!(
        results,
        vec![
            ImportResult::Created(RemoteEmailId("e1".into())),
            ImportResult::Refused("tooLarge".into()),
            ImportResult::Exists(RemoteEmailId("e0".into())),
        ]
    );
    let sent = http.sent.borrow();
    assert_eq!(sent[1].url, "http://127.0.0.1:18080/jmap/upload/c/");
    assert_eq!(
        sent[1]
            .headers
            .iter()
            .find(|(k, _)| k == "Content-Type")
            .unwrap()
            .1,
        "message/rfc822"
    );
    assert_eq!(sent[1].body, b"one");
    drop(sent);
    let call = http.body(4)["methodCalls"][0].clone();
    assert_eq!(call[0], "Email/import");
    let emails = call[1]["emails"].as_object().unwrap();
    assert_eq!(emails.len(), 2, "the refused message is not imported");
    assert_eq!(emails["i0"]["mailboxIds"]["mb1"], true);
    assert_eq!(emails["i0"]["keywords"]["$seen"], true);
    assert_eq!(emails["i0"]["keywords"]["$flagged"], true);
    assert_eq!(emails["i0"]["receivedAt"], "2023-11-14T22:13:20Z");
}

#[test]
fn an_import_refusal_is_per_message_and_a_temporary_one_fails_the_call() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("upload.json"));
    http.push(200, fixture!("upload.json"));
    http.push(
        200,
        br#"{"methodResponses":[["Email/import",{"accountId":"c","created":{},"notCreated":{"i0":{"type":"invalidEmail"},"i1":{"type":"serverFail"}}},"0"]],"sessionState":"1"}"#,
    );
    let result = now(backend.import_emails(vec![import_request(b"a"), import_request(b"b")]));
    assert!(matches!(result, Err(e) if e.is_transient()));
}

#[test]
fn a_message_missing_from_the_answer_ends_the_results_there() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("upload.json"));
    http.push(200, fixture!("upload.json"));
    http.push(
        200,
        br#"{"methodResponses":[["Email/import",{"accountId":"c","created":{"i1":{"id":"e2"}}},"0"]],"sessionState":"1"}"#,
    );
    let results =
        now(backend.import_emails(vec![import_request(b"a"), import_request(b"b")])).unwrap();
    assert!(results.is_empty(), "the caller checks the mailbox for both");
}

#[test]
fn mailboxes_are_created_under_their_parent() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    assert!(backend.import_supported());
    http.push(
        200,
        br#"{"methodResponses":[["Mailbox/set",{"accountId":"c","created":{"m":{"id":"mb9"}}},"0"]],"sessionState":"1"}"#,
    );
    http.push(
        200,
        br#"{"methodResponses":[["Mailbox/set",{"accountId":"c","notCreated":{"m":{"type":"invalidProperties"}}},"0"]],"sessionState":"1"}"#,
    );
    let id = now(backend.create_mailbox("Imported", Some(&RemoteMailboxId("mb1".into())))).unwrap();
    assert_eq!(id, RemoteMailboxId("mb9".into()));
    let call = http.body(1)["methodCalls"][0].clone();
    assert_eq!(call[0], "Mailbox/set");
    assert_eq!(call[1]["create"]["m"]["name"], "Imported");
    assert_eq!(call[1]["create"]["m"]["parentId"], "mb1");
    let refused = now(backend.create_mailbox("Bad", None));
    assert_eq!(
        refused,
        Err(MailError::Rejected("invalidProperties".into()))
    );
    assert_eq!(
        http.body(2)["methodCalls"][0][1]["create"]["m"]["parentId"],
        Value::Null
    );
}

// ---- folder changes (card p4-19) ----
//
// The answers follow the shape the reference server gave to the opt-in test
// `dev_server_housekeeping` (2026-11-22), with synthetic ids.

fn answer(method: &str, args: &str) -> Vec<u8> {
    format!(r#"{{"methodResponses":[["{method}",{args},"0"]],"sessionState":"1"}}"#).into_bytes()
}

#[test]
fn a_folder_update_sends_name_and_parent_and_reports_refusals() {
    use nomailer_core::backend::mail::MailboxChange;
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(
        200,
        &answer("Mailbox/set", r#"{"accountId":"c","updated":{"mb5":null}}"#),
    );
    http.push(
        200,
        &answer(
            "Mailbox/set",
            r#"{"accountId":"c","notUpdated":{"mb5":{"type":"forbidden"}}}"#,
        ),
    );
    http.push(
        200,
        &answer(
            "Mailbox/set",
            r#"{"accountId":"c","notUpdated":{"mb5":{"type":"notFound"}}}"#,
        ),
    );
    let update = MailboxChange::Update {
        mailbox: RemoteMailboxId("mb5".into()),
        name: "Clients".into(),
        parent: Some(RemoteMailboxId("mb1".into())),
    };
    now(backend.change_folder(&update)).unwrap();
    let call = http.body(1)["methodCalls"][0].clone();
    assert_eq!(call[0], "Mailbox/set");
    assert_eq!(call[1]["update"]["mb5"]["name"], "Clients");
    assert_eq!(call[1]["update"]["mb5"]["parentId"], "mb1");
    assert_eq!(
        now(backend.change_folder(&update)),
        Err(MailError::Rejected("forbidden".into()))
    );
    assert_eq!(
        now(backend.change_folder(&update)),
        Err(MailError::NotFound)
    );
}

#[test]
fn folders_are_destroyed_one_per_call_with_their_mail() {
    use nomailer_core::backend::mail::MailboxChange;
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(
        200,
        &answer("Mailbox/set", r#"{"accountId":"c","destroyed":["mb6"]}"#),
    );
    // Gone already: a repeat after a lost answer.
    http.push(
        200,
        &answer(
            "Mailbox/set",
            r#"{"accountId":"c","notDestroyed":{"mb5":{"type":"notFound"}}}"#,
        ),
    );
    let destroy = MailboxChange::Destroy {
        mailboxes: vec![RemoteMailboxId("mb6".into()), RemoteMailboxId("mb5".into())],
        emails: Vec::new(),
    };
    now(backend.change_folder(&destroy)).unwrap();
    for (i, id) in [(1, "mb6"), (2, "mb5")] {
        let call = http.body(i)["methodCalls"][0].clone();
        assert_eq!(call[1]["destroy"], serde_json::json!([id]));
        assert_eq!(call[1]["onDestroyRemoveEmails"], true);
    }
}

#[test]
fn marking_a_folder_read_works_in_rounds_until_none_is_left() {
    use nomailer_core::backend::mail::MailboxChange;
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(
        200,
        &answer("Email/query", r#"{"accountId":"c","ids":["e1","e2"]}"#),
    );
    http.push(
        200,
        &answer(
            "Email/set",
            r#"{"accountId":"c","updated":{"e1":null,"e2":null}}"#,
        ),
    );
    http.push(200, &answer("Email/query", r#"{"accountId":"c","ids":[]}"#));
    let read = MailboxChange::MarkRead {
        mailbox: RemoteMailboxId("mb1".into()),
        before: 1_795_165_200,
    };
    now(backend.change_folder(&read)).unwrap();
    let query = http.body(1)["methodCalls"][0][1].clone();
    assert_eq!(query["filter"]["inMailbox"], "mb1");
    assert_eq!(query["filter"]["notKeyword"], "$seen");
    assert_eq!(query["filter"]["before"], "2026-11-20T09:00:00Z");
    let set = http.body(2)["methodCalls"][0][1].clone();
    assert_eq!(set["update"]["e2"]["keywords/$seen"], true);
    // A server that keeps answering the same ids ends the operation.
    http.push(
        200,
        &answer("Email/query", r#"{"accountId":"c","ids":["e1"]}"#),
    );
    http.push(
        200,
        &answer("Email/set", r#"{"accountId":"c","updated":{"e1":null}}"#),
    );
    http.push(
        200,
        &answer("Email/query", r#"{"accountId":"c","ids":["e1"]}"#),
    );
    assert!(matches!(
        now(backend.change_folder(&read)),
        Err(MailError::Protocol(_))
    ));
}

#[test]
fn emptying_destroys_mail_only_in_the_folder_and_its_subfolders() {
    use nomailer_core::backend::mail::MailboxChange;
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(
        200,
        br#"{"methodResponses":[["Email/query",{"accountId":"c","ids":["e1","e2"]},"0"],["Email/get",{"accountId":"c","list":[{"id":"e1","mailboxIds":{"mbt":true}},{"id":"e2","mailboxIds":{"mbt":true,"mb1":true}}],"notFound":[]},"1"]],"sessionState":"1"}"#,
    );
    http.push(
        200,
        &answer(
            "Email/set",
            r#"{"accountId":"c","updated":{"e2":null},"destroyed":["e1"]}"#,
        ),
    );
    http.push(
        200,
        br#"{"methodResponses":[["Email/query",{"accountId":"c","ids":[]},"0"],["Email/get",{"accountId":"c","list":[],"notFound":[]},"1"]],"sessionState":"1"}"#,
    );
    http.push(
        200,
        &answer("Mailbox/set", r#"{"accountId":"c","destroyed":["mbc"]}"#),
    );
    let empty = MailboxChange::Empty {
        mailbox: RemoteMailboxId("mbt".into()),
        before: 1_795_165_200,
        children: vec![RemoteMailboxId("mbc".into())],
        emails: Vec::new(),
    };
    now(backend.change_folder(&empty)).unwrap();
    let set = http.body(2)["methodCalls"][0][1].clone();
    assert_eq!(set["destroy"], serde_json::json!(["e1"]));
    assert_eq!(set["update"]["e2"]["mailboxIds/mbt"], Value::Null);
    assert_eq!(
        http.body(4)["methodCalls"][0][1]["destroy"],
        serde_json::json!(["mbc"])
    );
}

// ---- send later and the quota (cards p4-13, p4-15) ------------------------------

#[test]
fn the_session_offers_delayed_send_and_quota() {
    let http = Scripted::default();
    let backend = connect(&http);
    let session = backend.client().session();
    // `maxDelayedSend` counts only with `FUTURERELEASE` among the extensions.
    assert_eq!(session.max_delayed_send, Some(2_592_000));
    assert_eq!(backend.delayed_send_limit(), Some(2_592_000));
    assert!(session.can_quota);
}

#[test]
fn a_session_without_future_release_cannot_hold() {
    let http = Scripted::default();
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace("\"FUTURERELEASE\":[],", "");
    http.push(200, session.as_bytes());
    let backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    assert_eq!(backend.delayed_send_limit(), None);
    let http = Scripted::default();
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace("\"maxDelayedSend\":2592000", "\"maxDelayedSend\":0");
    http.push(200, session.as_bytes());
    let backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    assert_eq!(backend.delayed_send_limit(), None);
}

#[test]
fn a_held_send_carries_holduntil_and_returns_the_submission() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-submission-set-held.json"));
    // 2026-11-22T14:18:51Z
    let release = 1_795_357_131;
    let held = now(backend.send_held(&outgoing(), &folders(), NOTHING_EARLIER, release)).unwrap();
    assert_eq!(held.submission, "ck");
    assert_eq!(held.checkpoint, WriteCheckpoint("s2qta".into()));
    let body = http.body(1);
    let create = &body["methodCalls"][1][1]["create"]["submission"];
    assert_eq!(create["emailId"], "#message");
    assert_eq!(
        create["envelope"]["mailFrom"],
        serde_json::json!({
            "email": "alice@example.test",
            "parameters": { "HOLDUNTIL": "2026-11-22T14:18:51Z" },
        })
    );
    // To and Bcc name the same address: one recipient.
    assert_eq!(
        create["envelope"]["rcptTo"],
        serde_json::json!([{ "email": "alice@example.test" }])
    );
    // The message is filed in Sent when the submission is accepted, as for
    // an immediate send.
    assert_eq!(
        body["methodCalls"][1][1]["onSuccessUpdateEmail"]["#submission"]["mailboxIds/e"],
        true
    );
}

#[test]
fn an_immediate_send_has_no_envelope() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-submission-set.json"));
    now(backend.send(&outgoing(), &folders(), NOTHING_EARLIER)).unwrap();
    let body = http.body(1);
    assert!(
        body["methodCalls"][1][1]["create"]["submission"]
            .get("envelope")
            .is_none()
    );
}

#[test]
fn a_held_send_is_cancelled_and_filed_as_a_draft() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-submission-get-pending.json"));
    http.push(200, fixture!("email-submission-set-canceled.json"));
    http.push(200, fixture!("email-set-update-draft.json"));
    let copy = now(backend.cancel_held("ck", "m@example.test", &folders())).unwrap();
    assert_eq!(copy, RemoteEmailId("m13aaadhxy".into()));
    assert_eq!(methods(&http, 1), ["EmailSubmission/get"]);
    assert_eq!(methods(&http, 2), ["EmailSubmission/set"]);
    assert_eq!(
        http.body(2)["methodCalls"][0][1]["update"],
        serde_json::json!({ "ck": { "undoStatus": "canceled" } })
    );
    assert_eq!(methods(&http, 3), ["Email/set"]);
    assert_eq!(
        http.body(3)["methodCalls"][0][1]["update"],
        serde_json::json!({ "m13aaadhxy": { "mailboxIds": { "d": true }, "keywords/$draft": true } })
    );
}

#[test]
fn cancelling_again_after_a_lost_answer_only_files_the_draft() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-submission-get-canceled.json"));
    http.push(200, fixture!("email-set-update-draft.json"));
    now(backend.cancel_held("ck", "m@example.test", &folders())).unwrap();
    assert_eq!(http.sent.borrow().len(), 3, "no second cancel");
    assert_eq!(methods(&http, 2), ["Email/set"]);
}

#[test]
fn a_released_message_cannot_be_cancelled() {
    for (get, set) in [
        ("final", None),
        (
            "pending",
            Some(fixture!("email-submission-set-cannot-unsend.json")),
        ),
    ] {
        let http = Scripted::default();
        let mut backend = connect(&http);
        match get {
            "final" => http.push(200, fixture!("email-submission-get-final.json")),
            _ => http.push(200, fixture!("email-submission-get-pending.json")),
        }
        if let Some(set) = set {
            http.push(200, set);
        }
        let result = now(backend.cancel_held("ck", "m@example.test", &folders()));
        assert_eq!(
            result,
            Err(MailError::Rejected("cannotUnsend".into())),
            "{get}"
        );
        // The message stays where it is: nothing is filed back.
        assert!(
            http.sent
                .borrow()
                .iter()
                .skip(1)
                .all(|r| !String::from_utf8_lossy(&r.body).contains("Email/set"))
        );
    }
}

#[test]
fn the_quota_of_an_account_without_a_limit_is_unlimited() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("quota-get-empty.json"));
    // The server offers quota; the account has no limit (card p5-11, D77).
    assert_eq!(now(backend.quota()).unwrap(), QuotaStatus::Unlimited);
    let body = http.body(1);
    assert_eq!(body["methodCalls"][0][0], "Quota/get");
    assert_eq!(body["methodCalls"][0][1]["ids"], Value::Null);
    assert!(
        body["using"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u == "urn:ietf:params:jmap:quota")
    );
}

#[test]
fn a_quota_list_without_a_byte_quota_for_mail_is_unlimited() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    // Only a count quota: nothing limits the bytes of mail.
    http.push(200, fixture!("quota-get-count-only.json"));
    assert_eq!(now(backend.quota()).unwrap(), QuotaStatus::Unlimited);
}

#[test]
fn an_account_whose_server_offers_no_quota_is_unsupported_and_sends_nothing() {
    let http = Scripted::default();
    let mut backend = connect_shared(&http).for_account("c").unwrap();
    assert_eq!(now(backend.quota()).unwrap(), QuotaStatus::Unsupported);
}

#[test]
fn the_quota_shown_counts_bytes_of_mail_with_the_least_room_left() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("quota-get.json"));
    let quota = now(backend.quota()).unwrap().limited().unwrap();
    // The count quota is ignored; the mailbox quota has 1,000 bytes left,
    // the domain quota 491,000.
    assert_eq!(
        (
            quota.used,
            quota.hard_limit,
            quota.warn_limit,
            quota.soft_limit
        ),
        (9000, 10000, Some(8000), None)
    );
}

#[test]
fn an_unknown_submission_is_found_by_the_message_id_of_its_email() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    // Pending submissions, their emails' Message-IDs: the one asked for is
    // the second.
    let lookup = serde_json::json!({ "methodResponses": [
        ["EmailSubmission/query", { "accountId": "c", "ids": ["ck", "cl"] }, "0"],
        ["EmailSubmission/get", { "accountId": "c", "list": [
            { "id": "ck", "emailId": "m1" }, { "id": "cl", "emailId": "m2" }
        ], "notFound": [] }, "1"],
        ["Email/get", { "accountId": "c", "list": [
            { "id": "m1", "messageId": ["other@example.test"] },
            { "id": "m2", "messageId": ["m@example.test"] }
        ], "notFound": [] }, "2"],
    ], "sessionState": "x" });
    http.push(200, lookup.to_string().as_bytes());
    http.push(200, fixture!("email-submission-get-pending.json"));
    http.push(200, fixture!("email-submission-set-canceled.json"));
    http.push(200, fixture!("email-set-update-draft.json"));
    now(backend.cancel_held("", "m@example.test", &folders())).unwrap();
    assert_eq!(
        methods(&http, 1),
        ["EmailSubmission/query", "EmailSubmission/get", "Email/get"]
    );
    assert_eq!(
        http.body(2)["methodCalls"][0][1]["ids"],
        serde_json::json!(["cl"])
    );
}

#[test]
fn nothing_pending_for_a_message_means_it_was_released() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    let none = serde_json::json!({ "methodResponses": [
        ["EmailSubmission/query", { "accountId": "c", "ids": [] }, "0"],
        ["EmailSubmission/get", { "accountId": "c", "list": [], "notFound": [] }, "1"],
        ["Email/get", { "accountId": "c", "list": [], "notFound": [] }, "2"],
    ], "sessionState": "x" });
    http.push(200, none.to_string().as_bytes());
    assert_eq!(
        now(backend.cancel_held("", "m@example.test", &folders())),
        Err(MailError::Rejected("cannotUnsend".into()))
    );
}

// ---- receipts (card p4-14) ------------------------------------------------------

#[test]
fn the_session_offers_delivery_receipts_with_dsn() {
    let http = Scripted::default();
    let backend = connect(&http);
    assert!(backend.client().session().can_dsn);
    assert!(backend.delivery_receipts());
    let http = Scripted::default();
    let session = String::from_utf8(fixture!("session.json").to_vec())
        .unwrap()
        .replace("\"DSN\":[],", "");
    http.push(200, session.as_bytes());
    let backend = now(JmapMailBackend::connect(&http, SERVER, &credentials())).unwrap();
    assert!(!backend.delivery_receipts());
}

#[test]
fn receipts_asked_for_go_into_the_message_and_the_envelope() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-submission-set.json"));
    let mut message = outgoing();
    message.read_receipt_to = Some(message.from.clone());
    message.delivery_receipt = true;
    now(backend.send(&message, &folders(), NOTHING_EARLIER)).unwrap();
    let body = http.body(1);
    let email = &body["methodCalls"][0][1]["create"]["message"];
    assert_eq!(
        email["header:Disposition-Notification-To:asAddresses"],
        serde_json::json!([{ "name": null, "email": "alice@example.test" }])
    );
    let envelope = &body["methodCalls"][1][1]["create"]["submission"]["envelope"];
    assert_eq!(
        envelope["mailFrom"],
        serde_json::json!({ "email": "alice@example.test", "parameters": { "RET": "HDRS" } })
    );
    assert_eq!(
        envelope["rcptTo"],
        serde_json::json!([{ "email": "alice@example.test", "parameters": { "NOTIFY": "SUCCESS,FAILURE" } }])
    );
}

#[test]
fn a_held_send_with_a_delivery_receipt_has_both_parameters() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-submission-set-held.json"));
    let mut message = outgoing();
    message.delivery_receipt = true;
    now(backend.send_held(&message, &folders(), NOTHING_EARLIER, 1_795_357_131)).unwrap();
    let body = http.body(1);
    assert_eq!(
        body["methodCalls"][1][1]["create"]["submission"]["envelope"]["mailFrom"]["parameters"],
        serde_json::json!({ "HOLDUNTIL": "2026-11-22T14:18:51Z", "RET": "HDRS" })
    );
}

fn report() -> OutgoingReport {
    OutgoingReport {
        // The id of the copies in the recorded `Email/get` answers.
        message_id: "4d499ce7768e934a0f62082a7e248add@example.test".into(),
        identity: Some(RemoteIdentityId("b".into())),
        from: EmailAddress {
            name: None,
            email: "alice@example.test".into(),
        },
        to: vec![
            EmailAddress {
                name: None,
                email: "bob@example.test".into(),
            },
            EmailAddress {
                name: None,
                email: "BOB@example.test".into(),
            },
        ],
        raw: b"Subject: Read: Hello\r\n\r\nDisplayed.\r\n".to_vec(),
    }
}

/// A synthetic answer of the shape the server gives to `Email/import` and
/// `EmailSubmission/set` with `onSuccessUpdateEmail`.
const REPORT_SENT: &[u8] = br##"{"methodResponses":[["Email/import",{"accountId":"c","oldState":"s1","newState":"s2","created":{"report":{"id":"r1","blobId":"b1","threadId":"t1","size":40}}},"0"],["EmailSubmission/set",{"accountId":"c","newState":"x1","created":{"submission":{"id":"g1","undoStatus":"final"}}},"1"],["Email/set",{"accountId":"c","oldState":"s2","newState":"s3","updated":{"r1":null}},"1"]],"sessionState":"51ee9c23"}"##;

#[test]
fn a_report_is_imported_into_sent_and_submitted_with_a_null_sender() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("upload.json"));
    http.push(200, REPORT_SENT);
    let outcome = now(backend.send_report(&report(), &folders(), NOTHING_EARLIER)).unwrap();
    assert!(!outcome.already_sent);
    assert_eq!(outcome.checkpoint, WriteCheckpoint("s2".into()));
    assert_eq!(
        http.sent.borrow()[1].body,
        b"Subject: Read: Hello\r\n\r\nDisplayed.\r\n"
    );
    assert_eq!(methods(&http, 2), ["Email/import", "EmailSubmission/set"]);
    let body = http.body(2);
    let import = &body["methodCalls"][0][1]["emails"]["report"];
    assert_eq!(import["mailboxIds"], serde_json::json!({ "e": true }));
    assert_eq!(
        import["keywords"],
        serde_json::json!({ "$draft": true, "$seen": true })
    );
    let submit = &body["methodCalls"][1][1];
    assert_eq!(submit["create"]["submission"]["emailId"], "#report");
    assert_eq!(submit["create"]["submission"]["identityId"], "b");
    assert_eq!(
        submit["create"]["submission"]["envelope"],
        serde_json::json!({
            "mailFrom": { "email": "" },
            "rcptTo": [{ "email": "bob@example.test" }],
        })
    );
    assert_eq!(
        submit["onSuccessUpdateEmail"]["#submission"],
        serde_json::json!({ "keywords/$draft": null })
    );
}

/// The answer of a server that does not allow the empty envelope sender.
const REPORT_NULL_SENDER_REFUSED: &[u8] = br##"{"methodResponses":[["Email/import",{"accountId":"c","oldState":"s1","newState":"s2","created":{"report":{"id":"r1","blobId":"b1","threadId":"t1","size":40}}},"0"],["EmailSubmission/set",{"accountId":"c","newState":"x1","notCreated":{"submission":{"type":"invalidProperties","description":"Invalid e-mail address \"\".","properties":["envelope"]}}},"1"]],"sessionState":"51ee9c23"}"##;

/// The answer to the second submission of the imported copy.
const REPORT_RESUBMITTED: &[u8] = br##"{"methodResponses":[["EmailSubmission/set",{"accountId":"c","newState":"x2","created":{"submission":{"id":"g1","undoStatus":"final"}}},"0"],["Email/set",{"accountId":"c","oldState":"s2","newState":"s3","updated":{"r1":null}},"0"]],"sessionState":"51ee9c23"}"##;

#[test]
fn a_report_refused_for_its_null_sender_is_submitted_from_the_account() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("upload.json"));
    http.push(200, REPORT_NULL_SENDER_REFUSED);
    http.push(200, REPORT_RESUBMITTED);
    let outcome = now(backend.send_report(&report(), &folders(), NOTHING_EARLIER)).unwrap();
    assert!(!outcome.already_sent);
    assert_eq!(outcome.checkpoint, WriteCheckpoint("s2".into()));
    assert_eq!(methods(&http, 3), ["EmailSubmission/set"]);
    let body = http.body(3);
    let submit = &body["methodCalls"][0][1];
    assert_eq!(submit["create"]["submission"]["emailId"], "r1");
    assert_eq!(
        submit["create"]["submission"]["envelope"],
        serde_json::json!({
            "mailFrom": { "email": "alice@example.test" },
            "rcptTo": [{ "email": "bob@example.test" }],
        })
    );
    assert_eq!(
        submit["onSuccessUpdateEmail"]["#submission"],
        serde_json::json!({ "keywords/$draft": null })
    );
    assert_eq!(http.sent.borrow().len(), 4, "one upload, two requests");
}

#[test]
fn a_report_refused_for_another_reason_is_not_submitted_again() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("upload.json"));
    http.push(
        200,
        br##"{"methodResponses":[["Email/import",{"accountId":"c","oldState":"s1","newState":"s2","created":{"report":{"id":"r1","blobId":"b1","threadId":"t1","size":40}}},"0"],["EmailSubmission/set",{"accountId":"c","newState":"x1","notCreated":{"submission":{"type":"forbiddenFrom"}}},"1"]],"sessionState":"51ee9c23"}"##,
    );
    let error = now(backend.send_report(&report(), &folders(), NOTHING_EARLIER)).unwrap_err();
    assert!(matches!(error, MailError::Rejected(ref k) if k == "forbiddenFrom"));
    assert_eq!(http.sent.borrow().len(), 3, "no second submission");
}

#[test]
fn a_report_after_a_lost_response_is_not_sent_again() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("email-changes-copies.json"));
    http.push(200, fixture!("email-get-copies.json"));
    http.push(200, fixture!("email-get-state.json"));
    let since = WriteCheckpoint("s1qmq".into());
    let earlier = Earlier {
        known: None,
        unconfirmed_since: Some(&since),
    };
    let outcome = now(backend.send_report(&report(), &folders(), earlier)).unwrap();
    assert!(outcome.already_sent);
    assert_eq!(
        http.sent.borrow().len(),
        4,
        "nothing was uploaded or submitted"
    );
}

// ---- shared accounts (cards p4-16, p4-17) --------------------------------------

fn connect_shared(http: &Scripted) -> JmapMailBackend<&Scripted> {
    http.push(200, fixture!("session-shared.json"));
    now(JmapMailBackend::connect(http, SERVER, &credentials())).unwrap()
}

#[test]
fn a_shared_account_in_the_session_is_reported_with_its_owner() {
    let http = Scripted::default();
    let backend = connect_shared(&http);
    assert_eq!(backend.client().session().account_id, "g");
    assert!(backend.sharing_supported());
    let shared = backend.shared_accounts();
    assert_eq!(shared.len(), 1);
    assert_eq!(shared[0].remote_id, "c");
    assert_eq!(shared[0].owner_principal.as_deref(), Some("c"));
    assert_eq!(shared[0].owner_email.as_deref(), Some("alice@example.test"));
    // The session without shared accounts reports none.
    let plain = Scripted::default();
    assert!(connect(&plain).shared_accounts().is_empty());
}

#[test]
fn a_linked_backend_addresses_the_shared_account_without_submission() {
    let http = Scripted::default();
    let backend = connect_shared(&http).for_account("c").unwrap();
    let session = backend.client().session();
    assert_eq!(session.account_id, "c");
    assert!(
        !session.can_submit,
        "the shared account offers no submission"
    );
    assert!(!session.can_quota && !session.can_sieve && !session.can_auto_reply);
    assert_eq!(session.calendars_account_id.as_deref(), Some("c"));
    assert_eq!(session.contacts_account_id.as_deref(), Some("c"));
    // A linked backend never reports linked accounts of its own.
    assert!(backend.shared_accounts().is_empty());
    let gone = Scripted::default();
    assert_eq!(
        connect_shared(&gone).for_account("zz").unwrap_err(),
        MailError::NotFound
    );
}

#[test]
fn shared_folders_carry_the_users_rights() {
    use nomailer_core::share::{mailbox as right, mailbox_read_only};
    let http = Scripted::default();
    let mut backend = connect_shared(&http).for_account("c").unwrap();
    http.push(200, fixture!("mailbox-get-shared.json"));
    let list = now(backend.list_mailboxes()).unwrap();
    let body = http.body(1);
    assert_eq!(body["methodCalls"][0][1]["accountId"], "c");
    let props = body["methodCalls"][0][1]["properties"].as_array().unwrap();
    assert!(props.iter().any(|p| p == "myRights") && props.iter().any(|p| p == "shareWith"));
    assert!(
        body["using"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u == "urn:ietf:params:jmap:mail:share")
    );
    let access = list[0].access.as_ref().unwrap();
    assert!(access.rights.contains(right::READ_ITEMS));
    assert!(!access.rights.contains(right::REMOVE_ITEMS));
    assert!(!access.rights.contains(right::SHARE));
    assert_eq!(access.share_with, None);
    assert!(
        !mailbox_read_only(Some(access)),
        "the user may still mark mail read"
    );
}

#[test]
fn an_owners_folder_lists_its_shares_with_a_preset() {
    use nomailer_core::share::{SharePreset, ShareTarget, preset_of};
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("mailbox-get-owner.json"));
    let list = now(backend.list_mailboxes()).unwrap();
    let shares = list[0].access.as_ref().unwrap().share_with.clone().unwrap();
    // Shared as Reviewer; the server's own `maySetMetadata` is ignored.
    assert_eq!(
        preset_of(ShareTarget::Mailbox, &shares["g"]),
        Some(SharePreset::Reviewer)
    );
}

#[test]
fn a_folder_share_is_one_patch_of_share_with() {
    use nomailer_core::share::{SharePreset, ShareTarget, preset_rights};
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(200, fixture!("mailbox-set-share.json"));
    now(
        backend.change_folder(&nomailer_core::backend::mail::MailboxChange::Share {
            mailbox: RemoteMailboxId("jp".into()),
            principal: "g".into(),
            rights: Some(preset_rights(ShareTarget::Mailbox, SharePreset::Reviewer)),
        }),
    )
    .unwrap();
    let body = http.body(1);
    let patch = &body["methodCalls"][0][1]["update"]["jp"]["shareWith/g"];
    assert_eq!(patch["mayReadItems"], true);
    assert_eq!(patch["mayRemoveItems"], false);
    assert_eq!(patch["mayShare"], false);
    assert_eq!(patch.as_object().unwrap().len(), 10);
    // Removing the share sends null for the entry.
    http.push(200, fixture!("mailbox-set-share.json"));
    now(
        backend.change_folder(&nomailer_core::backend::mail::MailboxChange::Share {
            mailbox: RemoteMailboxId("jp".into()),
            principal: "g".into(),
            rights: None,
        }),
    )
    .unwrap();
    assert!(http.body(2)["methodCalls"][0][1]["update"]["jp"]["shareWith/g"].is_null());
}

#[test]
fn principals_are_searched_and_read() {
    let http = Scripted::default();
    let mut backend = connect_shared(&http);
    http.push(200, fixture!("principal-query.json"));
    http.push(200, fixture!("principal-get.json"));
    let found = now(backend.search_principals("bob", 20)).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].id, "g");
    assert_eq!(found[0].email.as_deref(), Some("bob@example.test"));
    let query = http.body(1);
    assert_eq!(query["methodCalls"][0][0], "Principal/query");
    assert_eq!(query["methodCalls"][0][1]["filter"]["text"], "bob");
    assert!(
        query["using"]
            .as_array()
            .unwrap()
            .iter()
            .any(|u| u == "urn:ietf:params:jmap:principals")
    );
    // An address is looked up by `email`.
    http.push(200, fixture!("principal-query.json"));
    http.push(200, fixture!("principal-get.json"));
    now(backend.search_principals("bob@example.test", 20)).unwrap();
    assert_eq!(
        http.body(3)["methodCalls"][0][1]["filter"]["email"],
        "bob@example.test"
    );
    // A refused directory search is a refusal the dialog explains.
    http.push(
        200,
        br#"{"methodResponses":[["error",{"type":"forbidden","description":"The administrator has disabled directory queries."},"0"]],"sessionState":"x"}"#,
    );
    assert_eq!(
        now(backend.search_principals("bob", 20)).unwrap_err(),
        MailError::Rejected("forbidden".into())
    );
}

#[test]
fn the_directory_is_listed_with_its_kinds() {
    use nomailer_core::share::PrincipalKind;
    let http = Scripted::default();
    let mut backend = connect_shared(&http);
    http.push(200, fixture!("principal-directory.json"));
    let (found, complete) = now(backend.list_directory(2000)).unwrap();
    assert!(complete);
    assert_eq!(found.len(), 5);
    let room = found.iter().find(|p| p.id == "h").unwrap();
    // The reference server's test room is an ordinary account.
    assert_eq!(room.kind, PrincipalKind::Individual);
    assert_eq!(room.description.as_deref(), Some("Room A (synthetic room)"));
    let body = http.body(1);
    let calls = body["methodCalls"].as_array().unwrap();
    assert_eq!(calls[0][0], "Principal/query");
    assert_eq!(calls[0][1]["calculateTotal"], true);
    assert_eq!(calls[0][1]["limit"], 2000);
    assert!(calls[0][1].get("filter").is_none());
    assert_eq!(calls[1][1]["#ids"]["resultOf"], "0");

    http.push(200, fixture!("principal-directory-kinds.json"));
    let (found, complete) = now(backend.list_directory(3)).unwrap();
    assert!(!complete, "the total says more exist");
    let kinds: Vec<_> = found.iter().map(|p| p.kind).collect();
    assert_eq!(
        kinds,
        [
            PrincipalKind::Group,
            PrincipalKind::Location,
            PrincipalKind::Resource
        ]
    );
    // A blank description is none.
    assert_eq!(found[0].description, None);
    assert_eq!(found[2].email, None);

    http.push(
        200,
        br#"{"methodResponses":[["error",{"type":"forbidden","description":"The administrator has disabled directory queries."},"0"],["error",{"type":"invalidResultReference"},"1"]],"sessionState":"x"}"#,
    );
    assert_eq!(
        now(backend.list_directory(2000)).unwrap_err(),
        MailError::Rejected("forbidden".into())
    );
}

#[test]
fn a_shared_account_with_no_calendar_shared_has_no_calendars() {
    use nomailer_core::backend::pim::{PimBackend, PimKind};
    let http = Scripted::default();
    let mut backend = connect_shared(&http).for_account("c").unwrap();
    http.push(200, fixture!("calendar-get-not-shared.json"));
    assert!(
        now(backend.list_collections(PimKind::Calendar))
            .unwrap()
            .is_empty()
    );
    http.push(200, fixture!("addressbook-get-shared.json"));
    let books = now(backend.list_collections(PimKind::Contacts)).unwrap();
    assert_eq!(books.len(), 1);
    assert!(books[0].may_write && !books[0].may_share && !books[0].may_delete);
}

#[test]
fn the_users_own_account_does_not_hide_an_unsupported_method() {
    use nomailer_core::backend::pim::{PimBackend, PimKind};
    let http = Scripted::default();
    let mut backend = connect_shared(&http);
    // Only a linked account reads this answer as "nothing shared".
    http.push(200, fixture!("calendar-get-not-shared.json"));
    assert!(now(backend.list_collections(PimKind::Calendar)).is_err());
}

/// A page that failed among pages sent at once (card perf-08): the pages
/// after it are dropped although they came, so the cursor never passes
/// the failed page; when the first page failed, the folder fails.
#[test]
fn a_failed_page_among_pages_at_once_stops_the_folder_there() {
    let http = Scripted::default();
    let mut backend = connect_with_get_limit(&http, 25);
    http.push(200, &summary_page(&span(40, 16), 40, 0));
    http.push(500, b"");
    http.push(200, &summary_page(&span(10, 1), 40, 30));
    let ask = PageAsk {
        mailbox: RemoteMailboxId("a".into()),
        cursor: None,
        pages: 3,
    };
    let listed = now(backend.list_pages(std::slice::from_ref(&ask), 500));
    assert_eq!(listed.requests, 3);
    let pages = listed.mailboxes.into_iter().next().unwrap().unwrap();
    assert_eq!(pages.len(), 1);
    assert_eq!(pages[0].page.next.as_ref().unwrap().0, "1795165216:1");

    http.push(500, b"");
    http.push(200, &summary_page(&span(25, 1), 40, 15));
    let listed = now(backend.list_pages(&[PageAsk { pages: 2, ..ask }], 500));
    assert!(listed.mailboxes[0].is_err());
}
