//! Writes of a CalDAV and CardDAV account through the operation queue
//! (card p5-15, slice 2), with a scripted `HttpClient` and the store in
//! memory: create, update with `If-Match` and its `412` repeat, a create and
//! a move whose answers were lost after the server applied them, moving,
//! deleting, refusals that roll back, colours and new collections. The
//! answers are synthetic, in the shapes the reference server and the RFCs
//! give, on `example.test`.

// Test helpers may panic on unexpected input.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_backend_dav::url::Url;
use nomailer_backend_dav::{DavAccount, DavAddress, Scheduling, Via, object_name};
use nomailer_core::backend::mail::MailError;
use nomailer_core::backend::pim::{PimBackend, PimKind, RemoteCollectionId};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::{CollectionId, ObjectId, PimStore, ops, sync::sync_kind};
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use nomailer_core::shell::{Clock, HttpClient, Random, Store};
use nomailer_store_mem::MemStore;
use serde_json::{Map, Value, json};

const NOW: i64 = 1_793_000_000_000;
const USER: &str = "user@example.test";
const PASSWORD: &str = "synthetic-password";
const CAL_HOME: &str = "https://dav.example.test/dav/cal/user%40example.test/";
const CARD_HOME: &str = "https://dav.example.test/dav/card/user%40example.test/";
const WORK: &str = "/dav/cal/user%40example.test/work/";
const HOME: &str = "/dav/cal/user%40example.test/home/";
const BOOK: &str = "/dav/card/user%40example.test/default/";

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
    fn reply(&self, status: u16, headers: &[(&str, &str)], body: &str) {
        self.responses.borrow_mut().push_back(Ok(HttpResponse {
            status,
            headers: headers
                .iter()
                .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
                .collect(),
            body: body.as_bytes().to_vec(),
        }));
    }

    fn ms(&self, body: &str) {
        self.reply(207, &[("Content-Type", "application/xml")], body);
    }

    /// The connection breaks: the request may or may not have arrived.
    fn lost(&self) {
        self.responses
            .borrow_mut()
            .push_back(Err(HttpError::Network("connection reset".into())));
    }

    fn take(&self) -> Vec<HttpRequest> {
        std::mem::take(&mut *self.sent.borrow_mut())
    }

    fn left(&self) -> usize {
        self.responses.borrow().len()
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

fn header(r: &HttpRequest, name: &str) -> Option<String> {
    r.headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.clone())
}

fn body(r: &HttpRequest) -> String {
    String::from_utf8_lossy(&r.body).into_owned()
}

/// A clock the test moves past the queue's backoff.
struct TestClock(Cell<i64>);

impl Clock for TestClock {
    fn now_unix_millis(&self) -> i64 {
        self.0.get()
    }
    async fn sleep(&self, _: Duration) {}
}

impl TestClock {
    fn later(&self) {
        self.0.set(self.0.get() + 24 * 3600 * 1000);
    }
}

struct Counter(Cell<u8>);

impl Random for Counter {
    fn fill_bytes(&self, buf: &mut [u8]) {
        let n = self.0.get();
        self.0.set(n.wrapping_add(1));
        buf.fill(n);
    }
}

fn address() -> DavAddress {
    DavAddress {
        cal: Some(Url::parse(CAL_HOME).unwrap()),
        card: Some(Url::parse(CARD_HOME).unwrap()),
        address: USER.into(),
        via: Via::WellKnown,
        scheduling: Scheduling::None,
        create_cal: None,
        create_card: None,
    }
}

fn found(href: &str, props: &str) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop>{props}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
    )
}

fn multistatus(responses: &[String], token: Option<&str>) -> String {
    let token = token.map_or(String::new(), |t| {
        format!("<D:sync-token>{t}</D:sync-token>")
    });
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:A="urn:ietf:params:xml:ns:carddav" xmlns:CS="http://calendarserver.org/ns/">{}{token}</D:multistatus>"#,
        responses.concat()
    )
}

const WRITE: &str = "<D:current-user-privilege-set><D:privilege><D:read/></D:privilege><D:privilege><D:write-content/></D:privilege><D:privilege><D:bind/></D:privilege><D:privilege><D:unbind/></D:privilege></D:current-user-privilege-set>";
const READ: &str = "<D:current-user-privilege-set><D:privilege><D:read/></D:privilege></D:current-user-privilege-set>";

/// The calendar home: Work and Home, writable, and a read-only Holidays.
fn calendar_home() -> String {
    let cal = |href: &str, name: &str, rights: &str| {
        found(
            href,
            &format!(
                "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>{name}</D:displayname><D:sync-token>urn:{name}:1</D:sync-token>{rights}"
            ),
        )
    };
    multistatus(
        &[
            found(
                "/dav/cal/user%40example.test/",
                "<D:resourcetype><D:collection/></D:resourcetype>",
            ),
            cal(WORK, "Work", WRITE),
            cal(HOME, "Home", WRITE),
            cal("/dav/cal/user%40example.test/holidays/", "Holidays", READ),
        ],
        None,
    )
}

fn book_home() -> String {
    multistatus(
        &[found(
            BOOK,
            &format!(
                "<D:resourcetype><D:collection/><A:addressbook/></D:resourcetype><D:displayname>Contacts</D:displayname><D:sync-token>urn:book:1</D:sync-token>{WRITE}"
            ),
        )],
        None,
    )
}

