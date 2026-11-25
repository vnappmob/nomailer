//! Meetings the user organizes: who may notify attendees, the attendee list
//! the editor edits, and the user's own busy time.
//!
//! See the architecture document, "P3: sending invitations and free/busy".
//! Pure functions on a JSCalendar body, plus a read of the local store for
//! the user's own free/busy; nothing here reaches the server.

use serde_json::{Map, Value, json};

use crate::backend::pim::{BusyPeriod, BusyStatus};
use crate::model::AccountId;
use crate::shell::persistence::StoreError;

use super::PimStore;
use super::event::{self, Participant};

/// An attendee as the editor gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttendeeInput {
    pub email: String,
    pub name: Option<String>,
    /// JSCalendar participant `kind` for a new participant: `location` or
    /// `resource` for a room or resource booked from the directory (card
    /// p4-21); `None` for a person.
    pub kind: Option<String>,
}

fn same(a: &str, b: &str) -> bool {
    a.trim().eq_ignore_ascii_case(b.trim())
}

fn is_mine(address: &str, own: &[String]) -> bool {
    own.iter().any(|o| same(o, address))
}

/// True when the user organizes the event: its organizer address is one of
/// `own` (the account name and its sending identities), or it names no
/// organizer and no participant other than the user. Only then may a write
/// notify attendees.
#[must_use]
pub fn is_organizer(body: &Map<String, Value>, own: &[String]) -> bool {
    let view = event::view(body);
    match &view.organizer {
        Some(o) => is_mine(o, own),
        None => view
            .participants
            .iter()
            .all(|p| p.email.as_deref().is_some_and(|e| is_mine(e, own))),
    }
}

fn is_organizer_entry(p: &Participant, organizer: Option<&str>) -> bool {
    p.roles.iter().any(|r| r == "owner")
        || matches!((p.email.as_deref(), organizer), (Some(e), Some(o)) if same(e, o))
}

/// The attendees the editor shows: participants who attend and are not the
/// organizer, by key, rooms and resources included (their `kind` tells them
/// apart). The organizer's own entry is left out.
#[must_use]
pub fn attendees(body: &Map<String, Value>) -> Vec<Participant> {
    let view = event::view(body);
    view.participants
        .into_iter()
        .filter(|p| {
            p.is_attendee()
                && p.email.is_some()
                && !is_organizer_entry(p, view.organizer.as_deref())
        })
        .collect()
}

/// The first free participant key `p1`, `p2`, … (no randomness needed).
fn free_key(participants: &Map<String, Value>) -> String {
    (1..)
        .map(|n| format!("p{n}"))
        .find(|k| !participants.contains_key(k))
        .unwrap_or_else(|| "p0".into())
}

fn participant_json(
    email: &str,
    name: Option<&str>,
    roles: Value,
    status: &str,
    expect_reply: bool,
) -> Value {
    let address = format!("mailto:{}", email.trim());
    let mut p = json!({
        "@type": "Participant",
        "calendarAddress": address,
        "sendTo": { "imip": address },
        "roles": roles,
        "participationStatus": status,
    });
    if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
        p["name"] = json!(n.trim());
    }
    if expect_reply {
        p["expectReply"] = json!(true);
    }
    p
}

