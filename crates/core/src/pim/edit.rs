//! Editing events from the calendar UI: the editor's fields read from and
//! written into a JSCalendar body, changes to one occurrence of a series,
//! splitting a series ("this and following"), moving, and the user's own
//! participation status.
//!
//! These are pure functions on the body; the commands store the result with
//! [`super::ops::edit_object`] or [`super::ops::create_object`], so every
//! change still goes through the operation queue (invariant 2). Date-times
//! are local (`YYYY-MM-DDTHH:MM:SS`) on the event's own clock; arithmetic on
//! them is civil, as JSCalendar defines `duration` for a zoned start (RFC 8984
//! section 5.1.2), and never reads the system clock or zone (invariant 3).

use serde_json::{Map, Value, json};

use super::event::{self, ParticipationStatus};
use super::text;

/// How an event repeats, in the forms the editor offers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repeat {
    /// `daily`, `weekly`, `monthly` or `yearly`.
    pub frequency: String,
    pub interval: u32,
    /// JSCalendar day codes (`mo` … `su`) for weekly rules; empty for none.
    pub by_day: Vec<String>,
    /// Last day, `YYYY-MM-DD`, inclusive.
    pub until: Option<String>,
    pub count: Option<u32>,
}

/// What the editor shows and saves.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventFields {
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    /// Local start, `YYYY-MM-DDTHH:MM:SS`. For an all-day event, midnight of
    /// the first day.
    pub start: String,
    /// Local end on the same clock. For an all-day event, midnight after the
    /// last day.
    pub end: String,
    /// IANA zone; `None` for a floating or all-day event.
    pub time_zone: Option<String>,
    pub all_day: bool,
    /// `None`: does not repeat.
    pub repeat: Option<Repeat>,
    /// The repeat rule has parts the editor cannot show; it is kept unless
    /// the user picks another.
    pub repeat_custom: bool,
    /// Minutes before the start of the first reminder; `None` for none.
    pub reminder_minutes: Option<i64>,
    /// Category names from JSCalendar `keywords` (RFC 8984 section 4.2.9),
    /// as written, sorted (card p4-23).
    pub categories: Vec<String>,
    /// How the event shows in free/busy (card p4-21).
    pub show_as: super::event::ShowAs,
    /// `privacy` is `private` or `secret` (card p4-21).
    pub private: bool,
}

/// Which repeat or reminder to save: keep what the body has, or replace it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Choice<T> {
    Keep,
    Set(T),
}

/// The editor's changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventChanges {
    pub title: String,
    pub description: Option<String>,
    pub location: Option<String>,
    pub start: String,
    pub end: String,
    pub time_zone: Option<String>,
    pub all_day: bool,
    pub repeat: Choice<Option<Repeat>>,
    pub reminder_minutes: Choice<Option<i64>>,
    /// Category names to write into `keywords`; `None` keeps what the body
    /// has (card p4-23).
    pub categories: Option<Vec<String>>,
    /// Show as; `None` keeps what the body has (card p4-21).
    pub show_as: Option<super::event::ShowAs>,
    /// Private; `None` keeps what the body has (card p4-21).
    pub private: Option<bool>,
}

/// Why a change could not be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EditError(pub &'static str);

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.0)
    }
}

impl std::error::Error for EditError {}

// ---- civil date-times ---------------------------------------------------------

/// Days since 1970-01-01 of a proleptic Gregorian date (H. Hinnant's
/// `days_from_civil`).
pub(crate) fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

pub(crate) fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Reads `YYYY-MM-DDTHH:MM:SS` (seconds optional, or a bare date) as
/// seconds on a clock without a zone.
#[must_use]
pub fn civil_seconds(s: &str) -> Option<i64> {
    let s = s.trim_end_matches('Z');
    let (date, time) = s.split_once('T').unwrap_or((s, "00:00:00"));
    let mut d = date.split('-');
    let y: i64 = d.next()?.parse().ok()?;
    let mo: i64 = d.next()?.parse().ok()?;
    let da: i64 = d.next()?.parse().ok()?;
    if !(1..=12).contains(&mo) || !(1..=31).contains(&da) {
        return None;
    }
    let mut t = time.split(':');
    let h: i64 = t.next()?.parse().ok()?;
    let mi: i64 = t.next().unwrap_or("0").parse().ok()?;
    let se: i64 = t
        .next()
        .unwrap_or("0")
        .get(..2)
        .unwrap_or("0")
        .parse()
        .ok()?;
    if h > 23 || mi > 59 || se > 60 {
        return None;
    }
    Some(days_from_civil(y, mo, da) * 86_400 + h * 3600 + mi * 60 + se)
}

/// `YYYY-MM-DDTHH:MM:SS` of seconds on a clock without a zone.
#[must_use]
pub fn civil_text(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let rest = seconds.rem_euclid(86_400);
    let (y, m, d) = civil_from_days(days);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Day of the week of a civil date-time, as a JSCalendar day code.
#[must_use]
pub fn weekday(seconds: i64) -> &'static str {
    // 1970-01-01 was a Thursday.
    const DAYS: [&str; 7] = ["th", "fr", "sa", "su", "mo", "tu", "we"];
    DAYS[usize::try_from(seconds.div_euclid(86_400).rem_euclid(7)).unwrap_or(0)]
}