fn event(uid: &str, title: &str, extra: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Other client//EN\r\nX-WR-CALNAME:Work\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20261201T090000Z\r\nDTSTART:20261210T090000Z\r\nDTEND:20261210T100000Z\r\nSUMMARY:{title}\r\n{extra}END:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

struct Env {
    store: MemStore,
    account: AccountId,
    clock: TestClock,
}

impl Env {
    /// An account whose calendars and address book were synced, empty.
    fn new() -> Self {
        let store = MemStore::new();
        let account = store
            .create_account(&NewAccount {
                name: "Calendars and contacts".into(),
                session_url: address().session_url(),
                username: USER.into(),
            })
            .unwrap();
        let http = Scripted::default();
        http.ms(&calendar_home());
        for t in ["Work", "Home", "Holidays"] {
            http.ms(&multistatus(&[], Some(&format!("urn:{t}:1"))));
        }
        http.ms(&book_home());
        http.ms(&multistatus(&[], Some("urn:book:1")));
        let mut b = DavAccount::new(&http, address(), USER, PASSWORD, NOW);
        now(sync_kind(&mut b, &store, account, PimKind::Calendar)).unwrap();
        now(sync_kind(&mut b, &store, account, PimKind::Contacts)).unwrap();
        assert_eq!(http.left(), 0);
        Self {
            store,
            account,
            clock: TestClock(Cell::new(NOW)),
        }
    }

    fn collection(&self, kind: PimKind, href: &str) -> CollectionId {
        self.store
            .collections(self.account, kind)
            .unwrap()
            .into_iter()
            .find(|c| c.remote_id.0 == href)
            .unwrap()
            .id
    }

    /// Runs the queue once with a fresh backend, as the shell does.
    fn run(&self, http: &Scripted) -> nomailer_core::queue::RunReport {
        let mut b = DavAccount::new(http, address(), USER, PASSWORD, NOW);
        now(ops::run_due(&mut b, &self.store, &self.clock, self.account)).unwrap()
    }

    fn object(&self, id: ObjectId) -> Option<nomailer_core::pim::StoredObject> {
        self.store.object(id).unwrap()
    }
}

fn body_of(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => panic!("not an object"),
    }
}

#[test]
fn collections_carry_the_users_rights() {
    let env = Env::new();
    let cols = env
        .store
        .collections(env.account, PimKind::Calendar)
        .unwrap();
    let rights: Vec<(String, bool, bool, bool)> = cols
        .iter()
        .map(|c| (c.name.clone(), c.may_write, c.may_delete, c.is_default))
        .collect();
    assert!(rights.contains(&("Work".into(), true, true, true)));
    assert!(rights.contains(&("Home".into(), true, true, false)));
    assert!(rights.contains(&("Holidays".into(), false, false, false)));
    let http = Scripted::default();
    let b = DavAccount::new(&http, address(), USER, PASSWORD, NOW);
    let caps = b.pim_capabilities(PimKind::Calendar).unwrap();
    assert!(caps.find_by_uid && !caps.server_scheduling && !caps.blobs);
}

#[test]
fn an_event_is_created_updated_and_deleted_through_the_queue() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let random = Counter(Cell::new(1));
    let id = ops::create_object(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        body_of(json!({
            "title": "Synthetic planning",
            "start": "2026-12-10T09:00:00",
            "timeZone": "Europe/Berlin",
            "duration": "PT1H",
        })),
    )
    .unwrap();
    let uid = env.object(id).unwrap().uid;
    let href = format!("{WORK}{}", object_name(PimKind::Calendar, &uid));

    // Create: a PUT that must not replace anything.
    let http = Scripted::default();
    http.reply(201, &[("ETag", "\"1\"")], "");
    assert_eq!(env.run(&http).done, 1);
    let sent = http.take();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].method, "PUT");
    assert_eq!(sent[0].url, format!("https://dav.example.test{href}"));
    assert_eq!(header(&sent[0], "If-None-Match").as_deref(), Some("*"));
    assert!(
        header(&sent[0], "Content-Type")
            .unwrap()
            .starts_with("text/calendar")
    );
    assert!(
        header(&sent[0], "Authorization")
            .unwrap()
            .starts_with("Basic ")
    );
    let text = body(&sent[0]);
    assert!(text.contains("SUMMARY:Synthetic planning"));
    assert!(text.contains("TZID:Europe/Berlin"));
    assert!(text.contains("DTSTAMP:"));
    assert_eq!(env.object(id).unwrap().remote_id.unwrap().0, href);

    // Update: another client changed the location between the GET and the
    // PUT; the 412 repeats the read, so its change survives.
    let mut edited = env.object(id).unwrap().effective();
    edited.insert("title".into(), json!("Synthetic review"));
    ops::edit_object(&env.store, &env.clock, id, edited).unwrap();
    let http = Scripted::default();
    http.reply(
        200,
        &[("ETag", "\"1\"")],
        &event(&uid, "Synthetic planning", ""),
    );
    http.reply(412, &[], "");
    http.reply(
        200,
        &[("ETag", "\"2\"")],
        &event(&uid, "Synthetic planning", "LOCATION:Room 7\r\n"),
    );
    http.reply(204, &[("ETag", "\"3\"")], "");
    assert_eq!(env.run(&http).done, 1);
    let sent = http.take();
    let methods: Vec<&str> = sent.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["GET", "PUT", "GET", "PUT"]);
    assert_eq!(header(&sent[1], "If-Match").as_deref(), Some("\"1\""));
    assert_eq!(header(&sent[3], "If-Match").as_deref(), Some("\"2\""));
    let text = body(&sent[3]);
    assert!(text.contains("SUMMARY:Synthetic review"));
    assert!(text.contains(":Room 7\r\n"), "the other client's change");
    assert!(text.contains("PRODID:-//Other client//EN"));
    assert!(text.contains("X-WR-CALNAME:Work"));
    assert!(text.contains("DTSTAMP:20261201T090000Z"));

    // Delete, whose answer is lost after the server applied it: the retry
    // finds nothing and the delete is done.
    ops::delete_object(&env.store, &env.clock, id).unwrap();
    let http = Scripted::default();
    http.lost();
    let r = env.run(&http);
    assert_eq!((r.done, r.deferred), (0, 1));
    env.clock.later();
    http.reply(404, &[], "");
    assert_eq!(env.run(&http).done, 1);
    let sent = http.take();
    assert!(
        sent.iter()
            .all(|r| r.method == "DELETE" && header(r, "If-Match").is_none())
    );
    assert!(env.object(id).is_none());
}