/// `body` with its attendees replaced by `list`. Participants the editor
/// does not show (the organizer's own entry, resources) are kept, and so is
/// an attendee who stays on the list (with its role and status). A new one
/// is an `attendee` with status `needs-action` who is expected to reply.
///
/// When the first attendee is added to an event with no organizer, `me`
/// (the sending address and name) becomes the organizer: the body gets
/// `organizerCalendarAddress`, `replyTo.imip`, and a participant for the
/// user with the roles `owner` and `attendee`, status `accepted`. Addresses
/// equal to the organizer's are skipped.
#[must_use]
pub fn with_attendees(
    body: &Map<String, Value>,
    list: &[AttendeeInput],
    me: &AttendeeInput,
) -> Map<String, Value> {
    let mut out = body.clone();
    let view = event::view(body);
    let shown = attendees(body);
    let mut participants = body
        .get("participants")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let organizer = view.organizer.clone().unwrap_or_else(|| me.email.clone());
    let wanted: Vec<&AttendeeInput> = {
        let mut seen: Vec<String> = Vec::new();
        list.iter()
            .filter(|a| !a.email.trim().is_empty() && !same(&a.email, &organizer))
            .filter(|a| {
                let key = a.email.trim().to_ascii_lowercase();
                let fresh = !seen.contains(&key);
                seen.push(key);
                fresh
            })
            .collect()
    };
    for p in &shown {
        let stays = p
            .email
            .as_deref()
            .is_some_and(|e| wanted.iter().any(|a| same(&a.email, e)));
        if !stays {
            participants.remove(&p.key);
        }
    }
    for a in &wanted {
        let present = shown
            .iter()
            .any(|p| p.email.as_deref().is_some_and(|e| same(e, &a.email)));
        if !present {
            let key = free_key(&participants);
            participants.insert(key, {
                let mut p = participant_json(
                    &a.email,
                    a.name.as_deref(),
                    json!({ "attendee": true }),
                    "needs-action",
                    true,
                );
                if let Some(kind) = a
                    .kind
                    .as_deref()
                    .filter(|k| matches!(*k, "location" | "resource" | "group"))
                {
                    p["kind"] = json!(kind);
                }
                p
            });
        }
    }
    if !wanted.is_empty() && view.organizer.is_none() {
        let address = format!("mailto:{}", me.email.trim());
        out.insert("organizerCalendarAddress".into(), json!(address));
        out.insert("replyTo".into(), json!({ "imip": address }));
        let has_me = view
            .participants
            .iter()
            .any(|p| p.email.as_deref().is_some_and(|e| same(e, &me.email)));
        if !has_me {
            let key = free_key(&participants);
            participants.insert(
                key,
                participant_json(
                    &me.email,
                    me.name.as_deref(),
                    json!({ "owner": true, "attendee": true }),
                    "accepted",
                    false,
                ),
            );
        }
    }
    if participants.is_empty() {
        out.remove("participants");
    } else {
        out.insert("participants".into(), Value::Object(participants));
    }
    out
}

