//! Attachments of a stored message.
//!
//! The raw message is already in the store once it has been opened, so the
//! attachments are read from it rather than fetched again (see the
//! architecture document, "P1: attachments"). Nothing here touches the file
//! system; the shell asks for the bytes and decides where they go
//! (invariant 3).

use mail_parser::MessageParser;

/// One attachment of a message, as listed in the reading pane.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttachmentInfo {
    /// Position among the message's attachments; stable for a given raw
    /// message and the key for [`extract`].
    pub index: usize,
    /// A file name that is safe to offer to the user: no directory part and
    /// no control characters.
    pub name: String,
    pub content_type: String,
    /// Size of the decoded content in bytes.
    pub size: usize,
    /// Marked inline or referenced by a `Content-ID` (a picture in the body).
    pub inline: bool,
    /// The body shows this part as a picture through a `cid:` reference
    /// (card p4-18); the reader leaves it out of the list unless asked.
    /// Set by [`crate::message::render`]; [`list`] alone never sets it.
    pub shown_in_body: bool,
}

/// Characters that change how a name is displayed without showing
/// themselves: zero-width characters, the byte order mark, and the
/// bidirectional overrides and isolates. `invoice\u{202E}fdp.exe` reads as
/// `invoiceexe.pdf` otherwise.
fn is_invisible_format(c: char) -> bool {
    matches!(
        c,
        '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}' | '\u{FEFF}' | '\u{061C}'
    )
}

/// Makes a name from a message safe to use as a file name: keeps the last
/// path component, drops control characters and characters that Windows
/// and macOS do not allow, and never returns an empty name.
#[must_use]
pub fn safe_file_name(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or("");
    let cleaned: String = last
        .chars()
        .filter(|c| {
            !c.is_control()
                && !is_invisible_format(*c)
                && !matches!(c, ':' | '*' | '?' | '"' | '<' | '>' | '|')
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim();
    let cleaned = shorten_keeping_extension(cleaned, MAX_NAME_BYTES);
    if cleaned.is_empty() {
        "attachment".to_owned()
    } else {
        cleaned
    }
}

/// The longest name [`safe_file_name`] returns, in UTF-8 bytes: file systems
/// limit names in bytes (255 on macOS and Linux), and this leaves room for a
/// " (2)" the shell may add.
pub const MAX_NAME_BYTES: usize = 180;

/// The longest prefix of `s` that fits in `max` bytes, cut on a character
/// boundary.
#[must_use]
pub fn truncate_bytes(s: &str, max: usize) -> &str {
    if s.len() <= max {
        return s;
    }
    let mut end = max;
    while !s.is_char_boundary(end) {
        end -= 1;
    }
    &s[..end]
}

/// `name` cut to `max` bytes; a short extension (`.pdf`) is kept.
fn shorten_keeping_extension(name: &str, max: usize) -> String {
    if name.len() <= max {
        return name.to_owned();
    }
    match name.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() && ext.len() <= 16 && !ext.contains(' ') => {
            let stem = truncate_bytes(stem, max - ext.len() - 1).trim_end();
            format!("{stem}.{ext}")
        }
        _ => truncate_bytes(name, max).trim_end().to_owned(),
    }
}

/// A media type for a file name, from its extension; unknown extensions are
/// `application/octet-stream`. The file's content is never inspected.
#[must_use]
pub fn guess_content_type(name: &str) -> &'static str {
    let extension = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    match extension.as_str() {
        "txt" | "log" => "text/plain",
        "csv" => "text/csv",
        "html" | "htm" => "text/html",
        "pdf" => "application/pdf",
        "zip" => "application/zip",
        "json" => "application/json",
        "xml" => "application/xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "svg" => "image/svg+xml",
        "doc" => "application/msword",
        "docx" => "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        "xls" => "application/vnd.ms-excel",
        "xlsx" => "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet",
        "ppt" => "application/vnd.ms-powerpoint",
        "pptx" => "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        "mp3" => "audio/mpeg",
        "mp4" => "video/mp4",
        "eml" => "message/rfc822",
        _ => "application/octet-stream",
    }
}

