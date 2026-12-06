//! Calendars and contacts end to end through the core's sync engine and
//! queue and the SQLite store, against an in-memory server (P3, D29).

// Test code may panic on unexpected input.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_core::backend::mail::{MailError, PageCursor, SyncToken};
use nomailer_core::backend::pim::{
    ObjectChanges, ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind,
    RemoteCollection, RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::model::{AccountId, NewAccount, OperationKind, OperationState};
use nomailer_core::pim::{self, ObjectId, PimStore, ops, sync};
use nomailer_core::shell::{Clock, Random, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, Value, json};

fn now<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the fake server never waits"),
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

struct Counter(Cell<u8>);

impl Random for Counter {
    fn fill_bytes(&self, buf: &mut [u8]) {
        self.0.set(self.0.get() + 1);
        buf.fill(self.0.get());
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Change {
    Created,
    Updated,
    Destroyed,
}

/// One kind's data on the fake server.
#[derive(Default)]
struct Data {
    objects: BTreeMap<String, (Vec<String>, Map<String, Value>)>,
    log: Vec<(u64, String, Change)>,
}

/// An in-memory server shaped like JMAP: one change counter, ids `o1`...
#[derive(Default)]
struct Server {
    calendar: RefCell<Data>,
    contacts: RefCell<Data>,
    counter: Cell<u64>,
    /// Errors returned by the next write calls, in order.
    fail_writes: RefCell<Vec<MailError>>,
    /// The next create reaches the server but its answer is lost.
    lose_create_answer: Cell<bool>,
    /// The next update or destroy reaches the server but its answer is lost.
    lose_answer: Cell<bool>,
    /// The next `changes` asks for a reset.
    reset: Cell<bool>,
    calls: RefCell<Vec<String>>,
    /// The colour of the calendar, as the server holds it.
    calendar_color: RefCell<Option<String>>,
    /// Runs once after the next create or update reached the server and
    /// before its answer: the user acts while a request is in flight.
    after_write: RefCell<Option<Box<dyn FnOnce()>>>,
    /// Uploaded and downloadable blobs (card p4-22).
    blobs: RefCell<BTreeMap<String, Vec<u8>>>,
}

impl Server {
    fn in_flight(&self) {
        let hook = self.after_write.borrow_mut().take();
        if let Some(hook) = hook {
            hook();
        }
    }

    fn data(&self, kind: PimKind) -> std::cell::RefMut<'_, Data> {
        match kind {
            PimKind::Calendar => self.calendar.borrow_mut(),
            PimKind::Contacts => self.contacts.borrow_mut(),
        }
    }

    fn bump(&self) -> u64 {
        self.counter.set(self.counter.get() + 1);
        self.counter.get()
    }

    fn put(&self, kind: PimKind, id: &str, body: Value) {
        let state = self.bump();
        let mut d = self.data(kind);
        let change = if d.objects.contains_key(id) {
            Change::Updated
        } else {
            Change::Created
        };
        d.objects.insert(
            id.to_owned(),
            (vec!["b".into()], body.as_object().unwrap().clone()),
        );
        d.log.push((state, id.to_owned(), change));
    }

    fn remove(&self, kind: PimKind, id: &str) {
        let state = self.bump();
        let mut d = self.data(kind);
        d.objects.remove(id);
        d.log.push((state, id.to_owned(), Change::Destroyed));
    }

    fn body(&self, kind: PimKind, id: &str) -> Option<Map<String, Value>> {
        self.data(kind).objects.get(id).map(|(_, b)| b.clone())
    }

    fn failure(&self) -> Option<MailError> {
        let mut f = self.fail_writes.borrow_mut();
        (!f.is_empty()).then(|| f.remove(0))
    }
}

impl PimBackend for &Server {
    fn pim_capabilities(&self, _kind: PimKind) -> Option<PimCapabilities> {
        Some(PimCapabilities {
            object_in_several_collections: true,
            find_by_uid: true,
            server_scheduling: true,
            imip_scheduling: false,
            server_replies: false,
            blobs: true,
        })
    }

    async fn list_collections(
        &mut self,
        kind: PimKind,
    ) -> Result<Vec<RemoteCollection>, MailError> {
        Ok(vec![RemoteCollection {
            may_share: false,
            share_with: None,
            id: RemoteCollectionId("b".into()),
            name: format!("Default {}", kind.as_str()),
            color: (kind == PimKind::Calendar)
                .then(|| self.calendar_color.borrow().clone())
                .flatten(),
            sort_order: 0,
            is_default: true,
            is_visible: true,
            may_write: true,
            may_delete: true,
        }])
    }

    async fn object_state(&mut self, _kind: PimKind) -> Result<SyncToken, MailError> {
        Ok(SyncToken(self.counter.get().to_string()))
    }

    async fn list_objects(
        &mut self,
        kind: PimKind,
        after: Option<&PageCursor>,
        limit: u32,
    ) -> Result<ObjectPage, MailError> {
        let start: usize = after.map_or(0, |c| c.0.parse().unwrap());
        let d = self.data(kind);
        let ids: Vec<RemoteObjectId> = d
            .objects
            .keys()
            .skip(start)
            .take(limit as usize)
            .map(|k| RemoteObjectId(k.clone()))
            .collect();
        let end = start + ids.len();
        Ok(ObjectPage {
            next: (end < d.objects.len()).then(|| PageCursor(end.to_string())),
            ids,
        })
    }

    async fn get_objects(
        &mut self,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> Result<Vec<RemoteObject>, MailError> {
        self.calls.borrow_mut().push(format!("get {}", ids.len()));
        let d = self.data(kind);
        Ok(ids
            .iter()
            .filter_map(|id| {
                let (cols, body) = d.objects.get(&id.0)?;
                Some(RemoteObject {
                    id: id.clone(),
                    collections: cols.iter().cloned().map(RemoteCollectionId).collect(),
                    body: body.clone(),
                })
            })
            .collect())
    }

    async fn object_changes(
        &mut self,
        kind: PimKind,
        since: &SyncToken,
    ) -> Result<ObjectChangesOutcome, MailError> {
        if self.reset.replace(false) {
            return Ok(ObjectChangesOutcome::Reset);
        }
        let since: u64 = since.0.parse().unwrap();
        let d = self.data(kind);
        let mut c = ObjectChanges {
            created: vec![],
            updated: vec![],
            destroyed: vec![],
            new_state: SyncToken(self.counter.get().to_string()),
            has_more: false,
        };
        for (state, id, change) in &d.log {
            if *state <= since {
                continue;
            }
            let id = RemoteObjectId(id.clone());
            match change {
                Change::Created => c.created.push(id),
                Change::Updated => c.updated.push(id),
                Change::Destroyed => c.destroyed.push(id),
            }
        }
        Ok(ObjectChangesOutcome::Changes(c))
    }

    async fn find_object(
        &mut self,
        kind: PimKind,
        uid: &str,
    ) -> Result<Option<RemoteObjectId>, MailError> {
        self.calls.borrow_mut().push("find".into());
        Ok(self
            .data(kind)
            .objects
            .iter()
            .find(|(_, (_, b))| b.get("uid").and_then(Value::as_str) == Some(uid))
            .map(|(k, _)| RemoteObjectId(k.clone())))
    }

    async fn create_object(
        &mut self,
        kind: PimKind,
        collections: &[RemoteCollectionId],
        body: &Map<String, Value>,
        notify: bool,
    ) -> Result<RemoteObjectId, MailError> {
        self.calls
            .borrow_mut()
            .push(if notify { "create notify" } else { "create" }.into());
        if let Some(e) = self.failure() {
            return Err(e);
        }
        assert_eq!(collections, [RemoteCollectionId("b".into())]);
        let id = format!("o{}", self.counter.get() + 1);
        self.put(kind, &id, Value::Object(body.clone()));
        self.in_flight();
        if self.lose_create_answer.replace(false) {
            return Err(MailError::Network("connection reset".into()));
        }
        Ok(RemoteObjectId(id))
    }

    async fn update_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        _collections: Option<&[RemoteCollectionId]>,
        patch: &Map<String, Value>,
        notify: bool,
    ) -> Result<(), MailError> {
        let mut keys: Vec<&String> = patch.keys().collect();
        keys.sort();
        let suffix = if notify { " notify" } else { "" };
        self.calls
            .borrow_mut()
            .push(format!("update {keys:?}{suffix}"));
        if let Some(e) = self.failure() {
            return Err(e);
        }
        let mut body = self.body(kind, &id.0).ok_or(MailError::NotFound)?;
        for (k, v) in patch {
            if v.is_null() {
                body.remove(k);
            } else {
                body.insert(k.clone(), v.clone());
            }
        }
        self.put(kind, &id.0, Value::Object(body));
        self.in_flight();
        if self.lose_answer.replace(false) {
            return Err(MailError::Network("connection reset".into()));
        }
        Ok(())
    }

    async fn set_collection_color(
        &mut self,
        _kind: PimKind,
        _id: &RemoteCollectionId,
        color: &str,
    ) -> Result<(), MailError> {
        self.calls.borrow_mut().push(format!("colour {color}"));
        if let Some(e) = self.failure() {
            return Err(e);
        }
        *self.calendar_color.borrow_mut() = Some(color.to_owned());
        Ok(())
    }

    async fn upload_blob(
        &mut self,
        _kind: PimKind,
        _content_type: &str,
        data: Vec<u8>,
    ) -> Result<String, MailError> {
        self.calls.borrow_mut().push("upload".into());
        let id = format!("blob{}", self.blobs.borrow().len() + 1);
        self.blobs.borrow_mut().insert(id.clone(), data);
        Ok(id)
    }

    async fn download_blob(
        &mut self,
        _kind: PimKind,
        blob_id: &str,
        _content_type: &str,
    ) -> Result<Vec<u8>, MailError> {
        self.calls.borrow_mut().push(format!("download {blob_id}"));
        self.blobs
            .borrow()
            .get(blob_id)
            .cloned()
            .ok_or(MailError::NotFound)
    }

    async fn destroy_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        notify: bool,
    ) -> Result<(), MailError> {
        self.calls
            .borrow_mut()
            .push(if notify { "destroy notify" } else { "destroy" }.into());
        if let Some(e) = self.failure() {
            return Err(e);
        }
        if self.body(kind, &id.0).is_none() {
            return Err(MailError::NotFound);
        }
        self.remove(kind, &id.0);
        if self.lose_answer.replace(false) {
            return Err(MailError::Network("connection reset".into()));
        }
        Ok(())
    }
}

struct Env {
    server: Server,
    store: SqliteStore,
    account: AccountId,
    clock: TestClock,
    random: Counter,
}

fn env() -> Env {
    let store = SqliteStore::open_in_memory().unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "Test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    Env {
        server: Server::default(),
        store,
        account,
        clock: TestClock(Cell::new(1_000_000)),
        random: Counter(Cell::new(0)),
    }
}