/// Seconds of an ISO 8601 duration (`P1W`, `P2DT3H`, `-PT15M`). Years and
/// months are not durations JSCalendar allows and are refused.
#[must_use]
pub fn duration_seconds(s: &str) -> Option<i64> {
    let (sign, rest) = match s.strip_prefix('-') {
        Some(r) => (-1, r),
        None => (1, s.strip_prefix('+').unwrap_or(s)),
    };
    let rest = rest.strip_prefix('P')?;
    let (date, time) = rest.split_once('T').unwrap_or((rest, ""));
    let mut total = 0_i64;
    let mut take = |part: &str, units: &[(char, i64)]| -> Option<()> {
        let mut number = String::new();
        for c in part.chars() {
            if c.is_ascii_digit() {
                number.push(c);
            } else {
                let unit = units.iter().find(|(u, _)| *u == c)?.1;
                total += number.parse::<i64>().ok()? * unit;
                number.clear();
            }
        }
        number.is_empty().then_some(())
    };
    take(date, &[('W', 604_800), ('D', 86_400)])?;
    take(time, &[('H', 3600), ('M', 60), ('S', 1)])?;
    Some(sign * total)
}

/// An ISO 8601 duration for a number of seconds; whole days as `P<n>D`.
#[must_use]
pub fn duration_text(seconds: i64) -> String {
    let seconds = seconds.max(0);
    if seconds == 0 {
        return "PT0S".into();
    }
    let (d, rest) = (seconds / 86_400, seconds % 86_400);
    let mut s = String::from("P");
    if d > 0 {
        s.push_str(&format!("{d}D"));
    }
    if rest > 0 {
        s.push('T');
        let (h, m, sec) = (rest / 3600, rest % 3600 / 60, rest % 60);
        if h > 0 {
            s.push_str(&format!("{h}H"));
        }
        if m > 0 {
            s.push_str(&format!("{m}M"));
        }
        if sec > 0 {
            s.push_str(&format!("{sec}S"));
        }
    }
    s
}

// ---- reading ----------------------------------------------------------------

fn repeat_of(rule: &Value) -> (Option<Repeat>, bool) {
    let Some(r) = rule.as_object() else {
        return (None, false);
    };
    let frequency = text(r, "frequency").unwrap_or_default().to_owned();
    let known = [
        "@type",
        "frequency",
        "interval",
        "byDay",
        "until",
        "count",
        "rscale",
        "skip",
        "firstDayOfWeek",
    ];
    let mut custom = r.keys().any(|k| !known.contains(&k.as_str()))
        || !matches!(
            frequency.as_str(),
            "daily" | "weekly" | "monthly" | "yearly"
        );
    let mut by_day = Vec::new();
    if let Some(days) = r.get("byDay").and_then(Value::as_array) {
        for d in days {
            match (d.get("day").and_then(Value::as_str), d.get("nthOfPeriod")) {
                (Some(day), None) => by_day.push(day.to_owned()),
                _ => custom = true,
            }
        }
        if frequency != "weekly" {
            custom = true;
        }
    }
    let repeat = Repeat {
        frequency,
        interval: r
            .get("interval")
            .and_then(Value::as_u64)
            .and_then(|i| u32::try_from(i).ok())
            .unwrap_or(1),
        by_day,
        until: text(r, "until").map(|u| u.get(..10).unwrap_or(u).to_owned()),
        count: r
            .get("count")
            .and_then(Value::as_u64)
            .and_then(|c| u32::try_from(c).ok()),
    };
    (Some(repeat), custom)
}

/// The editor's fields of a body: a series, or one occurrence's body from
/// [`event::occurrence_body`].
#[must_use]
pub fn fields(body: &Map<String, Value>) -> EventFields {
    let v = event::view(body);
    let start = v.start.clone().unwrap_or_default();
    let length = v
        .duration
        .as_deref()
        .and_then(duration_seconds)
        .unwrap_or(if v.all_day { 86_400 } else { 0 });
    let end = civil_seconds(&start).map_or_else(String::new, |s| civil_text(s + length));
    let multiple = body
        .get("recurrenceRules")
        .and_then(Value::as_array)
        .is_some_and(|r| r.len() > 1)
        || body.get("recurrenceDates").is_some_and(|d| !d.is_null());
    let (repeat, custom) = v.recurrence_rule.as_ref().map_or((None, false), repeat_of);
    let reminder_minutes = v
        .alerts
        .iter()
        .find(|a| !a.relative_to_end && a.offset.is_some())
        .and_then(|a| a.offset.as_deref().and_then(duration_seconds))
        .map(|s| -s / 60);
    let mut categories: Vec<String> = body
        .get("keywords")
        .and_then(Value::as_object)
        .map(|k| {
            k.iter()
                .filter(|(_, on)| on.as_bool() == Some(true))
                .map(|(name, _)| name.clone())
                .collect()
        })
        .unwrap_or_default();
    categories.sort();
    let (show_as, private) = (v.show_as(), v.is_private());
    EventFields {
        title: v.title,
        categories,
        show_as,
        private,
        description: v.description,
        location: v.locations.into_iter().next(),
        start,
        end,
        time_zone: v.time_zone,
        all_day: v.all_day,
        repeat_custom: custom || multiple,
        repeat,
        reminder_minutes,
    }
}

