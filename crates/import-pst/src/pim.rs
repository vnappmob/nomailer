//! Calendar items and contacts of a PST file as JSCalendar events and
//! JSContact cards (P3: importing calendars and contacts from Outlook).
//!
//! Pure like the mail converter: it works on a [`MessageBag`] whose named
//! properties the reader has renamed to the fixed ids of
//! [`prop::named`](crate::bag::prop::named), so it is tested without PST
//! files. Which MAPI properties carry what is written from the Outlook
//! protocol documents as remembered; it is not yet checked against the
//! documents, only against real files by the opt-in sample test. See the
//! architecture document, "P3: importing calendars and contacts".

use nomailer_core::pim::contact::{self, Birthday, ContactInput, EntryInput};
use nomailer_core::pim::edit;
use serde_json::{Map, Value, json};

use crate::bag::{MessageBag, Props, filetime_to_unix, prop};
use crate::convert::short_class;
use prop::named;

/// A calendar item or contact ready for the PIM queue.
#[derive(Debug, Clone, PartialEq)]
pub struct PimItem {
    pub body: Map<String, Value>,
    /// Classes of parts that were left out or simplified, for the report.
    pub left_out: Vec<&'static str>,
}

/// What one item of a calendar or contacts folder came to.
#[derive(Debug, Clone, PartialEq)]
pub enum PimOutcome {
    Event(PimItem),
    Contact(PimItem),
    /// Not a calendar item or contact; the class.
    Skip(String),
    /// Could not be converted; the class.
    Failed(String),
}

/// Whether a message class is an appointment (not a meeting request, which
/// is mail).
#[must_use]
pub fn is_appointment_class(class: &str) -> bool {
    let c = class.trim().to_ascii_uppercase();
    c == "IPM.APPOINTMENT" || c.starts_with("IPM.APPOINTMENT.")
}

/// Whether a message class is a contact (not a distribution list).
#[must_use]
pub fn is_contact_class(class: &str) -> bool {
    let c = class.trim().to_ascii_uppercase();
    c == "IPM.CONTACT" || c.starts_with("IPM.CONTACT.")
}

/// Converts an item by its message class.
#[must_use]
pub fn convert_pim(bag: &MessageBag, fallback_uid: &str) -> PimOutcome {
    let class = bag.props.text(prop::MESSAGE_CLASS).unwrap_or("").to_owned();
    if is_appointment_class(&class) {
        match convert_appointment(bag, fallback_uid) {
            Ok(item) => PimOutcome::Event(item),
            Err(why) => PimOutcome::Failed(why.into()),
        }
    } else if is_contact_class(&class) {
        match convert_contact(bag, fallback_uid) {
            Ok(item) => PimOutcome::Contact(item),
            Err(why) => PimOutcome::Failed(why.into()),
        }
    } else {
        PimOutcome::Skip(short_class(&class))
    }
}

// ---- time --------------------------------------------------------------------

/// Days between 1601-01-01 and 1970-01-01.
const DAYS_1601_TO_1970: i64 = 134_774;

/// Midnight (as Unix seconds) of a date counted in minutes since 1601.
fn date_of_minutes(minutes: u32) -> i64 {
    (i64::from(minutes) / 1440 - DAYS_1601_TO_1970) * 86_400
}

/// The date of a time that stands for a whole day: Outlook stores the
/// midnight of an all-day event or a birthday either as that instant in
/// UTC or as the local midnight converted to UTC, so half a day is added
/// before the date is read; that gives the right date for zones within
/// about twelve hours of UTC.
fn day_of(unix: i64) -> i64 {
    (unix + 43_200).div_euclid(86_400) * 86_400
}

fn plain_date(seconds: i64) -> String {
    edit::civil_text(seconds)[..10].to_owned()
}

// ---- recurrence --------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum Pattern {
    /// Every `n` days.
    Daily(u32),
    /// Every `n` weeks on these days (bit 0 is Sunday).
    Weekly(u32, u8),
    /// Every `n` months on this day of the month.
    Monthly(u32, u8),
    /// Every `n` months on the `nth` weekday of the mask (5 is the last).
    MonthlyNth(u32, u8, u8),
    /// Every `n` years on the start's month and day.
    Yearly(u32),
    /// Every `n` years on the `nth` weekday in the start's month.
    YearlyNth(u32, u8, u8),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum End {
    Never,
    Count(u32),
    /// The last day, in seconds since the Unix epoch at midnight.
    Until(i64),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Recurrence {
    pattern: Pattern,
    end: End,
    /// Midnight of each deleted occurrence.
    deleted: Vec<i64>,
    modified: u32,
    /// Midnight of the first day of the series.
    first_day: i64,
    /// Minutes after midnight of the first occurrence's start and end.
    offsets: Option<(u32, u32)>,
}

struct Cursor<'a>(&'a [u8]);

impl Cursor<'_> {
    fn u16(&mut self) -> Option<u16> {
        let (head, rest) = self.0.split_first_chunk::<2>()?;
        self.0 = rest;
        Some(u16::from_le_bytes(*head))
    }

    fn u32(&mut self) -> Option<u32> {
        let (head, rest) = self.0.split_first_chunk::<4>()?;
        self.0 = rest;
        Some(u32::from_le_bytes(*head))
    }
}

