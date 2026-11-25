//! Calendars and contacts end to end against a JMAP test server (P3),
//! through the shell's real HTTP client, the core's sync engine and queue
//! and an in-memory SQLite store. Ignored by default; needs the same
//! variables as `dev_server_test`.
//!
//! Creates, reads, changes and deletes one recurring event with an
//! exception and one contact card, tagged with a random word, and checks
//! the core's expansion against the server's. Writes never ask the server
//! to send scheduling messages; the only participant is the test account.
//! Everything created is deleted at the end, also when a step fails. A
//! second test checks the edits the calendar UI makes.

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::pim::{PimBackend, PimKind, RemoteObjectId};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::edit::{self, Choice, EventChanges, Repeat};
use nomailer_core::pim::event::{self, ParticipationStatus};
use nomailer_core::pim::{self, ObjectId, PimStore, ops, sync};
use nomailer_core::shell::{Clock, Random, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, Value, json};

use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

struct Env {
    backend: JmapMailBackend<ReqwestHttp>,
    store: SqliteStore,
    account: AccountId,
    me: String,
    tag: String,
    /// Kind and uid of every object created, for the clean-up.
    created: Vec<(PimKind, String)>,
    /// Server ids of calendars created, for the clean-up.
    calendars: Vec<String>,
}

impl Env {
    async fn sync(&mut self, kind: PimKind) -> sync::PimSyncReport {
        sync::sync_kind(&mut self.backend, &self.store, self.account, kind)
            .await
            .unwrap()
    }

    async fn run(&mut self) {
        let report = ops::run_due(&mut self.backend, &self.store, &SystemClock, self.account)
            .await
            .unwrap();
        assert_eq!(
            (report.failed, report.deferred),
            (0, 0),
            "{:?}",
            self.store.operations(self.account).unwrap()
        );
    }

    fn tagged(&self, kind: PimKind) -> Vec<pim::StoredObject> {
        self.store
            .objects(self.account, kind, None)
            .unwrap()
            .into_iter()
            .filter(|o| {
                let body = Value::Object(o.effective()).to_string();
                body.contains(&self.tag)
            })
            .collect()
    }

    /// The server's body of one object, by a raw call.
    async fn on_server(&self, kind: PimKind, id: &RemoteObjectId) -> Option<Map<String, Value>> {
        let (method, cap) = match kind {
            PimKind::Calendar => ("CalendarEvent/get", "urn:ietf:params:jmap:calendars"),
            PimKind::Contacts => ("ContactCard/get", "urn:ietf:params:jmap:contacts"),
        };
        let account = self.backend.client().session().account_id.clone();
        let r = self
            .backend
            .client()
            .call_using(
                &[cap],
                &[(method, json!({ "accountId": account, "ids": [id.0] }))],
            )
            .await
            .unwrap();
        r[0].as_ref().unwrap()["list"]
            .as_array()
            .unwrap()
            .first()
            .and_then(|v| v.as_object().cloned())
    }

    /// Recurrence ids of the server's own expansion over a window.
    async fn server_occurrences(&self, after: &str, before: &str) -> Vec<String> {
        let account = self.backend.client().session().account_id.clone();
        let r = self
            .backend
            .client()
            .call_using(
                &["urn:ietf:params:jmap:calendars"],
                &[
                    (
                        "CalendarEvent/query",
                        json!({ "accountId": account, "expandRecurrences": true,
                                "filter": { "after": after, "before": before } }),
                    ),
                    (
                        "CalendarEvent/get",
                        json!({ "accountId": account, "properties": ["title", "recurrenceId", "baseEventId"],
                                "#ids": { "resultOf": "0", "name": "CalendarEvent/query", "path": "/ids" } }),
                    ),
                ],
            )
            .await
            .unwrap();
        let mut ids: Vec<String> = r[1].as_ref().unwrap()["list"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["title"].as_str().is_some_and(|t| t.contains(&self.tag)))
            .filter_map(|e| e["recurrenceId"].as_str().map(str::to_owned))
            .collect();
        ids.sort();
        ids
    }

