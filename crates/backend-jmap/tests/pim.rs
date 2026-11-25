//! Calendars and contacts over JMAP against responses recorded from the
//! reference server (see `fixtures/README.md`, P3), through a scripted
//! `HttpClient`.

// Test helpers may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::RefCell;
use std::collections::VecDeque;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::mail::{MailError, SyncToken};
use nomailer_core::backend::pim::{
    Availability, BusyPeriod, BusyStatus, ObjectChangesOutcome, PimBackend, PimKind,
    RemoteCollectionId, RemoteObjectId,
};
use nomailer_core::pim::event::{self, Series, ViewerZone};
use nomailer_core::pim::{apply_patch, contact};
use nomailer_core::shell::HttpClient;
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use serde_json::{Map, Value, json};

const SERVER: &str = "http://127.0.0.1:18080";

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
    responses: RefCell<VecDeque<HttpResponse>>,
    sent: RefCell<Vec<HttpRequest>>,
}

impl Scripted {
    fn push(&self, body: &[u8]) {
        self.responses.borrow_mut().push_back(HttpResponse {
            status: 200,
            headers: Vec::new(),
            body: body.to_vec(),
        });
    }

    /// The single method call of the last request: name and arguments.
    fn last_call(&self) -> (String, Value) {
        let sent = self.sent.borrow();
        let body: Value = serde_json::from_slice(&sent.last().unwrap().body).unwrap();
        let call = &body["methodCalls"][0];
        (call[0].as_str().unwrap().to_owned(), call[1].clone())
    }

    fn last_using(&self) -> Vec<String> {
        let sent = self.sent.borrow();
        let body: Value = serde_json::from_slice(&sent.last().unwrap().body).unwrap();
        body["using"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_str().unwrap().to_owned())
            .collect()
    }
}

impl HttpClient for &Scripted {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.sent.borrow_mut().push(request);
        self.responses
            .borrow_mut()
            .pop_front()
            .ok_or(HttpError::Network("no scripted response".into()))
    }
}

fn connect(http: &Scripted) -> JmapMailBackend<&Scripted> {
    http.push(fixture!("session.json"));
    let credentials = Credentials {
        username: "alice@example.test".into(),
        password: "not-a-real-password".into(),
    };
    now(JmapMailBackend::connect(http, SERVER, &credentials)).unwrap()
}

fn map(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[test]
fn the_session_offers_calendars_and_contacts() {
    let http = Scripted::default();
    let backend = connect(&http);
    let session = backend.client().session();
    assert_eq!(session.calendars_account_id.as_deref(), Some("c"));
    assert_eq!(session.contacts_account_id.as_deref(), Some("c"));
    assert_eq!(session.max_objects_in_get, Some(500));
    assert!(
        backend
            .pim_capabilities(PimKind::Calendar)
            .unwrap()
            .find_by_uid
    );
    assert!(backend.pim_capabilities(PimKind::Contacts).is_some());
}

#[test]
fn collections() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(fixture!("pim/calendar-get.json"));
    let calendars = now(backend.list_collections(PimKind::Calendar)).unwrap();
    assert_eq!(http.last_call().0, "Calendar/get");
    assert!(
        http.last_using()
            .contains(&"urn:ietf:params:jmap:calendars".to_owned())
    );
    assert_eq!(calendars.len(), 1);
    assert_eq!(calendars[0].id, RemoteCollectionId("b".into()));
    assert!(calendars[0].is_default && calendars[0].may_write && calendars[0].may_delete);
    http.push(fixture!("pim/addressbook-get.json"));
    let books = now(backend.list_collections(PimKind::Contacts)).unwrap();
    assert_eq!(http.last_call().0, "AddressBook/get");
    assert!(
        http.last_using()
            .contains(&"urn:ietf:params:jmap:contacts".to_owned())
    );
    assert_eq!(books.len(), 1);
    assert!(books[0].may_write);
}

