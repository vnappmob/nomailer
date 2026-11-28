//! Reading a fetched iCalendar file: the calendar's own properties and its
//! events.
//!
//! The events come from the core's iCalendar reader (`pim::import`); only
//! `VEVENT` is kept, with its recurrence and overrides. Tasks, journal
//! entries and alarms are dropped, so a subscription never adds reminders.

use nomailer_core::pim::import::read_ics;
use serde_json::{Map, Value};

/// The largest body read, in bytes.
pub const MAX_BODY: usize = 10 * 1024 * 1024;

/// The most events a subscription holds.
pub const MAX_EVENTS: usize = 20_000;

/// The refresh interval when the file names none, in seconds.
pub const DEFAULT_REFRESH: i64 = 60 * 60;

/// The shortest refresh interval honoured, in seconds.
pub const MIN_REFRESH: i64 = 15 * 60;

/// The longest refresh interval honoured, in seconds.
pub const MAX_REFRESH: i64 = 24 * 60 * 60;

/// Why a body is not a calendar the app subscribes to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FeedError {
    /// Not an iCalendar file.
    NotCalendar,
    /// Past [`MAX_BODY`] or [`MAX_EVENTS`].
    TooLarge,
}

/// A calendar read from a file.
#[derive(Debug, Clone, PartialEq)]
pub struct Feed {
    /// `NAME` (RFC 7986), else `X-WR-CALNAME`.
    pub name: Option<String>,
    /// `COLOR` (RFC 7986) as `#rrggbb`, when it is a CSS colour.
    pub colour: Option<String>,
    /// How often to fetch it again, in seconds, within the bounds.
    pub refresh: i64,
    /// Each event with the id it gets in the account, in file order.
    pub events: Vec<(String, Map<String, Value>)>,
}

/// Reads a fetched body.
///
/// # Errors
///
/// [`FeedError::TooLarge`] past the limits, [`FeedError::NotCalendar`] for
/// anything that is not an iCalendar file.
pub fn read(body: &[u8]) -> Result<Feed, FeedError> {
    if body.len() > MAX_BODY {
        return Err(FeedError::TooLarge);
    }
    let text = String::from_utf8_lossy(body);
    let lines = unfold(&text);
    if !lines
        .iter()
        .find(|l| !l.trim().is_empty())
        .is_some_and(|l| l.trim().eq_ignore_ascii_case("BEGIN:VCALENDAR"))
    {
        return Err(FeedError::NotCalendar);
    }
    let own = calendar_properties(&lines);
    let name = own
        .iter()
        .find(|(n, _)| n == "NAME")
        .or_else(|| own.iter().find(|(n, _)| n == "X-WR-CALNAME"))
        .map(|(_, v)| unescape(v).trim().to_owned())
        .filter(|v| !v.is_empty());
    let colour = own
        .iter()
        .find(|(n, _)| n == "COLOR")
        .and_then(|(_, v)| css_colour(v));
    let refresh = own
        .iter()
        .find(|(n, _)| n == "REFRESH-INTERVAL")
        .or_else(|| own.iter().find(|(n, _)| n == "X-PUBLISHED-TTL"))
        .and_then(|(_, v)| duration_seconds(v))
        .map_or(DEFAULT_REFRESH, |s| s.clamp(MIN_REFRESH, MAX_REFRESH));
    let read = read_ics(body);
    if read.objects.is_empty() && read.unreadable > 0 && read.skipped.is_empty() {
        return Err(FeedError::NotCalendar);
    }
    if read.objects.len() > MAX_EVENTS {
        return Err(FeedError::TooLarge);
    }
    let mut events = Vec::with_capacity(read.objects.len());
    let mut seen = std::collections::HashMap::<String, u32>::new();
    for mut body in read.objects {
        strip(&mut body);
        let uid = body
            .get("uid")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        // Two events with one `uid` in one file are a mistake of the
        // publisher; both are kept under distinct ids.
        let n = seen.entry(uid.clone()).or_insert(0);
        *n += 1;
        let id = if *n == 1 { uid } else { format!("{uid}#{n}") };
        events.push((id, body));
    }
    Ok(Feed {
        name,
        colour,
        refresh,
        events,
    })
}

