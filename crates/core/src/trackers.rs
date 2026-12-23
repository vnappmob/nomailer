//! Trackers in received mail (card ux-60, D64).
//!
//! While a message is sanitized, remote images that only exist to report
//! that the message was opened are classified as trackers: tracking pixels
//! (hidden, or with every declared size at most 2 pixels) and images from a
//! short list of known open-tracking addresses. Trackers are removed in every
//! mode, also when the reader allowed the message's images, and reported
//! apart from other blocked remote content. An image that a mobile-width
//! media rule of the message's style sheet shows is not a pixel (card
//! ux-105, D101); such an image loads only under the remote-image policy.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

/// The most tracker hosts reported for one message.
pub const MAX_HOSTS: usize = 10;

/// Longest host name kept in a report (the DNS limit).
const MAX_HOST_LEN: usize = 253;

/// Largest width or height, in pixels, of an image classified as a pixel.
const PIXEL_MAX: f64 = 2.0;

/// Known open-tracking addresses: a host (matching it and its subdomains)
/// and, for services that also serve real pictures from the same host, the
/// start of the path. Hand-made from well-known open-tracking hosts of email
/// service providers and sales-tracking tools, because no maintained list
/// with a licence compatible with Apache-2.0 distribution was confirmed.
/// UNVERIFIED: the entries have not been checked against the services
/// (open question in `docs/02-architecture.md`).
pub const KNOWN: &[(&str, Option<&str>)] = &[
    // Mailchimp open pixel.
    ("list-manage.com", Some("/track/open")),
    // Mandrill (Mailchimp transactional) open pixel.
    ("mandrillapp.com", Some("/track/open")),
    // SendGrid open pixel.
    ("sendgrid.net", Some("/wf/open")),
    // Salesforce Marketing Cloud (ExactTarget) open pixel.
    ("exct.net", Some("/open.aspx")),
    // Constant Contact open pixel.
    ("rs6.net", Some("/on.jsp")),
    // Sales and personal email trackers whose hosts serve only tracking.
    ("mailtrack.io", None),
    ("mailfoogae.appspot.com", None),
    ("t.yesware.com", None),
    ("r.superhuman.com", None),
    ("t.sidekickopen01.com", None),
    ("t.sidekickopen02.com", None),
    ("t.sidekickopen03.com", None),
    ("t.signaux.com", None),
    ("track.mixmax.com", None),
    ("email.mixmax.com", None),
    ("pixel.mailtrack.io", None),
    ("app.bananatag.com", None),
    ("bl-1.com", None),
];

/// Trackers removed from one message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackerReport {
    /// References removed (every removed image or `url()` counts).
    pub count: usize,
    /// Their hosts, lower case, deduplicated, in document order, at most
    /// [`MAX_HOSTS`].
    pub hosts: Vec<String>,
    /// The number of different hosts, also beyond [`MAX_HOSTS`].
    pub host_total: usize,
    seen: HashSet<String>,
}

impl TrackerReport {
    /// Records one removed reference to `url`.
    pub fn add(&mut self, url: &str) {
        self.count += 1;
        let Some(host) = host_of(url) else {
            return;
        };
        if self.seen.contains(&host) {
            return;
        }
        self.seen.insert(host.clone());
        self.host_total += 1;
        if self.hosts.len() < MAX_HOSTS {
            self.hosts.push(host);
        }
    }

    /// Adds the references of `other`, after this report's.
    pub fn merge(&mut self, other: TrackerReport) {
        self.count += other.count;
        for host in other.hosts_in_order() {
            if self.seen.insert(host.clone()) {
                self.host_total += 1;
                if self.hosts.len() < MAX_HOSTS {
                    self.hosts.push(host);
                }
            }
        }
    }

    /// Every host seen, the reported ones first; the rest in no set order.
    fn hosts_in_order(self) -> Vec<String> {
        let mut out = self.hosts;
        let mut rest: Vec<String> = self.seen.into_iter().filter(|h| !out.contains(h)).collect();
        rest.sort();
        out.append(&mut rest);
        out
    }
}

/// A report shared by the callbacks of one sanitizer run.
pub(crate) type SharedReport = Arc<Mutex<TrackerReport>>;

pub(crate) fn add_shared(report: &SharedReport, url: &str) {
    report
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .add(url);
}

/// Whether `value` (an attribute value or a CSS address) is a remote
/// address: `http:`, `https:` or protocol-relative.
#[must_use]
pub fn is_remote(value: &str) -> bool {
    let lower = value.trim_start().to_ascii_lowercase();
    lower.starts_with("http://") || lower.starts_with("https://") || lower.starts_with("//")
}

/// Whether a remote address holds a user name or password
/// (`https://user:pw@host/`). No picture of a mail needs one, and the
/// address would hand it to whoever receives a forward (card ux-134, D115).
#[must_use]
pub fn has_user_information(address: &str) -> bool {
    ammonia::url::Url::parse(address.trim())
        .is_ok_and(|u| !u.username().is_empty() || u.password().is_some())
}

/// An `http://` or protocol-relative address over `https://` (D52); an
/// explicit port 80 goes with the scheme it belongs to. `address` may be
/// followed by the rest of a CSS value.
#[must_use]
pub fn upgraded(address: &str) -> Option<String> {
    let lower = address.get(..7).unwrap_or(address).to_ascii_lowercase();
    if lower.starts_with("//") {
        return Some(format!("https:{address}"));
    }
    if lower != "http://" {
        return None;
    }
    let rest = &address[7..];
    let end = rest
        .find(|c: char| "/?#\\\"')".contains(c) || c.is_whitespace())
        .unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    let authority = authority.strip_suffix(":80").unwrap_or(authority);
    Some(format!("https://{authority}{tail}"))
}

