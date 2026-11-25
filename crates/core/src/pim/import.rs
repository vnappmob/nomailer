//! Importing calendars and contacts from files (P3 "Import calendars and
//! contacts from Outlook": `.ics`, `.vcf` and Outlook's CSV export; the PST
//! items are converted in `import-pst` and arrive as bodies too).
//!
//! The readers turn a file's bytes into JSCalendar events and JSContact
//! cards, the forms the store keeps. They never fail on a bad record: the
//! record is counted and the rest is read. Nothing here logs or reports
//! what a file holds; callers get counts and classes only.
//!
//! Applying the result ([`add_objects`]) goes through the operation queue
//! like any other change (invariant 2); the new calendar or address book
//! that receives it is the one step that does not, see [`ensure_collection`].
//!
//! See the architecture document, "P3: importing calendars and contacts".

use std::collections::BTreeMap;

use ical::jscalendar::IcalJscalendarVersion;
use ical::tree::cst::IcalCst;
use serde_json::{Map, Value};

use super::contact::{self, Birthday, ContactInput, EntryInput};
use super::ops::{self, PimError};
use super::{CollectionId, PimStore, text};
use crate::backend::mail::MailError;
use crate::backend::pim::{PimBackend, PimKind};
use crate::model::AccountId;
use crate::shell::Clock;

/// The largest file read, in bytes. Calendars and address books are text
/// of some megabytes at most; a larger file is not one.
pub const MAX_FILE: u64 = 64 * 1024 * 1024;

// ---- text and identity -------------------------------------------------------

/// The text of a file. A byte-order mark picks UTF-8 or UTF-16; otherwise
/// valid UTF-8 is read as it is and anything else is read as Windows-1252,
/// the encoding an Outlook CSV export has on most systems. `label` names an
/// encoding to use instead (`windows-1258` for Vietnamese exports, say);
/// an unknown label is ignored.
#[must_use]
pub fn decode_text(bytes: &[u8], label: Option<&str>) -> String {
    if let Some(enc) = label.and_then(|l| encoding_rs::Encoding::for_label(l.trim().as_bytes())) {
        return enc.decode(bytes).0.into_owned();
    }
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF])
        || bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
    {
        // `decode` sniffs the byte-order mark.
        return encoding_rs::UTF_8.decode(bytes).0.into_owned();
    }
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_owned(),
        Err(_) => encoding_rs::WINDOWS_1252
            .decode_without_bom_handling(bytes)
            .0
            .into_owned(),
    }
}

/// A `uid` for an object that has none, derived from its content so that
/// reading the same file again gives the same one (a second import then
/// finds the first one's objects instead of adding copies).
#[must_use]
pub fn derived_uid(kind: &str, content: &str) -> String {
    let hash = |seed: u64| {
        content.bytes().fold(seed, |h, b| {
            (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3)
        })
    };
    format!(
        "{kind}-{:016x}{:016x}@import.nomailer.invalid",
        hash(0xcbf2_9ce4_8422_2325),
        hash(0x84222325cbf29ce4)
    )
}

/// What a reader found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Read {
    /// Objects ready for [`add_objects`].
    pub objects: Vec<Map<String, Value>>,
    /// Records that are not imported, by class (for example `VTODO`).
    pub skipped: BTreeMap<String, u32>,
    /// Records that could not be read.
    pub unreadable: u32,
}

impl Read {
    fn skip(&mut self, class: &str) {
        *self.skipped.entry(class.to_owned()).or_insert(0) += 1;
    }
}

// ---- .ics --------------------------------------------------------------------

/// Reads the events of an iCalendar file (it may hold several calendars).
/// Tasks, journal entries and free/busy records are skipped and counted.
/// Events without a start are unreadable; events without a `uid` get a
/// derived one.
#[must_use]
pub fn read_ics(bytes: &[u8]) -> Read {
    let mut read = Read::default();
    for parsed in IcalCst::parse_many(bytes) {
        let Ok(cst) = parsed else {
            read.unreadable += 1;
            break;
        };
        let group = cst.decode().to_jscalendar_as(IcalJscalendarVersion::V2_0);
        let Some(entries) = group.get("entries").and_then(Value::as_array) else {
            continue;
        };
        for entry in entries.iter().filter_map(Value::as_object) {
            match text(entry, "@type") {
                Some("Event") => {}
                Some("Task") => {
                    read.skip("VTODO");
                    continue;
                }
                Some(other) => {
                    read.skip(other);
                    continue;
                }
                None => continue,
            }
            let mut body = entry.clone();
            for key in ["id", "method", "calendarIds"] {
                body.remove(key);
            }
            if text(&body, "start").is_none() {
                read.unreadable += 1;
                continue;
            }
            if text(&body, "uid").is_none_or(str::is_empty) {
                let uid = derived_uid("ics", &Value::Object(body.clone()).to_string());
                body.insert("uid".into(), Value::String(uid));
            }
            read.objects.push(body);
        }
    }
    read
}

// ---- .vcf --------------------------------------------------------------------