impl Env {
    fn sync(&self, kind: PimKind) -> sync::PimSyncReport {
        let mut backend = &self.server;
        now(sync::sync_kind(
            &mut backend,
            &self.store,
            self.account,
            kind,
        ))
        .unwrap()
    }

    fn run(&self) -> nomailer_core::queue::RunReport {
        let mut backend = &self.server;
        now(ops::run_due(
            &mut backend,
            &self.store,
            &self.clock,
            self.account,
        ))
        .unwrap()
    }

    fn objects(&self, kind: PimKind) -> Vec<pim::StoredObject> {
        self.store.objects(self.account, kind, None).unwrap()
    }

    fn calendar(&self) -> pim::CollectionId {
        self.store
            .collections(self.account, PimKind::Calendar)
            .unwrap()[0]
            .id
    }
}

fn event(title: &str, start: &str) -> Value {
    json!({"@type": "Event", "uid": format!("uid-{title}"), "title": title, "start": start,
           "timeZone": "Europe/Berlin", "duration": "PT1H"})
}

fn map(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

#[test]
fn initial_and_incremental_sync() {
    let e = env();
    for i in 0..1200 {
        e.server.put(
            PimKind::Calendar,
            &format!("s{i:04}"),
            event(&format!("E{i}"), "2027-03-01T09:00:00"),
        );
    }
    let r = e.sync(PimKind::Calendar);
    assert!(r.supported && r.full);
    assert_eq!(r.stored, 1200);
    assert_eq!(e.objects(PimKind::Calendar).len(), 1200);
    // Listed in pages of 500, fetched in batches of at most 500.
    assert_eq!(*e.server.calls.borrow(), ["get 500", "get 500", "get 200"]);
    e.server.put(
        PimKind::Calendar,
        "s0001",
        event("Renamed", "2027-03-01T09:00:00"),
    );
    e.server.remove(PimKind::Calendar, "s0002");
    e.server.put(
        PimKind::Calendar,
        "new",
        event("New", "2027-03-02T09:00:00"),
    );
    let r = e.sync(PimKind::Calendar);
    assert!(!r.full);
    assert_eq!((r.stored, r.removed), (2, 1));
    let titles: Vec<String> = e
        .objects(PimKind::Calendar)
        .iter()
        .map(|o| o.effective()["title"].as_str().unwrap().to_owned())
        .collect();
    assert!(titles.contains(&"Renamed".to_owned()) && titles.contains(&"New".to_owned()));
    assert_eq!(titles.len(), 1200);
    // A reset lists everything again and drops what is gone.
    e.server.remove(PimKind::Calendar, "s0003");
    e.server.reset.set(true);
    let r = e.sync(PimKind::Calendar);
    assert!(r.full);
    assert_eq!(r.removed, 1);
    assert_eq!(e.objects(PimKind::Calendar).len(), 1199);
}

#[test]
fn create_edit_and_delete_through_the_queue() {
    let e = env();
    e.sync(PimKind::Calendar);
    let cal = e.calendar();
    let id = pim::ops::create_object(
        &e.store,
        &e.random,
        &e.clock,
        e.account,
        PimKind::Calendar,
        &[cal],
        map(json!({"title": "Lunch", "start": "2027-03-04T12:00:00",
                   "timeZone": "Europe/Berlin", "duration": "PT1H", "id": "ignored"})),
    )
    .unwrap();
    // Visible at once, before the server knows it (invariant 1).
    let occ = pim::occurrences(&e.store, e.account, 1_803_859_200, 1_806_537_600, "UTC").unwrap();
    assert_eq!(occ.len(), 1);
    assert_eq!(occ[0].view.title, "Lunch");
    assert_eq!(occ[0].instance.start, 1_804_158_000); // 2027-03-04T11:00:00Z
    let report = e.run();
    assert_eq!(report.done, 1);
    let stored = e.store.object(id).unwrap().unwrap();
    let remote = stored.remote_id.clone().unwrap();
    let on_server = e.server.body(PimKind::Calendar, &remote.0).unwrap();
    assert_eq!(on_server["title"], "Lunch");
    assert!(on_server["uid"].as_str().unwrap().starts_with("urn:uuid:"));
    assert!(!on_server.contains_key("id"));
    // The next sync does not store it twice.
    e.sync(PimKind::Calendar);
    assert_eq!(e.objects(PimKind::Calendar).len(), 1);
    // An edit sends only what changed.
    let mut edited = stored.effective();
    edited.insert("title".into(), json!("Long lunch"));
    edited.insert("duration".into(), json!("PT2H"));
    pim::ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
    e.run();
    assert_eq!(
        e.server.calls.borrow().last().unwrap(),
        r#"update ["duration", "title"]"#
    );
    assert_eq!(
        e.server.body(PimKind::Calendar, &remote.0).unwrap()["title"],
        "Long lunch"
    );
    assert!(e.store.object(id).unwrap().unwrap().patch.is_empty());
    // Delete hides it at once and removes it from the server.
    pim::ops::delete_object(&e.store, &e.clock, id).unwrap();
    assert!(e.objects(PimKind::Calendar).is_empty());
    e.run();
    assert!(e.server.body(PimKind::Calendar, &remote.0).is_none());
    assert!(e.store.object(id).unwrap().is_none());
    assert!(e.store.operations(e.account).unwrap().is_empty());
}

#[test]
fn an_edit_never_removes_what_the_server_owns() {
    // A JMAP server's copy carries members an edit does not set; removing
    // `version` was refused by a test server (card ux-85).
    let e = env();
    let mut body = event("Board", "2027-03-01T09:00:00");
    for (k, v) in [
        ("version", json!("2.0")),
        ("created", json!("2027-01-01T00:00:00Z")),
        ("updated", json!("2027-01-02T00:00:00Z")),
        ("isOrigin", json!(false)),
        ("isDraft", json!(false)),
    ] {
        body[k] = v;
    }
    e.server.put(PimKind::Calendar, "s1", body);
    e.sync(PimKind::Calendar);
    let o = e.objects(PimKind::Calendar).remove(0);
    let mut edited = o.effective();
    for k in ["created", "updated", "isOrigin"] {
        edited.remove(k);
    }
    edited.insert("title".into(), json!("Board meeting"));
    pim::ops::edit_object(&e.store, &e.clock, o.id, edited).unwrap();
    let patch = e.store.object(o.id).unwrap().unwrap().patch.properties;
    assert_eq!(patch.keys().collect::<Vec<_>>(), ["title"]);
    e.run();
    assert_eq!(
        e.server.calls.borrow().last().unwrap(),
        r#"update ["title"]"#
    );
}

#[test]
fn a_lost_create_answer_does_not_duplicate() {
    let e = env();
    e.sync(PimKind::Contacts);
    let book = e.store.collections(e.account, PimKind::Contacts).unwrap()[0].id;
    let id = pim::ops::create_object(
        &e.store,
        &e.random,
        &e.clock,
        e.account,
        PimKind::Contacts,
        &[book],
        map(json!({"name": {"full": "Carol Example"},
                   "emails": {"e1": {"address": "carol@example.test"}}})),
    )
    .unwrap();
    e.server.lose_create_answer.set(true);
    let r = e.run();
    assert_eq!(r.deferred, 1);
    e.clock.0.set(e.clock.0.get() + 60_000);
    let r = e.run();
    assert_eq!(r.done, 1);
    assert_eq!(e.server.contacts.borrow().objects.len(), 1);
    assert!(e.server.calls.borrow().contains(&"find".to_owned()));
    let o = e.store.object(id).unwrap().unwrap();
    assert!(o.remote_id.is_some());
    // The card carries the defaults the reference server needs.
    let body = e
        .server
        .body(PimKind::Contacts, &o.remote_id.unwrap().0)
        .unwrap();
    assert_eq!(body["@type"], "Card");
    assert_eq!(body["version"], "1.0");
    let found = pim::search_contacts(&e.store, e.account, "carol EXAMPLE", 10).unwrap();
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].1.display_name, "Carol Example");
}

