//! Files the user takes out of nomailer: a mail folder as `.mbox`, contacts
//! as `.vcf`, events as `.ics`, and the names of such files (P4, card p4-20;
//! see "P4: files in and out" in the architecture document).
//!
//! Everything here is pure: bytes in, bytes out. The shell or the page
//! reads the store, walks the messages and writes the file, so the core
//! stays portable (invariant 3) and a huge folder is never held in memory
//! as a whole. Nothing here logs or reports what a file holds.

use ical::ical::Ical;
use serde_json::{Map, Value, json};

use crate::attachment::safe_file_name;
use crate::backend::pim::PimKind;
use crate::mime::rfc5322_date;
use crate::model::AccountId;
use crate::pim::contact::{self, ContactView};
use crate::pim::{CollectionId, ObjectId, PimStore};
use crate::shell::persistence::StoreError;

// ---- file names ---------------------------------------------------------------

/// A file name for a message saved as `.eml`: the subject made safe, or
/// "Message", with the extension. At most 120 bytes before it.
#[must_use]
pub fn eml_file_name(subject: &str) -> String {
    let base = safe_file_name(subject);
    let base = if base == "attachment" || subject.trim().is_empty() {
        "Message".to_owned()
    } else {
        base
    };
    let short = crate::attachment::truncate_bytes(&base, 120);
    format!("{}.eml", short.trim_end())
}

/// A file name for an export: the collection's name made safe, or `fallback`,
/// with `extension` (no dot).
#[must_use]
pub fn export_file_name(name: &str, fallback: &str, extension: &str) -> String {
    let base = if name.trim().is_empty() {
        fallback.to_owned()
    } else {
        safe_file_name(name)
    };
    let short = crate::attachment::truncate_bytes(&base, 120);
    format!("{}.{extension}", short.trim_end())
}

// ---- mbox ---------------------------------------------------------------------

/// The `From ` line that opens a message in an mbox file: the envelope sender
/// and the time in the asctime form, in UTC (`Tue Nov 22 09:05:00 2026`).
/// The sender is reduced to what a mailbox reader accepts: no spaces or
/// control characters; an empty one becomes `MAILER-DAEMON`.
#[must_use]
pub fn mbox_from_line(sender: &str, unix: i64) -> String {
    let sender: String = sender
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control() && *c != '<' && *c != '>')
        .collect();
    let sender = if sender.is_empty() {
        "MAILER-DAEMON"
    } else {
        sender.as_str()
    };
    // `rfc5322_date` is `Tue, 22 Nov 2026 09:05:00 +0000`; asctime puts the
    // day before the time with a padded day and the year last.
    let date = rfc5322_date(unix);
    let parts: Vec<&str> = date.split_whitespace().collect();
    let (weekday, day, month, year, time) = match parts.as_slice() {
        [w, d, m, y, t, _] => (w.trim_end_matches(','), *d, *m, *y, *t),
        _ => ("Thu", "1", "Jan", "1970", "00:00:00"),
    };
    format!("From {sender} {weekday} {month} {day:>2} {time} {year}\n")
}

/// One message as an entry of an mboxrd file (the format whose quoting can
/// be undone): the `From ` line, the message with its line ends as they are,
/// every line that starts with `From ` after any number of `>` prefixed by
/// one more `>`, a newline at the end if the message lacks one, and a blank
/// line after it.
#[must_use]
pub fn mbox_entry(raw: &[u8], sender: &str, unix: i64) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len() + raw.len() / 64 + 96);
    out.extend_from_slice(mbox_from_line(sender, unix).as_bytes());
    let mut start = 0;
    while start < raw.len() {
        let end = raw[start..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(raw.len(), |p| start + p + 1);
        let line = &raw[start..end];
        let quoted = line.iter().skip_while(|b| **b == b'>').collect::<Vec<_>>();
        if quoted.len() >= 5 && quoted.iter().take(5).copied().eq(b"From ".iter()) {
            out.push(b'>');
        }
        out.extend_from_slice(line);
        start = end;
    }
    if !out.ends_with(b"\n") {
        out.push(b'\n');
    }
    out.push(b'\n');
    out
}