/// Reads the cards of a vCard file (versions 2.1, 3.0 and 4.0 in the common
/// forms). A card needs a name, an organisation or an email address;
/// groups are skipped and counted. Photos, categories, URLs and other
/// properties the contact form does not model are left out.
#[must_use]
pub fn read_vcf(bytes: &[u8]) -> Read {
    let mut read = Read::default();
    let text_form = decode_text(bytes, None);
    let mut card: Option<Vec<VLine>> = None;
    for line in unfold(&text_form) {
        let upper = line.trim().to_ascii_uppercase();
        if upper == "BEGIN:VCARD" {
            card = Some(Vec::new());
        } else if upper == "END:VCARD" {
            if let Some(lines) = card.take() {
                match card_from_lines(&lines) {
                    CardResult::Card(body) => read.objects.push(body),
                    CardResult::Skipped(class) => read.skip(class),
                    CardResult::Unreadable => read.unreadable += 1,
                }
            }
        } else if let Some(lines) = card.as_mut()
            && let Some(parsed) = VLine::parse(&line)
        {
            lines.push(parsed);
        }
    }
    if card.is_some() {
        // A card that never ends.
        read.unreadable += 1;
    }
    read
}

/// A content line: group prefix removed, name in upper case, parameters,
/// and the value decoded (quoted-printable) but not yet unescaped.
struct VLine {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

/// Unfolds lines (a line starting with a space or tab continues the one
/// before) and joins quoted-printable soft line breaks (`=` at the end).
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.lines() {
        if (raw.starts_with(' ') || raw.starts_with('\t'))
            && let Some(last) = out.last_mut()
        {
            last.push_str(&raw[1..]);
            continue;
        }
        if let Some(last) = out.last_mut()
            && last.ends_with('=')
            && last.to_ascii_uppercase().contains("QUOTED-PRINTABLE")
        {
            last.pop();
            last.push_str(raw);
            continue;
        }
        out.push(raw.to_owned());
    }
    out
}

impl VLine {
    fn parse(line: &str) -> Option<Self> {
        // The first colon outside a quoted parameter value ends the name
        // and parameters.
        let mut quoted = false;
        let mut split = None;
        for (i, c) in line.char_indices() {
            match c {
                '"' => quoted = !quoted,
                ':' if !quoted => {
                    split = Some(i);
                    break;
                }
                _ => {}
            }
        }
        let (head, value) = line.split_at(split?);
        let value = &value[1..];
        let mut parts = head.split(';');
        let name = parts.next()?.trim();
        let name = name.rsplit('.').next().unwrap_or(name).to_ascii_uppercase();
        if name.is_empty() {
            return None;
        }
        let mut params = Vec::new();
        for p in parts {
            let (k, v) = match p.split_once('=') {
                Some((k, v)) => (k.trim().to_ascii_uppercase(), v.trim().trim_matches('"')),
                // vCard 2.1 writes a bare type: `TEL;WORK;VOICE`.
                None => ("TYPE".to_owned(), p.trim()),
            };
            params.push((k, v.to_owned()));
        }
        let qp = params
            .iter()
            .any(|(k, v)| k == "ENCODING" && v.eq_ignore_ascii_case("QUOTED-PRINTABLE"));
        let value = if qp {
            let charset = params
                .iter()
                .find(|(k, _)| k == "CHARSET")
                .map(|(_, v)| v.as_str());
            decode_text(&quoted_printable(value), charset.or(Some("utf-8")))
        } else {
            value.to_owned()
        };
        Some(Self {
            name,
            params,
            value,
        })
    }

    /// The `TYPE` values, lower case, from `TYPE=a,b`, `TYPE=a;TYPE=b` and
    /// bare 2.1 types.
    fn types(&self) -> Vec<String> {
        self.params
            .iter()
            .filter(|(k, _)| k == "TYPE")
            .flat_map(|(_, v)| v.split(','))
            .map(|t| t.trim().to_ascii_lowercase())
            .collect()
    }
}

fn quoted_printable(value: &str) -> Vec<u8> {
    let b = value.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'='
            && i + 2 < b.len()
            && let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2]))
        {
            out.push(h * 16 + l);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    out
}

fn hex(b: u8) -> Option<u8> {
    char::from(b)
        .to_digit(16)
        .and_then(|d| u8::try_from(d).ok())
}

/// Splits a structured value at unescaped `;` (or `,` when `sep` is it) and
/// unescapes each part.
fn split_value(value: &str, sep: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut cur = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => cur.push('\n'),
                Some(other) => cur.push(other),
                None => {}
            }
        } else if c == sep {
            parts.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    parts.push(cur);
    parts
}

fn unescape(value: &str) -> String {
    split_value(value, '\u{0}').remove(0)
}

fn label_for(types: &[String]) -> &'static str {
    if types.iter().any(|t| t == "cell" || t == "mobile") {
        "mobile"
    } else if types.iter().any(|t| t == "work") {
        "work"
    } else if types.iter().any(|t| t == "home") {
        "home"
    } else {
        "other"
    }
}