#[test]
fn listing_and_reading_events() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(fixture!("pim/calendarevent-get-state.json"));
    let state = now(backend.object_state(PimKind::Calendar)).unwrap();
    assert_eq!(http.last_call().1["ids"], json!([]));
    assert!(!state.0.is_empty());
    http.push(fixture!("pim/calendarevent-query.json"));
    let page = now(backend.list_objects(PimKind::Calendar, None, 500)).unwrap();
    let (method, args) = http.last_call();
    assert_eq!(method, "CalendarEvent/query");
    assert_eq!(args["position"], 0);
    assert!(args.get("expandRecurrences").is_none());
    assert_eq!(page.ids, [RemoteObjectId("m".into())]);
    assert!(page.next.is_none(), "the total says this was the last page");
    http.push(fixture!("pim/calendarevent-get.json"));
    let events = now(backend.get_objects(PimKind::Calendar, &page.ids)).unwrap();
    assert_eq!(events.len(), 1);
    let e = &events[0];
    assert_eq!(e.collections, [RemoteCollectionId("b".into())]);
    assert!(!e.body.contains_key("id") && !e.body.contains_key("calendarIds"));
    // The core reads what the server sent: the view and the same
    // occurrences the server's own expansion gave for this event.
    let view = event::view(&e.body);
    assert_eq!(view.title, "Weekly sync (synthetic)");
    assert_eq!(view.participants.len(), 2);
    assert_eq!(view.alerts[0].offset.as_deref(), Some("-PT15M"));
    let series = Series::read(&e.body, 2030).unwrap();
    // 2027-03-01 to 2027-04-30, UTC.
    let got = series.instances(1_803_859_200, 1_809_043_200, &ViewerZone::utc());
    assert_eq!(got.len(), 5);
    assert_eq!(got[1].start, 1_805_122_800); // the moved one, 15:00Z
}

#[test]
fn changes_and_reset() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(fixture!("pim/calendarevent-changes.json"));
    let outcome = now(backend.object_changes(PimKind::Calendar, &SyncToken("sb2".into()))).unwrap();
    let (method, args) = http.last_call();
    assert_eq!(method, "CalendarEvent/changes");
    assert_eq!(args["sinceState"], "sb2");
    let ObjectChangesOutcome::Changes(c) = outcome else {
        panic!("changes expected");
    };
    assert_eq!(c.created, [RemoteObjectId("m".into())]);
    assert!(!c.has_more);
    http.push(fixture!("pim/calendarevent-changes-invalid.json"));
    let outcome =
        now(backend.object_changes(PimKind::Calendar, &SyncToken("zzzz".into()))).unwrap();
    assert_eq!(outcome, ObjectChangesOutcome::Reset);
    http.push(fixture!("pim/contactcard-changes.json"));
    let outcome = now(backend.object_changes(PimKind::Contacts, &SyncToken("sb2".into()))).unwrap();
    assert_eq!(http.last_call().0, "ContactCard/changes");
    assert!(matches!(outcome, ObjectChangesOutcome::Changes(_)));
}

#[test]
fn writing_events() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    let body = map(json!({"@type": "Event", "uid": "urn:uuid:1", "title": "x",
                          "start": "2027-03-10T15:00:00", "timeZone": "Europe/Berlin"}));
    let cal = [RemoteCollectionId("b".into())];
    http.push(fixture!("pim/calendarevent-set-create.json"));
    let id = now(backend.create_object(PimKind::Calendar, &cal, &body, false)).unwrap();
    assert_eq!(id, RemoteObjectId("m".into()));
    let (method, args) = http.last_call();
    assert_eq!(method, "CalendarEvent/set");
    assert_eq!(args["sendSchedulingMessages"], false);
    assert_eq!(args["create"]["new"]["calendarIds"], json!({"b": true}));
    assert_eq!(args["create"]["new"]["uid"], "urn:uuid:1");
    http.push(fixture!("pim/calendarevent-set-not-created.json"));
    let refused = now(backend.create_object(PimKind::Calendar, &cal, &body, false)).unwrap_err();
    assert_eq!(refused, MailError::Rejected("invalidProperties".into()));
    // An update sends the patch, never the uid.
    let patch = map(json!({"title": "y", "uid": "urn:uuid:1", "description": null}));
    http.push(fixture!("pim/calendarevent-set-update.json"));
    let updated = RemoteObjectId("m".into());
    now(backend.update_object(PimKind::Calendar, &updated, None, &patch, false)).unwrap();
    let (_, args) = http.last_call();
    assert_eq!(
        args["update"]["m"],
        json!({"title": "y", "description": null})
    );
    assert_eq!(args["sendSchedulingMessages"], false);
    http.push(fixture!("pim/calendarevent-set-not-updated.json"));
    let gone = RemoteObjectId("zzzz".into());
    let err = now(backend.update_object(PimKind::Calendar, &gone, Some(&cal), &patch, false))
        .unwrap_err();
    assert_eq!(err, MailError::NotFound);
    assert_eq!(
        http.last_call().1["update"]["zzzz"]["calendarIds"],
        json!({"b": true})
    );
    http.push(fixture!("pim/calendarevent-query-uid.json"));
    let found = now(backend.find_object(
        PimKind::Calendar,
        "urn:uuid:00000000-0000-4000-8000-00000000e001",
    ))
    .unwrap();
    assert_eq!(found, Some(updated.clone()));
    assert_eq!(
        http.last_call().1["filter"],
        json!({"uid": "urn:uuid:00000000-0000-4000-8000-00000000e001"})
    );
    http.push(fixture!("pim/calendarevent-set-destroy.json"));
    now(backend.destroy_object(PimKind::Calendar, &updated, false)).unwrap();
    assert_eq!(http.last_call().1["destroy"], json!(["m"]));
    assert_eq!(http.last_call().1["sendSchedulingMessages"], false);
}

