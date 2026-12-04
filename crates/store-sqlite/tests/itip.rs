//! Invitations of a calendar account whose server sends none, sent as iMIP
//! through the paired mail account's queue (card p5-15, D83,
//! "Scheduling"): the drafts `itip::queue_organizer` queues on the SQLite
//! store, their recipients, identity and `text/calendar` part. Synthetic
//! addresses on `example.test`.

// Test helpers may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::Cell;
use std::time::Duration;

use nomailer_core::backend::submit::{RemoteIdentity, RemoteIdentityId};
use nomailer_core::model::{DraftStatus, NewAccount};
use nomailer_core::pim::itip;
use nomailer_core::shell::{Clock, Random, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, Value, json};

struct TestClock(Cell<i64>);

impl Clock for TestClock {
    fn now_unix_millis(&self) -> i64 {
        self.0.get()
    }
    async fn sleep(&self, _: Duration) {}
}

struct Counter(Cell<u8>);

impl Random for Counter {
    fn fill_bytes(&self, buf: &mut [u8]) {
        self.0.set(self.0.get().wrapping_add(1));
        buf.fill(self.0.get());
    }
}

fn map(v: Value) -> Map<String, Value> {
    match v {
        Value::Object(m) => m,
        _ => panic!("not an object"),
    }
}

fn meeting() -> Map<String, Value> {
    map(json!({
        "@type": "Event", "uid": "synthetic-review@example.test", "sequence": 0,
        "title": "Synthetic review",
        "start": "2027-01-15T09:00:00", "timeZone": "Asia/Ho_Chi_Minh", "duration": "PT1H",
        "organizerCalendarAddress": "mailto:me@home.example.test",
        "participants": {
            "o": {"@type": "Participant", "name": "Me", "sendTo": {"imip": "mailto:me@home.example.test"}, "roles": {"owner": true, "attendee": true}, "participationStatus": "accepted"},
            "a": {"@type": "Participant", "name": "Ann", "sendTo": {"imip": "mailto:ann@example.test"}, "roles": {"attendee": true}, "participationStatus": "needs-action", "expectReply": true},
            "b": {"@type": "Participant", "sendTo": {"imip": "mailto:bo@example.test"}, "roles": {"attendee": true}, "participationStatus": "needs-action"}
        }
    }))
}

fn setup() -> (SqliteStore, nomailer_core::model::AccountId) {
    let store = SqliteStore::open_in_memory().unwrap();
    let mail = store
        .create_account(&NewAccount {
            name: "Personal".into(),
            session_url: "imaps://imap.example.test".into(),
            username: "me@home.example.test".into(),
        })
        .unwrap();
    store
        .replace_identities(
            mail,
            &[
                RemoteIdentity {
                    id: RemoteIdentityId("1".into()),
                    name: Some("Other".into()),
                    email: "other@home.example.test".into(),
                    text_signature: String::new(),
                    html_signature: String::new(),
                },
                RemoteIdentity {
                    id: RemoteIdentityId("2".into()),
                    name: Some("Me".into()),
                    email: "me@home.example.test".into(),
                    text_signature: String::new(),
                    html_signature: String::new(),
                },
            ],
        )
        .unwrap();
    (store, mail)
}

#[test]
fn invitations_updates_and_cancellations_wait_in_the_mail_queue() {
    let (store, mail) = setup();
    let clock = TestClock(Cell::new(1_800_000_000_000));
    let random = Counter(Cell::new(0));
    let me = store
        .identities(mail)
        .unwrap()
        .into_iter()
        .find(|i| i.email == "me@home.example.test")
        .unwrap();

    // A new meeting: one invitation to both attendees, from the
    // organizer's identity, not the account's first.
    let drafts =
        itip::queue_organizer(&store, &random, &clock, mail, None, Some(&meeting())).unwrap();
    assert_eq!(drafts.len(), 1);
    let d = store.draft(drafts[0]).unwrap().unwrap();
    assert_eq!(d.account, mail);
    assert_eq!(d.status, DraftStatus::Sending);
    assert_eq!(d.content.identity, Some(me.id));
    assert_eq!(d.content.subject, "Invitation: Synthetic review");
    let to: Vec<&str> = d.content.to.iter().map(|a| a.email.as_str()).collect();
    assert_eq!(to, ["ann@example.test", "bo@example.test"]);
    let parts = store.draft_attachments(drafts[0]).unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(
        parts[0].content_type,
        "text/calendar; method=REQUEST; charset=utf-8"
    );
    let ics =
        String::from_utf8(store.draft_attachment_data(parts[0].id).unwrap().unwrap()).unwrap();
    assert!(ics.contains("\r\nMETHOD:REQUEST\r\n"));
    assert!(ics.contains("UID:synthetic-review@example.test"));
    assert!(ics.contains("BEGIN:VTIMEZONE"), "the zone travels with it");
    assert!(!ics.contains("SCHEDULE-AGENT"));

    // Bo is removed and the time changes: an update to Ann, a
    // cancellation to Bo, both with the next sequence.
    let mut after = meeting();
    after["participants"].as_object_mut().unwrap().remove("b");
    after.insert("start".into(), json!("2027-01-15T10:00:00"));
    let after = itip::next_sequence(Some(&meeting()), &after);
    let drafts = itip::queue_organizer(
        &store,
        &random,
        &clock,
        mail,
        Some(&meeting()),
        Some(&after),
    )
    .unwrap();
    let subjects: Vec<String> = drafts
        .iter()
        .map(|d| store.draft(*d).unwrap().unwrap().content.subject)
        .collect();
    assert_eq!(
        subjects,
        [
            "Updated invitation: Synthetic review",
            "Cancelled: Synthetic review"
        ]
    );
    let cancel = store.draft_attachments(drafts[1]).unwrap();
    assert_eq!(
        cancel[0].content_type,
        "text/calendar; method=CANCEL; charset=utf-8"
    );
    let ics =
        String::from_utf8(store.draft_attachment_data(cancel[0].id).unwrap().unwrap()).unwrap();
    assert!(ics.contains("SEQUENCE:1"));
    assert!(ics.contains("STATUS:CANCELLED"));
    // Every message waits in the queue as ordinary mail.
    let due = store.due_operations(i64::MAX).unwrap();
    assert_eq!(due.iter().filter(|o| o.account == mail).count(), 3);
}

#[test]
fn without_an_identity_for_the_organizer_nothing_is_queued() {
    let (store, mail) = setup();
    let clock = TestClock(Cell::new(1_800_000_000_000));
    let mut body = meeting();
    body.insert(
        "organizerCalendarAddress".into(),
        json!("mailto:someone@family.example.test"),
    );
    let e = itip::queue_organizer(
        &store,
        &Counter(Cell::new(0)),
        &clock,
        mail,
        None,
        Some(&body),
    )
    .unwrap_err();
    assert!(matches!(e, itip::ItipError::Invalid(_)));
    assert!(store.drafts(mail).unwrap().is_empty());
}