/// Drops what a subscription does not take: alarms (reminders are the
/// user's own) and the method of a scheduling message.
fn strip(body: &mut Map<String, Value>) {
    body.remove("alerts");
    body.remove("useDefaultAlerts");
    if let Some(Value::Object(overrides)) = body.get_mut("recurrenceOverrides") {
        for patch in overrides.values_mut() {
            if let Value::Object(p) = patch {
                p.remove("alerts");
                p.remove("useDefaultAlerts");
            }
        }
    }
}

/// The content lines of a file, unfolded (RFC 5545 section 3.1).
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.strip_suffix('\r').unwrap_or(raw);
        if let Some(rest) = line.strip_prefix([' ', '\t'])
            && let Some(last) = out.last_mut()
        {
            last.push_str(rest);
            continue;
        }
        out.push(line.to_owned());
    }
    out
}

/// The properties of the first `VCALENDAR` itself, outside its components,
/// as upper-case names and raw values.
fn calendar_properties(lines: &[String]) -> Vec<(String, String)> {
    let mut depth = 0u32;
    let mut out = Vec::new();
    for line in lines {
        let Some((name, value)) = split_line(line) else {
            continue;
        };
        if name == "BEGIN" {
            depth += 1;
            continue;
        }
        if name == "END" {
            if depth <= 1 {
                break;
            }
            depth -= 1;
            continue;
        }
        if depth == 1 {
            out.push((name, value.to_owned()));
        }
    }
    out
}

/// The upper-case name of a content line and its value; parameters are
/// skipped (a quoted parameter value may hold `:` or `;`).
fn split_line(line: &str) -> Option<(String, &str)> {
    let mut quoted = false;
    let mut name_end = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => quoted = !quoted,
            ';' if !quoted && name_end.is_none() => name_end = Some(i),
            ':' if !quoted => {
                let name = &line[..name_end.unwrap_or(i)];
                return Some((name.trim().to_ascii_uppercase(), &line[i + 1..]));
            }
            _ => {}
        }
    }
    None
}

/// A `TEXT` value without its escapes (RFC 5545 section 3.3.11).
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n' | 'N') => out.push(' '),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// A duration (RFC 5545 section 3.3.6) in seconds; `None` when it is not
/// one or is negative.
fn duration_seconds(value: &str) -> Option<i64> {
    let v = value.trim().to_ascii_uppercase();
    let v = v.strip_prefix('+').unwrap_or(&v);
    if v.starts_with('-') {
        return None;
    }
    let v = v.strip_prefix('P')?;
    let (date, time) = match v.split_once('T') {
        Some((d, t)) => (d, Some(t)),
        None => (v, None),
    };
    let mut total: i64 = 0;
    let mut any = false;
    let mut take = |part: &str, units: &[(char, i64)]| -> Option<()> {
        let mut digits = String::new();
        for c in part.chars() {
            if c.is_ascii_digit() {
                digits.push(c);
                continue;
            }
            let unit = units.iter().find(|(u, _)| *u == c)?.1;
            let n: i64 = digits.parse().ok()?;
            total = total.checked_add(n.checked_mul(unit)?)?;
            digits.clear();
            any = true;
        }
        digits.is_empty().then_some(())
    };
    take(date, &[('W', 7 * 86_400), ('D', 86_400)])?;
    if let Some(t) = time {
        if t.is_empty() {
            return None;
        }
        take(t, &[('H', 3_600), ('M', 60), ('S', 1)])?;
    }
    any.then_some(total)
}

/// A colour as `#rrggbb`: a CSS3 colour name, as RFC 7986 asks for, or a
/// hex colour, which some publishers send instead.
fn css_colour(value: &str) -> Option<String> {
    let v = value.trim().to_ascii_lowercase();
    if let Some(hex) = v.strip_prefix('#') {
        if !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        return match hex.len() {
            6 => Some(format!("#{hex}")),
            8 => Some(format!("#{}", &hex[..6])),
            3 => Some(hex.chars().fold(String::from("#"), |mut s, c| {
                s.push(c);
                s.push(c);
                s
            })),
            _ => None,
        };
    }
    CSS_COLOURS
        .iter()
        .find(|(name, _)| *name == v)
        .map(|(_, hex)| format!("#{hex}"))
}

