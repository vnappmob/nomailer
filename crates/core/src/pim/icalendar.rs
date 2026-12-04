//! One iCalendar object (a CalDAV resource: one event with its overrides and
//! the zones it uses) read into the JSCalendar body the store keeps (card
//! p5-15, D83).
//!
//! The conversion is `ical-rs`'s (D20), with one correction found by the
//! fidelity check of slice 0: `ical-rs` 0.7.1 reads an `RRULE` whose
//! `UNTIL` is in UTC (`…Z`, which RFC 5545 section 3.3.10 requires when
//! `DTSTART` has a `TZID`) as the same digits on the event's local clock,
//! so in a zone east of UTC the last occurrence was lost. The reader puts
//! the instant on the event's clock instead. See "Slice 0: fidelity" under
//! "CalDAV and CardDAV (card p5-15, D83)" in the architecture document.

use ical::jscalendar::IcalJscalendarVersion;
use ical::recur::IcalRecurDateTime;
use ical::tree::cst::IcalCst;
use ical::tz::IcalTz;
use serde_json::{Map, Value};

use super::text;

/// Why an iCalendar object gives no event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ObjectError {
    /// Not iCalendar.
    NotCalendar,
    /// A calendar without an event: the component it holds instead
    /// (`VTODO`, `VJOURNAL`, …), for counting.
    NotEvent(String),
}

/// The `UNTIL` of the main (non-override) `VEVENT` of each `UID`, when it
/// is in UTC, read from the text itself: the conversion loses the `Z`.
fn utc_untils(text: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut unfolded: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if (raw.starts_with(' ') || raw.starts_with('\t'))
            && let Some(last) = unfolded.last_mut()
        {
            last.push_str(&raw[1..]);
        } else {
            unfolded.push(raw.to_owned());
        }
    }
    let mut depth_event = false;
    let mut nested = 0usize;
    let (mut uid, mut until, mut override_) = (None::<String>, None::<String>, false);
    for line in &unfolded {
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("BEGIN:") {
            if upper == "BEGIN:VEVENT" && !depth_event {
                depth_event = true;
                nested = 0;
                (uid, until, override_) = (None, None, false);
            } else if depth_event {
                nested += 1;
            }
            continue;
        }
        if upper.starts_with("END:") {
            if depth_event && nested > 0 {
                nested -= 1;
            } else if upper == "END:VEVENT" && depth_event {
                depth_event = false;
                if !override_ && let (Some(u), Some(t)) = (uid.take(), until.take()) {
                    out.push((u, t));
                }
            }
            continue;
        }
        if !depth_event || nested > 0 {
            continue;
        }
        let name = upper.split([';', ':']).next().unwrap_or("");
        let value = line.split_once(':').map_or("", |(_, v)| v);
        match name {
            "UID" => uid = Some(value.trim().to_owned()),
            "RECURRENCE-ID" => override_ = true,
            "RRULE" => {
                until = value
                    .split(';')
                    .find_map(|p| {
                        let (k, v) = p.split_once('=')?;
                        k.eq_ignore_ascii_case("UNTIL").then(|| v.trim().to_owned())
                    })
                    .filter(|v| v.ends_with(['Z', 'z']));
            }
            _ => {}
        }
    }
    out
}

/// Puts each rule's `until` of `body` on the event's clock when the text
/// gave it in UTC. An event without a zone, or in a zone neither the file
/// nor the bundled data defines, is left as it is.
fn fix_until(body: &mut Map<String, Value>, utc: &str, zones: &[IcalTz]) {
    let Some(zone_name) = text(body, "timeZone").map(str::to_owned) else {
        return;
    };
    let Ok(instant) = IcalRecurDateTime::parse(utc) else {
        return;
    };
    let zone = zones
        .iter()
        .find(|z| z.id == zone_name)
        .cloned()
        .or_else(|| ical::tzdb::zone(&zone_name, instant.year.saturating_add(1)));
    let Some(zone) = zone else {
        return;
    };
    let at = zone.local(instant.seconds());
    let local = format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        at.year, at.month, at.day, at.hour, at.minute, at.second
    );
    let mut fix = |rule: &mut Value| {
        if let Value::Object(r) = rule
            && r.contains_key("until")
        {
            r.insert("until".into(), Value::String(local.clone()));
        }
    };
    if let Some(rule) = body.get_mut("recurrenceRule") {
        fix(rule);
    }
    if let Some(Value::Array(rules)) = body.get_mut("recurrenceRules") {
        rules.iter_mut().for_each(&mut fix);
    }
}