#[test]
fn edits_and_deletes_survive_a_failing_network() {
    // Down: the request never reaches the server. Lost: the server applies
    // it and the answer never arrives.
    for lost in [false, true] {
        let e = env();
        e.sync(PimKind::Calendar);
        let cal = e.calendar();
        let id = pim::ops::create_object(
            &e.store,
            &e.random,
            &e.clock,
            e.account,
            PimKind::Calendar,
            &[cal],
            map(json!({"title": "Lunch", "start": "2027-03-04T12:00:00",
                       "timeZone": "Europe/Berlin", "duration": "PT1H"})),
        )
        .unwrap();
        assert_eq!(e.run().done, 1);
        let remote = e.store.object(id).unwrap().unwrap().remote_id.unwrap();
        let fail = || {
            if lost {
                e.server.lose_answer.set(true);
            } else {
                e.server
                    .fail_writes
                    .borrow_mut()
                    .push(MailError::Network("offline".into()));
            }
        };

        let mut edited = e.store.object(id).unwrap().unwrap().effective();
        edited.insert("title".into(), json!("Long lunch"));
        pim::ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
        fail();
        let r = e.run();
        assert_eq!((r.deferred, r.rolled_back), (1, 0), "lost: {lost}");
        // The edit is still what the user sees.
        let shown = e.store.object(id).unwrap().unwrap().effective();
        assert_eq!(shown["title"], "Long lunch", "lost: {lost}");
        e.clock.0.set(e.clock.0.get() + 600_000);
        assert_eq!(e.run().done, 1, "lost: {lost}");
        assert_eq!(
            e.server.body(PimKind::Calendar, &remote.0).unwrap()["title"],
            "Long lunch"
        );
        assert!(e.store.object(id).unwrap().unwrap().patch.is_empty());

        pim::ops::delete_object(&e.store, &e.clock, id).unwrap();
        fail();
        let r = e.run();
        assert_eq!((r.deferred, r.rolled_back), (1, 0), "lost: {lost}");
        assert!(e.objects(PimKind::Calendar).is_empty(), "lost: {lost}");
        e.clock.0.set(e.clock.0.get() + 1_200_000);
        e.run();
        assert!(e.server.body(PimKind::Calendar, &remote.0).is_none());
        assert!(e.store.object(id).unwrap().is_none(), "lost: {lost}");
        assert!(
            e.store.operations(e.account).unwrap().is_empty(),
            "lost: {lost}"
        );
    }
}

#[test]
fn refusals_roll_back_and_server_deletions_win() {
    let e = env();
    e.server.put(
        PimKind::Calendar,
        "x",
        event("Board", "2027-03-05T10:00:00"),
    );
    e.server
        .put(PimKind::Calendar, "y", event("Gone", "2027-03-05T10:00:00"));
    e.sync(PimKind::Calendar);
    let objects = e.objects(PimKind::Calendar);
    let board = objects.iter().find(|o| o.uid == "uid-Board").unwrap().id;
    let gone = objects.iter().find(|o| o.uid == "uid-Gone").unwrap().id;
    let mut edited = e.store.object(board).unwrap().unwrap().effective();
    edited.insert("title".into(), json!("Refused"));
    pim::ops::edit_object(&e.store, &e.clock, board, edited).unwrap();
    e.server
        .fail_writes
        .borrow_mut()
        .push(MailError::Rejected("invalidProperties".into()));
    let r = e.run();
    assert_eq!((r.failed, r.rolled_back), (1, 1));
    let o = e.store.object(board).unwrap().unwrap();
    assert_eq!(o.effective()["title"], "Board");
    let failed: Vec<_> = e
        .store
        .operations(e.account)
        .unwrap()
        .into_iter()
        .filter(|o| o.state == OperationState::Failed)
        .collect();
    assert_eq!(failed.len(), 1);
    assert_eq!(
        failed[0].last_error.as_deref(),
        Some("The server did not accept this event or contact.")
    );
    // Edited here, deleted on the server meanwhile: the server wins.
    e.server.remove(PimKind::Calendar, "y");
    let mut edited = e.store.object(gone).unwrap().unwrap().effective();
    edited.insert("title".into(), json!("Too late"));
    pim::ops::edit_object(&e.store, &e.clock, gone, edited).unwrap();
    e.run();
    assert!(e.store.object(gone).unwrap().is_none());
    // A refused delete shows the event again.
    pim::ops::delete_object(&e.store, &e.clock, board).unwrap();
    e.server
        .fail_writes
        .borrow_mut()
        .push(MailError::Rejected("forbidden".into()));
    e.run();
    assert_eq!(e.objects(PimKind::Calendar).len(), 1);
}

#[test]
fn pending_edits_stay_on_top_of_a_sync() {
    let e = env();
    e.server
        .put(PimKind::Calendar, "x", event("Plan", "2027-03-05T10:00:00"));
    e.sync(PimKind::Calendar);
    let id = e.objects(PimKind::Calendar)[0].id;
    let mut edited = e.store.object(id).unwrap().unwrap().effective();
    edited.insert("title".into(), json!("Mine"));
    pim::ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
    // Another client changes a different property.
    let mut theirs = e.server.body(PimKind::Calendar, "x").unwrap();
    theirs.insert("description".into(), json!("theirs"));
    e.server.put(PimKind::Calendar, "x", Value::Object(theirs));
    e.sync(PimKind::Calendar);
    let o = e.store.object(id).unwrap().unwrap();
    assert_eq!(o.effective()["title"], "Mine");
    assert_eq!(o.effective()["description"], "theirs");
    e.run();
    let server = e.server.body(PimKind::Calendar, "x").unwrap();
    assert_eq!(server["title"], "Mine");
    assert_eq!(server["description"], "theirs");
}

#[test]
fn recurring_events_expand_from_the_store() {
    let e = env();
    let mut weekly = event("Weekly", "2027-03-08T09:30:00");
    weekly["timeZone"] = json!("America/New_York");
    weekly["duration"] = json!("PT45M");
    weekly["recurrenceRule"] = json!({"frequency": "weekly", "count": 6});
    weekly["recurrenceOverrides"] = json!({"2027-03-22T09:30:00": {"excluded": true}});
    e.server.put(PimKind::Calendar, "w", weekly);
    e.sync(PimKind::Calendar);
    // 2027-03-01 to 2027-05-01: five of six, one excluded.
    let occ = pim::occurrences(
        &e.store,
        e.account,
        1_803_859_200,
        1_809_129_600,
        "Asia/Ho_Chi_Minh",
    )
    .unwrap();
    assert_eq!(occ.len(), 5);
    // Across the US change to summer time the local time stays 09:30.
    assert_eq!(occ[0].instance.start, 1_804_516_200); // 14:30Z
    assert_eq!(occ[1].instance.start, 1_805_117_400); // 13:30Z
    assert!(
        occ.iter()
            .all(|o| o.instance.end - o.instance.start == 45 * 60)
    );
    // Outside its range the event is not even read.
    assert!(
        e.store
            .events_in_range(e.account, 1_830_000_000, 1_830_100_000)
            .unwrap()
            .is_empty()
    );
    let _ = ObjectId(0);
}

#[test]
fn exports_read_the_store_and_read_back() {
    use nomailer_core::export;
    use nomailer_core::pim::import::{read_ics, read_vcf};
    let e = env();
    e.server.put(
        PimKind::Calendar,
        "a",
        event("Standup", "2027-03-01T09:00:00"),
    );
    e.server.put(
        PimKind::Calendar,
        "b",
        event("Review", "2027-03-02T09:00:00"),
    );
    e.server.put(
        PimKind::Contacts,
        "c",
        json!({"uid": "urn:uuid:c", "name": {"full": "Erin Test"},
               "emails": {"e": {"address": "erin@example.test"}}}),
    );
    e.server.put(
        PimKind::Contacts,
        "d",
        json!({"uid": "urn:uuid:d", "name": {"full": "Dan Test"}}),
    );
    e.sync(PimKind::Calendar);
    e.sync(PimKind::Contacts);
    let (bytes, count) = export::calendar_file(&e.store, e.account, None).unwrap();
    assert_eq!(count, 2);
    assert_eq!(read_ics(&bytes).objects.len(), 2);
    // One calendar.
    let (_, one) = export::calendar_file(&e.store, e.account, Some(e.calendar())).unwrap();
    assert_eq!(one, 2);
    let (text, count) = export::contacts_file(&e.store, e.account, None, None).unwrap();
    assert_eq!(count, 2);
    assert_eq!(read_vcf(text.as_bytes()).objects.len(), 2);
    // A selection.
    let erin = e
        .objects(PimKind::Contacts)
        .into_iter()
        .find(|o| o.uid == "urn:uuid:c")
        .unwrap();
    let (text, count) = export::contacts_file(&e.store, e.account, None, Some(&[erin.id])).unwrap();
    assert_eq!(count, 1);
    assert!(text.contains("erin@example.test") && !text.contains("Dan"));
}