/// Reads an `AppointmentRecurrencePattern`. `None` when it is not one of
/// the patterns understood; the caller then imports a single event.
fn parse_recurrence(blob: &[u8]) -> Option<Recurrence> {
    let mut c = Cursor(blob);
    let (reader, writer) = (c.u16()?, c.u16()?);
    if reader != 0x3004 || writer < 0x3004 {
        return None;
    }
    let frequency = c.u16()?;
    let kind = c.u16()?;
    let _calendar = c.u16()?;
    let _first_date_time = c.u32()?;
    let period = c.u32()?;
    let _sliding = c.u32()?;
    let period = period.max(1);
    let pattern = match (kind, frequency) {
        (0x0000, 0x200A) => Pattern::Daily((period / 1440).max(1)),
        (0x0001, _) => {
            let mask = c.u32()?;
            Pattern::Weekly(period, u8::try_from(mask & 0x7f).ok()?)
        }
        (0x0002, 0x200C) => Pattern::Monthly(period, u8::try_from(c.u32()?).ok()?),
        (0x0002, 0x200D) => {
            let _day = c.u32()?;
            Pattern::Yearly((period / 12).max(1))
        }
        (0x0003, 0x200C) => {
            let mask = c.u32()?;
            let n = c.u32()?;
            Pattern::MonthlyNth(
                period,
                u8::try_from(mask & 0x7f).ok()?,
                u8::try_from(n).ok()?,
            )
        }
        (0x0003, 0x200D) => {
            let mask = c.u32()?;
            let n = c.u32()?;
            Pattern::YearlyNth(
                (period / 12).max(1),
                u8::try_from(mask & 0x7f).ok()?,
                u8::try_from(n).ok()?,
            )
        }
        _ => return None,
    };
    let end_type = c.u32()?;
    let occurrences = c.u32()?;
    let _first_dow = c.u32()?;
    let deleted_count = c.u32()?;
    if deleted_count > 10_000 {
        return None;
    }
    let mut deleted = Vec::new();
    for _ in 0..deleted_count {
        deleted.push(date_of_minutes(c.u32()?));
    }
    let modified = c.u32()?;
    if modified > 10_000 {
        return None;
    }
    for _ in 0..modified {
        c.u32()?;
    }
    let start_date = c.u32()?;
    let end_date = c.u32()?;
    let end = match end_type {
        0x2021 => End::Until(date_of_minutes(end_date)),
        0x2022 => End::Count(occurrences.max(1)),
        _ => End::Never,
    };
    // Version 2 fields of the appointment pattern: the clock times.
    let offsets = (|| {
        let _reader2 = c.u32()?;
        let _writer2 = c.u32()?;
        Some((c.u32()?, c.u32()?))
    })();
    Some(Recurrence {
        pattern,
        end,
        deleted,
        modified,
        first_day: date_of_minutes(start_date),
        offsets,
    })
}

const DAYS: [&str; 7] = ["su", "mo", "tu", "we", "th", "fr", "sa"];

fn by_day(mask: u8, nth: Option<u8>) -> Value {
    Value::Array(
        (0..7)
            .filter(|i| mask & (1 << i) != 0)
            .map(|i| {
                let mut d = json!({"@type": "NDay", "day": DAYS[i]});
                if let (Some(n), Some(o)) = (nth, d.as_object_mut()) {
                    let n = if n >= 5 { -1 } else { i64::from(n) };
                    o.insert("nthOfPeriod".into(), json!(n));
                }
                d
            })
            .collect(),
    )
}

/// The weekday (0 is Sunday) of a day given in Unix seconds.
fn weekday_of(seconds: i64) -> u8 {
    u8::try_from((seconds.div_euclid(86_400) + 4).rem_euclid(7)).unwrap_or(0)
}

fn rule(r: &Recurrence, start_text: &str) -> Value {
    let mut rule = Map::new();
    rule.insert("@type".into(), json!("RecurrenceRule"));
    let interval = |rule: &mut Map<String, Value>, n: u32| {
        if n > 1 {
            rule.insert("interval".into(), json!(n));
        }
    };
    match &r.pattern {
        Pattern::Daily(n) => {
            rule.insert("frequency".into(), json!("daily"));
            interval(&mut rule, *n);
        }
        Pattern::Weekly(n, mask) => {
            rule.insert("frequency".into(), json!("weekly"));
            interval(&mut rule, *n);
            rule.insert("byDay".into(), by_day(*mask, None));
        }
        Pattern::Monthly(n, day) => {
            rule.insert("frequency".into(), json!("monthly"));
            interval(&mut rule, *n);
            rule.insert("byMonthDay".into(), json!([day]));
        }
        Pattern::MonthlyNth(n, mask, nth) => {
            rule.insert("frequency".into(), json!("monthly"));
            interval(&mut rule, *n);
            rule.insert("byDay".into(), by_day(*mask, Some(*nth)));
        }
        Pattern::Yearly(n) => {
            rule.insert("frequency".into(), json!("yearly"));
            interval(&mut rule, *n);
        }
        Pattern::YearlyNth(n, mask, nth) => {
            rule.insert("frequency".into(), json!("yearly"));
            interval(&mut rule, *n);
            let month = start_text
                .get(5..7)
                .and_then(|m| m.parse::<u32>().ok())
                .unwrap_or(1);
            rule.insert("byMonth".into(), json!([month.to_string()]));
            rule.insert("byDay".into(), by_day(*mask, Some(*nth)));
        }
    }
    match &r.end {
        End::Never => {}
        End::Count(n) => {
            rule.insert("count".into(), json!(n));
        }
        End::Until(day) => {
            let time = start_text.get(10..).unwrap_or("T23:59:59");
            rule.insert("until".into(), json!(format!("{}{time}", plain_date(*day))));
        }
    }
    Value::Object(rule)
}

