//! Trackers in received mail (card ux-60, D64).
//!
//! While a message is sanitized, remote images that only exist to report
//! that the message was opened are classified as trackers: tracking pixels
//! (hidden, or with every declared size at most 2 pixels) and images from a
//! short list of known open-tracking addresses. Trackers are removed in every
//! mode, also when the reader allowed the message's images, and reported
//! apart from other blocked remote content.

use std::collections::HashSet;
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

/// The attributes of one `img` that decide whether it is a pixel.
#[derive(Default)]
struct ImageAttributes {
    src: Option<String>,
    width: Option<String>,
    height: Option<String>,
    style: Option<String>,
}

impl ImageAttributes {
    /// Whether the image is hidden by its own style or tiny: it declares a
    /// width or a height and every declared one is at most 2 pixels.
    fn is_pixel(&self) -> bool {
        let mut width = self.width.as_deref().map(pixels);
        let mut height = self.height.as_deref().map(pixels);
        if let Some(style) = &self.style {
            for declaration in style.split(';') {
                let Some((name, value)) = declaration.split_once(':') else {
                    continue;
                };
                let name = name.trim().to_ascii_lowercase();
                let value_lower = value.trim().to_ascii_lowercase();
                let value_lower = value_lower
                    .strip_suffix("!important")
                    .map_or(value_lower.as_str(), str::trim_end);
                match name.as_str() {
                    "display" if value_lower == "none" => return true,
                    "visibility" if value_lower == "hidden" || value_lower == "collapse" => {
                        return true;
                    }
                    "opacity" if value_lower.parse::<f64>().is_ok_and(|o| o <= 0.0) => return true,
                    "width" => width = Some(pixels(value)),
                    "height" => height = Some(pixels(value)),
                    "max-width" if pixels(value).is_some_and(|p| p <= PIXEL_MAX) => {
                        width = Some(pixels(value));
                    }
                    "max-height" if pixels(value).is_some_and(|p| p <= PIXEL_MAX) => {
                        height = Some(pixels(value));
                    }
                    _ => {}
                }
            }
        }
        let declared: Vec<Option<f64>> = [width, height].into_iter().flatten().collect();
        !declared.is_empty()
            && declared
                .iter()
                .all(|size| size.is_some_and(|p| p <= PIXEL_MAX))
    }
}

/// The marker attribute the first pass appends to every `img`, so its
/// filter knows where the attributes of one element end. Its name is not
/// one `ammonia` keeps from the input, so the input cannot supply it.
const END_MARKER: &str = "data-nomailer-end";

/// The remote sources of the message's tracking pixels, trimmed. A first
/// pass of `ammonia` keeps only `img` elements with the attributes that
/// decide; its filter sees the attributes of one element in order, followed
/// by the marker that `ammonia` appends after them.
pub(crate) fn pixel_sources(html: &str) -> HashSet<String> {
    let found = Arc::new(Mutex::new((ImageAttributes::default(), HashSet::new())));
    let in_filter = Arc::clone(&found);
    ammonia::Builder::empty()
        .tags(HashSet::from(["img"]))
        .add_tag_attributes("img", ["src", "width", "height", "style"])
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
                END_MARKER => {
                    let done = std::mem::take(current);
                    if let Some(src) = done.src.as_deref()
                        && is_remote(src)
                        && done.is_pixel()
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
        let mut v: Vec<String> = pixel_sources(html).into_iter().collect();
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
        assert!(pixel_sources(html).is_empty(), "{:?}", pixel_sources(html));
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
