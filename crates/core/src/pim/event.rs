//! Events: the read view of a JSCalendar body, recurrence expansion and the
//! time-range index.
//!
//! Expansion uses `ical-rs` (D20) with an explicit window. Time zones come
//! from the IANA data bundled in that crate; the OS time-zone database and
//! the system zone are never read (invariant 3). Floating and all-day
//! events are placed on the viewer's clock, whose zone the caller names.
//!
//! An occurrence at a local time a daylight-saving gap skips is kept,
//! counted, and placed with the offset before the gap (D32), which `ical-rs`
//! 0.7.1 does not do on its own; see [`Series::placed`].

use ical::ical::Ical;
use ical::recur::IcalRecurDateTime;
use ical::recur::instant::{IcalRecurInstant, IcalRecurTimeline};
use ical::recur::set::IcalRecurZone;
use ical::tz::{IcalTz, IcalTzTransitions};
use serde_json::{Map, Value};

use super::{ObjectId, ObjectIndex, text};

/// Earliest and latest instants a whole-series walk covers, in seconds.
const EARLIEST: i64 = -62_000_000_000;
const LATEST: i64 = 250_000_000_000;

/// A series with more occurrences than this is indexed as having no end,
/// and a range query walks at most this many of one series.
pub const INDEX_LIMIT: usize = 50_000;

/// Zone transitions are computed up to this year for the index walk; later
/// times use the last offset, as `ical-rs` documents.
const INDEX_ZONE_YEAR: i32 = 2100;

/// How a participant answered.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParticipationStatus {
    NeedsAction,
    Accepted,
    Declined,
    Tentative,
    Delegated,
    /// A value this version does not know, kept as sent.
    Other(String),
}

impl ParticipationStatus {
    fn parse(s: Option<&str>) -> Self {
        match s {
            None | Some("needs-action") => Self::NeedsAction,
            Some("accepted") => Self::Accepted,
            Some("declined") => Self::Declined,
            Some("tentative") => Self::Tentative,
            Some("delegated") => Self::Delegated,
            Some(other) => Self::Other(other.to_owned()),
        }
    }

    /// The JSCalendar value.
    #[must_use]
    pub fn as_str(&self) -> &str {
        match self {
            Self::NeedsAction => "needs-action",
            Self::Accepted => "accepted",
            Self::Declined => "declined",
            Self::Tentative => "tentative",
            Self::Delegated => "delegated",
            Self::Other(s) => s,
        }
    }
}

/// A participant of an event.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Participant {
    /// The key in the event's `participants` map.
    pub key: String,
    pub name: Option<String>,
    /// The address, from `email`, `sendTo.imip` or `calendarAddress`,
    /// without `mailto:`.
    pub email: Option<String>,
    /// JSCalendar roles, for example `owner`, `attendee`, `required`.
    pub roles: Vec<String>,
    pub status: ParticipationStatus,
    pub expect_reply: bool,
    /// JSCalendar `kind`: `individual`, `group`, `location` or `resource`;
    /// `None` when the event does not say (card p4-21).
    pub kind: Option<String>,
}

impl Participant {
    /// Takes part in the event (as opposed to only organizing it).
    #[must_use]
    pub fn is_attendee(&self) -> bool {
        self.roles
            .iter()
            .any(|r| matches!(r.as_str(), "attendee" | "required" | "optional"))
    }
}

/// A reminder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Alert {
    pub key: String,
    /// Signed ISO 8601 duration relative to the start (or end), for example
    /// `-PT15M`; `None` for an absolute trigger.
    pub offset: Option<String>,
    pub relative_to_end: bool,
    /// UTC date-time of an absolute trigger.
    pub at: Option<String>,
    pub action: String,
}

/// What the UI shows of an event. Parsed from the effective body on every
/// read; nothing here is stored.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct EventView {
    pub uid: Option<String>,
    pub title: String,
    pub description: Option<String>,
    /// Location names, sorted by key.
    pub locations: Vec<String>,
    /// Local start date-time, `YYYY-MM-DDTHH:MM:SS`.
    pub start: Option<String>,
    /// IANA zone of the start; `None` for a floating or all-day event.
    pub time_zone: Option<String>,
    /// ISO 8601 duration.
    pub duration: Option<String>,
    pub all_day: bool,
    /// The recurrence rule as the server sent it.
    pub recurrence_rule: Option<Value>,
    pub recurring: bool,
    pub participants: Vec<Participant>,
    /// Address of the organizer, when the event names one.
    pub organizer: Option<String>,
    pub alerts: Vec<Alert>,
    /// `confirmed`, `tentative` or `cancelled`.
    pub status: Option<String>,
    /// `busy` or `free`.
    pub free_busy: Option<String>,
    /// `public`, `private` or `secret`.
    pub privacy: Option<String>,
    /// The category names (JSCalendar `keywords`), sorted; calendar views
    /// colour an event by its first category (card p4-23).
    pub categories: Vec<String>,
}

