//! Independent checks of the converter on hand-built bags: header
//! injection, MIME structure, Message-ID agreement and hostile input.
//! Everything is synthetic.

// Helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use mail_parser::MessageParser;
use nomailer_import_pst::bag::{AttachmentBag, Content, MessageBag, Props, Value, prop};
use nomailer_import_pst::{Converted, Outcome, convert};

fn text(s: &str) -> Value {
    Value::Text(s.to_owned())
}

fn note() -> MessageBag {
    MessageBag {
        props: Props::new()
            .with(prop::MESSAGE_CLASS, text("IPM.Note"))
            .with(prop::SUBJECT, text("Subject"))
            .with(prop::SENT_REPRESENTING_NAME, text("Alice"))
            .with(
                prop::SENT_REPRESENTING_EMAIL_ADDRESS,
                text("alice@example.test"),
            )
            .with(prop::SENT_REPRESENTING_ADDRTYPE, text("SMTP"))
            .with(prop::INTERNET_MESSAGE_ID, text("<id1@example.test>"))
            .with(prop::BODY, text("Hello\r\n")),
        recipients: vec![
            Props::new()
                .with(prop::RECIPIENT_TYPE, Value::Int(1))
                .with(prop::DISPLAY_NAME, text("Bob"))
                .with(prop::ADDRTYPE, text("SMTP"))
                .with(prop::EMAIL_ADDRESS, text("bob@example.test")),
        ],
        ..MessageBag::default()
    }
}

fn mail(bag: &MessageBag) -> Converted {
    match convert(bag, "fallback@example.test") {
        Outcome::Mail(c) => c,
        Outcome::NotMail(class) => panic!("not mail: {class}"),
    }
}

fn header_block(raw: &[u8]) -> String {
    let raw = String::from_utf8_lossy(raw).into_owned();
    raw.split("\r\n\r\n").next().unwrap().to_owned()
}

fn data_attachment(tag: &str) -> AttachmentBag {
    AttachmentBag {
        props: Props::new()
            .with(prop::ATTACH_METHOD, Value::Int(1))
            .with(prop::ATTACH_LONG_FILENAME, text("file.bin"))
            .with(prop::ATTACH_MIME_TAG, text(tag)),
        content: Content::Bytes(vec![1, 2, 3, 4]),
    }
}

/// Every header line of the block, unfolded lines excluded.
fn has_header_line(block: &str, prefix: &str) -> bool {
    block.split("\r\n").any(|l| l.starts_with(prefix))
}

#[test]
fn line_breaks_in_a_recipient_address_cannot_add_headers() {
    let mut bag = note();
    bag.recipients[0].insert(
        prop::EMAIL_ADDRESS,
        text("bob@example.test\r\nBcc: victim@example.test"),
    );
    let h = header_block(&mail(&bag).raw);
    assert!(!has_header_line(&h, "Bcc:"), "{h}");
}

#[test]
fn line_breaks_in_a_sender_address_cannot_add_headers() {
    let mut bag = note();
    bag.props.insert(
        prop::SENT_REPRESENTING_EMAIL_ADDRESS,
        text("alice@example.test\r\nX-Evil: 1"),
    );
    let h = header_block(&mail(&bag).raw);
    assert!(!has_header_line(&h, "X-Evil:"), "{h}");
}

#[test]
fn an_address_cannot_close_its_angle_brackets_and_add_a_recipient() {
    let mut bag = note();
    bag.recipients[0].insert(
        prop::EMAIL_ADDRESS,
        text("bob@example.test>, <evil@example.test"),
    );
    let c = mail(&bag);
    let parsed = MessageParser::default().parse(&c.raw).unwrap();
    let to = parsed.to().map_or(0, |list| list.mailboxes().count());
    assert!(to <= 1, "one recipient row became {to} recipients");
}