#[test]
fn notify_asks_the_server_to_send_scheduling_messages() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    assert!(
        backend
            .pim_capabilities(PimKind::Calendar)
            .unwrap()
            .server_scheduling
    );
    assert!(
        !backend
            .pim_capabilities(PimKind::Contacts)
            .unwrap()
            .server_scheduling
    );
    let body = map(json!({"@type": "Event", "uid": "urn:uuid:1", "title": "x",
                          "start": "2027-03-10T15:00:00", "timeZone": "Europe/Berlin"}));
    let cal = [RemoteCollectionId("b".into())];
    http.push(fixture!("pim/calendarevent-set-create.json"));
    now(backend.create_object(PimKind::Calendar, &cal, &body, true)).unwrap();
    assert_eq!(http.last_call().1["sendSchedulingMessages"], true);
    let id = RemoteObjectId("m".into());
    http.push(fixture!("pim/calendarevent-set-update.json"));
    let patch = map(json!({"title": "y"}));
    now(backend.update_object(PimKind::Calendar, &id, None, &patch, true)).unwrap();
    assert_eq!(http.last_call().1["sendSchedulingMessages"], true);
    http.push(fixture!("pim/calendarevent-set-destroy.json"));
    now(backend.destroy_object(PimKind::Calendar, &id, true)).unwrap();
    assert_eq!(http.last_call().1["sendSchedulingMessages"], true);
}

#[test]
fn free_busy_of_others_is_asked_by_id_in_a_second_request() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(fixture!("pim/principal-availability-lookup.json"));
    http.push(fixture!("pim/principal-availability-by-id.json"));
    let from = 1_804_809_600; // 2027-03-12T00:00:00Z
    let found = now(backend.availability(
        &["alice@example.test".into(), "room-a@example.test".into()],
        &["alice@example.test".into()],
        from,
        from + 86_400,
    ))
    .unwrap();
    assert_eq!(
        found,
        vec![
            Availability::Busy(vec![BusyPeriod {
                start: from + 9 * 3600,
                end: from + 10 * 3600,
                status: BusyStatus::Confirmed,
            }]),
            // Found in the directory, with no busy time that day.
            Availability::Busy(Vec::new()),
        ]
    );
    let sent = http.sent.borrow();
    assert_eq!(sent.len(), 3);
    let second: Value = serde_json::from_slice(&sent[2].body).unwrap();
    let calls = second["methodCalls"].as_array().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0][0], "Principal/getAvailability");
    assert_eq!(calls[0][1]["id"], "h");
    assert!(calls[0][1].get("#id").is_none());
}