fn address(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    if lower.starts_with("mailto:") {
        value[7..].to_owned()
    } else {
        value.to_owned()
    }
}

fn keys_true(value: Option<&Value>) -> Vec<String> {
    value
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter(|(_, v)| v.as_bool() == Some(true))
                .map(|(k, _)| k.clone())
                .collect()
        })
        .unwrap_or_default()
}

fn participant(key: &str, p: &Map<String, Value>) -> Participant {
    let email = text(p, "email")
        .map(str::to_owned)
        .or_else(|| {
            p.get("sendTo")
                .and_then(|s| s.get("imip"))
                .and_then(Value::as_str)
                .map(address)
        })
        .or_else(|| text(p, "calendarAddress").map(address));
    Participant {
        key: key.to_owned(),
        name: text(p, "name").map(str::to_owned),
        email,
        roles: keys_true(p.get("roles")),
        status: ParticipationStatus::parse(text(p, "participationStatus")),
        expect_reply: p.get("expectReply").and_then(Value::as_bool) == Some(true),
        kind: p.get("kind").and_then(Value::as_str).map(str::to_owned),
    }
}

fn alert(key: &str, a: &Map<String, Value>) -> Alert {
    let trigger = a.get("trigger").and_then(Value::as_object);
    let field = |k: &str| trigger.and_then(|t| text(t, k)).map(str::to_owned);
    Alert {
        key: key.to_owned(),
        offset: field("offset"),
        relative_to_end: field("relativeTo").as_deref() == Some("end"),
        at: field("when"),
        action: text(a, "action").unwrap_or("display").to_owned(),
    }
}

/// True when the body describes more than one occurrence.
#[must_use]
pub fn is_recurring(body: &Map<String, Value>) -> bool {
    ["recurrenceRule", "recurrenceRules", "recurrenceDates"]
        .iter()
        .any(|k| body.get(*k).is_some_and(|v| !v.is_null()))
}

/// Reads the view of an event body.
#[must_use]
pub fn view(body: &Map<String, Value>) -> EventView {
    let all_day = body.get("showWithoutTime").and_then(Value::as_bool) == Some(true);
    let mut locations: Vec<(String, String)> = body
        .get("locations")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k.clone(), v.get("name")?.as_str()?.to_owned())))
                .collect()
        })
        .unwrap_or_default();
    locations.sort();
    let mut participants: Vec<Participant> = body
        .get("participants")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some(participant(k, v.as_object()?)))
                .collect()
        })
        .unwrap_or_default();
    participants.sort_by(|a, b| a.key.cmp(&b.key));
    let mut alerts: Vec<Alert> = body
        .get("alerts")
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some(alert(k, v.as_object()?)))
                .collect()
        })
        .unwrap_or_default();
    alerts.sort_by(|a, b| a.key.cmp(&b.key));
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
    let organizer = text(body, "organizerCalendarAddress")
        .map(address)
        .or_else(|| {
            body.get("replyTo")
                .and_then(|r| r.get("imip"))
                .and_then(Value::as_str)
                .map(address)
        })
        .or_else(|| {
            participants
                .iter()
                .find(|p| p.roles.iter().any(|r| r == "owner"))
                .and_then(|p| p.email.clone())
        });
    EventView {
        uid: text(body, "uid").map(str::to_owned),
        title: text(body, "title").unwrap_or_default().to_owned(),
        description: text(body, "description").map(str::to_owned),
        locations: locations.into_iter().map(|(_, name)| name).collect(),
        start: text(body, "start").map(str::to_owned),
        time_zone: if all_day {
            None
        } else {
            text(body, "timeZone").map(str::to_owned)
        },
        duration: text(body, "duration").map(str::to_owned),
        all_day,
        recurrence_rule: body
            .get("recurrenceRule")
            .cloned()
            .or_else(|| body.get("recurrenceRules").and_then(|r| r.get(0)).cloned()),
        recurring: is_recurring(body),
        participants,
        organizer,
        alerts,
        status: text(body, "status").map(str::to_owned),
        free_busy: text(body, "freeBusyStatus").map(str::to_owned),
        privacy: text(body, "privacy").map(str::to_owned),
        categories,
    }
}

/// How an event shows in free/busy (card p4-21, D44). RFC 8984 has only
/// `free` and `busy`; tentative time is a busy event whose `status` is
/// `tentative`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShowAs {
    Free,
    Tentative,
    Busy,
}

impl ShowAs {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Free => "free",
            Self::Tentative => "tentative",
            Self::Busy => "busy",
        }
    }

    /// Unknown text reads as `Busy`, the JSCalendar default.
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "free" => Self::Free,
            "tentative" => Self::Tentative,
            _ => Self::Busy,
        }
    }
}

impl EventView {
    /// Free when `freeBusyStatus` is `free`, Tentative when the event's
    /// status is `tentative`, else Busy.
    #[must_use]
    pub fn show_as(&self) -> ShowAs {
        if self.free_busy.as_deref() == Some("free") {
            ShowAs::Free
        } else if self.status.as_deref() == Some("tentative") {
            ShowAs::Tentative
        } else {
            ShowAs::Busy
        }
    }

