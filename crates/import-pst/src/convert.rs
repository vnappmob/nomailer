//! A PST message ([`MessageBag`]) to an RFC 5322 message.
//!
//! See the architecture document, "P2: PST import", "From PST message to
//! RFC 5322". Nothing here reads files or logs; the result carries counts
//! and classes for the report, never content.

use crate::bag::{
    AttachmentBag, Content, MessageBag, Props, String8Decoding, filetime_to_unix, prop,
};
use crate::mime::{Body, Part, Writer};
use crate::rtf;
use crate::text::{
    code_page, display_name, header_text, html_meta_charset, parameter, rfc5322_date,
};

/// Embedded messages deeper than this are left out.
const MAX_DEPTH: u32 = 8;

/// A message ready for the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Converted {
    pub raw: Vec<u8>,
    /// The Message-ID without angle brackets; used to find the message on
    /// the server again (deduplication).
    pub message_id: String,
    /// JMAP keywords (`$seen`, `$flagged`, …).
    pub keywords: Vec<&'static str>,
    /// Seconds since the Unix epoch.
    pub received_at: Option<i64>,
    /// One class per part that was left out (for the report).
    pub left_out: Vec<&'static str>,
    pub string8: Option<String8Decoding>,
}

/// What became of an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Mail(Converted),
    /// Not a mail item; the class is shortened to its first two parts.
    NotMail(String),
}

/// Converts `bag`. `fallback_id` (without angle brackets) is used as the
/// Message-ID when the message has none; it must be the same every time
/// the same item is converted.
#[must_use]
pub fn convert(bag: &MessageBag, fallback_id: &str) -> Outcome {
    let class = bag.props.text(prop::MESSAGE_CLASS).unwrap_or("IPM.Note");
    if !is_mail_class(class) {
        return Outcome::NotMail(short_class(class));
    }
    let mut left_out = Vec::new();
    let (raw, message_id) = build(bag, fallback_id, 0, &mut left_out);
    Outcome::Mail(Converted {
        raw,
        message_id,
        keywords: keywords(&bag.props),
        received_at: received_at(&bag.props),
        left_out,
        string8: bag.string8,
    })
}

/// Classes imported as mail; see the architecture document.
#[must_use]
pub fn is_mail_class(class: &str) -> bool {
    let c = class.trim().to_ascii_uppercase();
    let under = |prefix: &str| c == prefix || c.starts_with(&format!("{prefix}."));
    c.is_empty()
        || c == "IPM"
        || under("IPM.NOTE")
        || under("IPM.POST")
        || under("IPM.SCHEDULE.MEETING")
        || under("IPM.OUTLOOK.RECALL")
        || under("REPORT")
}

/// The first two parts of a class, so custom form names are not reported.
#[must_use]
pub fn short_class(class: &str) -> String {
    class
        .trim()
        .split('.')
        .take(2)
        .collect::<Vec<_>>()
        .join(".")
}

fn keywords(props: &Props) -> Vec<&'static str> {
    let mut out = Vec::new();
    let flags = props.int(prop::MESSAGE_FLAGS).unwrap_or(0);
    if flags & 0x1 != 0 {
        out.push("$seen");
    }
    if flags & 0x8 != 0 {
        out.push("$draft");
    }
    if props.int(prop::FLAG_STATUS) == Some(2) {
        out.push("$flagged");
    }
    match props.int(prop::LAST_VERB_EXECUTED) {
        Some(102 | 103) => out.push("$answered"),
        Some(104) => out.push("$forwarded"),
        _ => {}
    }
    out
}

fn received_at(props: &Props) -> Option<i64> {
    [
        prop::MESSAGE_DELIVERY_TIME,
        prop::CLIENT_SUBMIT_TIME,
        prop::CREATION_TIME,
    ]
    .into_iter()
    .find_map(|id| props.time(id))
    .map(filetime_to_unix)
}

fn sent_at(props: &Props) -> Option<i64> {
    [
        prop::CLIENT_SUBMIT_TIME,
        prop::MESSAGE_DELIVERY_TIME,
        prop::CREATION_TIME,
    ]
    .into_iter()
    .find_map(|id| props.time(id))
    .map(filetime_to_unix)
}

