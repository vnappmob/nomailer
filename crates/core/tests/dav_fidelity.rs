//! Slice 0 of card p5-15 (D83): what survives a round trip of iCalendar
//! written by other clients and by the reference server through the core's
//! reader (`pim::icalendar`, on `ical-rs`) and writer, and of vCard 3.0 and
//! 4.0 through `pim::vcard`. Synthetic fixtures in `tests/fidelity/`; the
//! reference server's are anonymised to `example.test`. The result and the
//! decision it led to are in "CalDAV and CardDAV (card p5-15, D83)",
//! "Slice 0: fidelity", in the architecture document.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use ical::ical::Ical;
use nomailer_core::pim::{icalendar, vcard};
use serde_json::{Value, json};

fn fixture(name: &str) -> Vec<u8> {
    match name {
        "apple.ics" => include_bytes!("fidelity/apple.ics").to_vec(),
        "thunderbird.ics" => include_bytes!("fidelity/thunderbird.ics").to_vec(),
        "outlook.ics" => include_bytes!("fidelity/outlook.ics").to_vec(),
        "reference-server.ics" => include_bytes!("fidelity/reference-server.ics").to_vec(),
        "reference-server.vcf" => include_bytes!("fidelity/reference-server.vcf").to_vec(),
        "thunderbird-4.vcf" => include_bytes!("fidelity/thunderbird-4.vcf").to_vec(),
        "apple-3.vcf" => include_bytes!("fidelity/apple-3.vcf").to_vec(),
        other => panic!("no fixture {other}"),
    }
}

/// Content lines as `path|NAME;PARAMS:value`, normalised for what is the
/// same property written differently: parameter order and quotes, default
/// `VALUE` types, `RRULE` part order, and the `JSID` the writer adds.
fn normalised(text: &str) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut path: Vec<String> = Vec::new();
    for l in vcard::lines(text) {
        match l.name.as_str() {
            "BEGIN" => {
                path.push(l.value.to_ascii_uppercase());
                continue;
            }
            "END" => {
                path.pop();
                continue;
            }
            "JSID" => continue,
            _ => {}
        }
        let mut params: Vec<String> = l
            .params
            .iter()
            .filter(|(n, v)| {
                n != "JSID"
                    && !(n == "VALUE"
                        && matches!(
                            (l.name.as_str(), v.first().map(String::as_str)),
                            ("TRIGGER", Some("DURATION")) | ("URL" | "ATTACH", Some("URI"))
                        ))
            })
            .map(|(n, v)| format!("{n}={}", v.join(",")))
            .collect();
        params.sort();
        let value = if l.name == "RRULE" {
            let mut parts: Vec<&str> = l.value.split(';').collect();
            parts.sort_unstable();
            parts.join(";")
        } else {
            l.value.clone()
        };
        out.insert(format!(
            "{}|{}{}{}:{value}",
            path.join("/"),
            l.name,
            if params.is_empty() { "" } else { ";" },
            params.join(";")
        ));
    }
    out
}

/// Reads one object as the CalDAV backend does and writes the body back as
/// a calendar of its own.
fn round_trip_event(bytes: &[u8]) -> String {
    let body = icalendar::read_event(bytes).unwrap();
    let mut entry = body;
    entry.insert("@type".into(), json!("Event"));
    let group = json!({ "@type": "Group", "entries": [Value::Object(entry)] });
    String::from_utf8(Ical::from_jscalendar(&group).unwrap().encode().to_bytes()).unwrap()
}

/// What the event's own lines lost and gained (calendar-level properties
/// and `VTIMEZONE`s are reported apart).
fn event_diff(name: &str) -> (Vec<String>, Vec<String>, usize) {
    let original = String::from_utf8(fixture(name)).unwrap();
    let back = round_trip_event(original.as_bytes());
    let a = normalised(&original);
    let b = normalised(&back);
    let in_event = |s: &&String| s.starts_with("VCALENDAR/VEVENT");
    let lost: Vec<String> = a.difference(&b).filter(in_event).cloned().collect();
    let gained: Vec<String> = b.difference(&a).filter(in_event).cloned().collect();
    let outside = a
        .iter()
        .filter(|s| !s.starts_with("VCALENDAR/VEVENT") && !s.starts_with("VCALENDAR|VERSION"))
        .filter(|s| !b.contains(*s))
        .count();
    (lost, gained, outside)
}