    /// Destroys on the server every object this test created, found by
    /// its `uid` (the reference server's `text` filter did not find fresh
    /// objects by a word of their title, checked 2026-11-21).
    async fn clean_up(&mut self) {
        let mut uids: Vec<(PimKind, String)> = Vec::new();
        for kind in [PimKind::Calendar, PimKind::Contacts] {
            for o in self.store.objects(self.account, kind, None).unwrap() {
                uids.push((kind, o.uid));
            }
        }
        uids.extend(self.created.iter().cloned());
        for (kind, uid) in uids {
            if let Ok(Some(id)) = self.backend.find_object(kind, &uid).await {
                let _ = self.backend.destroy_object(kind, &id, false).await;
            }
        }
        if !self.calendars.is_empty() {
            let account = self.backend.client().session().account_id.clone();
            let _ = self
                .backend
                .client()
                .call_using(
                    &["urn:ietf:params:jmap:calendars"],
                    &[(
                        "Calendar/set",
                        json!({ "accountId": account, "destroy": self.calendars,
                                "onDestroyRemoveEvents": true }),
                    )],
                )
                .await;
        }
    }
}

fn map(v: Value) -> Map<String, Value> {
    v.as_object().unwrap().clone()
}

async fn steps(env: &mut Env) {
    let tag = env.tag.clone();
    let first = env.sync(PimKind::Calendar).await;
    assert!(first.supported);
    let calendar = env
        .store
        .collections(env.account, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.is_default)
        .unwrap()
        .id;

    // Create a weekly event with one moved and one excluded occurrence.
    let id: ObjectId = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Calendar,
        &[calendar],
        map(json!({
            "title": format!("nomailer test {tag}"),
            "start": "2027-03-08T09:30:00", "timeZone": "America/New_York", "duration": "PT45M",
            "recurrenceRule": {"@type": "RecurrenceRule", "frequency": "weekly", "count": 6},
            "recurrenceOverrides": {
                "2027-03-15T09:30:00": {"start": "2027-03-15T11:00:00"},
                "2027-03-22T09:30:00": {"excluded": true}
            },
            "participants": {"me": {"@type": "Participant", "email": env.me,
                                    "roles": {"owner": true, "attendee": true},
                                    "participationStatus": "accepted"}},
            "alerts": {"a1": {"@type": "Alert", "trigger": {"@type": "OffsetTrigger", "offset": "-PT15M"}}}
        })),
    )
    .unwrap();
    let uid = env.store.object(id).unwrap().unwrap().uid;
    env.created.push((PimKind::Calendar, uid));
    env.run().await;
    let remote = env.store.object(id).unwrap().unwrap().remote_id.unwrap();
    let server = env.on_server(PimKind::Calendar, &remote).await.unwrap();
    assert!(server["title"].as_str().unwrap().contains(&tag));
    assert!(server["recurrenceOverrides"]["2027-03-22T09:30:00"]["excluded"] == json!(true));

    // Read: a sync stores it once, and the core's occurrences match the
    // server's expansion.
    let r = env.sync(PimKind::Calendar).await;
    assert!(!r.full);
    assert_eq!(env.tagged(PimKind::Calendar).len(), 1);
    let window = (1_803_859_200, 1_809_129_600); // 2027-03-01 to 2027-05-01 UTC
    let mine: Vec<String> = pim::occurrences(&env.store, env.account, window.0, window.1, "UTC")
        .unwrap()
        .into_iter()
        .filter(|o| o.object == id)
        .filter_map(|o| o.instance.recurrence_id)
        .collect();
    let theirs = env
        .server_occurrences("2027-03-01T00:00:00Z", "2027-05-01T00:00:00Z")
        .await;
    assert_eq!(mine.len(), 5);
    let mut sorted = mine.clone();
    sorted.sort();
    assert_eq!(sorted, theirs);

    // Update: rename, and exclude one more occurrence.
    let mut edited = env.store.object(id).unwrap().unwrap().effective();
    edited.insert("title".into(), json!(format!("nomailer renamed {tag}")));
    edited["recurrenceOverrides"]
        .as_object_mut()
        .unwrap()
        .insert("2027-04-05T09:30:00".into(), json!({"excluded": true}));
    ops::edit_object(&env.store, &SystemClock, id, edited).unwrap();
    env.run().await;
    let server = env.on_server(PimKind::Calendar, &remote).await.unwrap();
    assert!(
        server["title"]
            .as_str()
            .unwrap()
            .starts_with("nomailer renamed")
    );
    let theirs = env
        .server_occurrences("2027-03-01T00:00:00Z", "2027-05-01T00:00:00Z")
        .await;
    assert_eq!(theirs.len(), 4);

    // Changes made by another client arrive with an incremental sync.
    let account = env.backend.client().session().account_id.clone();
    env.backend
        .client()
        .call_using(
            &["urn:ietf:params:jmap:calendars"],
            &[(
                "CalendarEvent/set",
                json!({ "accountId": account, "sendSchedulingMessages": false,
                        "update": { remote.0.as_str(): { "description": format!("from elsewhere {tag}") } } }),
            )],
        )
        .await
        .unwrap();
    let r = env.sync(PimKind::Calendar).await;
    assert!(!r.full && r.stored >= 1);
    let o = env.store.object(id).unwrap().unwrap();
    assert!(
        o.effective()["description"]
            .as_str()
            .unwrap()
            .starts_with("from elsewhere")
    );

    // A contact card: create, read, update.
    env.sync(PimKind::Contacts).await;
    let book = env
        .store
        .collections(env.account, PimKind::Contacts)
        .unwrap()
        .into_iter()
        .find(|c| c.is_default)
        .unwrap()
        .id;
    let card = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Contacts,
        &[book],
        map(json!({"name": {"full": format!("Test Contact {tag}")},
                   "emails": {"e1": {"address": "contact@example.test"}}})),
    )
    .unwrap();
    let uid = env.store.object(card).unwrap().unwrap().uid;
    env.created.push((PimKind::Contacts, uid));
    env.run().await;
    let card_remote = env.store.object(card).unwrap().unwrap().remote_id.unwrap();
    assert!(
        env.on_server(PimKind::Contacts, &card_remote)
            .await
            .is_some()
    );
    env.sync(PimKind::Contacts).await;
    assert_eq!(env.tagged(PimKind::Contacts).len(), 1);
    let found = pim::search_contacts(&env.store, env.account, &tag, 5).unwrap();
    assert_eq!(found.len(), 1);
    let mut edited = env.store.object(card).unwrap().unwrap().effective();
    edited.insert(
        "name".into(),
        json!({"full": format!("Renamed Contact {tag}")}),
    );
    ops::edit_object(&env.store, &SystemClock, card, edited).unwrap();
    env.run().await;
    let server = env
        .on_server(PimKind::Contacts, &card_remote)
        .await
        .unwrap();
    assert!(
        server["name"]["full"]
            .as_str()
            .unwrap()
            .starts_with("Renamed")
    );

    // Delete both.
    ops::delete_object(&env.store, &SystemClock, id).unwrap();
    ops::delete_object(&env.store, &SystemClock, card).unwrap();
    env.run().await;
    assert!(env.on_server(PimKind::Calendar, &remote).await.is_none());
    assert!(
        env.on_server(PimKind::Contacts, &card_remote)
            .await
            .is_none()
    );
    env.sync(PimKind::Calendar).await;
    env.sync(PimKind::Contacts).await;
    assert!(env.tagged(PimKind::Calendar).is_empty());
    assert!(env.tagged(PimKind::Contacts).is_empty());
}