#[test]
fn a_create_whose_answer_was_lost_becomes_an_update() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let random = Counter(Cell::new(9));
    let id = ops::create_object(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        body_of(
            json!({ "title": "Synthetic", "start": "2026-12-11T09:00:00", "duration": "PT1H" }),
        ),
    )
    .unwrap();
    let uid = env.object(id).unwrap().uid;
    let href = format!("{WORK}{}", object_name(PimKind::Calendar, &uid));
    let http = Scripted::default();
    http.lost();
    assert_eq!(env.run(&http).deferred, 1);
    env.clock.later();
    // The retry asks the server for the uid first, finds the object the lost
    // PUT made and writes the whole body over it.
    http.ms(&calendar_home());
    http.ms(&multistatus(
        &[found(&href, "<D:getetag>\"5\"</D:getetag>")],
        None,
    ));
    http.reply(200, &[("ETag", "\"5\"")], &event(&uid, "Synthetic", ""));
    http.reply(204, &[], "");
    assert_eq!(env.run(&http).done, 1);
    let sent = http.take();
    let methods: Vec<&str> = sent.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["PUT", "PROPFIND", "REPORT", "GET", "PUT"]);
    assert!(body(&sent[2]).contains("calendar-query"));
    assert!(body(&sent[2]).contains(&uid));
    assert_eq!(header(&sent[4], "If-Match").as_deref(), Some("\"5\""));
    assert_eq!(env.object(id).unwrap().remote_id.unwrap().0, href);
    assert_eq!(env.store.operations(env.account).unwrap().len(), 0);

    // Without the uid query, a repeated PUT that finds its own object (412)
    // turns into an update as well.
    let mut b = DavAccount::new(&http, address(), USER, PASSWORD, NOW);
    http.reply(412, &[], "");
    http.reply(200, &[("ETag", "\"6\"")], &event(&uid, "Synthetic", ""));
    http.reply(204, &[], "");
    let made = now(b.create_object(
        PimKind::Calendar,
        &[RemoteCollectionId(WORK.into())],
        &env.object(id).unwrap().effective(),
        false,
    ))
    .unwrap();
    assert_eq!(made.0, href);
    let methods: Vec<String> = http.take().into_iter().map(|r| r.method).collect();
    assert_eq!(methods, ["PUT", "GET", "PUT"]);
}

#[test]
fn moving_changes_the_href_also_after_a_lost_answer() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let home = env.collection(PimKind::Calendar, HOME);
    let random = Counter(Cell::new(3));
    let id = ops::create_object(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        body_of(
            json!({ "title": "Synthetic", "start": "2026-12-12T09:00:00", "duration": "PT1H" }),
        ),
    )
    .unwrap();
    let http = Scripted::default();
    http.reply(201, &[], "");
    env.run(&http);
    http.take();
    let uid = env.object(id).unwrap().uid;
    let name = object_name(PimKind::Calendar, &uid);

    ops::set_collections(&env.store, &env.clock, id, &[home]).unwrap();
    // MOVE reaches the server but its answer is lost.
    http.lost();
    assert_eq!(env.run(&http).deferred, 1);
    env.clock.later();
    http.reply(404, &[], "");
    http.reply(200, &[("ETag", "\"1\"")], &event(&uid, "Synthetic", ""));
    assert_eq!(env.run(&http).done, 1);
    let sent = http.take();
    assert_eq!(sent[0].method, "MOVE");
    assert_eq!(
        header(&sent[0], "Destination").as_deref(),
        Some(format!("https://dav.example.test{HOME}{name}").as_str())
    );
    assert_eq!(header(&sent[0], "Overwrite").as_deref(), Some("F"));
    assert_eq!(
        (sent[1].method.as_str(), sent[2].method.as_str()),
        ("MOVE", "GET")
    );
    let o = env.object(id).unwrap();
    assert_eq!(o.remote_id.unwrap().0, format!("{HOME}{name}"));
    assert_eq!(o.collections, vec![home]);

    // A server that refuses MOVE: a copy into Work, then a delete.
    ops::set_collections(&env.store, &env.clock, id, &[work]).unwrap();
    http.reply(403, &[], "");
    http.reply(200, &[("ETag", "\"1\"")], &event(&uid, "Synthetic", ""));
    http.reply(201, &[], "");
    http.reply(204, &[], "");
    assert_eq!(env.run(&http).done, 1);
    let methods: Vec<String> = http.take().into_iter().map(|r| r.method).collect();
    assert_eq!(methods, ["MOVE", "GET", "PUT", "DELETE"]);
    assert_eq!(
        env.object(id).unwrap().remote_id.unwrap().0,
        format!("{WORK}{name}")
    );
}