/// The first occurrence on or after the series' first day. Outlook records
/// the first day of the range, which need not be an occurrence.
fn first_occurrence(r: &Recurrence) -> i64 {
    let day = r.first_day;
    match &r.pattern {
        Pattern::Weekly(_, mask) if *mask != 0 => (0..7)
            .map(|i| day + i * 86_400)
            .find(|d| mask & (1 << weekday_of(*d)) != 0)
            .unwrap_or(day),
        Pattern::Monthly(_, wanted) if *wanted >= 1 => {
            let current = edit::civil_text(day);
            let today: u8 = current[8..10].parse().unwrap_or(1);
            if today <= *wanted {
                day + (i64::from(*wanted) - i64::from(today)) * 86_400
            } else {
                day
            }
        }
        _ => day,
    }
}

// ---- appointments ------------------------------------------------------------

const GOID_MARKER: &[u8] = b"vCal-Uid\x01\x00\x00\x00";

/// The iCalendar `UID` an Outlook global object id stands for: the uid
/// written into it by another client, else the id in hexadecimal (what
/// Outlook itself writes to an `.ics` file).
fn uid_from_goid(goid: &[u8]) -> Option<String> {
    if goid.len() < 16 {
        return None;
    }
    if let Some(at) = goid
        .windows(GOID_MARKER.len())
        .position(|w| w == GOID_MARKER)
    {
        let rest = &goid[at + GOID_MARKER.len()..];
        let end = rest.iter().position(|b| *b == 0).unwrap_or(rest.len());
        if let Ok(uid) = std::str::from_utf8(&rest[..end])
            && !uid.is_empty()
        {
            return Some(uid.to_owned());
        }
    }
    Some(goid.iter().map(|b| format!("{b:02X}")).collect())
}

fn text_of(props: &Props, id: u16) -> Option<String> {
    props
        .text(id)
        .map(|t| t.replace("\r\n", "\n").trim().to_owned())
        .filter(|t| !t.is_empty())
}

fn address_of(row: &Props) -> Option<String> {
    let smtp = row.text(prop::SMTP_ADDRESS);
    let plain = row
        .text(prop::ADDRTYPE)
        .filter(|t| t.eq_ignore_ascii_case("SMTP"))
        .and_then(|_| row.text(prop::EMAIL_ADDRESS));
    smtp.or(plain)
        .filter(|a| a.contains('@'))
        .map(str::to_owned)
}

fn participants(bag: &MessageBag) -> Option<Value> {
    if bag.recipients.is_empty() {
        return None;
    }
    let mut out = Map::new();
    let organizer = bag
        .props
        .text(prop::SENT_REPRESENTING_SMTP_ADDRESS)
        .or_else(|| {
            bag.props
                .text(prop::SENT_REPRESENTING_ADDRTYPE)
                .filter(|t| t.eq_ignore_ascii_case("SMTP"))
                .and_then(|_| bag.props.text(prop::SENT_REPRESENTING_EMAIL_ADDRESS))
        })
        .filter(|a| a.contains('@'));
    if let Some(email) = organizer {
        let mut p = Map::new();
        p.insert("@type".into(), json!("Participant"));
        p.insert("email".into(), json!(email));
        if let Some(name) = bag.props.text(prop::SENT_REPRESENTING_NAME) {
            p.insert("name".into(), json!(name));
        }
        p.insert("roles".into(), json!({"owner": true, "attendee": true}));
        p.insert("participationStatus".into(), json!("accepted"));
        out.insert("1".into(), Value::Object(p));
    }
    for row in &bag.recipients {
        let Some(email) = address_of(row) else {
            continue;
        };
        if organizer.is_some_and(|o| o.eq_ignore_ascii_case(&email)) {
            continue;
        }
        let mut p = Map::new();
        p.insert("@type".into(), json!("Participant"));
        p.insert("email".into(), json!(email));
        if let Some(name) = row.text(prop::DISPLAY_NAME).filter(|n| *n != email) {
            p.insert("name".into(), json!(name));
        }
        // Recipient type: To is required, Cc optional, Bcc a resource.
        let roles = match row.int(prop::RECIPIENT_TYPE) {
            Some(2) => json!({"attendee": true, "optional": true}),
            Some(3) => json!({"attendee": true}),
            _ => json!({"attendee": true}),
        };
        p.insert("roles".into(), roles);
        p.insert("participationStatus".into(), json!("needs-action"));
        out.insert((out.len() + 1).to_string(), Value::Object(p));
    }
    (!out.is_empty()).then_some(Value::Object(out))
}

