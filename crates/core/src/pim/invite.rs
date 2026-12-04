//! Meeting invitations received by mail (iMIP): reading the `text/calendar`
//! part of a message into a JSCalendar event for the reading pane.
//!
//! The part is untrusted input (invariant 7): it is parsed here and shown,
//! and nothing reaches a calendar until the user answers it; see the
//! architecture document, "P3: calendar UI", "Invitations".

use ical::jscalendar::IcalJscalendarVersion;
use ical::tree::cst::IcalCst;
use mail_parser::MessageParser;
use serde_json::{Map, Value};

use super::event::{self, EventView};
use super::text;

/// The largest calendar part read, in bytes. Invitations are a few
/// kilobytes; a larger part is not shown as one.
const MAX_PART: usize = 512 * 1024;

/// A parsed invitation.
#[derive(Debug, Clone, PartialEq)]
pub struct Invitation {
    /// The iTIP method in upper case: `REQUEST`, `CANCEL`, `REPLY`, …
    pub method: String,
    /// The event as JSCalendar, the form the calendar stores.
    pub body: Map<String, Value>,
    pub view: EventView,
}

/// The decoded `text/calendar` parts of a raw message.
#[must_use]
pub fn calendar_parts(raw: &[u8]) -> Vec<Vec<u8>> {
    let Some(message) = MessageParser::default().parse(raw) else {
        return Vec::new();
    };
    message
        .parts()
        .filter(|p| {
            p.content_type().is_some_and(|c| {
                c.ctype().eq_ignore_ascii_case("text")
                    && c.subtype()
                        .is_some_and(|s| s.eq_ignore_ascii_case("calendar"))
            })
        })
        .map(|p| p.decoded().into_owned())
        .filter(|b| b.len() <= MAX_PART)
        .collect()
}

/// The `METHOD` of an iCalendar object, from its unfolded lines.
fn method(ics: &str) -> Option<String> {
    ics.lines()
        .map(str::trim_end)
        .find_map(|l| {
            let (name, value) = l.split_once(':')?;
            name.eq_ignore_ascii_case("METHOD")
                .then(|| value.trim().to_ascii_uppercase())
        })
        .filter(|m| !m.is_empty())
}

/// Reads one iCalendar object as an invitation: the first event that has a
/// `uid` and a start. `None` when the object has no `METHOD` (it is a plain
/// `.ics` attachment, not an invitation) or no such event.
#[must_use]
pub fn parse(ics: &[u8]) -> Option<Invitation> {
    let text_form = String::from_utf8_lossy(ics);
    let method = method(&text_form)?;
    let cst = IcalCst::parse(ics).ok()?;
    let group = cst.decode().to_jscalendar_as(IcalJscalendarVersion::V2_0);
    let entries = group.get("entries").and_then(Value::as_array)?;
    let body = entries.iter().filter_map(Value::as_object).find(|e| {
        text(e, "@type") == Some("Event") && text(e, "uid").is_some() && text(e, "start").is_some()
    })?;
    let mut body = body.clone();
    // Server-owned or meaningless once stored in a calendar.
    for key in ["id", "method", "calendarIds"] {
        body.remove(key);
    }
    let view = event::view(&body);
    Some(Invitation { method, body, view })
}

/// The first invitation in a raw message.
#[must_use]
pub fn find(raw: &[u8]) -> Option<Invitation> {
    calendar_parts(raw).iter().find_map(|p| parse(p))
}

/// Whether `invitation` may touch `stored`, the stored event with the same
/// `uid` (its effective body), whatever their versions; `me` are the
/// account's own addresses. The message is untrusted and a `uid` is no
/// secret (it travels in every invitation and forward), so it may touch
/// only a meeting someone else organizes, and only when it names the same
/// organizer. The error says why, for the user.
///
/// # Errors
///
/// The reason the stored event may not be changed.
pub fn may_touch(
    stored: &Map<String, Value>,
    invitation: &Invitation,
    me: &[String],
) -> Result<(), &'static str> {
    let current = event::view(stored);
    let Some(organizer) = current.organizer.as_deref() else {
        return Err(
            "an event in your calendar has the same identifier and this message cannot change it",
        );
    };
    if me.iter().any(|m| m.eq_ignore_ascii_case(organizer)) {
        return Err("you organize this meeting, so a received message cannot change it");
    }
    if !invitation
        .view
        .organizer
        .as_deref()
        .is_some_and(|o| o.eq_ignore_ascii_case(organizer))
    {
        return Err(
            "this message names another organizer than the meeting in your calendar, so it cannot change it",
        );
    }
    Ok(())
}