#[test]
fn group_members_resolve_by_uid() {
    let e = env();
    e.server.put(
        PimKind::Contacts,
        "c",
        json!({"uid": "urn:uuid:c", "name": {"full": "Erin Test"}}),
    );
    e.server.put(
        PimKind::Contacts,
        "g",
        json!({"uid": "urn:uuid:g", "kind": "group", "name": {"full": "Team"},
               "members": {"urn:uuid:c": true, "urn:uuid:missing": true}}),
    );
    e.sync(PimKind::Contacts);
    let group = e
        .objects(PimKind::Contacts)
        .into_iter()
        .find(|o| o.uid == "urn:uuid:g")
        .unwrap();
    let members = pim::group_members(&e.store, &group).unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].uid, "urn:uuid:c");
}

/// The tests below act while a request is in flight, so the store is shared
/// with the fake server's hook.
struct Shared {
    server: Server,
    store: std::rc::Rc<SqliteStore>,
    account: AccountId,
    clock: TestClock,
    random: Counter,
}

fn shared() -> Shared {
    let e = env();
    Shared {
        server: e.server,
        store: std::rc::Rc::new(e.store),
        account: e.account,
        clock: e.clock,
        random: e.random,
    }
}

impl Shared {
    fn sync(&self, kind: PimKind) {
        let mut backend = &self.server;
        now(sync::sync_kind(
            &mut backend,
            &*self.store,
            self.account,
            kind,
        ))
        .unwrap();
    }

    fn run(&self) {
        let mut backend = &self.server;
        now(ops::run_due(
            &mut backend,
            &*self.store,
            &self.clock,
            self.account,
        ))
        .unwrap();
    }
}

#[test]
fn an_edit_reverted_while_the_save_is_in_flight_is_not_lost() {
    let e = shared();
    e.server.put(
        PimKind::Calendar,
        "o1",
        event("Standup", "2027-03-04T09:00:00"),
    );
    e.sync(PimKind::Calendar);
    let id = e.store.objects(e.account, PimKind::Calendar, None).unwrap()[0].id;
    let mut body = e.store.object(id).unwrap().unwrap().effective();
    body.insert("title".into(), json!("Retro"));
    pim::ops::edit_object(&*e.store, &e.clock, id, body).unwrap();
    // While "Retro" is on its way the user changes the title back.
    let store = e.store.clone();
    let clock = TestClock(Cell::new(1_000_000));
    *e.server.after_write.borrow_mut() = Some(Box::new(move || {
        let mut body = store.object(id).unwrap().unwrap().effective();
        body.insert("title".into(), json!("Standup"));
        pim::ops::edit_object(&*store, &clock, id, body).unwrap();
    }));
    e.run();
    // The second save must still be sent.
    e.run();
    assert_eq!(
        e.server.body(PimKind::Calendar, "o1").unwrap()["title"],
        "Standup"
    );
    assert_eq!(
        e.store.object(id).unwrap().unwrap().effective()["title"],
        "Standup"
    );
}

