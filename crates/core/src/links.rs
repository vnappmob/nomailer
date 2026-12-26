//! Suspicious links in message bodies (card ux-101, D97).
//!
//! While a body is sanitized, every web link is classified. A link is
//! suspicious when its text names another site, its host is an IP address
//! or has a punycode label, its address carries a user name, or the
//! message is in Junk. The address of a suspicious link is replaced in the
//! document by [`WARN_HOST`] and an id, so a click reaches the shell, which
//! asks the user before anything opens; [`MessageLink`] keeps the real
//! address for the UI. Design: `docs/02-architecture.md`, "Suspicious
//! links".

use std::collections::HashSet;

use ammonia::url::{Host, Url};

/// The host of the address that stands in for a suspicious link: a name
/// under the reserved top-level domain `.invalid` (RFC 6761), which never
/// resolves, so an unhandled click opens nothing.
pub const WARN_HOST: &str = "nomailer-link.invalid";

/// Links listed per message that do not ask; suspicious ones are always
/// listed.
pub const MAX_LISTED: usize = 1000;

/// Where the message is, by the roles of its mailboxes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Placement {
    /// In a mailbox with the role Junk.
    pub junk: bool,
    /// In a mailbox with the role Sent or Drafts: the user's own mail, where
    /// a differing link text is the user's choice and Junk does not apply.
    pub own: bool,
}

/// Why a link asks before it opens, in the order the warning lists them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkReason {
    /// The address has a user name or password (`user@host`).
    UserInfo,
    /// A word of the link text is an address on another site.
    TextMismatch,
    /// The host is an IPv4 or IPv6 address.
    NumericHost,
    /// A label of the host is punycode (`xn--`).
    Punycode,
    /// The message is in Junk.
    Junk,
}

impl LinkReason {
    /// The name the UI reads.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::UserInfo => "userinfo",
            Self::TextMismatch => "mismatch",
            Self::NumericHost => "numeric",
            Self::Punycode => "punycode",
            Self::Junk => "junk",
        }
    }
}

/// A web link of a message body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MessageLink {
    /// The `href` as the document carries it: the real address, or
    /// [`warn_address`] for a suspicious link.
    pub href: String,
    /// The address the browser opens, serialized by the WHATWG URL parser.
    pub url: String,
    /// The host as people read it (punycode decoded).
    pub host: String,
    /// The host as the browser opens it (ASCII, punycode).
    pub ascii_host: String,
    /// The registrable domain within [`Self::host`], as people read it;
    /// `None` for an IP address or a host without one.
    pub registrable: Option<String>,
    /// The host the link text shows, when it names another site.
    pub shown_host: Option<String>,
    /// The user name (and password) before `@`, decoded.
    pub userinfo: Option<String>,
    /// Why the link asks; empty when it opens straight away.
    pub reasons: Vec<LinkReason>,
}

impl MessageLink {
    /// Whether the link asks before it opens.
    #[must_use]
    pub fn suspicious(&self) -> bool {
        !self.reasons.is_empty()
    }

    /// The id in the document's stand-in address.
    #[must_use]
    pub fn id(&self) -> Option<&str> {
        warning_id(&self.href)
    }
}

/// The stand-in address for the link with `id`.
#[must_use]
pub fn warn_address(id: &str) -> String {
    format!("https://{WARN_HOST}/{id}")
}