/// Builds the message; returns it with its Message-ID.
fn build(
    bag: &MessageBag,
    fallback_id: &str,
    depth: u32,
    left_out: &mut Vec<&'static str>,
) -> (Vec<u8>, String) {
    let mut headers = match bag.props.text(prop::TRANSPORT_MESSAGE_HEADERS) {
        Some(block) => transport_headers(block),
        None => Vec::new(),
    };
    let has = |headers: &[(String, String)], name: &str| {
        headers.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
    };

    let message_id = headers
        .iter()
        .find(|(n, _)| n.eq_ignore_ascii_case("Message-ID"))
        .and_then(|(_, v)| bare_id(v))
        .or_else(|| bag.props.text(prop::INTERNET_MESSAGE_ID).and_then(bare_id))
        .unwrap_or_else(|| fallback_id.to_owned());

    // A Message-ID header that is not the id reported would hide the
    // message from the check for copies after a lost response.
    headers.retain(|(n, v)| {
        !n.eq_ignore_ascii_case("Message-ID") || bare_id(v).as_deref() == Some(message_id.as_str())
    });

    if !has(&headers, "From")
        && let Some(from) = sender(&bag.props)
    {
        headers.push(("From".into(), from));
    }
    if headers.is_empty() || !has(&headers, "To") && !has(&headers, "Received") {
        for (kind, name) in [(1, "To"), (2, "Cc"), (3, "Bcc")] {
            if has(&headers, name) {
                continue;
            }
            let list: Vec<String> = bag
                .recipients
                .iter()
                .filter(|r| r.int(prop::RECIPIENT_TYPE).unwrap_or(1) & 0xF == kind)
                .filter_map(address)
                .collect();
            if !list.is_empty() {
                headers.push((name.into(), list.join(",\r\n ")));
            }
        }
    }
    if !has(&headers, "Subject")
        && let Some(subject) = bag.props.text(prop::SUBJECT)
    {
        headers.push(("Subject".into(), header_text(subject)));
    }
    if !has(&headers, "Date")
        && let Some(date) = sent_at(&bag.props)
    {
        headers.push(("Date".into(), rfc5322_date(date)));
    }
    if !has(&headers, "Message-ID") {
        headers.push(("Message-ID".into(), format!("<{message_id}>")));
    }
    for (id, name) in [
        (prop::IN_REPLY_TO_ID, "In-Reply-To"),
        (prop::INTERNET_REFERENCES, "References"),
    ] {
        if !has(&headers, name)
            && let Some(value) = bag.props.text(id)
        {
            headers.push((name.into(), header_text(value)));
        }
    }
    headers.push(("MIME-Version".into(), "1.0".into()));

    let body = body(bag, depth, left_out);
    let mut out = Vec::new();
    Writer::new(format!("{message_id}#{depth}").as_bytes()).write(&headers, &body, &mut out);
    (out, message_id)
}

/// Header fields that describe the body; the rebuilt body replaces them.
const BODY_FIELDS: &[&str] = &[
    "Content-Type",
    "Content-Transfer-Encoding",
    "Content-Disposition",
    "Content-ID",
    "Content-Description",
    "Content-Length",
    "MIME-Version",
];

/// The fields of a received header block, folding kept, line ends made
/// CRLF, body fields dropped.
fn transport_headers(block: &str) -> Vec<(String, String)> {
    let mut fields: Vec<(String, String)> = Vec::new();
    for line in block.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.is_empty() {
            // The end of the header block.
            if fields.is_empty() {
                continue;
            }
            break;
        }
        if line.starts_with([' ', '\t']) {
            if let Some((_, value)) = fields.last_mut() {
                value.push_str("\r\n");
                value.push_str(line);
            }
            continue;
        }
        match line.split_once(':') {
            Some((name, value))
                if !name.is_empty() && name.bytes().all(|b| b.is_ascii_graphic() && b != b':') =>
            {
                fields.push((name.to_owned(), value.trim_start().to_owned()));
            }
            // Not a header field: the block is damaged from here on.
            _ => break,
        }
    }
    fields.retain(|(name, _)| !BODY_FIELDS.iter().any(|f| f.eq_ignore_ascii_case(name)));
    fields
}

