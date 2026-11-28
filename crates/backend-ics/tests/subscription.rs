//! Calendar subscriptions through a scripted `HttpClient` and the store in
//! memory, with the synthetic files of `fixtures/` (card l-01).

// Test helpers may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nomailer_backend_ics::feed::{MAX_BODY, MAX_EVENTS};
use nomailer_backend_ics::state::State;
use nomailer_backend_ics::{Address, AddressError, Subscription, describe, due, preview};
use nomailer_core::backend::mail::{MailError, SyncToken};
use nomailer_core::backend::pim::{
    ObjectChangesOutcome, PimBackend, PimKind, RemoteCollectionId, RemoteObjectId,
};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::sync::sync_kind;
use nomailer_core::pim::{PimStore, occurrences};
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use nomailer_core::shell::{HttpClient, Store};
use nomailer_core::sync::SyncError;
use nomailer_store_mem::MemStore;
use serde_json::Map;

const URL: &str = "webcal://cal.example.test/published/s3cr3t-token/basic.ics";
const NOW: i64 = 1_793_000_000_000;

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

#[derive(Default)]
struct Scripted {
    responses: RefCell<VecDeque<Result<HttpResponse, HttpError>>>,
    sent: RefCell<Vec<HttpRequest>>,
}

impl Scripted {
    fn reply(&self, status: u16, headers: &[(&str, &str)], body: &[u8]) {
        self.responses.borrow_mut().push_back(Ok(HttpResponse {
            status,
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.to_vec(),
        }));
    }

    fn fail(&self, e: HttpError) {
        self.responses.borrow_mut().push_back(Err(e));
    }

    fn header(&self, index: usize, name: &str) -> Option<String> {
        self.sent.borrow()[index]
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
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

fn store() -> (MemStore, AccountId) {
    let store = MemStore::new();
    let id = store
        .create_account(&NewAccount {
            name: "Team Holidays".into(),
            session_url: "ics://cal.example.test".into(),
            username: String::new(),
        })
        .unwrap();
    (store, id)
}

fn subscription<'a>(
    http: &'a Scripted,
    store: &MemStore,
    id: AccountId,
) -> Subscription<&'a Scripted> {
    let since = store.pim_object_state(id, PimKind::Calendar).unwrap();
    Subscription::new(
        http,
        Address::parse(URL).unwrap(),
        "Team Holidays".into(),
        since.as_deref(),
        NOW,
    )
}

fn sync(
    http: &Scripted,
    store: &MemStore,
    id: AccountId,
) -> Result<nomailer_core::pim::sync::PimSyncReport, SyncError> {
    let mut backend = subscription(http, store, id);
    now(sync_kind(&mut backend, store, id, PimKind::Calendar))
}

/// The stored events' titles, sorted.
fn titles(store: &MemStore, id: AccountId) -> Vec<String> {
    let ids = store.remote_object_ids(id, PimKind::Calendar).unwrap();
    let mut out: Vec<String> = store
        .objects_for_sync(id, PimKind::Calendar, &ids, &[])
        .unwrap()
        .iter()
        .map(|o| o.effective()["title"].as_str().unwrap().to_owned())
        .collect();
    out.sort();
    out
}

fn state(store: &MemStore, id: AccountId) -> State {
    State::parse(
        &store
            .pim_object_state(id, PimKind::Calendar)
            .unwrap()
            .unwrap(),
    )
    .unwrap()
}

