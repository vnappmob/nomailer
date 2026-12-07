//! The charset a message's text and HTML parts are read in (card ux-105).
//!
//! `mail-parser` decodes a part from the charset its MIME header names, and
//! as UTF-8 when it names none. Two cases common in real mail need more:
//!
//! - A part declared `us-ascii` whose bytes are not ASCII. The WHATWG
//!   Encoding Standard maps the label to windows-1252, so UTF-8 text would
//!   turn into mojibake (`cafÃ©`). Senders that mislabel mostly send UTF-8,
//!   so bytes that are valid UTF-8 are read as UTF-8; others stay
//!   windows-1252.
//! - An HTML part whose MIME header names no charset (or one this build
//!   does not know) but whose document declares one in a `<meta>` element.
//!   The HTML Standard's encoding sniffing (section 13.2.3.2) uses a
//!   supported transport charset first (step 4) and only then the prescan of
//!   the document (step 5), which it encourages to limit to the first 1024
//!   bytes; a declared UTF-16 becomes UTF-8 and `x-user-defined` becomes
//!   windows-1252 (prescan steps 14 and 15). The same order applies here,
//!   with the MIME header as the transport layer.
//!
//! See "Charsets and sanitizer details (card ux-105)" in
//! `docs/02-architecture.md`.

use std::borrow::Cow;

use mail_parser::{Charset, MessagePart, PartKind};

/// How far into an HTML part the `<meta>` prescan looks.
const PRESCAN_BYTES: usize = 1024;

/// Labels that name US-ASCII. The first three are the WHATWG labels of
/// windows-1252 that say ASCII; the others are the IANA aliases of US-ASCII.
const ASCII_LABELS: &[&str] = &[
    "us-ascii",
    "ascii",
    "ansi_x3.4-1968",
    "us_ascii",
    "iso646-us",
    "iso-ir-6",
    "csascii",
    "cp367",
    "ibm367",
    "us",
    "iso_646.irv:1991",
    "ansi_x3.4-1986",
    "iso_646.irv:1983",
];

/// The text of a text or HTML part, decoded as described in the module
/// documentation; `None` for other parts.
#[must_use]
pub fn part_text<'m>(part: &MessagePart<'m>) -> Option<Cow<'m, str>> {
    if !part.is_text() {
        return None;
    }
    let bytes = part.decoded();
    // A byte order mark wins over any label (the HTML Standard's sniffing,
    // step 1).
    for (mark, charset) in [
        (&b"\xef\xbb\xbf"[..], Charset::Utf8),
        (&b"\xfe\xff"[..], Charset::Utf16Be),
        (&b"\xff\xfe"[..], Charset::Utf16Le),
    ] {
        if let Some(rest) = bytes.strip_prefix(mark) {
            return Some(Cow::Owned(charset.decode(rest).into_owned()));
        }
    }
    let label = part
        .content_type()
        .and_then(|c| c.attribute("charset"))
        .map(str::trim);
    let declared = label.and_then(|l| Charset::from_label(l.as_bytes()));
    let charset = match (label, declared) {
        (Some(label), _) if is_ascii_label(label) && std::str::from_utf8(&bytes).is_ok() => {
            Charset::Utf8
        }
        (_, Some(charset)) => charset,
        _ if matches!(part.kind(), PartKind::Html) => {
            let head = bytes.get(..PRESCAN_BYTES).unwrap_or(&bytes);
            meta_charset(head).unwrap_or_default()
        }
        _ => Charset::default(),
    };
    Some(match bytes {
        Cow::Borrowed(b) => charset.decode(b),
        Cow::Owned(v) => Cow::Owned(charset.decode_owned(v)),
    })
}

/// The HTML body of a parsed message as `mail-parser`'s `body_html(0)`
/// returns it, with an HTML part decoded by [`part_text`].
#[must_use]
pub fn html_body<'m>(message: &'m mail_parser::Message<'m>) -> Option<Cow<'m, str>> {
    let part = message.html_body().next()?;
    if matches!(part.kind(), PartKind::Html) {
        part_text(&part)
    } else {
        message.body_html(0)
    }
}