// ---- writing ----------------------------------------------------------------

fn rule_json(r: &Repeat, start: &str) -> Value {
    let mut rule = Map::new();
    rule.insert("@type".into(), json!("RecurrenceRule"));
    rule.insert("frequency".into(), json!(r.frequency));
    if r.interval > 1 {
        rule.insert("interval".into(), json!(r.interval));
    }
    if !r.by_day.is_empty() {
        let days: Vec<Value> = r
            .by_day
            .iter()
            .map(|d| json!({"@type": "NDay", "day": d}))
            .collect();
        rule.insert("byDay".into(), Value::Array(days));
    }
    if let Some(until) = &r.until {
        // The last day is inclusive: until the end of it, on the start's clock.
        let time = start.get(10..).unwrap_or("T23:59:59");
        let day = until.get(..10).unwrap_or(until);
        rule.insert("until".into(), json!(format!("{day}{time}")));
    } else if let Some(count) = r.count {
        rule.insert("count".into(), json!(count));
    }
    Value::Object(rule)
}

fn set_or_remove(body: &mut Map<String, Value>, key: &str, value: Option<Value>) {
    match value {
        Some(v) => {
            body.insert(key.into(), v);
        }
        None => {
            body.remove(key);
        }
    }
}

/// Writes the time, title, description and location of `changes` into
/// `body`. Returns the new start, length in seconds and whether it is all
/// day.
fn write_basics(
    body: &mut Map<String, Value>,
    c: &EventChanges,
) -> Result<(String, i64), EditError> {
    let title = c.title.trim();
    body.insert("title".into(), json!(title));
    set_or_remove(
        body,
        "description",
        c.description
            .as_deref()
            .filter(|d| !d.trim().is_empty())
            .map(|d| json!(d)),
    );
    let location = c
        .location
        .as_deref()
        .map(str::trim)
        .filter(|l| !l.is_empty());
    match location {
        Some(name) => {
            // Keep the other locations and the first one's other properties.
            let mut locations = body
                .get("locations")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            let key = locations
                .keys()
                .min()
                .cloned()
                .unwrap_or_else(|| "1".into());
            let mut entry = locations
                .get(&key)
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default();
            entry.insert("@type".into(), json!("Location"));
            entry.insert("name".into(), json!(name));
            locations.insert(key, Value::Object(entry));
            body.insert("locations".into(), Value::Object(locations));
        }
        None => {
            body.remove("locations");
        }
    }
    let start = civil_seconds(&c.start).ok_or(EditError("the start is not a valid date"))?;
    let end = civil_seconds(&c.end).ok_or(EditError("the end is not a valid date"))?;
    let (start, length) = if c.all_day {
        let first = start.div_euclid(86_400) * 86_400;
        let days = (end - first + 86_399).div_euclid(86_400).max(1);
        (first, days * 86_400)
    } else {
        if end < start {
            return Err(EditError("the end is before the start"));
        }
        (start, end - start)
    };
    let start_text = civil_text(start);
    body.insert("start".into(), json!(start_text));
    body.insert("duration".into(), json!(duration_text(length)));
    if c.all_day {
        body.insert("showWithoutTime".into(), json!(true));
        body.remove("timeZone");
    } else {
        body.remove("showWithoutTime");
        set_or_remove(body, "timeZone", c.time_zone.as_ref().map(|z| json!(z)));
    }
    Ok((start_text, length))
}

/// Writes category names as JSCalendar `keywords`, a set of names; none
/// removes the property.
/// Writes Show as and Private (card p4-21, D44): Free and Busy are
/// `freeBusyStatus`; Tentative is `busy` with `status` `tentative`, and
/// leaving Tentative sets `status` back to `confirmed`. A `cancelled`
/// status is never changed. Private writes `privacy` `private` (a `secret`
/// event stays secret); clearing it removes `privacy`.
fn write_show_as_private(body: &mut Map<String, Value>, changes: &EventChanges) {
    use super::event::ShowAs;
    if let Some(show_as) = changes.show_as {
        let fb = if show_as == ShowAs::Free {
            "free"
        } else {
            "busy"
        };
        body.insert("freeBusyStatus".into(), json!(fb));
        let status = text(body, "status").map(str::to_owned);
        match (show_as, status.as_deref()) {
            (_, Some("cancelled")) => {}
            (ShowAs::Tentative, _) => {
                body.insert("status".into(), json!("tentative"));
            }
            (_, Some("tentative")) => {
                body.insert("status".into(), json!("confirmed"));
            }
            _ => {}
        }
    }
    match changes.private {
        Some(true) => {
            let secret = text(body, "privacy") == Some("secret");
            if !secret {
                body.insert("privacy".into(), json!("private"));
            }
        }
        Some(false) => {
            body.remove("privacy");
        }
        None => {}
    }
}