#[test]
fn refusals_roll_back_and_retries_wait() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let random = Counter(Cell::new(5));
    let id = ops::create_object(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        body_of(
            json!({ "title": "Synthetic", "start": "2026-12-13T09:00:00", "duration": "PT1H" }),
        ),
    )
    .unwrap();
    let http = Scripted::default();
    http.reply(201, &[], "");
    env.run(&http);
    let uid = env.object(id).unwrap().uid;

    // Full: refused with the server's reason, the server's copy wins.
    let mut edited = env.object(id).unwrap().effective();
    edited.insert("title".into(), json!("Too much"));
    ops::edit_object(&env.store, &env.clock, id, edited).unwrap();
    http.reply(200, &[("ETag", "\"1\"")], &event(&uid, "Synthetic", ""));
    http.reply(507, &[], "");
    let r = env.run(&http);
    assert_eq!((r.failed, r.rolled_back), (1, 1));
    assert_eq!(env.object(id).unwrap().effective()["title"], "Synthetic");
    let failed = env.store.operations(env.account).unwrap();
    assert_eq!(
        failed[0].last_error.as_deref(),
        Some("The server has no room for this change.")
    );

    // Changed on every try: the queue retries later instead of failing.
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let id = ops::create_object(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        body_of(
            json!({ "title": "Synthetic", "start": "2026-12-13T09:00:00", "duration": "PT1H" }),
        ),
    )
    .unwrap();
    let http = Scripted::default();
    http.reply(201, &[], "");
    env.run(&http);
    let uid = env.object(id).unwrap().uid;
    let mut edited = env.object(id).unwrap().effective();
    edited.insert("title".into(), json!("Busy"));
    ops::edit_object(&env.store, &env.clock, id, edited).unwrap();
    for _ in 0..3 {
        http.reply(200, &[("ETag", "\"1\"")], &event(&uid, "Synthetic", ""));
        http.reply(412, &[], "");
    }
    assert_eq!(env.run(&http).deferred, 1);
    assert_eq!(env.object(id).unwrap().effective()["title"], "Busy");

    // Deleted elsewhere meanwhile: the server wins.
    env.clock.later();
    http.reply(404, &[], "");
    assert_eq!(env.run(&http).done, 1);
    assert!(env.object(id).is_none());

    // The sign-in fails: the change waits.
    let id = ops::create_object(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        body_of(json!({ "title": "Later", "start": "2026-12-14T09:00:00", "duration": "PT1H" })),
    )
    .unwrap();
    http.reply(401, &[("WWW-Authenticate", "Basic realm=\"x\"")], "");
    assert_eq!(env.run(&http).deferred, 1);
    assert!(env.object(id).is_some());
}

#[test]
fn a_contact_is_written_whole_and_merged_with_the_servers_copy() {
    let env = Env::new();
    let book = env.collection(PimKind::Contacts, BOOK);
    let random = Counter(Cell::new(7));
    let id = ops::create_object(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Contacts,
        &[book],
        body_of(json!({
            "@type": "Card", "version": "1.0", "kind": "individual",
            "name": { "full": "Ana Synthetic" },
            "emails": { "e1": { "address": "ana@example.test" } },
        })),
    )
    .unwrap();
    let http = Scripted::default();
    http.reply(201, &[], "");
    assert_eq!(env.run(&http).done, 1);
    let sent = http.take();
    assert!(
        header(&sent[0], "Content-Type")
            .unwrap()
            .starts_with("text/vcard")
    );
    let text = body(&sent[0]);
    assert!(text.contains("FN:Ana Synthetic") && text.contains("VERSION:4.0"));
    assert!(sent[0].url.ends_with(".vcf"));

    let uid = env.object(id).unwrap().uid;
    let mut edited = env.object(id).unwrap().effective();
    edited.insert("name".into(), json!({ "full": "Ana Renamed" }));
    ops::edit_object(&env.store, &env.clock, id, edited).unwrap();
    http.reply(
        200,
        &[("ETag", "\"a\"")],
        &format!("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:{uid}\r\nFN:Ana Synthetic\r\nX-OTHER-CLIENT:kept\r\nNOTE:From the server\r\nEND:VCARD\r\n"),
    );
    http.reply(204, &[], "");
    assert_eq!(env.run(&http).done, 1);
    let text = body(&http.take()[1]);
    assert!(text.contains("FN:Ana Renamed"));
    assert!(text.contains("X-OTHER-CLIENT:kept"));
    assert!(text.contains("NOTE:From the server"));
}

#[test]
fn colours_and_new_collections() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    ops::set_collection_color(&env.store, &env.clock, work, "#7c3aed").unwrap();
    let http = Scripted::default();
    http.ms(&multistatus(
        &[found(
            WORK,
            r#"<x:calendar-color xmlns:x="http://apple.com/ns/ical/"/>"#,
        )],
        None,
    ));
    assert_eq!(env.run(&http).done, 1);
    let sent = http.take();
    assert_eq!(sent[0].method, "PROPPATCH");
    assert!(body(&sent[0]).contains("#7C3AEDFF"));
    let c = env.store.collection(work).unwrap().unwrap();
    assert_eq!(c.effective_color(), Some("#7c3aed"));

    let mut b = DavAccount::new(&http, address(), USER, PASSWORD, NOW);
    http.reply(201, &[], "");
    let made = now(b.create_collection(PimKind::Calendar, "Imported 2026")).unwrap();
    assert!(
        made.0
            .starts_with("/dav/cal/user%40example.test/imported-2026-")
    );
    let sent = http.take();
    assert_eq!(sent[0].method, "MKCALENDAR");
    assert!(body(&sent[0]).contains("<d:displayname>Imported 2026</d:displayname>"));
    http.reply(201, &[], "");
    now(b.create_collection(PimKind::Contacts, "Imported")).unwrap();
    let sent = http.take();
    assert_eq!(sent[0].method, "MKCOL");
    assert!(body(&sent[0]).contains("<a:addressbook/>"));
    http.reply(403, &[], "");
    assert_eq!(
        now(b.create_collection(PimKind::Contacts, "No")),
        Err(MailError::Rejected("forbidden".into()))
    );
    http.reply(501, &[], "");
    assert!(matches!(
        now(b.create_collection(PimKind::Contacts, "No")),
        Err(MailError::Network(_))
    ));
}