/// The text body of a parsed message as `mail-parser`'s `body_text(0)`
/// returns it, with a plain-text part decoded by [`part_text`].
#[must_use]
pub fn text_body<'m>(message: &'m mail_parser::Message<'m>) -> Option<Cow<'m, str>> {
    let part = message.text_body().next()?;
    match part.kind() {
        PartKind::Text => part_text(&part),
        PartKind::Html => part_text(&part)
            .map(|html| Cow::Owned(mail_parser::decoders::html::html_to_text(&html))),
        _ => message.body_text(0),
    }
}

fn is_ascii_label(label: &str) -> bool {
    ASCII_LABELS.iter().any(|l| l.eq_ignore_ascii_case(label))
}

/// The charset a `<meta>` element in `head` declares, by the HTML
/// Standard's prescan, simplified: comments and the attributes of other
/// tags are skipped; `charset` wins, and `content` counts only with
/// `http-equiv="content-type"`. Unknown labels are ignored.
fn meta_charset(head: &[u8]) -> Option<Charset> {
    let mut i = 0;
    while i < head.len() {
        if head[i] != b'<' {
            i += 1;
            continue;
        }
        let rest = &head[i..];
        // Only `<` before a letter, `/`, `!` or `?` starts a tag.
        if !rest
            .get(1)
            .is_some_and(|b| b.is_ascii_alphabetic() || matches!(b, b'/' | b'!' | b'?'))
        {
            i += 1;
            continue;
        }
        if rest.starts_with(b"<!--") {
            // `<!-->` and `<!--->` end at once, as the prescan's search
            // for `-->` may reuse the dashes of `<!--`.
            i += find(&rest[2..], b"-->").map_or(rest.len(), |e| e + 5);
            continue;
        }
        let is_meta = rest.len() > 5
            && rest[1..5].eq_ignore_ascii_case(b"meta")
            && (rest[5].is_ascii_whitespace() || rest[5] == b'/');
        let (attributes, end, closed) = attributes(&rest[1..]);
        // A tag cut off by the prescan limit may hold a cut-off label.
        if is_meta && closed {
            let value = |name: &str| {
                attributes
                    .iter()
                    .find(|(n, _)| n.eq_ignore_ascii_case(name))
                    .map(|(_, v)| v.as_str())
            };
            let label = value("charset").map(str::to_owned).or_else(|| {
                value("http-equiv")
                    .filter(|h| h.trim().eq_ignore_ascii_case("content-type"))
                    .and(value("content"))
                    .and_then(charset_in_content)
            });
            // UTF-7 is a mail label, not one a browser accepts here.
            if let Some(charset) = label
                .and_then(|l| Charset::from_label(l.trim().as_bytes()))
                .filter(|c| *c != Charset::Utf7)
            {
                return Some(match charset {
                    Charset::Utf16 | Charset::Utf16Le | Charset::Utf16Be => Charset::Utf8,
                    Charset::XUserDefined => Charset::Windows1252,
                    other => other,
                });
            }
        }
        i += 1 + end;
    }
    None
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    haystack.windows(needle.len()).position(|w| w == needle)
}

