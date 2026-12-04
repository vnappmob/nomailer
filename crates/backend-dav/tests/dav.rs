//! CalDAV and CardDAV accounts through a scripted `HttpClient` and DNS and
//! the store in memory (card p5-15, slice 1). The answers are synthetic, in
//! the shapes the reference server and the RFCs give.

// Test helpers may panic on unexpected input.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::RefCell;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nomailer_backend_dav::discover::Context as DavContext;
use nomailer_backend_dav::request::code;
use nomailer_backend_dav::state::{RESET_AFTER_MS, State};
use nomailer_backend_dav::url::Url;
use nomailer_backend_dav::{
    DavAccount, DavAddress, Found, Looked, Scheduling, Via, describe, find, manual, sign_in,
};
use nomailer_core::backend::mail::MailError;
use nomailer_core::backend::pim::{PimBackend, PimKind};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::PimStore;
use nomailer_core::pim::sync::{PimSyncReport, sync_kind};
use nomailer_core::shell::dns::{Dns, DnsError, SrvRecord};
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use nomailer_core::shell::{HttpClient, Store};
use nomailer_core::sync::SyncError;
use nomailer_store_mem::MemStore;

const NOW: i64 = 1_793_000_000_000;
const USER: &str = "user@example.test";
const PASSWORD: &str = "synthetic-password";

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

    fn fail(&self) {
        self.responses
            .borrow_mut()
            .push_back(Err(HttpError::Network("unreachable".into())));
    }

    fn sent(&self) -> Vec<HttpRequest> {
        self.sent.borrow().clone()
    }

    fn header(&self, index: usize, name: &str) -> Option<String> {
        self.sent.borrow()[index]
            .headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.clone())
    }

    fn left(&self) -> usize {
        self.responses.borrow().len()
    }
}

impl HttpClient for &Scripted {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        (**self).send(request).await
    }
}

impl HttpClient for Scripted {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.sent.borrow_mut().push(request);
        self.responses
            .borrow_mut()
            .pop_front()
            .unwrap_or(Err(HttpError::Network("no scripted response".into())))
    }
}

#[derive(Default)]
struct FakeDns(HashMap<String, Vec<SrvRecord>>);

impl Dns for FakeDns {
    async fn srv(&self, name: &str) -> Result<Vec<SrvRecord>, DnsError> {
        self.0.get(name).cloned().ok_or(DnsError::NotFound)
    }
}

/// A multistatus of `responses`, with an optional `sync-token`.
fn multistatus(responses: &[String], token: Option<&str>) -> String {
    let token = token.map_or(String::new(), |t| {
        format!("<D:sync-token>{t}</D:sync-token>")
    });
    format!(
        r#"<?xml version="1.0" encoding="utf-8"?><D:multistatus xmlns:D="DAV:" xmlns:C="urn:ietf:params:xml:ns:caldav" xmlns:A="urn:ietf:params:xml:ns:carddav" xmlns:CS="http://calendarserver.org/ns/">{}{token}</D:multistatus>"#,
        responses.concat()
    )
}

fn found(href: &str, props: &str) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:propstat><D:prop>{props}</D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat></D:response>"
    )
}

fn status(href: &str, code: u16) -> String {
    format!(
        "<D:response><D:href>{href}</D:href><D:status>HTTP/1.1 {code} X</D:status></D:response>"
    )
}

fn etag(href: &str, etag: &str) -> String {
    found(href, &format!("<D:getetag>\"{etag}\"</D:getetag>"))
}

fn event(uid: &str, title: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//Synthetic//EN\r\nBEGIN:VEVENT\r\nUID:{uid}\r\nDTSTAMP:20261201T090000Z\r\nDTSTART:20261210T090000Z\r\nDTEND:20261210T100000Z\r\nSUMMARY:{title}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n"
    )
}

fn task(uid: &str) -> String {
    format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//Synthetic//EN\r\nBEGIN:VTODO\r\nUID:{uid}\r\nDTSTAMP:20261201T090000Z\r\nSUMMARY:Task\r\nEND:VTODO\r\nEND:VCALENDAR\r\n"
    )
}

fn card(uid: &str, name: &str) -> String {
    format!(
        "BEGIN:VCARD\r\nVERSION:4.0\r\nUID:{uid}\r\nFN:{name}\r\nEMAIL:{uid}@example.test\r\nEND:VCARD\r\n"
    )
}