/// A calendar and an address book the user creates (card ux-80): the
/// resource name carries the queued create's key, so a create repeated
/// after a lost answer finds the collection it made.
#[test]
fn a_keyed_create_is_made_once() {
    let http = Scripted::default();
    let mut b = DavAccount::new(&http, address(), USER, PASSWORD, NOW);
    http.reply(201, &[], "");
    let made = now(b.create_collection_keyed(PimKind::Calendar, "My Calendar", "a1b2")).unwrap();
    assert_eq!(made.0, "/dav/cal/user%40example.test/my-calendar-a1b2/");
    let sent = http.take();
    assert_eq!(sent[0].method, "MKCALENDAR");
    assert!(body(&sent[0]).contains("<d:displayname>My Calendar</d:displayname>"));
    assert!(body(&sent[0]).contains(r#"<c:comp name="VEVENT"/>"#));

    // The first attempt reached the server but its answer was lost: the
    // repeat finds the calendar there and returns it.
    http.lost();
    assert!(matches!(
        now(b.create_collection_keyed(PimKind::Calendar, "My Calendar", "a1b2")),
        Err(MailError::Network(_))
    ));
    http.reply(405, &[], "");
    http.ms(&multistatus(
        &[found(
            "/dav/cal/user%40example.test/my-calendar-a1b2/",
            "<D:resourcetype><D:collection/><C:calendar/></D:resourcetype>",
        )],
        None,
    ));
    let again = now(b.create_collection_keyed(PimKind::Calendar, "My Calendar", "a1b2")).unwrap();
    assert_eq!(again, made);
    let sent = http.take();
    assert_eq!(
        sent.iter().map(|r| r.method.as_str()).collect::<Vec<_>>(),
        ["MKCALENDAR", "MKCALENDAR", "PROPFIND"]
    );

    // An address book: extended MKCOL (RFC 5689).
    http.reply(201, &[], "");
    let book = now(b.create_collection_keyed(PimKind::Contacts, "Contacts", "c3")).unwrap();
    assert_eq!(book.0, "/dav/card/user%40example.test/contacts-c3/");
    let sent = http.take();
    assert_eq!(sent[0].method, "MKCOL");
    assert!(body(&sent[0]).contains("<d:mkcol "));
    assert!(body(&sent[0]).contains("<a:addressbook/>"));

    // A server that does not create collections: 405 and nothing there.
    http.reply(405, &[], "");
    http.reply(404, &[], "");
    assert!(matches!(
        now(b.create_collection_keyed(PimKind::Contacts, "Contacts", "c4")),
        Err(MailError::Unsupported(_))
    ));
    // A refusal for the user's rights or the quota.
    http.reply(403, &[], "");
    assert_eq!(
        now(b.create_collection_keyed(PimKind::Calendar, "Calendar", "d5")),
        Err(MailError::Rejected("forbidden".into()))
    );
    http.reply(507, &[], "");
    assert_eq!(
        now(b.create_collection_keyed(PimKind::Calendar, "Calendar", "d6")),
        Err(MailError::Rejected("overQuota".into()))
    );
    assert_eq!(http.left(), 0);
    http.take();

    // An account without an address-book home cannot create one.
    let only_cal = DavAddress {
        card: None,
        ..address()
    };
    let mut b = DavAccount::new(&http, only_cal, USER, PASSWORD, NOW);
    assert!(matches!(
        now(b.create_collection_keyed(PimKind::Contacts, "Contacts", "e7")),
        Err(MailError::Unsupported(_))
    ));
    assert!(http.take().is_empty());
}

/// Whether the server creates collections is asked with `OPTIONS` when a
/// listing finds none and it is not known yet; a listing with collections
/// asks nothing, and a failed `OPTIONS` leaves it unknown (card ux-80).
#[test]
fn creating_is_learned_from_an_empty_listing() {
    let empty = |home: &str| {
        multistatus(
            &[found(
                home,
                "<D:resourcetype><D:collection/></D:resourcetype>",
            )],
            None,
        )
    };
    let http = Scripted::default();
    let mut b = DavAccount::new(&http, address(), USER, PASSWORD, NOW);
    http.ms(&calendar_home());
    assert_eq!(now(b.list_collections(PimKind::Calendar)).unwrap().len(), 3);
    assert_eq!(b.address().create_cal, None);
    assert_eq!(http.take().len(), 1);

    http.ms(&empty("/dav/cal/user%40example.test/"));
    http.reply(
        200,
        &[
            ("DAV", "1, 2, 3, calendar-access"),
            ("Allow", "OPTIONS, PROPFIND, MKCALENDAR, MKCOL"),
        ],
        "",
    );
    assert!(
        now(b.list_collections(PimKind::Calendar))
            .unwrap()
            .is_empty()
    );
    assert_eq!(b.address().create_cal, Some(true));
    let sent = http.take();
    assert_eq!(sent[1].method, "OPTIONS");
    assert_eq!(sent[1].url, CAL_HOME);
    // Known now: the next empty listing asks nothing.
    http.ms(&empty("/dav/cal/user%40example.test/"));
    now(b.list_collections(PimKind::Calendar)).unwrap();
    assert_eq!(http.take().len(), 1);

    // Contacts: a failed OPTIONS leaves it unknown, a server without
    // `extended-mkcol` cannot create address books.
    http.ms(&empty("/dav/card/user%40example.test/"));
    http.lost();
    assert!(
        now(b.list_collections(PimKind::Contacts))
            .unwrap()
            .is_empty()
    );
    assert_eq!(b.address().create_card, None);
    http.ms(&empty("/dav/card/user%40example.test/"));
    http.reply(200, &[("DAV", "1, 2, 3, addressbook")], "");
    now(b.list_collections(PimKind::Contacts)).unwrap();
    assert_eq!(b.address().create_card, Some(false));
    assert_eq!(http.left(), 0);
}

fn scheduling_address() -> DavAddress {
    DavAddress {
        scheduling: Scheduling::Server(
            Url::parse("https://dav.example.test/dav/itip/user%40example.test/outbox/").unwrap(),
        ),
        ..address()
    }
}

fn meeting() -> Map<String, Value> {
    body_of(json!({
        "title": "Synthetic meeting",
        "start": "2026-12-12T09:00:00",
        "timeZone": "Europe/Berlin",
        "duration": "PT1H",
        "organizerCalendarAddress": "mailto:user@example.test",
        "participants": {
            "o": {"@type": "Participant", "sendTo": {"imip": "mailto:user@example.test"}, "roles": {"owner": true, "attendee": true}, "participationStatus": "accepted"},
            "a": {"@type": "Participant", "sendTo": {"imip": "mailto:ann@example.test"}, "roles": {"attendee": true}, "participationStatus": "needs-action"}
        }
    }))
}

fn people(text: &str) -> Vec<String> {
    text.replace("\r\n ", "")
        .split("\r\n")
        .filter(|l| l.starts_with("ATTENDEE") || l.starts_with("ORGANIZER"))
        .map(str::to_owned)
        .collect()
}

#[test]
fn a_server_that_schedules_sends_only_what_the_user_sends() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let http = Scripted::default();
    let run = |http: &Scripted| {
        let mut b = DavAccount::new(http, scheduling_address(), USER, PASSWORD, NOW);
        let caps = b.pim_capabilities(PimKind::Calendar).unwrap();
        assert!(caps.server_scheduling && !caps.imip_scheduling);
        now(ops::run_due(&mut b, &env.store, &env.clock, env.account)).unwrap()
    };
    // Send: no SCHEDULE-AGENT anywhere, so the server invites.
    let id = ops::create_object_notify(
        &env.store,
        &Counter(Cell::new(3)),
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        meeting(),
        true,
    )
    .unwrap();
    http.reply(201, &[("ETag", "\"1\"")], "");
    assert_eq!(run(&http).done, 1);
    let sent = http.take();
    let lines = people(&body(&sent[0]));
    assert_eq!(lines.len(), 3, "{lines:?}");
    assert!(
        lines.iter().all(|l| !l.contains("SCHEDULE-AGENT")),
        "{lines:?}"
    );
    let stored = body(&sent[0]);

    // Save without sending: every line is the client's.
    let mut edited = env.object(id).unwrap().effective();
    edited.insert("title".into(), json!("Synthetic meeting moved"));
    ops::edit_object(&env.store, &env.clock, id, edited).unwrap();
    http.reply(200, &[("ETag", "\"1\"")], &stored);
    http.reply(204, &[("ETag", "\"2\"")], "");
    assert_eq!(run(&http).done, 1);
    let sent = http.take();
    let client = body(&sent[1]);
    assert!(
        people(&client)
            .iter()
            .all(|l| l.matches("SCHEDULE-AGENT=CLIENT").count() == 1)
    );

    // Cancel the meeting: the copy that marks the attendees as the
    // client's is opened to the server first, then deleted.
    ops::delete_object_notify(&env.store, &env.clock, id, true).unwrap();
    http.reply(200, &[("ETag", "\"2\"")], &client);
    http.reply(204, &[("ETag", "\"3\"")], "");
    http.reply(204, &[], "");
    assert_eq!(run(&http).done, 1);
    let sent = http.take();
    let methods: Vec<&str> = sent.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["GET", "PUT", "DELETE"]);
    assert_eq!(header(&sent[1], "If-Match").as_deref(), Some("\"2\""));
    assert!(
        people(&body(&sent[1]))
            .iter()
            .all(|l| !l.contains("SCHEDULE-AGENT"))
    );
    assert!(body(&sent[1]).contains("SUMMARY:Synthetic meeting moved"));
    assert!(env.object(id).is_none());
}

