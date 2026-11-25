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

/// Whether answering `invitation` may change or remove `stored`, the
/// stored event with the same `uid` (its effective body); `me` are the
/// account's own addresses. The message is untrusted and a `uid` is no
/// secret (it travels in every invitation and forward), so it may touch
/// only a meeting someone else organizes, only when it names the same
/// organizer, and only when it is not older (`sequence`) than the stored
/// copy (RFC 5546 section 2.1.5). The error says why, for the user.
///
/// # Errors
///
/// The reason the stored event may not be changed.
pub fn may_change(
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
    let sequence = |b: &Map<String, Value>| b.get("sequence").and_then(Value::as_u64).unwrap_or(0);
    if sequence(&invitation.body) < sequence(stored) {
        return Err("this message is older than the meeting in your calendar");
    }
    Ok(())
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

    #[test]
    fn a_plain_calendar_file_is_not_an_invitation() {
        let plain = ICS.replace("METHOD:REQUEST\r\n", "");
        assert!(find(&message(&plain)).is_none());
        assert!(find(b"From: a@example.test\r\n\r\nhello").is_none());
    }
}