/// Reads the messages back out of an mbox file written by [`mbox_entry`]
/// (and mboxrd files in general): used by the tests and by the live check
/// to count and compare. A file that does not start with `From ` has no
/// messages.
#[must_use]
pub fn mbox_messages(file: &[u8]) -> Vec<Vec<u8>> {
    let mut messages: Vec<Vec<u8>> = Vec::new();
    let mut current: Option<Vec<u8>> = None;
    let mut start = 0;
    while start < file.len() {
        let end = file[start..]
            .iter()
            .position(|b| *b == b'\n')
            .map_or(file.len(), |p| start + p + 1);
        let line = &file[start..end];
        if line.starts_with(b"From ") {
            if let Some(mut done) = current.take() {
                // The blank line that separates entries is not part of the
                // message.
                if done.ends_with(b"\n\n") {
                    done.pop();
                }
                messages.push(done);
            }
            current = Some(Vec::new());
        } else if let Some(body) = current.as_mut() {
            let gt = line.iter().take_while(|b| **b == b'>').count();
            if gt > 0 && line[gt..].starts_with(b"From ") {
                body.extend_from_slice(&line[1..]);
            } else {
                body.extend_from_slice(line);
            }
        }
        start = end;
    }
    if let Some(mut done) = current {
        if done.ends_with(b"\n\n") {
            done.pop();
        }
        messages.push(done);
    }
    messages
}

// ---- text lines (vCard and iCalendar) --------------------------------------------

/// Folds a content line at 75 octets without splitting a character, and ends
/// it with CRLF (RFC 5545 section 3.1, RFC 2426 section 2.6).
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

/// Escapes a vCard text value: backslash, comma, semicolon and line breaks.
fn escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            ';' => out.push_str("\\;"),
            ',' => out.push_str("\\,"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    out
}

// ---- .vcf ---------------------------------------------------------------------

fn type_for(label: &str, mobile_as: &str) -> Option<&'static str> {
    match label {
        "mobile" => Some(if mobile_as == "CELL" {
            "CELL"
        } else {
            "MOBILE"
        }),
        "work" => Some("WORK"),
        "home" => Some("HOME"),
        _ => None,
    }
}

fn card_lines(view: &ContactView, uid: &str, lines: &mut Vec<String>) {
    lines.push("BEGIN:VCARD".into());
    lines.push("VERSION:3.0".into());
    let given = view.given_name.as_deref().unwrap_or("");
    let surname = view.surname.as_deref().unwrap_or("");
    lines.push(format!("N:{};{};;;", escape(surname), escape(given)));
    lines.push(format!("FN:{}", escape(&view.display_name)));
    if let Some(org) = view.organizations.first() {
        lines.push(format!("ORG:{}", escape(org)));
    }
    if let Some(title) = view.titles.first() {
        lines.push(format!("TITLE:{}", escape(title)));
    }
    for e in &view.emails {
        let label = contact::label_of(&e.contexts, &[]);
        let kind = type_for(label, "CELL")
            .map_or_else(|| "INTERNET".to_owned(), |t| format!("INTERNET,{t}"));
        lines.push(format!("EMAIL;TYPE={kind}:{}", escape(&e.address)));
    }
    for p in &view.phones {
        let label = contact::label_of(&[], &p.features);
        match type_for(label, "CELL") {
            Some(t) => lines.push(format!("TEL;TYPE={t}:{}", escape(&p.number))),
            None => lines.push(format!("TEL:{}", escape(&p.number))),
        }
    }
    for a in &view.addresses {
        // The address is kept as one text: it goes in the street part, which
        // is where it is read back from.
        let label = contact::label_of(&a.contexts, &[]);
        let head = type_for(label, "CELL").map_or_else(String::new, |t| format!(";TYPE={t}"));
        lines.push(format!("ADR{head}:;;{};;;;", escape(&a.text)));
    }
    if let Some(b) = view.birthday {
        match b.year {
            Some(y) => lines.push(format!("BDAY:{y:04}-{:02}-{:02}", b.month, b.day)),
            None => lines.push(format!("BDAY:--{:02}-{:02}", b.month, b.day)),
        }
    }
    for note in &view.notes {
        lines.push(format!("NOTE:{}", escape(note)));
    }
    if view.is_group {
        lines.push("X-ADDRESSBOOKSERVER-KIND:group".into());
        for m in &view.members {
            lines.push(format!("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:{}", escape(m)));
        }
    }
    lines.push(format!("UID:{}", escape(uid)));
    lines.push("END:VCARD".into());
}