fn data(href: &str, calendar: bool, text: &str) -> String {
    let tag = if calendar {
        "C:calendar-data"
    } else {
        "A:address-data"
    };
    let text = text.replace('&', "&amp;").replace('<', "&lt;");
    found(
        href,
        &format!("<D:getetag>\"x\"</D:getetag><{tag}>{text}</{tag}>"),
    )
}

const CAL_HOME: &str = "https://dav.example.test/dav/cal/user%40example.test/";
const CARD_HOME: &str = "https://dav.example.test/dav/card/user%40example.test/";
const CAL: &str = "/dav/cal/user%40example.test/default/";
const BOOK: &str = "/dav/card/user%40example.test/default/";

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

fn store() -> (MemStore, AccountId) {
    let store = MemStore::new();
    let id = store
        .create_account(&NewAccount {
            name: "Calendars and contacts".into(),
            session_url: address().session_url(),
            username: USER.into(),
        })
        .unwrap();
    (store, id)
}

fn sync(
    http: &Scripted,
    store: &MemStore,
    id: AccountId,
    kind: PimKind,
    at: i64,
) -> Result<PimSyncReport, SyncError> {
    let mut backend = DavAccount::new(http, address(), USER, PASSWORD, at);
    now(sync_kind(&mut backend, store, id, kind))
}

fn names(store: &MemStore, id: AccountId, kind: PimKind) -> Vec<String> {
    let ids = store.remote_object_ids(id, kind).unwrap();
    let field = |o: &serde_json::Map<String, serde_json::Value>| match kind {
        PimKind::Calendar => o["title"].as_str().unwrap().to_owned(),
        PimKind::Contacts => o["name"]["full"].as_str().unwrap().to_owned(),
    };
    let mut out: Vec<String> = store
        .objects_for_sync(id, kind, &ids, &[])
        .unwrap()
        .iter()
        .map(|o| field(&o.effective()))
        .collect();
    out.sort();
    out
}

/// The calendar home's listing: the home, a calendar of events, a task
/// list (skipped) and the scheduling inbox (skipped).
fn calendar_home(token: &str) -> String {
    multistatus(
        &[
            found(
                "/dav/cal/user%40example.test/",
                "<D:resourcetype><D:collection/></D:resourcetype>",
            ),
            found(
                CAL,
                &format!(
                    r#"<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Work</D:displayname><D:sync-token>{token}</D:sync-token><CS:getctag>"203"</CS:getctag><C:supported-calendar-component-set><C:comp name="VEVENT"/><C:comp name="VTODO"/></C:supported-calendar-component-set><x:calendar-color xmlns:x="http://apple.com/ns/ical/">#1BADF8FF</x:calendar-color>"#
                ),
            ),
            found(
                "/dav/cal/user%40example.test/tasks/",
                r#"<D:resourcetype><D:collection/><C:calendar/></D:resourcetype><D:displayname>Tasks</D:displayname><C:supported-calendar-component-set><C:comp name="VTODO"/></C:supported-calendar-component-set>"#,
            ),
            found(
                "/dav/cal/user%40example.test/inbox/",
                "<D:resourcetype><D:collection/><C:schedule-inbox/></D:resourcetype>",
            ),
        ],
        None,
    )
}

#[test]
fn discovery_sends_no_credentials_and_finds_both_groups() {
    let http = Scripted::default();
    let mut dns = FakeDns::default();
    dns.0.insert(
        "_caldavs._tcp.example.test".into(),
        vec![SrvRecord {
            priority: 0,
            weight: 1,
            port: 443,
            target: "dav.example.test".into(),
        }],
    );
    // CalDAV through SRV: `.well-known` redirects into the server.
    http.reply(307, &[("Location", "/dav/cal")], "");
    http.reply(
        401,
        &[
            ("WWW-Authenticate", "Bearer realm=\"x\""),
            ("WWW-Authenticate", "Basic realm=\"x\""),
        ],
        "",
    );
    // CardDAV: no SRV; the domain's `.well-known` is not DAV, the mail
    // host's is.
    http.reply(404, &[], "");
    http.reply(207, &[], &multistatus(&[], None));
    let f = now(find(
        &http,
        &dns,
        " User@Example.Test ",
        Some("mail.example.test"),
    ))
    .unwrap();
    let cal = f.cal.clone().unwrap();
    assert_eq!(cal.url.as_string(), "https://dav.example.test/dav/cal");
    assert_eq!(cal.via, Via::Srv);
    let card = f.card.clone().unwrap();
    assert_eq!(card.url.host(), "mail.example.test");
    assert_eq!(card.via, Via::MailHost);
    assert!(!f.is_google());
    assert!(f.looked.contains(&Looked::Dns("example.test".into())));
    assert!(f.looked.contains(&Looked::Url(
        "https://example.test/.well-known/carddav".into()
    )));
    for (i, r) in http.sent().iter().enumerate() {
        assert_eq!(r.method, "PROPFIND");
        assert_eq!(http.header(i, "Authorization"), None);
    }
    assert_eq!(http.left(), 0);
}