#[test]
fn deleting_while_the_create_is_in_flight_leaves_nothing_on_the_server() {
    let e = shared();
    e.sync(PimKind::Calendar);
    let cal = e.store.collections(e.account, PimKind::Calendar).unwrap()[0].id;
    let id = pim::ops::create_object(
        &*e.store,
        &e.random,
        &e.clock,
        e.account,
        PimKind::Calendar,
        &[cal],
        map(json!({"title": "Oops", "start": "2027-03-04T12:00:00",
                   "timeZone": "Europe/Berlin", "duration": "PT1H"})),
    )
    .unwrap();
    let store = e.store.clone();
    let clock = TestClock(Cell::new(1_000_000));
    *e.server.after_write.borrow_mut() = Some(Box::new(move || {
        pim::ops::delete_object(&*store, &clock, id).unwrap();
    }));
    e.run();
    e.run();
    e.sync(PimKind::Calendar);
    assert!(
        e.server.calendar.borrow().objects.is_empty(),
        "orphan left on the server"
    );
    assert!(
        e.store
            .objects(e.account, PimKind::Calendar, None)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn an_override_moved_past_the_series_end_is_still_found() {
    let e = env();
    let mut weekly = event("Review", "2027-03-01T09:30:00");
    weekly["timeZone"] = json!("America/New_York");
    weekly["recurrenceRule"] = json!({"frequency": "weekly", "count": 3});
    // The second occurrence (2027-03-08) moves to June, after the series.
    weekly["recurrenceOverrides"] =
        json!({"2027-03-08T09:30:00": {"start": "2027-06-10T09:30:00"}});
    e.server.put(PimKind::Calendar, "m", weekly);
    e.sync(PimKind::Calendar);
    // 2027-06-09 to 2027-06-12 UTC.
    let occ = pim::occurrences(&e.store, e.account, 1_812_499_200, 1_812_758_400, "UTC").unwrap();
    assert_eq!(occ.len(), 1);
}

#[test]
fn recipient_suggestions_come_from_contacts_groups_and_recent_senders() {
    use nomailer_core::backend::mail::{EmailAddress, EmailSummary, RemoteEmailId};
    use std::collections::BTreeSet;

    let e = env();
    e.server.put(
        PimKind::Contacts,
        "c",
        json!({"uid": "urn:uuid:c", "name": {"full": "Lan Nguyen"},
               "organizations": {"o": {"name": "Riverside Trading"}},
               "emails": {"e1": {"address": "lan@example.test"}}}),
    );
    e.server.put(
        PimKind::Contacts,
        "g",
        json!({"uid": "urn:uuid:g", "kind": "group", "name": {"full": "Lan Team"},
               "members": {"urn:uuid:c": true}}),
    );
    e.sync(PimKind::Contacts);
    let mail = |id: &str, name: &str, address: &str, at: i64| EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: Vec::new(),
        message_id: None,
        thread_id: None,
        references: Vec::new(),
        subject: None,
        from: vec![EmailAddress {
            name: Some(name.into()),
            email: address.into(),
        }],
        to: Vec::new(),
        received_at: Some(at),
        keywords: BTreeSet::new(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    e.store
        .upsert_emails(
            e.account,
            &[
                mail("1", "Lan N", "LAN@example.test", 10),
                mail("2", "Lana Stranger", "lana@elsewhere.test", 20),
                mail("3", "Lan Me", "alice@example.test", 30),
            ],
        )
        .unwrap();
    let own = vec!["alice@example.test".to_owned()];
    let got = pim::suggest_recipients(&e.store, e.account, "lan", &own, 8).unwrap();
    let kinds: Vec<_> = got.iter().map(|s| (s.kind, s.email.as_str())).collect();
    assert_eq!(
        kinds,
        [
            (pim::SuggestionKind::Contact, "lan@example.test"),
            (pim::SuggestionKind::Group, ""),
            (pim::SuggestionKind::Recent, "lana@elsewhere.test"),
        ],
        "contact first; own address and the contact's address (any case) not repeated"
    );
    assert_eq!(got[0].detail.as_deref(), Some("Riverside Trading"));
    assert_eq!(got[1].members.len(), 1);
    assert!(
        pim::suggest_recipients(&e.store, e.account, "  ", &own, 8)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn recent_suggestions_rank_by_frequency_include_recipients_and_honour_dismissals() {
    use nomailer_core::backend::mail::{EmailAddress, EmailSummary, RemoteEmailId};
    use std::collections::BTreeSet;

    let e = env();
    let who = |name: &str, address: &str| EmailAddress {
        name: Some(name.into()),
        email: address.into(),
    };
    let mail = |id: &str, from: EmailAddress, to: Vec<EmailAddress>, at: i64| EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(id.into()),
        mailboxes: Vec::new(),
        message_id: None,
        thread_id: None,
        references: Vec::new(),
        subject: None,
        from: vec![from],
        to,
        received_at: Some(at),
        keywords: BTreeSet::new(),
        size: 1,
        preview: None,
        has_attachment: false,
    };
    let me = || who("Me", "alice@example.test");
    e.store
        .upsert_emails(
            e.account,
            &[
                // Marta wrote once, newest; Manh was only written to, twice.
                mail("1", who("Marta Ruiz", "marta@pilot.test"), vec![me()], 30),
                mail("2", me(), vec![who("Manh Le", "manh@harbor.test")], 20),
                mail("3", me(), vec![who("Manh Le", "manh@harbor.test")], 10),
            ],
        )
        .unwrap();
    let own = vec!["alice@example.test".to_owned()];
    let ask = |q: &str| -> Vec<String> {
        pim::suggest_recipients(&e.store, e.account, q, &own, 8)
            .unwrap()
            .into_iter()
            .map(|s| s.email)
            .collect()
    };
    assert_eq!(ask("ma"), ["manh@harbor.test", "marta@pilot.test"]);
    // Dismissing hides the address, also for a query that matches it by name.
    e.store
        .dismiss_suggestion(e.account, "Manh@Harbor.test", 100)
        .unwrap();
    assert_eq!(ask("ma"), ["marta@pilot.test"]);
    // Mail naming it after the dismissal brings it back.
    e.store
        .upsert_emails(
            e.account,
            &[mail(
                "4",
                who("Manh Le", "manh@harbor.test"),
                vec![me()],
                200,
            )],
        )
        .unwrap();
    assert_eq!(ask("ma"), ["manh@harbor.test", "marta@pilot.test"]);
}

#[test]
fn a_calendar_colour_shows_at_once_and_reaches_the_server() {
    let e = env();
    e.sync(PimKind::Calendar);
    let id = e.calendar();
    assert!(pim::ops::set_collection_color(&e.store, &e.clock, id, "red").is_err());
    pim::ops::set_collection_color(&e.store, &e.clock, id, "#7C3AED").unwrap();
    pim::ops::set_collection_color(&e.store, &e.clock, id, "#0ea5e9").unwrap();
    // Shown before anything is sent, and a sync in between keeps it.
    e.sync(PimKind::Calendar);
    let c = e.store.collection(id).unwrap().unwrap();
    assert_eq!(c.effective_color(), Some("#0ea5e9"));
    // The two changes share one queued send.
    assert_eq!(e.store.operations(e.account).unwrap().len(), 1);
    let r = e.run();
    assert_eq!(r.done, 1);
    assert_eq!(*e.server.calls.borrow().last().unwrap(), "colour #0ea5e9");
    let c = e.store.collection(id).unwrap().unwrap();
    assert_eq!(
        (c.color.as_deref(), c.pending_color),
        (Some("#0ea5e9"), None)
    );
    assert!(e.store.operations(e.account).unwrap().is_empty());
}

#[test]
fn a_refused_calendar_colour_is_dropped() {
    let e = env();
    e.sync(PimKind::Calendar);
    let id = e.calendar();
    pim::ops::set_collection_color(&e.store, &e.clock, id, "#be185d").unwrap();
    e.server
        .fail_writes
        .borrow_mut()
        .push(MailError::Rejected("forbidden".into()));
    let r = e.run();
    assert_eq!((r.failed, r.rolled_back), (1, 1));
    let c = e.store.collection(id).unwrap().unwrap();
    assert_eq!(c.effective_color(), None);
}

#[test]
fn a_calendar_colour_waits_for_the_network() {
    let e = env();
    e.sync(PimKind::Calendar);
    let id = e.calendar();
    pim::ops::set_collection_color(&e.store, &e.clock, id, "#be185d").unwrap();
    e.server
        .fail_writes
        .borrow_mut()
        .push(MailError::Network("offline".into()));
    assert_eq!(e.run().deferred, 1);
    assert_eq!(
        e.store.collection(id).unwrap().unwrap().effective_color(),
        Some("#be185d")
    );
    e.clock.0.set(e.clock.0.get() + 600_000);
    assert_eq!(e.run().done, 1);
}

/// 2027-03-05T09:00:00Z, the start of an event at 10:00 in Berlin.
const BOARD_START: i64 = 1_804_237_200;

fn with_alert(offset: &str) -> Value {
    let mut v = event("Board", "2027-03-05T10:00:00");
    v["alerts"] = json!({"a1": {"@type": "Alert", "action": "display",
        "trigger": {"@type": "OffsetTrigger", "offset": offset, "relativeTo": "start"}}});
    v
}

fn due(e: &Env) -> Vec<pim::reminders::Reminder> {
    pim::reminders::due(&e.store, &e.clock, e.account, "UTC").unwrap()
}

#[test]
fn reminders_come_due_and_can_be_dismissed_or_snoozed() {
    use pim::reminders::{dismiss, snooze};
    let e = env();
    e.server.put(PimKind::Calendar, "x", with_alert("-PT15M"));
    e.server.put(
        PimKind::Calendar,
        "y",
        event("No alert", "2027-03-05T10:00:00"),
    );
    e.sync(PimKind::Calendar);
    let fire = BOARD_START - 900;
    // Before the alert time: nothing.
    e.clock.0.set((fire - 60) * 1000);
    assert!(due(&e).is_empty());
    // After it: the one alert, with its event.
    e.clock.0.set((fire + 60) * 1000);
    let list = due(&e);
    assert_eq!(list.len(), 1);
    assert_eq!(
        (list[0].title.as_str(), list[0].fire_at, list[0].start),
        ("Board", fire, BOARD_START)
    );
    // Snoozed: hidden until the time given, then back with that time.
    snooze(&e.store, &list[0].key, fire, fire + 600).unwrap();
    assert!(due(&e).is_empty());
    e.clock.0.set((fire + 600) * 1000);
    let list = due(&e);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].snoozed_until, Some(fire + 600));
    // Dismissed: gone, also later and also after the event started.
    dismiss(&e.store, &list[0].key, fire).unwrap();
    assert!(due(&e).is_empty());
    e.clock.0.set((BOARD_START + 60) * 1000);
    assert!(due(&e).is_empty());
}

fn next(e: &Env) -> Option<i64> {
    pim::reminders::due_and_next(&e.store, &e.clock, e.account, "UTC")
        .unwrap()
        .1
}

/// A shell waits until the next alert or the end of a snooze instead of
/// checking on a timer (card p2-37).
#[test]
fn the_next_reminder_time_is_the_next_alert_or_snooze_end() {
    use pim::reminders::{dismiss, snooze};
    let e = env();
    e.server.put(PimKind::Calendar, "x", with_alert("-PT15M"));
    e.server.put(
        PimKind::Calendar,
        "y",
        event("No alert", "2027-03-05T10:00:00"),
    );
    e.sync(PimKind::Calendar);
    let fire = BOARD_START - 900;
    e.clock.0.set((fire - 3600) * 1000);
    assert_eq!(next(&e), Some(fire));
    // Due now: nothing more to wait for.
    e.clock.0.set(fire * 1000);
    assert_eq!(due(&e).len(), 1);
    assert_eq!(next(&e), None);
    let key = due(&e)[0].key.clone();
    snooze(&e.store, &key, fire, fire + 600).unwrap();
    assert_eq!(next(&e), Some(fire + 600));
    dismiss(&e.store, &key, fire).unwrap();
    assert_eq!(next(&e), None);
}

#[test]
fn a_moved_event_reminds_again_and_old_alerts_are_not_gathered() {
    use pim::reminders::dismiss;
    let e = env();
    e.server.put(PimKind::Calendar, "x", with_alert("-PT15M"));
    e.sync(PimKind::Calendar);
    let fire = BOARD_START - 900;
    e.clock.0.set((fire + 60) * 1000);
    let key = due(&e)[0].key.clone();
    dismiss(&e.store, &key, fire).unwrap();
    assert!(due(&e).is_empty());
    // The event moves two hours later: the dismissal was for the old time.
    let mut body = e.store.object(key.object).unwrap().unwrap().effective();
    body.insert("start".into(), json!("2027-03-05T12:00:00"));
    pim::ops::edit_object(&e.store, &e.clock, key.object, body).unwrap();
    e.clock.0.set((fire + 7200 + 60) * 1000);
    assert_eq!(due(&e).len(), 1);
    // A reminder nobody saw for more than a day is not shown.
    e.clock.0.set((fire + 7200 + 2 * 86_400) * 1000);
    assert!(due(&e).is_empty());
}

#[test]
fn an_alert_relative_to_the_end_and_an_absolute_one_fire() {
    let e = env();
    let mut v = event("Board", "2027-03-05T10:00:00");
    v["alerts"] = json!({
        "a1": {"@type": "Alert", "trigger": {"@type": "OffsetTrigger", "offset": "-PT5M", "relativeTo": "end"}},
        "a2": {"@type": "Alert", "trigger": {"@type": "AbsoluteTrigger", "when": "2027-03-05T08:00:00Z"}}
    });
    e.server.put(PimKind::Calendar, "x", v);
    e.sync(PimKind::Calendar);
    e.clock.0.set((BOARD_START + 3600 - 300 + 1) * 1000);
    let keys: Vec<_> = due(&e)
        .into_iter()
        .map(|r| (r.key.alert, r.fire_at))
        .collect();
    assert_eq!(
        keys,
        [
            ("a2".to_owned(), BOARD_START - 3600),
            ("a1".to_owned(), BOARD_START + 3300)
        ]
    );
}

#[test]
fn notify_rides_on_the_queued_operation() {
    let e = env();
    e.sync(PimKind::Calendar);
    let cal = e.calendar();
    let id = pim::ops::create_object_notify(
        &e.store,
        &e.random,
        &e.clock,
        e.account,
        PimKind::Calendar,
        &[cal],
        map(event("Review", "2027-03-04T12:00:00")),
        true,
    )
    .unwrap();
    // A later edit without notify does not take the mark away.
    let mut edited = e.store.object(id).unwrap().unwrap().effective();
    edited.insert("title".into(), json!("Design review"));
    pim::ops::edit_object(&e.store, &e.clock, id, edited.clone()).unwrap();
    let ops = e.store.operations(e.account).unwrap();
    assert_eq!(ops.len(), 1);
    assert_eq!(
        ops[0].kind,
        OperationKind::SaveObject {
            object: id,
            notify: true
        }
    );
    e.run();
    assert_eq!(e.server.calls.borrow().last().unwrap(), "create notify");
    // An edit alone never notifies; one edit that asks to makes the shared
    // save notify.
    edited.insert("title".into(), json!("Moved review"));
    pim::ops::edit_object(&e.store, &e.clock, id, edited.clone()).unwrap();
    edited.insert("duration".into(), json!("PT2H"));
    pim::ops::edit_object_notify(&e.store, &e.clock, id, edited.clone(), true).unwrap();
    e.run();
    assert_eq!(
        e.server.calls.borrow().last().unwrap(),
        r#"update ["duration", "title"] notify"#
    );
    edited.insert("title".into(), json!("Quiet"));
    pim::ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
    e.run();
    assert_eq!(
        e.server.calls.borrow().last().unwrap(),
        r#"update ["title"]"#
    );
    // Cancelling the meeting notifies; contacts never do.
    pim::ops::delete_object_notify(&e.store, &e.clock, id, true).unwrap();
    e.run();
    assert_eq!(e.server.calls.borrow().last().unwrap(), "destroy notify");
    assert!(
        pim::ops::create_object_notify(
            &e.store,
            &e.random,
            &e.clock,
            e.account,
            PimKind::Contacts,
            &[cal],
            map(json!({"name": {"full": "X"}})),
            true,
        )
        .is_err()
    );
}

#[test]
fn own_free_busy_comes_from_the_store() {
    use nomailer_core::backend::pim::BusyStatus;
    let e = env();
    e.sync(PimKind::Calendar);
    let cal = e.calendar();
    let me = vec!["alice@example.test".to_owned()];
    let add = |title: &str, start: &str, extra: Value| {
        let mut body = map(event(title, start));
        body.extend(map(extra));
        pim::ops::create_object(
            &e.store,
            &e.random,
            &e.clock,
            e.account,
            PimKind::Calendar,
            &[cal],
            body,
        )
        .unwrap()
    };
    let editing = add("Editing", "2027-03-04T09:00:00", json!({}));
    add("Busy", "2027-03-04T10:00:00", json!({}));
    add(
        "Free",
        "2027-03-04T11:00:00",
        json!({"freeBusyStatus": "free"}),
    );
    add(
        "Maybe",
        "2027-03-04T12:00:00",
        json!({"participants": {"a": {"email": "alice@example.test",
              "roles": {"attendee": true}, "participationStatus": "tentative"}}}),
    );
    add(
        "Declined",
        "2027-03-04T13:00:00",
        json!({"participants": {"a": {"email": "alice@example.test",
              "roles": {"attendee": true}, "participationStatus": "declined"}}}),
    );
    let day = 1_804_118_400; // 2027-03-04T00:00:00Z
    let busy = pim::schedule::own_busy(
        &e.store,
        e.account,
        &me,
        day,
        day + 86_400,
        "UTC",
        Some(editing),
    )
    .unwrap();
    // Berlin is UTC+1 in March.
    let got: Vec<(i64, BusyStatus)> = busy.iter().map(|p| (p.start - day, p.status)).collect();
    assert_eq!(
        got,
        vec![
            (9 * 3600, BusyStatus::Confirmed),
            (11 * 3600, BusyStatus::Tentative)
        ]
    );
}

#[test]
fn directory_people_and_lists_are_suggested_after_contacts() {
    use nomailer_core::share::{Principal, PrincipalKind};
    let e = env();
    e.server.put(
        PimKind::Contacts,
        "c",
        json!({"uid": "urn:uuid:c", "name": {"full": "Lan Nguyen"},
               "emails": {"e1": {"address": "lan@example.test"}}}),
    );
    e.sync(PimKind::Contacts);
    let p = |id: &str, kind, name: &str, email: &str, desc: Option<&str>| Principal {
        id: id.into(),
        kind,
        name: name.into(),
        email: Some(email.into()),
        description: desc.map(Into::into),
    };
    e.store
        .replace_directory(
            e.account,
            &[
                // Also a contact: offered once, as the contact.
                p(
                    "a",
                    PrincipalKind::Individual,
                    "Lan Nguyen",
                    "LAN@example.test",
                    None,
                ),
                p(
                    "b",
                    PrincipalKind::Individual,
                    "Lan Tran",
                    "tran@example.test",
                    Some("Sales"),
                ),
                p(
                    "g",
                    PrincipalKind::Group,
                    "Lan office",
                    "office@example.test",
                    None,
                ),
                p(
                    "r",
                    PrincipalKind::Location,
                    "Lan room",
                    "room@example.test",
                    None,
                ),
            ],
            true,
        )
        .unwrap();
    // A principal only known from a share is not suggested.
    e.store
        .upsert_principals(
            e.account,
            &[p(
                "s",
                PrincipalKind::Individual,
                "Lan Shared",
                "shared@example.test",
                None,
            )],
        )
        .unwrap();
    let got = pim::suggest_recipients(&e.store, e.account, "lan", &[], 8).unwrap();
    let kinds: Vec<_> = got
        .iter()
        .map(|s| (s.kind, s.email.as_str(), s.detail.as_deref()))
        .collect();
    assert_eq!(
        kinds,
        [
            (pim::SuggestionKind::Contact, "lan@example.test", None),
            // By name: "Lan office" before "Lan Tran".
            (
                pim::SuggestionKind::List,
                "office@example.test",
                Some("Distribution list")
            ),
            (
                pim::SuggestionKind::Directory,
                "tran@example.test",
                Some("Sales")
            ),
        ]
    );
    let rooms = nomailer_core::directory::rooms(&e.store, e.account).unwrap();
    assert_eq!(rooms.len(), 1);
    assert_eq!(rooms[0].id, "r");
}

#[test]
fn event_attachments_are_uploaded_by_the_queue() {
    use nomailer_core::pim::attach::{self, NewAttachment};
    use nomailer_core::pim::store::BlobPurpose;
    let e = env();
    e.sync(PimKind::Calendar);
    let cal = e.calendar();
    let local = e
        .store
        .add_pim_blob(
            e.account,
            BlobPurpose::Attachment,
            None,
            "text/plain",
            b"agenda",
            1,
        )
        .unwrap();
    let body = attach::apply(
        &map(json!({"title": "Review", "start": "2027-03-04T12:00:00", "duration": "PT1H"})),
        &[],
        &[NewAttachment {
            local,
            name: "agenda.txt".into(),
            content_type: "text/plain".into(),
            size: 6,
        }],
    );
    let id = pim::ops::create_object(
        &e.store,
        &e.random,
        &e.clock,
        e.account,
        PimKind::Calendar,
        &[cal],
        body,
    )
    .unwrap();
    // Listed at once, while it waits for upload.
    let listed = attach::list(&e.store.object(id).unwrap().unwrap().effective());
    assert_eq!(listed[0].local, Some(local));
    e.run();
    assert_eq!(e.server.calls.borrow()[0], "upload");
    let stored = e.store.object(id).unwrap().unwrap();
    assert!(stored.patch.is_empty(), "the write was confirmed");
    let on_server = e
        .server
        .body(PimKind::Calendar, &stored.remote_id.clone().unwrap().0)
        .unwrap();
    assert_eq!(on_server["links"]["att1"]["blobId"], "blob1");
    assert_eq!(on_server["links"]["att1"]["title"], "agenda.txt");
    assert_eq!(e.server.blobs.borrow()["blob1"], b"agenda");
    // The file stays in the store under its server id, for opening.
    assert_eq!(
        e.store
            .pim_blob_by_remote(e.account, "blob1")
            .unwrap()
            .unwrap()
            .data,
        b"agenda"
    );
    assert!(attach::placeholders(&stored.effective()).is_empty());
    // No placeholder is left; the extra save found nothing to send.
    e.run();
    assert_eq!(
        e.server
            .calls
            .borrow()
            .iter()
            .filter(|c| *c == "upload")
            .count(),
        1
    );
    assert!(e.store.operations(e.account).unwrap().is_empty());

    // A file whose row is gone loses its link instead of blocking the queue.
    let mut edited = e.store.object(id).unwrap().unwrap().effective();
    edited = attach::apply(
        &edited,
        &["att1".into()],
        &[NewAttachment {
            local: 999,
            name: "x".into(),
            content_type: "text/plain".into(),
            size: 1,
        }],
    );
    pim::ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
    e.run();
    let stored = e.store.object(id).unwrap().unwrap();
    assert_eq!(attach::list(&stored.effective()).len(), 1);
}

#[test]
fn contact_photos_are_downloaded_and_pruned_after_a_sync() {
    use nomailer_core::pim::photos;
    use nomailer_core::pim::store::BlobPurpose;
    let e = env();
    e.server
        .blobs
        .borrow_mut()
        .insert("ph1".into(), b"png-bytes".to_vec());
    e.server
        .blobs
        .borrow_mut()
        .insert("big".into(), vec![0; photos::MAX_PHOTO_BYTES + 1]);
    e.server.put(PimKind::Contacts, "c1", json!({"@type": "Card", "uid": "u1", "name": {"full": "Carol"},
        "media": {"p": {"@type": "Media", "kind": "photo", "blobId": "ph1", "mediaType": "image/png"}}}));
    e.server.put(PimKind::Contacts, "c2", json!({"@type": "Card", "uid": "u2", "name": {"full": "Dan"},
        "media": {"p": {"@type": "Media", "kind": "photo", "blobId": "big", "mediaType": "image/png"}}}));
    e.sync(PimKind::Contacts);
    assert_eq!(
        e.store
            .pim_blob_remote_ids(e.account, BlobPurpose::Photo)
            .unwrap(),
        ["ph1"]
    );
    let card = e
        .objects(PimKind::Contacts)
        .into_iter()
        .find(|o| o.uid == "u1")
        .unwrap();
    let view = pim::contact::view(&card.effective());
    let uri = photos::data_uri(&e.store, e.account, view.photo.as_ref())
        .unwrap()
        .unwrap();
    assert!(uri.starts_with("data:image/png;base64,"));
    // A second sync downloads nothing new (the oversized one is retried).
    e.server.calls.borrow_mut().clear();
    e.sync(PimKind::Contacts);
    assert_eq!(*e.server.calls.borrow(), ["download big"]);
    // The photo is removed on the server: the cached copy goes too.
    e.server.put(
        PimKind::Contacts,
        "c1",
        json!({"@type": "Card", "uid": "u1", "name": {"full": "Carol"}}),
    );
    e.sync(PimKind::Contacts);
    assert!(
        e.store
            .pim_blob_remote_ids(e.account, BlobPurpose::Photo)
            .unwrap()
            .is_empty()
    );
}

// ---- refused changes (card ux-87) -------------------------------------------

use nomailer_core::pim::refused::{self, RefusalReason, RefusedAction, RefusedItem};

/// A meeting Lan organizes, with the test account invited.
fn meeting(me: &str, other: &str) -> Value {
    json!({"@type": "Event", "uid": "uid-review", "title": "Design review",
    "start": "2026-11-27T15:00:00", "timeZone": "Europe/Berlin", "duration": "PT1H",
    "organizer": "mailto:lan@example.test",
    "participants": {
        "o": {"@type": "Participant", "name": "Lan Nguyen", "email": "lan@example.test",
              "roles": {"owner": true}},
        "me": {"@type": "Participant", "email": "alice@example.test",
               "roles": {"attendee": true}, "participationStatus": me,
               "expectReply": true},
        "x": {"@type": "Participant", "email": "minh@example.test",
              "roles": {"attendee": true}, "participationStatus": other}
    }})
}

impl Env {
    fn refused(&self) -> Vec<refused::RefusedView> {
        refused::list(&self.store, self.account).unwrap()
    }

    /// Syncs the meeting from the server and answers it as the user.
    fn answer(&self, status: &str) -> ObjectId {
        let id = self
            .objects(PimKind::Calendar)
            .iter()
            .find(|o| o.uid == "uid-review")
            .unwrap()
            .id;
        let body = self.store.object(id).unwrap().unwrap().effective();
        let status = match status {
            "accepted" => pim::event::ParticipationStatus::Accepted,
            "tentative" => pim::event::ParticipationStatus::Tentative,
            _ => pim::event::ParticipationStatus::Declined,
        };
        let answered = pim::edit::with_participation(&body, "me", &status).unwrap();
        ops::edit_object(&self.store, &self.clock, id, answered).unwrap();
        id
    }

    fn refuse_next(&self, kind: &str) {
        self.server
            .fail_writes
            .borrow_mut()
            .push(MailError::Rejected(kind.into()));
    }
}

#[test]
fn a_refused_save_is_listed_with_its_reason_until_dismissed() {
    let e = env();
    e.server.put(
        PimKind::Calendar,
        "x",
        event("Supplier visit", "2026-11-25T10:00:00"),
    );
    e.sync(PimKind::Calendar);
    let id = e.objects(PimKind::Calendar)[0].id;
    let mut edited = e.store.object(id).unwrap().unwrap().effective();
    edited.insert("title".into(), json!("Supplier visit moved"));
    ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
    e.refuse_next("invalidProperties");
    let r = e.run();
    assert_eq!((r.failed, r.rolled_back), (1, 1));
    let listed = e.refused();
    assert_eq!(listed.len(), 1);
    let change = &listed[0].change;
    assert_eq!(
        (change.item, change.action, change.reason),
        (
            RefusedItem::Event,
            RefusedAction::Save,
            RefusalReason::Other
        )
    );
    // Described as the user saw it before the roll-back.
    assert_eq!(change.title, "Supplier visit moved");
    assert_eq!(change.start.as_deref(), Some("2026-11-25T10:00:00"));
    assert_eq!(change.organizer, None);
    assert_eq!(change.at, 1_000_000);
    assert!(listed[0].open);
    assert_eq!(
        e.store.object(id).unwrap().unwrap().effective()["title"],
        "Supplier visit"
    );
    refused::dismiss(&e.store, e.account, change.id).unwrap();
    assert!(e.refused().is_empty());
    assert!(refused::dismiss(&e.store, e.account, change.id).is_err());
}

#[test]
fn a_refused_answer_names_the_organizer_and_goes_when_answered_again() {
    let e = env();
    e.server
        .put(PimKind::Calendar, "m", meeting("needs-action", "accepted"));
    e.sync(PimKind::Calendar);
    let id = e.answer("accepted");
    e.refuse_next("forbidden");
    e.server.calls.borrow_mut().clear();
    e.run();
    let listed = e.refused();
    assert_eq!(listed.len(), 1);
    let change = &listed[0].change;
    assert_eq!(
        (change.action, change.reason),
        (RefusedAction::Accept, RefusalReason::Permission)
    );
    assert_eq!(change.organizer.as_deref(), Some("Lan Nguyen"));
    assert_eq!(change.uid.as_deref(), Some("uid-review"));
    assert_eq!(change.object, Some(id));
    // Rolled back: the server's copy, not answered.
    let body = e.store.object(id).unwrap().unwrap().effective();
    assert_eq!(
        body["participants"]["me"]["participationStatus"],
        "needs-action"
    );
    // Not retried: only a concurrent change is.
    assert!(!e.server.calls.borrow().iter().any(|c| c.starts_with("get")));

    // An unrelated save of the same event leaves the refused answer.
    let mut edited = e.store.object(id).unwrap().unwrap().effective();
    edited.insert("description".into(), json!("Agenda"));
    ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
    e.run();
    assert_eq!(e.refused().len(), 1);
    // Answering again successfully removes it.
    e.answer("tentative");
    assert_eq!(e.run().done, 1);
    assert!(e.refused().is_empty());
}

#[test]
fn an_answer_refused_as_a_concurrent_change_is_made_again_on_the_servers_copy() {
    let e = env();
    e.server.put(
        PimKind::Calendar,
        "m",
        meeting("needs-action", "needs-action"),
    );
    e.sync(PimKind::Calendar);
    let id = e.answer("accepted");
    // Meanwhile another attendee answered and the organizer renamed it.
    let mut changed = meeting("needs-action", "declined");
    changed["title"] = json!("Design review (moved)");
    e.server.put(PimKind::Calendar, "m", changed);
    e.refuse_next(refused::CONFLICT);
    let r = e.run();
    assert_eq!((r.done, r.failed), (1, 0));
    assert!(e.refused().is_empty());
    let server = e.server.body(PimKind::Calendar, "m").unwrap();
    assert_eq!(
        server["participants"]["me"]["participationStatus"],
        "accepted"
    );
    assert!(server["participants"]["me"].get("expectReply").is_none());
    // The other attendee's answer and the new title are kept.
    assert_eq!(
        server["participants"]["x"]["participationStatus"],
        "declined"
    );
    assert_eq!(server["title"], "Design review (moved)");
    let calls = e.server.calls.borrow().clone();
    let n = calls.len();
    assert_eq!(
        calls[n - 3..],
        [
            "update [\"participants\"]",
            "get 1",
            "update [\"participants\"]"
        ]
        .map(String::from)
    );
    // The store holds the server's copy with the answer, nothing pending.
    let o = e.store.object(id).unwrap().unwrap();
    assert!(o.patch.is_empty());
    assert_eq!(
        o.server.as_ref().unwrap()["participants"]["me"]["participationStatus"],
        "accepted"
    );
    assert_eq!(o.effective()["title"], "Design review (moved)");
    assert!(
        e.store
            .operations(e.account)
            .unwrap()
            .iter()
            .all(|op| op.state != OperationState::Failed)
    );
}

#[test]
fn an_answer_refused_twice_is_reported() {
    let e = env();
    e.server.put(
        PimKind::Calendar,
        "m",
        meeting("needs-action", "needs-action"),
    );
    e.sync(PimKind::Calendar);
    let id = e.answer("declined");
    e.refuse_next(refused::CONFLICT);
    e.refuse_next(refused::CONFLICT);
    let r = e.run();
    assert_eq!((r.failed, r.rolled_back), (1, 1));
    let listed = e.refused();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].change.action, listed[0].change.reason),
        (RefusedAction::Decline, RefusalReason::Changed)
    );
    let body = e.store.object(id).unwrap().unwrap().effective();
    assert_eq!(
        body["participants"]["me"]["participationStatus"],
        "needs-action"
    );
    let failed = e
        .store
        .operations(e.account)
        .unwrap()
        .into_iter()
        .filter(|op| op.state == OperationState::Failed)
        .count();
    assert_eq!(failed, 1);
}