enum CardResult {
    Card(Map<String, Value>),
    Skipped(&'static str),
    Unreadable,
}

fn card_from_lines(lines: &[VLine]) -> CardResult {
    let first = |name: &str| lines.iter().find(|l| l.name == name);
    let is_group = first("KIND").is_some_and(|l| l.value.trim().eq_ignore_ascii_case("group"))
        || first("X-ADDRESSBOOKSERVER-KIND")
            .is_some_and(|l| l.value.trim().eq_ignore_ascii_case("group"));
    if is_group {
        return CardResult::Skipped("group");
    }
    let mut input = ContactInput::default();
    if let Some(n) = first("N") {
        let p = split_value(&n.value, ';');
        let get = |i: usize| p.get(i).map_or("", |s| s.trim());
        input.surname = get(0).to_owned();
        input.given = [get(1), get(2)]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
    }
    if input.given.is_empty()
        && input.surname.is_empty()
        && let Some(f) = first("FN")
    {
        // No `N`: split the formatted name at its last space.
        let full = unescape(&f.value);
        match full.trim().rsplit_once(' ') {
            Some((g, s)) => {
                input.given = g.to_owned();
                input.surname = s.to_owned();
            }
            None => input.given = full.trim().to_owned(),
        }
    }
    if let Some(o) = first("ORG") {
        input.organization = split_value(&o.value, ';').remove(0).trim().to_owned();
    }
    if let Some(t) = first("TITLE") {
        input.title = unescape(&t.value).trim().to_owned();
    }
    for l in lines.iter().filter(|l| l.name == "EMAIL") {
        let value = unescape(&l.value);
        let address = value.trim().trim_start_matches("mailto:").to_owned();
        input.emails.push(EntryInput {
            key: None,
            label: label_for(&l.types()).to_owned(),
            value: address,
        });
    }
    for l in lines.iter().filter(|l| l.name == "TEL") {
        let value = unescape(&l.value);
        input.phones.push(EntryInput {
            key: None,
            label: label_for(&l.types()).to_owned(),
            value: value.trim().trim_start_matches("tel:").to_owned(),
        });
    }
    for l in lines.iter().filter(|l| l.name == "ADR") {
        let p = split_value(&l.value, ';');
        let get = |i: usize| p.get(i).map_or("", |s| s.trim());
        // pobox;extended;street;locality;region;code;country
        let street = [get(0), get(1), get(2)]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let region = [get(4), get(5)]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let full = [street.as_str(), get(3), region.as_str(), get(6)]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(", ");
        input.addresses.push(EntryInput {
            key: None,
            label: label_for(&l.types()).to_owned(),
            value: full,
        });
    }
    if let Some(b) = first("BDAY") {
        input.birthday = parse_birthday(b.value.trim());
    }
    if let Some(n) = first("NOTE") {
        input.notes = unescape(&n.value).trim().to_owned();
    }
    let Ok(mut body) = contact::apply_input(&Map::new(), &input) else {
        // No name, organisation or address: nothing to show for it.
        return CardResult::Unreadable;
    };
    let uid = first("UID")
        .map(|l| unescape(&l.value).trim().to_owned())
        .filter(|u| !u.is_empty())
        .unwrap_or_else(|| derived_uid("vcf", &Value::Object(body.clone()).to_string()));
    body.insert("uid".into(), Value::String(uid));
    CardResult::Card(body)
}

/// `YYYY-MM-DD`, `YYYYMMDD` and `--MM-DD` / `--MMDD` (no year).
fn parse_birthday(value: &str) -> Option<Birthday> {
    let digits: String = value
        .split(['T', ' '])
        .next()?
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    let no_year = value.starts_with("--");
    let (year, month, day) = match (digits.len(), no_year) {
        (8, false) => (
            Some(digits[0..4].parse::<u16>().ok()?),
            digits[4..6].parse::<u8>().ok()?,
            digits[6..8].parse::<u8>().ok()?,
        ),
        (4, true) => (
            None,
            digits[0..2].parse::<u8>().ok()?,
            digits[2..4].parse::<u8>().ok()?,
        ),
        _ => return None,
    };
    valid_date(year, month, day)
}

fn valid_date(year: Option<u16>, month: u8, day: u8) -> Option<Birthday> {
    // 1 and 0 are what Outlook writes for "no birthday" (year 4501, or
    // 0/0/00); reject them with any impossible date.
    let longest = match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 => 29,
        _ => return None,
    };
    if day == 0 || day > longest || year.is_some_and(|y| y == 0 || y >= 4501) {
        return None;
    }
    Some(Birthday { day, month, year })
}

// ---- Outlook CSV -------------------------------------------------------------

/// A table read from a CSV file.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CsvTable {
    pub header: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

