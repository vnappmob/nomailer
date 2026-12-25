//! The `mailto:` address of a link in a message, as the fields of a new
//! message (RFC 6068; card ux-141, D119).
//!
//! The address comes from an untrusted sender. Only `to`, `cc`, `subject`
//! and `body` are read; `bcc`, `from` and `attach` never are. Every value is
//! text. Reading never fails: what is not valid is left out, so a broken
//! address still opens a new message with the rest.

use crate::compose::valid_email;
use crate::unsubscribe::is_format_char;

/// The most of an address that is read, in bytes.
const MAX_ADDRESS: usize = 128 * 1024;
/// The most recipients taken, To and Cc together.
pub const MAX_RECIPIENTS: usize = 50;
/// The longest recipient, in bytes (RFC 5321: 64 + `@` + 255).
const MAX_RECIPIENT: usize = 320;
/// The longest subject, in characters.
pub const MAX_SUBJECT: usize = 500;
/// The longest body, in characters.
pub const MAX_BODY: usize = 20_000;

/// The fields of a new message taken from a `mailto:` address.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct MailtoFields {
    /// Bare addresses; a display name in the link is dropped, since it could
    /// name somebody else than the address does.
    pub to: Vec<String>,
    pub cc: Vec<String>,
    /// One line.
    pub subject: String,
    /// Plain text with `\n` line ends.
    pub body: String,
}

/// Reads a `mailto:` address, or `None` for any other address.
#[must_use]
pub fn parse(address: &str) -> Option<MailtoFields> {
    let address = cut(address.trim(), MAX_ADDRESS);
    let (scheme, rest) = address.split_once(':')?;
    if !scheme.eq_ignore_ascii_case("mailto") {
        return None;
    }
    let rest = rest.split('#').next().unwrap_or_default();
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    let mut found = MailtoFields::default();
    let mut to = Recipients::default();
    to.add(path, &mut found.to);
    let (mut subject, mut body) = (None, None);
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        match decoded(key).to_ascii_lowercase().as_str() {
            "to" => to.add(value, &mut found.to),
            "cc" => to.add(value, &mut found.cc),
            "subject" if subject.is_none() => subject = Some(one_line(&decoded(value))),
            "body" if body.is_none() => body = Some(text(&decoded(value))),
            _ => {}
        }
    }
    found.subject = subject.unwrap_or_default();
    found.body = body.unwrap_or_default();
    Some(found)
}

/// The recipients taken so far, over all fields.
#[derive(Default)]
struct Recipients(std::collections::HashSet<String>);

impl Recipients {
    /// Adds the valid addresses of an encoded list. A line break or another
    /// control character ends an entry, as a comma does, so that nothing
    /// after it can become part of the address before it.
    fn add(&mut self, list: &str, out: &mut Vec<String>) {
        for entry in decoded(list).split(|c: char| matches!(c, ',' | ';') || c.is_control()) {
            if self.0.len() >= MAX_RECIPIENTS {
                return;
            }
            // `Name <address>` is not allowed here but common.
            let address = entry
                .rsplit_once('<')
                .map_or(entry, |(_, a)| a.split('>').next().unwrap_or_default());
            let address: String = address.chars().filter(|c| !is_format_char(*c)).collect();
            let address = address.trim();
            if address.len() <= MAX_RECIPIENT
                && valid_email(address)
                && self.0.insert(address.to_lowercase())
            {
                out.push(address.to_owned());
            }
        }
    }
}

/// `s` on one line, cut to [`MAX_SUBJECT`] characters.
fn one_line(s: &str) -> String {
    let line: String = s
        .chars()
        .map(|c| if is_break(c) { ' ' } else { c })
        .filter(|c| shown(*c))
        .take(MAX_SUBJECT)
        .collect();
    line.trim().to_owned()
}

/// `s` as text of several lines, cut to [`MAX_BODY`] characters.
fn text(s: &str) -> String {
    s.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|c| *c == '\n' || shown(*c))
        .take(MAX_BODY)
        .collect()
}

fn is_break(c: char) -> bool {
    matches!(c, '\u{2028}' | '\u{2029}') || c.is_control()
}

/// Leaves out control characters and those that do not show and could make
/// the text read differently from what is sent (bidirectional controls and
/// others). The two joiners stay: some scripts and emoji need them.
fn shown(c: char) -> bool {
    matches!(c, '\t' | '\u{200c}' | '\u{200d}') || !(c.is_control() || is_format_char(c))
}

/// `s` with its `%XX` escapes decoded. A `+` stays a plus (RFC 6068), an
/// incomplete escape stays text, and bytes that are not UTF-8 are replaced.
fn decoded(s: &str) -> String {
    let bytes = s.as_bytes();
    let hex = |i: usize| {
        bytes
            .get(i)
            .and_then(|b| char::from(*b).to_digit(16))
            .and_then(|d| u8::try_from(d).ok())
    };
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        if b == b'%'
            && let (Some(high), Some(low)) = (hex(i + 1), hex(i + 2))
        {
            out.push(high * 16 + low);
            i += 3;
        } else {
            out.push(b);
            i += 1;
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// The start of `s`, at most `max` bytes.
fn cut(s: &str, max: usize) -> &str {
    let mut end = s.len().min(max);
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

#[cfg(test)]
#[path = "mailto_tests.rs"]
mod tests;