#[test]
fn a_save_refused_as_a_concurrent_change_is_not_retried() {
    let e = env();
    e.server.put(
        PimKind::Calendar,
        "x",
        event("Board", "2027-03-05T10:00:00"),
    );
    e.sync(PimKind::Calendar);
    let id = e.objects(PimKind::Calendar)[0].id;
    let mut edited = e.store.object(id).unwrap().unwrap().effective();
    edited.insert("title".into(), json!("Board 2"));
    ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
    e.refuse_next(refused::CONFLICT);
    e.server.calls.borrow_mut().clear();
    e.run();
    assert!(!e.server.calls.borrow().iter().any(|c| c.starts_with("get")));
    assert_eq!(e.refused()[0].change.reason, RefusalReason::Changed);
}

#[test]
fn refused_creates_deletes_and_server_deletions_offer_open_only_when_the_item_is_there() {
    let e = env();
    e.server.put(
        PimKind::Calendar,
        "d",
        event("Dentist", "2026-11-26T15:00:00"),
    );
    e.server
        .put(PimKind::Calendar, "g", event("Gone", "2026-11-26T09:00:00"));
    e.sync(PimKind::Calendar);
    let cal = e.calendar();
    let objects = e.objects(PimKind::Calendar);
    let dentist = objects.iter().find(|o| o.uid == "uid-Dentist").unwrap().id;
    let gone = objects.iter().find(|o| o.uid == "uid-Gone").unwrap().id;

    // A refused create: the event goes, the record stays, without Open.
    ops::create_object(
        &e.store,
        &e.random,
        &e.clock,
        e.account,
        PimKind::Calendar,
        &[cal],
        map(event("Offsite", "2026-12-01T09:00:00")),
    )
    .unwrap();
    e.refuse_next("overQuota");
    e.run();
    // A refused delete: the event is back, with Open.
    ops::delete_object(&e.store, &e.clock, dentist).unwrap();
    e.refuse_next("forbidden");
    e.run();
    // Edited here, deleted on the server meanwhile.
    e.server.remove(PimKind::Calendar, "g");
    let mut edited = e.store.object(gone).unwrap().unwrap().effective();
    edited.insert("title".into(), json!("Too late"));
    ops::edit_object(&e.store, &e.clock, gone, edited).unwrap();
    e.run();
    assert!(e.store.object(gone).unwrap().is_none());

    let listed = e.refused();
    let summary: Vec<_> = listed
        .iter()
        .map(|v| {
            (
                v.change.action,
                v.change.title.as_str(),
                v.change.reason,
                v.open,
            )
        })
        .collect();
    assert_eq!(
        summary,
        [
            (RefusedAction::Save, "Too late", RefusalReason::Gone, false),
            (
                RefusedAction::Delete,
                "Dentist",
                RefusalReason::Permission,
                true
            ),
            (RefusedAction::Create, "Offsite", RefusalReason::Full, false),
        ]
    );
    // Deleting the event successfully removes what was refused about it.
    ops::delete_object(&e.store, &e.clock, dentist).unwrap();
    e.run();
    assert_eq!(e.refused().len(), 2);
}