#[test]
fn a_deletion_without_sending_or_without_server_scheduling_is_a_plain_delete() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    for (address, notify) in [(scheduling_address(), false), (address(), true)] {
        let id = ops::create_object(
            &env.store,
            &Counter(Cell::new(5)),
            &env.clock,
            env.account,
            PimKind::Calendar,
            &[work],
            meeting(),
        )
        .unwrap();
        let http = Scripted::default();
        http.reply(201, &[("ETag", "\"1\"")], "");
        let mut b = DavAccount::new(&http, address.clone(), USER, PASSWORD, NOW);
        assert_eq!(
            now(ops::run_due(&mut b, &env.store, &env.clock, env.account))
                .unwrap()
                .done,
            1
        );
        http.take();
        ops::delete_object_notify(&env.store, &env.clock, id, notify).unwrap();
        http.reply(204, &[], "");
        let mut b = DavAccount::new(&http, address, USER, PASSWORD, NOW);
        assert_eq!(
            now(ops::run_due(&mut b, &env.store, &env.clock, env.account))
                .unwrap()
                .done,
            1
        );
        let methods: Vec<String> = http.take().into_iter().map(|r| r.method).collect();
        assert_eq!(methods, ["DELETE"]);
    }
}

#[test]
fn an_update_sent_after_a_quiet_save_unmarks_the_attendees_first() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let http = Scripted::default();
    let run = |http: &Scripted| {
        let mut b = DavAccount::new(http, scheduling_address(), USER, PASSWORD, NOW);
        now(ops::run_due(&mut b, &env.store, &env.clock, env.account)).unwrap()
    };
    let id = ops::create_object(
        &env.store,
        &Counter(Cell::new(7)),
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        meeting(),
    )
    .unwrap();
    http.reply(201, &[("ETag", "\"1\"")], "");
    assert_eq!(run(&http).done, 1);
    let quiet = body(&http.take()[0]);
    assert!(
        people(&quiet)
            .iter()
            .all(|l| l.contains("SCHEDULE-AGENT=CLIENT"))
    );

    // Send: the copy is written once without the marks, then changed.
    let mut edited = env.object(id).unwrap().effective();
    edited.insert("title".into(), json!("Synthetic meeting moved"));
    ops::edit_object_notify(&env.store, &env.clock, id, edited, true).unwrap();
    let open = quiet.replace(";SCHEDULE-AGENT=CLIENT", "");
    http.reply(200, &[("ETag", "\"1\"")], &quiet);
    http.reply(204, &[("ETag", "\"2\"")], "");
    http.reply(200, &[("ETag", "\"2\"")], &open);
    http.reply(204, &[("ETag", "\"3\"")], "");
    assert_eq!(run(&http).done, 1);
    let sent = http.take();
    let methods: Vec<&str> = sent.iter().map(|r| r.method.as_str()).collect();
    assert_eq!(methods, ["GET", "PUT", "GET", "PUT"]);
    assert_eq!(header(&sent[1], "If-Match").as_deref(), Some("\"1\""));
    assert!(body(&sent[1]).contains("SUMMARY:Synthetic meeting\r\n"));
    assert!(
        people(&body(&sent[1]))
            .iter()
            .all(|l| !l.contains("SCHEDULE-AGENT"))
    );
    assert_eq!(header(&sent[3], "If-Match").as_deref(), Some("\"2\""));
    assert!(body(&sent[3]).contains("SUMMARY:Synthetic meeting moved"));
    assert!(
        people(&body(&sent[3]))
            .iter()
            .all(|l| !l.contains("SCHEDULE-AGENT"))
    );
}

