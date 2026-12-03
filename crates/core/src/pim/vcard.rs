//! vCard 3.0 and 4.0 to JSContact and back, after RFC 9555 (card p5-15,
//! D83).
//!
//! Unlike the importer's reader (`import::read_vcf`), which keeps only what
//! the contact form models, this mapping keeps everything: a property it
//! does not convert is kept whole in `vCardProps` (RFC 9555 section
//! 2.15.1) as a jCard array (RFC 7095) whose value is the text as it was on
//! the wire, and a parameter it does not consume on a converted property is
//! kept in that object's `vCardParams` (section 2.15.2), with the property
//! group under `group`. Writing such a card back gives every property again,
//! so a card synced from a CardDAV server keeps the photos, URLs, categories
//! and the properties of other clients.
//!
//! The mapping covers what the app shows and edits: `FN`, `N`, `NICKNAME`,
//! `EMAIL`, `TEL`, `ADR`, `ORG`, `TITLE`, `ROLE`, `BDAY`, `ANNIVERSARY`,
//! `NOTE`, `PHOTO`, `URL`, `CATEGORIES`, `MEMBER`, `KIND`, `UID`, `REV` and
//! `PRODID`. Writing always produces vCard 4.0 (RFC 6350); a vCard 3.0 card
//! read and written comes back as the same properties in 4.0 form (a
//! `PHOTO;ENCODING=b` becomes a `data:` URI, `TYPE=pref` becomes `PREF=1`).
//! See "CalDAV and CardDAV (card p5-15, D83)" in the architecture document.

use serde_json::{Map, Value, json};

/// Why a text is not a card.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VcardError {
    /// No `BEGIN:VCARD` … `END:VCARD`.
    NotCard,
}

/// One content line: group, upper-case name, parameters (names in upper
/// case, values without quotes, in order) and the value as on the wire.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line {
    pub group: Option<String>,
    pub name: String,
    pub params: Vec<(String, Vec<String>)>,
    pub value: String,
}

/// Unfolds a text into content lines (a line starting with a space or a tab
/// continues the one before) and reads each.
#[must_use]
pub fn lines(text: &str) -> Vec<Line> {
    let mut joined: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let raw = raw.strip_suffix('\r').unwrap_or(raw);
        if (raw.starts_with(' ') || raw.starts_with('\t'))
            && let Some(last) = joined.last_mut()
        {
            last.push_str(&raw[1..]);
        } else if !raw.trim().is_empty() {
            joined.push(raw.to_owned());
        }
    }
    joined.iter().filter_map(|l| parse_line(l)).collect()
}

fn parse_line(line: &str) -> Option<Line> {
    // The name and parameters end at the first `:` outside quotes.
    let mut in_quotes = false;
    let mut colon = None;
    for (i, c) in line.char_indices() {
        match c {
            '"' => in_quotes = !in_quotes,
            ':' if !in_quotes => {
                colon = Some(i);
                break;
            }
            _ => {}
        }
    }
    let colon = colon?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = split_unquoted(head, ';').into_iter();
    let full_name = parts.next()?;
    let (group, name) = match full_name.rsplit_once('.') {
        Some((g, n)) => (Some(g.to_owned()), n.to_ascii_uppercase()),
        None => (None, full_name.to_ascii_uppercase()),
    };
    if name.is_empty() {
        return None;
    }
    let mut params: Vec<(String, Vec<String>)> = Vec::new();
    for p in parts {
        let (k, v) = match p.split_once('=') {
            Some((k, v)) => (k.to_ascii_uppercase(), v),
            // vCard 2.1 style bare types (`TEL;CELL:`).
            None => ("TYPE".to_owned(), p.as_str()),
        };
        let mut values: Vec<String> = split_unquoted(v, ',')
            .into_iter()
            .map(|s| s.trim_matches('"').to_owned())
            .collect();
        if k == "TYPE" {
            // `TYPE="cell,voice"` is a list too (RFC 6350 section 5.6).
            values = values
                .iter()
                .flat_map(|v| v.split(','))
                .map(str::to_owned)
                .collect();
        }
        match params.iter_mut().find(|(n, _)| *n == k) {
            Some((_, existing)) => existing.extend(values),
            None => params.push((k, values)),
        }
    }
    Some(Line {
        group,
        name,
        params,
        value: value.to_owned(),
    })
}