#[test]
fn a_refused_colour_is_listed_without_open_and_goes_when_made_again() {
    let e = env();
    e.sync(PimKind::Calendar);
    let id = e.calendar();
    ops::set_collection_color(&e.store, &e.clock, id, "#be185d").unwrap();
    e.refuse_next("forbidden");
    e.run();
    let listed = e.refused();
    assert_eq!(listed.len(), 1);
    let c = &listed[0].change;
    assert_eq!(
        (c.item, c.action, c.reason, c.collection, listed[0].open),
        (
            RefusedItem::Calendar,
            RefusedAction::Colour,
            RefusalReason::Permission,
            Some(id),
            false
        )
    );
    assert_eq!(c.title, "Default calendar");
    ops::set_collection_color(&e.store, &e.clock, id, "#0f766e").unwrap();
    e.run();
    assert!(e.refused().is_empty());
}

#[test]
fn refused_changes_survive_reopening_the_store() {
    let dir = std::env::temp_dir().join(format!(
        "nomailer-ux87-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.sqlite");
    let account;
    {
        let store = SqliteStore::open(&path).unwrap();
        account = store
            .create_account(&NewAccount {
                name: "Test".into(),
                session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
                username: "alice@example.test".into(),
            })
            .unwrap();
        store
            .add_refused_change(&refused::RefusedChange {
                id: refused::RefusedId(0),
                account,
                at: 5,
                item: RefusedItem::Contact,
                action: RefusedAction::Save,
                object: Some(ObjectId(4)),
                collection: None,
                uid: Some("uid-card".into()),
                title: "Harbor Supplies Billing".into(),
                start: None,
                organizer: None,
                reason: RefusalReason::Permission,
            })
            .unwrap();
    }
    let store = SqliteStore::open(&path).unwrap();
    let listed = refused::list(&store, account).unwrap();
    assert_eq!(listed.len(), 1);
    assert_eq!(listed[0].change.title, "Harbor Supplies Billing");
    // The object is not stored here, so it cannot be opened.
    assert!(!listed[0].open);
    drop(store);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_save_that_writes_nothing_keeps_the_refusal() {
    // A second save queued while the first was in flight runs after the
    // roll-back with nothing left to write: it must not count as the change
    // made again (card ux-87).
    let e = env();
    e.server.put(
        PimKind::Calendar,
        "x",
        event("Supplier visit", "2026-11-25T10:00:00"),
    );
    e.sync(PimKind::Calendar);
    let id = e.objects(PimKind::Calendar)[0].id;
    let mut edited = e.store.object(id).unwrap().unwrap().effective();
    edited.insert("title".into(), json!("Supplier visit moved"));
    ops::edit_object(&e.store, &e.clock, id, edited).unwrap();
    e.refuse_next("forbidden");
    let r = e.run();
    assert_eq!((r.failed, r.rolled_back), (1, 1));
    assert_eq!(e.refused().len(), 1);
    let unchanged = e.store.object(id).unwrap().unwrap().effective();
    ops::edit_object(&e.store, &e.clock, id, unchanged).unwrap();
    e.run();
    assert_eq!(e.refused().len(), 1);
}

#[test]
fn a_decline_or_delete_of_an_item_gone_on_the_server_records_nothing() {
    // The user wanted the meeting or the event gone, and it is: done, not
    // refused (card ux-87). An accept of a gone meeting is still reported.
    let e = env();
    e.server
        .put(PimKind::Calendar, "m", meeting("needs-action", "accepted"));
    e.server.put(
        PimKind::Calendar,
        "x",
        event("Dentist", "2026-11-26T09:00:00"),
    );
    e.sync(PimKind::Calendar);
    let objects = e.objects(PimKind::Calendar);
    let meeting_id = objects.iter().find(|o| o.uid == "uid-review").unwrap().id;
    let dentist = objects.iter().find(|o| o.uid == "uid-Dentist").unwrap().id;
    e.answer("declined");
    ops::delete_object(&e.store, &e.clock, dentist).unwrap();
    e.server.remove(PimKind::Calendar, "m");
    e.server.remove(PimKind::Calendar, "x");
    let r = e.run();
    assert_eq!((r.failed, r.rolled_back), (0, 0));
    assert!(e.refused().is_empty());
    assert!(e.store.object(meeting_id).unwrap().is_none());
    assert!(e.store.object(dentist).unwrap().is_none());

    e.server
        .put(PimKind::Calendar, "m2", meeting("needs-action", "accepted"));
    e.sync(PimKind::Calendar);
    e.answer("accepted");
    e.server.remove(PimKind::Calendar, "m2");
    e.run();
    let listed = e.refused();
    assert_eq!(listed.len(), 1);
    assert_eq!(
        (listed[0].change.action, listed[0].change.reason),
        (RefusedAction::Accept, RefusalReason::Gone)
    );
}