fn changes(tag: &str, start: &str, end: &str) -> EventChanges {
    EventChanges {
        title: format!("nomailer edits {tag}"),
        description: None,
        location: Some("Room 1".into()),
        start: start.into(),
        end: end.into(),
        time_zone: Some("Europe/Paris".into()),
        all_day: false,
        repeat: Choice::Keep,
        reminder_minutes: Choice::Keep,
        categories: None,
        show_as: None,
        private: None,
    }
}

async fn edit_steps(env: &mut Env) {
    let tag = env.tag.clone();
    env.sync(PimKind::Calendar).await;
    let calendar = env
        .store
        .collections(env.account, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.is_default && c.may_write)
        .unwrap()
        .id;
    let window = ("2027-05-01T00:00:00Z", "2027-07-01T00:00:00Z");

    // A weekly series of six with a reminder, as the editor creates it.
    let mut c = changes(&tag, "2027-05-03T09:00:00", "2027-05-03T09:30:00");
    c.repeat = Choice::Set(Some(Repeat {
        frequency: "weekly".into(),
        interval: 1,
        by_day: vec!["mo".into()],
        until: None,
        count: Some(6),
    }));
    c.reminder_minutes = Choice::Set(Some(15));
    let id = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Calendar,
        &[calendar],
        edit::new_event(&c).unwrap(),
    )
    .unwrap();
    env.created.push((
        PimKind::Calendar,
        env.store.object(id).unwrap().unwrap().uid,
    ));
    env.run().await;
    let remote = env.store.object(id).unwrap().unwrap().remote_id.unwrap();
    let server = env.on_server(PimKind::Calendar, &remote).await.unwrap();
    assert_eq!(server["recurrenceRule"]["count"], json!(6));
    assert_eq!(server["alerts"].as_object().unwrap().len(), 1);
    assert_eq!(env.server_occurrences(window.0, window.1).await.len(), 6);

    // One occurrence changed (title and time), another moved by an hour.
    let series = env.store.object(id).unwrap().unwrap().effective();
    let mut one = changes(&tag, "2027-05-10T10:00:00", "2027-05-10T10:45:00");
    one.title = format!("nomailer edits once {tag}");
    let series = edit::apply_to_occurrence(&series, "2027-05-10T09:00:00", &one).unwrap();
    let fields = edit::fields(&event::occurrence_body(&series, "2027-05-17T09:00:00"));
    let series =
        edit::apply_to_occurrence(&series, "2027-05-17T09:00:00", &edit::moved(&fields, 3600))
            .unwrap();
    // And one excluded.
    let series = edit::exclude_occurrence(&series, "2027-05-24T09:00:00");
    ops::edit_object(&env.store, &SystemClock, id, series).unwrap();
    env.run().await;
    let server = env.on_server(PimKind::Calendar, &remote).await.unwrap();
    let overrides = &server["recurrenceOverrides"];
    assert_eq!(
        overrides["2027-05-10T09:00:00"]["start"],
        json!("2027-05-10T10:00:00")
    );
    assert_eq!(
        overrides["2027-05-17T09:00:00"]["start"],
        json!("2027-05-17T10:00:00")
    );
    assert_eq!(overrides["2027-05-24T09:00:00"]["excluded"], json!(true));
    // The core's expansion matches the server's.
    env.sync(PimKind::Calendar).await;
    let (from, until) = (1_809_216_000, 1_814_486_400); // 2027-05-02 to 2027-07-02 UTC
    let mine: Vec<pim::event::Occurrence> =
        pim::occurrences(&env.store, env.account, from, until, "UTC")
            .unwrap()
            .into_iter()
            .filter(|o| o.object == id)
            .collect();
    let mut ids: Vec<String> = mine
        .iter()
        .filter_map(|o| o.instance.recurrence_id.clone())
        .collect();
    ids.sort();
    assert_eq!(ids, env.server_occurrences(window.0, window.1).await);
    assert_eq!(ids.len(), 5);
    let moved = mine
        .iter()
        .find(|o| o.instance.recurrence_id.as_deref() == Some("2027-05-17T09:00:00"))
        .unwrap();
    // 10:00 in Paris (UTC+2 in May) is 08:00 UTC.
    assert_eq!(moved.instance.start, 1_810_540_800);

    // This and following, from 2027-05-31: the first half ends before it,
    // the second is a new series of the two left.
    let series = env.store.object(id).unwrap().unwrap().effective();
    let mut following = changes(&tag, "2027-05-31T14:00:00", "2027-05-31T14:30:00");
    following.title = format!("nomailer edits later {tag}");
    let (first, second) = edit::split(&series, "2027-05-31T09:00:00", &following).unwrap();
    let new_id = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Calendar,
        &[calendar],
        second,
    )
    .unwrap();
    env.created.push((
        PimKind::Calendar,
        env.store.object(new_id).unwrap().unwrap().uid,
    ));
    ops::edit_object(&env.store, &SystemClock, id, first.unwrap()).unwrap();
    env.run().await;
    let new_remote = env
        .store
        .object(new_id)
        .unwrap()
        .unwrap()
        .remote_id
        .unwrap();
    let server_new = env.on_server(PimKind::Calendar, &new_remote).await.unwrap();
    assert_eq!(server_new["recurrenceRule"]["count"], json!(2));
    assert_eq!(server_new["start"], json!("2027-05-31T14:00:00"));
    let server = env.on_server(PimKind::Calendar, &remote).await.unwrap();
    assert_eq!(
        server["recurrenceRule"]["until"],
        json!("2027-05-31T08:59:59")
    );
    // 4 occurrences of the first half (one excluded leaves 3) and 2 of the second.
    assert_eq!(env.server_occurrences(window.0, window.1).await.len(), 5);

    // An invitation answered: stored with its own uid and the user's answer.
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\nMETHOD:REQUEST\r\n\
         BEGIN:VEVENT\r\nUID:nomailer-invite-{tag}@example.test\r\nDTSTAMP:20270101T000000Z\r\n\
         DTSTART;TZID=Europe/Paris:20270607T140000\r\nDTEND;TZID=Europe/Paris:20270607T150000\r\n\
         SUMMARY:nomailer invite {tag}\r\nORGANIZER;CN=Organizer:mailto:organizer@example.test\r\n\
         ATTENDEE;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:{me}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n",
        me = env.me
    );
    let invitation = pim::invite::parse(ics.as_bytes()).unwrap();
    let key = edit::my_participant(&invitation.body, std::slice::from_ref(&env.me)).unwrap();
    let body =
        edit::with_participation(&invitation.body, &key, &ParticipationStatus::Tentative).unwrap();
    let invited = ops::add_received_object(
        &env.store,
        &SystemClock,
        env.account,
        PimKind::Calendar,
        &[calendar],
        body,
    )
    .unwrap();
    env.created.push((
        PimKind::Calendar,
        format!("nomailer-invite-{tag}@example.test"),
    ));
    env.run().await;
    let invited_remote = env
        .store
        .object(invited)
        .unwrap()
        .unwrap()
        .remote_id
        .unwrap();
    let server = env
        .on_server(PimKind::Calendar, &invited_remote)
        .await
        .unwrap();
    assert_eq!(
        server["uid"],
        json!(format!("nomailer-invite-{tag}@example.test"))
    );
    let me_on_server = server["participants"]
        .as_object()
        .unwrap()
        .values()
        .find(|p| p["participationStatus"].is_string() && p.to_string().contains(&env.me))
        .unwrap();
    assert_eq!(me_on_server["participationStatus"], json!("tentative"));

    // Delete everything through the queue.
    for o in [id, new_id, invited] {
        ops::delete_object(&env.store, &SystemClock, o).unwrap();
    }
    env.run().await;
    for r in [&remote, &new_remote, &invited_remote] {
        assert!(env.on_server(PimKind::Calendar, r).await.is_none());
    }
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_calendar_and_contacts() {
    with_env(Steps::Core);
}