/// The attributes of the tag whose name starts `tag` (just after `<`), and
/// the offset just past its `>` (or the end of `tag`), and whether the
/// `>` was found.
fn attributes(tag: &[u8]) -> (Vec<(String, String)>, usize, bool) {
    let mut out = Vec::new();
    let mut i = 0;
    // The tag name.
    while i < tag.len() && !tag[i].is_ascii_whitespace() && tag[i] != b'>' && tag[i] != b'/' {
        i += 1;
    }
    loop {
        while i < tag.len() && (tag[i].is_ascii_whitespace() || tag[i] == b'/') {
            i += 1;
        }
        if i >= tag.len() {
            return (out, i, false);
        }
        if tag[i] == b'>' {
            return (out, i + 1, true);
        }
        let start = i;
        while i < tag.len()
            && !tag[i].is_ascii_whitespace()
            && !matches!(tag[i], b'=' | b'>' | b'/')
        {
            i += 1;
        }
        let name = String::from_utf8_lossy(&tag[start..i]).into_owned();
        while i < tag.len() && tag[i].is_ascii_whitespace() {
            i += 1;
        }
        let mut value = String::new();
        if i < tag.len() && tag[i] == b'=' {
            i += 1;
            while i < tag.len() && tag[i].is_ascii_whitespace() {
                i += 1;
            }
            if i < tag.len() && (tag[i] == b'"' || tag[i] == b'\'') {
                let quote = tag[i];
                let start = i + 1;
                let end = tag[start..]
                    .iter()
                    .position(|&b| b == quote)
                    .map_or(tag.len(), |e| start + e);
                value = String::from_utf8_lossy(&tag[start..end]).into_owned();
                i = (end + 1).min(tag.len());
            } else {
                let start = i;
                while i < tag.len() && !tag[i].is_ascii_whitespace() && tag[i] != b'>' {
                    i += 1;
                }
                value = String::from_utf8_lossy(&tag[start..i]).into_owned();
            }
        }
        if !name.is_empty() {
            out.push((name, value));
        }
    }
}