/// The id of a stand-in address, or `None` for any other address. Only the
/// exact form [`warn_address`] writes is recognised.
#[must_use]
pub fn warning_id(address: &str) -> Option<&str> {
    let id = address.strip_prefix("https://")?.strip_prefix(WARN_HOST)?;
    let id = id.strip_prefix('/')?;
    (id.len() == 16
        && id
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
    .then_some(id)
}

/// The `href` value of a web link as the document should carry it: the
/// address serialized by the WHATWG URL parser, so that the browser opens
/// exactly the address checked here. `None` when it does not parse, has no
/// host, or names [`WARN_HOST`] (a message may not forge a stand-in).
#[must_use]
pub fn canonical_web_href(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    if host.is_empty() || host.trim_end_matches('.') == WARN_HOST {
        return None;
    }
    Some(url.into())
}

/// Classifies a web link with its text. `None` when `address` is not an
/// `http:` or `https:` address with a host.
#[must_use]
pub fn classify(address: &str, text: &[&str], place: Placement) -> Option<MessageLink> {
    let url = Url::parse(address).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host()?;
    let ascii_host = url.host_str()?.to_owned();
    let numeric = matches!(host, Host::Ipv4(_) | Host::Ipv6(_));
    let key = site_key(&host);
    let mut reasons = Vec::new();
    let userinfo = (!url.username().is_empty() || url.password().is_some()).then(|| {
        // Without characters that do not show: a bidirectional control in
        // the warning's sentence could reorder what it says.
        let mut user = visible(&percent_decode(url.username()));
        if let Some(password) = url.password() {
            user.push(':');
            user.push_str(&visible(&percent_decode(password)));
        }
        user
    });
    if userinfo.is_some() {
        reasons.push(LinkReason::UserInfo);
    }
    let shown_host = if place.own {
        None
    } else {
        text.iter()
            .flat_map(|t| words(t))
            .flat_map(|word| shown_sites(&word))
            .find(|(site, _)| *site != key)
            .map(|(_, shown)| shown)
    };
    if shown_host.is_some() {
        reasons.push(LinkReason::TextMismatch);
    }
    if numeric {
        reasons.push(LinkReason::NumericHost);
    }
    if !numeric && ascii_host.split('.').any(|l| l.starts_with("xn--")) {
        reasons.push(LinkReason::Punycode);
    }
    if place.junk && !place.own {
        reasons.push(LinkReason::Junk);
    }
    let registrable = match host {
        Host::Domain(domain) => registrable(domain).map(|r| domain_to_unicode(&r)),
        Host::Ipv4(_) | Host::Ipv6(_) => None,
    };
    let url_text = String::from(url.clone());
    let href = if reasons.is_empty() {
        url_text.clone()
    } else {
        warn_address(&link_id(&url_text, shown_host.as_deref(), &reasons))
    };
    Some(MessageLink {
        href,
        host: unicode_host(&host),
        ascii_host,
        url: url_text,
        registrable,
        shown_host,
        userinfo,
        reasons,
    })
}

/// 16 hexadecimal digits of an FNV-1a hash of what the warning shows, so
/// the same link gets the same id in every rendering.
fn link_id(url: &str, shown: Option<&str>, reasons: &[LinkReason]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut feed = |bytes: &[u8]| {
        for b in bytes {
            hash ^= u64::from(*b);
            hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    feed(url.as_bytes());
    feed(&[0]);
    feed(shown.unwrap_or_default().as_bytes());
    feed(&[0]);
    for r in reasons {
        feed(r.as_str().as_bytes());
        feed(&[0]);
    }
    format!("{hash:016x}")
}

/// What two hosts are compared by: the registrable domain, the whole host
/// when it has none, or the address of an IP host.
fn site_key<S: AsRef<str>>(host: &Host<S>) -> String {
    match host {
        Host::Domain(d) => {
            let d = d.as_ref().trim_end_matches('.');
            registrable(d).unwrap_or_else(|| d.to_owned())
        }
        Host::Ipv4(a) => a.to_string(),
        Host::Ipv6(a) => a.to_string(),
    }
}

/// The registrable domain of an ASCII host, from the Public Suffix List. A
/// suffix the list does not know counts as one label, so `a.example.test`
/// gives `example.test`.
fn registrable(ascii_host: &str) -> Option<String> {
    let host = ascii_host.trim_end_matches('.');
    psl::domain_str(host).map(str::to_owned)
}

fn unicode_host<S: AsRef<str>>(host: &Host<S>) -> String {
    match host {
        Host::Domain(d) => domain_to_unicode(d.as_ref()),
        Host::Ipv4(a) => a.to_string(),
        Host::Ipv6(a) => format!("[{a}]"),
    }
}

fn domain_to_unicode(ascii: &str) -> String {
    idna::domain_to_unicode(ascii).0
}

/// Whether `c` does not show (Unicode's default-ignorable code points and
/// format characters: zero-width characters, bidirectional controls, the
/// soft hyphen, variation selectors, tags), so it can split or reorder an
/// address in the source without the reader seeing it.
fn ignorable(c: char) -> bool {
    matches!(
        u32::from(c),
        0xad | 0x34f
            | 0x600..=0x605
            | 0x61c
            | 0x6dd
            | 0x70f
            | 0x115f..=0x1160
            | 0x17b4..=0x17b5
            | 0x180b..=0x180f
            | 0x200b..=0x200f
            | 0x202a..=0x202e
            | 0x2060..=0x206f
            | 0x3164
            | 0xfe00..=0xfe0f
            | 0xfeff
            | 0xffa0
            | 0xfff0..=0xfffb
            | 0x110bd
            | 0x1bca0..=0x1bca3
            | 0x1d173..=0x1d17a
            | 0xe0000..=0xe0fff
    )
}

/// Characters that read as the dot of an address.
const DOTS: [char; 6] = [
    '\u{2024}', '\u{fe52}', '\u{ff0e}', '\u{3002}', '\u{ff61}', '\u{2e31}',
];

/// `text` without the characters that do not show, its look-alike dots made
/// plain.
fn visible(text: &str) -> String {
    text.chars()
        .filter(|c| !ignorable(*c))
        .map(|c| if DOTS.contains(&c) { '.' } else { c })
        .collect()
}

/// Whether nothing of `text` shows: it is empty or holds only blanks and characters that do not
/// show. A link on such a text says nothing of where it goes.
#[must_use]
pub fn shows_nothing(text: &str) -> bool {
    // U+2800 is a Braille cell without dots, which is no blank to Unicode.
    text.chars()
        .all(|c| ignorable(c) || c.is_whitespace() || c.is_control() || c == '\u{2800}')
}

/// Punctuation that may surround an address in running text.
const SURROUNDING: &[char] = &[
    '"', '\'', '(', ')', '[', ']', '{', '}', '<', '>', ',', ';', ':', '!', '?', '.', '*', '«', '»',
    '“', '”', '‘', '’', '|',
];

/// The words of a link text, invisible characters removed and surrounding
/// punctuation trimmed. A word that holds punctuation (`Login:paypal.com`)
/// also gives each of its parts.
fn words(text: &str) -> Vec<String> {
    let visible = visible(text);
    let mut out = Vec::new();
    for word in visible.split(char::is_whitespace) {
        let word = word.trim_matches(SURROUNDING);
        if word.is_empty() {
            continue;
        }
        out.push(word.to_owned());
        let inner: Vec<&str> = word
            .split(|c| c != '.' && SURROUNDING.contains(&c))
            .map(|p| p.trim_matches(SURROUNDING))
            .filter(|p| !p.is_empty())
            .collect();
        if inner.len() > 1 {
            out.extend(inner.into_iter().map(str::to_owned));
        }
    }
    out
}

/// The sites a word of link text shows, as (what they are compared by,
/// what the warning shows): see [`text_host`]. A word that only looks like
/// an address (a known suffix after its last dot, but not a host the parser
/// accepts) counts as a site of its own.
fn shown_sites(word: &str) -> Vec<(String, String)> {
    let mut sites = Vec::new();
    let lower = word.to_lowercase();
    let schemed = lower.starts_with("http://") || lower.starts_with("https://");
    // A mail address shows the site after its last `@`; so does an address
    // with hidden text before an `@`.
    let word = if schemed {
        word
    } else {
        word.rsplit('@').next().unwrap_or(word)
    };
    // `https://paypal.com@evil.example/` shows paypal.com.
    let named = schemed
        .then(|| Url::parse(word).ok())
        .flatten()
        .filter(|url| !url.username().is_empty());
    if let Some(url) = named {
        let user = visible(&percent_decode(url.username()));
        sites.extend(shown_sites(&user));
    }
    match text_host(word) {
        Some(host) => sites.push((site_key(&host), unicode_host(&host))),
        None if looks_like_address(word) => sites.push((lower, word.to_owned())),
        None => {}
    }
    sites
}

/// Whether a word that the parser refuses still reads as an address: its
/// last label starts with a suffix the Public Suffix List knows.
fn looks_like_address(word: &str) -> bool {
    let lower = word.to_lowercase();
    let Some((head, last)) = lower.rsplit_once('.') else {
        return false;
    };
    let label: String = last.chars().take_while(|c| c.is_alphabetic()).collect();
    !head.is_empty()
        && label.len() >= 2
        && Url::parse(&format!("http://{word}")).is_err()
        && psl::suffix(format!("x.{label}").as_bytes()).is_some_and(|s| s.is_known())
}

/// The host a word of link text shows, when the word is a web address: it
/// starts with a scheme or `www.`, its host is a dotted IPv4 address or a
/// bracketed IPv6 address, or its last label is a suffix the Public Suffix
/// List knows.
fn text_host(word: &str) -> Option<Host<String>> {
    let lower = word.to_lowercase();
    let schemed = lower.starts_with("http://") || lower.starts_with("https://");
    let url = if schemed {
        Url::parse(word).ok()?
    } else {
        Url::parse(&format!("http://{word}")).ok()?
    };
    let host = url.host()?.to_owned();
    if schemed || lower.starts_with("www.") {
        return Some(host);
    }
    match &host {
        Host::Domain(d) => {
            let d = d.trim_end_matches('.');
            let known = d.contains('.') && psl::suffix(d.as_bytes()).is_some_and(|s| s.is_known());
            known.then_some(host)
        }
        // Only an address written as one: `1.2` parses as an IPv4 address
        // but reads as a number.
        Host::Ipv4(_) => {
            let written = lower.split(['/', ':', '?', '#']).next().unwrap_or_default();
            let parts: Vec<&str> = written.split('.').collect();
            (parts.len() == 4
                && parts
                    .iter()
                    .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())))
            .then_some(host)
        }
        Host::Ipv6(_) => lower.starts_with('[').then_some(host),
    }
}

/// `%XX` escapes decoded; invalid UTF-8 replaced.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            bytes[i],
            bytes.get(i + 1).copied().and_then(hex),
            bytes.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(hi), Some(lo)) => {
                out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

// ---- the document pass ------------------------------------------------------

/// Elements whose start or end shows as a break between words.
const BLOCKS: &[&str] = &[
    "address",
    "article",
    "aside",
    "blockquote",
    "br",
    "center",
    "dd",
    "div",
    "dl",
    "dt",
    "footer",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "header",
    "hr",
    "li",
    "nav",
    "ol",
    "p",
    "pre",
    "section",
    "table",
    "td",
    "th",
    "tr",
    "ul",
];

/// A link whose end tag has not been read yet.
struct Open {
    /// Where its `href` value starts and ends in the output.
    href: Option<(usize, usize, String)>,
    /// Added around an address in the text ([`crate::autolink`]): the text
    /// is the address, so there is nothing to compare.
    added: bool,
    /// Its text with breaks between blocks, and its text as the DOM's
    /// `textContent` reads it. Both are checked: CSS can show blocks inline
    /// or break inline elements.
    spaced: String,
    joined: String,
}

/// Classifies the links of a sanitized body and writes the stand-in address
/// into suspicious ones. `body` must be the serialization of `ammonia`
/// (html5ever): every attribute value is double-quoted with `"` and `&`
/// escaped, text has `&`, `<` and `>` escaped, there are no comments, and
/// no element whose content is raw text is allowed.
pub(crate) fn rewrite(body: &str, place: Placement) -> (String, Vec<MessageLink>) {
    let mut out = String::with_capacity(body.len());
    let mut found = Found::default();
    let mut stack: Vec<Open> = Vec::new();
    let mut rest = body;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            push_text(&mut out, &mut stack, rest);
            break;
        };
        push_text(&mut out, &mut stack, &rest[..lt]);
        rest = &rest[lt..];
        let tag = read_tag(rest);
        let Some(tag) = tag else {
            // Not a tag after all (cannot happen in a serialization); copy
            // the character and go on.
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        let start = out.len();
        let raw = &rest[..tag.len];
        if BLOCKS.contains(&tag.name.as_str()) {
            for open in &mut stack {
                open.spaced.push(' ');
            }
        }
        match (tag.end, tag.name.as_str()) {
            (false, "a") => {
                out.push_str(raw);
                let href = tag
                    .href
                    .map(|(s, e)| (start + s, start + e, decode(&raw[s..e])));
                stack.push(Open {
                    href,
                    added: tag.added,
                    spaced: String::new(),
                    joined: String::new(),
                });
            }
            (false, "area") => {
                out.push_str(raw);
                if let Some((s, e)) = tag.href {
                    let address = decode(&raw[s..e]);
                    let alt = tag.alt.as_deref().map(decode).unwrap_or_default();
                    found.finish(&mut out, (start + s, start + e, address), &[&alt], place);
                }
            }
            (true, "a") => {
                if let Some(open) = stack.pop() {
                    for outer in &mut stack {
                        outer.spaced.push_str(&open.spaced);
                        outer.joined.push_str(&open.joined);
                    }
                    if let Some(href) = open.href {
                        let text = [open.spaced.as_str(), open.joined.as_str()];
                        let text = if open.added { &[][..] } else { &text[..] };
                        found.finish(&mut out, href, text, place);
                    }
                }
                out.push_str(raw);
            }
            (false, "img") => {
                out.push_str(raw);
                // Shown in place of a blocked or missing picture.
                if let (Some(alt), Some(open)) = (&tag.alt, stack.last_mut()) {
                    let alt = format!(" {} ", decode(alt));
                    open.spaced.push_str(&alt);
                    open.joined.push_str(&alt);
                }
            }
            _ => out.push_str(raw),
        }
        rest = &rest[tag.len..];
    }
    (out, found.links)
}

