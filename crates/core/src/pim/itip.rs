//! iMIP messages the core sends itself: the reply to an invitation
//! (`METHOD:REPLY`), a proposal of a new time (`METHOD:COUNTER`), and, for
//! an account whose server sends no scheduling messages
//! ([`crate::backend::pim::PimCapabilities::imip_scheduling`]), the
//! organizer's invitations, updates and cancellations (`METHOD:REQUEST`
//! and `METHOD:CANCEL`, card p5-15, D83).
//!
//! See the architecture document, "P3: sending invitations and free/busy",
//! "Replies and proposals", and "CalDAV and CardDAV (card p5-15, D83)",
//! "Scheduling". All go through the mail queue as ordinary drafts
//! (invariant 2), so they wait offline like other mail and land in Sent.
//!
//! The properties follow RFC 5546, sections 3.2.3 (`REPLY`) and 3.2.7
//! (`COUNTER`); they were taken from the RFC's tables and are not yet
//! checked against Outlook or Google Calendar.

use serde_json::{Map, Value, json};

use crate::backend::mail::EmailAddress;
use crate::model::{AccountId, DraftContent, DraftId, ReceiptRequests};
use crate::queue::{self, QueueError};
use crate::shell::{Clock, Random, Store};

use super::edit::{civil_seconds, civil_text};
use super::event::{self, ParticipationStatus, ViewerZone};
use super::text;

/// Which iMIP message to build.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// `REPLY` with the user's new participation status.
    Reply(ParticipationStatus),
    /// `COUNTER`: a new time proposed for the meeting, as instants in
    /// seconds since the Unix epoch.
    Counter { start: i64, end: i64 },
}

/// Why a message could not be built or queued.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItipError {
    /// The invitation lacks what the message needs.
    Invalid(&'static str),
    Queue(QueueError),
}

impl std::fmt::Display for ItipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(why) => f.write_str(why),
            Self::Queue(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ItipError {}

impl From<QueueError> for ItipError {
    fn from(e: QueueError) -> Self {
        Self::Queue(e)
    }
}

/// The user as a participant of the invitation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attendee {
    pub email: String,
    pub name: Option<String>,
}

/// `YYYYMMDDTHHMMSSZ` of an instant.
fn utc_stamp(seconds: i64) -> String {
    compact(&civil_text(seconds)) + "Z"
}

/// `YYYY-MM-DDTHH:MM:SS` without the separators.
fn compact(civil: &str) -> String {
    civil.chars().filter(|c| *c != '-' && *c != ':').collect()
}

/// Escapes a TEXT value (RFC 5545 section 3.3.11).
fn escape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c => out.push(c),
        }
    }
    out
}

/// A parameter value: quoted, without the characters a quoted value cannot
/// hold (RFC 5545 section 3.1).
fn param(s: &str) -> String {
    let clean: String = s.chars().filter(|c| *c != '"' && !c.is_control()).collect();
    format!("\"{clean}\"")
}

/// Folds a content line at 75 octets without splitting a character
/// (RFC 5545 section 3.1), and ends it with CRLF.
fn fold(line: &str, out: &mut String) {
    let mut width = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += n;
    }
    out.push_str("\r\n");
}

/// The instant of a local date-time on `zone`'s clock (UTC when `None` or
/// unknown).
fn instant(local: &str, zone: Option<&str>) -> Option<i64> {
    let civil = civil_seconds(local)?;
    let mut probe = Map::new();
    probe.insert("@type".into(), json!("Event"));
    probe.insert("uid".into(), json!("nomailer-itip"));
    probe.insert("start".into(), json!(civil_text(civil)));
    probe.insert("duration".into(), json!("PT0S"));
    if let Some(z) = zone {
        probe.insert("timeZone".into(), json!(z));
    }
    let year = event::year_of(civil).saturating_add(1);
    let series = event::Series::read(&probe, year).ok()?;
    series
        .instances(civil - 2 * 86_400, civil + 2 * 86_400, &ViewerZone::utc())
        .first()
        .map(|i| i.start)
}

/// The `RECURRENCE-ID` line of an invitation for one occurrence, if it is
/// one: a date for an all-day event, else the instant in UTC.
fn recurrence_line(body: &Map<String, Value>) -> Option<String> {
    let id = text(body, "recurrenceId")?;
    if body.get("showWithoutTime").and_then(Value::as_bool) == Some(true) {
        let date: String = compact(id).chars().take(8).collect();
        return Some(format!("RECURRENCE-ID;VALUE=DATE:{date}"));
    }
    let zone = text(body, "recurrenceIdTimeZone").or_else(|| text(body, "timeZone"));
    let at = instant(id, zone)?;
    Some(format!("RECURRENCE-ID:{}", utc_stamp(at)))
}