#[test]
fn discovery_refuses_a_redirect_to_http_and_reports_network_failures() {
    let http = Scripted::default();
    let dns = FakeDns::default();
    http.reply(301, &[("Location", "http://example.test/dav/")], "");
    http.reply(404, &[], "");
    let f = now(find(&http, &dns, USER, None)).unwrap();
    assert!(f.is_empty());
    assert_eq!(
        http.sent()[1].url,
        "https://example.test/.well-known/carddav"
    );

    let http = Scripted::default();
    http.fail();
    http.fail();
    assert!(matches!(
        now(find(&http, &dns, USER, None)),
        Err(MailError::Network(_))
    ));
    assert!(matches!(
        now(find(&http, &dns, "not an address", None)),
        Err(MailError::Rejected(c)) if c == code::INVALID
    ));
}

#[test]
fn google_is_recognised() {
    let f = Found {
        cal: Some(DavContext {
            url: Url::parse("https://apidata.googleusercontent.com/caldav/v2/").unwrap(),
            via: Via::Srv,
        }),
        ..Found::default()
    };
    assert!(f.is_google());
}

#[test]
fn a_manual_address_must_be_https() {
    assert!(matches!(
        manual("http://dav.example.test/"),
        Err(MailError::Rejected(c)) if c == code::NOT_SECURE
    ));
    let f = manual("https://dav.example.test/dav/").unwrap();
    assert_eq!(f.cal.unwrap().via, Via::Manual);
    assert_eq!(
        describe(&MailError::Rejected(code::NOT_SECURE.into())),
        Some("This address is not secure. Use an address that starts with https://.")
    );
    assert_eq!(describe(&MailError::Authentication), None);
}

fn principal_answers(http: &Scripted, set: &str, home: &str) {
    http.ms(&multistatus(
        &[found(
            "/dav/cal/",
            "<D:current-user-principal><D:href>/dav/pal/user%40example.test/</D:href></D:current-user-principal>",
        )],
        None,
    ));
    http.ms(&multistatus(
        &[found(
            "/dav/pal/user%40example.test/",
            &format!("<{set}><D:href>{home}</D:href></{set}>"),
        )],
        None,
    ));
}

#[test]
fn sign_in_finds_the_homes_through_the_principal() {
    let http = Scripted::default();
    let f = manual("https://dav.example.test/dav/").unwrap();
    principal_answers(
        &http,
        "C:calendar-home-set",
        "/dav/cal/user%40example.test/",
    );
    principal_answers(
        &http,
        "A:addressbook-home-set",
        "/dav/card/user%40example.test/",
    );
    // Scheduling (slice 4): the calendar home's DAV header, the principal,
    // its schedule outbox.
    http.reply(
        200,
        &[(
            "DAV",
            "1, 2, 3, access-control, calendar-access, calendar-auto-schedule",
        )],
        "",
    );
    http.ms(&multistatus(
        &[found(
            "/dav/cal/user%40example.test/",
            "<D:current-user-principal><D:href>/dav/pal/user%40example.test/</D:href></D:current-user-principal>",
        )],
        None,
    ));
    http.ms(&multistatus(
        &[found(
            "/dav/pal/user%40example.test/",
            "<C:schedule-outbox-URL><D:href>/dav/itip/user%40example.test/outbox/</D:href></C:schedule-outbox-URL>",
        )],
        None,
    ));
    // Creating address books (card ux-80): the address-book home is
    // another resource, so it is asked too; its `Allow` has no `MKCOL`.
    http.reply(
        200,
        &[
            ("DAV", "1, 2, 3, addressbook, extended-mkcol"),
            ("Allow", "OPTIONS, GET, PROPFIND, REPORT"),
        ],
        "",
    );
    let a = now(sign_in(&http, &f, USER, USER, PASSWORD)).unwrap();
    assert_eq!(
        a,
        DavAddress {
            via: Via::Manual,
            scheduling: Scheduling::Server(
                Url::parse("https://dav.example.test/dav/itip/user%40example.test/outbox/")
                    .unwrap()
            ),
            create_cal: Some(true),
            create_card: Some(false),
            ..address()
        }
    );
    assert_eq!(http.sent()[4].method, "OPTIONS");
    assert_eq!(http.sent()[7].method, "OPTIONS");
    assert_eq!(http.left(), 0);
    for i in 0..8 {
        assert!(
            http.header(i, "Authorization")
                .unwrap()
                .starts_with("Basic ")
        );
    }
    assert_eq!(DavAddress::parse(&a.session_url()), Some(a));
}