fn write_categories(body: &mut Map<String, Value>, names: &[String]) {
    let set: Map<String, Value> = names
        .iter()
        .map(|n| n.trim())
        .filter(|n| !n.is_empty())
        .map(|n| (n.to_owned(), Value::Bool(true)))
        .collect();
    set_or_remove(
        body,
        "keywords",
        (!set.is_empty()).then_some(Value::Object(set)),
    );
}

fn write_reminder(body: &mut Map<String, Value>, minutes: Option<i64>) {
    match minutes {
        Some(m) => {
            let offset = if m == 0 {
                "PT0S".to_owned()
            } else {
                format!("-{}", duration_text(m.abs() * 60))
            };
            body.insert(
                "alerts".into(),
                json!({"1": {
                    "@type": "Alert",
                    "action": "display",
                    "trigger": {"@type": "OffsetTrigger", "offset": offset, "relativeTo": "start"}
                }}),
            );
        }
        None => {
            body.remove("alerts");
        }
    }
}

/// A new event body from the editor's changes.
///
/// # Errors
///
/// Fails when a date is invalid or the end is before the start.
pub fn new_event(changes: &EventChanges) -> Result<Map<String, Value>, EditError> {
    let mut body = Map::new();
    body.insert("@type".into(), json!("Event"));
    let (start, _) = write_basics(&mut body, changes)?;
    if let Choice::Set(Some(r)) = &changes.repeat {
        body.insert("recurrenceRule".into(), rule_json(r, &start));
    }
    if let Choice::Set(Some(m)) = changes.reminder_minutes {
        write_reminder(&mut body, Some(m));
    }
    if let Some(names) = &changes.categories {
        write_categories(&mut body, names);
    }
    write_show_as_private(&mut body, changes);
    Ok(body)
}

/// The series with the editor's changes. When the start moves, the
/// overrides of single occurrences no longer match their recurrence ids and
/// are dropped, as Outlook does when a series' time changes.
///
/// # Errors
///
/// Fails when a date is invalid or the end is before the start.
pub fn apply_to_series(
    body: &Map<String, Value>,
    changes: &EventChanges,
) -> Result<Map<String, Value>, EditError> {
    let mut out = body.clone();
    let old_start = text(body, "start").map(str::to_owned);
    let (start, _) = write_basics(&mut out, changes)?;
    if old_start.as_deref() != Some(start.as_str()) {
        out.remove("recurrenceOverrides");
    }
    match &changes.repeat {
        Choice::Keep => {}
        Choice::Set(repeat) => {
            for key in ["recurrenceRule", "recurrenceRules", "recurrenceDates"] {
                out.remove(key);
            }
            match repeat {
                Some(r) => {
                    out.insert("recurrenceRule".into(), rule_json(r, &start));
                }
                None => {
                    out.remove("recurrenceOverrides");
                    out.remove("excludedRecurrenceRules");
                }
            }
        }
    }
    if let Choice::Set(m) = changes.reminder_minutes {
        write_reminder(&mut out, m);
    }
    if let Some(names) = &changes.categories {
        write_categories(&mut out, names);
    }
    write_show_as_private(&mut out, changes);
    Ok(out)
}

/// Properties an override written by the editor may set.
const OVERRIDABLE: &[&str] = &[
    "title",
    "description",
    "locations",
    "start",
    "duration",
    "timeZone",
    "showWithoutTime",
    "alerts",
    "keywords",
    "freeBusyStatus",
    "privacy",
    "status",
];

/// The series with one occurrence changed: its override for `recurrence_id`
/// holds every editable property that now differs from the series. The
/// repeat choice is ignored; it belongs to the series.
///
/// # Errors
///
/// Fails when a date is invalid, the end is before the start, or the event
/// does not repeat.
pub fn apply_to_occurrence(
    body: &Map<String, Value>,
    recurrence_id: &str,
    changes: &EventChanges,
) -> Result<Map<String, Value>, EditError> {
    if !event::is_recurring(body) {
        return Err(EditError("the event does not repeat"));
    }
    let mut occurrence = event::occurrence_body(body, recurrence_id);
    write_basics(&mut occurrence, changes)?;
    if let Choice::Set(m) = changes.reminder_minutes {
        write_reminder(&mut occurrence, m);
    }
    if let Some(names) = &changes.categories {
        write_categories(&mut occurrence, names);
    }
    write_show_as_private(&mut occurrence, changes);
    let mut patch = Map::new();
    for key in OVERRIDABLE {
        let series = if *key == "start" {
            Some(Value::String(recurrence_id.to_owned()))
        } else {
            body.get(*key).cloned()
        };
        let now = occurrence.get(*key).cloned();
        if now != series {
            patch.insert((*key).to_owned(), now.unwrap_or(Value::Null));
        }
    }
    // Keep what another client put in the override (for example a
    // participant's status), except the properties written here.
    let mut overrides = body
        .get("recurrenceOverrides")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    let mut entry = overrides
        .get(recurrence_id)
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    entry.retain(|k, _| !OVERRIDABLE.contains(&k.as_str()) && k != "excluded");
    entry.extend(patch);
    overrides.insert(recurrence_id.to_owned(), Value::Object(entry));
    let mut out = body.clone();
    out.insert("recurrenceOverrides".into(), Value::Object(overrides));
    Ok(out)
}

