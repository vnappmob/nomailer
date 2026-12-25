//! Web and email addresses written as plain text become links (card ux-140,
//! D118).
//!
//! [`find`] reads text; [`wrap`] applies it to the text of a sanitized HTML
//! body that is not inside a link; [`segments`] gives the parts of a
//! plain-text body. Only what the reading pane shows is changed: the stored
//! message and everything made from it are read from the raw message. The
//! links go through the same check as the sender's own
//! ([`crate::links`]). Design: `docs/02-architecture.md`, "Addresses in
//! text".

use std::ops::Range;

use crate::links::{Found, MessageLink, Placement, canonical_web_href, classify, decode, read_tag};

/// Links added to one message; addresses after them stay text.
pub const MAX_ADDED: usize = 2_000;

/// The longest web address made into a link, in bytes.
const MAX_ADDRESS: usize = 8 * 1024;

/// The longest part before the `@` of an email address (RFC 5321).
const MAX_LOCAL: usize = 64;

/// The longest host name.
const MAX_HOST: usize = 253;

/// The attribute that marks a link added here. The sanitizer lets no `data-` attribute of a message through, so a message
/// cannot forge it.
pub(crate) const MARKER: &str = "data-nomailer-address";

/// Last labels that read as a file name, not a domain (`logo@2x.png`). None
/// is a top-level domain.
const FILE_ENDINGS: &[&str] = &[
    "bmp", "css", "gif", "heic", "html", "jpeg", "jpg", "js", "pdf", "png", "svg", "tiff", "webp",
];

/// An address found in a text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address {
    /// Where it stands in the text, in bytes.
    pub range: Range<usize>,
    /// What it opens: a web address in the browser's own serialization, or
    /// a `mailto:` address.
    pub href: String,
}

/// A part of a plain-text body. The texts joined are the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextSegment {
    pub text: String,
    /// The `href` of a link: a real address, or the stand-in of a
    /// suspicious one ([`crate::links::warn_address`]).
    pub href: Option<String>,
}

/// The addresses of `text`, in order, at most [`MAX_ADDED`]. Linear in the
/// length of the text.
#[must_use]
pub fn find(text: &str) -> Vec<Address> {
    find_up_to(text, MAX_ADDED)
}

fn find_up_to(text: &str, max: usize) -> Vec<Address> {
    let bytes = text.as_bytes();
    let mut found = Vec::new();
    // Nothing before `done` is read again.
    let mut done = 0;
    let mut i = 0;
    while i < bytes.len() && found.len() < max {
        let candidate = match bytes[i] {
            b'h' | b'H' if scheme_len(&bytes[i..]).is_some() && starts_word(&text[done..i]) => {
                web(text, i)
            }
            b'w' | b'W' if starts_with(&bytes[i..], b"www.") && starts_www(&text[done..i]) => {
                www(text, i)
            }
            b'@' => email(text, done, i),
            _ => Read::Nothing,
        };
        match candidate {
            Read::Found(address) => {
                i = address.range.end;
                done = i;
                found.push(address);
            }
            Read::Skip(end) => {
                i = end.max(i + 1);
                done = i;
            }
            Read::Nothing => i += 1,
        }
    }
    found
}

/// What a place in the text turned out to be.
enum Read {
    Found(Address),
    /// Not an address up to this byte.
    Skip(usize),
    Nothing,
}

fn starts_with(bytes: &[u8], prefix: &[u8]) -> bool {
    bytes
        .get(..prefix.len())
        .is_some_and(|b| b.eq_ignore_ascii_case(prefix))
}

fn scheme_len(bytes: &[u8]) -> Option<usize> {
    [&b"https://"[..], b"http://"]
        .into_iter()
        .find(|s| starts_with(bytes, s))
        .map(<[u8]>::len)
}

/// Whether an address may start after `before`.
fn starts_word(before: &str) -> bool {
    !before.ends_with(|c: char| c.is_ascii_alphanumeric())
}

/// `www.` also does not start inside a word, another address or a path.
fn starts_www(before: &str) -> bool {
    starts_word(before)
        && !before
            .ends_with(|c| foreign_letter(c) || matches!(c, '.' | '-' | '_' | '/' | '\\' | '@'))
}

/// Letters of scripts written without spaces between words, with their
/// punctuation: they end an address, since the text goes on right after it.
/// Letters of other scripts belong to it.
fn unspaced(c: char) -> bool {
    matches!(
        u32::from(c),
        0x0e00..=0x0eff         // Thai, Lao
            | 0x1000..=0x109f   // Myanmar
            | 0x1780..=0x17ff   // Khmer
            | 0x1100..=0x11ff   // Hangul Jamo
            | 0x2e80..=0x9fff   // CJK, kana, CJK punctuation
            | 0xa960..=0xa97f
            | 0xac00..=0xd7ff   // Hangul
            | 0xf900..=0xfaff
            | 0xfe30..=0xfe4f
            | 0xff00..=0xffef   // full-width forms
            | 0x20000..=0x3ffff
    )
}