#[test]
fn scheduling_is_none_without_auto_schedule_and_unknown_after_a_failure() {
    let auth =
        nomailer_backend_dav::request::Auth::basic(USER, PASSWORD, Url::parse(CAL_HOME).unwrap());
    let home = Url::parse(CAL_HOME).unwrap();
    // No `calendar-auto-schedule`: nothing more is asked.
    let http = Scripted::default();
    http.reply(200, &[("DAV", "1, 2, 3, calendar-access")], "");
    assert_eq!(
        now(nomailer_backend_dav::discover::scheduling(
            &http, &auth, &home
        )),
        Ok(Scheduling::None)
    );
    assert_eq!(http.sent().len(), 1);
    // Auto-schedule but a principal without an outbox.
    let http = Scripted::default();
    http.reply(200, &[("DAV", "1, calendar-auto-schedule")], "");
    http.ms(&multistatus(
        &[found(
            "/dav/cal/user%40example.test/",
            "<D:current-user-principal><D:href>/dav/pal/user%40example.test/</D:href></D:current-user-principal>",
        )],
        None,
    ));
    http.ms(&multistatus(
        &[found("/dav/pal/user%40example.test/", "")],
        None,
    ));
    assert_eq!(
        now(nomailer_backend_dav::discover::scheduling(
            &http, &auth, &home
        )),
        Ok(Scheduling::None)
    );
    // An outbox on another site counts as none.
    let http = Scripted::default();
    http.reply(200, &[("DAV", "1, calendar-auto-schedule")], "");
    http.ms(&multistatus(
        &[found(
            "/dav/cal/user%40example.test/",
            "<D:current-user-principal><D:href>/dav/pal/user%40example.test/</D:href></D:current-user-principal>",
        )],
        None,
    ));
    http.ms(&multistatus(
        &[found(
            "/dav/pal/user%40example.test/",
            "<C:schedule-outbox-URL><D:href>https://elsewhere.test/outbox/</D:href></C:schedule-outbox-URL>",
        )],
        None,
    ));
    assert_eq!(
        now(nomailer_backend_dav::discover::scheduling(
            &http, &auth, &home
        )),
        Ok(Scheduling::None)
    );
    // A server that cannot answer: the sign-in still succeeds, and the
    // first calendar sync asks again and keeps the answer.
    let http = Scripted::default();
    principal_answers(
        &http,
        "C:calendar-home-set",
        "/dav/cal/user%40example.test/",
    );
    principal_answers(
        &http,
        "A:addressbook-home-set",
        "/dav/card/user%40example.test/",
    );
    http.reply(503, &[], "");
    let f = manual("https://dav.example.test/dav/").unwrap();
    let a = now(sign_in(&http, &f, USER, USER, PASSWORD)).unwrap();
    assert_eq!(a.scheduling, Scheduling::Unknown);
    assert!(!a.session_url().contains("sched="));
    let http = Scripted::default();
    let mut b = DavAccount::new(&http, a, USER, PASSWORD, NOW);
    let caps = b.pim_capabilities(PimKind::Calendar).unwrap();
    assert!(!caps.server_scheduling && caps.imip_scheduling);
    http.reply(200, &[("DAV", "1, 2, calendar-access")], "");
    http.ms(&multistatus(&[], None));
    now(b.list_collections(PimKind::Calendar)).unwrap();
    assert_eq!(b.address().scheduling, Scheduling::None);
    assert!(b.address().session_url().ends_with("&sched=none"));
    assert!(
        !b.pim_capabilities(PimKind::Contacts)
            .unwrap()
            .imip_scheduling,
        "contacts schedule nothing"
    );
}