/// The series without the occurrence `recurrence_id`.
#[must_use]
pub fn exclude_occurrence(body: &Map<String, Value>, recurrence_id: &str) -> Map<String, Value> {
    let mut out = body.clone();
    let mut overrides = out
        .get("recurrenceOverrides")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    overrides.insert(recurrence_id.to_owned(), json!({"excluded": true}));
    out.insert("recurrenceOverrides".into(), Value::Object(overrides));
    out
}

/// The series ended before `recurrence_id`: its rule gets an `until` one
/// second earlier, and the overrides from that occurrence on are dropped.
/// Returns `None` when no occurrence would be left, so the whole series is
/// to be deleted instead.
///
/// # Errors
///
/// Fails when the series has more than one rule or explicit dates, which the
/// editor does not split.
pub fn end_before(
    body: &Map<String, Value>,
    recurrence_id: &str,
) -> Result<Option<Map<String, Value>>, EditError> {
    let at = civil_seconds(recurrence_id).ok_or(EditError("invalid occurrence"))?;
    let start = text(body, "start")
        .and_then(civil_seconds)
        .ok_or(EditError("the event has no start"))?;
    if at <= start {
        return Ok(None);
    }
    if body.contains_key("recurrenceRules")
        || body.get("recurrenceDates").is_some_and(|d| !d.is_null())
    {
        return Err(EditError(
            "this series has a repeat pattern nomailer cannot split; change all events instead",
        ));
    }
    let Some(Value::Object(rule)) = body.get("recurrenceRule") else {
        return Err(EditError("the event does not repeat"));
    };
    let mut rule = rule.clone();
    rule.remove("count");
    rule.insert("until".into(), json!(civil_text(at - 1)));
    let mut out = body.clone();
    out.insert("recurrenceRule".into(), Value::Object(rule));
    if let Some(Value::Object(overrides)) = out.get_mut("recurrenceOverrides") {
        overrides.retain(|id, _| civil_seconds(id).is_none_or(|s| s < at));
    }
    Ok(Some(out))
}

/// Occurrences of the series before `recurrence_id`, for carrying a `count`
/// over to the second half of a split.
fn occurrences_before(body: &Map<String, Value>, recurrence_id: &str) -> Option<u32> {
    let mut plain = body.clone();
    plain.remove("recurrenceOverrides");
    let series = event::Series::read(&plain, 2100).ok()?;
    let viewer = event::ViewerZone::utc();
    let before = series
        .instances(-62_000_000_000, 250_000_000_000, &viewer)
        .into_iter()
        .filter(|i| {
            i.recurrence_id
                .as_deref()
                .is_some_and(|id| id < recurrence_id)
        })
        .count();
    u32::try_from(before).ok()
}

/// The two halves of a split series.
pub type Split = (Option<Map<String, Value>>, Map<String, Value>);

/// "This and following": the first half of the series, ended before
/// `recurrence_id` (`None` when nothing is left of it), and a new series
/// from that occurrence with the changes. The new series gets no `uid`; the
/// queue gives it one when it is created. A `count` is reduced by the
/// occurrences that stay in the first half.
///
/// # Errors
///
/// As [`end_before`] and [`apply_to_series`].
pub fn split(
    body: &Map<String, Value>,
    recurrence_id: &str,
    changes: &EventChanges,
) -> Result<Split, EditError> {
    let first = end_before(body, recurrence_id)?;
    let mut second = body.clone();
    for key in ["uid", "id", "recurrenceOverrides", "recurrenceId"] {
        second.remove(key);
    }
    let mut changes = changes.clone();
    if changes.repeat == Choice::Keep {
        let (repeat, custom) = body.get("recurrenceRule").map_or((None, false), repeat_of);
        if !custom {
            let repeat = repeat.map(|mut r| {
                if let (Some(count), Some(before)) =
                    (r.count, occurrences_before(body, recurrence_id))
                {
                    r.count = Some(count.saturating_sub(before).max(1));
                }
                r
            });
            changes.repeat = Choice::Set(repeat);
        }
    }
    let second = apply_to_series(&second, &changes)?;
    Ok((first, second))
}