/// Whether a raw message has a file attached, as the message list's
/// paperclip means it (card ux-18): a part that is not the body counts when
/// its disposition is `attachment`, or when it has no `inline` disposition
/// and no `Content-ID`; a part with a `Content-ID` is a picture in the body.
/// Text parts without a disposition are body text (an invitation's
/// `text/calendar`, for example). The IMAP backend applies the same rule to
/// `BODYSTRUCTURE`; see "Message list rows: recipients and attachments" in
/// the architecture document.
#[must_use]
pub fn has_attachment(raw: &[u8]) -> bool {
    let Some(message) = MessageParser::default().parse(raw) else {
        return false;
    };
    message.attachments().any(|part| {
        let disposition = part
            .content_disposition()
            .map(|d| d.ctype().to_ascii_lowercase());
        match disposition.as_deref() {
            Some("attachment") => true,
            Some("inline") => false,
            _ => {
                part.content_id().is_none()
                    && !part
                        .content_type()
                        .is_some_and(|c| c.ctype().eq_ignore_ascii_case("text"))
            }
        }
    })
}

/// Lists the attachments of a raw message. An unparsable message has none.
#[must_use]
pub fn list(raw: &[u8]) -> Vec<AttachmentInfo> {
    let Some(message) = MessageParser::default().parse(raw) else {
        return Vec::new();
    };
    message
        .attachments()
        .enumerate()
        .map(|(index, part)| {
            let content_type = part.content_type().map_or_else(
                || "application/octet-stream".to_owned(),
                |c| match c.subtype() {
                    Some(sub) => format!("{}/{sub}", c.ctype()).to_ascii_lowercase(),
                    None => c.ctype().to_ascii_lowercase(),
                },
            );
            let name = part.attachment_name().map_or_else(
                || {
                    if content_type == "message/rfc822" {
                        "message.eml".to_owned()
                    } else {
                        "attachment".to_owned()
                    }
                },
                safe_file_name,
            );
            AttachmentInfo {
                index,
                name,
                content_type,
                size: part.decoded_len(),
                inline: part.is_inline() || part.content_id().is_some(),
                shown_in_body: false,
            }
        })
        .collect()
}