/// Reads the event of one iCalendar object. An object with several events
/// (which CalDAV does not allow, RFC 4791 section 4.1) gives the first.
///
/// # Errors
///
/// [`ObjectError::NotCalendar`] when the bytes are not iCalendar,
/// [`ObjectError::NotEvent`] when they hold no event.
pub fn read_event(bytes: &[u8]) -> Result<Map<String, Value>, ObjectError> {
    let cst = IcalCst::parse(bytes).map_err(|_| ObjectError::NotCalendar)?;
    let ical = cst.decode();
    let group = ical.to_jscalendar_as(IcalJscalendarVersion::V2_0);
    let entries = group
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut other: Option<String> = None;
    for entry in entries.into_iter().filter_map(|e| match e {
        Value::Object(m) => Some(m),
        _ => None,
    }) {
        match text(&entry, "@type") {
            Some("Event") => {}
            Some("Task") => {
                other.get_or_insert_with(|| "VTODO".into());
                continue;
            }
            Some(t) => {
                other.get_or_insert_with(|| t.to_owned());
                continue;
            }
            None => continue,
        }
        let mut body = entry;
        for key in ["id", "method", "calendarIds"] {
            body.remove(key);
        }
        let source = String::from_utf8_lossy(bytes);
        let uid = text(&body, "uid").unwrap_or_default().to_owned();
        if let Some((_, utc)) = utc_untils(&source).into_iter().find(|(u, _)| *u == uid) {
            let zones = IcalTz::of_components(&ical.components);
            fix_until(&mut body, &utc, &zones);
        }
        return Ok(body);
    }
    // A calendar with only kept components (`VJOURNAL`, `VFREEBUSY`).
    Err(ObjectError::NotEvent(
        other.unwrap_or_else(|| "VCALENDAR".into()),
    ))
}

/// One content line, unfolded, split at its name.
#[derive(Debug, Clone)]
struct Line {
    /// The property name in upper case (`BEGIN`, `DTSTART`, …).
    name: String,
    /// The whole line as written.
    text: String,
}

fn unfold(text: &str) -> Vec<Line> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if (raw.starts_with(' ') || raw.starts_with('\t'))
            && let Some(last) = out.last_mut()
        {
            last.push_str(&raw[1..]);
        } else if !raw.is_empty() {
            out.push(raw.to_owned());
        }
    }
    out.into_iter()
        .map(|text| {
            let end = text.find([';', ':']).unwrap_or(text.len());
            Line {
                name: text[..end].to_ascii_uppercase(),
                text,
            }
        })
        .collect()
}

/// The value of a `BEGIN` or `END` line, in upper case.
fn component(line: &Line) -> String {
    line.text
        .split_once(':')
        .map(|(_, v)| v.trim().to_ascii_uppercase())
        .unwrap_or_default()
}

/// A component at the top of a calendar, with every line of it (its
/// `BEGIN` and `END` included).
#[derive(Debug, Clone)]
struct Block {
    name: String,
    lines: Vec<Line>,
}

impl Block {
    /// The value of the first property `name` at the block's own level.
    fn value(&self, name: &str) -> Option<&str> {
        let mut depth = 0usize;
        for l in &self.lines {
            match l.name.as_str() {
                "BEGIN" => depth += 1,
                "END" => depth = depth.saturating_sub(1),
                n if depth == 1 && n == name => {
                    return l.text.split_once(':').map(|(_, v)| v);
                }
                _ => {}
            }
        }
        None
    }

    /// The block's own properties (not those of nested components) named
    /// `name`.
    fn own(&self, name: &str) -> Vec<Line> {
        let mut depth = 0usize;
        let mut out = Vec::new();
        for l in &self.lines {
            match l.name.as_str() {
                "BEGIN" => depth += 1,
                "END" => depth = depth.saturating_sub(1),
                n if depth == 1 && n == name => out.push(l.clone()),
                _ => {}
            }
        }
        out
    }
}