/// A letter outside ASCII, or a mark on one, that an address may contain.
fn foreign_letter(c: char) -> bool {
    !c.is_ascii() && !unspaced(c) && (c.is_alphanumeric() || matches!(u32::from(c), 0x300..=0x36f))
}

/// Whether `c` may stand in the path, query or fragment.
fn in_address(c: char) -> bool {
    match c {
        '<' | '>' | '"' | '`' | '\\' | '|' => false,
        c if c.is_ascii() => c.is_ascii_graphic(),
        c => foreign_letter(c),
    }
}

fn in_host(c: char) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_') || foreign_letter(c)
}

/// The end of the path, query and fragment that start at `from`, before
/// trailing punctuation is taken off.
fn rest_end(text: &str, from: usize) -> usize {
    let bytes = text.as_bytes();
    let mut end = from;
    for (at, c) in text[from..].char_indices() {
        let at = from + at;
        // Also ends where another address follows with only a comma between.
        if !in_address(c) || (matches!(c, ',' | ';') && scheme_len(&bytes[at + 1..]).is_some()) {
            break;
        }
        end = at + c.len_utf8();
    }
    end
}

/// Takes the punctuation of the sentence off the end of an address: marks
/// that end a sentence, quotes, and brackets without a partner in it.
fn trimmed(address: &str) -> usize {
    const PAIRS: [(char, char); 3] = [('(', ')'), ('[', ']'), ('{', '}')];
    let mut counts = PAIRS.map(|(open, close)| {
        (
            address.matches(open).count(),
            address.matches(close).count(),
        )
    });
    let mut end = address.len();
    while let Some(c) = address[..end].chars().next_back() {
        let pair = PAIRS.iter().position(|(o, x)| *o == c || *x == c);
        let drop = match pair {
            Some(p) if c == PAIRS[p].0 => {
                counts[p].0 -= 1;
                true
            }
            Some(p) if counts[p].1 > counts[p].0 => {
                counts[p].1 -= 1;
                true
            }
            Some(_) => false,
            None => matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | '\'' | '*'),
        };
        if !drop {
            break;
        }
        end -= c.len_utf8();
    }
    end
}

/// The end of the host and port that start at `from`, before `end`.
/// `None` when what follows shows that the host goes on in a way that is not
/// read here, so that no part of a name is taken for the whole.
fn host_end(text: &str, from: usize, end: usize) -> Option<usize> {
    let rest = &text[from..end];
    let mut at = if rest.starts_with('[') {
        let close = rest.find(']')?;
        rest[1..close]
            .bytes()
            .all(|b| b.is_ascii_hexdigit() || matches!(b, b':' | b'.'))
            .then_some(close + 1)?
    } else {
        // Bounded, so that a long word is not read again from each of its
        // parts.
        let len = rest
            .char_indices()
            .take(MAX_HOST + 1)
            .take_while(|(_, c)| in_host(*c))
            .last()
            .map_or(0, |(n, c)| n + c.len_utf8());
        let host = &rest[..len];
        // The host may go on in a script that ends an address here.
        let cut = text[from + len..].chars().next().is_some_and(unspaced);
        if len > MAX_HOST
            || host.trim_matches('.').is_empty()
            || host.starts_with(['.', '-'])
            || rest[len..].starts_with('%')
            || (cut && !host.trim_end_matches('.').contains('.'))
        {
            return None;
        }
        len
    };
    if let Some(port) = rest[at..].strip_prefix(':') {
        let digits = port.bytes().take_while(u8::is_ascii_digit).count();
        if digits > 0 {
            at += 1 + digits;
        }
    }
    Some(from + at)
}

/// The web address at `start` whose host ends at `host`: a path, query or
/// fragment may follow. `prefix` is the scheme when the text has none.
fn web_address(text: &str, start: usize, host: usize, prefix: &str) -> Read {
    let end = if text[host..].starts_with(['/', '?', '#']) {
        rest_end(text, host)
    } else {
        host
    };
    if end - start > MAX_ADDRESS {
        return Read::Skip(end);
    }
    let end = start + trimmed(&text[start..end]);
    match canonical_web_href(&format!("{prefix}{}", &text[start..end])) {
        Some(href) => Read::Found(Address {
            range: start..end,
            href,
        }),
        None => Read::Skip(end),
    }
}