/// Whether answering `invitation` may change or remove `stored`: as
/// [`may_touch`], and only when the message is not older than the stored
/// copy ([`compare`]; RFC 5546 section 2.1.5).
///
/// # Errors
///
/// The reason the stored event may not be changed.
pub fn may_change(
    stored: &Map<String, Value>,
    invitation: &Invitation,
    me: &[String],
) -> Result<(), &'static str> {
    may_touch(stored, invitation, me)?;
    if compare(stored, invitation).freshness == Freshness::Older {
        return Err("this message is older than the meeting in your calendar");
    }
    Ok(())
}

/// How a received message stands against the stored copy of its meeting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freshness {
    /// A later version than the calendar's: not applied yet.
    Newer,
    /// The version in the calendar.
    Same,
    /// An earlier version than the calendar's.
    Older,
}

impl Freshness {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Newer => "newer",
            Self::Same => "same",
            Self::Older => "older",
        }
    }
}

/// A field of a meeting the user sees on the invitation card, in the order
/// the card lists changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Field {
    When,
    Where,
    Title,
    Repeats,
    Description,
}

impl Field {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::When => "when",
            Self::Where => "where",
            Self::Title => "title",
            Self::Repeats => "repeats",
            Self::Description => "description",
        }
    }
}

/// A message compared with the stored copy of its meeting.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub freshness: Freshness,
    /// The visible fields that differ, in [`Field`] order.
    pub changes: Vec<Field>,
    /// What the message was compared with: the stored body, or for a
    /// message about one occurrence, that occurrence of the stored series.
    pub previous: Map<String, Value>,
}

/// The `RECURRENCE-ID` of a message about one occurrence of a series.
#[must_use]
pub fn recurrence_id(invitation: &Invitation) -> Option<&str> {
    text(&invitation.body, "recurrenceId").filter(|r| !r.is_empty())
}

fn sequence(body: &Map<String, Value>) -> u64 {
    body.get("sequence").and_then(Value::as_u64).unwrap_or(0)
}

/// The `updated` stamp (`DTSTAMP` of a message), in seconds.
fn stamp(body: &Map<String, Value>) -> Option<i64> {
    let s = text(body, "updated")?;
    let s = s.split('.').next().unwrap_or(s);
    super::edit::civil_seconds(s)
}

/// The first occurrence's start and end as instants, and whether it is all
/// day; `None` when the body cannot be expanded.
fn first_span(body: &Map<String, Value>) -> Option<(i64, i64, bool)> {
    // The first occurrence is at the start, or for a rule whose days miss
    // it, within a year after; a day either side covers every zone.
    let civil = super::edit::civil_seconds(text(body, "start")?)?;
    let from = civil.saturating_sub(2 * 86_400);
    let until = civil.saturating_add(370 * 86_400);
    let series = event::Series::read(body, event::year_of(until).saturating_add(1)).ok()?;
    series
        .instances(from, until, &event::ViewerZone::utc())
        .into_iter()
        .next()
        .map(|i| (i.start, i.end, i.all_day))
}

fn trimmed(s: Option<&str>) -> String {
    s.unwrap_or_default()
        .replace("\r\n", "\n")
        .lines()
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n")
        .trim()
        .to_owned()
}

/// A recurrence rule without the members that only repeat a default
/// (RFC 8984 section 4.3.3), so that a server's rewrite compares equal.
fn rule_key(rule: &Value) -> Value {
    let Some(map) = rule.as_object() else {
        return rule.clone();
    };
    let mut out = map.clone();
    out.remove("@type");
    let default = |k: &str, v: &Value| match k {
        "interval" => v.as_u64() == Some(1),
        "rscale" => v
            .as_str()
            .is_some_and(|s| s.eq_ignore_ascii_case("gregorian")),
        "skip" => v.as_str() == Some("omit"),
        "firstDayOfWeek" => v.as_str() == Some("mo"),
        _ => false,
    };
    out.retain(|k, v| !v.is_null() && !default(k, v));
    for (_, v) in &mut out {
        if let Some(items) = v.as_array_mut() {
            for item in items.iter_mut() {
                if let Some(m) = item.as_object_mut() {
                    m.remove("@type");
                }
            }
        }
    }
    Value::Object(out)
}