/// The user's own busy time in `[from, until)` (seconds since the Unix
/// epoch) from the local store: occurrences of the account's events, with
/// cancelled and free events and those the user declined left out, and so
/// is `skip` (the event being edited, which must not conflict with itself).
/// Works offline and includes changes not yet sent.
///
/// # Errors
///
/// Fails if the store fails.
pub fn own_busy<S: PimStore>(
    store: &S,
    account: AccountId,
    own: &[String],
    from: i64,
    until: i64,
    viewer_zone: &str,
    skip: Option<super::ObjectId>,
) -> Result<Vec<BusyPeriod>, StoreError> {
    Ok(
        super::occurrences(store, account, from, until, viewer_zone)?
            .into_iter()
            .filter(|o| Some(o.object) != skip)
            .filter_map(|o| {
                let v = &o.view;
                if v.status.as_deref() == Some("cancelled")
                    || v.free_busy.as_deref() == Some("free")
                {
                    return None;
                }
                let mine = v
                    .participants
                    .iter()
                    .find(|p| p.email.as_deref().is_some_and(|e| is_mine(e, own)));
                let status = match mine.map(|p| &p.status) {
                    Some(event::ParticipationStatus::Declined) => return None,
                    Some(event::ParticipationStatus::Tentative) => BusyStatus::Tentative,
                    _ if v.status.as_deref() == Some("tentative") => BusyStatus::Tentative,
                    _ => BusyStatus::Confirmed,
                };
                Some(BusyPeriod {
                    start: o.instance.start,
                    end: o.instance.end,
                    status,
                })
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    fn me() -> AttendeeInput {
        AttendeeInput {
            email: "alice@example.test".into(),
            name: Some("Alice".into()),
            kind: None,
        }
    }

    fn input(email: &str) -> AttendeeInput {
        AttendeeInput {
            email: email.into(),
            name: None,
            kind: None,
        }
    }

    #[test]
    fn a_room_is_booked_as_a_participant_of_its_kind() {
        let room = AttendeeInput {
            email: "room-a@example.test".into(),
            name: Some("Room A".into()),
            kind: Some("location".into()),
        };
        let body = with_attendees(
            &Map::new(),
            &[input("bob@example.test"), room.clone()],
            &me(),
        );
        let shown = attendees(&body);
        assert_eq!(shown.len(), 2);
        let r = shown
            .iter()
            .find(|p| p.kind.as_deref() == Some("location"))
            .unwrap();
        assert_eq!(r.email.as_deref(), Some("room-a@example.test"));
        assert_eq!(r.status, event::ParticipationStatus::NeedsAction);
        assert!(r.expect_reply && r.is_attendee());
        // The room's answer is kept when the list is saved again.
        let mut answered = body.clone();
        answered["participants"][&r.key]["participationStatus"] = json!("accepted");
        let again = with_attendees(&answered, &[room], &me());
        let r2 = attendees(&again);
        assert_eq!(r2.len(), 1);
        assert_eq!(r2[0].status, event::ParticipationStatus::Accepted);
        assert_eq!(r2[0].kind.as_deref(), Some("location"));
    }

    fn own() -> Vec<String> {
        vec!["Alice@example.test".into()]
    }

    #[test]
    fn first_attendee_makes_the_user_organizer() {
        let body =
            map(json!({"@type": "Event", "title": "Review", "start": "2027-03-08T09:00:00"}));
        assert!(is_organizer(&body, &own()));
        let out = with_attendees(&body, &[input("bob@example.test")], &me());
        assert_eq!(out["organizerCalendarAddress"], "mailto:alice@example.test");
        assert_eq!(out["replyTo"], json!({"imip": "mailto:alice@example.test"}));
        let p = out["participants"].as_object().cloned().unwrap_or_default();
        assert_eq!(p.len(), 2);
        assert_eq!(p["p1"]["sendTo"]["imip"], "mailto:bob@example.test");
        assert_eq!(p["p1"]["calendarAddress"], "mailto:bob@example.test");
        assert_eq!(p["p1"]["participationStatus"], "needs-action");
        assert_eq!(p["p1"]["expectReply"], true);
        assert_eq!(p["p2"]["roles"], json!({"owner": true, "attendee": true}));
        assert_eq!(p["p2"]["participationStatus"], "accepted");
        assert_eq!(p["p2"]["name"], "Alice");
        assert!(is_organizer(&out, &own()));
        let shown: Vec<_> = attendees(&out).into_iter().map(|p| p.email).collect();
        assert_eq!(shown, vec![Some("bob@example.test".to_owned())]);
    }

    #[test]
    fn attendees_are_replaced_and_others_kept() {
        let body = map(json!({
            "@type": "Event", "start": "2027-03-08T09:00:00",
            "organizerCalendarAddress": "mailto:alice@example.test",
            "participants": {
                "p1": {"@type": "Participant", "sendTo": {"imip": "mailto:bob@example.test"},
                       "roles": {"attendee": true, "optional": true}, "participationStatus": "accepted"},
                "p2": {"@type": "Participant", "sendTo": {"imip": "mailto:alice@example.test"},
                       "roles": {"owner": true, "attendee": true}, "participationStatus": "accepted"},
                "p3": {"@type": "Participant", "sendTo": {"imip": "mailto:carol@example.test"},
                       "roles": {"attendee": true}},
                "room": {"@type": "Participant", "kind": "location", "name": "Room 1",
                         "roles": {"informational": true}}
            }
        }));
        let out = with_attendees(
            &body,
            &[
                input("BOB@example.test"),
                input("dave@example.test"),
                input("alice@example.test"),
            ],
            &me(),
        );
        let p = out["participants"].as_object().cloned().unwrap_or_default();
        // Bob keeps his role and status; Carol is removed; Dave is new in
        // the first free key; the organizer and the room stay.
        assert_eq!(p["p1"]["participationStatus"], "accepted");
        assert_eq!(p["p1"]["roles"]["optional"], true);
        assert_eq!(p["p3"]["sendTo"]["imip"], "mailto:dave@example.test");
        assert!(p.contains_key("room"));
        assert!(p.contains_key("p2"));
        assert_eq!(p.len(), 4);
    }

    #[test]
    fn an_attendee_is_not_the_organizer() {
        let body = map(json!({
            "@type": "Event", "start": "2027-03-08T09:00:00",
            "organizerCalendarAddress": "mailto:bob@example.test",
            "participants": {
                "a": {"sendTo": {"imip": "mailto:alice@example.test"}, "roles": {"attendee": true}}
            }
        }));
        assert!(!is_organizer(&body, &own()));
        let lone = map(json!({
            "start": "2027-03-08T09:00:00",
            "participants": {"a": {"email": "bob@example.test", "roles": {"attendee": true}}}
        }));
        assert!(!is_organizer(&lone, &own()));
    }

    #[test]
    fn removing_every_attendee_keeps_the_organizer_entry() {
        let body = with_attendees(
            &map(json!({"@type": "Event", "start": "2027-03-08T09:00:00"})),
            &[input("bob@example.test")],
            &me(),
        );
        let out = with_attendees(&body, &[], &me());
        let p = out["participants"].as_object().cloned().unwrap_or_default();
        assert_eq!(p.len(), 1);
        assert!(attendees(&out).is_empty());
    }
}