/// `http://` or `https://` at `start`.
fn web(text: &str, start: usize) -> Read {
    let Some(scheme) = scheme_len(&text.as_bytes()[start..]) else {
        return Read::Nothing;
    };
    let from = start + scheme;
    let authority = text[from..]
        .find(|c| matches!(c, '/' | '?' | '#') || !in_address(c))
        .map_or(text.len(), |n| from + n);
    // As the browser reads it: everything before the last `@` is a user name.
    let host = text[from..authority]
        .rfind('@')
        .map_or(from, |n| from + n + 1);
    match host_end(text, host, authority) {
        Some(stop) => web_address(text, start, stop, ""),
        None => Read::Skip(authority),
    }
}

/// `www.` at `start`: opened with `https:`, and only when a whole host name
/// follows.
fn www(text: &str, start: usize) -> Read {
    let Some(stop) = host_end(text, start, text.len()) else {
        return Read::Nothing;
    };
    let host = text[start..stop].split(':').next().unwrap_or_default();
    let host = host.trim_end_matches('.');
    // `www.a.example@b.example` is an email address, or a disguise.
    if host.split('.').count() < 3 || !names_domain(host) || text[stop..].starts_with('@') {
        return Read::Nothing;
    }
    web_address(text, start, stop, "https://")
}

/// Whether the last label of `host` can be a top-level domain.
fn names_domain(host: &str) -> bool {
    host.split('.').all(|l| !l.is_empty())
        && host.rsplit('.').next().is_some_and(|last| {
            last.chars().count() >= 2
                && (last.chars().all(char::is_alphabetic) || starts_with(last.as_bytes(), b"xn--"))
        })
}

/// An email address around the `@` at `at`; its first part starts at `done`
/// or later.
fn email(text: &str, done: usize, at: usize) -> Read {
    let bytes = text.as_bytes();
    let local_byte =
        |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'%' | b'+' | b'-' | b'\'');
    let long = bytes[done..at]
        .iter()
        .rev()
        .take(MAX_LOCAL + 1)
        .take_while(|b| local_byte(**b))
        .count();
    if long > MAX_LOCAL {
        return Read::Nothing;
    }
    let mut start = at - long;
    // Text before two dots is not part of the address (`wait..ann@…`).
    if let Some(dots) = text[start..at].rfind("..") {
        start += dots + 2;
    }
    let local = &text[start..at];
    start += local.len() - local.trim_start_matches(['.', '-', '+', '%', '\'']).len();
    let local = &text[start..at];
    // The first part goes on with a letter not read here, or the text is a
    // path or another kind of address.
    let glued = text[done..start]
        .chars()
        .next_back()
        .is_some_and(|c| foreign_letter(c) || matches!(c, '/' | '\\' | '@'));
    if local.is_empty() || local.ends_with('.') || glued {
        return Read::Nothing;
    }
    let from = at + 1;
    let len = bytes[from..]
        .iter()
        .take(MAX_HOST + 1)
        .take_while(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-'))
        .count();
    let host = text[from..from + len].trim_end_matches(['.', '-']);
    let end = from + host.len();
    let next = text[from + len..].chars().next();
    let last = host.rsplit('.').next().unwrap_or_default();
    let labels_fit = host
        .split('.')
        .all(|l| !l.is_empty() && l.len() <= 63 && !l.starts_with('-') && !l.ends_with('-'));
    if len > MAX_HOST
        || !host.contains('.')
        || !labels_fit
        || !names_domain(host)
        || FILE_ENDINGS.iter().any(|f| last.eq_ignore_ascii_case(f))
        || next.is_some_and(|c| foreign_letter(c) || matches!(c, '@' | '_'))
    {
        return Read::Nothing;
    }
    Read::Found(Address {
        range: start..end,
        // The only characters of an address here that a URL reads
        // differently.
        href: format!(
            "mailto:{}@{host}",
            local.replace('%', "%25").replace('\'', "%27")
        ),
    })
}

/// The parts of a plain-text body and the web links among them, checked for
/// a message at `place`. `None` when it has no address.
#[must_use]
pub fn segments(text: &str, place: Placement) -> Option<(Vec<TextSegment>, Vec<MessageLink>)> {
    let addresses = find(text);
    if addresses.is_empty() {
        return None;
    }
    let mut out = Vec::with_capacity(addresses.len() * 2 + 1);
    let mut links = Found::default();
    let mut done = 0;
    for Address { range, href } in addresses {
        if range.start > done {
            out.push(TextSegment {
                text: text[done..range.start].to_owned(),
                href: None,
            });
        }
        // No link text to compare: the text is the address.
        let href = match classify(&href, &[], place) {
            Some(link) => {
                let shown = link.href.clone();
                links.add(link);
                shown
            }
            None => href,
        };
        out.push(TextSegment {
            text: text[range.clone()].to_owned(),
            href: Some(href),
        });
        done = range.end;
    }
    if done < text.len() {
        out.push(TextSegment {
            text: text[done..].to_owned(),
            href: None,
        });
    }
    Some((out, links.into_links()))
}