/// Reads CSV (RFC 4180: quoted fields, doubled quotes, line breaks inside
/// quotes). The delimiter is the one of `,`, `;` and tab that occurs most
/// often in the header line, as Outlook uses the system's list separator.
/// Empty rows are dropped. The first row is the header.
#[must_use]
pub fn read_csv(text: &str) -> CsvTable {
    let text = text.trim_start_matches('\u{feff}');
    let first_line = text.lines().next().unwrap_or("");
    let delimiter = [',', ';', '\t']
        .into_iter()
        .max_by_key(|d| first_line.matches(*d).count())
        .filter(|d| first_line.contains(*d))
        .unwrap_or(',');
    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut row: Vec<String> = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if quoted {
            if c == '"' {
                if chars.peek() == Some(&'"') {
                    field.push('"');
                    chars.next();
                } else {
                    quoted = false;
                }
            } else {
                field.push(c);
            }
        } else if c == '"' && field.is_empty() {
            quoted = true;
        } else if c == delimiter {
            row.push(std::mem::take(&mut field));
        } else if c == '\n' || c == '\r' {
            if c == '\r' && chars.peek() == Some(&'\n') {
                chars.next();
            }
            row.push(std::mem::take(&mut field));
            rows.push(std::mem::take(&mut row));
        } else {
            field.push(c);
        }
    }
    if !field.is_empty() || !row.is_empty() {
        row.push(field);
        rows.push(row);
    }
    rows.retain(|r| r.iter().any(|f| !f.trim().is_empty()));
    let mut rows = rows.into_iter();
    CsvTable {
        header: rows
            .next()
            .unwrap_or_default()
            .into_iter()
            .map(|h| h.trim().to_owned())
            .collect(),
        rows: rows.collect(),
    }
}

/// The contact fields a CSV column can fill.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContactField {
    Given,
    Middle,
    Surname,
    JobTitle,
    Company,
    Email1,
    Email2,
    Email3,
    MobilePhone,
    BusinessPhone,
    BusinessPhone2,
    HomePhone,
    HomePhone2,
    OtherPhone,
    BusinessStreet,
    BusinessCity,
    BusinessState,
    BusinessPostalCode,
    BusinessCountry,
    HomeStreet,
    HomeCity,
    HomeState,
    HomePostalCode,
    HomeCountry,
    OtherStreet,
    OtherCity,
    OtherState,
    OtherPostalCode,
    OtherCountry,
    Birthday,
    Notes,
}

impl ContactField {
    pub const ALL: [Self; 31] = [
        Self::Given,
        Self::Middle,
        Self::Surname,
        Self::JobTitle,
        Self::Company,
        Self::Email1,
        Self::Email2,
        Self::Email3,
        Self::MobilePhone,
        Self::BusinessPhone,
        Self::BusinessPhone2,
        Self::HomePhone,
        Self::HomePhone2,
        Self::OtherPhone,
        Self::BusinessStreet,
        Self::BusinessCity,
        Self::BusinessState,
        Self::BusinessPostalCode,
        Self::BusinessCountry,
        Self::HomeStreet,
        Self::HomeCity,
        Self::HomeState,
        Self::HomePostalCode,
        Self::HomeCountry,
        Self::OtherStreet,
        Self::OtherCity,
        Self::OtherState,
        Self::OtherPostalCode,
        Self::OtherCountry,
        Self::Birthday,
        Self::Notes,
    ];

    /// The stable id the UI and the bridge use.
    #[must_use]
    pub fn id(self) -> &'static str {
        match self {
            Self::Given => "given",
            Self::Middle => "middle",
            Self::Surname => "surname",
            Self::JobTitle => "jobTitle",
            Self::Company => "company",
            Self::Email1 => "email1",
            Self::Email2 => "email2",
            Self::Email3 => "email3",
            Self::MobilePhone => "mobilePhone",
            Self::BusinessPhone => "businessPhone",
            Self::BusinessPhone2 => "businessPhone2",
            Self::HomePhone => "homePhone",
            Self::HomePhone2 => "homePhone2",
            Self::OtherPhone => "otherPhone",
            Self::BusinessStreet => "businessStreet",
            Self::BusinessCity => "businessCity",
            Self::BusinessState => "businessState",
            Self::BusinessPostalCode => "businessPostalCode",
            Self::BusinessCountry => "businessCountry",
            Self::HomeStreet => "homeStreet",
            Self::HomeCity => "homeCity",
            Self::HomeState => "homeState",
            Self::HomePostalCode => "homePostalCode",
            Self::HomeCountry => "homeCountry",
            Self::OtherStreet => "otherStreet",
            Self::OtherCity => "otherCity",
            Self::OtherState => "otherState",
            Self::OtherPostalCode => "otherPostalCode",
            Self::OtherCountry => "otherCountry",
            Self::Birthday => "birthday",
            Self::Notes => "notes",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.id() == id)
    }

    /// Column titles of Outlook's CSV export (English) and a few common
    /// variants, compared in lower case.
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::Given => &["first name", "given name", "firstname"],
            Self::Middle => &["middle name"],
            Self::Surname => &["last name", "surname", "family name", "lastname"],
            Self::JobTitle => &["job title"],
            Self::Company => &["company", "organization", "organisation"],
            Self::Email1 => &["e-mail address", "email address", "email", "e-mail"],
            Self::Email2 => &["e-mail 2 address", "email 2 address"],
            Self::Email3 => &["e-mail 3 address", "email 3 address"],
            Self::MobilePhone => &["mobile phone", "mobile", "cell phone"],
            Self::BusinessPhone => &["business phone", "work phone"],
            Self::BusinessPhone2 => &["business phone 2"],
            Self::HomePhone => &["home phone"],
            Self::HomePhone2 => &["home phone 2"],
            Self::OtherPhone => &["other phone", "primary phone"],
            Self::BusinessStreet => &["business street"],
            Self::BusinessCity => &["business city"],
            Self::BusinessState => &["business state"],
            Self::BusinessPostalCode => &["business postal code"],
            Self::BusinessCountry => &["business country/region", "business country"],
            Self::HomeStreet => &["home street"],
            Self::HomeCity => &["home city"],
            Self::HomeState => &["home state"],
            Self::HomePostalCode => &["home postal code"],
            Self::HomeCountry => &["home country/region", "home country"],
            Self::OtherStreet => &["other street"],
            Self::OtherCity => &["other city"],
            Self::OtherState => &["other state"],
            Self::OtherPostalCode => &["other postal code"],
            Self::OtherCountry => &["other country/region", "other country"],
            Self::Birthday => &["birthday"],
            Self::Notes => &["notes"],
        }
    }
}