/// The charset in a `content` value such as `text/html; charset=utf-8`, by
/// the HTML Standard's algorithm for extracting a character encoding from a
/// `meta` element, simplified.
fn charset_in_content(content: &str) -> Option<String> {
    let lower = content.to_ascii_lowercase();
    let mut from = 0;
    while let Some(at) = lower[from..].find("charset") {
        let after = lower[from + at + "charset".len()..].trim_start();
        let Some(value) = after.strip_prefix('=') else {
            from += at + "charset".len();
            continue;
        };
        let value = value.trim_start();
        let label = match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..]
                .split(q)
                .next()
                .filter(|_| value[1..].contains(q)),
            Some(_) => value
                .split(|c: char| c == ';' || c.is_ascii_whitespace())
                .next(),
            None => None,
        };
        return label.filter(|l| !l.is_empty()).map(str::to_owned);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn html_of(raw: &[u8]) -> String {
        let message = mail_parser::MessageParser::default().parse(raw).unwrap();
        html_body(&message).unwrap().into_owned()
    }

    fn message(content_type: &str, body: &[u8]) -> Vec<u8> {
        let mut raw =
            format!("Content-Type: {content_type}\r\nContent-Transfer-Encoding: 8bit\r\n\r\n")
                .into_bytes();
        raw.extend_from_slice(body);
        raw
    }

    #[test]
    fn utf8_under_a_us_ascii_label_is_read_as_utf8() {
        let raw = message("text/html; charset=us-ascii", "<p>caf\u{e9}</p>".as_bytes());
        assert!(html_of(&raw).contains("caf\u{e9}"));
        let raw = message(
            "text/html; charset=\"ASCII\"",
            "<p>caf\u{e9}</p>".as_bytes(),
        );
        assert!(html_of(&raw).contains("caf\u{e9}"));
    }

    #[test]
    fn invalid_utf8_under_a_us_ascii_label_stays_windows_1252() {
        let raw = message("text/html; charset=us-ascii", b"<p>caf\xe9 \x93q\x94</p>");
        let html = html_of(&raw);
        assert!(html.contains("caf\u{e9} \u{201c}q\u{201d}"), "{html}");
    }

    #[test]
    fn the_plain_text_body_gets_the_same_rule() {
        let raw = message("text/plain; charset=us-ascii", "caf\u{e9}".as_bytes());
        let message = mail_parser::MessageParser::default().parse(&raw).unwrap();
        assert_eq!(text_body(&message).unwrap(), "caf\u{e9}");
    }

    #[test]
    fn a_meta_charset_applies_when_the_header_names_none() {
        let raw = message(
            "text/html",
            b"<html><head><meta charset=\"windows-1252\"></head><p>caf\xe9</p>",
        );
        assert!(html_of(&raw).contains("caf\u{e9}"));
        let raw = message(
            "text/html",
            b"<meta http-equiv='Content-Type' content='text/html; charset=iso-8859-2'><p>\xb1</p>",
        );
        assert!(html_of(&raw).contains('\u{105}'));
        let raw = message(
            "text/html; charset=x-unknown-label",
            b"<META CONTENT=\"text/html;charset=windows-1252\" HTTP-EQUIV=content-type>caf\xe9",
        );
        assert!(html_of(&raw).contains("caf\u{e9}"));
    }

    #[test]
    fn the_header_wins_over_the_meta() {
        let raw = message(
            "text/html; charset=utf-8",
            "<meta charset=\"windows-1252\"><p>caf\u{e9}</p>".as_bytes(),
        );
        assert!(html_of(&raw).contains("caf\u{e9}"));
    }

    #[test]
    fn meta_declarations_that_do_not_count_are_ignored() {
        // `content` without `http-equiv`, a commented-out meta, one past
        // the prescan limit, and a declared UTF-16 (read as UTF-8).
        for body in [
            "<meta content=\"text/html; charset=windows-1252\"><p>caf\u{e9}</p>".to_owned(),
            "<!-- <meta charset=windows-1252> --><p>caf\u{e9}</p>".to_owned(),
            format!(
                "<p>{}</p><meta charset=windows-1252><p>caf\u{e9}</p>",
                "x".repeat(PRESCAN_BYTES)
            ),
            "<meta charset=utf-16le><p>caf\u{e9}</p>".to_owned(),
            "<meta title=\"<meta charset=windows-1252>\"><p>caf\u{e9}</p>".to_owned(),
        ] {
            let raw = message("text/html", body.as_bytes());
            assert!(html_of(&raw).contains("caf\u{e9}"), "{body}");
        }
    }

    #[test]
    fn edge_cases_of_the_qa_review() {
        // A byte order mark wins over the header.
        let raw = message(
            "text/html; charset=windows-1252",
            b"\xef\xbb\xbf<p>caf\xc3\xa9</p>",
        );
        assert_eq!(html_of(&raw), "<p>caf\u{e9}</p>");
        // A meta cut off at the prescan limit is ignored.
        let mut body = "x"
            .repeat(PRESCAN_BYTES - "<meta charset=\"iso-8859-1".len())
            .into_bytes();
        body.extend_from_slice(b"<meta charset=\"iso-8859-15\"><p>\xa4</p>");
        let raw = message("text/html", &body);
        assert!(!html_of(&raw).contains('\u{a4}'));
        // UTF-7 is not taken from a meta.
        let raw = message("text/html", b"<meta charset=utf-7><p>C++ and A+B</p>");
        assert!(html_of(&raw).contains("C++ and A+B"));
        // `<!-->` is a whole comment.
        let raw = message(
            "text/html",
            b"<!--><meta charset=windows-1252><p>caf\xe9</p>",
        );
        assert!(html_of(&raw).contains("caf\u{e9}"));
        // The text of an HTML-only message follows the same rules.
        let raw = message("text/html; charset=us-ascii", "<p>caf\u{e9}</p>".as_bytes());
        let parsed = mail_parser::MessageParser::default().parse(&raw).unwrap();
        assert!(text_body(&parsed).unwrap().contains("caf\u{e9}"));
    }

    #[test]
    fn content_values_are_read_like_the_standard() {
        assert_eq!(
            charset_in_content("text/html; charset=utf-8").as_deref(),
            Some("utf-8")
        );
        assert_eq!(
            charset_in_content("text/html;charset = \"koi8-r\"").as_deref(),
            Some("koi8-r")
        );
        assert_eq!(
            charset_in_content("text/html; charset=\"open").as_deref(),
            None
        );
        assert_eq!(charset_in_content("text/html").as_deref(), None);
        assert_eq!(
            charset_in_content("charsetx; charset=big5").as_deref(),
            Some("big5")
        );
    }
}