#[test]
fn sign_in_failures() {
    let f = manual("https://dav.example.test/dav/").unwrap();
    // A wrong password.
    let http = Scripted::default();
    http.reply(401, &[("WWW-Authenticate", "Basic realm=\"x\"")], "");
    assert_eq!(
        now(sign_in(&http, &f, USER, USER, "wrong")),
        Err(MailError::Authentication)
    );
    // A server that offers no password sign-in.
    let http = Scripted::default();
    http.reply(401, &[("WWW-Authenticate", "Bearer realm=\"x\"")], "");
    let e = now(sign_in(&http, &f, USER, USER, PASSWORD)).unwrap_err();
    assert_eq!(e, MailError::Rejected(code::OTHER_AUTH.into()));
    assert_eq!(
        describe(&e),
        Some("This server needs a sign-in NoMailer doesn't offer yet.")
    );
    // A home on another site: nothing is sent there.
    let http = Scripted::default();
    principal_answers(&http, "C:calendar-home-set", "https://elsewhere.test/cal/");
    assert_eq!(
        now(sign_in(&http, &f, USER, USER, PASSWORD)),
        Err(MailError::Rejected(code::OTHER_SITE.into()))
    );
    assert_eq!(http.sent().len(), 2);
    // A redirect elsewhere during sign-in keeps the credentials back.
    let http = Scripted::default();
    http.reply(302, &[("Location", "https://elsewhere.test/dav/")], "");
    assert_eq!(
        now(sign_in(&http, &f, USER, USER, PASSWORD)),
        Err(MailError::Rejected(code::OTHER_SITE.into()))
    );
    assert_eq!(http.sent().len(), 1);
    // Signed in, but no homes.
    let http = Scripted::default();
    http.ms(&multistatus(&[found("/dav/", "")], None));
    http.ms(&multistatus(&[found("/dav/", "")], None));
    assert_eq!(
        now(sign_in(&http, &f, USER, USER, PASSWORD)),
        Err(MailError::Rejected(code::NOTHING.into()))
    );
}

#[test]
fn calendars_sync_with_sync_collection() {
    let http = Scripted::default();
    let (store, id) = store();
    let a = format!("{CAL}a.ics");
    let b = format!("{CAL}b.ics");
    let t = format!("{CAL}t.ics");
    // First sync: collections, a full listing in two rounds (507), then
    // one multiget.
    http.ms(&calendar_home("urn:t:2"));
    http.ms(&multistatus(
        &[status(CAL, 507), etag(&a, "1")],
        Some("urn:t:1"),
    ));
    http.ms(&multistatus(
        &[etag(&b, "1"), etag(&t, "1")],
        Some("urn:t:2"),
    ));
    http.ms(&multistatus(
        &[
            data(&a, true, &event("a", "Planning")),
            data(&b, true, &event("b", "Review")),
            data(&t, true, &task("t")),
        ],
        None,
    ));
    let r = sync(&http, &store, id, PimKind::Calendar, NOW).unwrap();
    assert!(r.full);
    assert_eq!(names(&store, id, PimKind::Calendar), ["Planning", "Review"]);
    assert_eq!(http.left(), 0);
    let cols = store.collections(id, PimKind::Calendar).unwrap();
    assert_eq!(cols.len(), 1);
    assert_eq!(cols[0].name, "Work");
    assert_eq!(cols[0].color.as_deref(), Some("#1badf8"));
    // No privilege set reported: writable, and the default.
    assert!(cols[0].may_write && cols[0].is_default);
    let sent = http.sent();
    assert_eq!(sent[1].method, "REPORT");
    assert!(String::from_utf8_lossy(&sent[1].body).contains("<d:sync-token></d:sync-token>"));
    assert!(String::from_utf8_lossy(&sent[3].body).contains("calendar-multiget"));

    // Nothing new: the collection's token is the stored one.
    let http = Scripted::default();
    http.ms(&calendar_home("urn:t:2"));
    let r = sync(&http, &store, id, PimKind::Calendar, NOW + 1).unwrap();
    assert!(!r.full);
    assert_eq!(http.sent().len(), 1);

    // One changed, one removed.
    let http = Scripted::default();
    http.ms(&calendar_home("urn:t:3"));
    http.ms(&multistatus(
        &[status(CAL, 200), etag(&a, "2"), status(&b, 404)],
        Some("urn:t:3"),
    ));
    http.ms(&multistatus(
        &[data(&a, true, &event("a", "Planning moved"))],
        None,
    ));
    let r = sync(&http, &store, id, PimKind::Calendar, NOW + 2).unwrap();
    assert_eq!((r.full, r.stored, r.removed), (false, 1, 1));
    assert_eq!(names(&store, id, PimKind::Calendar), ["Planning moved"]);
    assert!(String::from_utf8_lossy(&http.sent()[1].body).contains("urn:t:2"));

    // A token the server no longer knows: a full listing.
    let http = Scripted::default();
    http.ms(&calendar_home("urn:t:9"));
    http.reply(
        403,
        &[],
        r#"<D:error xmlns:D="DAV:"><D:valid-sync-token/></D:error>"#,
    );
    http.ms(&multistatus(&[etag(&a, "2")], Some("urn:t:9")));
    http.ms(&multistatus(
        &[data(&a, true, &event("a", "Planning moved"))],
        None,
    ));
    let r = sync(&http, &store, id, PimKind::Calendar, NOW + 3).unwrap();
    assert!(r.full);
    assert_eq!(names(&store, id, PimKind::Calendar), ["Planning moved"]);
    let state = State::parse(
        &store
            .pim_object_state(id, PimKind::Calendar)
            .unwrap()
            .unwrap(),
    )
    .unwrap();
    assert_eq!(state.at, NOW + 3);

    // After a day, a full listing even though the token still works.
    let http = Scripted::default();
    http.ms(&calendar_home("urn:t:10"));
    http.ms(&multistatus(&[], Some("urn:t:10")));
    let r = sync(
        &http,
        &store,
        id,
        PimKind::Calendar,
        NOW + 3 + RESET_AFTER_MS,
    )
    .unwrap();
    assert!(r.full);
    assert_eq!(r.removed, 1);
    assert!(names(&store, id, PimKind::Calendar).is_empty());
}