/// The CSS3 extended colour keywords (CSS Color Module Level 3, section
/// 4.3), with their sRGB values.
const CSS_COLOURS: &[(&str, &str)] = &[
    ("aliceblue", "f0f8ff"),
    ("antiquewhite", "faebd7"),
    ("aqua", "00ffff"),
    ("aquamarine", "7fffd4"),
    ("azure", "f0ffff"),
    ("beige", "f5f5dc"),
    ("bisque", "ffe4c4"),
    ("black", "000000"),
    ("blanchedalmond", "ffebcd"),
    ("blue", "0000ff"),
    ("blueviolet", "8a2be2"),
    ("brown", "a52a2a"),
    ("burlywood", "deb887"),
    ("cadetblue", "5f9ea0"),
    ("chartreuse", "7fff00"),
    ("chocolate", "d2691e"),
    ("coral", "ff7f50"),
    ("cornflowerblue", "6495ed"),
    ("cornsilk", "fff8dc"),
    ("crimson", "dc143c"),
    ("cyan", "00ffff"),
    ("darkblue", "00008b"),
    ("darkcyan", "008b8b"),
    ("darkgoldenrod", "b8860b"),
    ("darkgray", "a9a9a9"),
    ("darkgreen", "006400"),
    ("darkgrey", "a9a9a9"),
    ("darkkhaki", "bdb76b"),
    ("darkmagenta", "8b008b"),
    ("darkolivegreen", "556b2f"),
    ("darkorange", "ff8c00"),
    ("darkorchid", "9932cc"),
    ("darkred", "8b0000"),
    ("darksalmon", "e9967a"),
    ("darkseagreen", "8fbc8f"),
    ("darkslateblue", "483d8b"),
    ("darkslategray", "2f4f4f"),
    ("darkslategrey", "2f4f4f"),
    ("darkturquoise", "00ced1"),
    ("darkviolet", "9400d3"),
    ("deeppink", "ff1493"),
    ("deepskyblue", "00bfff"),
    ("dimgray", "696969"),
    ("dimgrey", "696969"),
    ("dodgerblue", "1e90ff"),
    ("firebrick", "b22222"),
    ("floralwhite", "fffaf0"),
    ("forestgreen", "228b22"),
    ("fuchsia", "ff00ff"),
    ("gainsboro", "dcdcdc"),
    ("ghostwhite", "f8f8ff"),
    ("gold", "ffd700"),
    ("goldenrod", "daa520"),
    ("gray", "808080"),
    ("green", "008000"),
    ("greenyellow", "adff2f"),
    ("grey", "808080"),
    ("honeydew", "f0fff0"),
    ("hotpink", "ff69b4"),
    ("indianred", "cd5c5c"),
    ("indigo", "4b0082"),
    ("ivory", "fffff0"),
    ("khaki", "f0e68c"),
    ("lavender", "e6e6fa"),
    ("lavenderblush", "fff0f5"),
    ("lawngreen", "7cfc00"),
    ("lemonchiffon", "fffacd"),
    ("lightblue", "add8e6"),
    ("lightcoral", "f08080"),
    ("lightcyan", "e0ffff"),
    ("lightgoldenrodyellow", "fafad2"),
    ("lightgray", "d3d3d3"),
    ("lightgreen", "90ee90"),
    ("lightgrey", "d3d3d3"),
    ("lightpink", "ffb6c1"),
    ("lightsalmon", "ffa07a"),
    ("lightseagreen", "20b2aa"),
    ("lightskyblue", "87cefa"),
    ("lightslategray", "778899"),
    ("lightslategrey", "778899"),
    ("lightsteelblue", "b0c4de"),
    ("lightyellow", "ffffe0"),
    ("lime", "00ff00"),
    ("limegreen", "32cd32"),
    ("linen", "faf0e6"),
    ("magenta", "ff00ff"),
    ("maroon", "800000"),
    ("mediumaquamarine", "66cdaa"),
    ("mediumblue", "0000cd"),
    ("mediumorchid", "ba55d3"),
    ("mediumpurple", "9370db"),
    ("mediumseagreen", "3cb371"),
    ("mediumslateblue", "7b68ee"),
    ("mediumspringgreen", "00fa9a"),
    ("mediumturquoise", "48d1cc"),
    ("mediumvioletred", "c71585"),
    ("midnightblue", "191970"),
    ("mintcream", "f5fffa"),
    ("mistyrose", "ffe4e1"),
    ("moccasin", "ffe4b5"),
    ("navajowhite", "ffdead"),
    ("navy", "000080"),
    ("oldlace", "fdf5e6"),
    ("olive", "808000"),
    ("olivedrab", "6b8e23"),
    ("orange", "ffa500"),
    ("orangered", "ff4500"),
    ("orchid", "da70d6"),
    ("palegoldenrod", "eee8aa"),
    ("palegreen", "98fb98"),
    ("paleturquoise", "afeeee"),
    ("palevioletred", "db7093"),
    ("papayawhip", "ffefd5"),
    ("peachpuff", "ffdab9"),
    ("peru", "cd853f"),
    ("pink", "ffc0cb"),
    ("plum", "dda0dd"),
    ("powderblue", "b0e0e6"),
    ("purple", "800080"),
    ("red", "ff0000"),
    ("rosybrown", "bc8f8f"),
    ("royalblue", "4169e1"),
    ("saddlebrown", "8b4513"),
    ("salmon", "fa8072"),
    ("sandybrown", "f4a460"),
    ("seagreen", "2e8b57"),
    ("seashell", "fff5ee"),
    ("sienna", "a0522d"),
    ("silver", "c0c0c0"),
    ("skyblue", "87ceeb"),
    ("slateblue", "6a5acd"),
    ("slategray", "708090"),
    ("slategrey", "708090"),
    ("snow", "fffafa"),
    ("springgreen", "00ff7f"),
    ("steelblue", "4682b4"),
    ("tan", "d2b48c"),
    ("teal", "008080"),
    ("thistle", "d8bfd8"),
    ("tomato", "ff6347"),
    ("turquoise", "40e0d0"),
    ("violet", "ee82ee"),
    ("wheat", "f5deb3"),
    ("white", "ffffff"),
    ("whitesmoke", "f5f5f5"),
    ("yellow", "ffff00"),
    ("yellowgreen", "9acd32"),
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations() {
        assert_eq!(duration_seconds("PT1H"), Some(3600));
        assert_eq!(duration_seconds("P1D"), Some(86_400));
        assert_eq!(duration_seconds("P1W"), Some(604_800));
        assert_eq!(duration_seconds("PT15M"), Some(900));
        assert_eq!(duration_seconds("P1DT2H30M"), Some(95_400));
        assert_eq!(duration_seconds("+PT30S"), Some(30));
        assert_eq!(duration_seconds("-PT1H"), None);
        assert_eq!(duration_seconds("PT"), None);
        assert_eq!(duration_seconds("P"), None);
        assert_eq!(duration_seconds("1H"), None);
        assert_eq!(duration_seconds("PT1X"), None);
    }

    #[test]
    fn colours() {
        assert_eq!(css_colour("turquoise").as_deref(), Some("#40e0d0"));
        assert_eq!(css_colour("SteelBlue").as_deref(), Some("#4682b4"));
        assert_eq!(css_colour("#ABC").as_deref(), Some("#aabbcc"));
        assert_eq!(css_colour("#1a2b3c").as_deref(), Some("#1a2b3c"));
        assert_eq!(css_colour("#1a2b3cff").as_deref(), Some("#1a2b3c"));
        assert_eq!(css_colour("not-a-colour"), None);
        assert_eq!(css_colour("#12"), None);
        assert_eq!(CSS_COLOURS.len(), 147);
    }

    #[test]
    fn lines_unfold_and_split() {
        let lines = unfold("NAME;LANGUAGE=en:Hol\r\n idays\r\nX:\"a\"\r\n");
        assert_eq!(lines[0], "NAME;LANGUAGE=en:Holidays");
        assert_eq!(
            split_line("X-A;P=\"x:y;z\":value:more"),
            Some(("X-A".to_owned(), "value:more"))
        );
        assert_eq!(unescape(r"A\, B\; C\\D\nE"), r"A, B; C\D E");
    }
}