/// What the user sees of a series' repetition: its rules, explicit dates,
/// exclusions and overrides, without the attendees' answers and alerts
/// an override may carry.
fn repeat_key(body: &Map<String, Value>) -> Value {
    let mut rules: Vec<Value> = body
        .get("recurrenceRules")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if let Some(r) = body.get("recurrenceRule").filter(|r| !r.is_null()) {
        rules.push(r.clone());
    }
    let rules: Vec<Value> = rules.iter().map(rule_key).collect();
    let excluded: Vec<Value> = body
        .get("excludedRecurrenceRules")
        .and_then(Value::as_array)
        .map(|r| r.iter().map(rule_key).collect())
        .unwrap_or_default();
    let overrides: Map<String, Value> = body
        .get("recurrenceOverrides")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .map(|(rid, patch)| {
                    let mut p = patch.as_object().cloned().unwrap_or_default();
                    p.retain(|k, _| {
                        k != "@type" && !k.starts_with("participants") && !k.starts_with("alerts")
                    });
                    (rid.clone(), Value::Object(p))
                })
                .collect()
        })
        .unwrap_or_default();
    serde_json::json!({
        "rules": rules,
        "dates": body.get("recurrenceDates").cloned().unwrap_or(Value::Null),
        "excluded": excluded,
        "overrides": overrides,
    })
}

/// The visible fields that differ between two event bodies, in [`Field`]
/// order.
#[must_use]
pub fn changes(before: &Map<String, Value>, after: &Map<String, Value>) -> Vec<Field> {
    let (a, b) = (event::view(before), event::view(after));
    let mut out = Vec::new();
    let when_differs = match (first_span(before), first_span(after)) {
        (Some(x), Some(y)) => x != y,
        // Unreadable: compare what the body says.
        _ => {
            (&a.start, &a.time_zone, &a.duration, a.all_day)
                != (&b.start, &b.time_zone, &b.duration, b.all_day)
        }
    };
    if when_differs {
        out.push(Field::When);
    }
    let places = |v: &event::EventView| -> Vec<String> {
        v.locations.iter().map(|l| l.trim().to_owned()).collect()
    };
    if places(&a) != places(&b) {
        out.push(Field::Where);
    }
    if a.title.trim() != b.title.trim() {
        out.push(Field::Title);
    }
    if repeat_key(before) != repeat_key(after) {
        out.push(Field::Repeats);
    }
    if trimmed(a.description.as_deref()) != trimmed(b.description.as_deref()) {
        out.push(Field::Description);
    }
    out
}

/// Compares a message with `stored`, the stored event with the same `uid`
/// (its effective body): by `sequence`, then, when the sequences are equal
/// and a visible field differs, by `DTSTAMP` against the stored copy's
/// `updated` (a missing stamp reads as newer). A message about one
/// occurrence is compared with that occurrence of the stored series. Says
/// nothing about whether the message may touch the event ([`may_touch`]).
#[must_use]
pub fn compare(stored: &Map<String, Value>, invitation: &Invitation) -> Comparison {
    let previous = match recurrence_id(invitation) {
        Some(rid) if event::is_recurring(stored) => event::occurrence_body(stored, rid),
        _ => stored.clone(),
    };
    let changes = changes(&previous, &invitation.body);
    let freshness = match sequence(&invitation.body).cmp(&sequence(&previous)) {
        std::cmp::Ordering::Greater => Freshness::Newer,
        std::cmp::Ordering::Less => Freshness::Older,
        std::cmp::Ordering::Equal if changes.is_empty() => Freshness::Same,
        std::cmp::Ordering::Equal => match (stamp(&invitation.body), stamp(&previous)) {
            (Some(message), Some(calendar)) if message < calendar => Freshness::Older,
            _ => Freshness::Newer,
        },
    };
    Comparison {
        freshness,
        changes,
        previous,
    }
}

/// The user's participation status in `body`, found by `me`, the
/// account's own addresses.
#[must_use]
pub fn status_of(body: &Map<String, Value>, me: &[String]) -> Option<event::ParticipationStatus> {
    let key = super::edit::my_participant(body, me)?;
    event::view(body)
        .participants
        .into_iter()
        .find(|p| p.key == key)
        .map(|p| p.status)
}