fn partstat(status: &ParticipationStatus) -> &'static str {
    match status {
        ParticipationStatus::Accepted => "ACCEPTED",
        ParticipationStatus::Declined => "DECLINED",
        ParticipationStatus::Tentative => "TENTATIVE",
        ParticipationStatus::Delegated => "DELEGATED",
        ParticipationStatus::NeedsAction | ParticipationStatus::Other(_) => "NEEDS-ACTION",
    }
}

/// One address and nothing else: no line break, list, angle brackets or
/// quotes, so it can become neither another iCalendar line nor another
/// recipient.
fn plain_address(address: &str) -> bool {
    address.matches('@').count() == 1
        && !address.starts_with('@')
        && !address.ends_with('@')
        && !address
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || ",;:<>\"()[]\\".contains(c))
}

/// The organizer of an invitation, if it is one plain address: the reply is
/// written to it and sent to it, so a value from the sender's calendar data
/// with a line break, a list or angle brackets is refused rather than
/// becoming another iCalendar line or another recipient.
fn organizer_of(view: &event::EventView) -> Result<&str, ItipError> {
    let organizer = view
        .organizer
        .as_deref()
        .ok_or(ItipError::Invalid("the invitation names no organizer"))?;
    if plain_address(organizer) {
        Ok(organizer)
    } else {
        Err(ItipError::Invalid(
            "the invitation names no valid organizer",
        ))
    }
}

/// The iCalendar object for `answer` to the invitation `body` (JSCalendar,
/// as `pim::invite` reads it), from `me`, stamped at `now` (seconds).
///
/// # Errors
///
/// Fails when the invitation has no `uid` or no organizer, or the proposed
/// time ends before it starts.
pub fn build(
    body: &Map<String, Value>,
    me: &Attendee,
    answer: &Answer,
    now: i64,
) -> Result<String, ItipError> {
    let view = event::view(body);
    let uid = view
        .uid
        .as_deref()
        .ok_or(ItipError::Invalid("the invitation has no identifier"))?;
    let organizer = organizer_of(&view)?;
    let sequence = body.get("sequence").and_then(Value::as_u64).unwrap_or(0);
    let method = match answer {
        Answer::Reply(_) => "REPLY",
        Answer::Counter { .. } => "COUNTER",
    };
    let mut lines: Vec<String> = vec![
        "BEGIN:VCALENDAR".into(),
        "VERSION:2.0".into(),
        "PRODID:-//nomailer//nomailer//EN".into(),
        format!("METHOD:{method}"),
        "BEGIN:VEVENT".into(),
        format!("UID:{}", escape_text(uid)),
        format!("SEQUENCE:{sequence}"),
        format!("DTSTAMP:{}", utc_stamp(now)),
    ];
    if let Some(line) = recurrence_line(body) {
        lines.push(line);
    }
    lines.push(format!("ORGANIZER:mailto:{organizer}"));
    let cn = me
        .name
        .as_deref()
        .filter(|n| !n.trim().is_empty())
        .map(|n| format!(";CN={}", param(n.trim())))
        .unwrap_or_default();
    match answer {
        Answer::Reply(status) => {
            lines.push(format!(
                "ATTENDEE;PARTSTAT={}{cn}:mailto:{}",
                partstat(status),
                me.email
            ));
        }
        Answer::Counter { start, end } => {
            if end < start {
                return Err(ItipError::Invalid("the proposed end is before the start"));
            }
            lines.push(format!(
                "ATTENDEE;PARTSTAT=TENTATIVE{cn}:mailto:{}",
                me.email
            ));
            lines.push(format!("SUMMARY:{}", escape_text(&view.title)));
            lines.push(format!("DTSTART:{}", utc_stamp(*start)));
            lines.push(format!("DTEND:{}", utc_stamp(*end)));
        }
    }
    lines.push("END:VEVENT".into());
    lines.push("END:VCALENDAR".into());
    let mut out = String::new();
    for line in &lines {
        fold(line, &mut out);
    }
    Ok(out)
}

