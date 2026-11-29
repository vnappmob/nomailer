//! The message list fields of a downloaded message, from its header (`TOP
//! <n> 0`). RFC 2047 encoded words are decoded by `mail-parser`, the parser
//! the core already uses.

use std::collections::BTreeSet;

use mail_parser::{AddressList, MessageParser};
use nomailer_core::backend::mail::{EmailAddress, EmailSummary, RemoteEmailId, RemoteMailboxId};

use crate::account::INBOX;

fn addresses(list: Option<AddressList<'_>>) -> Vec<EmailAddress> {
    list.map(|list| {
        list.mailboxes()
            .filter_map(|m| {
                m.address().map(|email| EmailAddress {
                    name: m.name().map(str::to_owned),
                    email: email.to_owned(),
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Summarises a message from its header. `now` (seconds) stands in for a
/// `Date` that is missing or unreadable.
pub(crate) fn summarize(id: &RemoteEmailId, header: &[u8], size: u64, now: i64) -> EmailSummary {
    let parsed = MessageParser::default().parse_headers(header);
    let message_id = parsed
        .as_ref()
        .and_then(|m| m.message_id())
        .map(str::to_owned);
    let references: Vec<String> = parsed
        .as_ref()
        .and_then(|m| m.references())
        .map(|ids| ids.iter().map(ToString::to_string).collect())
        .unwrap_or_default();
    let in_reply_to = parsed
        .as_ref()
        .and_then(|m| m.in_reply_to())
        .and_then(|ids| ids.iter().next().map(ToString::to_string));
    // The parent chain for the core's local threading (RFC 5256 section 3):
    // `References`, else the first message id of `In-Reply-To`.
    let references = if references.is_empty() {
        in_reply_to.into_iter().collect()
    } else {
        references
    };
    EmailSummary {
        importance: nomailer_core::importance::Importance::of(header),
        id: id.clone(),
        mailboxes: vec![RemoteMailboxId(INBOX.into())],
        message_id,
        thread_id: None,
        references,
        subject: parsed.as_ref().and_then(|m| m.subject()).map(str::to_owned),
        from: addresses(parsed.as_ref().and_then(|m| m.from())),
        to: addresses(parsed.as_ref().and_then(|m| m.to())),
        cc: addresses(parsed.as_ref().and_then(|m| m.cc())),
        received_at: Some(
            parsed
                .as_ref()
                .and_then(|m| m.date())
                .map_or(now, |d| d.to_timestamp()),
        ),
        keywords: BTreeSet::new(),
        size,
        preview: None,
        has_attachment: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_fields_the_list_needs() {
        let header = b"From: =?UTF-8?Q?Ng=C6=B0=E1=BB=9Di_G=E1=BB=ADi?= <sender@example.test>\r\n\
To: user@example.test, other@example.test\r\n\
Subject: =?UTF-8?Q?Caf=C3=A9?=\r\n\
Message-ID: <m2@example.test>\r\n\
In-Reply-To: <m1@example.test>\r\n\
References: <root@example.test> <m1@example.test>\r\n\
Date: Mon, 02 Jan 2027 10:00:00 +0000\r\n\r\n";
        let s = summarize(&RemoteEmailId("u:1".into()), header, 1234, 5);
        assert_eq!(s.subject.as_deref(), Some("Café"));
        assert_eq!(s.from[0].email, "sender@example.test");
        assert_eq!(s.to.len(), 2);
        assert_eq!(s.message_id.as_deref(), Some("m2@example.test"));
        assert_eq!(s.references, ["root@example.test", "m1@example.test"]);
        assert!(s.thread_id.is_none());
        assert_eq!(s.received_at, Some(1_798_884_000));
        assert_eq!(s.size, 1234);
        assert!(s.keywords.is_empty());
    }

    #[test]
    fn importance_is_read_from_the_downloaded_header() {
        use nomailer_core::importance::Importance;
        let level = |fields: &str| {
            let header = format!("Subject: x\r\n{fields}\r\n\r\n");
            summarize(&RemoteEmailId("u:9".into()), header.as_bytes(), 1, 0).importance
        };
        assert_eq!(level("Importance: High\r\n"), Importance::High);
        assert_eq!(level("X-Priority: 5 (Lowest)\r\n"), Importance::Low);
        assert_eq!(level("Priority: urgent\r\n"), Importance::High);
        assert_eq!(level(""), Importance::Normal);
    }

    #[test]
    fn in_reply_to_stands_in_for_missing_references() {
        let header = b"Message-ID: <m3@example.test>\r\n\
In-Reply-To: <m2@example.test> <other@example.test>\r\n\r\n";
        let s = summarize(&RemoteEmailId("u:3".into()), header, 1, 0);
        assert_eq!(s.references, ["m2@example.test"]);
    }

    #[test]
    fn a_message_without_headers_still_has_a_row() {
        let s = summarize(&RemoteEmailId("u:2".into()), b"\r\n", 10, 77);
        assert_eq!(s.received_at, Some(77));
        assert!(s.references.is_empty());
        assert!(s.subject.is_none());
    }
}