#[test]
fn a_first_sync_stores_the_events_without_alarms_tasks_or_journal() {
    let http = Scripted::default();
    let (store, id) = store();
    http.reply(200, &[("ETag", "\"v1\"")], fixture!("basic.ics"));
    let report = sync(&http, &store, id).unwrap();
    assert!(report.supported && report.full);
    assert_eq!(report.stored, 2);
    // webcal: became https:, and the first request is not conditional.
    let sent = http.sent.borrow()[0].clone();
    assert_eq!(sent.method, "GET");
    assert_eq!(
        sent.url,
        "https://cal.example.test/published/s3cr3t-token/basic.ics"
    );
    assert_eq!(sent.max_body, Some(MAX_BODY));
    assert_eq!(http.header(0, "If-None-Match"), None);
    assert_eq!(titles(&store, id), ["Synthetic holiday", "Weekly stand-up"]);
    // No reminders: neither the series nor its moved occurrence keeps one.
    let ids = store.remote_object_ids(id, PimKind::Calendar).unwrap();
    for o in store
        .objects_for_sync(id, PimKind::Calendar, &ids, &[])
        .unwrap()
    {
        let body = o.effective();
        assert!(!body.contains_key("alerts"));
        if let Some(overrides) = body.get("recurrenceOverrides") {
            for patch in overrides.as_object().unwrap().values() {
                assert!(!patch.as_object().unwrap().contains_key("alerts"));
            }
        }
    }
    // The moved occurrence is shown moved.
    let list = occurrences(&store, id, 1_793_500_000, 1_796_000_000, "Asia/Ho_Chi_Minh").unwrap();
    let weekly: Vec<_> = list
        .iter()
        .filter(|o| o.view.title.starts_with("Weekly"))
        .collect();
    assert_eq!(weekly.len(), 4);
    assert!(
        weekly
            .iter()
            .any(|o| o.view.title == "Weekly stand-up (moved)")
    );
    // One read-only calendar named as the account, no colour of its own.
    let calendars = store.collections(id, PimKind::Calendar).unwrap();
    assert_eq!(calendars.len(), 1);
    assert_eq!(calendars[0].name, "Team Holidays");
    assert!(!calendars[0].may_write && !calendars[0].may_delete && !calendars[0].may_share);
    assert_eq!(calendars[0].color, None);
    // The state: the ETag, the hash, the interval of REFRESH-INTERVAL.
    let s = state(&store, id);
    assert_eq!(s.etag.as_deref(), Some("\"v1\""));
    assert_eq!(s.every, 4 * 3600);
    assert_eq!(s.at, NOW);
    assert!(!due(Some(&s.token().0), NOW + 3 * 3_600_000));
    assert!(due(Some(&s.token().0), NOW + 4 * 3_600_000));
}

#[test]
fn an_etag_makes_the_next_fetch_conditional_and_304_changes_nothing() {
    let http = Scripted::default();
    let (store, id) = store();
    http.reply(200, &[("etag", "\"v1\"")], fixture!("basic.ics"));
    sync(&http, &store, id).unwrap();
    http.reply(304, &[], b"");
    let mut backend = Subscription::new(
        &http,
        Address::parse(URL).unwrap(),
        "Team Holidays".into(),
        store
            .pim_object_state(id, PimKind::Calendar)
            .unwrap()
            .as_deref(),
        NOW + 5 * 3_600_000,
    );
    let report = now(sync_kind(&mut backend, &store, id, PimKind::Calendar)).unwrap();
    assert!(!report.full);
    assert_eq!((report.stored, report.removed), (0, 0));
    assert_eq!(http.sent.borrow().len(), 2);
    assert_eq!(http.header(1, "If-None-Match").as_deref(), Some("\"v1\""));
    assert_eq!(titles(&store, id).len(), 2);
    // The time of the check moved on, so the next fetch is due later.
    assert_eq!(state(&store, id).at, NOW + 5 * 3_600_000);
}

#[test]
fn last_modified_is_sent_back_as_if_modified_since() {
    let http = Scripted::default();
    let (store, id) = store();
    let date = "Sun, 01 Nov 2026 00:00:00 GMT";
    http.reply(200, &[("Last-Modified", date)], fixture!("basic.ics"));
    sync(&http, &store, id).unwrap();
    http.reply(304, &[], b"");
    sync(&http, &store, id).unwrap();
    assert_eq!(http.header(1, "If-Modified-Since").as_deref(), Some(date));
    assert_eq!(http.header(1, "If-None-Match"), None);
}

#[test]
fn the_same_body_without_validators_is_no_change() {
    let http = Scripted::default();
    let (store, id) = store();
    http.reply(200, &[], fixture!("basic.ics"));
    sync(&http, &store, id).unwrap();
    http.reply(200, &[], fixture!("basic.ics"));
    let report = sync(&http, &store, id).unwrap();
    assert!(!report.full);
    assert_eq!(report.stored, 0);
}