fn split_unquoted(s: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for c in s.chars() {
        if c == '"' {
            in_quotes = !in_quotes;
            cur.push(c);
        } else if c == sep && !in_quotes {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

/// Splits a value on an unescaped `sep`, keeping escapes.
fn split_escaped(value: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut escaped = false;
    for c in value.chars() {
        if escaped {
            cur.push('\\');
            cur.push(c);
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if c == sep {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    if escaped {
        cur.push('\\');
    }
    out.push(cur);
    out
}

/// Text with vCard escapes (`\n`, `\,`, `\;`, `\\`) undone.
#[must_use]
pub fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push('\n'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => {}
            ',' => out.push_str("\\,"),
            ';' => out.push_str("\\;"),
            other => out.push(other),
        }
    }
    out
}

fn param<'a>(line: &'a Line, name: &str) -> Option<&'a [String]> {
    line.params
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_slice())
}

/// What a TYPE value means on a converted property.
enum TypeUse {
    Context(&'static str),
    Feature(&'static str),
    Pref,
    Other,
}

fn type_use(value: &str, phone: bool) -> TypeUse {
    match value.to_ascii_lowercase().as_str() {
        "work" => TypeUse::Context("work"),
        "home" => TypeUse::Context("private"),
        "pref" => TypeUse::Pref,
        "cell" | "mobile" if phone => TypeUse::Feature("mobile"),
        "voice" if phone => TypeUse::Feature("voice"),
        "fax" if phone => TypeUse::Feature("fax"),
        "pager" if phone => TypeUse::Feature("pager"),
        "text" if phone => TypeUse::Feature("text"),
        "video" if phone => TypeUse::Feature("video"),
        "textphone" if phone => TypeUse::Feature("textphone"),
        _ => TypeUse::Other,
    }
}

/// Builds the common members of a converted entry: contexts, features and
/// `pref` from `TYPE` and `PREF`, and `vCardParams` for the rest. `consumed`
/// names further parameters the caller converted itself.
fn entry_base(line: &Line, phone: bool, consumed: &[&str]) -> Map<String, Value> {
    let mut entry = Map::new();
    let mut contexts = Map::new();
    let mut features = Map::new();
    let mut pref: Option<u64> = None;
    let mut rest = Map::new();
    if let Some(g) = &line.group {
        rest.insert("group".into(), Value::String(g.clone()));
    }
    for (name, values) in &line.params {
        match name.as_str() {
            "TYPE" => {
                let mut other = Vec::new();
                for v in values {
                    match type_use(v, phone) {
                        TypeUse::Context(c) => {
                            contexts.insert(c.into(), Value::Bool(true));
                        }
                        TypeUse::Feature(f) => {
                            features.insert(f.into(), Value::Bool(true));
                        }
                        TypeUse::Pref => pref = Some(1),
                        TypeUse::Other => other.push(Value::String(v.clone())),
                    }
                }
                if !other.is_empty() {
                    rest.insert("type".into(), Value::Array(other));
                }
            }
            "PREF" => {
                pref = values.first().and_then(|v| v.parse().ok());
            }
            n if consumed.contains(&n) => {}
            n => {
                let v = if values.len() == 1 {
                    Value::String(values[0].clone())
                } else {
                    Value::Array(values.iter().cloned().map(Value::String).collect())
                };
                rest.insert(n.to_ascii_lowercase(), v);
            }
        }
    }
    if !contexts.is_empty() {
        entry.insert("contexts".into(), Value::Object(contexts));
    }
    if !features.is_empty() {
        entry.insert("features".into(), Value::Object(features));
    }
    if let Some(p) = pref {
        entry.insert("pref".into(), json!(p));
    }
    if !rest.is_empty() {
        entry.insert("vCardParams".into(), Value::Object(rest));
    }
    entry
}

/// Adds `entry` to the map `key` of `card`, under the property's `PROP-ID`
/// or the next free `<prefix><n>`.
fn push_entry(card: &mut Map<String, Value>, key: &str, prefix: &str, line: &Line, entry: Value) {
    let map = card.entry(key).or_insert_with(|| Value::Object(Map::new()));
    let Value::Object(map) = map else {
        return;
    };
    let id = param(line, "PROP-ID")
        .and_then(|v| v.first().cloned())
        .filter(|id| !map.contains_key(id))
        .unwrap_or_else(|| {
            let mut n = map.len() + 1;
            while map.contains_key(&format!("{prefix}{n}")) {
                n += 1;
            }
            format!("{prefix}{n}")
        });
    map.insert(id, entry);
}

/// A date of `BDAY` or `ANNIVERSARY` as a JSContact `PartialDate`, for the
/// forms `YYYY-MM-DD`, `YYYYMMDD`, `--MMDD` and `--MM-DD` (a time after a
/// `T` is ignored only when it is midnight-free text the app never shows;
/// anything else is not converted).
fn partial_date(value: &str) -> Option<Value> {
    let v = value.trim();
    let digits = |s: &str| s.chars().all(|c| c.is_ascii_digit());
    let (year, rest) = if let Some(r) = v.strip_prefix("--") {
        (None, r.replace('-', ""))
    } else {
        let compact = v.replace('-', "");
        if compact.len() != 8 || !digits(&compact) {
            return None;
        }
        (compact[..4].parse::<u64>().ok(), compact[4..].to_owned())
    };
    if rest.len() != 4 || !digits(&rest) {
        return None;
    }
    let month: u64 = rest[..2].parse().ok()?;
    let day: u64 = rest[2..].parse().ok()?;
    if !(1..=12).contains(&month) || !(1..=31).contains(&day) {
        return None;
    }
    let mut date = json!({ "@type": "PartialDate", "month": month, "day": day });
    if let (Some(y), Value::Object(d)) = (year, &mut date) {
        d.insert("year".into(), json!(y));
    }
    Some(date)
}

/// `REV` as a UTC date-time `YYYY-MM-DDTHH:MM:SSZ`.
fn timestamp(value: &str) -> Option<String> {
    let compact: String = value.chars().filter(|c| *c != '-' && *c != ':').collect();
    let (date, time) = compact.split_once('T')?;
    let time = time.strip_suffix('Z')?;
    if date.len() != 8
        || time.len() < 6
        || !(date.chars().chain(time[..6].chars())).all(|c| c.is_ascii_digit())
    {
        return None;
    }
    Some(format!(
        "{}-{}-{}T{}:{}:{}Z",
        &date[..4],
        &date[4..6],
        &date[6..],
        &time[..2],
        &time[2..4],
        &time[4..6]
    ))
}

fn jcard(line: &Line) -> Value {
    let mut params = Map::new();
    if let Some(g) = &line.group {
        params.insert("group".into(), Value::String(g.clone()));
    }
    for (n, values) in &line.params {
        let v = if values.len() == 1 {
            Value::String(values[0].clone())
        } else {
            Value::Array(values.iter().cloned().map(Value::String).collect())
        };
        params.insert(n.to_ascii_lowercase(), v);
    }
    json!([
        line.name.to_ascii_lowercase(),
        params,
        "unknown",
        line.value
    ])
}

const N_KINDS: [&str; 5] = ["surname", "given", "given2", "title", "credential"];
const ADR_KINDS: [&str; 7] = [
    "postOfficeBox",
    "apartment",
    "name",
    "locality",
    "region",
    "postcode",
    "country",
];

/// Reads one card (the first, if the text holds several).
///
/// # Errors
///
/// [`VcardError::NotCard`] when the text holds no card.
pub fn read(text: &str) -> Result<Map<String, Value>, VcardError> {
    let all = lines(text);
    let begin = all
        .iter()
        .position(|l| l.name == "BEGIN" && l.value.eq_ignore_ascii_case("VCARD"))
        .ok_or(VcardError::NotCard)?;
    let end = all[begin..]
        .iter()
        .position(|l| l.name == "END" && l.value.eq_ignore_ascii_case("VCARD"))
        .ok_or(VcardError::NotCard)?
        + begin;
    let body = &all[begin + 1..end];
    let v3 = body
        .iter()
        .any(|l| l.name == "VERSION" && l.value.trim().starts_with('3'));
    let mut card = Map::new();
    card.insert("@type".into(), json!("Card"));
    card.insert("version".into(), json!("1.0"));
    let mut props: Vec<Value> = Vec::new();
    for line in body {
        if !convert(&mut card, line, v3) {
            props.push(jcard(line));
        }
    }
    if !props.is_empty() {
        card.insert("vCardProps".into(), Value::Array(props));
    }
    Ok(card)
}

/// Converts one line into `card`; false when it is not converted (and goes
/// to `vCardProps`).
fn convert(card: &mut Map<String, Value>, line: &Line, v3: bool) -> bool {
    let plain = line.params.is_empty() && line.group.is_none();
    let text = || unescape(&line.value);
    match line.name.as_str() {
        "VERSION" => true,
        "UID" if plain => {
            card.insert("uid".into(), json!(line.value.trim()));
            true
        }
        "PRODID" if plain => {
            card.insert("prodId".into(), json!(text()));
            true
        }
        "KIND" | "X-ADDRESSBOOKSERVER-KIND" if plain && !card.contains_key("kind") => {
            card.insert("kind".into(), json!(line.value.trim().to_ascii_lowercase()));
            true
        }
        "REV" if plain => match timestamp(&line.value) {
            Some(t) => {
                card.insert("updated".into(), json!(t));
                true
            }
            None => false,
        },
        "FN" if !card.get("name").and_then(|n| n.get("full")).is_some() => {
            let extra = entry_base(line, false, &[]);
            let full = text();
            with_name(card, |name| {
                name.insert("full".into(), json!(full));
                if let Some(p) = extra.get("vCardParams") {
                    name.insert("vCardParams.full".into(), p.clone());
                }
            });
            true
        }
        "N" if !card.get("name").and_then(|n| n.get("components")).is_some() => {
            let parts = split_escaped(&line.value, ';');
            let mut components = Vec::new();
            for (i, part) in parts.iter().enumerate() {
                let kind = N_KINDS.get(i).copied().unwrap_or("generation");
                for v in split_escaped(part, ',') {
                    if !v.is_empty() {
                        components.push(json!({ "kind": kind, "value": unescape(&v) }));
                    }
                }
            }
            let extra = entry_base(line, false, &[]);
            let fields = parts.len();
            with_name(card, |name| {
                name.insert("components".into(), Value::Array(components));
                // The number of fields, so that writing back gives the same.
                name.insert("vCardFields".into(), json!(fields));
                if let Some(p) = extra.get("vCardParams") {
                    name.insert("vCardParams".into(), p.clone());
                }
            });
            true
        }
        "NICKNAME" => {
            for v in split_escaped(&line.value, ',') {
                let mut e = entry_base(line, false, &[]);
                e.insert("name".into(), json!(unescape(&v)));
                push_entry(card, "nicknames", "n", line, Value::Object(e));
            }
            true
        }
        "EMAIL" => {
            let mut e = entry_base(line, false, &[]);
            e.insert("address".into(), json!(text()));
            push_entry(card, "emails", "e", line, Value::Object(e));
            true
        }
        "TEL" => {
            let mut e = entry_base(line, true, &[]);
            e.insert("number".into(), json!(text()));
            push_entry(card, "phones", "p", line, Value::Object(e));
            true
        }
        "ADR" => {
            let parts = split_escaped(&line.value, ';');
            let mut components = Vec::new();
            for (i, part) in parts.iter().enumerate() {
                let kind = ADR_KINDS.get(i).copied().unwrap_or("name");
                if !part.is_empty() {
                    components.push(json!({ "kind": kind, "value": unescape(part) }));
                }
            }
            let mut e = entry_base(line, false, &["LABEL"]);
            e.insert("components".into(), Value::Array(components));
            e.insert("vCardFields".into(), json!(parts.len()));
            if let Some(label) = param(line, "LABEL").and_then(<[String]>::first) {
                e.insert("full".into(), json!(unescape(label)));
            }
            push_entry(card, "addresses", "a", line, Value::Object(e));
            true
        }
        "ORG" => {
            let parts = split_escaped(&line.value, ';');
            let mut e = entry_base(line, false, &[]);
            e.insert("name".into(), json!(unescape(&parts[0])));
            if parts.len() > 1 {
                let units: Vec<Value> = parts[1..]
                    .iter()
                    .map(|u| json!({ "name": unescape(u) }))
                    .collect();
                e.insert("units".into(), Value::Array(units));
            }
            push_entry(card, "organizations", "o", line, Value::Object(e));
            true
        }
        "TITLE" | "ROLE" => {
            let mut e = entry_base(line, false, &[]);
            e.insert("name".into(), json!(text()));
            e.insert(
                "kind".into(),
                json!(if line.name == "TITLE" {
                    "title"
                } else {
                    "role"
                }),
            );
            push_entry(card, "titles", "t", line, Value::Object(e));
            true
        }
        "BDAY" | "ANNIVERSARY" => {
            let Some(date) = partial_date(&line.value) else {
                return false;
            };
            let mut e = entry_base(line, false, &["VALUE"]);
            e.insert(
                "kind".into(),
                json!(if line.name == "BDAY" {
                    "birth"
                } else {
                    "wedding"
                }),
            );
            e.insert("date".into(), date);
            push_entry(card, "anniversaries", "k", line, Value::Object(e));
            true
        }
        "NOTE" => {
            let mut e = entry_base(line, false, &[]);
            e.insert("note".into(), json!(text()));
            push_entry(card, "notes", "n", line, Value::Object(e));
            true
        }
        "PHOTO" => {
            let encoding = param(line, "ENCODING").and_then(<[String]>::first);
            let uri = if v3 && encoding.is_some_and(|e| e.eq_ignore_ascii_case("b")) {
                let kind = param(line, "TYPE")
                    .and_then(<[String]>::first)
                    .map_or("jpeg".to_owned(), |t| t.to_ascii_lowercase());
                let kind = kind.strip_prefix("image/").unwrap_or(&kind).to_owned();
                let data: String = line.value.chars().filter(|c| !c.is_whitespace()).collect();
                format!("data:image/{kind};base64,{data}")
            } else {
                line.value.trim().to_owned()
            };
            let consumed: &[&str] = if encoding.is_some() {
                &["ENCODING", "TYPE", "VALUE"]
            } else {
                &["VALUE"]
            };
            let mut e = if encoding.is_some() {
                let mut l = line.clone();
                l.params.retain(|(n, _)| n != "TYPE");
                entry_base(&l, false, consumed)
            } else {
                entry_base(line, false, consumed)
            };
            e.insert("kind".into(), json!("photo"));
            e.insert("uri".into(), json!(uri));
            if let Some(media) = uri
                .strip_prefix("data:")
                .and_then(|r| r.split_once(';'))
                .map(|(t, _)| t.to_ascii_lowercase())
            {
                e.insert("mediaType".into(), json!(media));
            }
            push_entry(card, "media", "m", line, Value::Object(e));
            true
        }
        "URL" => {
            let mut e = entry_base(line, false, &["VALUE"]);
            e.insert("uri".into(), json!(line.value.trim()));
            push_entry(card, "links", "l", line, Value::Object(e));
            true
        }
        "CATEGORIES" if plain => {
            let keywords = card
                .entry("keywords")
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(k) = keywords {
                for v in split_escaped(&line.value, ',') {
                    let v = unescape(&v);
                    if !v.is_empty() {
                        k.insert(v, Value::Bool(true));
                    }
                }
            }
            true
        }
        "MEMBER" if plain => {
            let members = card
                .entry("members")
                .or_insert_with(|| Value::Object(Map::new()));
            if let Value::Object(m) = members {
                m.insert(line.value.trim().to_owned(), Value::Bool(true));
            }
            true
        }
        _ => false,
    }
}

fn with_name(card: &mut Map<String, Value>, f: impl FnOnce(&mut Map<String, Value>)) {
    let name = card
        .entry("name")
        .or_insert_with(|| json!({ "@type": "Name" }));
    if !name.is_object() {
        *name = json!({ "@type": "Name" });
    }
    if let Value::Object(m) = name {
        f(m);
    }
}

// ---- writing -----------------------------------------------------------------

fn obj<'a>(body: &'a Map<String, Value>, key: &str) -> Vec<(&'a String, &'a Map<String, Value>)> {
    let mut v: Vec<(&String, &Map<String, Value>)> = body
        .get(key)
        .and_then(Value::as_object)
        .map(|m| {
            m.iter()
                .filter_map(|(k, v)| Some((k, v.as_object()?)))
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| a.0.cmp(b.0));
    v
}

fn str_of<'a>(m: &'a Map<String, Value>, key: &str) -> Option<&'a str> {
    m.get(key).and_then(Value::as_str)
}

fn param_value(v: &Value) -> String {
    let quote = |s: &str| {
        if s.contains([',', ';', ':', ' ']) {
            format!("\"{s}\"")
        } else {
            s.to_owned()
        }
    };
    match v {
        Value::String(s) => quote(s),
        Value::Array(a) => a
            .iter()
            .filter_map(Value::as_str)
            .map(quote)
            .collect::<Vec<_>>()
            .join(","),
        other => other.to_string(),
    }
}

/// Parameters of a converted entry: `TYPE` from contexts, features and
/// `vCardParams.type`, `PREF`, then the rest of `vCardParams`. Returns the
/// group too.
fn entry_params(e: &Map<String, Value>, extra: &[(&str, String)]) -> (Option<String>, String) {
    let mut types: Vec<String> = Vec::new();
    let keys = |k: &str| -> Vec<String> {
        e.get(k)
            .and_then(Value::as_object)
            .map(|m| {
                m.iter()
                    .filter(|(_, v)| v.as_bool() == Some(true))
                    .map(|(k, _)| k.clone())
                    .collect()
            })
            .unwrap_or_default()
    };
    for c in keys("contexts") {
        types.push(if c == "private" { "home".into() } else { c });
    }
    for f in keys("features") {
        types.push(if f == "mobile" { "cell".into() } else { f });
    }
    let params = e.get("vCardParams").and_then(Value::as_object);
    if let Some(Value::Array(t)) = params.and_then(|p| p.get("type")) {
        types.extend(t.iter().filter_map(Value::as_str).map(str::to_owned));
    }
    let mut out = String::new();
    for (k, v) in extra {
        out.push_str(&format!(";{k}={v}"));
    }
    if !types.is_empty() {
        out.push_str(&format!(";TYPE={}", types.join(",")));
    }
    if let Some(p) = e.get("pref").and_then(Value::as_u64) {
        out.push_str(&format!(";PREF={p}"));
    }
    let mut group = None;
    if let Some(params) = params {
        for (k, v) in params {
            match k.as_str() {
                "type" => {}
                "group" => group = v.as_str().map(str::to_owned),
                _ => out.push_str(&format!(";{}={}", k.to_ascii_uppercase(), param_value(v))),
            }
        }
    }
    (group, out)
}

fn push_line(out: &mut Vec<String>, group: Option<&str>, name: &str, params: &str, value: &str) {
    let mut l = String::new();
    if let Some(g) = group {
        l.push_str(g);
        l.push('.');
    }
    l.push_str(name);
    l.push_str(params);
    l.push(':');
    l.push_str(value);
    out.push(l);
}

/// Folds a line at 75 octets, on character boundaries.
fn fold(line: &str, out: &mut String) {
    let mut width = 0;
    for c in line.chars() {
        let len = c.len_utf8();
        if width + len > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += len;
    }
    out.push_str("\r\n");
}

/// Writes a JSContact card as vCard 4.0.
#[must_use]
pub fn write(card: &Map<String, Value>) -> String {
    let mut lines: Vec<String> = vec!["BEGIN:VCARD".into(), "VERSION:4.0".into()];
    if let Some(p) = str_of(card, "prodId") {
        push_line(&mut lines, None, "PRODID", "", &escape(p));
    }
    if let Some(u) = str_of(card, "uid") {
        push_line(&mut lines, None, "UID", "", u);
    }
    if let Some(k) = str_of(card, "kind") {
        push_line(&mut lines, None, "KIND", "", k);
    }
    let name = card.get("name").and_then(Value::as_object);
    if let Some(name) = name {
        if let Some(full) = str_of(name, "full") {
            let mut e = Map::new();
            if let Some(p) = name.get("vCardParams.full") {
                e.insert("vCardParams".into(), p.clone());
            }
            let (g, p) = entry_params(&e, &[]);
            push_line(&mut lines, g.as_deref(), "FN", &p, &escape(full));
        }
        if let Some(components) = name.get("components").and_then(Value::as_array) {
            let fields = name
                .get("vCardFields")
                .and_then(Value::as_u64)
                .and_then(|n| usize::try_from(n).ok())
                .unwrap_or(5)
                .max(5);
            let mut slots: Vec<Vec<String>> = vec![Vec::new(); fields];
            for c in components.iter().filter_map(Value::as_object) {
                let kind = str_of(c, "kind").unwrap_or("");
                let i = N_KINDS
                    .iter()
                    .position(|k| *k == kind)
                    .unwrap_or(fields - 1);
                if let Some(v) = str_of(c, "value") {
                    slots[i.min(fields - 1)].push(escape(v));
                }
            }
            let mut e = Map::new();
            if let Some(p) = name.get("vCardParams") {
                e.insert("vCardParams".into(), p.clone());
            }
            let (g, p) = entry_params(&e, &[]);
            let value = slots
                .iter()
                .map(|s| s.join(","))
                .collect::<Vec<_>>()
                .join(";");
            push_line(&mut lines, g.as_deref(), "N", &p, &value);
        }
    }
    for (_, e) in obj(card, "nicknames") {
        let (g, p) = entry_params(e, &[]);
        push_line(
            &mut lines,
            g.as_deref(),
            "NICKNAME",
            &p,
            &escape(str_of(e, "name").unwrap_or("")),
        );
    }
    for (_, e) in obj(card, "emails") {
        let (g, p) = entry_params(e, &[]);
        push_line(
            &mut lines,
            g.as_deref(),
            "EMAIL",
            &p,
            &escape(str_of(e, "address").unwrap_or("")),
        );
    }
    for (_, e) in obj(card, "phones") {
        let (g, p) = entry_params(e, &[]);
        push_line(
            &mut lines,
            g.as_deref(),
            "TEL",
            &p,
            str_of(e, "number").unwrap_or(""),
        );
    }
    for (_, e) in obj(card, "addresses") {
        let fields = e
            .get("vCardFields")
            .and_then(Value::as_u64)
            .and_then(|n| usize::try_from(n).ok())
            .unwrap_or(7)
            .max(7);
        let mut slots: Vec<String> = vec![String::new(); fields];
        for c in e
            .get("components")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_object)
        {
            let kind = str_of(c, "kind").unwrap_or("");
            let i = ADR_KINDS.iter().position(|k| *k == kind).unwrap_or(2);
            if let Some(v) = str_of(c, "value") {
                if !slots[i].is_empty() {
                    slots[i].push(',');
                }
                slots[i].push_str(&escape(v));
            }
        }
        let extra: Vec<(&str, String)> = str_of(e, "full")
            .map(|f| {
                vec![(
                    "LABEL",
                    format!("\"{}\"", f.replace('\n', "\\n").replace('"', "'")),
                )]
            })
            .unwrap_or_default();
        let (g, p) = entry_params(e, &extra);
        push_line(&mut lines, g.as_deref(), "ADR", &p, &slots.join(";"));
    }
    for (_, e) in obj(card, "organizations") {
        let mut value = escape(str_of(e, "name").unwrap_or(""));
        for u in e
            .get("units")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
        {
            value.push(';');
            value.push_str(&escape(u.get("name").and_then(Value::as_str).unwrap_or("")));
        }
        let (g, p) = entry_params(e, &[]);
        push_line(&mut lines, g.as_deref(), "ORG", &p, &value);
    }
    for (_, e) in obj(card, "titles") {
        let prop = if str_of(e, "kind") == Some("role") {
            "ROLE"
        } else {
            "TITLE"
        };
        let (g, p) = entry_params(e, &[]);
        push_line(
            &mut lines,
            g.as_deref(),
            prop,
            &p,
            &escape(str_of(e, "name").unwrap_or("")),
        );
    }
    for (_, e) in obj(card, "anniversaries") {
        let Some(date) = e.get("date").and_then(Value::as_object) else {
            continue;
        };
        let n = |k: &str| date.get(k).and_then(Value::as_u64);
        let (Some(m), Some(d)) = (n("month"), n("day")) else {
            continue;
        };
        let value = match n("year") {
            Some(y) => format!("{y:04}{m:02}{d:02}"),
            None => format!("--{m:02}{d:02}"),
        };
        let prop = if str_of(e, "kind") == Some("birth") {
            "BDAY"
        } else {
            "ANNIVERSARY"
        };
        let (g, p) = entry_params(e, &[]);
        push_line(&mut lines, g.as_deref(), prop, &p, &value);
    }
    for (_, e) in obj(card, "notes") {
        let (g, p) = entry_params(e, &[]);
        push_line(
            &mut lines,
            g.as_deref(),
            "NOTE",
            &p,
            &escape(str_of(e, "note").unwrap_or("")),
        );
    }
    for (_, e) in obj(card, "media") {
        let Some(uri) = str_of(e, "uri") else {
            continue;
        };
        let prop = match str_of(e, "kind") {
            Some("logo") => "LOGO",
            Some("sound") => "SOUND",
            _ => "PHOTO",
        };
        let (g, p) = entry_params(e, &[]);
        push_line(&mut lines, g.as_deref(), prop, &p, uri);
    }
    for (_, e) in obj(card, "links") {
        let (g, p) = entry_params(e, &[]);
        push_line(
            &mut lines,
            g.as_deref(),
            "URL",
            &p,
            str_of(e, "uri").unwrap_or(""),
        );
    }
    if let Some(k) = card.get("keywords").and_then(Value::as_object) {
        let words: Vec<String> = k
            .iter()
            .filter(|(_, v)| v.as_bool() == Some(true))
            .map(|(w, _)| escape(w))
            .collect();
        if !words.is_empty() {
            push_line(&mut lines, None, "CATEGORIES", "", &words.join(","));
        }
    }
    if let Some(m) = card.get("members").and_then(Value::as_object) {
        for (uid, v) in m {
            if v.as_bool() == Some(true) {
                push_line(&mut lines, None, "MEMBER", "", uid);
            }
        }
    }
    if let Some(u) = str_of(card, "updated") {
        push_line(&mut lines, None, "REV", "", &u.replace([':', '-'], ""));
    }
    for prop in card
        .get("vCardProps")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
    {
        let Some(a) = prop.as_array() else {
            continue;
        };
        let (Some(name), Some(params), Some(value)) = (
            a.first().and_then(Value::as_str),
            a.get(1).and_then(Value::as_object),
            a.get(3).and_then(Value::as_str),
        ) else {
            continue;
        };
        if name.eq_ignore_ascii_case("version") {
            continue;
        }
        let mut group = None;
        let mut p = String::new();
        for (k, v) in params {
            if k == "group" {
                group = v.as_str();
            } else {
                p.push_str(&format!(";{}={}", k.to_ascii_uppercase(), param_value(v)));
            }
        }
        push_line(&mut lines, group, &name.to_ascii_uppercase(), &p, value);
    }
    lines.push("END:VCARD".into());
    let mut out = String::new();
    for l in &lines {
        fold(l, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_minimal_card_reads_and_writes() {
        let card = read("BEGIN:VCARD\r\nVERSION:4.0\r\nUID:u1\r\nFN:Ann\r\nEMAIL;TYPE=work:ann@example.test\r\nX-FOO;BAR=1:x\\,y\r\nEND:VCARD\r\n").unwrap();
        assert_eq!(card["uid"], "u1");
        assert_eq!(card["name"]["full"], "Ann");
        assert_eq!(card["emails"]["e1"]["address"], "ann@example.test");
        assert_eq!(card["emails"]["e1"]["contexts"]["work"], true);
        assert_eq!(card["vCardProps"][0][0], "x-foo");
        let text = write(&card);
        assert!(text.contains("X-FOO;BAR=1:x\\,y\r\n"), "{text}");
        assert!(
            text.contains("EMAIL;TYPE=work:ann@example.test\r\n"),
            "{text}"
        );
        assert_eq!(read(&text).unwrap(), card);
    }

    #[test]
    fn dates_and_not_a_card() {
        assert_eq!(
            partial_date("--0615"),
            Some(json!({"@type":"PartialDate","month":6,"day":15}))
        );
        assert_eq!(partial_date("1990-04-01").unwrap()["year"], 1990);
        assert_eq!(partial_date("1990"), None);
        assert_eq!(read("hello"), Err(VcardError::NotCard));
        assert_eq!(
            timestamp("2026-12-01T09:00:00Z").as_deref(),
            Some("2026-12-01T09:00:00Z")
        );
        assert_eq!(
            timestamp("20261201T090000Z").as_deref(),
            Some("2026-12-01T09:00:00Z")
        );
    }

    #[test]
    fn long_lines_are_folded_and_unfolded() {
        let long = "a".repeat(200);
        let card = read(&format!(
            "BEGIN:VCARD\r\nVERSION:4.0\r\nNOTE:{long}\r\nEND:VCARD\r\n"
        ))
        .unwrap();
        let text = write(&card);
        assert!(text.lines().all(|l| l.len() <= 75));
        assert_eq!(read(&text).unwrap()["notes"]["n1"]["note"], long);
    }
}