/// Members of the stored copy that are the user's own and an organizer's
/// update does not carry: reminders, colour and keywords.
const PERSONAL: &[&str] = &["alerts", "useDefaultAlerts", "color", "keywords"];

/// Members that describe the meeting (RFC 8984, sections 4 and 5.1): an
/// organizer's message that leaves one out has removed it. Every other
/// member of the stored copy the message does not carry, such as the
/// `version`, `isDraft`, `isOrigin`, `mayInviteSelf`, `mayInviteOthers` and
/// `hideAttendees` a JMAP server keeps, stays as it is (card ux-85): a
/// patch that removed `version` was refused by a test server.
const MEETING: &[&str] = &[
    "title",
    "description",
    "descriptionContentType",
    "start",
    "duration",
    "timeZone",
    "timeZones",
    "showWithoutTime",
    "locations",
    "virtualLocations",
    "links",
    "locale",
    "localizations",
    "categories",
    "priority",
    "freeBusyStatus",
    "privacy",
    "status",
    "participants",
    "replyTo",
    "sentBy",
    "relatedTo",
    "recurrenceId",
    "recurrenceIdTimeZone",
    "recurrenceRule",
    "recurrenceRules",
    "excludedRecurrenceRules",
    "recurrenceDates",
    "recurrenceOverrides",
    "excluded",
    "sequence",
];