#[test]
fn icalendar_round_trips_keep_the_event_but_for_known_losses() {
    let cases: [(&str, &[&str], &[&str]); 4] = [
        ("apple.ics", &[], &[]),
        (
            "thunderbird.ics",
            // DTSTAMP and LAST-MODIFIED both map to `updated`; DTSTAMP is lost.
            &["VCALENDAR/VEVENT|DTSTAMP:20261125T031800Z"],
            &[],
        ),
        (
            "outlook.ics",
            &[
                "VCALENDAR/VEVENT|DTSTAMP:20261120T101010Z",
                // The UTC UNTIL is put on the event's clock through the
                // file's own VTIMEZONE: the same instant, written as local
                // time (RFC 8984 `until` is a local date-time).
                "VCALENDAR/VEVENT|RRULE:BYDAY=MO;FREQ=WEEKLY;UNTIL=20270329T083000Z",
            ],
            &["VCALENDAR/VEVENT|RRULE:BYDAY=MO;FREQ=WEEKLY;UNTIL=20270329T103000"],
        ),
        (
            "reference-server.ics",
            // The server's JSPROP lines for participant members that the
            // ATTENDEE lines already say; `replyTo` loses its quotes only.
            &[
                "VCALENDAR/VEVENT|JSPROP;JSPTR=participants/p1/roles:{\"attendee\":true}",
                "VCALENDAR/VEVENT|JSPROP;JSPTR=participants/p1/sendTo:{\"imip\":\"mailto:alice+inv@example.test\"}",
                "VCALENDAR/VEVENT|JSPROP;JSPTR=participants/p2/roles/attendee:true",
                "VCALENDAR/VEVENT|JSPROP;JSPTR=participants/p2/sendTo:{\"imip\":\"mailto:alice@example.test\"}",
            ],
            &[],
        ),
    ];
    for (name, lost, gained) in cases {
        let (l, g, outside) = event_diff(name);
        assert_eq!(l, lost, "{name}: lost");
        assert_eq!(g, gained, "{name}: gained");
        // Calendar-level properties (PRODID, X-WR-CALNAME, …) and every
        // VTIMEZONE are not part of the stored event.
        assert!(outside > 0, "{name}: the calendar's own lines are not kept");
    }
}

#[test]
fn a_utc_until_with_an_iana_zone_keeps_its_instant() {
    let original = String::from_utf8(fixture("apple.ics")).unwrap().replace(
        "RRULE:FREQ=MONTHLY;COUNT=6;BYDAY=3FR",
        "RRULE:FREQ=MONTHLY;UNTIL=20270618T080000Z;BYDAY=3FR",
    );
    let body = icalendar::read_event(original.as_bytes()).unwrap();
    // 08:00 UTC is 10:00 in Berlin in June.
    assert_eq!(body["recurrenceRule"]["until"], "2027-06-18T10:00:00");
}

fn vcard_props(text: &str) -> BTreeSet<String> {
    vcard::lines(text)
        .into_iter()
        .filter(|l| !matches!(l.name.as_str(), "BEGIN" | "END" | "VERSION"))
        .map(|l| {
            let mut params: Vec<String> = l
                .params
                .iter()
                .map(|(n, v)| {
                    format!(
                        "{n}={}",
                        v.iter()
                            .map(|s| s.to_ascii_lowercase())
                            .collect::<Vec<_>>()
                            .join(",")
                    )
                })
                .collect();
            params.sort();
            // KIND values are case-insensitive (RFC 6350 section 6.1.4).
            let value = if l.name == "KIND" {
                l.value.to_ascii_lowercase()
            } else {
                l.value
            };
            format!(
                "{}{}|{}|{}",
                l.group.map(|g| format!("{g}.")).unwrap_or_default(),
                l.name,
                params.join(";"),
                value
            )
        })
        .collect()
}