/// Which column fills which field; `None` leaves the field empty.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CsvMapping(pub BTreeMap<ContactField, usize>);

/// The mapping a header suggests: each field takes the first column whose
/// title matches one of its names. A column fills one field only.
#[must_use]
pub fn suggest_mapping(header: &[String]) -> CsvMapping {
    let titles: Vec<String> = header
        .iter()
        .map(|h| {
            h.trim()
                .to_lowercase()
                .split_whitespace()
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect();
    let mut taken = vec![false; titles.len()];
    let mut map = BTreeMap::new();
    for field in ContactField::ALL {
        let found = titles
            .iter()
            .enumerate()
            .find(|(i, t)| !taken[*i] && field.names().contains(&t.as_str()));
        if let Some((i, _)) = found {
            taken[i] = true;
            map.insert(field, i);
        }
    }
    CsvMapping(map)
}

/// Dates in a CSV: `YYYY-MM-DD` or `YYYY/MM/DD`, and `a/b/YYYY` or
/// `a.b.YYYY` when one of the parts is above 12 (so day and month cannot be
/// confused); an ambiguous date is not imported. Outlook writes `0/0/00`
/// for no date.
fn csv_birthday(value: &str) -> Option<Birthday> {
    let parts: Vec<&str> = value.trim().split(['-', '/', '.']).map(str::trim).collect();
    let [a, b, c] = parts.as_slice() else {
        return None;
    };
    let (a, b, c) = (
        a.parse::<u16>().ok()?,
        b.parse::<u16>().ok()?,
        c.parse::<u16>().ok()?,
    );
    let (year, month, day) = if a > 31 {
        (a, b, c)
    } else if a > 12 {
        (c, b, a)
    } else if b > 12 {
        (c, a, b)
    } else {
        return None;
    };
    valid_date(
        Some(year),
        u8::try_from(month).ok()?,
        u8::try_from(day).ok()?,
    )
}

/// A contact from one CSV row; `None` when the row has no name,
/// organisation or email address.
#[must_use]
pub fn contact_from_row(row: &[String], mapping: &CsvMapping) -> Option<Map<String, Value>> {
    let get = |f: ContactField| {
        mapping
            .0
            .get(&f)
            .and_then(|i| row.get(*i))
            .map_or("", |s| s.trim())
    };
    let mut input = ContactInput {
        given: [get(ContactField::Given), get(ContactField::Middle)]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" "),
        surname: get(ContactField::Surname).to_owned(),
        title: get(ContactField::JobTitle).to_owned(),
        organization: get(ContactField::Company).to_owned(),
        notes: get(ContactField::Notes).to_owned(),
        ..ContactInput::default()
    };
    for f in [
        ContactField::Email1,
        ContactField::Email2,
        ContactField::Email3,
    ] {
        if !get(f).is_empty() {
            input.emails.push(EntryInput {
                key: None,
                label: "other".into(),
                value: get(f).to_owned(),
            });
        }
    }
    for (f, label) in [
        (ContactField::MobilePhone, "mobile"),
        (ContactField::BusinessPhone, "work"),
        (ContactField::BusinessPhone2, "work"),
        (ContactField::HomePhone, "home"),
        (ContactField::HomePhone2, "home"),
        (ContactField::OtherPhone, "other"),
    ] {
        if !get(f).is_empty() {
            input.phones.push(EntryInput {
                key: None,
                label: label.into(),
                value: get(f).to_owned(),
            });
        }
    }
    for (label, fields) in [
        (
            "work",
            [
                ContactField::BusinessStreet,
                ContactField::BusinessCity,
                ContactField::BusinessState,
                ContactField::BusinessPostalCode,
                ContactField::BusinessCountry,
            ],
        ),
        (
            "home",
            [
                ContactField::HomeStreet,
                ContactField::HomeCity,
                ContactField::HomeState,
                ContactField::HomePostalCode,
                ContactField::HomeCountry,
            ],
        ),
        (
            "other",
            [
                ContactField::OtherStreet,
                ContactField::OtherCity,
                ContactField::OtherState,
                ContactField::OtherPostalCode,
                ContactField::OtherCountry,
            ],
        ),
    ] {
        let [street, city, state, code, country] = fields.map(get);
        let region = [state, code]
            .iter()
            .filter(|s| !s.is_empty())
            .copied()
            .collect::<Vec<_>>()
            .join(" ");
        let full = [street, city, region.as_str(), country]
            .iter()
            .filter(|s| !s.is_empty())
            .map(|s| s.replace(['\r', '\n'], ", "))
            .collect::<Vec<_>>()
            .join(", ");
        if !full.is_empty() {
            input.addresses.push(EntryInput {
                key: None,
                label: label.into(),
                value: full,
            });
        }
    }
    input.birthday = csv_birthday(get(ContactField::Birthday));
    let mut body = contact::apply_input(&Map::new(), &input).ok()?;
    let uid = derived_uid("csv", &Value::Object(body.clone()).to_string());
    body.insert("uid".into(), Value::String(uid));
    Some(body)
}

/// Reads the rows of a table as contacts. Rows without a name,
/// organisation or email address are counted as unreadable.
#[must_use]
pub fn read_csv_contacts(table: &CsvTable, mapping: &CsvMapping) -> Read {
    let mut read = Read::default();
    for row in &table.rows {
        match contact_from_row(row, mapping) {
            Some(body) => read.objects.push(body),
            None => read.unreadable += 1,
        }
    }
    read
}

// ---- applying ----------------------------------------------------------------

/// What [`add_objects`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Added {
    /// Stored and queued for the server.
    pub created: u32,
    /// Already in the collection with the same `uid`; left alone.
    pub existing: u32,
    /// Refused as unusable.
    pub failed: u32,
}