/// The body that applies `invitation` (a whole series, or one occurrence
/// stored as a single event) to `stored`, the copy in the calendar:
/// the message's event with the participation status the user has in
/// `stored` under `key` (their participant in the message), the user's
/// own reminders, colour and keywords from `stored`, and the members of
/// `stored` that do not describe the meeting ([`MEETING`]) and the message
/// does not carry. `None` when `key` is not a participant of the message.
#[must_use]
pub fn applied(
    stored: &Map<String, Value>,
    invitation: &Invitation,
    key: &str,
    status: &event::ParticipationStatus,
) -> Option<Map<String, Value>> {
    let participants = invitation.body.get("participants")?.as_object()?;
    participants.get(key)?.as_object()?;
    // An unanswered meeting stays unanswered, as the message says it.
    let mut body = if *status == event::ParticipationStatus::NeedsAction {
        invitation.body.clone()
    } else {
        super::edit::with_participation(&invitation.body, key, status)?
    };
    for k in PERSONAL {
        match stored.get(*k) {
            Some(v) => {
                body.insert((*k).to_owned(), v.clone());
            }
            None => {
                body.remove(*k);
            }
        }
    }
    for (k, v) in stored {
        if !MEETING.contains(&k.as_str()) && !body.contains_key(k) {
            body.insert(k.clone(), v.clone());
        }
    }
    Some(body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const ICS: &str = concat!(
        "BEGIN:VCALENDAR\r\n",
        "VERSION:2.0\r\n",
        "PRODID:-//Example//EN\r\n",
        "METHOD:REQUEST\r\n",
        "BEGIN:VEVENT\r\n",
        "UID:design-review@example.test\r\n",
        "DTSTAMP:20271101T000000Z\r\n",
        "DTSTART;TZID=Europe/Paris:20271126T140000\r\n",
        "DTEND;TZID=Europe/Paris:20271126T150000\r\n",
        "SUMMARY:Design review\r\n",
        "LOCATION:Meeting room 2\r\n",
        "ORGANIZER;CN=Organizer:mailto:organizer@example.test\r\n",
        "ATTENDEE;CN=Me;ROLE=REQ-PARTICIPANT;PARTSTAT=NEEDS-ACTION;RSVP=TRUE:mailto:me@example.test\r\n",
        "END:VEVENT\r\n",
        "END:VCALENDAR\r\n",
    );

    fn message(ics: &str) -> Vec<u8> {
        format!(
            "From: organizer@example.test\r\nTo: me@example.test\r\nSubject: Invitation\r\n\
             MIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=b\r\n\r\n\
             --b\r\nContent-Type: text/plain\r\n\r\nYou are invited.\r\n\
             --b\r\nContent-Type: text/calendar; method=REQUEST; charset=utf-8\r\n\r\n{ics}\r\n--b--\r\n"
        )
        .into_bytes()
    }

    #[test]
    fn only_the_same_organizer_may_change_a_stored_meeting() {
        let me = ["me@example.test".to_owned()];
        let inv = find(&message(ICS)).unwrap();
        let stored = |organizer: Option<&str>, sequence: u64| {
            let mut b = inv.body.clone();
            b.insert("sequence".into(), json!(sequence));
            match organizer {
                Some(o) => {
                    b.insert(
                        "organizerCalendarAddress".into(),
                        json!(format!("mailto:{o}")),
                    );
                }
                None => {
                    b.remove("organizerCalendarAddress");
                    b.remove("replyTo");
                    b.remove("participants");
                }
            }
            b
        };
        assert_eq!(
            may_change(&stored(Some("Organizer@example.test"), 0), &inv, &me),
            Ok(())
        );
        // Another organizer, the user's own meeting, a personal event.
        assert!(may_change(&stored(Some("boss@example.test"), 0), &inv, &me).is_err());
        assert!(may_change(&stored(Some("me@example.test"), 0), &inv, &me).is_err());
        assert!(may_change(&stored(None, 0), &inv, &me).is_err());
        // An older update.
        assert!(may_change(&stored(Some("organizer@example.test"), 3), &inv, &me).is_err());
    }

    #[test]
    fn reads_an_invitation_from_a_message() {
        let inv = find(&message(ICS)).unwrap();
        assert_eq!(inv.method, "REQUEST");
        assert_eq!(inv.view.title, "Design review");
        assert_eq!(inv.view.uid.as_deref(), Some("design-review@example.test"));
        assert_eq!(inv.view.start.as_deref(), Some("2027-11-26T14:00:00"));
        assert_eq!(inv.view.time_zone.as_deref(), Some("Europe/Paris"));
        assert_eq!(inv.view.locations, vec!["Meeting room 2".to_owned()]);
        assert_eq!(
            inv.view.organizer.as_deref(),
            Some("organizer@example.test")
        );
        let me = super::super::edit::my_participant(&inv.body, &["ME@example.test".into()]);
        assert!(me.is_some(), "{}", json!(inv.body));
        // The body can be expanded like a stored event.
        assert!(event::Series::read(&inv.body, 2028).is_ok());
    }

    /// The invitation of [`ICS`] with some of its lines replaced.
    fn variant(edits: &[(&str, &str)]) -> Invitation {
        let mut ics = ICS.to_owned();
        for (from, to) in edits {
            assert!(ics.contains(from), "{from}");
            ics = ics.replacen(from, to, 1);
        }
        parse(ics.as_bytes()).unwrap()
    }

    /// The stored copy of [`ICS`]: answered, with the server's own stamp
    /// and the user's reminder and colour.
    fn stored_copy() -> Map<String, Value> {
        let inv = variant(&[]);
        let key =
            super::super::edit::my_participant(&inv.body, &["me@example.test".into()]).unwrap();
        let mut b = super::super::edit::with_participation(
            &inv.body,
            &key,
            &event::ParticipationStatus::Accepted,
        )
        .unwrap();
        b.insert("updated".into(), json!("2027-11-02T09:00:00Z"));
        b.insert(
            "alerts".into(),
            json!({"a1": {"@type": "Alert", "trigger": {"@type": "OffsetTrigger", "offset": "-PT15M"}}}),
        );
        b.insert("color".into(), json!("#3366cc"));
        b
    }

    #[test]
    fn a_higher_sequence_is_newer_and_a_lower_one_older() {
        let stored = stored_copy();
        let update = variant(&[
            (
                "DTSTAMP:20271101T000000Z",
                "DTSTAMP:20271103T000000Z\r\nSEQUENCE:2",
            ),
            (
                "T140000\r\nDTEND;TZID=Europe/Paris:20271126T150000",
                "T150000\r\nDTEND;TZID=Europe/Paris:20271126T160000",
            ),
            ("LOCATION:Meeting room 2", "LOCATION:Meeting room 3"),
        ]);
        let c = compare(&stored, &update);
        assert_eq!(c.freshness, Freshness::Newer);
        assert_eq!(c.changes, vec![Field::When, Field::Where]);
        assert_eq!(
            event::view(&c.previous).locations,
            vec!["Meeting room 2".to_owned()]
        );

        // The calendar holds sequence 2; the original (0) is older, even
        // with nothing visible changed.
        let mut later = stored.clone();
        later.insert("sequence".into(), json!(2));
        assert_eq!(compare(&later, &variant(&[])).freshness, Freshness::Older);
        assert!(may_change(&later, &variant(&[]), &["me@example.test".to_owned()]).is_err());
    }

    #[test]
    fn an_equal_sequence_is_compared_by_fields_then_stamp() {
        let stored = stored_copy();
        // The message the user answered: the same version.
        let same = compare(&stored, &variant(&[]));
        assert_eq!(same.freshness, Freshness::Same);
        assert!(same.changes.is_empty());
        // A change without a new sequence, stamped after the calendar's.
        let later = variant(&[
            ("DTSTAMP:20271101T000000Z", "DTSTAMP:20271105T000000Z"),
            ("SUMMARY:Design review", "SUMMARY:Design review (moved)"),
        ]);
        let c = compare(&stored, &later);
        assert_eq!(
            (c.freshness, c.changes),
            (Freshness::Newer, vec![Field::Title])
        );
        // The same change stamped before the calendar's copy was written.
        let earlier = variant(&[("SUMMARY:Design review", "SUMMARY:Design review (moved)")]);
        assert_eq!(compare(&stored, &earlier).freshness, Freshness::Older);
        assert!(may_change(&stored, &earlier, &["me@example.test".to_owned()]).is_err());
        // No stamp on the stored copy: newer.
        let mut unstamped = stored.clone();
        unstamped.remove("updated");
        assert_eq!(compare(&unstamped, &earlier).freshness, Freshness::Newer);
    }

    #[test]
    fn an_update_without_a_visible_change_lists_none() {
        let stored = stored_copy();
        let bumped = variant(&[(
            "DTSTAMP:20271101T000000Z",
            "DTSTAMP:20271103T000000Z\r\nSEQUENCE:1",
        )]);
        let c = compare(&stored, &bumped);
        assert_eq!(c.freshness, Freshness::Newer);
        assert!(c.changes.is_empty());
    }

    #[test]
    fn changes_are_listed_in_card_order_and_ignore_rewrites() {
        let base = variant(&[(
            "LOCATION:Meeting room 2\r\n",
            "LOCATION:Meeting room 2\r\nDESCRIPTION:Agenda\\nSlides\r\nRRULE:FREQ=WEEKLY;BYDAY=FR\r\n",
        )])
        .body;
        let all = variant(&[
            ("T140000\r\nDTEND", "T143000\r\nDTEND"),
            (
                "LOCATION:Meeting room 2\r\n",
                "LOCATION:Room 5\r\nDESCRIPTION:Agenda only\r\nRRULE:FREQ=WEEKLY;BYDAY=TH\r\n",
            ),
            ("SUMMARY:Design review", "SUMMARY:Review"),
        ])
        .body;
        assert_eq!(
            changes(&base, &all),
            vec![
                Field::When,
                Field::Where,
                Field::Title,
                Field::Repeats,
                Field::Description
            ]
        );
        // A server's rewrite: default rule members, `@type`, line ends and
        // trailing spaces, an attendee's answer in an override.
        let mut rewritten = base.clone();
        let mut rule = rewritten["recurrenceRule"].as_object().cloned().unwrap();
        rule.insert("interval".into(), json!(1));
        rule.insert("rscale".into(), json!("gregorian"));
        rewritten.insert("recurrenceRules".into(), json!([rule]));
        rewritten.remove("recurrenceRule");
        rewritten.insert("description".into(), json!("Agenda  \r\nSlides\n"));
        rewritten.insert(
            "recurrenceOverrides".into(),
            json!({"2027-12-03T14:00:00": {"participants/2/participationStatus": "declined"}}),
        );
        let mut base_with = base.clone();
        base_with.insert(
            "recurrenceOverrides".into(),
            json!({"2027-12-03T14:00:00": {}}),
        );
        assert_eq!(changes(&base_with, &rewritten), Vec::<Field>::new());
        // An occurrence excluded by the organizer is a change of Repeats.
        let mut excluded = base.clone();
        excluded.insert(
            "recurrenceOverrides".into(),
            json!({"2027-12-03T14:00:00": {"excluded": true}}),
        );
        assert_eq!(changes(&base, &excluded), vec![Field::Repeats]);
    }

    #[test]
    fn a_message_about_one_occurrence_is_compared_with_it() {
        let mut series = stored_copy();
        series.insert(
            "recurrenceRule".into(),
            json!({"@type": "RecurrenceRule", "frequency": "weekly"}),
        );
        let cancel = variant(&[
            ("METHOD:REQUEST", "METHOD:CANCEL"),
            (
                "DTSTAMP:20271101T000000Z",
                "DTSTAMP:20271104T000000Z\r\nSEQUENCE:1\r\nRECURRENCE-ID;TZID=Europe/Paris:20271203T140000",
            ),
            (
                "DTSTART;TZID=Europe/Paris:20271126T140000",
                "DTSTART;TZID=Europe/Paris:20271203T140000",
            ),
            (
                "DTEND;TZID=Europe/Paris:20271126T150000",
                "DTEND;TZID=Europe/Paris:20271203T150000",
            ),
        ]);
        assert_eq!(recurrence_id(&cancel), Some("2027-12-03T14:00:00"));
        let c = compare(&series, &cancel);
        assert_eq!(c.freshness, Freshness::Newer);
        assert!(c.changes.is_empty(), "{:?}", c.changes);
        assert_eq!(recurrence_id(&variant(&[])), None);
    }

    #[test]
    fn applying_keeps_the_answer_and_the_users_own_settings() {
        let stored = stored_copy();
        let update = variant(&[
            (
                "DTSTAMP:20271101T000000Z",
                "DTSTAMP:20271103T000000Z\r\nSEQUENCE:2",
            ),
            ("LOCATION:Meeting room 2", "LOCATION:Meeting room 3"),
        ]);
        let me = ["me@example.test".to_owned()];
        let key = super::super::edit::my_participant(&update.body, &me).unwrap();
        let status = event::view(&stored)
            .participants
            .into_iter()
            .find(|p| p.key == key)
            .unwrap()
            .status;
        let body = applied(&stored, &update, &key, &status).unwrap();
        let view = event::view(&body);
        assert_eq!(view.locations, vec!["Meeting room 3".to_owned()]);
        assert_eq!(body["sequence"], json!(2));
        assert_eq!(
            view.participants
                .iter()
                .find(|p| p.key == key)
                .unwrap()
                .status,
            event::ParticipationStatus::Accepted
        );
        assert_eq!(body["alerts"], stored["alerts"]);
        assert_eq!(body["color"], json!("#3366cc"));
        // Unanswered stays unanswered, with the message's RSVP request.
        let open = applied(
            &stored,
            &update,
            &key,
            &event::ParticipationStatus::NeedsAction,
        )
        .unwrap();
        let mine = &open["participants"][key.as_str()];
        assert_eq!(mine["participationStatus"], json!("needs-action"));
        assert_eq!(mine["expectReply"], json!(true));
        // Not a participant of the message.
        assert!(applied(&stored, &update, "nobody", &status).is_none());
    }

    #[test]
    fn applying_keeps_what_the_server_adds_and_drops_what_the_organizer_removed() {
        // A JMAP server's copy carries members no message does (seen on a
        // test server, card ux-85); a patch that removed `version` was
        // refused, and the update was rolled back.
        let mut stored = stored_copy();
        for (k, v) in [
            ("version", json!("2.0")),
            ("isDraft", json!(false)),
            ("isOrigin", json!(false)),
            ("mayInviteSelf", json!(false)),
            ("mayInviteOthers", json!(false)),
            ("hideAttendees", json!(false)),
            ("description", json!("Agenda to follow.")),
        ] {
            stored.insert(k.into(), v);
        }
        let update = variant(&[(
            "DTSTAMP:20271101T000000Z",
            "DTSTAMP:20271103T000000Z\r\nSEQUENCE:2",
        )]);
        assert!(!update.body.contains_key("version"));
        let me = ["me@example.test".to_owned()];
        let key = super::super::edit::my_participant(&update.body, &me).unwrap();
        let body = applied(
            &stored,
            &update,
            &key,
            &event::ParticipationStatus::Accepted,
        )
        .unwrap();
        for k in [
            "version",
            "isDraft",
            "isOrigin",
            "mayInviteSelf",
            "mayInviteOthers",
            "hideAttendees",
        ] {
            assert_eq!(body.get(k), stored.get(k), "{k} kept");
        }
        // The organizer took the description out: it goes.
        assert!(!body.contains_key("description"));
        assert_eq!(body["sequence"], json!(2));
    }

    #[test]
    fn a_plain_calendar_file_is_not_an_invitation() {
        let plain = ICS.replace("METHOD:REQUEST\r\n", "");
        assert!(find(&message(&plain)).is_none());
        assert!(find(b"From: a@example.test\r\n\r\nhello").is_none());
    }
}