// ---- the document pass ------------------------------------------------------

/// Elements that do not break a word: text on both sides of their tags reads
/// as one. Every other element separates.
const INLINE: &[&str] = &[
    "a", "abbr", "acronym", "b", "bdi", "bdo", "cite", "code", "data", "del", "dfn", "em", "font",
    "i", "ins", "kbd", "map", "mark", "q", "s", "samp", "small", "span", "strike", "strong", "sub",
    "sup", "time", "tt", "u", "var", "wbr",
];

/// A stretch of text of the body, as written.
struct Node {
    /// Where it starts in the run's text, and where it lies in the body.
    at: usize,
    raw: Range<usize>,
    linked: bool,
}

/// Text that reads as one, across inline elements.
#[derive(Default)]
struct Run {
    text: String,
    nodes: Vec<Node>,
}

/// Puts a link around every address in the text of a sanitized body that is
/// not inside a link. `body` is a serialization as for
/// [`crate::links::rewrite`], and so is the result; without an address it is
/// `body`, byte for byte. An address broken up by a tag stays text: a link
/// on a part of it would open something else than what is read.
pub(crate) fn wrap(body: &str) -> String {
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    let mut run = Run::default();
    let mut depth = 0usize;
    let mut i = 0;
    while i < body.len() {
        let text = body[i..].find('<').unwrap_or(body.len() - i);
        if text > 0 {
            run.nodes.push(Node {
                at: run.text.len(),
                raw: i..i + text,
                linked: depth > 0,
            });
            run.text.push_str(&decode(&body[i..i + text]));
            i += text;
            continue;
        }
        let Some(tag) = read_tag(&body[i..]) else {
            // Not a serialization after all: leave the rest alone.
            break;
        };
        if tag.name == "a" {
            depth = if tag.end {
                depth.saturating_sub(1)
            } else {
                depth + 1
            };
        }
        if !INLINE.contains(&tag.name.as_str()) {
            flush(body, &mut run, &mut edits);
        }
        i += tag.len;
    }
    flush(body, &mut run, &mut edits);
    if edits.is_empty() {
        return body.to_owned();
    }
    let mut out = String::with_capacity(body.len() + edits.len() * 96);
    let mut done = 0;
    for (raw, href) in edits {
        out.push_str(&body[done..raw.start]);
        out.push_str("<a href=\"");
        out.push_str(&escape(&href));
        out.push_str("\" ");
        out.push_str(MARKER);
        out.push_str("=\"\">");
        out.push_str(&body[raw.clone()]);
        out.push_str("</a>");
        done = raw.end;
    }
    out.push_str(&body[done..]);
    out
}

fn flush(body: &str, run: &mut Run, edits: &mut Vec<(Range<usize>, String)>) {
    let Run { text, nodes } = std::mem::take(run);
    let mut n = 0;
    // Where reading has come to in the current node: in the run's text and
    // in the body.
    let mut cursor = (0, nodes.first().map_or(0, |node| node.raw.start));
    for Address { range, href } in find_up_to(&text, MAX_ADDED - edits.len()) {
        while nodes.get(n + 1).is_some_and(|next| next.at <= range.start) {
            n += 1;
            cursor = (nodes[n].at, nodes[n].raw.start);
        }
        let end = nodes.get(n + 1).map_or(text.len(), |next| next.at);
        if range.end > end || nodes[n].linked {
            continue;
        }
        let start = advance(body, cursor, range.start);
        cursor = (range.end, advance(body, (range.start, start), range.end));
        edits.push((start..cursor.1, href));
    }
}

/// The place in the body of the byte `to` of the run's text, from a known
/// earlier pair of places in the same node.
fn advance(body: &str, (mut at, mut raw): (usize, usize), to: usize) -> usize {
    while at < to {
        // Bytes: `raw` may be inside a character on the way.
        let rest = &body.as_bytes()[raw..];
        let reference = ["&lt;", "&gt;", "&quot;", "&nbsp;", "&amp;"]
            .into_iter()
            .find(|r| rest.starts_with(r.as_bytes()));
        let (written, read) = match reference {
            Some("&nbsp;") => (6, '\u{a0}'.len_utf8()),
            Some(r) => (r.len(), 1),
            None => (1, 1),
        };
        raw += written;
        at += read;
    }
    raw
}

fn escape(href: &str) -> String {
    href.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
#[path = "autolink_tests.rs"]
mod tests;