/// The subject of the message for `answer`.
#[must_use]
pub fn subject(answer: &Answer, title: &str) -> String {
    let label = match answer {
        Answer::Reply(ParticipationStatus::Accepted) => "Accepted",
        Answer::Reply(ParticipationStatus::Tentative) => "Tentative",
        Answer::Reply(ParticipationStatus::Declined) => "Declined",
        Answer::Reply(_) => "Reply",
        Answer::Counter { .. } => "New time proposed",
    };
    format!("{label}: {title}")
}

fn body_text(answer: &Answer) -> &'static str {
    match answer {
        Answer::Reply(ParticipationStatus::Accepted) => "I have accepted this invitation.",
        Answer::Reply(ParticipationStatus::Tentative) => {
            "I have tentatively accepted this invitation."
        }
        Answer::Reply(ParticipationStatus::Declined) => "I have declined this invitation.",
        Answer::Reply(_) => "This is my answer to the invitation.",
        Answer::Counter { .. } => "I propose a new time for this meeting.",
    }
}

/// Queues the iMIP message for `answer` as a draft to the organizer and
/// sends it through the mail queue at once. It is sent from the identity
/// whose address is the participant's (`me`), else from the account's
/// default identity. Returns the draft.
///
/// # Errors
///
/// Fails when the message cannot be built, the account has no sending
/// identity, or the store fails.
pub fn queue<S: Store, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    account: AccountId,
    invitation: &Map<String, Value>,
    me: &Attendee,
    answer: &Answer,
) -> Result<DraftId, ItipError> {
    let view = event::view(invitation);
    let organizer = organizer_of(&view)?.to_owned();
    let identities = store.identities(account).map_err(QueueError::from)?;
    let identity = identities
        .iter()
        .find(|i| i.email.eq_ignore_ascii_case(&me.email))
        .or_else(|| identities.first())
        .ok_or(ItipError::Invalid(
            "the account has no sending address; sync the account first",
        ))?;
    let from = Attendee {
        email: identity.email.clone(),
        name: me.name.clone().or_else(|| identity.name.clone()),
    };
    let ics = build(invitation, &from, answer, clock.now_unix_millis() / 1000)?;
    let draft = queue::create_draft(store, random, clock, account)?;
    let content_type = match answer {
        Answer::Reply(_) => "text/calendar; method=REPLY; charset=utf-8",
        Answer::Counter { .. } => "text/calendar; method=COUNTER; charset=utf-8",
    };
    // Stored directly: `queue::add_attachment` would guess the type from
    // the name and lose the method.
    store
        .add_draft_attachment(
            draft,
            "invite.ics",
            content_type,
            ics.as_bytes(),
            clock.now_unix_millis(),
        )
        .map_err(QueueError::from)?
        .ok_or(QueueError::NotEditable)?;
    queue::send_draft(
        store,
        clock,
        draft,
        DraftContent {
            plain_text: false,
            sensitivity: Default::default(),
            importance: Default::default(),
            on_behalf_of: None,
            identity: Some(identity.id),
            to: vec![EmailAddress {
                name: None,
                email: organizer,
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: subject(answer, &view.title),
            body_html: format!("<p>{}</p>", body_text(answer)),
            receipts: ReceiptRequests::default(),
        },
    )?;
    Ok(draft)
}

/// The organizer's message an iMIP-scheduled change sends (card p5-15,
/// D83, "Scheduling").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OrganizerMessage {
    /// `REQUEST` or `CANCEL`.
    pub method: &'static str,
    /// An invitation to people the event did not have before.
    pub new: bool,
    pub to: Vec<EmailAddress>,
    pub subject: String,
    /// The `text/calendar` part.
    pub ics: String,
}

impl OrganizerMessage {
    fn content_type(&self) -> String {
        format!("text/calendar; method={}; charset=utf-8", self.method)
    }

    fn body_text(&self) -> &'static str {
        match (self.method, self.new) {
            ("CANCEL", _) => "This meeting has been cancelled.",
            (_, true) => "You are invited to this meeting.",
            _ => "This meeting has been updated.",
        }
    }
}

/// `after` with its `sequence` one above `before`'s (RFC 5546 section
/// 2.1.4): an organizer's update or cancellation sent as iMIP must carry a
/// higher sequence than what attendees hold. A new event (`before` is
/// `None`) keeps its own, or none.
#[must_use]
pub fn next_sequence(
    before: Option<&Map<String, Value>>,
    after: &Map<String, Value>,
) -> Map<String, Value> {
    let mut out = after.clone();
    if let Some(b) = before {
        let old = b.get("sequence").and_then(Value::as_u64).unwrap_or(0);
        let own = after.get("sequence").and_then(Value::as_u64).unwrap_or(0);
        out.insert("sequence".into(), json!(own.max(old + 1)));
    }
    out
}

