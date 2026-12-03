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
}