/// Converts an appointment.
///
/// # Errors
///
/// A class when the item has no usable start.
pub fn convert_appointment(bag: &MessageBag, fallback_uid: &str) -> Result<PimItem, &'static str> {
    let props = &bag.props;
    let mut left_out: Vec<&'static str> = Vec::new();
    let start_utc = props.time(named::APPT_START).map(filetime_to_unix);
    let end_utc = props.time(named::APPT_END).map(filetime_to_unix);
    let all_day = props.int(named::APPT_ALL_DAY) == Some(1);
    let recurrence = if props.int(named::APPT_IS_RECURRING) == Some(1) {
        let parsed = props.bytes(named::APPT_RECUR).and_then(parse_recurrence);
        if parsed.is_none() {
            left_out.push("recurrence");
        }
        parsed
    } else {
        None
    };

    let (start, end, time_zone, all_day) = if let Some(r) = &recurrence {
        // The series' clock times come from the pattern, in local time:
        // the start is a floating time, so every occurrence keeps its time
        // of day across daylight-saving changes.
        let first = first_occurrence(r);
        let (from, to) = match r.offsets {
            Some((a, b)) => (i64::from(a), i64::from(b)),
            None => {
                let s = start_utc.ok_or("no start")?;
                let e = end_utc.unwrap_or(s);
                (0, (e - s).max(0) / 60)
            }
        };
        let all_day = all_day || (from == 0 && to > 0 && to % 1440 == 0);
        let start = first + from * 60;
        let end = if all_day {
            first + to.max(1440) * 60
        } else {
            first + to.max(from) * 60
        };
        (start, end, None, all_day)
    } else if all_day {
        let s = day_of(start_utc.ok_or("no start")?);
        let e = end_utc.map_or(s + 86_400, day_of).max(s + 86_400);
        (s, e, None, true)
    } else {
        let s = start_utc.ok_or("no start")?;
        (
            s,
            end_utc.unwrap_or(s).max(s),
            Some("UTC".to_owned()),
            false,
        )
    };

    let title = text_of(props, prop::SUBJECT).unwrap_or_default();
    let changes = edit::EventChanges {
        title,
        description: text_of(props, prop::BODY),
        location: text_of(props, named::APPT_LOCATION),
        start: edit::civil_text(start),
        end: edit::civil_text(end),
        time_zone,
        all_day,
        repeat: edit::Choice::Set(None),
        reminder_minutes: if props.int(named::REMINDER_SET) == Some(1) {
            edit::Choice::Set(props.int(named::REMINDER_DELTA).filter(|m| *m >= 0))
        } else {
            edit::Choice::Set(None)
        },
        categories: None,
        show_as: None,
        private: None,
    };
    let mut body = edit::new_event(&changes).map_err(|_| "invalid time")?;

    let start_text = edit::civil_text(start);
    if let Some(r) = &recurrence {
        body.insert("recurrenceRule".into(), rule(r, &start_text));
        let overrides: Map<String, Value> = r
            .deleted
            .iter()
            .map(|day| {
                // An occurrence is identified by its start on the series'
                // clock.
                let at = day + (start - start.div_euclid(86_400) * 86_400);
                (edit::civil_text(at), json!({"excluded": true}))
            })
            .collect();
        if !overrides.is_empty() {
            body.insert("recurrenceOverrides".into(), Value::Object(overrides));
        }
        if r.modified > 0 {
            left_out.push("recurrence exceptions");
        }
    }

    if let Some(p) = participants(bag) {
        body.insert("participants".into(), p);
    }
    match props.int(named::APPT_BUSY_STATUS) {
        Some(0) => {
            body.insert("freeBusyStatus".into(), json!("free"));
        }
        Some(_) => {}
        None => {}
    }
    if props.int(named::PRIVATE) == Some(1) {
        body.insert("privacy".into(), json!("private"));
    }
    if !bag.attachments.is_empty() || bag.unreadable_attachments > 0 {
        left_out.push("attachments");
    }
    let uid = props
        .bytes(named::GLOBAL_OBJECT_ID)
        .and_then(uid_from_goid)
        .unwrap_or_else(|| fallback_uid.to_owned());
    body.insert("uid".into(), json!(uid));
    Ok(PimItem { body, left_out })
}

// ---- contacts ----------------------------------------------------------------

fn join(parts: &[&str], sep: &str) -> String {
    parts
        .iter()
        .map(|p| p.trim())
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join(sep)
}

fn address(props: &Props, ids: [u16; 5]) -> String {
    let get = |i: usize| props.text(ids[i]).unwrap_or("");
    let region = join(&[get(2), get(3)], " ");
    join(
        &[&get(0).replace(['\r', '\n'], ", "), get(1), &region, get(4)],
        ", ",
    )
}