#[test]
fn vcard_round_trips_keep_every_property() {
    for name in ["reference-server.vcf", "thunderbird-4.vcf"] {
        let text = String::from_utf8(fixture(name)).unwrap();
        let card = vcard::read(&text).unwrap();
        let back = vcard::write(&card);
        let a = vcard_props(&text);
        let b = vcard_props(&back);
        let lost: Vec<&String> = a.difference(&b).collect();
        let gained: Vec<&String> = b.difference(&a).collect();
        let (lost_ok, gained_ok): (&[&str], &[&str]) = match name {
            // `TYPE` values are written in lower case; a TEL's TYPE list
            // keeps its values; `BDAY;VALUE=date` drops the default type;
            // dates are written in the basic form.
            "thunderbird-4.vcf" => (
                &[
                    "ANNIVERSARY||20150620",
                    "BDAY|VALUE=date|--0615",
                    "REV||20261201T090000Z",
                ],
                &[
                    "ANNIVERSARY||20150620",
                    "BDAY||--0615",
                    "REV||20261201T090000Z",
                ],
            ),
            _ => (&[], &[]),
        };
        let lost: Vec<&str> = lost
            .iter()
            .map(|s| s.as_str())
            .filter(|s| !lost_ok.contains(s))
            .collect();
        let gained: Vec<&str> = gained
            .iter()
            .map(|s| s.as_str())
            .filter(|s| !gained_ok.contains(s))
            .collect();
        assert!(
            lost.is_empty() && gained.is_empty(),
            "{name}: lost {lost:#?} gained {gained:#?}\n{back}"
        );
        // Reading what was written gives the same card.
        assert_eq!(vcard::read(&back).unwrap(), card, "{name}");
    }
}

#[test]
fn vcard_3_comes_back_as_the_same_properties_in_4_0_form() {
    let text = String::from_utf8(fixture("apple-3.vcf")).unwrap();
    let card = vcard::read(&text).unwrap();
    assert_eq!(card["name"]["full"], "Dr. Ana Maria Example");
    assert_eq!(card["emails"]["e1"]["pref"], 1);
    assert_eq!(card["phones"]["p1"]["features"]["mobile"], true);
    assert_eq!(card["addresses"]["a1"]["vCardParams"]["group"], "item1");
    assert_eq!(card["anniversaries"]["k1"]["date"]["year"], 1990);
    assert_eq!(card["keywords"]["Research"], true);
    assert!(
        card["media"]["m1"]["uri"]
            .as_str()
            .unwrap()
            .starts_with("data:image/jpeg;base64,/9j/")
    );
    assert!(nomailer_core::pim::contact::photo_of(&card).is_some());
    let back = vcard::write(&card);
    let again = vcard::read(&back).unwrap();
    assert_eq!(again, card);
    // Every property name of the original is in the written card.
    let names = |t: &str| -> BTreeSet<String> {
        vcard::lines(t)
            .into_iter()
            .map(|l| {
                format!(
                    "{}{}",
                    l.group.map(|g| format!("{g}.")).unwrap_or_default(),
                    l.name
                )
            })
            .collect()
    };
    let missing: Vec<String> = names(&text).difference(&names(&back)).cloned().collect();
    assert!(missing.is_empty(), "{missing:?}");
    // The Apple-specific lines are kept as they were.
    for kept in [
        "item1.X-ABADR:vn",
        "item2.X-ABLABEL:_$!<HomePage>!$_",
        "X-SOCIALPROFILE;TYPE=mastodon:https://social.example.test/@ana",
    ] {
        assert!(back.contains(kept), "{kept}\n{back}");
    }
}