#[test]
fn the_message_id_in_the_header_is_the_one_reported() {
    // A damaged Message-ID header: the converter reports another id, and
    // the server must see that same id or a lost response cannot be settled.
    let mut bag = note();
    bag.props.insert(
        prop::TRANSPORT_MESSAGE_HEADERS,
        text("From: alice@example.test\r\nTo: bob@example.test\r\nMessage-ID: <a b@example.test>\r\n\r\n"),
    );
    bag.props
        .insert(prop::INTERNET_MESSAGE_ID, text("<good@example.test>"));
    let c = mail(&bag);
    let parsed = MessageParser::default().parse(&c.raw).unwrap();
    assert_eq!(parsed.message_id(), Some(c.message_id.as_str()));
}

#[test]
fn an_embedded_message_with_the_parents_message_id_keeps_its_own_boundaries() {
    let mut inner = note();
    inner
        .props
        .insert(prop::HTML, Value::Bytes(b"<p>x</p>".to_vec()));
    // Same Message-ID as the parent (note() gives both id1).
    let mut bag = note();
    bag.attachments = vec![AttachmentBag {
        props: Props::new().with(prop::ATTACH_METHOD, Value::Int(5)),
        content: Content::Message(Box::new(inner)),
    }];
    let c = mail(&bag);
    let raw = String::from_utf8(c.raw).unwrap();
    let boundary = raw
        .split("boundary=\"")
        .nth(1)
        .unwrap()
        .split('"')
        .next()
        .unwrap();
    // multipart/mixed: the body and the embedded message, then the end.
    assert_eq!(
        raw.matches(&format!("--{boundary}\r\n")).count(),
        2,
        "the embedded message repeats the parent's boundary"
    );
}

#[test]
fn a_data_attachment_is_never_written_as_a_multipart_or_a_message() {
    for tag in ["multipart/appledouble", "multipart/mixed", "message/rfc822"] {
        let mut bag = note();
        bag.attachments = vec![data_attachment(tag)];
        let raw = String::from_utf8(mail(&bag).raw).unwrap();
        // The attachment's own Content-Type is the one before its base64.
        let ct = raw
            .lines()
            .filter(|l| l.starts_with("Content-Type: "))
            .nth(2)
            .unwrap_or_default();
        assert!(
            !ct.starts_with("Content-Type: multipart/")
                && !ct.starts_with("Content-Type: message/"),
            "{tag}: {ct}"
        );
    }
}

#[test]
fn extreme_values_never_panic() {
    for t in [i64::MIN, -1, 0, i64::MAX, 116_444_736_000_000_000] {
        let mut bag = note();
        bag.props.insert(prop::CLIENT_SUBMIT_TIME, Value::Time(t));
        bag.props
            .insert(prop::MESSAGE_DELIVERY_TIME, Value::Time(t));
        bag.props.insert(prop::MESSAGE_FLAGS, Value::Int(i64::MIN));
        bag.props.insert(prop::FLAG_STATUS, Value::Int(i64::MAX));
        bag.props.insert(prop::INTERNET_CPID, Value::Int(i64::MAX));
        bag.props.insert(prop::HTML, Value::Bytes(vec![0, 0, 0]));
        let _ = mail(&bag);
    }
}

#[test]
fn random_rtf_never_panics() {
    // Deterministic pseudo-random documents built from RTF's own symbols.
    let alphabet: &[u8] = b"{}\\'u-0123456789abcdef ~*\r\n\xc3\xa9par";
    let mut seed = 0x1234_5678_u64;
    for _ in 0..3000 {
        let mut doc = String::from("{\\rtf1\\ansi");
        let len = {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            (seed >> 33) as usize % 200
        };
        let mut bytes = Vec::new();
        for _ in 0..len {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            bytes.push(alphabet[(seed >> 33) as usize % alphabet.len()]);
        }
        doc.push_str(&String::from_utf8_lossy(&bytes));
        let Ok(compressed) = compressed_rtf::compress_rtf(&doc) else {
            continue;
        };
        let mut bag = note();
        bag.props = Props::new()
            .with(prop::MESSAGE_CLASS, text("IPM.Note"))
            .with(prop::RTF_COMPRESSED, Value::Bytes(compressed));
        let _ = mail(&bag);
    }
}