#[test]
fn a_vanished_collection_is_removed_by_a_full_listing() {
    let http = Scripted::default();
    let (store, id) = store();
    let a = format!("{CAL}a.ics");
    http.ms(&calendar_home("urn:t:1"));
    http.ms(&multistatus(&[etag(&a, "1")], Some("urn:t:1")));
    http.ms(&multistatus(
        &[data(&a, true, &event("a", "Planning"))],
        None,
    ));
    sync(&http, &store, id, PimKind::Calendar, NOW).unwrap();
    let http = Scripted::default();
    http.ms(&multistatus(
        &[found(
            "/dav/cal/user%40example.test/",
            "<D:resourcetype><D:collection/></D:resourcetype>",
        )],
        None,
    ));
    let r = sync(&http, &store, id, PimKind::Calendar, NOW + 1).unwrap();
    assert_eq!(r.removed, 1);
    assert!(store.collections(id, PimKind::Calendar).unwrap().is_empty());
}

/// The address-book home: one book with a `getctag` and no sync token.
fn book_home(ctag: &str) -> String {
    multistatus(
        &[
            found(
                "/dav/card/user%40example.test/",
                "<D:resourcetype><D:collection/></D:resourcetype>",
            ),
            found(
                BOOK,
                &format!(
                    "<D:resourcetype><D:collection/><A:addressbook/></D:resourcetype><CS:getctag>{ctag}</CS:getctag>"
                ),
            ),
        ],
        None,
    )
}