/// The host and path of a remote address, both lower case and normalized
/// as a browser would read them; `None` for anything else or an unreadable
/// host. Tabs and line breaks are removed, the host is percent-decoded and
/// its full-width letters and dots are mapped to ASCII, and the path's
/// unreserved characters are decoded and its dot segments resolved (found
/// by the qa review of card ux-60). A host left with other non-ASCII
/// characters (an internationalized name) is unreadable: it cannot match the
/// ASCII list.
fn split(url: &str) -> Option<(String, String)> {
    let cleaned: String = url
        .trim()
        .chars()
        .filter(|c| !matches!(c, '\t' | '\n' | '\r'))
        .collect();
    let lower = cleaned.to_ascii_lowercase();
    let rest = if let Some(r) = lower.strip_prefix("https://") {
        r
    } else if let Some(r) = lower.strip_prefix("http://") {
        r
    } else {
        lower.strip_prefix("//")?
    };
    // A browser reads a backslash as a slash in these schemes.
    let end = rest.find(['/', '?', '#', '\\']).unwrap_or(rest.len());
    let (authority, path) = rest.split_at(end);
    let host = authority.rsplit('@').next().unwrap_or(authority);
    let host = if host.starts_with('[') {
        // An IPv6 literal: up to the closing bracket.
        host.split_inclusive(']').next().unwrap_or(host).to_owned()
    } else {
        let decoded = percent_decode(host, |_| true);
        let mapped: String = decoded
            .chars()
            .map(fold_width)
            .collect::<String>()
            .to_lowercase();
        // A port follows the last colon; full-width colons are mapped above.
        mapped.split(':').next().unwrap_or_default().to_owned()
    };
    let host = host.trim_end_matches('.');
    if host.is_empty()
        || host.len() > MAX_HOST_LEN
        || !host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-._[]:".contains(c))
    {
        return None;
    }
    Some((host.to_owned(), normalize_path(path)))
}

/// Maps the full-width forms of ASCII and the ideographic full stops to
/// ASCII, as IDNA mapping does for host names.
fn fold_width(c: char) -> char {
    match c {
        '\u{3002}' | '\u{FF0E}' | '\u{FF61}' => '.',
        '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
        _ => c,
    }
}

