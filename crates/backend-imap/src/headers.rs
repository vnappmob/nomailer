//! Header text from `ENVELOPE` and `BODY[HEADER.FIELDS]`, which IMAP
//! returns raw: RFC 2047 encoded words are decoded here with `mail-parser`,
//! the parser the core already uses.

use mail_parser::MessageParser;

/// Decodes encoded words in raw header text, for example a subject or a
/// display name. Undecodable text is returned as it came, lossily.
pub(crate) fn decode_text(raw: &[u8]) -> String {
    let mut message = b"Subject: ".to_vec();
    message.extend(raw.iter().filter(|&&b| b != b'\r' && b != b'\n'));
    message.extend_from_slice(b"\r\n\r\n");
    MessageParser::default()
        .parse(&message)
        .and_then(|m| m.subject().map(str::to_owned))
        .unwrap_or_else(|| String::from_utf8_lossy(raw).trim().to_owned())
}

/// The message ids in a `Message-ID` or `In-Reply-To` value, without angle
/// brackets, in order.
pub(crate) fn message_ids(raw: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(raw);
    let mut ids = Vec::new();
    let mut rest = text.as_ref();
    while let Some(start) = rest.find('<') {
        let Some(len) = rest[start + 1..].find('>') else {
            break;
        };
        let id = rest[start + 1..start + 1 + len].trim();
        if !id.is_empty() {
            ids.push(id.to_owned());
        }
        rest = &rest[start + 2 + len..];
    }
    if ids.is_empty() {
        let bare = text.trim();
        if !bare.is_empty() && !bare.contains(char::is_whitespace) {
            ids.push(bare.to_owned());
        }
    }
    ids
}

/// The ids of a `References` field from `BODY[HEADER.FIELDS (REFERENCES)]`,
/// oldest first.
pub(crate) fn references(header: &[u8]) -> Vec<String> {
    let Some(message) = MessageParser::default().parse_headers(header) else {
        return Vec::new();
    };
    message
        .references()
        .map(|ids| ids.iter().map(ToString::to_string).collect())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encoded_words_are_decoded() {
        assert_eq!(decode_text(b"=?UTF-8?Q?Caf=C3=A9?="), "Café");
        assert_eq!(decode_text(b"Plain subject"), "Plain subject");
        assert_eq!(
            decode_text(b"=?utf-8?B?Tmd1eeG7hW4=?= =?utf-8?B?IFbEg24=?="),
            "Nguyễn Văn"
        );
    }

    #[test]
    fn message_ids_lose_their_brackets() {
        assert_eq!(message_ids(b"<a@example.test>"), ["a@example.test"]);
        assert_eq!(
            message_ids(b"<a@example.test> <b@example.test>"),
            ["a@example.test", "b@example.test"]
        );
        assert_eq!(message_ids(b"bare@example.test"), ["bare@example.test"]);
        assert!(message_ids(b"").is_empty());
    }

    #[test]
    fn references_are_read_in_order() {
        let header = b"References: <root@example.test>\r\n <mid@example.test>\r\n\r\n";
        assert_eq!(
            references(header),
            ["root@example.test", "mid@example.test"]
        );
        assert!(references(b"\r\n").is_empty());
    }
}