#[test]
fn contacts_sync_with_ctag_and_etags() {
    let http = Scripted::default();
    let (store, id) = store();
    let a = format!("{BOOK}a");
    let b = format!("{BOOK}b");
    let c = format!("{BOOK}c");
    http.ms(&book_home("\"1\""));
    http.ms(&multistatus(
        &[found(BOOK, ""), etag(&a, "1"), etag(&b, "1")],
        None,
    ));
    http.ms(&multistatus(
        &[
            data(&a, false, &card("a", "Ana Synthetic")),
            data(&b, false, &card("b", "Bo Synthetic")),
        ],
        None,
    ));
    sync(&http, &store, id, PimKind::Contacts, NOW).unwrap();
    assert_eq!(
        names(&store, id, PimKind::Contacts),
        ["Ana Synthetic", "Bo Synthetic"]
    );
    let books = store.collections(id, PimKind::Contacts).unwrap();
    assert_eq!(books[0].name, "default");
    assert!(String::from_utf8_lossy(&http.sent()[2].body).contains("addressbook-multiget"));

    // The same ctag: nothing is listed.
    let http = Scripted::default();
    http.ms(&book_home("\"1\""));
    sync(&http, &store, id, PimKind::Contacts, NOW + 1).unwrap();
    assert_eq!(http.sent().len(), 1);

    // A new ctag: a changed, b removed, c new.
    let http = Scripted::default();
    http.ms(&book_home("\"2\""));
    http.ms(&multistatus(
        &[found(BOOK, ""), etag(&a, "2"), etag(&c, "1")],
        None,
    ));
    http.ms(&multistatus(
        &[
            data(&a, false, &card("a", "Ana Renamed")),
            data(&c, false, &card("c", "Cy Synthetic")),
        ],
        None,
    ));
    let r = sync(&http, &store, id, PimKind::Contacts, NOW + 2).unwrap();
    assert_eq!((r.full, r.stored, r.removed), (false, 2, 1));
    assert_eq!(
        names(&store, id, PimKind::Contacts),
        ["Ana Renamed", "Cy Synthetic"]
    );
}

#[test]
fn failures_surface() {
    let http = Scripted::default();
    let only_cal = DavAddress {
        card: None,
        ..address()
    };
    let b = DavAccount::new(&http, only_cal, USER, PASSWORD, NOW);
    assert!(b.pim_capabilities(PimKind::Contacts).is_none());

    let (store, id) = store();
    let http = Scripted::default();
    http.reply(401, &[("WWW-Authenticate", "Basic")], "");
    assert!(matches!(
        sync(&http, &store, id, PimKind::Calendar, NOW),
        Err(SyncError::Backend(MailError::Authentication))
    ));
    let http = Scripted::default();
    http.reply(503, &[], "");
    assert!(matches!(
        sync(&http, &store, id, PimKind::Calendar, NOW),
        Err(SyncError::Backend(MailError::Network(_)))
    ));
}

/// Radicale's listing of a principal, which is also both homes: the
/// principal collection itself, then `collections`.
fn radicale_home(collections: &[String]) -> String {
    let mut all = vec![found(
        "/user%40example.test/",
        "<D:resourcetype><D:principal/><D:collection/></D:resourcetype>",
    )];
    all.extend_from_slice(collections);
    multistatus(&all, None)
}