/// The calendar UI's edits (P3): a series with a reminder, one occurrence
/// changed and one moved, one excluded, "this and following" as a split,
/// and an invitation answered, each checked on the server.
#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_calendar_edits() {
    with_env(Steps::Edits);
}

/// Calendar colours and reminders (P3): a colour chosen for a calendar this
/// test creates reaches the server through the queue and survives a sync,
/// and an event with an alert that has just come due is found by the core,
/// dismissed and snoozed. The test creates its own calendar, so the
/// account's calendars keep their colours; everything is deleted afterwards.
#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_calendar_extras() {
    with_env(Steps::Extras);
}

enum Steps {
    Core,
    Edits,
    Extras,
}

/// The colour the server holds for a calendar, by a raw call.
async fn server_color(env: &Env, server_id: &str) -> Value {
    let account = env.backend.client().session().account_id.clone();
    let r = env
        .backend
        .client()
        .call_using(
            &["urn:ietf:params:jmap:calendars"],
            &[(
                "Calendar/get",
                json!({ "accountId": account, "ids": [server_id], "properties": ["color"] }),
            )],
        )
        .await
        .unwrap();
    r[0].as_ref().unwrap()["list"][0]["color"].clone()
}

async fn extras_steps(env: &mut Env) {
    let tag = env.tag.clone();
    let account = env.backend.client().session().account_id.clone();
    // A calendar of the test's own, without a colour.
    let created = env
        .backend
        .client()
        .call_using(
            &["urn:ietf:params:jmap:calendars"],
            &[(
                "Calendar/set",
                json!({ "accountId": account,
                        "create": { "c": { "name": format!("nomailer extras {tag}") } } }),
            )],
        )
        .await
        .unwrap();
    let server_id = created[0].as_ref().unwrap()["created"]["c"]["id"]
        .as_str()
        .unwrap()
        .to_owned();
    env.calendars.push(server_id.clone());
    env.sync(PimKind::Calendar).await;
    let own = env
        .store
        .collections(env.account, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.remote_id.0 == server_id)
        .unwrap();
    assert_eq!(own.effective_color(), None);

    // Colour: shown at once, sent by the queue, kept by a sync.
    ops::set_collection_color(&env.store, &SystemClock, own.id, "#E11D48").unwrap();
    let c = env.store.collection(own.id).unwrap().unwrap();
    assert_eq!(c.effective_color(), Some("#e11d48"));
    assert_eq!(c.color, None);
    env.run().await;
    assert_eq!(server_color(env, &server_id).await, json!("#e11d48"));
    env.sync(PimKind::Calendar).await;
    let c = env.store.collection(own.id).unwrap().unwrap();
    assert_eq!(
        (c.color.as_deref(), c.pending_color),
        (Some("#e11d48"), None)
    );

    // Reminders: an event that starts in five minutes with a 15-minute alert.
    let now = SystemClock.now_unix_millis().div_euclid(1000);
    let start = edit::civil_text(now + 300);
    let end = edit::civil_text(now + 1800);
    let mut c = changes(&tag, &start, &end);
    c.time_zone = Some("UTC".into());
    c.reminder_minutes = Choice::Set(Some(15));
    let id = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Calendar,
        &[own.id],
        edit::new_event(&c).unwrap(),
    )
    .unwrap();
    env.run().await;
    env.sync(PimKind::Calendar).await;
    let due = |env: &Env| {
        pim::reminders::due(&env.store, &SystemClock, env.account, "UTC")
            .unwrap()
            .into_iter()
            .filter(|r| r.title.contains(&env.tag))
            .collect::<Vec<_>>()
    };
    let list = due(env);
    assert_eq!(list.len(), 1, "{list:?}");
    assert_eq!(list[0].key.object, id);
    assert_eq!(list[0].start, now + 300);
    assert_eq!(list[0].fire_at, now + 300 - 900);
    // Snoozed for an hour: gone; dismissed: gone for good.
    pim::reminders::snooze(&env.store, &list[0].key, list[0].fire_at, now + 3600).unwrap();
    assert!(due(env).is_empty());
    pim::reminders::dismiss(&env.store, &list[0].key, list[0].fire_at).unwrap();
    assert!(due(env).is_empty());

    // A refused colour comes back as the server's: the account's own
    // read-only calendars are not touched, so this only checks the guard.
    assert!(ops::set_collection_color(&env.store, &SystemClock, own.id, "pink").is_err());
}