/// The calendar's own properties and its top-level components.
fn split(text: &str) -> (Vec<Line>, Vec<Block>) {
    let mut props = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let mut depth = 0usize;
    for line in unfold(text) {
        match line.name.as_str() {
            "BEGIN" => {
                depth += 1;
                if depth == 2 {
                    blocks.push(Block {
                        name: component(&line),
                        lines: Vec::new(),
                    });
                }
            }
            "END" => {
                if depth >= 2
                    && let Some(b) = blocks.last_mut()
                {
                    b.lines.push(line);
                }
                depth = depth.saturating_sub(1);
                continue;
            }
            _ => {}
        }
        if depth >= 2 {
            if let Some(b) = blocks.last_mut() {
                b.lines.push(line);
            }
        } else if depth == 1 && line.name != "BEGIN" {
            props.push(line);
        }
    }
    (props, blocks)
}

/// Folds a content line at 75 octets (RFC 5545 section 3.1), never inside
/// a character.
fn fold(line: &str, out: &mut String) {
    let mut width = 0usize;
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

/// The `TZID`s an event's lines name.
fn tzids(lines: &[Line]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for l in lines {
        let Some((head, _)) = l.text.split_once(':') else {
            continue;
        };
        for param in head.split(';').skip(1) {
            if let Some((k, v)) = param.split_once('=')
                && k.eq_ignore_ascii_case("TZID")
            {
                let v = v.trim_matches('"').to_owned();
                if !out.contains(&v) {
                    out.push(v);
                }
            }
        }
    }
    out
}

/// Unix seconds of a local `YYYY-MM-DDTHH:MM:SS`, read as UTC: close enough
/// to choose the era a zone's definition describes.
fn rough_seconds(local: &str) -> i64 {
    let n = |r: std::ops::Range<usize>| local.get(r).and_then(|t| t.parse::<i64>().ok());
    let (Some(y), Some(m), Some(d)) = (n(0..4), n(5..7), n(8..10)) else {
        return 0;
    };
    // Days from civil (Howard Hinnant's algorithm).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    (era * 146_097 + doe - 719_468) * 86_400
}

/// Who sends the scheduling messages of a written event (RFC 6638 section
/// 7.1; card p5-15, D83, "Scheduling").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Agent {
    /// Nobody: every `ATTENDEE` and `ORGANIZER` carries
    /// `SCHEDULE-AGENT=CLIENT`, so a server that schedules sends nothing
    /// for a write the user did not ask to send.
    Client,
    /// The server: no `SCHEDULE-AGENT` on any `ATTENDEE` or the
    /// `ORGANIZER`, so a server that schedules sends invitations, updates
    /// and cancellations. The reference server sends nothing at all while
    /// the `ORGANIZER` carries `SCHEDULE-AGENT=CLIENT` (checked
    /// 2026-12-04).
    Server,
    /// The text of an iMIP message: no `SCHEDULE-AGENT`,
    /// `SCHEDULE-STATUS` or `SCHEDULE-FORCE-SEND` parameter, which belong
    /// to a calendar server's copy, not to a message (RFC 6638 section 7).
    Message,
    /// As the server wrote them: an attendee's copy of someone else's
    /// meeting. The reference server refuses an attendee's change to any
    /// `SCHEDULE-AGENT` (`412` with `allowed-attendee-scheduling-object-change`)
    /// and sends the attendee's reply itself when their participation
    /// changes (checked 2026-12-04).
    Keep,
}

/// The head (name and parameters) and the value of a content line: split
/// at the first `:` outside a quoted parameter value (RFC 5545 section
/// 3.1).
fn head_and_value(text: &str) -> Option<(&str, &str)> {
    let mut quoted = false;
    for (i, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ':' if !quoted => return Some((&text[..i], &text[i + 1..])),
            _ => {}
        }
    }
    None
}

/// The parameters of a head, split at `;` outside quotes; the first part
/// is the name.
fn head_parts(head: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut quoted, mut from) = (false, 0usize);
    for (i, c) in head.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted => {
                out.push(&head[from..i]);
                from = i + 1;
            }
            _ => {}
        }
    }
    out.push(&head[from..]);
    out
}