/// The body moved by `delta` seconds on its own clock; all-day events by
/// whole days. For one occurrence of a series, use [`apply_to_occurrence`].
#[must_use]
pub fn shift(body: &Map<String, Value>, delta: i64) -> Map<String, Value> {
    let mut out = body.clone();
    let all_day = body.get("showWithoutTime").and_then(Value::as_bool) == Some(true);
    let delta = if all_day {
        (delta as f64 / 86_400.0).round() as i64 * 86_400
    } else {
        delta
    };
    if let Some(start) = text(body, "start").and_then(civil_seconds) {
        out.insert("start".into(), json!(civil_text(start + delta)));
        if delta != 0 {
            // The overrides are keyed by the old recurrence ids.
            out.remove("recurrenceOverrides");
        }
    }
    out
}

/// The changes that move an occurrence by `delta` seconds and keep
/// everything else, for [`apply_to_occurrence`].
#[must_use]
pub fn moved(fields: &EventFields, delta: i64) -> EventChanges {
    let delta = if fields.all_day {
        (delta as f64 / 86_400.0).round() as i64 * 86_400
    } else {
        delta
    };
    let at = |s: &str| civil_seconds(s).map_or_else(|| s.to_owned(), |t| civil_text(t + delta));
    EventChanges {
        title: fields.title.clone(),
        description: fields.description.clone(),
        location: fields.location.clone(),
        start: at(&fields.start),
        end: at(&fields.end),
        time_zone: fields.time_zone.clone(),
        all_day: fields.all_day,
        repeat: Choice::Keep,
        reminder_minutes: Choice::Keep,
        categories: None,
        show_as: None,
        private: None,
    }
}

/// The participant of `body` with one of `addresses` (compared without
/// case), as its key.
#[must_use]
pub fn my_participant(body: &Map<String, Value>, addresses: &[String]) -> Option<String> {
    event::view(body)
        .participants
        .into_iter()
        .find(|p| {
            p.email
                .as_deref()
                .is_some_and(|e| addresses.iter().any(|a| a.eq_ignore_ascii_case(e)))
        })
        .map(|p| p.key)
}