#[test]
fn a_changed_body_replaces_the_events() {
    let http = Scripted::default();
    let (store, id) = store();
    http.reply(200, &[("ETag", "\"v1\"")], fixture!("basic.ics"));
    sync(&http, &store, id).unwrap();
    http.reply(200, &[("ETag", "\"v2\"")], fixture!("changed.ics"));
    let report = sync(&http, &store, id).unwrap();
    assert!(report.full);
    assert_eq!(report.removed, 1);
    assert_eq!(
        titles(&store, id),
        ["Second synthetic holiday", "Synthetic holiday (renamed)"]
    );
    assert_eq!(state(&store, id).etag.as_deref(), Some("\"v2\""));
}

#[test]
fn x_wr_names_short_intervals_and_repeated_uids() {
    let http = Scripted::default();
    http.reply(200, &[], fixture!("x-wr.ics"));
    let p = now(preview(&&http, &Address::parse(URL).unwrap())).unwrap();
    assert_eq!(p.name.as_deref(), Some("Published, synthetic"));
    assert_eq!(p.colour, None);
    // PT5M is below the shortest interval honoured.
    assert_eq!(p.refresh, 15 * 60);
    assert_eq!(p.events, 2);
    let (store, id) = store();
    http.reply(200, &[], fixture!("x-wr.ics"));
    sync(&http, &store, id).unwrap();
    let mut ids = store.remote_object_ids(id, PimKind::Calendar).unwrap();
    ids.sort();
    assert_eq!(
        ids,
        [
            RemoteObjectId("dup@example.test".into()),
            RemoteObjectId("dup@example.test#2".into())
        ]
    );
}

#[test]
fn the_preview_reads_name_colour_and_interval() {
    let http = Scripted::default();
    http.reply(200, &[], fixture!("basic.ics"));
    let p = now(preview(&&http, &Address::parse(URL).unwrap())).unwrap();
    // NAME wins over X-WR-CALNAME, REFRESH-INTERVAL over X-PUBLISHED-TTL.
    assert_eq!(p.name.as_deref(), Some("Team Holidays"));
    assert_eq!(p.colour.as_deref(), Some("#40e0d0"));
    assert_eq!(p.refresh, 4 * 3600);
    assert_eq!(p.events, 2);
}

fn assert_fails_with(status: u16, body: &[u8], expected: &str) {
    let http = Scripted::default();
    let (store, id) = store();
    http.reply(200, &[("ETag", "\"v1\"")], fixture!("basic.ics"));
    sync(&http, &store, id).unwrap();
    let before = store.pim_object_state(id, PimKind::Calendar).unwrap();
    http.reply(status, &[], body);
    let Err(SyncError::Backend(e)) = sync(&http, &store, id) else {
        panic!("{status} did not fail the sync");
    };
    assert_eq!(describe(&e), Some(expected), "{status}");
    // The stored events and state stay.
    assert_eq!(titles(&store, id).len(), 2);
    assert_eq!(
        store.pim_object_state(id, PimKind::Calendar).unwrap(),
        before
    );
}

#[test]
fn failures_keep_what_is_stored_and_say_what_went_wrong() {
    let refused = "The calendar's address was refused. Check the address or ask for a new one.";
    assert_fails_with(401, b"", refused);
    assert_fails_with(403, b"", refused);
    assert_fails_with(404, b"", "No calendar was found at this address.");
    assert_fails_with(410, b"", "No calendar was found at this address.");
    assert_fails_with(
        200,
        fixture!("not-a-calendar.html"),
        "This address does not return a calendar.",
    );
    let too_large = "This calendar is too large to subscribe to.";
    assert_fails_with(200, &vec![b'x'; MAX_BODY + 1], too_large);
}

#[test]
fn more_events_than_the_limit_are_refused() {
    let mut ics = String::from("BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//t//t//EN\r\n");
    for i in 0..=MAX_EVENTS {
        ics.push_str(&format!(
            "BEGIN:VEVENT\r\nUID:e{i}@example.test\r\nDTSTAMP:20261101T000000Z\r\nDTSTART:20261201T080000Z\r\nSUMMARY:E\r\nEND:VEVENT\r\n"
        ));
    }
    ics.push_str("END:VCALENDAR\r\n");
    let http = Scripted::default();
    http.reply(200, &[], ics.as_bytes());
    let e = now(preview(&&http, &Address::parse(URL).unwrap())).unwrap_err();
    assert_eq!(
        describe(&e),
        Some("This calendar is too large to subscribe to.")
    );
}