    /// True for `privacy` `private`, `secret`, or another value (which
    /// RFC 8984 section 4.4.3 says to treat as private).
    #[must_use]
    pub fn is_private(&self) -> bool {
        self.privacy.as_deref().is_some_and(|p| p != "public")
    }
}

/// The title a masked event shows.
pub const PRIVATE_TITLE: &str = "Private appointment";

/// `view` as another user's shared calendar may show it (card p4-21): a
/// private event keeps only its time, its free/busy and its status; the
/// title becomes [`PRIVATE_TITLE`]. A public event is unchanged.
#[must_use]
pub fn masked(view: EventView) -> EventView {
    if !view.is_private() {
        return view;
    }
    EventView {
        title: PRIVATE_TITLE.to_owned(),
        description: None,
        locations: Vec::new(),
        participants: Vec::new(),
        organizer: None,
        alerts: Vec::new(),
        categories: Vec::new(),
        ..view
    }
}

/// The body of one occurrence: the series with its override for
/// `recurrence_id` applied (RFC 8984 section 4.3.5), without the
/// recurrence properties.
#[must_use]
pub fn occurrence_body(body: &Map<String, Value>, recurrence_id: &str) -> Map<String, Value> {
    let mut out = body.clone();
    let overrides = out
        .remove("recurrenceOverrides")
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    for key in [
        "recurrenceRule",
        "recurrenceRules",
        "recurrenceDates",
        "excludedRecurrenceRules",
    ] {
        out.remove(key);
    }
    out.insert("start".into(), Value::String(recurrence_id.to_owned()));
    if let Some(patch) = overrides.get(recurrence_id).and_then(Value::as_object) {
        for (path, value) in patch {
            set_path(&mut out, path, value);
        }
    }
    out
}

/// Sets a JSON Pointer-like path (`a/b/c`, RFC 8984 `PatchObject`) in `body`;
/// `null` removes the value.
fn set_path(body: &mut Map<String, Value>, path: &str, value: &Value) {
    let unescape = |s: &str| s.replace("~1", "/").replace("~0", "~");
    let mut parts: Vec<String> = path.split('/').map(unescape).collect();
    let Some(last) = parts.pop() else {
        return;
    };
    let mut current = body;
    for part in parts {
        let next = current
            .entry(part)
            .or_insert_with(|| Value::Object(Map::new()));
        if !next.is_object() {
            *next = Value::Object(Map::new());
        }
        let Some(map) = next.as_object_mut() else {
            return;
        };
        current = map;
    }
    if value.is_null() {
        current.remove(&last);
    } else {
        current.insert(last, value.clone());
    }
}

/// The viewer's zone, used for floating and all-day events.
#[derive(Debug, Clone)]
pub struct ViewerZone {
    zone: Option<IcalTz>,
}

impl ViewerZone {
    /// The zone with this IANA name, with transitions computed up to the end
    /// of `through_year`. An unknown name is read as UTC.
    #[must_use]
    pub fn named(name: &str, through_year: i32) -> Self {
        Self {
            zone: ical::tzdb::zone(name, through_year),
        }
    }

    /// UTC.
    #[must_use]
    pub fn utc() -> Self {
        Self { zone: None }
    }

    /// Whether the name was found in the bundled zone data.
    #[must_use]
    pub fn is_known(&self) -> bool {
        self.zone.is_some()
    }

    /// The civil time this zone's clock shows at `instant`, as seconds read
    /// as UTC (the inverse of [`Self::instant_of`]); a shell uses it to
    /// label times and find the local day (card ux-107). In an hour the
    /// clock repeats, the later reading may be given.
    #[must_use]
    pub fn wall_clock(&self, instant: i64) -> i64 {
        // `place` subtracts the offset in force at the civil time it is
        // given. Offsets change at most once in a day here, so the one in
        // force is that of a day before or a day after: the one whose
        // reading leads back to `instant`.
        let offset = |at: i64| at.saturating_sub(self.place(at));
        let candidates = [
            offset(instant),
            offset(instant.saturating_sub(86_400)),
            offset(instant.saturating_add(86_400)),
        ];
        let reading = |o: i64| instant.saturating_add(o);
        candidates
            .iter()
            .rev()
            .map(|o| reading(*o))
            .find(|w| self.place(*w) == instant)
            .unwrap_or_else(|| reading(candidates[0]))
    }

    /// The instant at which this zone's clock shows the civil time that
    /// `floating` names when read as UTC.
    #[must_use]
    pub fn instant_of(&self, floating: i64) -> i64 {
        self.place(floating)
    }

    /// The instant at which this zone's clock shows the civil time that
    /// `floating` names when read as UTC.
    fn place(&self, floating: i64) -> i64 {
        match &self.zone {
            Some(zone) => zone
                .resolve(IcalRecurDateTime::from_seconds(floating))
                .literal_instant(IcalRecurDateTime::from_seconds(floating)),
            None => floating,
        }
    }
}

