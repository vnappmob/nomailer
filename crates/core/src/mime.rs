//! Builds an RFC 5322 message from an [`OutgoingMessage`], for backends that
//! send the message themselves (SMTP, and the copy saved to Sent or Drafts
//! over IMAP). JMAP builds the message on the server instead.
//!
//! See the architecture document, "P5: IMAP account (early, D33)". The
//! layout follows the JMAP backend: `multipart/alternative` with the plain
//! text and HTML parts, an iMIP part (`text/calendar` with a `method`)
//! inside the alternative, and `multipart/mixed` around it when there are
//! other attachments. Text is `quoted-printable`, attachments `base64`, and
//! header text outside ASCII uses RFC 2047 encoded words.

use crate::backend::mail::EmailAddress;
use crate::backend::submit::{OutgoingAttachment, OutgoingMessage};
use crate::shell::Random;

/// Which copy of the message to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Copy {
    /// The message handed to the submission server: no `Bcc` header.
    Delivery,
    /// The copy kept in Sent or Drafts: with `Bcc`, so the sender sees it.
    Stored,
}

/// The raw message. `date` is in seconds since the Unix epoch and written
/// in UTC; the boundaries come from `random`.
#[must_use]
pub fn build<R: Random>(message: &OutgoingMessage, date: i64, random: &R, copy: Copy) -> Vec<u8> {
    let mut out = String::new();
    header(&mut out, "Date", &rfc5322_date(date));
    header(
        &mut out,
        "From",
        &address_list(std::slice::from_ref(&message.from)),
    );
    if let Some(sender) = &message.sender {
        header(
            &mut out,
            "Sender",
            &address_list(std::slice::from_ref(sender)),
        );
    }
    for (name, list) in [("To", &message.to), ("Cc", &message.cc)] {
        if !list.is_empty() {
            header(&mut out, name, &address_list(list));
        }
    }
    if copy == Copy::Stored && !message.bcc.is_empty() {
        header(&mut out, "Bcc", &address_list(&message.bcc));
    }
    header(&mut out, "Subject", &encode_words(&message.subject));
    header(
        &mut out,
        "Message-ID",
        &format!("<{}>", bare_id(&message.message_id)),
    );
    if !message.in_reply_to.is_empty() {
        header(&mut out, "In-Reply-To", &angle_list(&message.in_reply_to));
    }
    if !message.references.is_empty() {
        header(&mut out, "References", &angle_list(&message.references));
    }
    // A read receipt is asked of the recipients (RFC 8098 section 2.1).
    if let Some(to) = &message.read_receipt_to {
        header(
            &mut out,
            "Disposition-Notification-To",
            &address_list(std::slice::from_ref(to)),
        );
    }
    // Importance (card ux-21, D67): the standard field and the one
    // clients without it read; nothing for Normal.
    if let Some(x_priority) = message.importance.x_priority() {
        header(&mut out, "Importance", message.importance.as_str());
        header(&mut out, "X-Priority", x_priority);
    }
    // Sensitivity (card ux-97, D96, RFC 2156 section 5.3.4); nothing for
    // Normal.
    if let Some(value) = message.sensitivity.header_value() {
        header(&mut out, "Sensitivity", value);
    }
    header(&mut out, "MIME-Version", "1.0");

    let (inline, rest): (Vec<&OutgoingAttachment>, Vec<&OutgoingAttachment>) = message
        .attachments
        .iter()
        .partition(|a| a.content_id.is_some() && !message.html.is_empty());
    let (calendar, files): (Vec<&OutgoingAttachment>, Vec<&OutgoingAttachment>) =
        rest.into_iter().partition(|a| is_calendar(&a.content_type));
    let mut alternative = vec![text_part("text/plain; charset=utf-8", &message.text)];
    // A message written in plain text (card ux-97, D96) has no HTML part.
    if !message.html.is_empty() {
        let html = text_part("text/html; charset=utf-8", &message.html);
        // Pictures the HTML shows through `cid:` travel with it (RFC 2387).
        let html = if inline.is_empty() {
            html
        } else {
            let mut related = vec![html];
            related.extend(inline.iter().map(|a| inline_part(a)));
            multipart("related", related, random)
        };
        alternative.push(html);
    }
    alternative.extend(calendar.iter().map(|a| calendar_part(a)));
    let body = if alternative.len() == 1 {
        alternative.remove(0)
    } else {
        multipart("alternative", alternative, random)
    };
    let body = if files.is_empty() {
        body
    } else {
        let mut parts = vec![body];
        parts.extend(files.iter().map(|a| attachment_part(a)));
        multipart("mixed", parts, random)
    };
    out.push_str(&body);
    out.into_bytes()
}