/// Decodes `%XX` escapes whose byte `keep` accepts; others stay escaped.
fn percent_decode(input: &str, keep: impl Fn(u8) -> bool) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok();
            if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok())
                && keep(b)
            {
                out.push(b);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The path of an address (with its query) as a server would match it:
/// backslashes as slashes, unreserved characters decoded, lower case, and
/// `.` and `..` segments resolved.
fn normalize_path(path: &str) -> String {
    let path = path.replace('\\', "/");
    let (path, tail) = match path.find(['?', '#']) {
        Some(at) => path.split_at(at),
        None => (path.as_str(), ""),
    };
    let decoded = percent_decode(path, |b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        .to_ascii_lowercase();
    let mut segments: Vec<&str> = Vec::new();
    let parts: Vec<&str> = decoded.split('/').skip(1).collect();
    let last = parts.len().saturating_sub(1);
    for (i, segment) in parts.iter().enumerate() {
        match *segment {
            "." => {}
            ".." => {
                segments.pop();
            }
            s => segments.push(s),
        }
        if i == last && matches!(*segment, "." | "..") {
            segments.push("");
        }
    }
    let mut out = String::new();
    for segment in segments {
        out.push('/');
        out.push_str(segment);
    }
    out.push_str(tail);
    out
}

/// The host of a remote address, lower case.
#[must_use]
pub fn host_of(url: &str) -> Option<String> {
    split(url).map(|(host, _)| host)
}

/// Whether `url` is a known open-tracking address ([`KNOWN`]).
#[must_use]
pub fn is_known_tracker(url: &str) -> bool {
    let Some((host, path)) = split(url) else {
        return false;
    };
    KNOWN.iter().any(|(domain, prefix)| {
        let host_matches = host == *domain
            || host
                .strip_suffix(domain)
                .is_some_and(|sub| sub.ends_with('.'));
        host_matches && prefix.is_none_or(|p| path.starts_with(p))
    })
}

/// A length in CSS pixels from an attribute or declaration value: digits
/// with an optional fraction and `px`. Anything else (percentages, `auto`,
/// other units) is not known.
fn pixels(value: &str) -> Option<f64> {
    let v = value.trim().to_ascii_lowercase();
    let v = v
        .strip_suffix("!important")
        .map_or(v.as_str(), str::trim_end);
    let v = v.strip_suffix("px").unwrap_or(v).trim_end();
    if v.is_empty() || !v.chars().all(|c| c.is_ascii_digit() || c == '.') {
        return None;
    }
    v.parse().ok()
}

/// How strongly a declaration applies: a normal one, or `!important`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Weight {
    Normal,
    Important,
}

/// A declaration value without its `!important` (also written `! important`),
/// lower case, and its weight.
fn weighed(value: &str) -> (String, Weight) {
    let lower = value.trim().to_ascii_lowercase();
    if let Some(rest) = lower.strip_suffix("important")
        && let Some(rest) = rest.trim_end().strip_suffix('!')
    {
        return (rest.trim_end().to_owned(), Weight::Important);
    }
    (lower, Weight::Normal)
}

/// Removes CSS comments from a `style` attribute, as the browser does
/// before reading it; an unterminated comment ends it.
fn without_comments(style: &str) -> String {
    let mut out = String::with_capacity(style.len());
    let mut rest = style;
    while let Some(start) = rest.find("/*") {
        out.push_str(&rest[..start]);
        match rest[start + 2..].find("*/") {
            Some(end) => rest = &rest[start + 2 + end + 2..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// The size properties that can make an image tiny, in the order of
/// [`ClassReveal::sizes`]; a mobile rule must reset each one that does.
const SIZE_PROPERTIES: [&str; 4] = ["width", "height", "max-width", "max-height"];

/// `display` values that show an image (D101). `contents` is not one: it
/// computes to `none` on an image.
const SHOWING_DISPLAY: &[&str] = &[
    "block",
    "inline",
    "inline-block",
    "table",
    "table-cell",
    "table-row",
    "flex",
    "inline-flex",
    "grid",
    "inline-grid",
    "list-item",
];

/// Whether `value` (lower case, without `!important`) of the size property
/// at `property` gives an image a visible size: more than 2 pixels, a
/// positive percentage, `auto` for `width` and `height`, `none` for the
/// `max-` properties. Anything else, also an invalid value, does not.
fn resets_size(property: usize, value: &str) -> bool {
    if let Some(p) = pixels(value) {
        return p > PIXEL_MAX;
    }
    if let Some(number) = value.strip_suffix('%') {
        return number.parse::<f64>().is_ok_and(|n| n > 0.0);
    }
    if property < 2 {
        value == "auto"
    } else {
        value == "none"
    }
}

/// What the rules of one class do, in the order of the style sheet (card
/// ux-105, D101): the weight of the `display` that shows it, and of each
/// size property set to a visible size, by the mobile rules; a later rule
/// at the top level or in a mobile block that hides it or makes it tiny
/// again at the same or a higher weight takes them back. Hiding by
/// `visibility` or `opacity`, or a tiny size no later mobile rule resets,
/// takes everything back.
#[derive(Debug, Default, Clone, Copy)]
struct ClassReveal {
    display: Option<Weight>,
    sizes: [Option<Weight>; 4],
    /// The weight of each size property set to a tiny value and not reset
    /// since.
    tiny: [Option<Weight>; 4],
    hidden_for_good: bool,
}

impl ClassReveal {
    fn merge(&mut self, other: ClassReveal) {
        self.display = self.display.max(other.display);
        for (slot, size) in self.sizes.iter_mut().zip(other.sizes) {
            *slot = (*slot).max(size);
        }
        for (slot, size) in self.tiny.iter_mut().zip(other.tiny) {
            *slot = (*slot).max(size);
        }
        self.hidden_for_good |= other.hidden_for_good;
    }

    /// Applies one declaration of a rule; `mobile` when the rule is in a
    /// mobile block, so it may show or resize.
    fn apply(&mut self, name: &str, value: &str, weight: Weight, mobile: bool) {
        let takes_back = |slot: &mut Option<Weight>| {
            if slot.is_some_and(|w| w <= weight) {
                *slot = None;
            }
        };
        match name {
            "display" if value == "none" => takes_back(&mut self.display),
            "display" if mobile && SHOWING_DISPLAY.contains(&value) => {
                self.display = self.display.max(Some(weight));
            }
            "visibility" if value != "visible" => self.hidden_for_good = true,
            "opacity" if value.parse::<f64>().map_or(true, |o| o <= 0.0) => {
                self.hidden_for_good = true;
            }
            _ => {
                let Some(at) = SIZE_PROPERTIES.iter().position(|p| *p == name) else {
                    return;
                };
                if mobile && resets_size(at, value) {
                    self.sizes[at] = self.sizes[at].max(Some(weight));
                    takes_back(&mut self.tiny[at]);
                } else if pixels(value).is_some_and(|p| p <= PIXEL_MAX) {
                    // A tiny `max-width` also undoes a `width` reset.
                    self.tiny[at] = self.tiny[at].max(Some(weight));
                    takes_back(&mut self.sizes[at]);
                    if at >= 2 {
                        takes_back(&mut self.sizes[at - 2]);
                    }
                }
            }
        }
    }
}

/// The classes that a rule inside a mobile-width media block of the
/// message's style sheet shows or resizes (card ux-105, D101). A mobile
/// block is an `@media` whose condition has a `max-width` or
/// `max-device-width` of more than 2 pixels and neither `not` nor `print`;
/// only single-class selectors (`.name` or `img.name`) count.
#[derive(Debug, Default)]
pub(crate) struct MobileReveals {
    classes: HashMap<String, ClassReveal>,
}

impl MobileReveals {
    /// The strongest reveal among `classes`; none when one of them is
    /// hidden for good.
    fn combined<'a>(&self, classes: impl Iterator<Item = &'a str>) -> ClassReveal {
        let mut out = ClassReveal::default();
        for class in classes {
            if let Some(one) = self.classes.get(class) {
                out.merge(*one);
            }
        }
        // A class that stays hidden, or tiny by a rule, shows nothing.
        if out.hidden_for_good || out.tiny.iter().any(Option::is_some) {
            return ClassReveal::default();
        }
        out
    }

    /// Applies a rule at the top level (`mobile` false) or in a mobile
    /// block, in style sheet order.
    fn add_rule(&mut self, selectors: &str, declarations: &str, mobile: bool) {
        let scope = format!(".{} ", crate::css::SCOPE_CLASS);
        let classes: Vec<&str> = top_level_list(selectors)
            .into_iter()
            .filter_map(|one| single_class(one.trim().strip_prefix(scope.as_str())?))
            .collect();
        if classes.is_empty() {
            return;
        }
        for declaration in declarations.split(';') {
            let Some((name, value)) = declaration.split_once(':') else {
                continue;
            };
            let name = name.trim().to_ascii_lowercase();
            let (value, weight) = weighed(value);
            for class in &classes {
                self.classes
                    .entry((*class).to_owned())
                    .or_default()
                    .apply(&name, &value, weight, mobile);
            }
        }
    }
}

/// The items of a selector list, split at commas outside brackets and
/// parentheses (`:not(.a, .b)` is one item).
fn top_level_list(selectors: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut start = 0;
    for (at, c) in selectors.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push(&selectors[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    items.push(&selectors[start..]);
    items
}

/// The class of a compound selector that is `.name` or `img.name`.
fn single_class(compound: &str) -> Option<&str> {
    let compound = match compound.get(..3) {
        Some(tag) if tag.eq_ignore_ascii_case("img") => &compound[3..],
        _ => compound,
    };
    let class = compound.strip_prefix('.')?;
    (!class.is_empty()
        && class
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_'))
    .then_some(class)
}

/// Whether a media condition (lower case) is a mobile-width one: it has no
/// `not` and no `print`, and a `max-width` or `max-device-width` of more
/// than 2 pixels.
fn is_mobile_query(query: &str) -> bool {
    let words: Vec<&str> = query
        .split(|c: char| !(c.is_ascii_alphanumeric() || c == '-'))
        .collect();
    if words.iter().any(|w| matches!(*w, "not" | "print")) {
        return false;
    }
    ["max-width:", "max-device-width:"].iter().any(|feature| {
        query.match_indices(feature).any(|(at, _)| {
            let value = &query[at + feature.len()..];
            let value = &value[..value.find(')').unwrap_or(value.len())];
            pixels(value).is_some_and(|p| p > PIXEL_MAX)
        })
    })
}

/// Reads the mobile reveals from a style sheet written by
/// [`crate::css::sanitize_style_sheet_reporting`], never a raw one: that
/// output is a flat list of `selectors{declarations}` and
/// `@media query{...}` with no brace anywhere else, so a brace always
/// starts or ends a block. Anything else stops the reading, which only
/// drops reveals. Rules are applied in order: top-level rules and rules in
/// mobile blocks can take a reveal back; rules in other media blocks are
/// ignored.
pub(crate) fn mobile_reveals(sheet: &str) -> MobileReveals {
    let mut reveals = MobileReveals::default();
    let mut rest = sheet;
    while !rest.is_empty() {
        let Some(after) = rest.strip_prefix("@media ") else {
            let (Some(open), Some(close)) = (rest.find('{'), rest.find('}')) else {
                break;
            };
            if close < open {
                break;
            }
            reveals.add_rule(&rest[..open], &rest[open + 1..close], false);
            rest = &rest[close + 1..];
            continue;
        };
        let Some(open) = after.find('{') else {
            break;
        };
        let mobile = is_mobile_query(&after[..open].to_ascii_lowercase());
        let mut inner = &after[open + 1..];
        loop {
            if let Some(next) = inner.strip_prefix('}') {
                inner = next;
                break;
            }
            let (Some(open), Some(close)) = (inner.find('{'), inner.find('}')) else {
                return reveals;
            };
            if close < open {
                return reveals;
            }
            if mobile {
                reveals.add_rule(&inner[..open], &inner[open + 1..close], true);
            }
            inner = &inner[close + 1..];
        }
        rest = inner;
    }
    reveals
}

/// Where a size of an image comes from: an attribute (a presentational
/// hint, below every style sheet rule) or its `style`, with a weight.
#[derive(Debug, Clone, Copy)]
enum Origin {
    Attribute,
    Style(Weight),
}

/// One declared size of an image: the index of its property in
/// [`SIZE_PROPERTIES`], its origin and its value in pixels when known.
#[derive(Debug, Clone, Copy)]
struct Size {
    property: usize,
    origin: Origin,
    value: Option<f64>,
}

/// Whether a style sheet declaration of weight `rule` wins over a
/// declaration from `origin`: any rule wins over an attribute, an
/// `!important` rule over a normal inline declaration, and nothing over an
/// inline `!important` one.
fn overrides(rule: Option<Weight>, origin: Origin) -> bool {
    match (rule, origin) {
        (None, _) | (_, Origin::Style(Weight::Important)) => false,
        (Some(_), Origin::Attribute) => true,
        (Some(rule), Origin::Style(Weight::Normal)) => rule == Weight::Important,
    }
}

/// The attributes of one `img` that decide whether it is a pixel.
#[derive(Default)]
struct ImageAttributes {
    src: Option<String>,
    width: Option<String>,
    height: Option<String>,
    style: Option<String>,
    class: Option<String>,
}

impl ImageAttributes {
    /// Whether the image is hidden by its own style or tiny: it declares a
    /// width or a height and every declared one is at most 2 pixels.
    ///
    /// Since D101 (card ux-105), an image hidden by `display:none` or tiny
    /// is not a pixel when the mobile rules of its classes show it and, if
    /// it is tiny, reset every size property that makes it tiny, each
    /// strongly enough to win over the image's own declaration. Hiding by
    /// `visibility` or `opacity` is never undone.
    fn is_pixel(&self, reveals: &MobileReveals) -> bool {
        // `width` and `height`: the attribute, replaced by the style's.
        let mut width = self.width.as_deref().map(|v| Size {
            property: 0,
            origin: Origin::Attribute,
            value: pixels(v),
        });
        let mut height = self.height.as_deref().map(|v| Size {
            property: 1,
            origin: Origin::Attribute,
            value: pixels(v),
        });
        let mut hidden: Option<Weight> = None;
        if let Some(style) = &self.style {
            for declaration in without_comments(style).split(';') {
                let Some((name, value)) = declaration.split_once(':') else {
                    continue;
                };
                let name = name.trim().to_ascii_lowercase();
                let (value_lower, weight) = weighed(value);
                let origin = Origin::Style(weight);
                let size = |property| Size {
                    property,
                    origin,
                    value: pixels(value),
                };
                match name.as_str() {
                    "display" if value_lower == "none" => hidden = hidden.max(Some(weight)),
                    "visibility" if value_lower == "hidden" || value_lower == "collapse" => {
                        return true;
                    }
                    "opacity" if value_lower.parse::<f64>().is_ok_and(|o| o <= 0.0) => return true,
                    "width" => width = Some(size(0)),
                    "height" => height = Some(size(1)),
                    "max-width" if pixels(value).is_some_and(|p| p <= PIXEL_MAX) => {
                        width = Some(size(2));
                    }
                    "max-height" if pixels(value).is_some_and(|p| p <= PIXEL_MAX) => {
                        height = Some(size(3));
                    }
                    _ => {}
                }
            }
        }
        let declared: Vec<Size> = [width, height].into_iter().flatten().collect();
        let tiny = !declared.is_empty()
            && declared
                .iter()
                .all(|size| size.value.is_some_and(|p| p <= PIXEL_MAX));
        if hidden.is_none() && !tiny {
            return false;
        }
        let reveal = reveals.combined(
            self.class
                .as_deref()
                .unwrap_or_default()
                .split_ascii_whitespace(),
        );
        // A mobile rule must set some `display` even for an image that is
        // only tiny, and win over an inline `display:none` (D101).
        let shown = match hidden {
            Some(weight) => overrides(reveal.display, Origin::Style(weight)),
            None => reveal.display.is_some(),
        };
        let resized = !tiny
            || declared
                .iter()
                .all(|size| overrides(reveal.sizes[size.property], size.origin));
        !(shown && resized)
    }
}

/// The marker attribute the first pass appends to every `img`, so its
/// filter knows where the attributes of one element end. Its name is not
/// one `ammonia` keeps from the input, so the input cannot supply it.
const END_MARKER: &str = "data-nomailer-end";

/// The remote sources of the message's tracking pixels, trimmed. A first
/// pass of `ammonia` keeps only `img` elements with the attributes that
/// decide; its filter sees the attributes of one element in order, followed
/// by the marker that `ammonia` appends after them. `reveals` holds the
/// mobile rules of the message's sanitized style sheet (D101).
pub(crate) fn pixel_sources(html: &str, reveals: MobileReveals) -> HashSet<String> {
    let found = Arc::new(Mutex::new((ImageAttributes::default(), HashSet::new())));
    let in_filter = Arc::clone(&found);
    ammonia::Builder::empty()
        .tags(HashSet::from(["img"]))
        .add_tag_attributes("img", ["src", "width", "height", "style", "class"])
        .set_tag_attribute_value("img", END_MARKER, "1")
        .url_relative(ammonia::UrlRelative::PassThrough)
        .url_schemes(HashSet::from(["http", "https"]))
        .attribute_filter(move |element, attribute, value| {
            if element != "img" {
                return None;
            }
            let mut guard = in_filter.lock().unwrap_or_else(PoisonError::into_inner);
            let (current, sources) = &mut *guard;
            match attribute {
                "src" => current.src = Some(value.to_owned()),
                "width" => current.width = Some(value.to_owned()),
                "height" => current.height = Some(value.to_owned()),
                "style" => current.style = Some(value.to_owned()),
                "class" => current.class = Some(value.to_owned()),
                END_MARKER => {
                    let done = std::mem::take(current);
                    if let Some(src) = done.src.as_deref()
                        && is_remote(src)
                        && done.is_pixel(&reveals)
                    {
                        sources.insert(src.trim().to_owned());
                    }
                }
                _ => {}
            }
            None
        })
        .clean(html);
    let mut guard = found.lock().unwrap_or_else(PoisonError::into_inner);
    std::mem::take(&mut guard.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pixels_of(html: &str) -> Vec<String> {
        pixels_with_sheet(html, "")
    }

    /// The pixels of `html` with `sheet` as the message's raw style sheet,
    /// sanitized as the caller does before the tracker pass.
    fn pixels_with_sheet(html: &str, sheet: &str) -> Vec<String> {
        let (clean, _, _) = crate::css::sanitize_style_sheet_reporting(sheet, false);
        let mut v: Vec<String> = pixel_sources(html, mobile_reveals(&clean))
            .into_iter()
            .collect();
        v.sort();
        v
    }

    #[test]
    fn pixels_are_found_by_size_and_hiding() {
        let html = "<p>Hi</p>\
            <img src=\"https://a.example.test/1.gif\" width=\"1\" height=\"1\">\
            <img width=1 src='https://b.example.test/2.gif'>\
            <img src=\"https://c.example.test/3.gif\" style=\"width:1px;height:1px\">\
            <img src=\"https://d.example.test/4.gif\" style=\"display: none\">\
            <img src=\"//e.example.test/5.gif\" style=\"visibility:hidden\" width=600>\
            <img src=\"http://f.example.test/6.gif\" style=\"opacity:0\">\
            <img src=\"https://g.example.test/7.gif\" height=\"0\" width=\"0px\">\
            <img src=\"https://h.example.test/8.gif\" style=\"max-width:1px\" width=600>";
        assert_eq!(
            pixels_of(html),
            vec![
                "//e.example.test/5.gif",
                "http://f.example.test/6.gif",
                "https://a.example.test/1.gif",
                "https://b.example.test/2.gif",
                "https://c.example.test/3.gif",
                "https://d.example.test/4.gif",
                "https://g.example.test/7.gif",
                "https://h.example.test/8.gif",
            ]
        );
    }

    #[test]
    fn normal_images_are_not_pixels() {
        let html = "<img src=\"https://a.example.test/banner.png\" width=\"600\" height=\"200\">\
            <img src=\"https://a.example.test/rule.png\" width=\"600\" height=\"1\">\
            <img src=\"https://a.example.test/nosize.png\">\
            <img src=\"https://a.example.test/pct.png\" width=\"1%\">\
            <img src=\"https://a.example.test/css.png\" width=\"1\" style=\"width:300px\">\
            <img src=\"https://a.example.test/auto.png\" width=\"auto\" height=\"auto\">\
            <img src=\"data:image/gif;base64,R0lGODlhAQABAAAAACw=\" width=\"1\" height=\"1\">\
            <img src=\"cid:x@example.test\" width=\"1\" height=\"1\">";
        assert!(pixels_of(html).is_empty(), "{:?}", pixels_of(html));
    }

    /// The mobile-only pattern of email templates (card ux-105, D101): an
    /// image hidden by its own style, sometimes with `width="0"`, shown by a
    /// rule for one of its classes inside a `max-width` media block.
    const MOBILE_SHEET: &str = "@media screen and (max-width:480px) {\
        .em_mobile { display: block !important; }\
        .em_wrapper { width: 100% !important; height: auto !important; }\
        }";

    #[test]
    fn mobile_only_images_are_not_pixels() {
        let html = "<img class=\"em_mobile em_wrapper\" src=\"https://images.example.test/m1.png\" \
                style=\"display: none; outline: 0 !important\" width=\"0\" alt=\"m1\">\
            <img class=\"em_mobile\" src=\"https://images.example.test/m2.png\" \
                style=\"max-width: 640px; display: none; width: 100%\" width=\"100%\">\
            <img class=\"x em_mobile\" src=\"https://images.example.test/m3.png\" style=\"display:none\">";
        assert!(
            pixels_with_sheet(html, MOBILE_SHEET).is_empty(),
            "{:?}",
            pixels_with_sheet(html, MOBILE_SHEET)
        );
        // The same images are pixels without the style sheet.
        assert_eq!(pixels_of(html).len(), 3);
    }

    #[test]
    fn hidden_images_without_a_mobile_rule_are_still_pixels() {
        let html = "<img class=\"em_mobile\" src=\"https://a.example.test/1.gif\" style=\"display:none\">\
            <img class=\"other\" src=\"https://a.example.test/2.gif\" style=\"display:none\">\
            <img src=\"https://a.example.test/3.gif\" style=\"display:none\">";
        // No style sheet, a sheet for another class, a rule outside media.
        assert_eq!(pixels_of(html).len(), 3);
        assert_eq!(pixels_with_sheet(html, MOBILE_SHEET).len(), 2);
        assert_eq!(
            pixels_with_sheet(html, ".other{display:block !important}").len(),
            3
        );
        // A rule that keeps it hidden, or hides it, does not count.
        assert_eq!(
            pixels_with_sheet(
                html,
                "@media (max-width:480px){.other{display:none !important}}"
            )
            .len(),
            3
        );
    }

    #[test]
    fn min_width_media_rules_do_not_count() {
        let html =
            "<img class=\"em_mobile\" src=\"https://a.example.test/1.gif\" style=\"display:none\">";
        for sheet in [
            "@media screen and (min-width:600px){.em_mobile{display:block !important}}",
            "@media screen{.em_mobile{display:block !important}}",
            "@media (prefers-color-scheme: dark){.em_mobile{display:block !important}}",
        ] {
            assert_eq!(pixels_with_sheet(html, sheet).len(), 1, "{sheet}");
        }
    }

    #[test]
    fn tiny_images_whose_size_is_never_reset_are_still_pixels() {
        let html = "<img class=\"m\" src=\"https://a.example.test/1.gif\" width=\"1\" height=\"1\" style=\"display:none\">\
            <img class=\"m\" src=\"https://a.example.test/2.gif\" width=\"0\">";
        for sheet in [
            // Shown, never resized.
            "@media (max-width:480px){.m{display:block !important}}",
            // Resized to another tiny size.
            "@media (max-width:480px){.m{display:block !important;width:1px !important;height:1px !important}}",
            // Resized outside the media block.
            ".m{width:100% !important;height:auto !important}\
             @media (max-width:480px){.m{display:block !important}}",
            // Only one of two tiny dimensions reset.
            "@media (max-width:480px){.m{display:block !important;width:100% !important}}",
        ] {
            assert!(
                pixels_with_sheet(html, sheet).contains(&"https://a.example.test/1.gif".to_owned()),
                "{sheet}"
            );
        }
        // Resized in the media block: no longer pixels.
        assert!(
            pixels_with_sheet(
                html,
                "@media (max-width:480px){.m{display:block !important;width:100% !important;height:auto !important}}"
            )
            .is_empty()
        );
    }

    #[test]
    fn inline_important_hiding_cannot_be_undone_by_the_sheet() {
        // An inline `!important` declaration wins over every style sheet
        // rule, and a normal one over a normal rule: the image never shows.
        let html = "<img class=\"m\" src=\"https://a.example.test/1.gif\" style=\"display:none !important\">\
            <img class=\"m\" src=\"https://a.example.test/2.gif\" style=\"display:none\">\
            <img class=\"m\" src=\"https://a.example.test/3.gif\" style=\"visibility:hidden\">\
            <img class=\"m\" src=\"https://a.example.test/4.gif\" style=\"opacity:0\">";
        assert_eq!(
            pixels_with_sheet(html, "@media (max-width:480px){.m{display:block}}").len(),
            4
        );
        assert_eq!(
            pixels_with_sheet(
                html,
                "@media (max-width:480px){.m{display:block !important}}"
            ),
            vec![
                "https://a.example.test/1.gif",
                "https://a.example.test/3.gif",
                "https://a.example.test/4.gif",
            ]
        );
    }

    #[test]
    fn only_single_class_selectors_count() {
        let html = "<img class=\"m\" src=\"https://a.example.test/1.gif\" style=\"display:none\">";
        for sheet in [
            "@media (max-width:480px){td .m{display:block !important}}",
            "@media (max-width:480px){.m.n{display:block !important}}",
            "@media (max-width:480px){.m:hover{display:block !important}}",
            "@media (max-width:480px){#m{display:block !important}}",
            "@media (max-width:480px){:is(.x, .m){display:block !important}}",
        ] {
            assert_eq!(pixels_with_sheet(html, sheet).len(), 1, "{sheet}");
        }
        for sheet in [
            "@media (max-width:480px){img.m{display:block !important}}",
            "@media (max-width:480px){.x, .m{display:block !important}}",
            "@media only screen and (max-device-width:480px){.m{display:block !important}}",
        ] {
            assert!(pixels_with_sheet(html, sheet).is_empty(), "{sheet}");
        }
    }

    #[test]
    fn later_rules_take_a_reveal_back() {
        // Found by the qa review of card ux-105: only the cascade's result
        // counts, not the strongest rule seen.
        let html = "<img class=\"m\" src=\"https://a.example.test/1.gif\" style=\"display:none\">";
        let sized = "<img class=\"m n\" src=\"https://a.example.test/2.gif\" width=\"1\" style=\"display:none\">";
        for (img, sheet) in [
            (
                html,
                "@media (max-width:480px){.m{display:block !important}.m{display:none !important}}",
            ),
            (
                html,
                "@media (max-width:480px){.m{display:block !important}}.m{display:none !important}",
            ),
            (
                html,
                "@media (max-width:480px){.m{display:block !important;opacity:0 !important}}",
            ),
            (
                html,
                "@media (max-width:480px){.m{display:block !important;visibility:hidden}}",
            ),
            (
                html,
                ".m{opacity:0}@media (max-width:480px){.m{display:block !important}}",
            ),
            (
                sized,
                "@media (max-width:480px){.m{display:block !important;width:100% !important;max-width:0 !important}}",
            ),
            (
                sized,
                "@media (max-width:480px){.m{display:block !important;width:100% !important}.n{width:1px !important}}",
            ),
        ] {
            assert_eq!(pixels_with_sheet(img, sheet).len(), 1, "{sheet}");
        }
        // A desktop default before the mobile block, or a weaker hide
        // after it, does not take it back.
        for sheet in [
            ".m{display:none}@media (max-width:480px){.m{display:block !important}}",
            "@media (max-width:480px){.m{display:block !important}}.m{display:none}",
            "@media (max-width:480px){.m{display:block !important}}@media (min-width:481px){.m{display:none !important}}",
        ] {
            assert!(pixels_with_sheet(html, sheet).is_empty(), "{sheet}");
        }
    }

    #[test]
    fn values_that_do_not_show_an_image_do_not_count() {
        let html = "<img class=\"m\" src=\"https://a.example.test/1.gif\" width=\"1\" style=\"display:none\">";
        for rule in [
            "display:contents !important;width:100% !important",
            "display:x !important;width:100% !important",
            "display:block !important;width:x !important",
            "display:block !important;width:0 !important",
            "display:block !important;width:-5% !important",
        ] {
            let sheet = format!("@media (max-width:480px){{.m{{{rule}}}}}");
            assert_eq!(pixels_with_sheet(html, &sheet).len(), 1, "{rule}");
        }
        for rule in [
            "display:block !important;width:100% !important",
            "display:inline-block !important;width:300px !important",
            "display:table !important;width:auto !important",
        ] {
            let sheet = format!("@media (max-width:480px){{.m{{{rule}}}}}");
            assert!(pixels_with_sheet(html, &sheet).is_empty(), "{rule}");
        }
    }

    #[test]
    fn only_mobile_width_conditions_count() {
        let html = "<img class=\"m\" src=\"https://a.example.test/1.gif\" style=\"display:none\">";
        for query in [
            "not all and (max-width:480px)",
            "print and (max-width:480px)",
            "(max-width:0)",
            "(max-width:2px)",
            "(max-width:30em)",
        ] {
            let sheet = format!("@media {query}{{.m{{display:block !important}}}}");
            assert_eq!(pixels_with_sheet(html, &sheet).len(), 1, "{query}");
        }
        let sheet = "@media only screen and (min-width:300px) and (max-width:599px){.m{display:block !important}}";
        assert!(pixels_with_sheet(html, sheet).is_empty());
    }

    #[test]
    fn selector_lists_split_only_at_the_top_level() {
        let html = "<img class=\"m\" src=\"https://a.example.test/1.gif\" style=\"display:none\">";
        for selectors in [":not(.x, .m, .y)", ".q[x=a, .m, b]"] {
            let sheet =
                format!("@media (max-width:480px){{{selectors}{{display:block !important}}}}");
            assert_eq!(pixels_with_sheet(html, &sheet).len(), 1, "{selectors}");
        }
    }

    #[test]
    fn inline_hiding_is_read_as_the_browser_reads_it() {
        // `! important` with a space, and comments, found by the qa review.
        let sheet = "@media (max-width:480px){.m{display:block !important}}";
        for style in [
            "display:none ! important",
            "display:none;display:none ! important",
            "display:/**/none",
        ] {
            let html =
                format!("<img class=\"m\" src=\"https://a.example.test/1.gif\" style=\"{style}\">");
            assert_eq!(pixels_of(&html).len(), 1, "{style}");
            if style.contains("important") {
                assert_eq!(pixels_with_sheet(&html, sheet).len(), 1, "{style}");
            }
        }
    }

    #[test]
    fn mobile_rules_do_not_exempt_known_trackers() {
        // The tracker list is checked apart from pixels; this only checks
        // the pixel side does not mark it as one, as the caller removes it
        // by the list either way (see `message` tests).
        let html =
            "<img class=\"em_mobile\" src=\"https://mailtrack.io/t.png\" style=\"display:none\">";
        assert!(pixels_with_sheet(html, MOBILE_SHEET).is_empty());
        assert!(is_known_tracker("https://mailtrack.io/t.png"));
    }

    #[test]
    fn attributes_of_neighbouring_images_do_not_mix() {
        // The size of the first image must not leak to the second.
        let html = "<img width=1 height=1 src=\"https://a.example.test/p.gif\">\
            <img src=\"https://a.example.test/big.png\">\
            <img src=\"https://a.example.test/q.gif\"><img width=1 height=1>";
        assert_eq!(pixels_of(html), vec!["https://a.example.test/p.gif"]);
    }

    #[test]
    fn the_marker_cannot_be_supplied_by_the_input() {
        // A forged marker on an image before the size attributes would
        // close the element early and attach its size to nothing.
        let html =
            "<img src=\"https://a.example.test/p.gif\" data-nomailer-end=\"1\" width=1 height=1>";
        assert_eq!(pixels_of(html), vec!["https://a.example.test/p.gif"]);
    }

    #[test]
    fn known_trackers_match_host_domain_and_path() {
        for url in [
            "https://mailtrack.io/trace/mail/abc.png",
            "https://pixel.MAILTRACK.io/x",
            "HTTP://t.yesware.com/t/abc/open.gif",
            "//r.superhuman.com/abc.gif",
            "https://user@mailfoogae.appspot.com:443/t?sender=x",
            "https://example.us1.list-manage.com/track/open.php?u=1",
            "https://u123.ct.sendgrid.net/wf/open?upn=abc",
            "https://mandrillapp.com/track/open.php?u=1",
            "https://mailtrack.io.\\x",
            // Normalized by browsers (qa review of ux-60).
            "https://mail\ntrack.io/x.png",
            "https://mail\ttrack.io/x.png",
            "https://mailtrack%2eio/x.png",
            "https://mailtrack%2Eio/x.png",
            "https://mailtrack\u{3002}io/x.png",
            "https://\u{FF4D}ailtrack.io/x.png",
            "https://u1.ct.sendgrid.net/x/../wf/open?a=1",
            "https://u1.ct.sendgrid.net/wf/%6fpen?a=1",
            "https://u1.ct.sendgrid.net/./wf/./open",
            "https://u1.ct.sendgrid.net/wf\\open",
        ] {
            assert!(is_known_tracker(url), "{url}");
        }
        for url in [
            // Real pictures of the same ESP hosts.
            "https://example.us1.list-manage.com/images/logo.png",
            "https://u123.ct.sendgrid.net/ls/click?upn=abc",
            // Look-alike hosts.
            "https://notmailtrack.io/x.png",
            "https://mailtrack.io.example.test/x.png",
            "https://example.test/mailtrack.io/x.png",
            "https://example.test/?u=https://mailtrack.io/x",
            "data:image/gif;base64,R0lGODlhAQABAAAAACw=",
            "cid:mailtrack.io",
            "https://u1.ct.sendgrid.net/wf/x/../../ls/open",
            "https://u1.ct.sendgrid.net/ls/click?next=/wf/open",
        ] {
            assert!(!is_known_tracker(url), "{url}");
        }
    }

    #[test]
    fn hosts_are_read_safely() {
        assert_eq!(
            host_of("https://A.Example.TEST:8443/x").as_deref(),
            Some("a.example.test")
        );
        assert_eq!(
            host_of("//user:pw@b.example.test/x").as_deref(),
            Some("b.example.test")
        );
        assert_eq!(
            host_of("https://c.example.test.?x").as_deref(),
            Some("c.example.test")
        );
        assert_eq!(host_of("https://[::1]:80/x").as_deref(), Some("[::1]"));
        assert_eq!(host_of("https:///x"), None);
        assert_eq!(host_of("https://<b>/x"), None);
        assert_eq!(host_of("mailto:a@example.test"), None);
    }

    #[test]
    fn reports_count_every_reference_and_cap_hosts() {
        let mut report = TrackerReport::default();
        for i in 0..15 {
            report.add(&format!("https://t{i}.example.test/p.gif"));
            report.add(&format!("https://T{i}.example.test/q.gif"));
        }
        report.add("https:///nohost");
        assert_eq!(report.count, 31);
        assert_eq!(report.hosts.len(), MAX_HOSTS);
        assert_eq!(report.hosts[0], "t0.example.test");
        assert_eq!(report.host_total, 15);

        let mut first = TrackerReport::default();
        first.add("https://a.example.test/1");
        let mut second = TrackerReport::default();
        second.add("https://a.example.test/2");
        second.add("https://b.example.test/3");
        first.merge(second);
        assert_eq!(first.count, 3);
        assert_eq!(first.hosts, vec!["a.example.test", "b.example.test"]);
        assert_eq!(first.host_total, 2);
    }
}