/// The attendees' plain addresses (rooms and resources included, the
/// organizer left out), lower-cased for comparing, with the name to send
/// to.
fn recipients(body: &Map<String, Value>) -> Vec<EmailAddress> {
    let mut out: Vec<EmailAddress> = Vec::new();
    for p in super::schedule::attendees(body) {
        let Some(email) = p.email.filter(|e| plain_address(e)) else {
            continue;
        };
        if out.iter().any(|o| o.email.eq_ignore_ascii_case(&email)) {
            continue;
        }
        out.push(EmailAddress {
            name: p.name,
            email,
        });
    }
    out
}

/// The iCalendar object of an organizer's message: the event as it is
/// sent, without the organizer's own alarms, and with `METHOD`.
fn organizer_ics(body: &Map<String, Value>, method: &str, now: i64) -> Result<String, ItipError> {
    let mut sent = body.clone();
    for key in ["alerts", "useDefaultAlerts", "keywords", "color"] {
        sent.remove(key);
    }
    let text = super::icalendar::write_event_as(
        &sent,
        None,
        &[],
        &utc_stamp(now),
        super::icalendar::Agent::Message,
    )
    .map_err(|_| ItipError::Invalid("the event cannot be written as an invitation"))?;
    let head = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\n";
    let rest = text.strip_prefix(head).ok_or(ItipError::Invalid(
        "the event cannot be written as an invitation",
    ))?;
    Ok(format!("{head}METHOD:{method}\r\n{rest}"))
}

/// `before` as a cancellation sent to `to` alone: `status` cancelled, its
/// overrides left out (the whole series is cancelled), and of its
/// participants only the organizer's entry and `to`.
fn cancelled(body: &Map<String, Value>, to: &[EmailAddress]) -> Map<String, Value> {
    let mut out = body.clone();
    out.insert("status".into(), json!("cancelled"));
    out.remove("recurrenceOverrides");
    let view = event::view(body);
    let attending: Vec<String> = super::schedule::attendees(body)
        .into_iter()
        .map(|p| p.key)
        .collect();
    if let Some(Value::Object(participants)) = out.get_mut("participants") {
        participants.retain(|key, _| {
            if !attending.contains(key) {
                return true;
            }
            view.participants
                .iter()
                .find(|p| &p.key == key)
                .and_then(|p| p.email.as_deref())
                .is_some_and(|e| to.iter().any(|t| t.email.eq_ignore_ascii_case(e)))
        });
    }
    out
}

/// The messages an organizer's change sends as iMIP, from the event before
/// the change (`None` for a new event) and after it (`None` for a deleted
/// one), at `now` (seconds). `after`, or `before` for a deletion, must
/// already carry the sequence to send ([`next_sequence`]).
///
/// - A new event: `REQUEST` to every attendee (subject "Invitation").
/// - A changed event: `REQUEST` to the attendees it had ("Updated
///   invitation") and to those added ("Invitation"), `CANCEL` to those
///   removed ("Cancelled").
/// - A deleted event: `CANCEL` to every attendee.
///
/// An event without attendees sends nothing.
///
/// # Errors
///
/// Fails when the event has no `uid`, names no plain organizer address, or
/// cannot be written as iCalendar.
pub fn organizer_messages(
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
    now: i64,
) -> Result<Vec<OrganizerMessage>, ItipError> {
    let Some(current) = after.or(before) else {
        return Ok(Vec::new());
    };
    let view = event::view(current);
    if view.uid.is_none() {
        return Err(ItipError::Invalid("the event has no identifier"));
    }
    let title = view.title.clone();
    let old = before.map(recipients).unwrap_or_default();
    let new = after.map(recipients).unwrap_or_default();
    let has = |list: &[EmailAddress], e: &str| list.iter().any(|a| a.email.eq_ignore_ascii_case(e));
    let removed: Vec<EmailAddress> = old
        .iter()
        .filter(|a| !has(&new, &a.email))
        .cloned()
        .collect();
    if new.is_empty() && removed.is_empty() {
        return Ok(Vec::new());
    }
    organizer_of(&view)?;
    let mut out = Vec::new();
    if let Some(after) = after
        && !new.is_empty()
    {
        let ics = organizer_ics(after, "REQUEST", now)?;
        let (kept, added): (Vec<EmailAddress>, Vec<EmailAddress>) = new
            .into_iter()
            .partition(|a| before.is_some() && has(&old, &a.email));
        if !kept.is_empty() {
            out.push(OrganizerMessage {
                method: "REQUEST",
                new: false,
                to: kept,
                subject: format!("Updated invitation: {title}"),
                ics: ics.clone(),
            });
        }
        if !added.is_empty() {
            out.push(OrganizerMessage {
                method: "REQUEST",
                new: true,
                to: added,
                subject: format!("Invitation: {title}"),
                ics,
            });
        }
    }
    if !removed.is_empty() {
        let source = after.unwrap_or(current);
        let mut body = cancelled(before.unwrap_or(source), &removed);
        if let Some(seq) = source.get("sequence") {
            body.insert("sequence".into(), seq.clone());
        }
        out.push(OrganizerMessage {
            method: "CANCEL",
            new: false,
            to: removed,
            subject: format!("Cancelled: {title}"),
            ics: organizer_ics(&body, "CANCEL", now)?,
        });
    }
    Ok(out)
}