/// Converts a contact.
///
/// # Errors
///
/// A class when the item has no name, organisation or email address.
pub fn convert_contact(bag: &MessageBag, fallback_uid: &str) -> Result<PimItem, &'static str> {
    let p = &bag.props;
    let mut left_out: Vec<&'static str> = Vec::new();
    let mut input = ContactInput {
        given: join(
            &[
                p.text(prop::GIVEN_NAME).unwrap_or(""),
                p.text(prop::MIDDLE_NAME).unwrap_or(""),
            ],
            " ",
        ),
        surname: p.text(prop::SURNAME).unwrap_or("").trim().to_owned(),
        title: p.text(prop::JOB_TITLE).unwrap_or("").trim().to_owned(),
        organization: p.text(prop::COMPANY).unwrap_or("").trim().to_owned(),
        notes: text_of(p, prop::BODY).unwrap_or_default(),
        ..ContactInput::default()
    };
    if input.given.is_empty()
        && input.surname.is_empty()
        && let Some(full) = p.text(prop::DISPLAY_NAME)
    {
        match full.trim().rsplit_once(' ') {
            Some((g, s)) => {
                input.given = g.to_owned();
                input.surname = s.to_owned();
            }
            None => input.given = full.trim().to_owned(),
        }
    }
    for (address_id, type_id) in [
        (named::EMAIL1_ADDRESS, named::EMAIL1_TYPE),
        (named::EMAIL2_ADDRESS, named::EMAIL2_TYPE),
        (named::EMAIL3_ADDRESS, named::EMAIL3_TYPE),
    ] {
        let Some(value) = p.text(address_id) else {
            continue;
        };
        // An Exchange address is a directory path, not a mailbox name.
        let is_smtp = p
            .text(type_id)
            .is_none_or(|t| t.eq_ignore_ascii_case("SMTP"))
            && value.contains('@');
        if is_smtp {
            input.emails.push(EntryInput {
                key: None,
                label: "other".into(),
                value: value.trim().to_owned(),
            });
        } else if !left_out.contains(&"Exchange address") {
            left_out.push("Exchange address");
        }
    }
    for (id, label) in [
        (prop::MOBILE_PHONE, "mobile"),
        (prop::BUSINESS_PHONE, "work"),
        (prop::BUSINESS_PHONE2, "work"),
        (prop::HOME_PHONE, "home"),
        (prop::HOME_PHONE2, "home"),
        (prop::OTHER_PHONE, "other"),
        (prop::PRIMARY_PHONE, "other"),
    ] {
        if let Some(number) = p.text(id)
            && !input.phones.iter().any(|e| e.value == number.trim())
        {
            input.phones.push(EntryInput {
                key: None,
                label: label.into(),
                value: number.trim().to_owned(),
            });
        }
    }
    for (label, ids) in [
        (
            "work",
            [
                named::WORK_STREET,
                named::WORK_CITY,
                named::WORK_STATE,
                named::WORK_POSTAL_CODE,
                named::WORK_COUNTRY,
            ],
        ),
        (
            "home",
            [
                prop::HOME_STREET,
                prop::HOME_CITY,
                prop::HOME_STATE,
                prop::HOME_POSTAL_CODE,
                prop::HOME_COUNTRY,
            ],
        ),
        (
            "other",
            [
                prop::OTHER_STREET,
                prop::OTHER_CITY,
                prop::OTHER_STATE,
                prop::OTHER_POSTAL_CODE,
                prop::OTHER_COUNTRY,
            ],
        ),
    ] {
        let full = address(p, ids);
        if !full.is_empty() {
            input.addresses.push(EntryInput {
                key: None,
                label: label.into(),
                value: full,
            });
        }
    }
    if let Some(t) = p.time(prop::BIRTHDAY) {
        let day = plain_date(day_of(filetime_to_unix(t)));
        let number = |r: std::ops::Range<usize>| day[r].parse::<u32>().ok();
        // Outlook writes the year 4501 for "no birthday".
        if let (Some(y), Some(m), Some(d)) = (number(0..4), number(5..7), number(8..10))
            && (1..4501).contains(&y)
            && let (Ok(year), Ok(month), Ok(day)) =
                (u16::try_from(y), u8::try_from(m), u8::try_from(d))
        {
            input.birthday = Some(Birthday {
                day,
                month,
                year: Some(year),
            });
        }
    }
    if !bag.attachments.is_empty() || bag.unreadable_attachments > 0 {
        left_out.push("attachments");
    }
    let mut body = contact::apply_input(&Map::new(), &input).map_err(|_| "no name or address")?;
    body.insert("uid".into(), json!(fallback_uid));
    Ok(PimItem { body, left_out })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bag::Value as V;

    fn at(text: &str) -> i64 {
        edit::civil_seconds(text).unwrap()
    }

    /// A `PtypTime` for Unix seconds.
    fn filetime(unix: i64) -> V {
        V::Time((unix + 11_644_473_600) * 10_000_000)
    }

    const FALLBACK: &str = "pst.0000000000000001.00000042@import.nomailer.invalid";

    fn appointment() -> MessageBag {
        MessageBag {
            props: Props::new()
                .with(prop::MESSAGE_CLASS, V::Text("IPM.Appointment".into()))
                .with(prop::SUBJECT, V::Text("Design review".into()))
                .with(prop::BODY, V::Text("Agenda\r\nitems".into()))
                .with(named::APPT_LOCATION, V::Text("Room 2".into()))
                .with(named::APPT_START, filetime(at("2027-11-26T14:00:00")))
                .with(named::APPT_END, filetime(at("2027-11-26T15:00:00")))
                .with(named::REMINDER_SET, V::Bool(true))
                .with(named::REMINDER_DELTA, V::Int(15)),
            ..MessageBag::default()
        }
    }

    #[test]
    fn a_plain_appointment_becomes_a_utc_event() {
        let item = convert_appointment(&appointment(), FALLBACK).unwrap();
        let b = &item.body;
        assert_eq!(b["title"], "Design review");
        assert_eq!(b["description"], "Agenda\nitems");
        assert_eq!(b["timeZone"], "UTC");
        assert_eq!(b["duration"], "PT1H");
        assert_eq!(b["uid"], FALLBACK);
        let start = b["start"].as_str().unwrap();
        assert_eq!(edit::civil_seconds(start), Some(at("2027-11-26T14:00:00")));
        assert_eq!(b["alerts"]["1"]["trigger"]["offset"], "-PT15M");
        assert!(b.get("recurrenceRule").is_none());
        assert!(item.left_out.is_empty());
    }

    #[test]
    fn all_day_events_keep_their_dates_whichever_way_midnight_is_stored() {
        // 2027-12-01 and 2027-12-02 at 00:00 UTC; and the same dates as
        // local midnights of UTC+7, which are 17:00 UTC the day before.
        let midnight = at("2027-12-01T00:00:00");
        for shift in [0, -7 * 3600, 5 * 3600] {
            let mut bag = appointment();
            bag.props.insert(named::APPT_ALL_DAY, V::Bool(true));
            bag.props
                .insert(named::APPT_START, filetime(midnight + shift));
            bag.props
                .insert(named::APPT_END, filetime(midnight + 86_400 + shift));
            let b = convert_appointment(&bag, FALLBACK).unwrap().body;
            assert_eq!(b["showWithoutTime"], true, "shift {shift}");
            assert_eq!(b["start"], "2027-12-01T00:00:00", "shift {shift}");
            assert_eq!(b["duration"], "P1D", "shift {shift}");
            assert!(b.get("timeZone").is_none());
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn recurrence_blob(
        frequency: u16,
        kind: u16,
        period: u32,
        specific: &[u32],
        end: (u32, u32, u32),
        deleted: &[u32],
        start_date: u32,
        offsets: (u32, u32),
    ) -> Vec<u8> {
        let mut b = Vec::new();
        let w16 = |b: &mut Vec<u8>, v: u16| b.extend(v.to_le_bytes());
        let w32 = |b: &mut Vec<u8>, v: u32| b.extend(v.to_le_bytes());
        w16(&mut b, 0x3004);
        w16(&mut b, 0x3004);
        w16(&mut b, frequency);
        w16(&mut b, kind);
        w16(&mut b, 0);
        w32(&mut b, 0);
        w32(&mut b, period);
        w32(&mut b, 0);
        for v in specific {
            w32(&mut b, *v);
        }
        w32(&mut b, end.0);
        w32(&mut b, end.1);
        w32(&mut b, 0);
        w32(&mut b, u32::try_from(deleted.len()).unwrap());
        for d in deleted {
            w32(&mut b, *d);
        }
        w32(&mut b, 0);
        w32(&mut b, start_date);
        w32(&mut b, end.2);
        w32(&mut b, 0x3006);
        w32(&mut b, 0x3008);
        w32(&mut b, offsets.0);
        w32(&mut b, offsets.1);
        b
    }

    /// Minutes since 1601 of a Unix day.
    fn minutes(unix_day: i64) -> u32 {
        u32::try_from((unix_day / 86_400 + DAYS_1601_TO_1970) * 1440).unwrap()
    }

    #[test]
    fn a_weekly_series_keeps_its_local_time_days_end_and_deleted_dates() {
        // Every second week on Monday and Wednesday, from Monday 2027-11-29,
        // 09:00 to 09:30, three occurrences, the second one deleted.
        let monday = at("2027-11-29T00:00:00");
        assert_eq!(weekday_of(monday), 1);
        let blob = recurrence_blob(
            0x200B,
            0x0001,
            2,
            &[0b0001010],
            (0x2022, 3, 0x5AE9_80DF),
            &[minutes(monday + 2 * 86_400)],
            minutes(monday),
            (540, 570),
        );
        let mut bag = appointment();
        bag.props.insert(named::APPT_IS_RECURRING, V::Bool(true));
        bag.props.insert(named::APPT_RECUR, V::Bytes(blob));
        let b = convert_appointment(&bag, FALLBACK).unwrap().body;
        assert_eq!(b["start"], "2027-11-29T09:00:00");
        assert!(b.get("timeZone").is_none());
        assert_eq!(b["duration"], "PT30M");
        let rule = &b["recurrenceRule"];
        assert_eq!(rule["frequency"], "weekly");
        assert_eq!(rule["interval"], 2);
        assert_eq!(rule["count"], 3);
        let days: Vec<_> = rule["byDay"]
            .as_array()
            .unwrap()
            .iter()
            .map(|d| d["day"].as_str().unwrap())
            .collect();
        assert_eq!(days, ["mo", "we"]);
        assert_eq!(
            b["recurrenceOverrides"]["2027-12-01T09:00:00"]["excluded"],
            true
        );
    }

    #[test]
    fn a_series_whose_first_day_is_not_an_occurrence_starts_on_one() {
        // Weekly on Friday, but the range begins on Monday 2027-11-29.
        let monday = at("2027-11-29T00:00:00");
        let blob = recurrence_blob(
            0x200B,
            0x0001,
            1,
            &[0b0100000],
            (0x2023, 0, 0x5AE9_80DF),
            &[],
            minutes(monday),
            (600, 660),
        );
        let mut bag = appointment();
        bag.props.insert(named::APPT_IS_RECURRING, V::Bool(true));
        bag.props.insert(named::APPT_RECUR, V::Bytes(blob));
        let b = convert_appointment(&bag, FALLBACK).unwrap().body;
        assert_eq!(b["start"], "2027-12-03T10:00:00");
        assert!(b["recurrenceRule"].get("count").is_none());
        assert!(b["recurrenceRule"].get("until").is_none());
    }

    #[test]
    fn monthly_nth_and_until_patterns() {
        let day = at("2027-12-01T00:00:00"); // a Wednesday
        let blob = recurrence_blob(
            0x200C,
            0x0003,
            1,
            &[0b0001000, 5],
            (0x2021, 0, minutes(at("2028-12-01T00:00:00"))),
            &[],
            minutes(day),
            (0, 1440),
        );
        let mut bag = appointment();
        bag.props.insert(named::APPT_IS_RECURRING, V::Bool(true));
        bag.props.insert(named::APPT_RECUR, V::Bytes(blob));
        let b = convert_appointment(&bag, FALLBACK).unwrap().body;
        let rule = &b["recurrenceRule"];
        assert_eq!(rule["frequency"], "monthly");
        assert_eq!(rule["byDay"][0]["nthOfPeriod"], -1);
        assert_eq!(rule["until"], "2028-12-01T00:00:00");
        assert_eq!(b["showWithoutTime"], true);
    }

    #[test]
    fn an_unreadable_recurrence_gives_a_single_event_and_a_note() {
        let mut bag = appointment();
        bag.props.insert(named::APPT_IS_RECURRING, V::Bool(true));
        bag.props.insert(named::APPT_RECUR, V::Bytes(vec![1, 2, 3]));
        let item = convert_appointment(&bag, FALLBACK).unwrap();
        assert_eq!(item.left_out, ["recurrence"]);
        assert!(item.body.get("recurrenceRule").is_none());
        assert_eq!(item.body["timeZone"], "UTC");
    }

    #[test]
    fn meetings_get_an_organizer_and_attendees() {
        let mut bag = appointment();
        bag.props.insert(
            prop::SENT_REPRESENTING_SMTP_ADDRESS,
            V::Text("boss@example.test".into()),
        );
        bag.props
            .insert(prop::SENT_REPRESENTING_NAME, V::Text("Boss".into()));
        bag.recipients.push(
            Props::new()
                .with(prop::DISPLAY_NAME, V::Text("Ann".into()))
                .with(prop::ADDRTYPE, V::Text("SMTP".into()))
                .with(prop::EMAIL_ADDRESS, V::Text("ann@example.test".into()))
                .with(prop::RECIPIENT_TYPE, V::Int(1)),
        );
        bag.recipients.push(
            Props::new()
                .with(prop::ADDRTYPE, V::Text("EX".into()))
                .with(prop::EMAIL_ADDRESS, V::Text("/o=Org/cn=x".into())),
        );
        bag.recipients.push(
            Props::new()
                .with(prop::SMTP_ADDRESS, V::Text("boss@example.test".into()))
                .with(prop::RECIPIENT_TYPE, V::Int(2)),
        );
        let b = convert_appointment(&bag, FALLBACK).unwrap().body;
        let p = b["participants"].as_object().unwrap();
        assert_eq!(p.len(), 2, "{p:?}");
        assert_eq!(p["1"]["roles"]["owner"], true);
        assert_eq!(p["2"]["email"], "ann@example.test");
    }

    #[test]
    fn the_global_object_id_gives_the_uid() {
        let mut goid = vec![
            0x04, 0, 0, 0, 0x82, 0, 0xE0, 0, 0x74, 0xC5, 0xB7, 0x10, 0x1A, 0x82, 0xE0, 0x08,
        ];
        goid.extend([0; 20]);
        goid.extend(b"vCal-Uid\x01\x00\x00\x00abc-123@example.test\0");
        assert_eq!(
            uid_from_goid(&goid).as_deref(),
            Some("abc-123@example.test")
        );
        let plain = [
            0x04, 0, 0, 0, 0x82, 0, 0xE0, 0, 0x74, 0xC5, 0xB7, 0x10, 0x1A, 0x82, 0xE0, 0x08, 1, 2,
        ];
        assert_eq!(
            uid_from_goid(&plain).as_deref(),
            Some(
                "04000000820 0E00074C5B7101A82E0080102"
                    .replace(' ', "")
                    .as_str()
            )
        );
        assert_eq!(uid_from_goid(&[1, 2, 3]), None);
        let mut bag = appointment();
        bag.props.insert(named::GLOBAL_OBJECT_ID, V::Bytes(goid));
        let b = convert_appointment(&bag, FALLBACK).unwrap().body;
        assert_eq!(b["uid"], "abc-123@example.test");
    }

    #[test]
    fn an_appointment_without_a_start_fails() {
        let mut bag = appointment();
        bag.props = Props::new().with(prop::MESSAGE_CLASS, V::Text("IPM.Appointment".into()));
        assert!(convert_appointment(&bag, FALLBACK).is_err());
        assert!(matches!(convert_pim(&bag, FALLBACK), PimOutcome::Failed(_)));
    }

    fn contact() -> MessageBag {
        MessageBag {
            props: Props::new()
                .with(prop::MESSAGE_CLASS, V::Text("IPM.Contact".into()))
                .with(prop::GIVEN_NAME, V::Text("Jane".into()))
                .with(prop::MIDDLE_NAME, V::Text("Q".into()))
                .with(prop::SURNAME, V::Text("Doe".into()))
                .with(prop::COMPANY, V::Text("Example Ltd".into()))
                .with(prop::JOB_TITLE, V::Text("Manager".into()))
                .with(named::EMAIL1_TYPE, V::Text("SMTP".into()))
                .with(named::EMAIL1_ADDRESS, V::Text("jane@example.test".into()))
                .with(named::EMAIL2_TYPE, V::Text("EX".into()))
                .with(
                    named::EMAIL2_ADDRESS,
                    V::Text("/o=Org/ou=x/cn=Recipients/cn=jane".into()),
                )
                .with(prop::MOBILE_PHONE, V::Text("0900".into()))
                .with(prop::BUSINESS_PHONE, V::Text("0280".into()))
                .with(prop::HOME_STREET, V::Text("1 Example Street".into()))
                .with(prop::HOME_CITY, V::Text("Ho Chi Minh City".into()))
                .with(prop::HOME_COUNTRY, V::Text("Vietnam".into()))
                .with(prop::BIRTHDAY, filetime(at("1990-02-03T00:00:00")))
                .with(prop::BODY, V::Text("Notes".into())),
            ..MessageBag::default()
        }
    }

    #[test]
    fn a_contact_keeps_what_the_form_models() {
        let item = convert_contact(&contact(), FALLBACK).unwrap();
        let v = contact::view(&item.body);
        assert_eq!(v.uid.as_deref(), Some(FALLBACK));
        assert_eq!(v.given_name.as_deref(), Some("Jane Q"));
        assert_eq!(v.surname.as_deref(), Some("Doe"));
        assert_eq!(v.organizations, ["Example Ltd"]);
        assert_eq!(v.emails.len(), 1);
        assert_eq!(v.phones.len(), 2);
        assert_eq!(
            v.addresses[0].text,
            "1 Example Street, Ho Chi Minh City, Vietnam"
        );
        assert_eq!(
            v.birthday,
            Some(Birthday {
                day: 3,
                month: 2,
                year: Some(1990)
            })
        );
        assert_eq!(item.left_out, ["Exchange address"]);
    }

    #[test]
    fn outlooks_no_birthday_and_empty_contacts_are_handled() {
        let mut bag = contact();
        // 4501-08-31 00:00 UTC.
        bag.props
            .insert(prop::BIRTHDAY, filetime(at("4501-08-31T00:00:00")));
        let item = convert_contact(&bag, FALLBACK).unwrap();
        assert_eq!(contact::view(&item.body).birthday, None);
        let empty = MessageBag {
            props: Props::new().with(prop::MESSAGE_CLASS, V::Text("IPM.Contact".into())),
            ..MessageBag::default()
        };
        assert_eq!(convert_contact(&empty, FALLBACK), Err("no name or address"));
        // Only a display name: split at the last space.
        let named_only = MessageBag {
            props: Props::new()
                .with(prop::MESSAGE_CLASS, V::Text("IPM.Contact".into()))
                .with(prop::DISPLAY_NAME, V::Text("An Van Nguyen".into())),
            ..MessageBag::default()
        };
        let v = contact::view(&convert_contact(&named_only, FALLBACK).unwrap().body);
        assert_eq!(v.surname.as_deref(), Some("Nguyen"));
        assert_eq!(v.given_name.as_deref(), Some("An Van"));
    }

    #[test]
    fn other_classes_are_skipped_by_short_name() {
        let bag = MessageBag {
            props: Props::new().with(prop::MESSAGE_CLASS, V::Text("IPM.DistList".into())),
            ..MessageBag::default()
        };
        assert_eq!(
            convert_pim(&bag, FALLBACK),
            PimOutcome::Skip("IPM.DistList".into())
        );
        assert!(is_appointment_class("ipm.appointment.custom"));
        assert!(!is_appointment_class("IPM.Schedule.Meeting.Request"));
        assert!(is_contact_class("IPM.Contact"));
    }
}