#[test]
fn an_attendees_copy_keeps_the_servers_scheduling_parameters() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let http = Scripted::default();
    // Someone else's meeting, as the server placed it in the user's
    // calendar.
    let mut theirs = meeting();
    theirs.insert(
        "organizerCalendarAddress".into(),
        json!("mailto:ann@example.test"),
    );
    theirs.insert(
        "participants".into(),
        json!({
            "o": {"@type": "Participant", "sendTo": {"imip": "mailto:ann@example.test"}, "roles": {"owner": true, "attendee": true}, "participationStatus": "accepted"},
            "u": {"@type": "Participant", "sendTo": {"imip": "mailto:user@example.test"}, "roles": {"attendee": true}, "participationStatus": "needs-action"}
        }),
    );
    let id = ops::create_object(
        &env.store,
        &Counter(Cell::new(9)),
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        theirs,
    )
    .unwrap();
    http.reply(201, &[("ETag", "\"1\"")], "");
    let mut b = DavAccount::new(&http, scheduling_address(), USER, PASSWORD, NOW);
    let caps = b.pim_capabilities(PimKind::Calendar).unwrap();
    assert!(caps.server_replies);
    assert_eq!(
        now(ops::run_due(&mut b, &env.store, &env.clock, env.account))
            .unwrap()
            .done,
        1
    );
    let copy = body(&http.take()[0]);
    assert!(
        people(&copy).iter().all(|l| !l.contains("SCHEDULE-AGENT")),
        "{copy}"
    );

    // The user accepts without sending: no SCHEDULE-AGENT is added, which
    // the server would refuse; the server sends the reply.
    let series = env.object(id).unwrap().effective();
    let key = nomailer_core::pim::edit::my_participant(&series, &[USER.to_owned()]).unwrap();
    let accepted = nomailer_core::pim::edit::with_participation(
        &series,
        &key,
        &nomailer_core::pim::event::ParticipationStatus::Accepted,
    )
    .unwrap();
    ops::edit_object(&env.store, &env.clock, id, accepted).unwrap();
    let held = copy.replace("ORGANIZER", "ORGANIZER;SCHEDULE-STATUS=1.2");
    http.reply(200, &[("ETag", "\"1\"")], &held);
    http.reply(204, &[("ETag", "\"2\"")], "");
    let mut b = DavAccount::new(&http, scheduling_address(), USER, PASSWORD, NOW);
    assert_eq!(
        now(ops::run_due(&mut b, &env.store, &env.clock, env.account))
            .unwrap()
            .done,
        1
    );
    let sent = http.take();
    let lines = people(&body(&sent[1]));
    assert!(
        lines.iter().all(|l| !l.contains("SCHEDULE-AGENT")),
        "{lines:?}"
    );
    assert!(
        lines
            .iter()
            .any(|l| l.contains("PARTSTAT=ACCEPTED") && l.contains("user@example.test")),
        "{lines:?}"
    );

    // Without server scheduling the copy is the same: never marked.
    let caps = DavAccount::new(&http, address(), USER, PASSWORD, NOW)
        .pim_capabilities(PimKind::Calendar)
        .unwrap();
    assert!(!caps.server_replies);
}

#[test]
fn a_meeting_organized_from_another_of_the_users_addresses_is_still_marked() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let http = Scripted::default();
    // Organized from an alias of the paired mail account: the account's own
    // address is not among the people, so a save without sending marks it.
    let mut alias = meeting();
    alias.insert(
        "organizerCalendarAddress".into(),
        json!("mailto:alias@example.test"),
    );
    alias.insert(
        "participants".into(),
        json!({
            "o": {"@type": "Participant", "sendTo": {"imip": "mailto:alias@example.test"}, "roles": {"owner": true, "attendee": true}, "participationStatus": "accepted"},
            "a": {"@type": "Participant", "sendTo": {"imip": "mailto:ann@example.test"}, "roles": {"attendee": true}, "participationStatus": "needs-action"}
        }),
    );
    ops::create_object(
        &env.store,
        &Counter(Cell::new(11)),
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        alias,
    )
    .unwrap();
    http.reply(201, &[("ETag", "\"1\"")], "");
    let mut b = DavAccount::new(&http, scheduling_address(), USER, PASSWORD, NOW);
    assert_eq!(
        now(ops::run_due(&mut b, &env.store, &env.clock, env.account))
            .unwrap()
            .done,
        1
    );
    let lines = people(&body(&http.take()[0]));
    assert!(!lines.is_empty());
    assert!(
        lines.iter().all(|l| l.contains("SCHEDULE-AGENT=CLIENT")),
        "{lines:?}"
    );
}