#[test]
fn free_busy_of_the_user_and_of_others() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(fixture!("pim/principal-availability.json"));
    let from = 1_804_809_600; // 2027-03-12T00:00:00Z
    let found = now(backend.availability(
        &["Alice@example.test".into(), "bob@example.test".into()],
        &["alice@example.test".into()],
        from,
        from + 86_400,
    ))
    .unwrap();
    assert_eq!(
        found,
        vec![
            Availability::Busy(vec![
                BusyPeriod {
                    start: from + 9 * 3600,
                    end: from + 10 * 3600,
                    status: BusyStatus::Confirmed,
                },
                BusyPeriod {
                    start: from + 13 * 3600,
                    end: from + 14 * 3600,
                    status: BusyStatus::Tentative,
                },
            ]),
            // Directory queries are disabled on the reference server.
            Availability::NotAvailable,
        ]
    );
    let sent = http.sent.borrow();
    let body: Value = serde_json::from_slice(&sent.last().unwrap().body).unwrap();
    let calls = body["methodCalls"].as_array().unwrap();
    // The refused query leaves nothing to ask by id: one request only.
    assert_eq!(sent.len(), 2);
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0][1]["id"], "c");
    assert_eq!(calls[0][1]["utcStart"], "2027-03-12T00:00:00Z");
    assert_eq!(calls[1][1]["filter"], json!({"email": "bob@example.test"}));
    let using = body["using"].as_array().unwrap();
    assert!(using.contains(&json!("urn:ietf:params:jmap:principals:availability")));
}

#[test]
fn writing_and_reading_contacts() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    let book = [RemoteCollectionId("b".into())];
    let card = map(
        json!({"@type": "Card", "version": "1.0", "uid": "urn:uuid:c",
                          "name": {"full": "Carol Example"}}),
    );
    http.push(fixture!("pim/contactcard-set-create.json"));
    let id = now(backend.create_object(PimKind::Contacts, &book, &card, false)).unwrap();
    let (method, args) = http.last_call();
    assert_eq!(method, "ContactCard/set");
    assert!(args.get("sendSchedulingMessages").is_none());
    assert_eq!(args["create"]["new"]["addressBookIds"], json!({"b": true}));
    http.push(fixture!("pim/contactcard-get.json"));
    let cards = now(backend.get_objects(PimKind::Contacts, std::slice::from_ref(&id))).unwrap();
    assert_eq!(cards[0].collections, book);
    let view = contact::view(&cards[0].body);
    assert_eq!(view.display_name, "Carol Example");
    assert_eq!(view.emails[0].address, "carol@example.test");
    assert_eq!(
        view.uid.as_deref(),
        Some("urn:uuid:00000000-0000-4000-8000-00000000c001")
    );
    http.push(fixture!("pim/contactcard-set-update.json"));
    let patch = map(json!({"name": {"full": "Carol Renamed"}}));
    now(backend.update_object(PimKind::Contacts, &id, None, &patch, false)).unwrap();
    let renamed = apply_patch(Some(&cards[0].body), &patch);
    assert_eq!(contact::view(&renamed).display_name, "Carol Renamed");
    http.push(fixture!("pim/contactcard-set-destroy.json"));
    now(backend.destroy_object(PimKind::Contacts, &id, false)).unwrap();
}

#[test]
fn a_calendar_colour_is_sent_as_a_calendar_update() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    let id = RemoteCollectionId("c".into());
    http.push(fixture!("pim/calendar-set-color.json"));
    now(backend.set_collection_color(PimKind::Calendar, &id, "#e11d48")).unwrap();
    let (method, args) = http.last_call();
    assert_eq!(method, "Calendar/set");
    assert_eq!(args["update"]["c"], json!({"color": "#e11d48"}));
    // The colour is the only property sent; no scheduling flag belongs here.
    assert!(args.get("sendSchedulingMessages").is_none());
    http.push(fixture!("pim/calendar-set-color-refused.json"));
    let err = now(backend.set_collection_color(PimKind::Calendar, &id, "#e11d48")).unwrap_err();
    assert_eq!(err, MailError::Rejected("forbidden".into()));
}

#[test]
fn a_new_address_book_is_created_by_name() {
    let http = Scripted::default();
    let mut backend = connect(&http);
    http.push(fixture!("pim/addressbook-create.json"));
    let id = now(backend.create_collection(PimKind::Contacts, "Imported")).unwrap();
    assert_eq!(id, RemoteCollectionId("ab9".into()));
    let (method, args) = http.last_call();
    assert_eq!(method, "AddressBook/set");
    assert_eq!(args["create"]["new"], json!({"name": "Imported"}));
    http.push(fixture!("pim/addressbook-create-refused.json"));
    let err = now(backend.create_collection(PimKind::Contacts, "Imported")).unwrap_err();
    assert_eq!(err, MailError::Rejected("overQuota".into()));
}