/// The vCard 3.0 file for contact cards (JSContact bodies as the store keeps
/// them). Cards without a name, organisation or address (nothing to show)
/// are left out; the count of cards written comes back with the text.
#[must_use]
pub fn vcf(cards: &[Map<String, Value>]) -> (String, usize) {
    let mut lines = Vec::new();
    let mut written = 0;
    for body in cards {
        let view = contact::view(body);
        if view.display_name.trim().is_empty() {
            continue;
        }
        let uid = view
            .uid
            .clone()
            .unwrap_or_else(|| format!("nomailer-export-{written}"));
        card_lines(&view, &uid, &mut lines);
        written += 1;
    }
    let mut out = String::new();
    for l in &lines {
        fold(l, &mut out);
    }
    (out, written)
}

// ---- .ics ---------------------------------------------------------------------

/// The iCalendar file for events (JSCalendar bodies as the store keeps them),
/// through the same mapping the importer reads with, so a file written here
/// reads back as the same events. Bodies that are not events are left out;
/// the count of events written comes back with the bytes.
#[must_use]
pub fn ics(events: &[Map<String, Value>]) -> (Vec<u8>, usize) {
    let entries: Vec<Value> = events
        .iter()
        .filter(|e| e.get("@type").and_then(Value::as_str).unwrap_or("Event") == "Event")
        .map(|e| {
            let mut e = e.clone();
            // Store-side bookkeeping, not part of the event.
            for key in ["id", "calendarIds", "method"] {
                e.remove(key);
            }
            e.insert("@type".into(), json!("Event"));
            Value::Object(e)
        })
        .collect();
    let count = entries.len();
    let group = json!({
        "@type": "Group",
        "uid": "nomailer-export",
        "version": "2.0",
        "prodId": "-//nomailer//nomailer//EN",
        "entries": entries,
    });
    match Ical::from_jscalendar(&group) {
        Ok(ical) => (ical.encode().to_bytes(), count),
        Err(_) => (Vec::new(), 0),
    }
}

/// The vCard file of an account's contact cards, from the store: the cards
/// of one address book or of all, or only those in `only` (object ids).
/// Returns the text and the number of cards written.
///
/// # Errors
///
/// Fails when the store does.
pub fn contacts_file<S: PimStore>(
    store: &S,
    account: AccountId,
    address_book: Option<CollectionId>,
    only: Option<&[ObjectId]>,
) -> Result<(String, usize), StoreError> {
    let bodies: Vec<Map<String, Value>> = store
        .objects(account, PimKind::Contacts, address_book)?
        .into_iter()
        .filter(|o| only.is_none_or(|ids| ids.contains(&o.id)))
        .map(|o| o.effective())
        .collect();
    Ok(vcf(&bodies))
}