/// One occurrence on the timeline.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Instance {
    /// The occurrence's identity, `YYYY-MM-DDTHH:MM:SS` on the series'
    /// clock, as `recurrenceOverrides` keys it; `None` for an event that
    /// does not recur.
    pub recurrence_id: Option<String>,
    /// Seconds since the Unix epoch.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    pub floating: bool,
    /// Placed by an override.
    pub overridden: bool,
}

/// Why an event could not be expanded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandError(pub String);

/// A parsed series, ready to be walked over several windows.
pub struct Series {
    timeline: IcalRecurTimeline,
    recurring: bool,
    /// The series' zone, when it is a recurring series on a known zone and
    /// so may have occurrences in a daylight-saving gap.
    gaps: Option<GapZone>,
}

/// What placing an occurrence in a daylight-saving gap needs (D32).
struct GapZone {
    zone: IcalTz,
    /// How long an occurrence the rules generate lasts, in seconds: that of
    /// the first one the series yields without an override.
    span: i64,
}

impl Series {
    /// Reads a JSCalendar event, with zones up to the end of `through_year`.
    ///
    /// # Errors
    ///
    /// Fails if the body is not an event `ical-rs` can read.
    pub fn read(body: &Map<String, Value>, through_year: i32) -> Result<Self, ExpandError> {
        let mut body = body.clone();
        body.entry("@type")
            .or_insert_with(|| Value::String("Event".into()));
        let uid = text(&body, "uid").unwrap_or("nomailer-local").to_owned();
        body.insert("uid".into(), Value::String(uid.clone()));
        let recurring = is_recurring(&body);
        // RFC 8984 section 4.3.5: an override without `start` keeps the
        // start its recurrence id names. `ical-rs` 0.7.1 reads such an
        // override as starting at the series' start, so the start is made
        // explicit.
        if let Some(Value::Object(overrides)) = body.get_mut("recurrenceOverrides") {
            for (id, patch) in overrides.iter_mut() {
                if let Value::Object(patch) = patch
                    && patch.get("excluded").and_then(Value::as_bool) != Some(true)
                    && !patch.contains_key("start")
                {
                    patch.insert("start".into(), Value::String(id.clone()));
                }
            }
        }
        // `ical-rs` 0.7.1 imports a JSCalendar `duration` as a text value,
        // which its expansion does not read, so every occurrence would last
        // no time. Its escape hatch can ask for the duration to be written
        // as `DTEND` (start plus duration) instead, which it reads.
        let hatch = body
            .entry("iCalendar")
            .or_insert_with(|| Value::Object(Map::new()));
        if let Value::Object(hatch) = hatch {
            let converted = hatch
                .entry("convertedProperties")
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(converted) = converted {
                converted
                    .entry("duration")
                    .or_insert_with(|| serde_json::json!({ "name": "dtend" }));
            }
        }
        let value = Value::Object(body);
        let ical = Ical::from_jscalendar(&value).map_err(|e| ExpandError(format!("{e:?}")))?;
        let zones = ical::tzdb::zones(&ical.components, through_year);
        let timeline = IcalRecurTimeline::of_uid(&ical.components, &uid, &zones);
        let gaps = match &timeline.set().zone {
            // The first zone of a name wins, as in `ical-rs`.
            IcalRecurZone::Tz(id) if recurring => {
                zones
                    .iter()
                    .find(|zone| zone.id == *id)
                    .map(|zone| GapZone {
                        zone: zone.clone(),
                        span: timeline
                            .expand(EARLIEST, LATEST)
                            .find(|i| !i.over)
                            .map_or(0, |i| i.end - i.start),
                    })
            }
            _ => None,
        };
        Ok(Self {
            timeline,
            recurring,
            gaps,
        })
    }