/// Stores objects in a collection and queues their creation, keeping each
/// `uid`. An object whose `uid` is already in the collection is left as it
/// is, so reading a file twice, or resuming an interrupted import, adds
/// nothing twice.
///
/// # Errors
///
/// Fails when the collection is unknown or read-only, or the store fails.
pub fn add_objects<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    kind: PimKind,
    collection: CollectionId,
    objects: Vec<Map<String, Value>>,
) -> Result<Added, PimError> {
    let mut added = Added::default();
    for body in objects {
        match add_object(store, clock, account, kind, collection, body)? {
            Outcome::Created => added.created += 1,
            Outcome::Existing => added.existing += 1,
            Outcome::Failed => added.failed += 1,
        }
    }
    Ok(added)
}

/// How one object was handled.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    Created,
    Existing,
    Failed,
}

/// One object of [`add_objects`].
///
/// # Errors
///
/// As [`add_objects`].
pub fn add_object<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    kind: PimKind,
    collection: CollectionId,
    body: Map<String, Value>,
) -> Result<Outcome, PimError> {
    let Some(uid) = text(&body, "uid")
        .filter(|u| !u.is_empty())
        .map(str::to_owned)
    else {
        return Ok(Outcome::Failed);
    };
    let present = store.objects_by_uid(account, kind, std::slice::from_ref(&uid))?;
    if present
        .iter()
        .any(|o| !o.deleted && o.collections.contains(&collection))
    {
        return Ok(Outcome::Existing);
    }
    match ops::add_received_object(store, clock, account, kind, &[collection], body) {
        Ok(_) => Ok(Outcome::Created),
        Err(PimError::Invalid(_)) => Ok(Outcome::Failed),
        Err(e) => Err(e),
    }
}

/// Why a collection could not be made.
#[derive(Debug)]
pub enum CollectionError {
    Backend(MailError),
    Store(crate::shell::persistence::StoreError),
    /// The server accepted it but the list does not show it.
    Missing,
}

impl From<MailError> for CollectionError {
    fn from(e: MailError) -> Self {
        Self::Backend(e)
    }
}

impl From<crate::shell::persistence::StoreError> for CollectionError {
    fn from(e: crate::shell::persistence::StoreError) -> Self {
        Self::Store(e)
    }
}