/// `<id@host>` or `id@host` to `id@host`.
fn bare_id(value: &str) -> Option<String> {
    let value = value.trim();
    let inner = match (value.find('<'), value.rfind('>')) {
        (Some(a), Some(b)) if a < b => &value[a + 1..b],
        _ => value,
    };
    let inner = inner.trim();
    (!inner.is_empty() && !inner.contains(char::is_whitespace) && inner.is_ascii())
        .then(|| inner.to_owned())
}

/// An SMTP address from an address and its type, or `None` for Exchange
/// and other address types.
fn smtp(address: Option<&str>, kind: Option<&str>) -> Option<String> {
    let address = address?.trim();
    let smtp_type = kind.is_none_or(|k| k.eq_ignore_ascii_case("SMTP"));
    // Only characters that can stand inside `<...>` unquoted: a line break,
    // a bracket or a comma would add headers or recipients.
    let plain = address
        .bytes()
        .all(|b| b.is_ascii_graphic() && !b"<>()[],;:\\\"".contains(&b));
    (smtp_type && address.contains('@') && !address.starts_with('/') && plain)
        .then(|| address.to_owned())
}

fn mailbox(name: Option<&str>, address: Option<String>) -> Option<String> {
    let name = name.map(str::trim).filter(|n| !n.is_empty());
    match (name, address) {
        (Some(n), Some(a)) if !n.eq_ignore_ascii_case(&a) => {
            Some(format!("{} <{a}>", display_name(n)))
        }
        (_, Some(a)) => Some(format!("<{a}>")),
        // No usable address: the name as an empty group, never an invented
        // address.
        (Some(n), None) => Some(format!("{}:;", display_name(n))),
        (None, None) => None,
    }
}

fn sender(props: &Props) -> Option<String> {
    let address = props
        .text(prop::SENT_REPRESENTING_SMTP_ADDRESS)
        .and_then(|a| smtp(Some(a), None))
        .or_else(|| {
            smtp(
                props.text(prop::SENT_REPRESENTING_EMAIL_ADDRESS),
                props.text(prop::SENT_REPRESENTING_ADDRTYPE),
            )
        })
        .or_else(|| {
            props
                .text(prop::SENDER_SMTP_ADDRESS)
                .and_then(|a| smtp(Some(a), None))
        })
        .or_else(|| {
            smtp(
                props.text(prop::SENDER_EMAIL_ADDRESS),
                props.text(prop::SENDER_ADDRTYPE),
            )
        });
    let name = props
        .text(prop::SENT_REPRESENTING_NAME)
        .or_else(|| props.text(prop::SENDER_NAME));
    mailbox(name, address)
}

fn address(recipient: &Props) -> Option<String> {
    let address = recipient
        .text(prop::SMTP_ADDRESS)
        .and_then(|a| smtp(Some(a), None))
        .or_else(|| {
            smtp(
                recipient.text(prop::EMAIL_ADDRESS),
                recipient.text(prop::ADDRTYPE),
            )
        });
    mailbox(recipient.text(prop::DISPLAY_NAME), address)
}