#[test]
fn network_and_server_errors_are_network_failures() {
    let http = Scripted::default();
    http.fail(HttpError::Timeout);
    let e = now(preview(&&http, &Address::parse(URL).unwrap())).unwrap_err();
    assert!(matches!(e, MailError::Network(_)));
    assert_eq!(describe(&e), None);
    http.reply(503, &[], b"");
    let e = now(preview(&&http, &Address::parse(URL).unwrap())).unwrap_err();
    assert!(e.is_transient());
}

#[test]
fn redirects_are_followed_to_https_only() {
    let http = Scripted::default();
    http.reply(
        301,
        &[("Location", "https://cdn.example.test/moved.ics")],
        b"",
    );
    http.reply(200, &[], fixture!("basic.ics"));
    now(preview(&&http, &Address::parse(URL).unwrap())).unwrap();
    assert_eq!(
        http.sent.borrow()[1].url,
        "https://cdn.example.test/moved.ics"
    );

    let http = Scripted::default();
    http.reply(
        302,
        &[("Location", "http://cdn.example.test/moved.ics")],
        b"",
    );
    let e = now(preview(&&http, &Address::parse(URL).unwrap())).unwrap_err();
    assert_eq!(describe(&e), Some(AddressError::NotSecure.message()));
    assert_eq!(http.sent.borrow().len(), 1);

    let http = Scripted::default();
    for _ in 0..10 {
        http.reply(307, &[("Location", "/again.ics")], b"");
    }
    let e = now(preview(&&http, &Address::parse(URL).unwrap())).unwrap_err();
    assert!(matches!(e, MailError::Protocol(_)));
    assert_eq!(http.sent.borrow().len(), 6);
}

#[test]
fn http_is_refused_before_anything_is_sent() {
    assert_eq!(
        Address::parse("http://cal.example.test/a.ics"),
        Err(AddressError::NotSecure)
    );
    assert_eq!(
        AddressError::NotSecure.message(),
        "This address is not secure. Use an https address."
    );
}

#[test]
fn only_calendars_are_offered_and_nothing_can_be_changed() {
    let http = Scripted::default();
    let (store, id) = store();
    let mut b = subscription(&http, &store, id);
    assert!(b.pim_capabilities(PimKind::Contacts).is_none());
    let caps = b.pim_capabilities(PimKind::Calendar).unwrap();
    assert!(!caps.server_scheduling && !caps.blobs && !caps.find_by_uid);
    let cal = [RemoteCollectionId("calendar".into())];
    let obj = RemoteObjectId("x".into());
    assert!(matches!(
        now(b.create_object(PimKind::Calendar, &cal, &Map::new(), false)),
        Err(MailError::Unsupported(_))
    ));
    assert!(matches!(
        now(b.update_object(PimKind::Calendar, &obj, None, &Map::new(), false)),
        Err(MailError::Unsupported(_))
    ));
    assert!(matches!(
        now(b.destroy_object(PimKind::Calendar, &obj, false)),
        Err(MailError::Unsupported(_))
    ));
    assert!(matches!(
        now(b.set_collection_color(PimKind::Calendar, &cal[0], "#000000")),
        Err(MailError::Unsupported(_))
    ));
    // Contacts sync does nothing and sends nothing.
    let report = now(sync_kind(&mut b, &store, id, PimKind::Contacts)).unwrap();
    assert!(!report.supported);
    assert!(http.sent.borrow().is_empty());
}

#[test]
fn a_foreign_state_resets() {
    let http = Scripted::default();
    let (store, id) = store();
    let mut b = subscription(&http, &store, id);
    let outcome = now(b.object_changes(PimKind::Calendar, &SyncToken("12".into()))).unwrap();
    assert_eq!(outcome, ObjectChangesOutcome::Reset);
}