/// Queues the messages of [`organizer_messages`] as drafts of `account`
/// (the mail account that sends the calendar account's invitations) and
/// sends them through the mail queue at once, each from the identity whose
/// address is the organizer's. Returns the drafts.
///
/// # Errors
///
/// Fails when a message cannot be built, the account has no identity for
/// the organizer's address, or the store fails.
pub fn queue_organizer<S: Store, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    account: AccountId,
    before: Option<&Map<String, Value>>,
    after: Option<&Map<String, Value>>,
) -> Result<Vec<DraftId>, ItipError> {
    let messages = organizer_messages(before, after, clock.now_unix_millis() / 1000)?;
    if messages.is_empty() {
        return Ok(Vec::new());
    }
    let view = event::view(after.or(before).unwrap_or(&Map::new()));
    let organizer = organizer_of(&view)?.to_owned();
    let identity = store
        .identities(account)
        .map_err(QueueError::from)?
        .into_iter()
        .find(|i| i.email.eq_ignore_ascii_case(&organizer))
        .ok_or(ItipError::Invalid(
            "the mail account has no sending address for the organizer",
        ))?;
    let mut drafts = Vec::new();
    for m in messages {
        let draft = queue::create_draft(store, random, clock, account)?;
        // Stored directly: `queue::add_attachment` would guess the type
        // from the name and lose the method.
        store
            .add_draft_attachment(
                draft,
                "invite.ics",
                &m.content_type(),
                m.ics.as_bytes(),
                clock.now_unix_millis(),
            )
            .map_err(QueueError::from)?
            .ok_or(QueueError::NotEditable)?;
        queue::send_draft(
            store,
            clock,
            draft,
            DraftContent {
                plain_text: false,
                sensitivity: Default::default(),
                importance: Default::default(),
                on_behalf_of: None,
                identity: Some(identity.id),
                to: m.to.clone(),
                cc: Vec::new(),
                bcc: Vec::new(),
                body_html: format!("<p>{}</p>", m.body_text()),
                subject: m.subject,
                receipts: ReceiptRequests::default(),
            },
        )?;
        drafts.push(draft);
    }
    Ok(drafts)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    fn invitation() -> Map<String, Value> {
        map(json!({
            "@type": "Event", "uid": "design-review@example.test", "sequence": 2,
            "title": "Design review; Q1, plans",
            "start": "2027-11-26T14:00:00", "timeZone": "Europe/Paris", "duration": "PT1H",
            "organizerCalendarAddress": "mailto:organizer@example.test",
            "participants": {
                "a": {"sendTo": {"imip": "mailto:me@example.test"}, "roles": {"attendee": true}}
            }
        }))
    }

    fn me() -> Attendee {
        Attendee {
            email: "me@example.test".into(),
            name: Some("Me \"Myself\"".into()),
        }
    }

    // 2027-11-20T08:00:00Z
    const NOW: i64 = 1_826_697_600;

    #[test]
    fn an_organizer_that_is_not_one_plain_address_is_refused() {
        for bad in [
            "mailto:o@example.test\r\nATTENDEE:mailto:x@evil.test",
            "mailto:a@example.test,b@evil.test",
            "mailto:Name <o@example.test>",
            "mailto:organizer",
            "mailto:a@b@example.test",
        ] {
            let mut body = invitation();
            body.insert("organizerCalendarAddress".into(), json!(bad));
            let answer = Answer::Reply(ParticipationStatus::Accepted);
            assert!(build(&body, &me(), &answer, NOW).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn builds_a_reply() {
        let ics = build(
            &invitation(),
            &me(),
            &Answer::Reply(ParticipationStatus::Accepted),
            NOW,
        )
        .unwrap();
        assert_eq!(
            ics,
            concat!(
                "BEGIN:VCALENDAR\r\n",
                "VERSION:2.0\r\n",
                "PRODID:-//nomailer//nomailer//EN\r\n",
                "METHOD:REPLY\r\n",
                "BEGIN:VEVENT\r\n",
                "UID:design-review@example.test\r\n",
                "SEQUENCE:2\r\n",
                "DTSTAMP:20271120T080000Z\r\n",
                "ORGANIZER:mailto:organizer@example.test\r\n",
                "ATTENDEE;PARTSTAT=ACCEPTED;CN=\"Me Myself\":mailto:me@example.test\r\n",
                "END:VEVENT\r\n",
                "END:VCALENDAR\r\n",
            )
        );
    }

    #[test]
    fn builds_a_counter_for_one_occurrence() {
        let mut body = invitation();
        body.insert("recurrenceId".into(), json!("2027-11-26T14:00:00"));
        let start = NOW + 7 * 86_400;
        let ics = build(
            &body,
            &me(),
            &Answer::Counter {
                start,
                end: start + 1800,
            },
            NOW,
        )
        .unwrap();
        assert!(ics.contains("METHOD:COUNTER\r\n"), "{ics}");
        // 14:00 in Paris in November is 13:00 UTC.
        assert!(ics.contains("RECURRENCE-ID:20271126T130000Z\r\n"), "{ics}");
        assert!(
            ics.contains("SUMMARY:Design review\\; Q1\\, plans\r\n"),
            "{ics}"
        );
        assert!(ics.contains("DTSTART:20271127T080000Z\r\nDTEND:20271127T083000Z\r\n"));
        assert!(ics.contains("ATTENDEE;PARTSTAT=TENTATIVE;"));
        assert!(
            build(
                &body,
                &me(),
                &Answer::Counter {
                    start,
                    end: start - 1
                },
                NOW
            )
            .is_err()
        );
    }

    #[test]
    fn the_reply_parses_back() {
        let ics = build(
            &invitation(),
            &me(),
            &Answer::Reply(ParticipationStatus::Declined),
            NOW,
        )
        .unwrap();
        let cst = ical::tree::cst::IcalCst::parse(ics.as_bytes());
        assert!(cst.is_ok());
    }

    #[test]
    fn long_lines_fold_without_splitting_characters() {
        let mut out = String::new();
        let line = format!("SUMMARY:{}", "é".repeat(60));
        fold(&line, &mut out);
        for l in out.split("\r\n").filter(|l| !l.is_empty()) {
            assert!(l.len() <= 75, "{}", l.len());
        }
        let unfolded = out.replace("\r\n ", "");
        assert_eq!(unfolded.trim_end(), line);
    }

    #[test]
    fn needs_an_organizer_and_a_uid() {
        let mut body = invitation();
        body.remove("organizerCalendarAddress");
        let r = build(
            &body,
            &me(),
            &Answer::Reply(ParticipationStatus::Accepted),
            NOW,
        );
        assert_eq!(
            r,
            Err(ItipError::Invalid("the invitation names no organizer"))
        );
        assert_eq!(
            subject(&Answer::Reply(ParticipationStatus::Tentative), "X"),
            "Tentative: X"
        );
    }

    fn meeting() -> Map<String, Value> {
        map(json!({
            "@type": "Event", "uid": "plan@example.test", "sequence": 1,
            "title": "Plan",
            "start": "2027-11-26T14:00:00", "timeZone": "Europe/Paris", "duration": "PT1H",
            "organizerCalendarAddress": "mailto:me@example.test",
            "alerts": {"a": {"@type": "Alert", "trigger": {"@type": "OffsetTrigger", "offset": "-PT15M"}}},
            "participants": {
                "o": {"@type": "Participant", "sendTo": {"imip": "mailto:me@example.test"}, "roles": {"owner": true, "attendee": true}, "participationStatus": "accepted"},
                "a": {"@type": "Participant", "name": "Ann", "sendTo": {"imip": "mailto:ann@example.test"}, "roles": {"attendee": true}, "participationStatus": "accepted", "scheduleAgent": "client"},
                "b": {"@type": "Participant", "sendTo": {"imip": "mailto:bob@example.test"}, "roles": {"attendee": true}}
            }
        }))
    }

    fn lines(ics: &str) -> Vec<&str> {
        ics.split("\r\n").collect()
    }

    #[test]
    fn a_new_meeting_invites_every_attendee() {
        let m = organizer_messages(None, Some(&meeting()), NOW).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].method, "REQUEST");
        assert!(m[0].new);
        assert_eq!(m[0].subject, "Invitation: Plan");
        let to: Vec<&str> = m[0].to.iter().map(|a| a.email.as_str()).collect();
        assert_eq!(to, ["ann@example.test", "bob@example.test"]);
        let l = lines(&m[0].ics);
        assert_eq!(
            &l[..3],
            ["BEGIN:VCALENDAR", "VERSION:2.0", "METHOD:REQUEST"]
        );
        assert!(
            l.iter()
                .any(|x| x.starts_with("ORGANIZER") && x.ends_with("mailto:me@example.test"))
        );
        assert!(l.iter().filter(|x| x.starts_with("ATTENDEE")).count() >= 2);
        assert!(!m[0].ics.contains("SCHEDULE-AGENT"), "{}", m[0].ics);
        assert!(!m[0].ics.contains("VALARM"), "the organizer's alarms stay");
        assert!(l.contains(&"SEQUENCE:1"));
        assert!(l.contains(&"UID:plan@example.test"));
    }

    #[test]
    fn an_update_tells_kept_added_and_removed_people() {
        let before = meeting();
        let mut after = meeting();
        let p = after["participants"].as_object_mut().unwrap();
        p.remove("b");
        p.insert("c".into(), json!({"@type": "Participant", "sendTo": {"imip": "mailto:cy@example.test"}, "roles": {"attendee": true}}));
        let after = next_sequence(Some(&before), &after);
        assert_eq!(after["sequence"], json!(2));
        let m = organizer_messages(Some(&before), Some(&after), NOW).unwrap();
        let summary: Vec<(&str, bool, Vec<&str>)> = m
            .iter()
            .map(|m| {
                (
                    m.method,
                    m.new,
                    m.to.iter().map(|a| a.email.as_str()).collect(),
                )
            })
            .collect();
        assert_eq!(
            summary,
            [
                ("REQUEST", false, vec!["ann@example.test"]),
                ("REQUEST", true, vec!["cy@example.test"]),
                ("CANCEL", false, vec!["bob@example.test"]),
            ]
        );
        assert_eq!(m[0].subject, "Updated invitation: Plan");
        let cancel = &m[2].ics;
        assert!(lines(cancel).contains(&"METHOD:CANCEL"));
        assert!(lines(cancel).contains(&"STATUS:CANCELLED"));
        assert!(lines(cancel).contains(&"SEQUENCE:2"));
        assert!(cancel.contains("bob@example.test") && !cancel.contains("ann@example.test"));
    }

    #[test]
    fn a_deleted_meeting_cancels_for_everyone_and_a_lone_event_sends_nothing() {
        let before = next_sequence(Some(&meeting()), &meeting());
        let m = organizer_messages(Some(&before), None, NOW).unwrap();
        assert_eq!(m.len(), 1);
        assert_eq!(m[0].method, "CANCEL");
        assert_eq!(m[0].subject, "Cancelled: Plan");
        assert_eq!(m[0].to.len(), 2);
        let mut alone = meeting();
        alone.remove("participants");
        assert!(
            organizer_messages(None, Some(&alone), NOW)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn organizer_messages_refuse_a_bad_organizer_or_skip_bad_attendees() {
        let mut body = meeting();
        body.insert(
            "organizerCalendarAddress".into(),
            json!("mailto:me@example.test\r\nX:y"),
        );
        assert!(organizer_messages(None, Some(&body), NOW).is_err());
        let mut body = meeting();
        body["participants"]["b"]["sendTo"]["imip"] = json!("mailto:a@x.test, c@y.test");
        let m = organizer_messages(None, Some(&body), NOW).unwrap();
        assert_eq!(m[0].to.len(), 1);
    }
}