/// A body whose links lead nowhere: every `href` of `a` and `area` removed,
/// the text and other attributes kept. For the composer's read-only frame
/// of an original (card ux-101), where no warning can be shown; what is
/// sent keeps the addresses. `body` is a serialization as for [`rewrite`].
#[must_use]
pub fn inert(body: &str) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        rest = &rest[lt..];
        let Some(tag) = read_tag(rest) else {
            out.push('<');
            rest = &rest[1..];
            continue;
        };
        let raw = &rest[..tag.len];
        match (tag.end, tag.name.as_str(), tag.href) {
            (false, "a" | "area", Some((s, e))) => {
                let attr = raw[..s].trim_end_matches("href=\"").trim_end();
                out.push_str(attr);
                out.push_str(&raw[e + 1..]);
            }
            _ => out.push_str(raw),
        }
        rest = &rest[tag.len..];
    }
    out.push_str(rest);
    out
}

/// The links found so far in a body.
#[derive(Default)]
pub(crate) struct Found {
    links: Vec<MessageLink>,
    hrefs: HashSet<String>,
    listed_plain: usize,
}

impl Found {
    /// Classifies one link and, when it is suspicious, replaces its `href`
    /// value (at `start..end` of `out`, which nothing after it has been
    /// written into but the link's own content) with the stand-in address.
    fn finish(
        &mut self,
        out: &mut String,
        (start, end, address): (usize, usize, String),
        text: &[&str],
        place: Placement,
    ) {
        let Some(link) = classify(&address, text, place) else {
            return;
        };
        if link.suspicious() {
            out.replace_range(start..end, &link.href);
        }
        self.add(link);
    }