/// The writable calendar or address book of this name, created on the
/// server when there is none, and stored locally. This is not an entry of
/// the operation queue: like the mailbox of a mail import (D30) it is made
/// once, before the first object, because the objects need its id; an
/// existing collection of the same name (case ignored) is reused, so a
/// repeated call after a lost response makes no second one.
///
/// # Errors
///
/// Fails when the server or the store does.
pub async fn ensure_collection<B: PimBackend, S: PimStore>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    kind: PimKind,
    name: &str,
) -> Result<CollectionId, CollectionError> {
    let mut listed = backend.list_collections(kind).await?;
    let found = listed
        .iter()
        .find(|c| c.may_write && c.name.eq_ignore_ascii_case(name))
        .map(|c| c.id.clone());
    let remote = match found {
        Some(id) => id,
        None => {
            let id = backend.create_collection(kind, name).await?;
            listed = backend.list_collections(kind).await?;
            id
        }
    };
    store.replace_collections(account, kind, &listed)?;
    store
        .collections(account, kind)?
        .into_iter()
        .find(|c| c.remote_id == remote)
        .map(|c| c.id)
        .ok_or(CollectionError::Missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_is_decoded_by_bom_then_utf8_then_windows_1252() {
        assert_eq!(decode_text("\u{feff}é".as_bytes(), None), "é");
        assert_eq!(decode_text("Việt".as_bytes(), None), "Việt");
        assert_eq!(decode_text(b"caf\xe9", None), "café");
        // Windows-1258: 0xEA is "ê".
        assert_eq!(decode_text(b"Vi\xeat", Some("windows-1258")), "Viêt");
        assert_eq!(decode_text(b"caf\xe9", Some("no-such-encoding")), "café");
    }

    #[test]
    fn derived_uids_depend_on_content_only() {
        assert_eq!(derived_uid("csv", "a"), derived_uid("csv", "a"));
        assert_ne!(derived_uid("csv", "a"), derived_uid("csv", "b"));
        assert!(derived_uid("vcf", "a").starts_with("vcf-"));
    }

    const VCF: &str = concat!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:card-1@example.test\r\n",
        "N:Doe;Jane;Q;;\r\nFN:Jane Q Doe\r\nORG:Example Ltd;Sales\r\nTITLE:Manager\r\n",
        "EMAIL;TYPE=INTERNET,WORK:jane@example.test\r\n",
        "TEL;TYPE=CELL:+84 90 000 0000\r\n",
        "TEL;TYPE=WORK,VOICE:+84 28 0000 0000\r\n",
        "ADR;TYPE=HOME:;;1 Example Street;Ho Chi Minh City;;70000;Vietnam\r\n",
        "BDAY:1990-02-03\r\n",
        "NOTE:Line one\\nLine two\\, with a comma\r\n",
        "END:VCARD\r\n",
        // vCard 2.1 with a quoted-printable value and a folded line.
        "BEGIN:VCARD\r\nVERSION:2.1\r\n",
        "N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:Nguy=C3=AAn;An=\r\n",
        ";;;\r\n",
        "TEL;WORK;VOICE:12345\r\n",
        "NOTE:folded\r\n  text\r\n",
        "END:VCARD\r\n",
        "BEGIN:VCARD\r\nVERSION:3.0\r\nKIND:group\r\nFN:Team\r\nEND:VCARD\r\n",
        "BEGIN:VCARD\r\nVERSION:3.0\r\nTEL:1\r\nEND:VCARD\r\n",
    );

    #[test]
    fn vcards_become_contacts() {
        let read = read_vcf(VCF.as_bytes());
        assert_eq!(read.objects.len(), 2);
        assert_eq!(read.skipped.get("group"), Some(&1));
        assert_eq!(read.unreadable, 1);
        let v = contact::view(&read.objects[0]);
        assert_eq!(v.uid.as_deref(), Some("card-1@example.test"));
        assert_eq!(v.given_name.as_deref(), Some("Jane Q"));
        assert_eq!(v.surname.as_deref(), Some("Doe"));
        assert_eq!(v.organizations, ["Example Ltd"]);
        assert_eq!(v.titles, ["Manager"]);
        assert_eq!(v.emails[0].address, "jane@example.test");
        assert_eq!(v.emails[0].contexts, ["work"]);
        assert_eq!(v.phones.len(), 2);
        assert!(v.phones.iter().any(|p| p.features == ["mobile"]));
        assert_eq!(
            v.addresses[0].text,
            "1 Example Street, Ho Chi Minh City, 70000, Vietnam"
        );
        assert_eq!(
            v.birthday,
            Some(Birthday {
                day: 3,
                month: 2,
                year: Some(1990)
            })
        );
        assert_eq!(v.notes, ["Line one\nLine two, with a comma"]);
        let second = contact::view(&read.objects[1]);
        assert_eq!(second.surname.as_deref(), Some("Nguyên"));
        assert_eq!(second.given_name.as_deref(), Some("An"));
        assert!(second.uid.is_some_and(|u| u.starts_with("vcf-")));
    }

    #[test]
    fn birthdays_reject_what_outlook_writes_for_none() {
        assert_eq!(
            parse_birthday("--0203").map(|b| (b.month, b.day)),
            Some((2, 3))
        );
        assert_eq!(parse_birthday("4501-08-31"), None);
        assert_eq!(parse_birthday("0000-00-00"), None);
        assert_eq!(csv_birthday("0/0/00"), None);
        assert_eq!(
            csv_birthday("25/12/1990").map(|b| (b.year, b.month, b.day)),
            Some((Some(1990), 12, 25))
        );
        assert_eq!(
            csv_birthday("12/25/1990").map(|b| (b.year, b.month, b.day)),
            Some((Some(1990), 12, 25))
        );
        // Day and month cannot be told apart.
        assert_eq!(csv_birthday("3/4/1990"), None);
        assert!(csv_birthday("1990-04-03").is_some());
    }

    #[test]
    fn csv_handles_quotes_line_breaks_and_delimiters() {
        let t = read_csv(
            "\u{feff}First Name;Last Name;Notes\r\nJane;\"Doe\";\"a;b\r\nc \"\"q\"\"\"\r\n\r\nAn;Nguyen;\r\n",
        );
        assert_eq!(t.header, ["First Name", "Last Name", "Notes"]);
        assert_eq!(t.rows.len(), 2);
        assert_eq!(t.rows[0], ["Jane", "Doe", "a;b\r\nc \"q\""]);
        assert_eq!(t.rows[1], ["An", "Nguyen", ""]);
        let t = read_csv("a,b\n1,2");
        assert_eq!(t.rows, [["1", "2"]]);
        assert_eq!(read_csv("").rows.len(), 0);
    }

    const HEADER: &str = "First Name,Middle Name,Last Name,Company,Job Title,E-mail Address,E-mail 2 Address,Mobile Phone,Business Phone,Home Street,Home City,Home Postal Code,Home Country/Region,Birthday,Notes,Unmapped";

    #[test]
    fn outlook_headers_map_and_rows_become_contacts() {
        let csv = format!(
            "{HEADER}\nJane,Q,Doe,Example Ltd,Manager,jane@example.test,j2@example.test,0900,0280,1 Example Street,HCMC,70000,Vietnam,1990-02-03,\"Hello\",x\n,,,,,,,,,,,,,,,only-unmapped\n"
        );
        let table = read_csv(&csv);
        let mapping = suggest_mapping(&table.header);
        assert_eq!(mapping.0.get(&ContactField::Given), Some(&0));
        assert_eq!(mapping.0.get(&ContactField::Email2), Some(&6));
        assert_eq!(mapping.0.get(&ContactField::HomeCountry), Some(&12));
        assert!(!mapping.0.values().any(|i| *i == 15));
        let read = read_csv_contacts(&table, &mapping);
        assert_eq!(read.objects.len(), 1);
        assert_eq!(read.unreadable, 1);
        let v = contact::view(&read.objects[0]);
        assert_eq!(v.given_name.as_deref(), Some("Jane Q"));
        assert_eq!(v.emails.len(), 2);
        assert_eq!(v.phones.len(), 2);
        assert_eq!(
            v.addresses[0].text,
            "1 Example Street, HCMC, 70000, Vietnam"
        );
        assert_eq!(v.notes, ["Hello"]);
        // The same row gives the same uid; another mapping changes the card.
        let again = read_csv_contacts(&table, &mapping);
        assert_eq!(again.objects[0].get("uid"), read.objects[0].get("uid"));
        let mut none = mapping.clone();
        none.0.remove(&ContactField::Notes);
        let other = read_csv_contacts(&table, &none);
        assert_ne!(other.objects[0].get("uid"), read.objects[0].get("uid"));
    }

    #[test]
    fn a_column_fills_one_field_only() {
        let header: Vec<String> = ["Email", "E-mail Address"].map(String::from).to_vec();
        let m = suggest_mapping(&header);
        assert_eq!(m.0.get(&ContactField::Email1), Some(&0));
        assert_eq!(m.0.len(), 1);
    }

    const ICS: &str = concat!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\n",
        "BEGIN:VEVENT\r\nUID:one@example.test\r\nDTSTAMP:20271101T000000Z\r\n",
        "DTSTART:20271126T140000Z\r\nDTEND:20271126T150000Z\r\nSUMMARY:Design review\r\nEND:VEVENT\r\n",
        "BEGIN:VEVENT\r\nDTSTAMP:20271101T000000Z\r\nDTSTART;VALUE=DATE:20271201\r\nSUMMARY:No uid\r\nEND:VEVENT\r\n",
        "BEGIN:VEVENT\r\nUID:nostart@example.test\r\nDTSTAMP:20271101T000000Z\r\nSUMMARY:No start\r\nEND:VEVENT\r\n",
        "BEGIN:VTODO\r\nUID:todo@example.test\r\nDTSTAMP:20271101T000000Z\r\nSUMMARY:Task\r\nEND:VTODO\r\n",
        "END:VCALENDAR\r\n",
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\n",
        "BEGIN:VEVENT\r\nUID:two@example.test\r\nDTSTAMP:20271101T000000Z\r\n",
        "DTSTART:20271127T090000Z\r\nDURATION:PT30M\r\nSUMMARY:Second calendar\r\nEND:VEVENT\r\n",
        "END:VCALENDAR\r\n",
    );

    #[test]
    fn ics_files_with_several_calendars_are_read() {
        let read = read_ics(ICS.as_bytes());
        let uids: Vec<_> = read.objects.iter().filter_map(|o| text(o, "uid")).collect();
        assert_eq!(read.objects.len(), 3, "{read:?}");
        assert!(uids.contains(&"one@example.test"));
        assert!(uids.contains(&"two@example.test"));
        assert!(uids.iter().any(|u| u.starts_with("ics-")));
        assert_eq!(read.skipped.values().sum::<u32>(), 1);
        assert_eq!(read.unreadable, 1);
        assert!(read.objects.iter().all(|o| o.get("id").is_none()));
        assert_eq!(read_ics(ICS.as_bytes()).objects, read.objects);
    }

    #[test]
    fn a_file_that_is_not_ics_gives_nothing() {
        let read = read_ics(b"this is not a calendar\r\n");
        assert!(read.objects.is_empty());
    }
}