#[test]
fn an_update_sent_as_mail_keeps_its_raised_sequence() {
    let env = Env::new();
    let work = env.collection(PimKind::Calendar, WORK);
    let http = Scripted::default();
    let run = |http: &Scripted| {
        let mut b = DavAccount::new(http, address(), USER, PASSWORD, NOW);
        now(ops::run_due(&mut b, &env.store, &env.clock, env.account)).unwrap()
    };
    let id = ops::create_object(
        &env.store,
        &Counter(Cell::new(13)),
        &env.clock,
        env.account,
        PimKind::Calendar,
        &[work],
        meeting(),
    )
    .unwrap();
    http.reply(201, &[("ETag", "\"1\"")], "");
    assert_eq!(run(&http).done, 1);
    let mut copy = body(&http.take()[0]);
    for (n, etag) in [(1, "\"2\""), (2, "\"3\"")] {
        let before = env.object(id).unwrap().effective();
        let mut edited = before.clone();
        edited.insert("title".into(), json!(format!("Synthetic meeting {n}")));
        let edited = nomailer_core::pim::itip::next_sequence(Some(&before), &edited);
        ops::edit_object(&env.store, &env.clock, id, edited).unwrap();
        assert_eq!(env.object(id).unwrap().effective()["sequence"], json!(n));
        http.reply(200, &[("ETag", "\"1\"")], &copy);
        http.reply(204, &[("ETag", etag)], "");
        assert_eq!(run(&http).done, 1);
        copy = body(&http.take()[1]);
        assert!(copy.contains(&format!("SEQUENCE:{n}\r\n")), "{copy}");
    }
}

/// Creating a calendar and an address book through the queue (card ux-80):
/// shown at once, created on the server, waiting while offline, and
/// removed with a refusal kept for Try again.
#[test]
fn collections_the_user_creates_go_through_the_queue() {
    let env = Env::new();
    let random = Counter(Cell::new(0xab));
    let id = ops::create_collection(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Calendar,
        "  Family  ",
        Some("#7C3AED"),
    )
    .unwrap();
    let c = env.store.collection(id).unwrap().unwrap();
    assert!(c.is_new());
    assert_eq!(
        (c.name.as_str(), c.effective_color()),
        ("Family", Some("#7c3aed"))
    );
    assert_eq!(
        ops::create_collection(
            &env.store,
            &random,
            &env.clock,
            env.account,
            PimKind::Calendar,
            " ",
            None
        ),
        Err(ops::PimError::Invalid("enter a name"))
    );

    // Offline: the create waits, the placeholder stays.
    let http = Scripted::default();
    http.lost();
    let r = env.run(&http);
    assert_eq!((r.done, r.deferred), (0, 1));
    assert!(env.store.collection(id).unwrap().unwrap().is_new());
    let op = env.store.operations(env.account).unwrap().remove(0);
    assert!(op.last_error.is_some() && op.attempts == 1);

    // Back online: MKCALENDAR, then the colour.
    env.clock.later();
    let http = Scripted::default();
    http.reply(201, &[], "");
    http.reply(200, &[], "");
    let r = env.run(&http);
    assert_eq!(r.done, 1);
    let sent = http.take();
    assert_eq!(sent[0].method, "MKCALENDAR");
    assert_eq!(
        sent[0].url,
        "https://dav.example.test/dav/cal/user%40example.test/family-abababababab/"
    );
    assert_eq!(sent[1].method, "PROPPATCH");
    assert!(body(&sent[1]).contains("#7C3AEDFF"));
    let c = env.store.collection(id).unwrap().unwrap();
    assert!(!c.is_new());
    assert_eq!(
        c.remote_id.0,
        "/dav/cal/user%40example.test/family-abababababab/"
    );
    assert_eq!(
        (c.color.as_deref(), c.pending_color.as_deref()),
        (Some("#7c3aed"), None)
    );
    assert!(env.store.operations(env.account).unwrap().is_empty());

    // Refused: the placeholder goes, the refusal stays for Try again.
    let book = ops::create_collection(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Contacts,
        "Contacts",
        Some("#7c3aed"),
    )
    .unwrap();
    assert_eq!(
        env.store.collection(book).unwrap().unwrap().pending_color,
        None
    );
    let http = Scripted::default();
    http.reply(403, &[], "");
    let r = env.run(&http);
    assert_eq!((r.failed, r.rolled_back), (1, 1));
    assert_eq!(http.take()[0].method, "MKCOL");
    assert!(env.store.collection(book).unwrap().is_none());
    let refused = ops::refused_creates(&env.store, env.account).unwrap();
    assert_eq!(refused.len(), 1);
    assert_eq!(refused[0].name, "Contacts");
    assert_eq!(refused[0].reason, "the server does not allow it");

    // Try again: a new placeholder and create; the refusal is gone.
    let again = ops::retry_create(
        &env.store,
        &random,
        &env.clock,
        env.account,
        refused[0].operation,
    )
    .unwrap();
    assert!(env.store.collection(again).unwrap().unwrap().is_new());
    assert!(
        ops::refused_creates(&env.store, env.account)
            .unwrap()
            .is_empty()
    );
    let http = Scripted::default();
    http.reply(201, &[], "");
    assert_eq!(env.run(&http).done, 1);
    assert!(!env.store.collection(again).unwrap().unwrap().is_new());
    assert_eq!(
        ops::retry_create(
            &env.store,
            &random,
            &env.clock,
            env.account,
            refused[0].operation
        ),
        Err(ops::PimError::NotFound)
    );

    // A server that does not create collections.
    let other = ops::create_collection(
        &env.store,
        &random,
        &env.clock,
        env.account,
        PimKind::Calendar,
        "Other",
        None,
    )
    .unwrap();
    let http = Scripted::default();
    http.reply(405, &[], "");
    http.reply(404, &[], "");
    assert_eq!(env.run(&http).failed, 1);
    assert!(env.store.collection(other).unwrap().is_none());
    assert_eq!(
        ops::refused_creates(&env.store, env.account).unwrap()[0].reason,
        "the server does not create them"
    );
}