/// An `ATTENDEE` or `ORGANIZER` line with the scheduling parameters `agent`
/// asks for; other lines are returned as they are.
fn scheduled(line: &Line, agent: Agent) -> Line {
    if agent == Agent::Keep || !matches!(line.name.as_str(), "ATTENDEE" | "ORGANIZER") {
        return line.clone();
    }
    let Some((head, value)) = head_and_value(&line.text) else {
        return line.clone();
    };
    let dropped: &[&str] = match agent {
        Agent::Client | Agent::Server | Agent::Keep => &["SCHEDULE-AGENT"],
        Agent::Message => &["SCHEDULE-AGENT", "SCHEDULE-STATUS", "SCHEDULE-FORCE-SEND"],
    };
    let parts = head_parts(head);
    let had_client = parts.iter().skip(1).any(|p| {
        p.split_once('=').is_some_and(|(k, v)| {
            k.eq_ignore_ascii_case("SCHEDULE-AGENT") && v.eq_ignore_ascii_case("CLIENT")
        })
    });
    let mut kept: Vec<&str> = parts
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            *i == 0
                || !p
                    .split_once('=')
                    .is_some_and(|(k, _)| dropped.iter().any(|d| k.eq_ignore_ascii_case(d)))
        })
        .map(|(_, p)| *p)
        .collect();
    if agent == Agent::Client {
        if had_client {
            // Kept where it was, so the line reads as the server wrote it.
            return line.clone();
        }
        kept.push("SCHEDULE-AGENT=CLIENT");
    }
    Line {
        name: line.name.clone(),
        text: format!("{}:{value}", kept.join(";")),
    }
}

/// The text of a stored CalDAV resource with every `SCHEDULE-AGENT=CLIENT`
/// of its `ATTENDEE` and `ORGANIZER` lines removed, so that a server that
/// schedules sends the cancellations when it is deleted (RFC 6638 section
/// 3.2.1.4). `None` when no line carries it: the resource can be deleted
/// as it is. Every other line is kept as it was.
#[must_use]
pub fn server_scheduled(text: &str) -> Option<String> {
    let lines = unfold(text);
    let mut changed = false;
    let mut out = String::new();
    for line in &lines {
        let new = scheduled(line, Agent::Server);
        changed |= new.text != line.text;
        fold(&new.text, &mut out);
    }
    changed.then_some(out)
}

/// Whether an `RRULE` line has an `UNTIL` in UTC.
fn utc_until(rule: &str) -> bool {
    let value = rule.split_once(':').map_or("", |(_, v)| v);
    value.split(';').any(|part| {
        part.split_once('=').is_some_and(|(k, v)| {
            k.eq_ignore_ascii_case("UNTIL") && v.to_ascii_uppercase().ends_with('Z')
        })
    })
}

/// Writes an event as one CalDAV resource (card p5-15, D83, "Slice 0:
/// fidelity"). `old` is the resource as the server held it before an
/// update, `patched` the top-level members the update changed, and `stamp`
/// the time of writing in the form `YYYYMMDDTHHMMSSZ`.
///
/// The event is written by `ical-rs` and completed from `old`: the
/// calendar's own properties and the `VTIMEZONE` of each zone used are
/// taken from it, and lines the conversion loses (`DTSTAMP`, the reference
/// server's `JSPROP`, a recurrence rule whose `UNTIL` is in UTC) are kept
/// as they were when the patch did not change their member. A zone the old
/// text does not define is described from the bundled data. `METHOD` is
/// never written (RFC 4791 section 4.1). Every `ATTENDEE` and `ORGANIZER`
/// carries `SCHEDULE-AGENT=CLIENT`: the server sends nothing for a write.
///
/// # Errors
///
/// [`ObjectError::NotEvent`] when the body is not an event the writer can
/// express.
pub fn write_event(
    body: &Map<String, Value>,
    old: Option<&str>,
    patched: &[String],
    stamp: &str,
) -> Result<String, ObjectError> {
    write_event_as(body, old, patched, stamp, Agent::Client)
}