/// The iCalendar file of an account's events, from the store: one calendar's
/// or all. Returns the bytes and the number of events written.
///
/// # Errors
///
/// Fails when the store does.
pub fn calendar_file<S: PimStore>(
    store: &S,
    account: AccountId,
    calendar: Option<CollectionId>,
) -> Result<(Vec<u8>, usize), StoreError> {
    let bodies: Vec<Map<String, Value>> = store
        .objects(account, PimKind::Calendar, calendar)?
        .into_iter()
        .map(|o| o.effective())
        .collect();
    Ok(ics(&bodies))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pim::import::{read_ics, read_vcf};

    fn obj(v: &Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(eml_file_name("Q3 report: draft/final"), "final.eml");
        assert_eq!(eml_file_name("Re: plan?"), "Re plan.eml");
        assert_eq!(eml_file_name("   "), "Message.eml");
        assert_eq!(eml_file_name(""), "Message.eml");
        assert_eq!(export_file_name("Work", "Calendar", "ics"), "Work.ics");
        assert_eq!(export_file_name("", "Contacts", "vcf"), "Contacts.vcf");
        assert!(eml_file_name(&"x".repeat(500)).len() <= 124);
        // Counted in bytes, not characters.
        assert!(eml_file_name(&"\u{1F600}".repeat(120)).len() <= 124);
        assert!(export_file_name(&"\u{1F600}".repeat(120), "x", "ics").len() <= 124);
    }

    #[test]
    fn the_from_line_has_the_asctime_form() {
        // 2026-11-22 09:05:00 UTC.
        let line = mbox_from_line("a@example.test", 1_795_338_300);
        assert!(line.starts_with("From a@example.test "));
        assert!(line.ends_with(" 2026\n"));
        assert!(mbox_from_line("", 0).starts_with("From MAILER-DAEMON Thu Jan  1 00:00:00 1970"));
        assert!(!mbox_from_line("a b@x\n", 0).contains("a b"));
    }

    #[test]
    fn mbox_quotes_from_lines_and_reads_back() {
        let one = b"Subject: one\r\n\r\nFrom the top\r\n>From quoted\r\n>>From twice\r\nnot From here\r\n".to_vec();
        let two = b"Subject: two\n\nlast line without end".to_vec();
        let mut file = mbox_entry(&one, "a@example.test", 0);
        file.extend(mbox_entry(&two, "b@example.test", 86_400));
        let text = String::from_utf8_lossy(&file).into_owned();
        // The body lines that look like separators are quoted once more.
        assert!(text.contains("\r\n>From the top\r\n"));
        assert!(text.contains("\r\n>>From quoted\r\n"));
        assert!(text.contains("\r\n>>>From twice\r\n"));
        assert!(text.contains("\r\nnot From here\r\n"));
        assert_eq!(text.matches("\nFrom ").count() + 1, 2);
        let back = mbox_messages(&file);
        assert_eq!(back.len(), 2);
        assert_eq!(back[0], one);
        // A message without a final newline gets one.
        assert_eq!(back[1], [two.as_slice(), b"\n"].concat());
    }

    #[test]
    fn mbox_of_nothing_has_no_messages() {
        assert!(mbox_messages(b"").is_empty());
        assert!(mbox_messages(b"not an mbox\n").is_empty());
        let file = mbox_entry(b"", "a@example.test", 0);
        assert_eq!(mbox_messages(&file).len(), 1);
    }

    #[test]
    fn contacts_round_trip_through_the_importer() {
        let card = obj(&json!({
            "@type": "Card",
            "uid": "card-1",
            "name": {"components": [
                {"kind": "given", "value": "Ada"},
                {"kind": "surname", "value": "Lovelace, Countess"}
            ]},
            "emails": {"e1": {"address": "ada@example.test", "contexts": {"work": true}}},
            "phones": {"p1": {"number": "+1 555 0100", "features": {"mobile": true}}},
            "organizations": {"o1": {"name": "Analytical; Engines"}},
            "titles": {"t1": {"name": "Programmer"}},
            "addresses": {"a1": {"full": "1 Example Street, Testville", "contexts": {"private": true}}},
            "notes": {"n1": {"note": "Line one\nLine two"}},
            "anniversaries": {"b1": {"kind": "birth", "date": {"year": 1815, "month": 12, "day": 10}}}
        }));
        let group = obj(&json!({
            "@type": "Card", "uid": "group-1", "kind": "group",
            "name": {"full": "Team"},
            "members": {"card-1": true}
        }));
        let nameless = obj(&json!({"@type": "Card", "uid": "empty"}));
        let (text, written) = vcf(&[card.clone(), group, nameless]);
        assert_eq!(written, 2);
        assert!(text.contains("X-ADDRESSBOOKSERVER-KIND:group"));
        assert!(text.contains("X-ADDRESSBOOKSERVER-MEMBER:urn:uuid:card-1"));
        assert!(text.lines().all(|l| l.len() <= 76));
        let read = read_vcf(text.as_bytes());
        assert_eq!(read.objects.len(), 1, "the group is skipped by the reader");
        assert_eq!(read.skipped.get("group"), Some(&1));
        let a = contact::view(&card);
        let b = contact::view(&read.objects[0]);
        assert_eq!(a.uid, b.uid);
        assert_eq!(a.given_name, b.given_name);
        assert_eq!(a.surname, b.surname);
        assert_eq!(a.organizations, b.organizations);
        assert_eq!(a.titles, b.titles);
        assert_eq!(a.birthday, b.birthday);
        assert_eq!(a.notes, b.notes);
        assert_eq!(
            a.emails
                .iter()
                .map(|e| e.address.clone())
                .collect::<Vec<_>>(),
            b.emails
                .iter()
                .map(|e| e.address.clone())
                .collect::<Vec<_>>()
        );
        assert_eq!(a.phones[0].number, b.phones[0].number);
        assert_eq!(a.phones[0].features, b.phones[0].features);
        assert_eq!(a.addresses[0].text, b.addresses[0].text);
        assert_eq!(a.addresses[0].contexts, b.addresses[0].contexts);
    }

    #[test]
    fn a_birthday_without_a_year_reads_back() {
        let card = obj(&json!({
            "uid": "c", "name": {"full": "Pat"},
            "anniversaries": {"b": {"kind": "birth", "date": {"month": 3, "day": 4}}}
        }));
        let (text, _) = vcf(&[card]);
        let back = read_vcf(text.as_bytes());
        let view = contact::view(&back.objects[0]);
        assert_eq!(
            view.birthday.map(|b| (b.month, b.day, b.year)),
            Some((3, 4, None))
        );
    }

    #[test]
    fn events_round_trip_through_the_importer() {
        let weekly = obj(&json!({
            "@type": "Event",
            "uid": "event-1@example.test",
            "title": "Planning, weekly",
            "description": "Agenda; items\nsecond line",
            "start": "2026-12-01T10:00:00",
            "timeZone": "Europe/Berlin",
            "duration": "PT1H",
            "recurrenceRules": [{"@type": "RecurrenceRule", "frequency": "weekly", "count": 4}],
            "locations": {"l1": {"@type": "Location", "name": "Room 4"}}
        }));
        let all_day = obj(&json!({
            "@type": "Event",
            "uid": "event-2@example.test",
            "title": "Holiday",
            "start": "2026-12-25T00:00:00",
            "duration": "P1D",
            "showWithoutTime": true,
            "id": "server-id", "calendarIds": {"c1": true}
        }));
        let (bytes, count) = ics(&[weekly.clone(), all_day.clone()]);
        assert_eq!(count, 2);
        let text = String::from_utf8_lossy(&bytes).into_owned();
        assert!(text.starts_with("BEGIN:VCALENDAR"));
        assert!(text.contains("PRODID:-//nomailer//nomailer//EN"));
        let read = read_ics(&bytes);
        assert_eq!(read.objects.len(), 2, "{text}");
        for (original, back) in [(&weekly, &read.objects[0]), (&all_day, &read.objects[1])] {
            for key in [
                "uid",
                "title",
                "start",
                "duration",
                "timeZone",
                "showWithoutTime",
            ] {
                assert_eq!(original.get(key), back.get(key), "{key}\n{text}");
            }
        }
        assert_eq!(
            read.objects[0].get("description"),
            weekly.get("description")
        );
        assert!(text.contains("RRULE:FREQ=WEEKLY;COUNT=4"), "{text}");
        assert!(
            read.objects[0].get("recurrenceRules").is_some()
                || read.objects[0].get("recurrenceRule").is_some()
        );
        assert!(read.objects[0].get("locations").is_some());
    }

    #[test]
    fn something_that_is_not_an_event_is_left_out() {
        let task = obj(&json!({"@type": "Task", "uid": "t", "title": "x"}));
        let (_, count) = ics(&[task]);
        assert_eq!(count, 0);
    }
}