fn body(bag: &MessageBag, depth: u32, left_out: &mut Vec<&'static str>) -> Part {
    let plain = bag.props.text(prop::BODY);
    let html = match bag.props.get(prop::HTML) {
        Some(crate::bag::Value::Bytes(b)) if !b.is_empty() => {
            Some(html_part(b.clone(), &bag.props))
        }
        Some(crate::bag::Value::Text(t)) if !t.is_empty() => Some(Part::leaf(
            "text/html; charset=utf-8",
            t.trim_end_matches('\0').as_bytes().to_vec(),
        )),
        _ => None,
    };
    let plain_part = |text: &str| {
        Part::leaf(
            "text/plain; charset=utf-8",
            text.trim_end_matches('\0').as_bytes().to_vec(),
        )
    };

    // Attachments referred to from the HTML by Content-ID go with it in a
    // multipart/related; the rest are attachments of the message.
    let html_bytes = match bag.props.get(prop::HTML) {
        Some(crate::bag::Value::Bytes(b)) => b.as_slice(),
        Some(crate::bag::Value::Text(t)) => t.as_bytes(),
        _ => &[],
    };
    let mut inline = Vec::new();
    let mut attached = Vec::new();
    for attachment in &bag.attachments {
        let cid = attachment.props.text(prop::ATTACH_CONTENT_ID).map(|c| {
            c.trim()
                .trim_start_matches('<')
                .trim_end_matches('>')
                .to_owned()
        });
        let referenced = html.is_some()
            && cid.as_deref().is_some_and(|c| {
                !c.is_empty()
                    && crate::text::find(html_bytes, format!("cid:{c}").as_bytes()).is_some()
            });
        match attachment_part(attachment, cid.as_deref(), referenced, depth, left_out) {
            Some(part) if referenced => inline.push(part),
            Some(part) => attached.push(part),
            None => {}
        }
    }
    for _ in 0..bag.unreadable_attachments {
        left_out.push("unreadable attachment");
    }

    let html = html.map(|h| {
        if inline.is_empty() {
            h
        } else {
            let mut parts = vec![h];
            parts.append(&mut inline);
            Part::multipart("related", parts)
        }
    });
    let main = match (plain, html) {
        (Some(p), Some(h)) => Part::multipart("alternative", vec![plain_part(p), h]),
        (None, Some(h)) => h,
        (Some(p), None) => plain_part(p),
        (None, None) => match bag
            .props
            .bytes(prop::RTF_COMPRESSED)
            .map(compressed_rtf::decompress_rtf)
        {
            Some(Ok(rtf)) => Part::multipart(
                "alternative",
                vec![
                    plain_part(&rtf::to_text(&rtf)),
                    Part::leaf("text/rtf", rtf.into_bytes()),
                ],
            ),
            Some(Err(_)) => {
                left_out.push("unreadable RTF body");
                plain_part("")
            }
            None => plain_part(""),
        },
    };
    if attached.is_empty() {
        main
    } else {
        let mut parts = vec![main];
        parts.append(&mut attached);
        Part::multipart("mixed", parts)
    }
}

/// The HTML body with the best charset label available.
fn html_part(bytes: Vec<u8>, props: &Props) -> Part {
    let bytes = match bytes.iter().rposition(|b| *b != 0) {
        Some(last) => bytes[..=last].to_vec(),
        None => Vec::new(),
    };
    let encoding = props
        .int(prop::INTERNET_CPID)
        .and_then(|cp| u16::try_from(cp).ok())
        .and_then(code_page)
        .or_else(|| html_meta_charset(&bytes))
        .unwrap_or(encoding_rs::UTF_8);
    Part::leaf(format!("text/html; charset={}", encoding.name()), bytes)
}

/// A media type from `PidTagAttachMimeTag` when it is well formed.
fn media_type(tag: Option<&str>) -> String {
    let token = |s: &str| {
        !s.is_empty()
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"!#$&-^_.+".contains(&b))
    };
    match tag.map(str::trim).and_then(|t| t.split_once('/')) {
        // A data attachment is a leaf: a multipart has no boundary here and a
        // message must not be base64 encoded (RFC 2046 section 5.2.1).
        Some((a, _))
            if a.eq_ignore_ascii_case("multipart") || a.eq_ignore_ascii_case("message") =>
        {
            "application/octet-stream".to_owned()
        }
        Some((a, b)) if token(a) && token(b) => {
            format!("{}/{}", a.to_ascii_lowercase(), b.to_ascii_lowercase())
        }
        _ => "application/octet-stream".to_owned(),
    }
}

fn file_name(props: &Props) -> String {
    let name = props
        .text(prop::ATTACH_LONG_FILENAME)
        .or_else(|| props.text(prop::ATTACH_FILENAME))
        .or_else(|| props.text(prop::DISPLAY_NAME))
        .unwrap_or("attachment");
    name.chars()
        .map(|c| {
            if c.is_control() || c == '/' || c == '\\' {
                '_'
            } else {
                c
            }
        })
        .collect()
}