    /// Lists a link once, within [`MAX_LISTED`].
    pub(crate) fn add(&mut self, link: MessageLink) {
        if self.hrefs.contains(&link.href) {
            return;
        }
        if !link.suspicious() {
            if self.listed_plain >= MAX_LISTED {
                return;
            }
            self.listed_plain += 1;
        }
        self.hrefs.insert(link.href.clone());
        self.links.push(link);
    }

    pub(crate) fn into_links(self) -> Vec<MessageLink> {
        self.links
    }
}

fn push_text(out: &mut String, stack: &mut [Open], text: &str) {
    out.push_str(text);
    if !stack.is_empty() && !text.is_empty() {
        let decoded = decode(text);
        if let Some(open) = stack.last_mut() {
            open.spaced.push_str(&decoded);
            open.joined.push_str(&decoded);
        }
    }
}

/// A tag of the serialization.
pub(crate) struct Tag {
    pub(crate) name: String,
    pub(crate) end: bool,
    /// Length of the whole tag, `<` to `>`.
    pub(crate) len: usize,
    /// Where the `href` value lies within the tag.
    href: Option<(usize, usize)>,
    alt: Option<String>,
    /// Has [`crate::autolink::MARKER`].
    added: bool,
}

pub(crate) fn read_tag(s: &str) -> Option<Tag> {
    let bytes = s.as_bytes();
    let mut i = 1;
    let end = bytes.get(i) == Some(&b'/');
    if end {
        i += 1;
    }
    let name_start = i;
    while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'-') {
        i += 1;
    }
    if i == name_start {
        return None;
    }
    let name = s[name_start..i].to_ascii_lowercase();
    let mut href = None;
    let mut alt = None;
    let mut added = false;
    loop {
        while i < bytes.len() && (bytes[i].is_ascii_whitespace() || bytes[i] == b'/') {
            i += 1;
        }
        match bytes.get(i) {
            None => return None,
            Some(b'>') => {
                return Some(Tag {
                    name,
                    end,
                    len: i + 1,
                    href,
                    alt,
                    added,
                });
            }
            Some(_) => {}
        }
        let attr_start = i;
        while i < bytes.len()
            && !matches!(bytes[i], b'=' | b'>' | b'/')
            && !bytes[i].is_ascii_whitespace()
        {
            i += 1;
        }
        let attr = s[attr_start..i].to_ascii_lowercase();
        if bytes.get(i) != Some(&b'=') {
            continue;
        }
        i += 1;
        if bytes.get(i) != Some(&b'"') {
            return None;
        }
        i += 1;
        let value_start = i;
        let close = s[i..].find('"')? + i;
        match attr.as_str() {
            "href" => href = Some((value_start, close)),
            "alt" => alt = Some(s[value_start..close].to_owned()),
            crate::autolink::MARKER => added = true,
            _ => {}
        }
        i = close + 1;
    }
}

/// Decodes the character references html5ever's serializer writes.
pub(crate) fn decode(s: &str) -> String {
    if !s.contains('&') {
        return s.to_owned();
    }
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&nbsp;", "\u{a0}")
        .replace("&amp;", "&")
}

#[cfg(test)]
#[path = "links_tests.rs"]
mod tests;