/// The decoded content of attachment `index`, with its listing entry.
#[must_use]
pub fn extract(raw: &[u8], index: usize) -> Option<(AttachmentInfo, Vec<u8>)> {
    let info = list(raw).into_iter().nth(index)?;
    let message = MessageParser::default().parse(raw)?;
    let bytes = message.attachments().nth(index)?.decoded().into_owned();
    Some((info, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message() -> Vec<u8> {
        // "hello attachment" in base64 is aGVsbG8gYXR0YWNobWVudA==
        b"From: carol@example.org\r\nTo: alice@example.test\r\nSubject: Report\r\n\
MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n\
--m\r\nContent-Type: text/plain\r\n\r\nSee attached.\r\n\
--m\r\nContent-Type: text/plain; name=\"notes.txt\"\r\n\
Content-Disposition: attachment; filename=\"../../etc/notes.txt\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\naGVsbG8gYXR0YWNobWVudA==\r\n\
--m\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment\r\n\
Content-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--m--\r\n"
            .to_vec()
    }

    #[test]
    fn lists_name_type_and_decoded_size() {
        let list = list(&message());
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].name, "notes.txt");
        assert_eq!(list[0].content_type, "text/plain");
        assert_eq!(list[0].size, 16);
        assert!(!list[0].inline);
        assert_eq!(list[1].name, "attachment");
        assert_eq!(list[1].content_type, "application/pdf");
        assert_eq!(list[1].size, 5);
    }

    #[test]
    fn extract_returns_decoded_bytes() {
        let (info, bytes) = extract(&message(), 0).unwrap();
        assert_eq!(info.name, "notes.txt");
        assert_eq!(bytes, b"hello attachment");
        assert!(extract(&message(), 2).is_none());
    }

    #[test]
    fn message_without_attachments_lists_none() {
        assert!(list(b"Subject: x\r\n\r\nbody").is_empty());
        assert!(list(b"").is_empty());
    }

    #[test]
    fn content_types_come_from_the_extension() {
        assert_eq!(guess_content_type("Report.PDF"), "application/pdf");
        assert_eq!(guess_content_type("a.unknown"), "application/octet-stream");
        assert_eq!(
            guess_content_type("noextension"),
            "application/octet-stream"
        );
    }

    #[test]
    fn file_names_are_made_safe() {
        assert_eq!(safe_file_name("../../etc/passwd"), "passwd");
        assert_eq!(safe_file_name("C:\\Users\\a\\b.txt"), "b.txt");
        assert_eq!(safe_file_name("a:b*c?.txt"), "abc.txt");
        assert_eq!(safe_file_name(".."), "attachment");
        assert_eq!(safe_file_name("  "), "attachment");
        assert_eq!(safe_file_name("Báo cáo.pdf"), "Báo cáo.pdf");
        // A right-to-left override must not disguise the real extension.
        assert_eq!(safe_file_name("invoice\u{202E}fdp.exe"), "invoicefdp.exe");
        assert_eq!(safe_file_name("a\u{200B}b\u{FEFF}.txt"), "ab.txt");
    }

    #[test]
    fn long_names_fit_the_byte_limit_of_file_systems_and_keep_the_extension() {
        // Four bytes per character: 180 characters would be 720 bytes, more
        // than the 255 bytes macOS and Linux allow in a name.
        let long = format!("{}.pdf", "\u{1F600}".repeat(200));
        let safe = safe_file_name(&long);
        assert!(safe.len() <= MAX_NAME_BYTES, "{} bytes", safe.len());
        assert!(safe.ends_with("\u{1F600}.pdf"));
        let ascii = safe_file_name(&format!("{}.docx", "a".repeat(400)));
        assert_eq!(ascii.len(), MAX_NAME_BYTES);
        assert!(ascii.ends_with("a.docx"));
        // No extension: cut on a character boundary.
        let plain = safe_file_name(&"é".repeat(300));
        assert!(plain.len() <= MAX_NAME_BYTES && plain.chars().all(|c| c == 'é'));
    }

    fn mixed(part: &str) -> Vec<u8> {
        format!(
            "From: carol@example.org\r\nTo: alice@example.test\r\nSubject: S\r\n\
MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n\
--m\r\nContent-Type: text/plain\r\n\r\nBody.\r\n--m\r\n{part}\r\n--m--\r\n"
        )
        .into_bytes()
    }

    #[test]
    fn a_file_counts_as_an_attachment() {
        assert!(has_attachment(&message()));
        // No disposition, no Content-ID: a file.
        assert!(has_attachment(&mixed(
            "Content-Type: application/pdf; name=\"a.pdf\"\r\n\r\nJVBERi0="
        )));
        // Outlook gives attachments a Content-ID too; the disposition wins.
        assert!(has_attachment(&mixed(
            "Content-Type: image/png\r\nContent-ID: <p1@example.test>\r\n\
Content-Disposition: attachment; filename=\"p.png\"\r\n\r\niVBORw0K"
        )));
        // A forwarded message.
        assert!(has_attachment(&mixed(
            "Content-Type: message/rfc822\r\n\r\nFrom: a@example.test\r\nSubject: Old\r\n\r\nHi"
        )));
    }

    #[test]
    fn pictures_in_the_body_and_body_text_do_not_count() {
        let plain = b"From: a@example.test\r\nSubject: S\r\n\r\nJust text.\r\n";
        assert!(!has_attachment(plain));
        let related = b"From: a@example.test\r\nSubject: S\r\nMIME-Version: 1.0\r\n\
Content-Type: multipart/related; boundary=r\r\n\r\n\
--r\r\nContent-Type: text/html\r\n\r\n<img src=\"cid:p1@example.test\">\r\n\
--r\r\nContent-Type: image/png\r\nContent-ID: <p1@example.test>\r\n\
Content-Transfer-Encoding: base64\r\n\r\niVBORw0K\r\n--r--\r\n";
        assert!(!has_attachment(related));
        assert!(!has_attachment(&mixed(
            "Content-Type: image/png\r\nContent-Disposition: inline\r\n\r\niVBORw0K"
        )));
        // An invitation's calendar part is not a file.
        assert!(!has_attachment(&mixed(
            "Content-Type: text/calendar; method=REQUEST\r\n\r\nBEGIN:VCALENDAR\r\nEND:VCALENDAR"
        )));
        assert!(!has_attachment(b"not a message"));
    }
}