fn attachment_part(
    attachment: &AttachmentBag,
    cid: Option<&str>,
    inline: bool,
    depth: u32,
    left_out: &mut Vec<&'static str>,
) -> Option<Part> {
    let method = attachment.props.int(prop::ATTACH_METHOD);
    let part = match (&attachment.content, method) {
        (Content::Bytes(data), _) => {
            let name = file_name(&attachment.props);
            let media = media_type(attachment.props.text(prop::ATTACH_MIME_TAG));
            Part::leaf(
                format!("{media}; {}", parameter("name", &name)),
                data.clone(),
            )
            .header(
                "Content-Disposition",
                format!(
                    "{}; {}",
                    if inline { "inline" } else { "attachment" },
                    parameter("filename", &name)
                ),
            )
        }
        (Content::Message(embedded), _) => {
            if depth + 1 > MAX_DEPTH {
                left_out.push("embedded message nested too deeply");
                return None;
            }
            for _ in 0..embedded.unreadable_attachments {
                left_out.push("attachment inside an embedded message");
            }
            let mut inner_left_out = Vec::new();
            let mut nested = (**embedded).clone();
            // The crate cannot open these; counted above, not twice.
            nested.unreadable_attachments = 0;
            let (raw, _) = build(
                &nested,
                &format!("embedded.{depth}"),
                depth + 1,
                &mut inner_left_out,
            );
            left_out.append(&mut inner_left_out);
            let subject = embedded.props.text(prop::SUBJECT).unwrap_or("message");
            let name = format!(
                "{}.eml",
                file_name(&Props::new().with(
                    prop::DISPLAY_NAME,
                    crate::bag::Value::Text(subject.to_owned())
                ))
            );
            Part {
                headers: vec![(
                    "Content-Disposition".into(),
                    format!("attachment; {}", parameter("filename", &name)),
                )],
                content_type: "message/rfc822".into(),
                body: Body::Message(raw),
            }
        }
        (Content::Missing, Some(2 | 4 | 7)) => {
            left_out.push("attachment by reference");
            return None;
        }
        (Content::Missing, Some(6)) => {
            left_out.push("OLE attachment");
            return None;
        }
        (Content::Missing, _) => {
            left_out.push("attachment without data");
            return None;
        }
    };
    Some(match cid {
        Some(c) if !c.is_empty() && c.is_ascii() && !c.contains(['<', '>', ' ']) => {
            part.header("Content-ID", format!("<{c}>"))
        }
        _ => part,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bag::Value;

    fn text(s: &str) -> Value {
        Value::Text(s.to_owned())
    }

    /// 2023-11-14 22:13:20 UTC as a FILETIME.
    const T: i64 = (1_700_000_000 + 11_644_473_600) * 10_000_000;

    fn note() -> MessageBag {
        MessageBag {
            props: Props::new()
                .with(prop::MESSAGE_CLASS, text("IPM.Note"))
                .with(prop::SUBJECT, text("Quarterly figures"))
                .with(prop::SENT_REPRESENTING_NAME, text("Alice Example"))
                .with(
                    prop::SENT_REPRESENTING_EMAIL_ADDRESS,
                    text("alice@example.test"),
                )
                .with(prop::SENT_REPRESENTING_ADDRTYPE, text("SMTP"))
                .with(prop::CLIENT_SUBMIT_TIME, Value::Time(T))
                .with(prop::MESSAGE_DELIVERY_TIME, Value::Time(T + 600_000_000))
                .with(prop::INTERNET_MESSAGE_ID, text("<q4@example.test>"))
                .with(prop::BODY, text("Hello Bob\r\n"))
                .with(prop::MESSAGE_FLAGS, Value::Int(1)),
            recipients: vec![
                Props::new()
                    .with(prop::RECIPIENT_TYPE, Value::Int(1))
                    .with(prop::DISPLAY_NAME, text("Bob Example"))
                    .with(prop::ADDRTYPE, text("SMTP"))
                    .with(prop::EMAIL_ADDRESS, text("bob@example.test")),
                Props::new()
                    .with(prop::RECIPIENT_TYPE, Value::Int(2))
                    .with(prop::DISPLAY_NAME, text("Exchange Person"))
                    .with(prop::ADDRTYPE, text("EX"))
                    .with(
                        prop::EMAIL_ADDRESS,
                        text("/O=EXAMPLE/OU=SITE/CN=RECIPIENTS/CN=PERSON"),
                    ),
                Props::new()
                    .with(prop::RECIPIENT_TYPE, Value::Int(2))
                    .with(prop::DISPLAY_NAME, text("Carol"))
                    .with(prop::ADDRTYPE, text("EX"))
                    .with(prop::EMAIL_ADDRESS, text("/O=EXAMPLE/CN=CAROL"))
                    .with(prop::SMTP_ADDRESS, text("carol@example.test")),
            ],
            ..MessageBag::default()
        }
    }

    fn mail(outcome: Outcome) -> Converted {
        match outcome {
            Outcome::Mail(c) => c,
            Outcome::NotMail(class) => panic!("not mail: {class}"),
        }
    }

    fn raw(c: &Converted) -> String {
        String::from_utf8(c.raw.clone()).unwrap()
    }

    fn header_block(raw: &str) -> &str {
        raw.split("\r\n\r\n").next().unwrap()
    }

    #[test]
    fn builds_headers_from_properties() {
        let c = mail(convert(&note(), "fallback@x"));
        let r = raw(&c);
        let h = header_block(&r);
        assert!(
            h.contains("From: Alice Example <alice@example.test>\r\n"),
            "{h}"
        );
        assert!(h.contains("To: Bob Example <bob@example.test>\r\n"), "{h}");
        assert!(
            h.contains("Cc: Exchange Person:;,\r\n Carol <carol@example.test>\r\n"),
            "{h}"
        );
        assert!(h.contains("Subject: Quarterly figures\r\n"));
        assert!(h.contains("Date: Tue, 14 Nov 2023 22:13:20 +0000\r\n"));
        assert!(h.contains("Message-ID: <q4@example.test>\r\n"));
        assert!(h.contains("MIME-Version: 1.0\r\n"));
        assert!(h.contains("Content-Type: text/plain; charset=utf-8\r\n"));
        assert!(
            !r.contains("/O=EXAMPLE"),
            "Exchange addresses are never written"
        );
        assert_eq!(c.message_id, "q4@example.test");
        assert_eq!(c.keywords, vec!["$seen"]);
        assert_eq!(c.received_at, Some(1_700_000_060));
        assert!(r.contains("SGVsbG8gQm9iDQo=\r\n"), "base64 of the body");
        assert!(
            !r.contains('\n') || r.split('\n').all(|l| l.is_empty() || l.ends_with('\r')),
            "CRLF only"
        );
    }

    #[test]
    fn keeps_transport_headers_and_drops_body_fields() {
        let mut bag = note();
        bag.props.insert(
            prop::TRANSPORT_MESSAGE_HEADERS,
            text("Received: from mx.example.test\r\n\tby mx2.example.test; Tue, 14 Nov 2023 22:14:00 +0000\r\nFrom: \"Alice\" <alice@example.test>\r\nTo: bob@example.test\r\nSubject: =?UTF-8?B?w4A=?=\r\nMessage-ID: <hdr@example.test>\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative;\r\n boundary=\"old\"\r\nX-Custom: kept\r\n\r\n"),
        );
        let c = mail(convert(&bag, "fallback@x"));
        let r = raw(&c);
        let h = header_block(&r);
        assert!(h.starts_with("Received: from mx.example.test\r\n\tby mx2.example.test;"));
        assert!(h.contains("From: \"Alice\" <alice@example.test>\r\n"));
        assert!(h.contains("Subject: =?UTF-8?B?w4A=?=\r\n"));
        assert!(h.contains("X-Custom: kept\r\n"));
        assert!(!h.contains("boundary=\"old\""));
        assert_eq!(h.matches("MIME-Version").count(), 1);
        assert_eq!(h.matches("Subject").count(), 1);
        assert!(
            !h.contains("Cc:"),
            "recipients come from the received header"
        );
        assert_eq!(c.message_id, "hdr@example.test");
    }

    #[test]
    fn missing_message_id_uses_the_fallback() {
        let mut bag = note();
        bag.props = {
            let mut p = Props::new();
            for id in [prop::MESSAGE_CLASS, prop::SUBJECT, prop::BODY] {
                p.insert(id, bag.props.get(id).unwrap().clone());
            }
            p
        };
        let c = mail(convert(&bag, "pst.1.2@import.nomailer.invalid"));
        assert_eq!(c.message_id, "pst.1.2@import.nomailer.invalid");
        assert!(raw(&c).contains("Message-ID: <pst.1.2@import.nomailer.invalid>\r\n"));
        assert_eq!(c.received_at, None);
        assert!(c.keywords.is_empty());
    }

    #[test]
    fn non_ascii_subject_and_names_are_encoded() {
        let mut bag = note();
        bag.props.insert(prop::SUBJECT, text("Báo cáo quý"));
        bag.props
            .insert(prop::SENT_REPRESENTING_NAME, text("Nguyễn Văn A"));
        let r = raw(&mail(convert(&bag, "f@x")));
        let h = header_block(&r);
        assert!(h.is_ascii());
        assert!(h.contains("Subject: =?UTF-8?B?"));
        assert!(h.contains("From: =?UTF-8?B?"));
    }

    #[test]
    fn html_and_plain_make_an_alternative_with_inline_images_related() {
        let mut bag = note();
        bag.props.insert(
            prop::HTML,
            Value::Bytes(b"<html><body><img src=\"cid:logo@1\">Hi</body></html>\0".to_vec()),
        );
        bag.props.insert(prop::INTERNET_CPID, Value::Int(65001));
        bag.attachments = vec![
            AttachmentBag {
                props: Props::new()
                    .with(prop::ATTACH_METHOD, Value::Int(1))
                    .with(prop::ATTACH_LONG_FILENAME, text("logo.png"))
                    .with(prop::ATTACH_MIME_TAG, text("image/png"))
                    .with(prop::ATTACH_CONTENT_ID, text("logo@1")),
                content: Content::Bytes(vec![1, 2, 3]),
            },
            AttachmentBag {
                props: Props::new()
                    .with(prop::ATTACH_METHOD, Value::Int(1))
                    .with(prop::ATTACH_LONG_FILENAME, text("báo cáo.pdf"))
                    .with(prop::ATTACH_MIME_TAG, text("not a type")),
                content: Content::Bytes(b"%PDF".to_vec()),
            },
        ];
        let c = mail(convert(&bag, "f@x"));
        let r = raw(&c);
        let mixed = r.find("multipart/mixed").unwrap();
        let alt = r.find("multipart/alternative").unwrap();
        let related = r.find("multipart/related").unwrap();
        assert!(mixed < alt && alt < related);
        assert!(r.contains("Content-Type: text/html; charset=UTF-8\r\n"));
        assert!(r.contains("Content-Disposition: inline; filename=\"logo.png\"\r\nContent-ID: <logo@1>\r\nContent-Type: image/png; name=\"logo.png\"\r\n"));
        assert!(r.contains(
            "Content-Type: application/octet-stream; name*=UTF-8''b%C3%A1o%20c%C3%A1o.pdf\r\n"
        ));
        assert!(r.contains(
            "Content-Disposition: attachment; filename*=UTF-8''b%C3%A1o%20c%C3%A1o.pdf\r\n"
        ));
        assert!(c.left_out.is_empty());
        // Boundaries are balanced.
        for line in r
            .lines()
            .filter(|l| l.starts_with("Content-Type: multipart/"))
        {
            let b = line
                .split("boundary=\"")
                .nth(1)
                .unwrap()
                .trim_end_matches('"');
            assert!(r.contains(&format!("--{b}--\r\n")));
        }
    }

    #[test]
    fn html_charset_comes_from_meta_when_there_is_no_code_page() {
        let mut bag = note();
        bag.props.insert(prop::BODY, text(""));
        bag.props.insert(
            prop::HTML,
            Value::Bytes(b"<meta charset=\"windows-1258\"><p>x</p>".to_vec()),
        );
        let r = raw(&mail(convert(&bag, "f@x")));
        assert!(r.contains("Content-Type: text/html; charset=windows-1258\r\n"));
        assert!(!r.contains("multipart/alternative"));
    }

    #[test]
    fn embedded_messages_become_message_rfc822() {
        let mut inner = note();
        inner.props.insert(prop::SUBJECT, text("Inner"));
        inner.unreadable_attachments = 2;
        let mut bag = note();
        bag.attachments = vec![AttachmentBag {
            props: Props::new().with(prop::ATTACH_METHOD, Value::Int(5)),
            content: Content::Message(Box::new(inner)),
        }];
        let c = mail(convert(&bag, "f@x"));
        let r = raw(&c);
        assert!(r.contains("Content-Type: message/rfc822\r\nContent-Transfer-Encoding: 7bit\r\n"));
        assert!(r.contains("Content-Disposition: attachment; filename=\"Inner.eml\"\r\n"));
        assert!(r.contains("Subject: Inner\r\n"));
        assert_eq!(c.left_out, vec!["attachment inside an embedded message"; 2]);
    }

    #[test]
    fn attachments_without_data_are_counted() {
        let mut bag = note();
        bag.unreadable_attachments = 1;
        bag.attachments = vec![
            AttachmentBag {
                props: Props::new().with(prop::ATTACH_METHOD, Value::Int(2)),
                content: Content::Missing,
            },
            AttachmentBag {
                props: Props::new().with(prop::ATTACH_METHOD, Value::Int(6)),
                content: Content::Missing,
            },
        ];
        let c = mail(convert(&bag, "f@x"));
        assert_eq!(
            c.left_out,
            vec![
                "attachment by reference",
                "OLE attachment",
                "unreadable attachment"
            ]
        );
        assert!(!raw(&c).contains("multipart/mixed"));
    }

    #[test]
    fn rtf_only_bodies_keep_the_rtf_and_add_text() {
        let rtf = r"{\rtf1\ansi Hello\par world}";
        let compressed = compressed_rtf::compress_rtf(rtf).unwrap();
        let mut bag = note();
        bag.props = Props::new()
            .with(prop::MESSAGE_CLASS, text("IPM.Note"))
            .with(prop::RTF_COMPRESSED, Value::Bytes(compressed));
        let r = raw(&mail(convert(&bag, "f@x")));
        assert!(r.contains("multipart/alternative"));
        assert!(r.contains("Content-Type: text/rtf\r\n"));
        // "Hello\nworld" in base64.
        assert!(r.contains("SGVsbG8Kd29ybGQ="));
    }

    #[test]
    fn keywords_and_classes() {
        let mut bag = note();
        bag.props.insert(prop::MESSAGE_FLAGS, Value::Int(0x8));
        bag.props.insert(prop::FLAG_STATUS, Value::Int(2));
        bag.props.insert(prop::LAST_VERB_EXECUTED, Value::Int(104));
        assert_eq!(
            mail(convert(&bag, "f@x")).keywords,
            vec!["$draft", "$flagged", "$forwarded"]
        );
        for class in [
            "IPM.Note",
            "IPM.Note.SMIME.MultipartSigned",
            "IPM.Schedule.Meeting.Request",
            "REPORT.IPM.Note.NDR",
            "IPM.Post",
            "ipm.note",
        ] {
            assert!(is_mail_class(class), "{class}");
        }
        for class in [
            "IPM.Contact",
            "IPM.Appointment",
            "IPM.Task",
            "IPM.StickyNote",
            "IPM.Microsoft.SniffData",
            "IPM.Notes",
        ] {
            assert!(!is_mail_class(class), "{class}");
        }
        bag.props
            .insert(prop::MESSAGE_CLASS, text("IPM.Contact.Custom.Form"));
        assert_eq!(convert(&bag, "f@x"), Outcome::NotMail("IPM.Contact".into()));
    }

    #[test]
    fn header_injection_through_properties_is_not_possible() {
        let mut bag = note();
        bag.props
            .insert(prop::SUBJECT, text("Hi\r\nBcc: victim@example.test"));
        bag.props
            .insert(prop::SENT_REPRESENTING_NAME, text("Eve\r\nX-Evil: 1"));
        let r = raw(&mail(convert(&bag, "f@x")));
        let h = header_block(&r);
        assert!(!h.contains("\r\nBcc:"));
        assert!(!h.contains("\r\nX-Evil:"));
    }
}