    /// The occurrences overlapping `[from, until)`, at most `limit` of them
    /// from the library's walk, in no particular order.
    ///
    /// `ical-rs` 0.7.1 drops an occurrence its rules generate at a local
    /// time in a daylight-saving gap and does not count it towards `COUNT`
    /// (the original text of RFC 5545 section 3.3.10). D32 follows erratum
    /// 4271 and RFC 8984 section 1.4.5 instead: keep it, count it, and read
    /// the time with the offset before the gap. The library's walk of the
    /// recurrence set without a zone, which is civil on the series' clock,
    /// yields exactly the identities D32 wants, so it decides which
    /// occurrences exist: one the zoned walk yields beyond them (the extra
    /// occurrence a `COUNT` series gains from an uncounted gap) is removed,
    /// and one missing from the zoned walk because its identity is in a gap
    /// is placed here, with the library's own reading of a written time in a
    /// gap ([`literal_instant`](ical::tz::IcalTzOffset::literal_instant))
    /// and the series' span. Every other occurrence, overrides included,
    /// stays as the library places it.
    fn placed(&self, from: i64, until: i64, limit: usize) -> Vec<IcalRecurInstant> {
        /// A local time is less than a day from its instant; with margin.
        const SLACK: i64 = 2 * 86_400;
        let mut zoned: Vec<IcalRecurInstant> =
            self.timeline.expand(from, until).take(limit).collect();
        let Some(gaps) = &self.gaps else {
            return zoned;
        };
        let truncated = zoned.len() >= limit;
        let walked = || zoned.iter().filter(|i| !i.over).map(|i| i.id.seconds());
        let lo = walked()
            .min()
            .unwrap_or(i64::MAX)
            .min(from.saturating_sub(SLACK).saturating_sub(gaps.span.max(0)))
            .max(EARLIEST);
        // A truncated walk stops at its last identity; the civil walk must not
        // add occurrences beyond it.
        let hi = match walked().max() {
            Some(last) if truncated => last.saturating_add(1),
            last => last
                .unwrap_or(i64::MIN)
                .saturating_add(1)
                .max(until.saturating_add(SLACK)),
        }
        .min(LATEST);
        let mut walk = self.timeline.set().expand();
        walk.skip_to(IcalRecurDateTime::from_seconds(lo));
        let cap = limit.saturating_mul(2);
        let mut civil = Vec::new();
        for occurrence in walk {
            if occurrence.id.seconds() >= hi {
                break;
            }
            if civil.len() >= cap {
                // A window this dense is not worth correcting; keep the
                // library's result.
                return zoned;
            }
            civil.push(occurrence);
        }
        // The civil walk is strictly increasing in identity.
        zoned.retain(|i| i.over || civil.binary_search_by_key(&i.id, |o| o.id).is_ok());
        let mut have: Vec<IcalRecurDateTime> = zoned.iter().map(|i| i.id).collect();
        have.sort_unstable();
        let mut clock = IcalTzTransitions::of_zone(gaps.zone.clone());
        for occurrence in civil {
            if occurrence.over.is_some()
                || have.binary_search(&occurrence.id).is_ok()
                || !clock.is_gap(occurrence.id)
            {
                continue;
            }
            let start = clock
                .resolve(occurrence.start)
                .literal_instant(occurrence.start);
            let end = start.saturating_add(gaps.span.max(0));
            let overlaps = start < until && (end > from || (end == start && start >= from));
            if overlaps {
                zoned.push(IcalRecurInstant {
                    id: occurrence.id,
                    id_instant: clock.resolve(occurrence.id).literal_instant(occurrence.id),
                    start,
                    end,
                    over: false,
                    floating: false,
                    date: false,
                });
            }
        }
        zoned
    }

    /// The occurrences overlapping `[from, until)`, in seconds, with floating
    /// and all-day ones placed on the viewer's clock, ordered by start. At
    /// most [`INDEX_LIMIT`] are walked, so a rule that repeats every second
    /// cannot exhaust memory.
    #[must_use]
    pub fn instances(&self, from: i64, until: i64, viewer: &ViewerZone) -> Vec<Instance> {
        // A floating time may be up to about a day away from the instant it
        // reads as in UTC; widen, place, then filter exactly.
        const MARGIN: i64 = 2 * 86_400;
        let mut out: Vec<Instance> = self
            .placed(
                from.saturating_sub(MARGIN),
                until.saturating_add(MARGIN),
                INDEX_LIMIT,
            )
            .iter()
            .map(|i| self.instance(i, viewer))
            .filter(|i| i.start < until && (i.end > from || (i.end == i.start && i.start >= from)))
            .collect();
        out.sort_by_key(|i| (i.start, i.end));
        out
    }

    fn instance(&self, i: &IcalRecurInstant, viewer: &ViewerZone) -> Instance {
        let floating = i.floating || i.date;
        let (start, end) = if floating {
            let start = viewer.place(i.start);
            (start, start + (i.end - i.start))
        } else {
            (i.start, i.end)
        };
        Instance {
            recurrence_id: self.recurring.then(|| civil(i.id)),
            start,
            end,
            all_day: i.date,
            floating: i.floating,
            overridden: i.over,
        }
    }

    /// Start of the earliest and end of the latest occurrence, as UTC
    /// instants (floating times read as UTC). The end is `None` when the
    /// series has no end or more than [`INDEX_LIMIT`] occurrences.
    #[must_use]
    pub fn range(&self) -> (Option<i64>, Option<i64>) {
        let all = self.placed(EARLIEST, LATEST, INDEX_LIMIT + 1);
        let first = all.iter().map(|i| i.start).min();
        if all.len() > INDEX_LIMIT {
            return (first, None);
        }
        (first, all.iter().map(|i| i.end).max())
    }
}

/// `YYYY-MM-DDTHH:MM:SS`.
fn civil(t: IcalRecurDateTime) -> String {
    format!(
        "{:04}-{:02}-{:02}T{:02}:{:02}:{:02}",
        t.year, t.month, t.day, t.hour, t.minute, t.second
    )
}