/// `body` with the participation status of participant `key` set, and
/// `expectReply` cleared; `None` when there is no such participant.
#[must_use]
pub fn with_participation(
    body: &Map<String, Value>,
    key: &str,
    status: &ParticipationStatus,
) -> Option<Map<String, Value>> {
    let mut out = body.clone();
    let participant = out
        .get_mut("participants")?
        .as_object_mut()?
        .get_mut(key)?
        .as_object_mut()?;
    participant.insert("participationStatus".into(), json!(status.as_str()));
    participant.remove("expectReply");
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    fn weekly() -> Map<String, Value> {
        map(json!({
            "@type": "Event", "uid": "u1", "title": "Weekly sync",
            "start": "2027-03-08T09:30:00", "timeZone": "Europe/Paris", "duration": "PT45M",
            "recurrenceRule": {"@type": "RecurrenceRule", "frequency": "weekly", "count": 6},
            "recurrenceOverrides": {
                "2027-03-15T09:30:00": {"title": "Moved"},
                "2027-03-29T09:30:00": {"excluded": true}
            },
            "x-unknown": {"kept": true}
        }))
    }

    fn changes(start: &str, end: &str) -> EventChanges {
        EventChanges {
            title: "T".into(),
            description: None,
            location: Some("Room 1".into()),
            start: start.into(),
            end: end.into(),
            time_zone: Some("Europe/Paris".into()),
            all_day: false,
            repeat: Choice::Keep,
            reminder_minutes: Choice::Keep,
            categories: None,
            show_as: None,
            private: None,
        }
    }

    #[test]
    fn show_as_and_private_are_written_and_read() {
        use crate::pim::event::ShowAs;
        let mut c = changes("2027-03-08T09:30:00", "2027-03-08T10:15:00");
        let plain = new_event(&c).unwrap();
        assert!(plain.get("freeBusyStatus").is_none() && plain.get("privacy").is_none());
        assert_eq!(fields(&plain).show_as, ShowAs::Busy);
        c.show_as = Some(ShowAs::Tentative);
        c.private = Some(true);
        let body = new_event(&c).unwrap();
        assert_eq!(body["freeBusyStatus"], "busy");
        assert_eq!(body["status"], "tentative");
        assert_eq!(body["privacy"], "private");
        let f = fields(&body);
        assert_eq!((f.show_as, f.private), (ShowAs::Tentative, true));
        // Free leaves tentative; clearing Private removes privacy.
        c.show_as = Some(ShowAs::Free);
        c.private = Some(false);
        let free = apply_to_series(&body, &c).unwrap();
        assert_eq!(free["freeBusyStatus"], "free");
        assert_eq!(free["status"], "confirmed");
        assert!(free.get("privacy").is_none());
        // None keeps both; a secret event stays secret; cancelled stays.
        let mut secret = body.clone();
        secret.insert("privacy".into(), json!("secret"));
        secret.insert("status".into(), json!("cancelled"));
        c.show_as = Some(ShowAs::Tentative);
        c.private = Some(true);
        let out = apply_to_series(&secret, &c).unwrap();
        assert_eq!(
            (out["privacy"].as_str(), out["status"].as_str()),
            (Some("secret"), Some("cancelled"))
        );
        c.show_as = None;
        c.private = None;
        assert_eq!(apply_to_series(&body, &c).unwrap()["privacy"], "private");
        // One occurrence keeps its own values in its override.
        let series = weekly();
        let mut one = changes("2027-03-22T09:30:00", "2027-03-22T10:15:00");
        one.title = "Weekly sync".into();
        one.location = None;
        one.show_as = Some(ShowAs::Free);
        one.private = Some(true);
        let out = apply_to_occurrence(&series, "2027-03-22T09:30:00", &one).unwrap();
        let o = &out["recurrenceOverrides"]["2027-03-22T09:30:00"];
        assert_eq!(
            (o["freeBusyStatus"].as_str(), o["privacy"].as_str()),
            (Some("free"), Some("private"))
        );
        assert!(out.get("privacy").is_none());
    }

    #[test]
    fn categories_are_read_from_and_written_to_keywords() {
        let mut c = changes("2027-03-08T09:30:00", "2027-03-08T10:15:00");
        c.categories = Some(vec!["Khách hàng".into(), " ".into(), "Red".into()]);
        let body = new_event(&c).unwrap();
        assert_eq!(body["keywords"], json!({"Khách hàng": true, "Red": true}));
        assert_eq!(fields(&body).categories, ["Khách hàng", "Red"]);
        // None keeps them; an empty list removes the property.
        c.categories = None;
        let kept = apply_to_series(&body, &c).unwrap();
        assert_eq!(kept["keywords"], body["keywords"]);
        c.categories = Some(Vec::new());
        assert!(
            apply_to_series(&body, &c)
                .unwrap()
                .get("keywords")
                .is_none()
        );
        // One occurrence of a series gets its own categories in its override.
        let series = weekly();
        let mut one = changes("2027-03-22T09:30:00", "2027-03-22T10:15:00");
        one.title = "Weekly sync".into();
        one.location = None;
        one.categories = Some(vec!["Blue".into()]);
        let out = apply_to_occurrence(&series, "2027-03-22T09:30:00", &one).unwrap();
        assert_eq!(
            out["recurrenceOverrides"]["2027-03-22T09:30:00"]["keywords"],
            json!({"Blue": true})
        );
        assert!(out.get("keywords").is_none());
    }

    #[test]
    fn civil_arithmetic_round_trips() {
        for s in [
            "1970-01-01T00:00:00",
            "2027-02-28T23:59:59",
            "2028-02-29T12:00:00",
            "1899-12-31T01:02:03",
        ] {
            assert_eq!(civil_text(civil_seconds(s).unwrap()), s);
        }
        assert_eq!(
            civil_seconds("2027-01-01"),
            civil_seconds("2027-01-01T00:00:00")
        );
        assert_eq!(civil_seconds("2027-13-01"), None);
        assert_eq!(weekday(civil_seconds("2027-03-08T09:30:00").unwrap()), "mo");
        assert_eq!(weekday(civil_seconds("2026-11-21").unwrap()), "sa");
    }

    #[test]
    fn durations_parse_and_print() {
        assert_eq!(duration_seconds("PT45M"), Some(2700));
        assert_eq!(duration_seconds("-PT15M"), Some(-900));
        assert_eq!(duration_seconds("P1W"), Some(604_800));
        assert_eq!(duration_seconds("P1DT2H"), Some(93_600));
        assert_eq!(duration_seconds("P1Y"), None);
        assert_eq!(duration_text(2700), "PT45M");
        assert_eq!(duration_text(86_400 * 2), "P2D");
        assert_eq!(duration_text(93_600 + 5), "P1DT2H5S");
    }

    #[test]
    fn fields_read_the_series() {
        let f = fields(&weekly());
        assert_eq!(f.start, "2027-03-08T09:30:00");
        assert_eq!(f.end, "2027-03-08T10:15:00");
        assert_eq!(f.time_zone.as_deref(), Some("Europe/Paris"));
        let r = f.repeat.unwrap();
        assert_eq!((r.frequency.as_str(), r.count), ("weekly", Some(6)));
        assert!(!f.repeat_custom);
    }

    #[test]
    fn series_edit_keeps_unknown_properties_and_drops_stale_overrides() {
        let out = apply_to_series(
            &weekly(),
            &changes("2027-03-08T09:30:00", "2027-03-08T11:00:00"),
        )
        .unwrap();
        assert_eq!(out["duration"], json!("PT1H30M"));
        assert_eq!(out["x-unknown"], json!({"kept": true}));
        assert!(
            out.contains_key("recurrenceOverrides"),
            "same start keeps overrides"
        );
        assert_eq!(out["locations"]["1"]["name"], json!("Room 1"));
        let moved = apply_to_series(
            &weekly(),
            &changes("2027-03-08T10:00:00", "2027-03-08T11:00:00"),
        )
        .unwrap();
        assert!(!moved.contains_key("recurrenceOverrides"));
    }

    #[test]
    fn repeat_and_reminder_are_written() {
        let mut c = changes("2027-03-08T09:30:00", "2027-03-08T10:00:00");
        c.repeat = Choice::Set(Some(Repeat {
            frequency: "weekly".into(),
            interval: 1,
            by_day: vec!["mo".into(), "tu".into()],
            until: Some("2027-04-30".into()),
            count: None,
        }));
        c.reminder_minutes = Choice::Set(Some(15));
        let body = new_event(&c).unwrap();
        assert_eq!(
            body["recurrenceRule"]["until"],
            json!("2027-04-30T09:30:00")
        );
        assert_eq!(body["recurrenceRule"]["byDay"][1]["day"], json!("tu"));
        assert_eq!(body["alerts"]["1"]["trigger"]["offset"], json!("-PT15M"));
        let f = fields(&body);
        assert_eq!(f.reminder_minutes, Some(15));
        assert_eq!(f.repeat.unwrap().until.as_deref(), Some("2027-04-30"));
        c.repeat = Choice::Set(None);
        c.reminder_minutes = Choice::Set(None);
        let plain = apply_to_series(&body, &c).unwrap();
        assert!(!plain.contains_key("recurrenceRule") && !plain.contains_key("alerts"));
    }

    #[test]
    fn all_day_is_whole_days_without_zone() {
        let mut c = changes("2027-03-08T00:00:00", "2027-03-10T00:00:00");
        c.all_day = true;
        let body = new_event(&c).unwrap();
        assert_eq!(body["duration"], json!("P2D"));
        assert_eq!(body["showWithoutTime"], json!(true));
        assert!(!body.contains_key("timeZone"));
        assert!(new_event(&changes("2027-03-08T10:00:00", "2027-03-08T09:00:00")).is_err());
    }

    #[test]
    fn occurrence_edit_writes_only_differences() {
        let id = "2027-03-22T09:30:00";
        let mut c = changes("2027-03-22T10:00:00", "2027-03-22T10:45:00");
        c.title = "Weekly sync".into();
        c.location = None;
        let out = apply_to_occurrence(&weekly(), id, &c).unwrap();
        assert_eq!(
            out["recurrenceOverrides"][id],
            json!({"start": "2027-03-22T10:00:00"})
        );
        // Other overrides stay.
        assert_eq!(
            out["recurrenceOverrides"]["2027-03-15T09:30:00"],
            json!({"title": "Moved"})
        );
        // The occurrence now expands at 10:00 Paris time.
        let viewer = event::ViewerZone::utc();
        let series = event::Series::read(&out, 2028).unwrap();
        let starts: Vec<i64> = series
            .instances(0, 2_000_000_000, &viewer)
            .iter()
            .map(|i| i.start)
            .collect();
        // 2027-03-22 10:00 CET is 09:00 UTC.
        assert!(starts.contains(&(civil_seconds("2027-03-22T09:00:00").unwrap())));
    }

    #[test]
    fn exclusion_and_split() {
        let id = "2027-03-22T09:30:00";
        let out = exclude_occurrence(&weekly(), id);
        assert_eq!(out["recurrenceOverrides"][id], json!({"excluded": true}));

        let (first, second) = split(&weekly(), id, &changes(id, "2027-03-22T10:15:00")).unwrap();
        let first = first.unwrap();
        assert_eq!(
            first["recurrenceRule"]["until"],
            json!("2027-03-22T09:29:59")
        );
        assert!(first["recurrenceRule"].get("count").is_none());
        assert!(
            first["recurrenceOverrides"]
                .get("2027-03-29T09:30:00")
                .is_none()
        );
        assert!(
            first["recurrenceOverrides"]
                .get("2027-03-15T09:30:00")
                .is_some()
        );
        assert!(!second.contains_key("uid") && !second.contains_key("recurrenceOverrides"));
        assert_eq!(second["start"], json!(id));
        // Two of six occurrences stay in the first half.
        assert_eq!(second["recurrenceRule"]["count"], json!(4));

        // Splitting at the first occurrence leaves nothing of the first half.
        let (first, _) = split(
            &weekly(),
            "2027-03-08T09:30:00",
            &changes("2027-03-08T09:30:00", "2027-03-08T10:00:00"),
        )
        .unwrap();
        assert!(first.is_none());
    }

    #[test]
    fn shift_and_participation() {
        let out = shift(&weekly(), 3600);
        assert_eq!(out["start"], json!("2027-03-08T10:30:00"));
        let body = map(json!({
            "start": "2027-03-08T09:30:00",
            "participants": {
                "a": {"@type": "Participant", "email": "Me@Example.test", "roles": {"attendee": true}, "expectReply": true},
                "b": {"@type": "Participant", "email": "org@example.test", "roles": {"owner": true}}
            }
        }));
        let me = my_participant(&body, &["me@example.test".into()]).unwrap();
        assert_eq!(me, "a");
        let out = with_participation(&body, &me, &ParticipationStatus::Tentative).unwrap();
        assert_eq!(
            out["participants"]["a"]["participationStatus"],
            json!("tentative")
        );
        assert!(out["participants"]["a"].get("expectReply").is_none());
        assert!(with_participation(&body, "zz", &ParticipationStatus::Accepted).is_none());
    }
}