fn with_env(which: Steps) {
    let url = var("NOMAILER_DEV_URL");
    let credentials = Credentials {
        username: var("NOMAILER_DEV_USER"),
        password: var("NOMAILER_DEV_PASSWORD"),
    };
    tauri::async_runtime::block_on(async {
        let http = ReqwestHttp::new().unwrap();
        let backend = JmapMailBackend::connect(http, &url, &credentials)
            .await
            .unwrap();
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "dev".into(),
                session_url: url.clone(),
                username: credentials.username.clone(),
            })
            .unwrap();
        let mut tag = [0u8; 6];
        OsRandom.fill_bytes(&mut tag);
        let tag: String = tag.iter().map(|b| format!("{b:02x}")).collect();
        let mut env = Env {
            backend,
            store,
            account,
            me: credentials.username.clone(),
            tag: format!("t{tag}"),
            created: Vec::new(),
            calendars: Vec::new(),
        };
        let outcome = match which {
            Steps::Core => futures_catch(steps(&mut env)).await,
            Steps::Edits => futures_catch(edit_steps(&mut env)).await,
            Steps::Extras => futures_catch(extras_steps(&mut env)).await,
        };
        env.clean_up().await;
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
}

/// Runs a future and catches a panic in it, so the clean-up still runs.
async fn futures_catch<F: std::future::Future<Output = ()>>(
    future: F,
) -> Result<(), Box<dyn std::any::Any + Send>> {
    let mut future = std::pin::pin!(future);
    std::future::poll_fn(move |cx| {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| future.as_mut().poll(cx))) {
            Ok(std::task::Poll::Ready(())) => std::task::Poll::Ready(Ok(())),
            Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    })
    .await
}