/// The index of an event body. Floating and all-day ranges are widened by
/// 14 hours on each side, the largest offset from UTC, so that a range
/// query in any viewer zone finds them.
#[must_use]
pub fn index(body: &Map<String, Value>) -> ObjectIndex {
    const WIDEST_OFFSET: i64 = 14 * 3600;
    let title = text(body, "title").unwrap_or_default().to_owned();
    let floating = text(body, "timeZone").is_none()
        || body.get("showWithoutTime").and_then(Value::as_bool) == Some(true);
    let widen = if floating { WIDEST_OFFSET } else { 0 };
    let (range_start, range_end) = match Series::read(body, INDEX_ZONE_YEAR) {
        Ok(series) => {
            let (start, end) = series.range();
            (start.map(|s| s - widen), end.map(|e| e + widen))
        }
        // Unreadable: always a candidate, so it is never silently hidden.
        Err(_) => (None, None),
    };
    let participants = participant_addresses(&view(body));
    ObjectIndex {
        title,
        range_start,
        range_end,
        search_text: String::new(),
        participants,
    }
}

/// The lower-case addresses of an event's organizer and participants, each
/// once, in order of appearance.
#[must_use]
pub fn participant_addresses(view: &EventView) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for a in view
        .organizer
        .iter()
        .chain(view.participants.iter().filter_map(|p| p.email.as_ref()))
    {
        let a = a.trim().to_lowercase();
        if !a.is_empty() && !out.contains(&a) {
            out.push(a);
        }
    }
    out
}

/// One occurrence of a stored event in a requested range.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Occurrence {
    pub object: ObjectId,
    pub instance: Instance,
    /// The occurrence's view, its override applied.
    pub view: EventView,
}

/// The year of an instant, for the zone data bound.
#[must_use]
pub fn year_of(seconds: i64) -> i32 {
    IcalRecurDateTime::from_seconds(seconds).year
}