/// As [`write_event`], with the scheduling parameters `agent` asks for.
///
/// # Errors
///
/// As [`write_event`].
pub fn write_event_as(
    body: &Map<String, Value>,
    old: Option<&str>,
    patched: &[String],
    stamp: &str,
    agent: Agent,
) -> Result<String, ObjectError> {
    use ical::ical::Ical;
    let mut entry = body.clone();
    for key in ["id", "calendarIds", "method"] {
        entry.remove(key);
    }
    entry.insert("@type".into(), Value::String("Event".into()));
    let group = serde_json::json!({ "@type": "Group", "entries": [Value::Object(entry)] });
    let written = Ical::from_jscalendar(&group)
        .map_err(|_| ObjectError::NotEvent("VEVENT".into()))?
        .encode()
        .to_bytes();
    let written = String::from_utf8(written).map_err(|_| ObjectError::NotCalendar)?;
    let (_, new_blocks) = split(&written);
    let events: Vec<Block> = new_blocks
        .into_iter()
        .filter(|b| b.name == "VEVENT")
        .collect();
    if events.is_empty() {
        return Err(ObjectError::NotEvent("VCALENDAR".into()));
    }
    let (old_props, old_blocks) = old.map(split).unwrap_or_default();
    let old_master = old_blocks
        .iter()
        .find(|b| b.name == "VEVENT" && b.value("RECURRENCE-ID").is_none());
    let keep = |member: &str| !patched.iter().any(|p| p == member);

    let mut out = String::new();
    fold("BEGIN:VCALENDAR", &mut out);
    fold("VERSION:2.0", &mut out);
    let mut has_prodid = false;
    for p in &old_props {
        if matches!(p.name.as_str(), "VERSION" | "METHOD") {
            continue;
        }
        has_prodid |= p.name == "PRODID";
        fold(&p.text, &mut out);
    }
    if !has_prodid {
        fold("PRODID:-//NoMailer//NoMailer//EN", &mut out);
    }
    let all: Vec<Line> = events.iter().flat_map(|e| e.lines.clone()).collect();
    let anchor = text(body, "start").map_or(0, rough_seconds);
    for tzid in tzids(&all) {
        let kept = old_blocks.iter().find(|b| {
            b.name == "VTIMEZONE"
                && b.value("TZID")
                    .is_some_and(|v| v.trim_matches('"') == tzid.as_str())
        });
        if let Some(b) = kept {
            for l in &b.lines {
                fold(&l.text, &mut out);
            }
        } else if let Some(zone) = ical::tzdb::vtimezone(&tzid, anchor) {
            let text = String::from_utf8(zone.to_bytes()).unwrap_or_default();
            for l in unfold(&text) {
                fold(&l.text, &mut out);
            }
        }
    }
    for event in &events {
        let master = event.value("RECURRENCE-ID").is_none();
        let mut lines: Vec<Line> = event.lines.iter().map(|l| scheduled(l, agent)).collect();
        let end = lines.pop();
        if master {
            let has = |n: &str| !event.own(n).is_empty();
            match old_master
                .map(|b| b.own("DTSTAMP"))
                .filter(|v| !v.is_empty())
            {
                Some(stamps) if !has("DTSTAMP") => lines.extend(stamps),
                _ if !has("DTSTAMP") => lines.push(Line {
                    name: "DTSTAMP".into(),
                    text: format!("DTSTAMP:{stamp}"),
                }),
                _ => {}
            }
            if let Some(old) = old_master {
                if keep("participants") && !has("JSPROP") {
                    lines.extend(old.own("JSPROP"));
                }
                let rules = old.own("RRULE");
                if keep("recurrenceRule")
                    && keep("recurrenceRules")
                    && rules.iter().any(|r| utc_until(&r.text))
                {
                    lines.retain(|l| l.name != "RRULE");
                    lines.extend(rules);
                }
            }
        }
        lines.extend(end);
        for l in &lines {
            fold(&l.text, &mut out);
        }
    }
    fold("END:VCALENDAR", &mut out);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    const UTC_UNTIL: &str = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//t//t//EN\r\nBEGIN:VEVENT\r\nUID:u1@example.test\r\nDTSTAMP:20261120T101010Z\r\nDTSTART;TZID=Asia/Ho_Chi_Minh:20270104T093000\r\nDURATION:PT1H\r\nRRULE:FREQ=WEEKLY;UNTIL=20270329T023000Z;BYDAY=MO\r\nSUMMARY:Synthetic\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn a_utc_until_is_put_on_the_events_clock() {
        let body = read_event(UTC_UNTIL.as_bytes()).unwrap();
        assert_eq!(body["recurrenceRule"]["until"], "2027-03-29T09:30:00");
        // The last Monday is an occurrence.
        let series = super::super::event::Series::read(&body, 2028).unwrap();
        let from = 1_806_278_400; // 2027-03-28T00:00:00Z
        let n = series
            .instances(
                from,
                from + 3 * 86_400,
                &super::super::event::ViewerZone::utc(),
            )
            .len();
        assert_eq!(n, 1);
    }

    #[test]
    fn other_components_are_named() {
        let todo = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:x\r\nBEGIN:VTODO\r\nUID:t\r\nDTSTAMP:20261120T101010Z\r\nSUMMARY:x\r\nEND:VTODO\r\nEND:VCALENDAR\r\n";
        assert_eq!(
            read_event(todo.as_bytes()),
            Err(ObjectError::NotEvent("VTODO".into()))
        );
        assert_eq!(read_event(b"not a calendar"), Err(ObjectError::NotCalendar));
    }

    const OUTLOOK: &str = include_str!("../../tests/fidelity/outlook.ics");
    const SERVER: &str = include_str!("../../tests/fidelity/reference-server.ics");
    const STAMP: &str = "20261203T080000Z";

    fn has_line(text: &str, prefix: &str) -> bool {
        unfold(text).iter().any(|l| l.text.starts_with(prefix))
    }

    #[test]
    fn a_new_event_carries_its_zone_a_stamp_and_a_product() {
        let body: Map<String, Value> = serde_json::from_value(serde_json::json!({
            "uid": "new-1@example.test", "title": "Synthetic", "start": "2027-01-04T09:30:00",
            "timeZone": "Asia/Ho_Chi_Minh", "duration": "PT1H"
        }))
        .unwrap();
        let text = write_event(&body, None, &[], STAMP).unwrap();
        assert!(text.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
        assert!(has_line(&text, "PRODID:-//NoMailer//NoMailer//EN"));
        assert!(has_line(&text, "TZID:Asia/Ho_Chi_Minh"));
        assert!(has_line(&text, &format!("DTSTAMP:{STAMP}")));
        assert!(text.lines().all(|l| l.len() <= 76));
        let back = read_event(text.as_bytes()).unwrap();
        assert_eq!(back["title"], "Synthetic");
        assert_eq!(back["start"], "2027-01-04T09:30:00");
        assert_eq!(back["timeZone"], "Asia/Ho_Chi_Minh");
    }

    #[test]
    fn an_update_keeps_what_the_patch_did_not_change() {
        let mut body = read_event(OUTLOOK.as_bytes()).unwrap();
        body.insert("title".into(), "Renamed".into());
        let text = write_event(&body, Some(OUTLOOK), &["title".into()], STAMP).unwrap();
        assert!(has_line(&text, "PRODID:-//Microsoft Corporation"));
        assert!(!has_line(&text, "METHOD"));
        assert!(has_line(&text, "X-MS-OLK-FORCEINSPECTOROPEN:TRUE"));
        assert!(has_line(&text, "TZID:W. Europe Standard Time"));
        assert!(has_line(&text, "DTSTAMP:20261120T101010Z"));
        assert!(has_line(
            &text,
            "RRULE:FREQ=WEEKLY;UNTIL=20270329T083000Z;BYDAY=MO"
        ));
        assert!(has_line(&text, "X-MICROSOFT-CDO-BUSYSTATUS:BUSY"));
        let back = read_event(text.as_bytes()).unwrap();
        assert_eq!(back["title"], "Renamed");
        assert_eq!(
            back["recurrenceRule"]["until"],
            body["recurrenceRule"]["until"]
        );
        // A changed rule is the writer's.
        let mut weekly = body.clone();
        weekly.insert(
            "recurrenceRule".into(),
            serde_json::json!({"@type": "RecurrenceRule", "frequency": "weekly", "count": 3}),
        );
        let text = write_event(&weekly, Some(OUTLOOK), &["recurrenceRule".into()], STAMP).unwrap();
        assert!(!has_line(&text, "RRULE:FREQ=WEEKLY;UNTIL"));
        assert!(has_line(&text, "RRULE:FREQ=WEEKLY;COUNT=3"));
    }

    #[test]
    fn attendees_are_scheduled_by_the_client_and_server_lines_kept() {
        let body = read_event(SERVER.as_bytes()).unwrap();
        let text = write_event(&body, Some(SERVER), &["title".into()], STAMP).unwrap();
        let lines = unfold(&text);
        let people: Vec<&Line> = lines
            .iter()
            .filter(|l| matches!(l.name.as_str(), "ATTENDEE" | "ORGANIZER"))
            .collect();
        assert!(!people.is_empty());
        assert!(
            people
                .iter()
                .all(|l| l.text.contains("SCHEDULE-AGENT=CLIENT"))
        );
        assert!(has_line(&text, "JSPROP;JSPTR=replyTo"));
        // A changed participant list drops the server's own lines for them.
        let text = write_event(&body, Some(SERVER), &["participants".into()], STAMP).unwrap();
        assert_eq!(
            unfold(&text).iter().filter(|l| l.name == "JSPROP").count(),
            1,
            "the writer's own line only"
        );
    }

    fn people(text: &str) -> Vec<String> {
        unfold(text)
            .into_iter()
            .filter(|l| matches!(l.name.as_str(), "ATTENDEE" | "ORGANIZER"))
            .map(|l| l.text)
            .collect()
    }

    #[test]
    fn a_write_the_server_schedules_has_no_agent() {
        let body = read_event(SERVER.as_bytes()).unwrap();
        let client = write_event(&body, Some(SERVER), &["title".into()], STAMP).unwrap();
        let server = write_event_as(
            &body,
            Some(&client),
            &["title".into()],
            STAMP,
            Agent::Server,
        )
        .unwrap();
        let lines = people(&server);
        assert!(!lines.is_empty());
        assert!(
            lines.iter().all(|l| !l.contains("SCHEDULE-AGENT")),
            "{lines:?}"
        );
        // Back to the client: every line gets it once.
        let again = write_event(&body, Some(&server), &["title".into()], STAMP).unwrap();
        assert!(
            people(&again)
                .iter()
                .all(|l| l.matches("SCHEDULE-AGENT=CLIENT").count() == 1)
        );
    }

    #[test]
    fn a_message_drops_every_scheduling_parameter_and_keeps_quoted_colons() {
        let line = Line {
            name: "ATTENDEE".into(),
            text: "ATTENDEE;CN=\"Lee: Ops; B\";SCHEDULE-STATUS=2.0;SCHEDULE-AGENT=SERVER;SCHEDULE-FORCE-SEND=REQUEST;PARTSTAT=ACCEPTED:mailto:lee@example.test".into(),
        };
        assert_eq!(
            scheduled(&line, Agent::Message).text,
            "ATTENDEE;CN=\"Lee: Ops; B\";PARTSTAT=ACCEPTED:mailto:lee@example.test"
        );
        assert_eq!(
            scheduled(&line, Agent::Client).text,
            "ATTENDEE;CN=\"Lee: Ops; B\";SCHEDULE-STATUS=2.0;SCHEDULE-FORCE-SEND=REQUEST;PARTSTAT=ACCEPTED;SCHEDULE-AGENT=CLIENT:mailto:lee@example.test"
        );
        let other = Line {
            name: "SUMMARY".into(),
            text: "SUMMARY;X=1:SCHEDULE-AGENT=CLIENT".into(),
        };
        assert_eq!(scheduled(&other, Agent::Message).text, other.text);
    }

    #[test]
    fn a_stored_resource_is_opened_to_server_scheduling_only_when_needed() {
        let text = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nBEGIN:VEVENT\r\nUID:u@example.test\r\nORGANIZER;SCHEDULE-AGENT=CLIENT:mailto:o@example.test\r\nATTENDEE;PARTSTAT=NEEDS-ACTION;SCHEDULE-AGENT=CLIENT:mailto:a@example.test\r\nSUMMARY:SCHEDULE-AGENT=CLIENT stays\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let open = server_scheduled(text).unwrap();
        assert!(people(&open).iter().all(|l| !l.contains("SCHEDULE-AGENT")));
        assert!(open.contains("SUMMARY:SCHEDULE-AGENT=CLIENT stays"));
        assert_eq!(server_scheduled(&open), None);
    }
}