/// The shapes Radicale 3 gives (checked with 3.9.2): `.well-known` is a
/// 301 to `/`, the root names the principal `/user%40example.test/` and has
/// no homes, the principal is both the calendar and the address-book home,
/// and the server does not schedule. Sign-in, discovery and syncs of an
/// account without collections (Radicale creates none for a new user) and
/// with one calendar and one address book.
#[test]
fn radicale_shapes_sign_in_and_sync() {
    let principal = "/user%40example.test/";
    let root_answer = multistatus(
        &[format!(
            "<D:response><D:href>/</D:href><D:propstat><D:prop><D:current-user-principal><D:href>{principal}</D:href></D:current-user-principal></D:prop><D:status>HTTP/1.1 200 OK</D:status></D:propstat><D:propstat><D:prop><C:calendar-home-set/><A:addressbook-home-set/></D:prop><D:status>HTTP/1.1 404 Not Found</D:status></D:propstat></D:response>"
        )],
        None,
    );
    let principal_answer = multistatus(
        &[found(
            principal,
            &format!(
                "<D:current-user-principal><D:href>{principal}</D:href></D:current-user-principal><C:calendar-home-set><D:href>{principal}</D:href></C:calendar-home-set><A:addressbook-home-set><D:href>{principal}</D:href></A:addressbook-home-set>"
            ),
        )],
        None,
    );

    let http = Scripted::default();
    let dns = FakeDns::default();
    for _ in 0..2 {
        http.reply(301, &[("Location", "/")], "");
        http.reply(401, &[("WWW-Authenticate", "Basic realm=\"Radicale\"")], "");
    }
    let f = now(find(&http, &dns, USER, None)).unwrap();
    assert_eq!(
        f.cal.clone().unwrap().url.as_string(),
        "https://example.test/"
    );
    assert_eq!(
        f.card.clone().unwrap().url.as_string(),
        "https://example.test/"
    );
    for _ in 0..2 {
        http.reply(301, &[("Location", "/")], "");
        http.ms(&root_answer);
        http.ms(&principal_answer);
    }
    http.reply(
        200,
        &[(
            "DAV",
            "1, 2, 3, calendar-access, addressbook, extended-mkcol",
        )],
        "",
    );
    let a = now(sign_in(&http, &f, USER, USER, PASSWORD)).unwrap();
    let home = Url::parse("https://example.test/user%40example.test/").unwrap();
    assert_eq!(a.cal.as_ref(), Some(&home));
    assert_eq!(a.card.as_ref(), Some(&home));
    assert_eq!(a.scheduling, Scheduling::None);
    assert_eq!((a.create_cal, a.create_card), (Some(true), Some(true)));
    assert_eq!(DavAddress::parse(&a.session_url()), Some(a.clone()));
    assert_eq!(http.left(), 0);

    let store = MemStore::new();
    let id = store
        .create_account(&NewAccount {
            name: "Calendars and contacts".into(),
            session_url: a.session_url(),
            username: USER.into(),
        })
        .unwrap();
    let run = |http: &Scripted, kind| {
        let mut backend = DavAccount::new(http, a.clone(), USER, PASSWORD, NOW);
        now(sync_kind(&mut backend, &store, id, kind)).unwrap()
    };

    // A new user: the principal alone, which is not a collection to show.
    for kind in [PimKind::Calendar, PimKind::Contacts] {
        let http = Scripted::default();
        http.ms(&radicale_home(&[]));
        let r = run(&http, kind);
        assert_eq!((r.stored, r.removed), (0, 0));
        assert!(store.collections(id, kind).unwrap().is_empty());
        assert_eq!(http.left(), 0);
    }

    // One calendar and one address book under the same principal.
    let cal = "/user%40example.test/work/";
    let book = "/user%40example.test/people/";
    let privileges = "<D:current-user-privilege-set><D:privilege><D:read/></D:privilege><D:privilege><D:all/></D:privilege></D:current-user-privilege-set>";
    let both = [
        found(
            cal,
            &format!(
                "<D:resourcetype><C:calendar/><D:collection/></D:resourcetype><D:displayname>Work</D:displayname><D:sync-token>http://radicale.org/ns/sync/c1</D:sync-token><CS:getctag>http://radicale.org/ns/sync/c1</CS:getctag>{privileges}"
            ),
        ),
        found(
            book,
            &format!(
                "<D:resourcetype><A:addressbook/><D:collection/></D:resourcetype><D:displayname>People</D:displayname><D:sync-token>http://radicale.org/ns/sync/b1</D:sync-token><CS:getctag>http://radicale.org/ns/sync/b1</CS:getctag>{privileges}"
            ),
        ),
    ];
    let http = Scripted::default();
    http.ms(&radicale_home(&both));
    let ev = format!("{cal}ev1.ics");
    http.ms(&multistatus(
        &[etag(&ev, "e1")],
        Some("http://radicale.org/ns/sync/c1"),
    ));
    http.ms(&multistatus(
        &[data(&ev, true, &event("ev1", "Synthetic"))],
        None,
    ));
    let r = run(&http, PimKind::Calendar);
    assert_eq!(r.stored, 1);
    assert_eq!(http.left(), 0);
    let cols = store.collections(id, PimKind::Calendar).unwrap();
    assert_eq!(cols.len(), 1);
    assert_eq!(cols[0].name, "Work");
    assert!(cols[0].may_write && cols[0].is_default);
    assert_eq!(names(&store, id, PimKind::Calendar), ["Synthetic"]);

    let http = Scripted::default();
    http.ms(&radicale_home(&both));
    let c1 = format!("{book}c1.vcf");
    http.ms(&multistatus(
        &[etag(&c1, "k1")],
        Some("http://radicale.org/ns/sync/b1"),
    ));
    http.ms(&multistatus(
        &[data(&c1, false, &card("c1", "Ann Example"))],
        None,
    ));
    let r = run(&http, PimKind::Contacts);
    assert_eq!(r.stored, 1);
    assert_eq!(http.left(), 0);
    let books = store.collections(id, PimKind::Contacts).unwrap();
    assert_eq!(books.len(), 1);
    assert_eq!(books[0].name, "People");
    assert_eq!(names(&store, id, PimKind::Contacts), ["Ann Example"]);
}