/// Expands one event body over `[from, until)`.
///
/// # Errors
///
/// Fails if the body cannot be read as an event.
pub fn occurrences_of(
    object: ObjectId,
    body: &Map<String, Value>,
    from: i64,
    until: i64,
    viewer: &ViewerZone,
) -> Result<Vec<Occurrence>, ExpandError> {
    let series = Series::read(body, year_of(until).saturating_add(1))?;
    Ok(series
        .instances(from, until, viewer)
        .into_iter()
        .map(|instance| {
            let view = match &instance.recurrence_id {
                Some(id) => view(&occurrence_body(body, id)),
                None => view(body),
            };
            Occurrence {
                object,
                instance,
                view,
            }
        })
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    /// The recurring event of `fixtures/pim/event-get.json` in the JMAP
    /// backend, as the reference server returned it (no `@type` in the rule).
    fn weekly() -> Map<String, Value> {
        map(json!({
            "@type": "Event", "uid": "u1", "title": "Weekly sync",
            "start": "2027-03-08T09:30:00", "timeZone": "America/New_York", "duration": "PT45M",
            "recurrenceRule": {"frequency": "weekly", "count": 6, "byDay": [{"day": "mo"}]},
            "recurrenceOverrides": {
                "2027-03-22T09:30:00": {"excluded": true},
                "2027-03-15T09:30:00": {"start": "2027-03-15T11:00:00", "title": "Moved"},
                "2027-03-29T09:30:00": {"title": "Special"}
            },
            "participants": {
                "p2": {"@type": "Participant", "name": "Bob", "email": "bob@example.test",
                       "roles": {"attendee": true}, "participationStatus": "needs-action", "expectReply": true},
                "p1": {"@type": "Participant", "name": "Alice", "sendTo": {"imip": "mailto:alice@example.test"},
                       "roles": {"owner": true, "attendee": true}, "participationStatus": "accepted"}
            },
            "alerts": {"a1": {"trigger": {"@type": "OffsetTrigger", "offset": "-PT15M"}, "action": "display"}}
        }))
    }

    fn utc(s: &str) -> i64 {
        // Minimal parser for test inputs `YYYY-MM-DDTHH:MM:SSZ`.
        let n = |a: usize, b: usize| s[a..b].parse::<i64>().unwrap();
        let t = IcalRecurDateTime {
            year: i32::try_from(n(0, 4)).unwrap(),
            month: u8::try_from(n(5, 7)).unwrap(),
            day: u8::try_from(n(8, 10)).unwrap(),
            hour: u8::try_from(n(11, 13)).unwrap(),
            minute: u8::try_from(n(14, 16)).unwrap(),
            second: u8::try_from(n(17, 19)).unwrap(),
        };
        t.seconds()
    }

    #[test]
    fn view_reads_participants_alerts_and_organizer() {
        let v = view(&weekly());
        assert_eq!(v.title, "Weekly sync");
        assert!(v.recurring);
        assert_eq!(v.participants.len(), 2);
        assert_eq!(
            v.participants[0].email.as_deref(),
            Some("alice@example.test")
        );
        assert_eq!(v.participants[0].status, ParticipationStatus::Accepted);
        assert_eq!(v.participants[1].status, ParticipationStatus::NeedsAction);
        assert!(v.participants[1].expect_reply && v.participants[1].is_attendee());
        assert_eq!(v.organizer.as_deref(), Some("alice@example.test"));
        assert_eq!(v.alerts[0].offset.as_deref(), Some("-PT15M"));
    }

    #[test]
    fn calendar_address_and_scheduling_roles() {
        // The shape the reference server produces from iCalendar.
        let body = map(json!({
            "title": "x", "start": "2027-04-05T10:00:00", "timeZone": "Europe/London",
            "organizerCalendarAddress": "mailto:olivia@example.test",
            "participants": {"a": {"calendarAddress": "mailto:alice@example.test",
                                   "roles": {"required": true}, "participationStatus": "needs-action"}}
        }));
        let v = view(&body);
        assert_eq!(v.organizer.as_deref(), Some("olivia@example.test"));
        assert_eq!(
            v.participants[0].email.as_deref(),
            Some("alice@example.test")
        );
        assert!(v.participants[0].is_attendee());
    }

    #[test]
    fn weekly_series_matches_the_server_expansion() {
        // The reference server's `expandRecurrences` returned these five
        // occurrences for the same event on 2026-11-21.
        let series = Series::read(&weekly(), 2030).unwrap();
        let got = series.instances(
            utc("2027-03-01T00:00:00Z"),
            utc("2027-04-30T00:00:00Z"),
            &ViewerZone::utc(),
        );
        let starts: Vec<(Option<&str>, i64)> = got
            .iter()
            .map(|i| (i.recurrence_id.as_deref(), i.start))
            .collect();
        assert_eq!(
            starts,
            vec![
                (Some("2027-03-08T09:30:00"), utc("2027-03-08T14:30:00Z")),
                (Some("2027-03-15T09:30:00"), utc("2027-03-15T15:00:00Z")),
                (Some("2027-03-29T09:30:00"), utc("2027-03-29T13:30:00Z")),
                (Some("2027-04-05T09:30:00"), utc("2027-04-05T13:30:00Z")),
                (Some("2027-04-12T09:30:00"), utc("2027-04-12T13:30:00Z")),
            ]
        );
        assert!(got[1].overridden);
        assert_eq!(got[0].end - got[0].start, 45 * 60);
    }

    #[test]
    fn occurrence_views_apply_overrides() {
        let body = weekly();
        let occ = occurrences_of(
            ObjectId(1),
            &body,
            utc("2027-03-14T00:00:00Z"),
            utc("2027-03-30T00:00:00Z"),
            &ViewerZone::utc(),
        )
        .unwrap();
        let titles: Vec<&str> = occ.iter().map(|o| o.view.title.as_str()).collect();
        assert_eq!(titles, ["Moved", "Special"]);
        assert_eq!(occ[0].view.start.as_deref(), Some("2027-03-15T11:00:00"));
        assert!(!occ[0].view.recurring);
    }

    #[test]
    fn override_patches_nested_paths() {
        let mut body = weekly();
        body.insert(
            "recurrenceOverrides".into(),
            json!({"2027-03-08T09:30:00": {"participants/p2/participationStatus": "declined"}}),
        );
        let v = view(&occurrence_body(&body, "2027-03-08T09:30:00"));
        assert_eq!(v.participants[1].status, ParticipationStatus::Declined);
        assert_eq!(v.participants[0].status, ParticipationStatus::Accepted);
    }

    #[test]
    fn floating_and_all_day_follow_the_viewer_zone() {
        let floating =
            map(json!({"title": "f", "start": "2027-01-04T09:00:00", "duration": "PT1H"}));
        let all_day = map(json!({"title": "d", "start": "2027-03-12T00:00:00",
                                 "showWithoutTime": true, "duration": "P1D"}));
        let berlin = ViewerZone::named("Europe/Berlin", 2030);
        assert!(berlin.is_known());
        let s = Series::read(&floating, 2030).unwrap();
        let i = s.instances(
            utc("2027-01-01T00:00:00Z"),
            utc("2027-01-10T00:00:00Z"),
            &berlin,
        );
        assert_eq!(i.len(), 1);
        assert_eq!(i[0].start, utc("2027-01-04T08:00:00Z"));
        assert!(i[0].floating && i[0].recurrence_id.is_none());
        let s = Series::read(&all_day, 2030).unwrap();
        let i = s.instances(
            utc("2027-03-11T00:00:00Z"),
            utc("2027-03-14T00:00:00Z"),
            &berlin,
        );
        assert_eq!(i.len(), 1);
        assert!(i[0].all_day);
        assert_eq!(i[0].start, utc("2027-03-11T23:00:00Z"));
        assert_eq!(i[0].end - i[0].start, 86_400);
        assert!(!ViewerZone::named("Nowhere/Unknown", 2030).is_known());
    }

    #[test]
    fn wall_clock_reads_the_zone_and_inverts_instant_of() {
        let saigon = ViewerZone::named("Asia/Ho_Chi_Minh", 2030);
        let t = utc("2026-11-25T03:40:00Z");
        assert_eq!(saigon.wall_clock(t), utc("2026-11-25T10:40:00Z"));
        assert_eq!(saigon.instant_of(utc("2026-11-25T10:40:00Z")), t);
        let berlin = ViewerZone::named("Europe/Berlin", 2030);
        // Winter (+1) and summer (+2), and the hour after the spring change.
        assert_eq!(
            berlin.wall_clock(utc("2027-01-10T12:00:00Z")),
            utc("2027-01-10T13:00:00Z")
        );
        assert_eq!(
            berlin.wall_clock(utc("2027-07-10T12:00:00Z")),
            utc("2027-07-10T14:00:00Z")
        );
        assert_eq!(
            berlin.wall_clock(utc("2027-03-28T01:30:00Z")),
            utc("2027-03-28T03:30:00Z")
        );
        assert_eq!(ViewerZone::utc().wall_clock(t), t);
    }

    #[test]
    fn durations_of_series_and_overrides() {
        // `ical-rs` 0.7.1 alone reads every JSCalendar duration as zero; see
        // `Series::read`.
        let mut body = weekly();
        body.insert(
            "recurrenceOverrides".into(),
            json!({"2027-03-15T09:30:00": {"duration": "PT2H"}}),
        );
        let series = Series::read(&body, 2030).unwrap();
        let got = series.instances(
            utc("2027-03-01T00:00:00Z"),
            utc("2027-03-20T00:00:00Z"),
            &ViewerZone::utc(),
        );
        let spans: Vec<i64> = got.iter().map(|i| i.end - i.start).collect();
        assert_eq!(spans, [45 * 60, 2 * 3600]);
        // A server-parsed body already carries the escape hatch; it is kept.
        let mut parsed = weekly();
        parsed.insert("iCalendar".into(), json!({"name": "vevent"}));
        let series = Series::read(&parsed, 2030).unwrap();
        let got = series.instances(
            utc("2027-03-08T00:00:00Z"),
            utc("2027-03-09T00:00:00Z"),
            &ViewerZone::utc(),
        );
        assert_eq!(got[0].end - got[0].start, 45 * 60);
    }

    #[test]
    fn index_covers_finite_and_open_series() {
        let idx = index(&weekly());
        assert_eq!(idx.title, "Weekly sync");
        assert_eq!(idx.range_start, Some(utc("2027-03-08T14:30:00Z")));
        assert_eq!(idx.range_end, Some(utc("2027-04-12T14:15:00Z")));
        let mut open = weekly();
        open.insert("recurrenceRule".into(), json!({"frequency": "daily"}));
        let idx = index(&open);
        assert_eq!(idx.range_start, Some(utc("2027-03-08T14:30:00Z")));
        assert_eq!(idx.range_end, None);
        let floating =
            map(json!({"title": "f", "start": "2027-01-04T09:00:00", "duration": "PT1H"}));
        let idx = index(&floating);
        assert_eq!(
            idx.range_start,
            Some(utc("2027-01-04T09:00:00Z") - 14 * 3600)
        );
        assert_eq!(idx.range_end, Some(utc("2027-01-04T10:00:00Z") + 14 * 3600));
    }

    #[test]
    fn show_as_and_privacy_are_read_and_masked() {
        let body = |v: Value| v.as_object().cloned().unwrap_or_default();
        let v = view(&body(json!({"title": "T", "freeBusyStatus": "free"})));
        assert_eq!(v.show_as(), ShowAs::Free);
        assert!(!v.is_private());
        let v = view(&body(json!({"title": "T", "status": "tentative"})));
        assert_eq!(v.show_as(), ShowAs::Tentative);
        assert_eq!(view(&body(json!({"title": "T"}))).show_as(), ShowAs::Busy);
        for (privacy, private) in [
            ("public", false),
            ("private", true),
            ("secret", true),
            ("x-y", true),
        ] {
            assert_eq!(
                view(&body(json!({"privacy": privacy}))).is_private(),
                private
            );
        }
        let secret = view(&body(json!({
            "title": "Doctor", "privacy": "secret", "description": "d",
            "locations": {"1": {"name": "Clinic"}},
            "participants": {"p1": {"calendarAddress": "mailto:a@example.test", "roles": {"attendee": true}}},
            "start": "2026-12-01T10:00:00", "duration": "PT1H"
        })));
        let m = masked(secret);
        assert_eq!(m.title, PRIVATE_TITLE);
        assert!(m.description.is_none() && m.locations.is_empty() && m.participants.is_empty());
        assert_eq!(m.start.as_deref(), Some("2026-12-01T10:00:00"));
        let public = view(&body(json!({"title": "Lunch"})));
        assert_eq!(masked(public.clone()), public);
        for s in [ShowAs::Free, ShowAs::Tentative, ShowAs::Busy] {
            assert_eq!(ShowAs::parse(s.as_str()), s);
        }
    }
}