/// One header field, folded at spaces so that lines stay under 78
/// characters where the value allows it. Control characters, CR and LF
/// among them, become spaces, so no value can end the field and start
/// another; text that may hold them on purpose (subject, names) is encoded
/// before it gets here.
pub(crate) fn header(out: &mut String, name: &str, value: &str) {
    let value: String = value
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let value = value.as_str();
    let mut line_len = name.len() + 2;
    out.push_str(name);
    out.push_str(": ");
    let mut first = true;
    for word in value.split(' ') {
        if !first {
            if line_len + 1 + word.len() > 76 {
                out.push_str("\r\n ");
                line_len = 1;
            } else {
                out.push(' ');
                line_len += 1;
            }
        }
        out.push_str(word);
        line_len += word.len();
        first = false;
    }
    out.push_str("\r\n");
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];
const DAYS: [&str; 7] = ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"];

/// `Tue, 22 Nov 2026 09:05:00 +0000`.
#[must_use]
pub fn rfc5322_date(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let weekday = DAYS[usize::try_from(days.rem_euclid(7)).unwrap_or(0)];
    let month = MONTHS[usize::try_from(month - 1).unwrap_or(0)];
    format!(
        "{weekday}, {day} {month} {year} {:02}:{:02}:{:02} +0000",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// An IMAP `date-time` (RFC 3501 section 9), `22-Nov-2026 09:05:00 +0000`,
/// without its quotes.
#[must_use]
pub fn imap_date(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let (year, month, day) = civil_from_days(days);
    let month = MONTHS[usize::try_from(month - 1).unwrap_or(0)];
    format!(
        "{day:02}-{month}-{year} {:02}:{:02}:{:02} +0000",
        secs / 3600,
        secs % 3600 / 60,
        secs % 60
    )
}

/// Days since 1970-01-01 to (year, month, day) in the proleptic Gregorian
/// calendar (the well-known algorithm by Howard Hinnant).
fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// A message id as it goes between angle brackets: no brackets, spaces or
/// control characters of its own.
pub(crate) fn bare_id(id: &str) -> String {
    id.chars()
        .filter(|c| !c.is_control() && !c.is_whitespace() && *c != '<' && *c != '>')
        .collect()
}

/// Whether every reader takes `id` for the same message id: printable ASCII
/// without white space, brackets, or what starts a comment or an escape.
/// [`bare_id`] would turn another one into the id of a different message
/// (card ux-134, D116).
pub(crate) fn is_plain_id(id: &str) -> bool {
    !id.is_empty()
        && id
            .chars()
            .all(|c| c.is_ascii_graphic() && !"<>()\\\"".contains(c))
}

fn angle_list(ids: &[String]) -> String {
    ids.iter()
        .map(|id| format!("<{}>", bare_id(id)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// `Name <local@domain>, ...`, the name quoted or encoded as needed.
pub(crate) fn address_list(list: &[EmailAddress]) -> String {
    list.iter()
        .map(|a| match a.name.as_deref().map(str::trim) {
            Some(name) if !name.is_empty() => {
                format!("{} <{}>", display_name(name), a.email)
            }
            _ => a.email.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn display_name(name: &str) -> String {
    if !name.is_ascii() || name.chars().any(char::is_control) {
        return encode_words(name);
    }
    let atom = |c: char| c.is_ascii_alphanumeric() || " !#$%&'*+-/=?^_`{|}~".contains(c);
    if name.chars().all(atom) {
        name.to_owned()
    } else {
        format!("\"{}\"", name.replace('\\', "\\\\").replace('"', "\\\""))
    }
}

/// Header text as is when it is printable ASCII, otherwise as RFC 2047
/// `B` encoded words of at most 75 characters each, split between
/// characters, separated by spaces (where the header is folded).
pub(crate) fn encode_words(text: &str) -> String {
    if text.is_ascii() && !text.chars().any(char::is_control) {
        return text.to_owned();
    }
    // `=?utf-8?B?` + `?=` is 12 characters; 39 bytes give 52 in base64, so
    // a word fits on a folded line after the longest header name used here.
    const CHUNK: usize = 39;
    let mut words = Vec::new();
    let mut chunk = String::new();
    for c in text.chars() {
        if chunk.len() + c.len_utf8() > CHUNK {
            words.push(format!("=?utf-8?B?{}?=", base64(chunk.as_bytes())));
            chunk.clear();
        }
        chunk.push(c);
    }
    if !chunk.is_empty() {
        words.push(format!("=?utf-8?B?{}?=", base64(chunk.as_bytes())));
    }
    words.join(" ")
}

fn is_calendar(content_type: &str) -> bool {
    let mut params = content_type.split(';').map(str::trim);
    params
        .next()
        .is_some_and(|t| t.eq_ignore_ascii_case("text/calendar"))
        && params.any(|p| {
            p.split_once('=')
                .is_some_and(|(n, _)| n.trim().eq_ignore_ascii_case("method"))
        })
}

fn text_part(content_type: &str, text: &str) -> String {
    format!(
        "Content-Type: {content_type}\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{}",
        quoted_printable(text.as_bytes())
    )
}

fn calendar_part(a: &OutgoingAttachment) -> String {
    let mut content_type = a.content_type.clone();
    if !content_type.to_ascii_lowercase().contains("charset=") {
        content_type.push_str("; charset=utf-8");
    }
    format!(
        "Content-Type: {content_type}\r\nContent-Transfer-Encoding: base64\r\n\r\n{}",
        base64_lines(&a.data)
    )
}

fn attachment_part(a: &OutgoingAttachment) -> String {
    let name = file_name_parameter(&a.name);
    if a.content_type.eq_ignore_ascii_case("message/rfc822") {
        return message_part(a, &name);
    }
    format!(
        "Content-Type: {}\r\nContent-Disposition: attachment; {name}\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{}",
        a.content_type,
        base64_lines(&a.data)
    )
}

/// An attached message (forward as attachment, card p4-22). RFC 2046
/// section 5.2.1 allows only `7bit`, `8bit` or `binary` for
/// `message/rfc822`, so the message goes as it is, with CRLF line ends.
fn message_part(a: &OutgoingAttachment, name: &str) -> String {
    let text = String::from_utf8_lossy(&a.data);
    let mut body = String::with_capacity(text.len() + 64);
    for line in text.split('\n') {
        body.push_str(line.strip_suffix('\r').unwrap_or(line));
        body.push_str("\r\n");
    }
    while body.ends_with("\r\n\r\n") {
        body.truncate(body.len() - 2);
    }
    let encoding = if body.is_ascii() { "7bit" } else { "8bit" };
    format!(
        "Content-Type: message/rfc822\r\nContent-Disposition: attachment; {name}\r\n\
         Content-Transfer-Encoding: {encoding}\r\n\r\n{body}"
    )
}

fn inline_part(a: &OutgoingAttachment) -> String {
    let name = file_name_parameter(&a.name);
    let content_id: String = a
        .content_id
        .as_deref()
        .unwrap_or_default()
        .chars()
        .filter(|c| c.is_ascii_graphic() && !matches!(c, '<' | '>'))
        .collect();
    format!(
        "Content-Type: {}\r\nContent-ID: <{content_id}>\r\n\
         Content-Disposition: inline; {name}\r\n\
         Content-Transfer-Encoding: base64\r\n\r\n{}",
        a.content_type,
        base64_lines(&a.data)
    )
}

/// `filename="..."` for a safe ASCII name, otherwise the RFC 2231 form
/// `filename*=utf-8''...`.
fn file_name_parameter(name: &str) -> String {
    let plain = name
        .chars()
        .all(|c| c.is_ascii_graphic() && c != '"' && c != '\\' || c == ' ');
    if plain {
        return format!("filename=\"{name}\"");
    }
    let mut encoded = String::new();
    for b in name.bytes() {
        if b.is_ascii_alphanumeric() || b"!#$&+-.^_`|~".contains(&b) {
            encoded.push(char::from(b));
        } else {
            encoded.push_str(&format!("%{b:02X}"));
        }
    }
    format!("filename*=utf-8''{encoded}")
}

/// Joins parts under a fresh boundary. The result starts with the part's
/// own `Content-Type` header.
pub(crate) fn multipart<R: Random>(subtype: &str, parts: Vec<String>, random: &R) -> String {
    let mut bytes = [0u8; 12];
    random.fill_bytes(&mut bytes);
    // `=` cannot appear in quoted-printable output's lines on its own nor
    // in base64 lines except at the end, and `_` never does, so a boundary
    // with both cannot occur in an encoded part.
    let boundary = format!("=_{}", hex(&bytes));
    let mut out = format!("Content-Type: multipart/{subtype}; boundary=\"{boundary}\"\r\n\r\n");
    for part in parts {
        out.push_str("--");
        out.push_str(&boundary);
        out.push_str("\r\n");
        out.push_str(&part);
        if !part.ends_with("\r\n") {
            out.push_str("\r\n");
        }
    }
    out.push_str("--");
    out.push_str(&boundary);
    out.push_str("--\r\n");
    out
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Quoted-printable (RFC 2045 section 6.7) with CRLF line breaks; any line
/// break in the input becomes a hard break.
pub(crate) fn quoted_printable(input: &[u8]) -> String {
    let mut out = String::new();
    let mut line_len = 0;
    let mut i = 0;
    while i < input.len() {
        let b = input[i];
        if b == b'\r' || b == b'\n' {
            // A space or tab before a hard break must be encoded.
            if out.ends_with(' ') || out.ends_with('\t') {
                let last = out.pop().map_or(b' ', |c| u8::try_from(c).unwrap_or(b' '));
                out.push_str(&format!("={last:02X}"));
            }
            out.push_str("\r\n");
            line_len = 0;
            i += if b == b'\r' && input.get(i + 1) == Some(&b'\n') {
                2
            } else {
                1
            };
            continue;
        }
        let literal = (b == b' ' || b == b'\t' || (33..=126).contains(&b)) && b != b'=';
        // A line that starts with `.` is safe for SMTP after dot-stuffing,
        // but `From ` at a line start and a lone `.` are encoded anyway so
        // that no transport has to touch the body.
        let at_start = line_len == 0 && (b == b'.' || input[i..].starts_with(b"From "));
        let token = if literal && !at_start {
            char::from(b).to_string()
        } else {
            format!("={b:02X}")
        };
        if line_len + token.len() > 75 {
            out.push_str("=\r\n");
            line_len = 0;
        }
        out.push_str(&token);
        line_len += token.len();
        i += 1;
    }
    if out.ends_with(' ') || out.ends_with('\t') {
        let last = out.pop().map_or(b' ', |c| u8::try_from(c).unwrap_or(b' '));
        out.push_str(&format!("={last:02X}"));
    }
    out.push_str("\r\n");
    out
}

const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Standard base64 with padding, on one line.
#[must_use]
pub fn base64(input: &[u8]) -> String {
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (u32::from(b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                let index = usize::try_from((n >> (18 - 6 * i)) & 63).unwrap_or(0);
                out.push(char::from(BASE64[index]));
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// Decodes base64, ignoring whitespace; `None` on any other character or
/// a wrong length.
#[must_use]
pub fn base64_decode(input: &str) -> Option<Vec<u8>> {
    crate::compose::base64_decode(input)
}

/// Base64 in lines of 76 characters, each ending in CRLF.
fn base64_lines(input: &[u8]) -> String {
    let encoded = base64(input);
    let mut out = String::with_capacity(encoded.len() + encoded.len() / 76 * 2 + 2);
    for line in encoded.as_bytes().chunks(76) {
        out.push_str(std::str::from_utf8(line).unwrap_or_default());
        out.push_str("\r\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Counter;
    impl Random for Counter {
        fn fill_bytes(&self, buf: &mut [u8]) {
            for (i, b) in buf.iter_mut().enumerate() {
                *b = u8::try_from(i).unwrap_or(0);
            }
        }
    }

    fn addr(name: Option<&str>, email: &str) -> EmailAddress {
        EmailAddress {
            name: name.map(Into::into),
            email: email.into(),
        }
    }

    fn message() -> OutgoingMessage {
        OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "m1@example.test".into(),
            identity: None,
            from: addr(Some("Alice Example"), "alice@example.test"),
            to: vec![addr(Some("Nguyễn Văn Bình"), "binh@example.test")],
            cc: vec![addr(Some("Ops, Team"), "ops@example.test")],
            bcc: vec![addr(None, "hidden@example.test")],
            subject: "Báo cáo quý".into(),
            html: "<p>Hello =</p>".into(),
            text: "Hello =\nFrom here\n.".into(),
            in_reply_to: vec!["p1@example.test".into()],
            references: vec!["r0@example.test".into(), "p1@example.test".into()],
            attachments: Vec::new(),
            read_receipt_to: None,
            delivery_receipt: false,
        }
    }

    fn parse(raw: &[u8]) -> mail_parser::Message<'_> {
        mail_parser::MessageParser::default().parse(raw).unwrap()
    }

    #[test]
    fn headers_and_alternative_parts_parse_back() {
        let raw = build(&message(), 1_795_338_300, &Counter, Copy::Delivery);
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(text.lines().all(|l| l.len() <= 998));
        assert!(!text.contains("hidden@example.test"), "no Bcc in delivery");
        let parsed = parse(&raw);
        assert_eq!(parsed.subject(), Some("Báo cáo quý"));
        assert_eq!(parsed.message_id(), Some("m1@example.test"));
        assert_eq!(
            parsed.in_reply_to().map(|l| l.iter().collect::<Vec<_>>()),
            Some(vec!["p1@example.test"])
        );
        let to = parsed.to().unwrap().first().unwrap();
        assert_eq!(to.name(), Some("Nguyễn Văn Bình"));
        assert_eq!(to.address(), Some("binh@example.test"));
        let cc = parsed.cc().unwrap().first().unwrap();
        assert_eq!(cc.name(), Some("Ops, Team"));
        assert_eq!(
            parsed.body_text(0).as_deref(),
            Some("Hello =\r\nFrom here\r\n.")
        );
        assert_eq!(parsed.body_html(0).as_deref(), Some("<p>Hello =</p>"));
        assert!(text.contains("Date: Sun, 22 Nov 2026 09:05:00 +0000"));
    }

    #[test]
    fn a_plain_text_message_has_only_a_text_part() {
        let mut m = message();
        m.html = String::new();
        let raw = build(&m, 0, &Counter, Copy::Delivery);
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(!text.contains("multipart/"));
        assert!(!text.contains("text/html"));
        assert!(text.contains("\r\nContent-Type: text/plain; charset=utf-8\r\n"));
        let parsed = parse(&raw);
        // A body that is the whole message ends with its last line break.
        assert_eq!(
            parsed.body_text(0).as_deref(),
            Some("Hello =\r\nFrom here\r\n.\r\n")
        );
    }

    #[test]
    fn a_plain_text_message_keeps_diacritics_signature_and_long_lines() {
        let mut m = message();
        m.html = String::new();
        let long = "Việt ".repeat(600);
        m.text = format!("Xin chào Bình,\n{long}\n\n-- \nMinh");
        let raw = build(&m, 0, &Counter, Copy::Delivery);
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(
            text.lines()
                .all(|l| l.len() <= 76 || l.starts_with("Subject") || l.contains(':')),
            "a body line is too long"
        );
        let parsed = parse(&raw);
        let body = parsed.body_text(0).unwrap().replace("\r\n", "\n");
        assert_eq!(body, format!("Xin chào Bình,\n{long}\n\n-- \nMinh\n"));
        // The separator keeps its trailing space (encoded before the break).
        assert!(text.contains("\r\n--=20\r\nMinh"));
    }

    #[test]
    fn a_plain_text_message_does_not_drop_inline_pictures() {
        let mut m = message();
        m.html = String::new();
        m.attachments = vec![OutgoingAttachment {
            name: "logo.png".into(),
            content_type: "image/png".into(),
            data: vec![1, 2, 3],
            content_id: Some("c1@example.test".into()),
        }];
        let raw = build(&m, 0, &Counter, Copy::Delivery);
        let parsed = parse(&raw);
        assert_eq!(parsed.attachments().count(), 1);
    }

    #[test]
    fn importance_is_written_as_importance_and_x_priority() {
        use crate::importance::Importance;
        let header_of = |importance: Importance| {
            let mut m = message();
            m.importance = importance;
            let raw = build(&m, 0, &Counter, Copy::Delivery);
            // What a receiving client reads back.
            (
                Importance::of(&raw),
                String::from_utf8(raw).unwrap().contains("\r\nX-Priority:"),
            )
        };
        assert_eq!(header_of(Importance::High), (Importance::High, true));
        assert_eq!(header_of(Importance::Low), (Importance::Low, true));
        // Normal writes nothing.
        assert_eq!(header_of(Importance::Normal), (Importance::Normal, false));
        let mut m = message();
        m.importance = Importance::High;
        let text = String::from_utf8(build(&m, 0, &Counter, Copy::Stored)).unwrap();
        assert!(text.contains("\r\nImportance: high\r\n"));
        assert!(text.contains("\r\nX-Priority: 1\r\n"));
    }

    #[test]
    fn sensitivity_is_written_unless_normal() {
        use crate::sensitivity::Sensitivity;
        for level in [
            Sensitivity::Personal,
            Sensitivity::Private,
            Sensitivity::Confidential,
        ] {
            let mut m = message();
            m.sensitivity = level;
            let raw = build(&m, 0, &Counter, Copy::Delivery);
            assert_eq!(Sensitivity::of(&raw), level);
        }
        let raw = build(&message(), 0, &Counter, Copy::Delivery);
        assert!(!String::from_utf8(raw).unwrap().contains("Sensitivity:"));
        let mut m = message();
        m.sensitivity = Sensitivity::Confidential;
        let text = String::from_utf8(build(&m, 0, &Counter, Copy::Stored)).unwrap();
        assert!(text.contains("\r\nSensitivity: Company-Confidential\r\n"));
    }

    #[test]
    fn stored_copy_keeps_bcc() {
        let raw = build(&message(), 0, &Counter, Copy::Stored);
        let parsed = parse(&raw);
        assert_eq!(
            parsed.bcc().unwrap().first().unwrap().address(),
            Some("hidden@example.test")
        );
    }

    #[test]
    fn an_attached_message_is_not_base64_encoded() {
        let mut m = message();
        let original = "From: Carol <carol@example.test>\nSubject: Quý 3\n\nHello\n";
        m.attachments = vec![OutgoingAttachment {
            name: "Quý 3.eml".into(),
            content_type: "message/rfc822".into(),
            data: original.as_bytes().to_vec(),
            content_id: None,
        }];
        let raw = build(&m, 0, &Counter, Copy::Delivery);
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(text.contains("Content-Type: message/rfc822\r\n"));
        assert!(text.contains("Content-Transfer-Encoding: 8bit\r\n"));
        assert!(text.contains("Subject: Quý 3\r\n\r\nHello\r\n"));
        let parsed = parse(&raw);
        assert_eq!(
            parsed.messages().len(),
            2,
            "the attachment is a nested message"
        );
        let inner = parsed.messages().nth(1).unwrap();
        assert_eq!(inner.subject(), Some("Quý 3"));

        m.attachments[0].data = b"Subject: plain\r\n\r\nHi\r\n".to_vec();
        let text = String::from_utf8(build(&m, 0, &Counter, Copy::Delivery)).unwrap();
        assert!(text.contains("Content-Transfer-Encoding: 7bit\r\n"));
    }

    #[test]
    fn attachments_and_imip_parts() {
        let mut m = message();
        m.attachments = vec![
            OutgoingAttachment {
                name: "báo cáo.pdf".into(),
                content_type: "application/pdf".into(),
                data: (0..=255).collect(),
                content_id: None,
            },
            OutgoingAttachment {
                name: "invite.ics".into(),
                content_type: "text/calendar; method=REPLY".into(),
                data: b"BEGIN:VCALENDAR\r\nEND:VCALENDAR\r\n".to_vec(),
                content_id: None,
            },
        ];
        let raw = build(&m, 0, &Counter, Copy::Delivery);
        let parsed = parse(&raw);
        let pdf = parsed
            .attachments()
            .find(|a| a.attachment_name() == Some("báo cáo.pdf"))
            .unwrap();
        assert_eq!(
            pdf.decoded().as_ref(),
            (0..=255).collect::<Vec<u8>>().as_slice()
        );
        let text = String::from_utf8(raw).unwrap();
        assert!(text.contains("multipart/mixed"));
        assert!(text.contains("Content-Type: text/calendar; method=REPLY; charset=utf-8"));
        // The calendar part sits inside the alternative, before its end.
        let alt_end = text.find("--=_000102030405060708090a0b--").unwrap();
        assert!(text.find("text/calendar").unwrap() < alt_end);
    }

    #[test]
    fn quoted_printable_breaks_long_lines_and_encodes_edges() {
        let long = "a".repeat(200);
        let qp = quoted_printable(long.as_bytes());
        assert!(qp.lines().all(|l| l.len() <= 76));
        assert_eq!(qp.replace("=\r\n", "").trim_end(), long);
        assert_eq!(quoted_printable(b"x \n.y"), "x=20\r\n=2Ey\r\n");
    }

    #[test]
    fn dates_and_base64() {
        assert_eq!(rfc5322_date(0), "Thu, 1 Jan 1970 00:00:00 +0000");
        assert_eq!(rfc5322_date(951_782_400), "Tue, 29 Feb 2000 00:00:00 +0000");
        assert_eq!(imap_date(0), "01-Jan-1970 00:00:00 +0000");
        assert_eq!(imap_date(951_782_400 + 3_661), "29-Feb-2000 01:01:01 +0000");
        assert_eq!(base64(b"Ma"), "TWE=");
        assert_eq!(base64(b"Man"), "TWFu");
        assert_eq!(base64(b"M"), "TQ==");
    }

    #[test]
    fn line_breaks_cannot_add_header_fields() {
        let mut m = message();
        m.to = vec![addr(None, "bob@example.test\r\nBcc: spy@example.test")];
        m.message_id = "m1@example.test>\r\nX-Injected: 1".into();
        m.references = vec!["r0@example.test\nX-Injected: 2".into()];
        m.in_reply_to = vec!["p1@example.test\rX-Injected: 3".into()];
        let raw = build(&m, 0, &Counter, Copy::Delivery);
        let text = String::from_utf8(raw).unwrap();
        let header = &text[..text.find("\r\n\r\n").unwrap()];
        for line in header.split("\r\n") {
            assert!(
                !line.starts_with("Bcc:") && !line.starts_with("X-Injected"),
                "injected header line: {line}"
            );
            assert!(!line.contains('\r') && !line.contains('\n'));
        }
    }

    #[test]
    fn long_subjects_fold_into_short_encoded_words() {
        let mut m = message();
        m.subject = "Tiếng Việt ".repeat(12);
        let raw = build(&m, 0, &Counter, Copy::Delivery);
        let text = String::from_utf8(raw.clone()).unwrap();
        let header_end = text.find("\r\n\r\n").unwrap();
        assert!(text[..header_end].lines().all(|l| l.len() <= 78));
        assert_eq!(parse(&raw).subject(), Some(m.subject.as_str()));
    }

    /// Gives each boundary its own bytes, as a real source would.
    struct Rising(std::cell::Cell<u8>);
    impl Random for Rising {
        fn fill_bytes(&self, buf: &mut [u8]) {
            let n = self.0.get();
            self.0.set(n.wrapping_add(1));
            buf.fill(n);
        }
    }

    #[test]
    fn a_remote_picture_keeps_its_address() {
        let mut m = message();
        let address = format!(
            "https://img.example.test/{}.png?a=1&amp;b=2",
            "x".repeat(200)
        );
        m.html = format!("<p><img src=\"{address}\" alt=\"Logo\"></p>");
        let raw = build(&m, 0, &Counter, Copy::Delivery);
        assert_eq!(parse(&raw).body_html(0).as_deref(), Some(m.html.as_str()));
    }

    #[test]
    fn inline_pictures_go_into_multipart_related_with_the_html() {
        let mut m = message();
        m.html = "<p>Hi</p><img src=\"cid:image1.m1@example.test\" alt=\"Logo\">".into();
        m.attachments = vec![
            OutgoingAttachment {
                name: "report.pdf".into(),
                content_type: "application/pdf".into(),
                data: b"%PDF".to_vec(),
                content_id: None,
            },
            OutgoingAttachment {
                name: "image1.png".into(),
                content_type: "image/png".into(),
                data: vec![0x89, b'P', b'N', b'G', 0, 1, 2],
                content_id: Some("image1.m1@example.test".into()),
            },
        ];
        let raw = build(&m, 0, &Rising(std::cell::Cell::new(1)), Copy::Delivery);
        let text = String::from_utf8(raw.clone()).unwrap();
        // mixed > alternative > (plain, related > (html, picture)), pdf.
        let mixed = text.find("multipart/mixed").unwrap();
        let alternative = text.find("multipart/alternative").unwrap();
        let related = text.find("multipart/related").unwrap();
        let html = text.find("Content-Type: text/html").unwrap();
        let picture = text.find("Content-ID: <image1.m1@example.test>").unwrap();
        let pdf = text.find("application/pdf").unwrap();
        assert!(mixed < alternative && alternative < related && related < html);
        assert!(html < picture && picture < pdf);
        assert!(text.contains("Content-Disposition: inline; filename=\"image1.png\""));
        let parsed = parse(&raw);
        let part = parsed
            .parts()
            .find(|p| p.content_id() == Some("image1.m1@example.test"))
            .unwrap();
        assert_eq!(part.decoded().as_ref(), &[0x89, b'P', b'N', b'G', 0, 1, 2]);
        assert_eq!(parsed.body_html(0).as_deref(), Some(m.html.as_str()));
    }

    #[test]
    fn a_message_without_inline_pictures_has_no_related_part() {
        let raw = build(&message(), 0, &Counter, Copy::Delivery);
        assert!(
            !String::from_utf8(raw)
                .unwrap()
                .contains("multipart/related")
        );
    }
}
