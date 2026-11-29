//! Read receipts (MDN, RFC 8098) and delivery reports (DSN, RFC 3464): is a
//! receipt asked for, may one be sent without asking, the receipt itself,
//! and a summary of a report received. See "Receipts, categories and
//! follow-up flags" in the architecture document.
//!
//! Everything here is a pure function of its arguments; the time, the new
//! `Message-ID` and the MIME boundaries come from the caller (invariant 3).

use std::collections::BTreeSet;

use mail_parser::{HeaderForm, MessageParser};

use crate::backend::mail::{EmailAddress, Keyword, MailboxRole, RemoteMailboxId};
use crate::mime;
use crate::model::Mailbox;
use crate::shell::Random;

/// The keyword of a message whose receipt request was answered (RFC 3503;
/// JMAP spells it in lower case, RFC 9007 section 1.2).
pub const MDN_SENT: &str = "$mdnsent";

/// A read receipt asked for by a received message.
#[derive(Clone, PartialEq, Eq)]
pub struct ReceiptRequest {
    /// The addresses of `Disposition-Notification-To`; at least one.
    pub notify: Vec<EmailAddress>,
    /// The addresses of `From`, to tell the user when the receipt would go
    /// somewhere else (RFC 8098 section 2.1).
    pub from: Vec<EmailAddress>,
    /// The `Return-Path` address, if the message has one.
    pub return_path: Option<String>,
    /// The original's `Message-ID`, without angle brackets.
    pub message_id: Option<String>,
    /// The original's `Original-Recipient` header, as written.
    pub original_recipient: Option<String>,
    pub subject: Option<String>,
    /// The original's header block, for the receipt's third part.
    pub headers: Vec<u8>,
    /// The message is junk (`$junk`), list or bulk mail (`List-Id`,
    /// `Precedence`) or itself sent automatically (`Auto-Submitted`): never
    /// answered without asking, whatever the policy.
    pub unsolicited: bool,
}

impl ReceiptRequest {
    /// The addresses the receipt would be sent to, as the bar shows them.
    #[must_use]
    pub fn notify_addresses(&self) -> Vec<String> {
        self.notify.iter().map(|a| a.email.clone()).collect()
    }

    /// True when the receipt would go to an address that is not the
    /// message's sender (`From`), or the message names no sender: the bar
    /// then warns before the user sends it.
    #[must_use]
    pub fn goes_elsewhere(&self) -> bool {
        self.notify
            .iter()
            .any(|n| !self.from.iter().any(|f| same_address(&n.email, &f.email)))
    }
}

impl std::fmt::Debug for ReceiptRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Addresses and the subject stay out of logs.
        f.debug_struct("ReceiptRequest")
            .field("notify", &self.notify.len())
            .field("return_path", &self.return_path.is_some())
            .finish_non_exhaustive()
    }
}

/// The user's choice in Settings, Mail, "Read receipts".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReceiptPolicy {
    /// Show the bar (the default).
    #[default]
    Ask,
    /// Mark the request answered without sending anything.
    Never,
    /// Send without asking where RFC 8098 allows it; `outside_domain` also
    /// for senders outside the account's own domains.
    Always { outside_domain: bool },
}

/// What to do about a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    /// Show the bar.
    Ask,
    /// Send the receipt now, marked as sent automatically.
    Send,
    /// Set `$mdnsent` silently; no receipt and no bar.
    Ignore,
}

fn has_keyword(keywords: &BTreeSet<Keyword>, name: &str) -> bool {
    keywords
        .iter()
        .any(|k| k.as_str().eq_ignore_ascii_case(name))
}

/// The header block of `raw`, up to and without the empty line.
pub(crate) fn header_block(raw: &[u8]) -> &[u8] {
    let mut i = 0;
    while i < raw.len() {
        let line_end = raw[i..]
            .iter()
            .position(|&b| b == b'\n')
            .map_or(raw.len(), |p| i + p + 1);
        let line = &raw[i..line_end];
        if line == b"\r\n" || line == b"\n" {
            return &raw[..i];
        }
        i = line_end;
    }
    raw
}

fn to_addresses(list: Option<mail_parser::AddressList<'_>>) -> Vec<EmailAddress> {
    list.map(|list| {
        list.mailboxes()
            .filter_map(|m| {
                m.address()
                    .filter(|a| a.contains('@'))
                    .map(|email| EmailAddress {
                        name: m.name().map(str::to_owned),
                        email: email.to_owned(),
                    })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// The read receipt `raw` asks for, if any: a single
/// `Disposition-Notification-To` header with at least one address, on a
/// message that is not itself a report (`multipart/report`) and not a
/// draft, and whose request was not answered yet (`$mdnsent`).
#[must_use]
pub fn request_of(raw: &[u8], keywords: &BTreeSet<Keyword>) -> Option<ReceiptRequest> {
    if has_keyword(keywords, MDN_SENT) || has_keyword(keywords, Keyword::DRAFT) {
        return None;
    }
    let message = MessageParser::default().parse(raw)?;
    let headers = message.headers();
    if message.content_type().is_some_and(|c| {
        c.ctype().eq_ignore_ascii_case("multipart")
            && c.subtype()
                .is_some_and(|s| s.eq_ignore_ascii_case("report"))
    }) {
        return None;
    }
    let mut fields = headers.all("Disposition-Notification-To");
    let field = fields.next()?;
    if fields.next().is_some() {
        // The header may appear at most once (RFC 8098 section 2.1).
        return None;
    }
    let parsed = field.parse_as(HeaderForm::Addresses);
    let notify = to_addresses(parsed.value().as_address());
    if notify.is_empty() {
        return None;
    }
    let original_recipient = headers
        .get("Original-Recipient")
        .map(|h| String::from_utf8_lossy(h.raw_value()).trim().to_owned())
        .filter(|v| !v.is_empty());
    let unsolicited = has_keyword(keywords, Keyword::JUNK)
        || headers.get("List-Id").is_some()
        || headers.get("List-Unsubscribe").is_some()
        || headers.all("Precedence").any(|h| {
            let v = String::from_utf8_lossy(h.raw_value())
                .trim()
                .to_ascii_lowercase();
            matches!(v.as_str(), "bulk" | "list" | "junk")
        })
        || headers.all("Auto-Submitted").any(|h| {
            let v = String::from_utf8_lossy(h.raw_value()).to_ascii_lowercase();
            v.split(';').next().is_some_and(|v| v.trim() != "no")
        });
    Some(ReceiptRequest {
        unsolicited,
        notify,
        from: to_addresses(message.from()),
        return_path: headers
            .return_address()
            .map(str::trim)
            .filter(|a| a.contains('@'))
            .map(str::to_owned),
        message_id: headers.message_id().map(str::to_owned),
        original_recipient,
        subject: headers.subject().map(str::to_owned),
        headers: header_block(raw).to_vec(),
    })
}

/// True when a message filed in `held` sits in the account's Junk or
/// Deleted Items (from `mailboxes`): its request is then never answered
/// without asking (set [`ReceiptRequest::unsolicited`]).
#[must_use]
pub fn in_junk_or_trash(held: &[RemoteMailboxId], mailboxes: &[Mailbox]) -> bool {
    mailboxes.iter().any(|m| {
        matches!(m.role, Some(MailboxRole::Junk | MailboxRole::Trash))
            && held.contains(&m.remote_id)
    })
}

/// Two addresses are the same when their local parts are equal and their
/// domains are equal without regard to case (RFC 8098 section 2.1).
fn same_address(a: &str, b: &str) -> bool {
    match (a.rsplit_once('@'), b.rsplit_once('@')) {
        (Some((la, da)), Some((lb, db))) => la == lb && da.eq_ignore_ascii_case(db),
        _ => false,
    }
}

fn domain(address: &str) -> Option<&str> {
    address.rsplit_once('@').map(|(_, d)| d)
}

/// What to do about `request` under `policy`. `account_addresses` are the
/// account's own addresses (its identities and user name); their domains
/// are the organization's.
#[must_use]
pub fn decide(
    policy: ReceiptPolicy,
    request: &ReceiptRequest,
    account_addresses: &[String],
) -> Decision {
    match policy {
        ReceiptPolicy::Ask => Decision::Ask,
        ReceiptPolicy::Never => Decision::Ignore,
        ReceiptPolicy::Always { outside_domain } => {
            if may_send_automatically(request, account_addresses, outside_domain) {
                Decision::Send
            } else {
                Decision::Ask
            }
        }
    }
}

/// RFC 8098 section 2.1: no automatic receipt for junk, list, bulk or
/// automatically sent mail (which would confirm the address to a sender
/// who controls both headers), or when the request names more
/// than one distinct address, or its address differs from the
/// `Return-Path` or there is none; and, unless the user chose otherwise,
/// none for a sender outside the account's own domains.
fn may_send_automatically(
    request: &ReceiptRequest,
    account_addresses: &[String],
    outside_domain: bool,
) -> bool {
    if request.unsolicited {
        return false;
    }
    let first = &request.notify[0].email;
    if request
        .notify
        .iter()
        .any(|a| !same_address(&a.email, first))
    {
        return false;
    }
    let Some(return_path) = &request.return_path else {
        return false;
    };
    if !same_address(return_path, first) {
        return false;
    }
    outside_domain
        || domain(first).is_some_and(|d| {
            account_addresses
                .iter()
                .filter_map(|a| domain(a))
                .any(|own| own.eq_ignore_ascii_case(d))
        })
}

/// What a receipt is built from, besides the request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MdnInput<'a> {
    /// The account address the message reached; the receipt's `From` and
    /// `Final-Recipient`.
    pub from: &'a EmailAddress,
    /// The receipt's own `Message-ID`, without angle brackets.
    pub message_id: &'a str,
    /// When the message was displayed, in seconds since the Unix epoch.
    pub date: i64,
    /// Sent without asking (policy "Always send").
    pub automatic: bool,
    /// The application's version, for `Reporting-UA`.
    pub version: &'a str,
}

/// Printable ASCII only, without line breaks, for a report field.
fn field_value(text: &str) -> String {
    text.chars()
        .filter(|c| c.is_ascii_graphic() || *c == ' ')
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Header lines with CRLF line breaks.
fn crlf(block: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(block.len() + 16);
    for (i, &b) in block.iter().enumerate() {
        if b == b'\n' && (i == 0 || block[i - 1] != b'\r') {
            out.push(b'\r');
        }
        out.push(b);
    }
    out
}

/// The read receipt for `request`: an RFC 8098 section 3 message,
/// `multipart/report; report-type=disposition-notification`, with a
/// human-readable part, the `message/disposition-notification` part and the
/// original's headers. CRLF line breaks; boundaries from `random`.
#[must_use]
pub fn build_mdn<R: Random>(request: &ReceiptRequest, input: &MdnInput<'_>, random: &R) -> Vec<u8> {
    let subject = request
        .subject
        .as_deref()
        .unwrap_or_default()
        .replace(['\r', '\n'], " ");
    let date = mime::rfc5322_date(input.date);
    let mut out = String::new();
    mime::header(&mut out, "Date", &date);
    mime::header(
        &mut out,
        "From",
        &mime::address_list(std::slice::from_ref(input.from)),
    );
    mime::header(&mut out, "To", &mime::address_list(&request.notify));
    mime::header(
        &mut out,
        "Subject",
        &mime::encode_words(&format!("Read: {}", subject.trim())),
    );
    mime::header(
        &mut out,
        "Message-ID",
        &format!("<{}>", mime::bare_id(input.message_id)),
    );
    mime::header(&mut out, "MIME-Version", "1.0");

    let human = format!(
        "Your message to {} about \"{}\" was displayed on {}.\r\n\r\n\
         This is no guarantee that the message was read or understood.\r\n",
        input.from.email,
        subject.trim(),
        date
    );
    let text = format!(
        "Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{}",
        mime::quoted_printable(human.as_bytes())
    );

    let mut fields = String::new();
    fields.push_str(&format!(
        "Reporting-UA: nomailer; nomailer {}\r\n",
        field_value(input.version)
    ));
    if let Some(original) = &request.original_recipient {
        fields.push_str(&format!(
            "Original-Recipient: {}\r\n",
            field_value(original)
        ));
    }
    fields.push_str(&format!(
        "Final-Recipient: rfc822;{}\r\n",
        field_value(&input.from.email)
    ));
    if let Some(id) = &request.message_id {
        fields.push_str(&format!("Original-Message-ID: <{}>\r\n", mime::bare_id(id)));
    }
    fields.push_str(if input.automatic {
        "Disposition: automatic-action/MDN-sent-automatically; displayed\r\n"
    } else {
        "Disposition: manual-action/MDN-sent-manually; displayed\r\n"
    });
    let notification = format!(
        "Content-Type: message/disposition-notification\r\nContent-Transfer-Encoding: 7bit\r\n\r\n{fields}"
    );

    let original = crlf(&request.headers);
    let headers_part = if original.is_ascii() {
        format!(
            "Content-Type: text/rfc822-headers\r\nContent-Transfer-Encoding: 7bit\r\n\r\n{}",
            String::from_utf8_lossy(&original)
        )
    } else {
        format!(
            "Content-Type: text/rfc822-headers; charset=utf-8\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n{}",
            mime::quoted_printable(&original)
        )
    };

    out.push_str(&mime::multipart(
        "report; report-type=disposition-notification",
        vec![text, notification, headers_part],
        random,
    ));
    out.into_bytes()
}

/// What a delivery or read report says about one recipient.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReportStatus {
    Delivered,
    /// With the status code, for example `5.1.1`.
    Failed(String),
    Delayed,
    Relayed,
    Expanded,
    /// Displayed; [`ReportLine::at`] is the report's date.
    Read,
    Deleted,
    /// Any other disposition.
    Processed,
}

/// One line of a report summary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportLine {
    pub status: ReportStatus,
    /// The recipient's address as the report gives it.
    pub recipient: String,
    /// For a read receipt, the report's `Date`, in seconds since the Unix
    /// epoch.
    pub at: Option<i64>,
}

impl ReportLine {
    /// The line in English, without the time of a read receipt, which the
    /// UI adds in the user's time zone.
    #[must_use]
    pub fn text(&self) -> String {
        let r = &self.recipient;
        match &self.status {
            ReportStatus::Delivered => format!("Delivered to {r}"),
            ReportStatus::Failed(code) if code.is_empty() => format!("Delivery to {r} failed"),
            ReportStatus::Failed(code) => format!("Delivery to {r} failed ({code})"),
            ReportStatus::Delayed => format!("Delivery to {r} is delayed"),
            ReportStatus::Relayed | ReportStatus::Expanded => format!("Relayed to {r}"),
            ReportStatus::Read => format!("Read by {r}"),
            ReportStatus::Deleted => format!("Deleted without being read by {r}"),
            ReportStatus::Processed => format!("Processed by {r}"),
        }
    }
}

/// Which kind of report a message is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportKind {
    /// A delivery status notification (RFC 3464).
    Delivery,
    /// A disposition notification, a read receipt (RFC 8098).
    Read,
}

/// What a received report says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReportSummary {
    pub kind: ReportKind,
    pub lines: Vec<ReportLine>,
}

/// The groups of fields of a delivery-status or disposition-notification
/// body: lower-case names and values, groups separated by empty lines.
fn field_groups(body: &[u8]) -> Vec<Vec<(String, String)>> {
    let text = String::from_utf8_lossy(body);
    let mut groups: Vec<Vec<(String, String)>> = vec![Vec::new()];
    for line in text.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            if groups.last().is_some_and(|g| !g.is_empty()) {
                groups.push(Vec::new());
            }
            continue;
        }
        let Some(group) = groups.last_mut() else {
            continue;
        };
        if line.starts_with([' ', '\t']) {
            // A folded line continues the previous field.
            if let Some((_, value)) = group.last_mut() {
                value.push(' ');
                value.push_str(line.trim());
            }
        } else if let Some((name, value)) = line.split_once(':') {
            group.push((name.trim().to_ascii_lowercase(), value.trim().to_owned()));
        }
    }
    groups.retain(|g| !g.is_empty());
    groups
}

fn field<'a>(group: &'a [(String, String)], name: &str) -> Option<&'a str> {
    group
        .iter()
        .find(|(n, _)| n == name)
        .map(|(_, v)| v.as_str())
}

/// `rfc822; bob@example.test` to `bob@example.test`.
fn recipient(value: &str) -> String {
    value
        .split_once(';')
        .map_or(value, |(_, address)| address)
        .trim()
        .trim_matches(['<', '>'])
        .to_owned()
}

/// A summary of a received report, or `None` when `raw` is not a delivery
/// or read report.
#[must_use]
pub fn report_summary(raw: &[u8]) -> Option<ReportSummary> {
    let message = MessageParser::default().parse(raw)?;
    let content_type = message.content_type()?;
    if !content_type.ctype().eq_ignore_ascii_case("multipart")
        || !content_type
            .subtype()
            .is_some_and(|s| s.eq_ignore_ascii_case("report"))
    {
        return None;
    }
    let report_type = content_type.attribute("report-type")?.to_ascii_lowercase();
    let (kind, part_type) = match report_type.as_str() {
        "delivery-status" => (ReportKind::Delivery, "delivery-status"),
        "disposition-notification" => (ReportKind::Read, "disposition-notification"),
        _ => return None,
    };
    let part = message.parts().find(|p| {
        p.content_type().is_some_and(|c| {
            c.ctype().eq_ignore_ascii_case("message")
                && c.subtype()
                    .is_some_and(|s| s.eq_ignore_ascii_case(part_type))
        })
    })?;
    let groups = field_groups(&part.decoded());
    let mut lines = Vec::new();
    match kind {
        ReportKind::Delivery => {
            // The first group is about the message, the others about one
            // recipient each.
            for group in groups.iter().skip(1) {
                let Some(final_recipient) = field(group, "final-recipient") else {
                    continue;
                };
                let action = field(group, "action")
                    .unwrap_or_default()
                    .to_ascii_lowercase();
                let status = match action.as_str() {
                    "delivered" => ReportStatus::Delivered,
                    "failed" => ReportStatus::Failed(
                        field(group, "status")
                            .and_then(|s| s.split_whitespace().next())
                            .unwrap_or_default()
                            .to_owned(),
                    ),
                    "delayed" => ReportStatus::Delayed,
                    "relayed" => ReportStatus::Relayed,
                    "expanded" => ReportStatus::Expanded,
                    _ => continue,
                };
                lines.push(ReportLine {
                    status,
                    recipient: recipient(final_recipient),
                    at: None,
                });
            }
        }
        ReportKind::Read => {
            let group = groups.first()?;
            let final_recipient = field(group, "final-recipient")?;
            let disposition = field(group, "disposition").unwrap_or_default();
            let kind = disposition
                .split_once(';')
                .map_or("", |(_, k)| k)
                .split('/')
                .next()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            let status = match kind.as_str() {
                "displayed" => ReportStatus::Read,
                "deleted" => ReportStatus::Deleted,
                _ => ReportStatus::Processed,
            };
            lines.push(ReportLine {
                at: (status == ReportStatus::Read)
                    .then(|| message.date().map(|d| d.to_timestamp()))
                    .flatten(),
                status,
                recipient: recipient(final_recipient),
            });
        }
    }
    (!lines.is_empty()).then_some(ReportSummary { kind, lines })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    struct Counter;
    impl Random for Counter {
        fn fill_bytes(&self, buf: &mut [u8]) {
            buf.fill(7);
        }
    }

    const ORIGINAL: &str = "Return-Path: <alice@Example.TEST>\r\n\
        From: Alice <alice@example.test>\r\n\
        To: Bob <bob@example.test>\r\n\
        Subject: =?utf-8?B?QsOhbyBjw6FvIHF1w70=?=\r\n\
        Message-ID: <orig-1@example.test>\r\n\
        Disposition-Notification-To: Alice <alice@example.test>\r\n\
        Date: Fri, 20 Nov 2026 09:00:00 +0000\r\n\
        Content-Type: text/plain; charset=utf-8\r\n\
        \r\n\
        Please confirm.\r\n";

    fn none() -> BTreeSet<Keyword> {
        BTreeSet::new()
    }

    fn own() -> Vec<String> {
        vec!["bob@example.test".to_owned()]
    }

    #[test]
    fn a_request_is_read_from_the_message() {
        let r = request_of(ORIGINAL.as_bytes(), &none()).unwrap();
        assert_eq!(r.notify.len(), 1);
        assert_eq!(r.notify[0].email, "alice@example.test");
        assert_eq!(r.return_path.as_deref(), Some("alice@Example.TEST"));
        assert_eq!(r.message_id.as_deref(), Some("orig-1@example.test"));
        assert_eq!(r.subject.as_deref(), Some("Báo cáo quý"));
        assert_eq!(r.original_recipient, None);
        assert!(r.headers.starts_with(b"Return-Path:"));
        assert!(r.headers.ends_with(b"charset=utf-8\r\n"));
        // Debug output shows no address.
        assert!(!format!("{r:?}").contains("alice"));
    }

    #[test]
    fn no_request_once_answered_for_drafts_reports_or_without_the_header() {
        let answered: BTreeSet<Keyword> = [Keyword::new("$MDNSent")].into();
        assert!(request_of(ORIGINAL.as_bytes(), &answered).is_none());
        let draft: BTreeSet<Keyword> = [Keyword::new("$draft")].into();
        assert!(request_of(ORIGINAL.as_bytes(), &draft).is_none());
        let plain = ORIGINAL.replace(
            "Disposition-Notification-To: Alice <alice@example.test>\r\n",
            "",
        );
        assert!(request_of(plain.as_bytes(), &none()).is_none());
        let twice = ORIGINAL.replace(
            "Disposition-Notification-To: Alice <alice@example.test>\r\n",
            "Disposition-Notification-To: a@example.test\r\nDisposition-Notification-To: b@example.test\r\n",
        );
        assert!(request_of(twice.as_bytes(), &none()).is_none());
        let empty = ORIGINAL.replace("Alice <alice@example.test>\r\nDate", "\r\nDate");
        assert!(request_of(empty.as_bytes(), &none()).is_none());
        let report = ORIGINAL.replace(
            "Content-Type: text/plain; charset=utf-8",
            "Content-Type: multipart/report; report-type=disposition-notification; boundary=x",
        );
        assert!(request_of(report.as_bytes(), &none()).is_none());
    }

    #[test]
    fn the_bar_names_the_receipt_address_and_whether_it_is_the_sender() {
        let same = request_of(ORIGINAL.as_bytes(), &none()).unwrap();
        assert_eq!(same.notify_addresses(), ["alice@example.test"]);
        assert!(!same.goes_elsewhere());
        // Case of the domain does not matter.
        let upper = ORIGINAL.replace(
            "Disposition-Notification-To: Alice <alice@example.test>",
            "Disposition-Notification-To: alice@EXAMPLE.test",
        );
        assert!(
            !request_of(upper.as_bytes(), &none())
                .unwrap()
                .goes_elsewhere()
        );
        let other = ORIGINAL.replace(
            "Disposition-Notification-To: Alice <alice@example.test>",
            "Disposition-Notification-To: Alice <tracker@other.example>",
        );
        let other = request_of(other.as_bytes(), &none()).unwrap();
        assert_eq!(other.notify_addresses(), ["tracker@other.example"]);
        assert!(other.goes_elsewhere());
        // No From at all: the receipt cannot be shown to go to the sender.
        let no_from = ORIGINAL.replace("From: Alice <alice@example.test>\r\n", "");
        assert!(
            request_of(no_from.as_bytes(), &none())
                .unwrap()
                .goes_elsewhere()
        );
    }

    fn request(notify: &[&str], return_path: Option<&str>) -> ReceiptRequest {
        ReceiptRequest {
            from: Vec::new(),
            notify: notify
                .iter()
                .map(|e| EmailAddress {
                    name: None,
                    email: (*e).to_owned(),
                })
                .collect(),
            return_path: return_path.map(str::to_owned),
            message_id: None,
            original_recipient: None,
            subject: None,
            headers: Vec::new(),
            unsolicited: false,
        }
    }

    #[test]
    fn junk_list_and_automatic_mail_never_gets_an_automatic_receipt() {
        let anyone = ReceiptPolicy::Always {
            outside_domain: true,
        };
        let base = ORIGINAL.to_owned();
        let plain = request_of(base.as_bytes(), &none()).unwrap();
        assert!(!plain.unsolicited);
        for extra in [
            "List-Id: <news.example.test>\r\n",
            "Precedence: Bulk\r\n",
            "Auto-Submitted: auto-generated\r\n",
            "List-Unsubscribe: <mailto:u@example.test>\r\n",
        ] {
            let raw = format!("{extra}{base}");
            let r = request_of(raw.as_bytes(), &none()).unwrap();
            assert!(r.unsolicited, "{extra}");
            assert_eq!(decide(anyone, &r, &own()), Decision::Ask, "{extra}");
        }
        let raw = format!("Auto-Submitted: no\r\n{base}");
        assert!(!request_of(raw.as_bytes(), &none()).unwrap().unsolicited);
        let junk: BTreeSet<Keyword> = [Keyword::new(Keyword::JUNK)].into();
        let r = request_of(base.as_bytes(), &junk).unwrap();
        assert!(r.unsolicited);
        assert_eq!(decide(anyone, &r, &own()), Decision::Ask);
    }

    #[test]
    fn the_policy_decides_and_rfc_8098_limits_automatic_receipts() {
        let always = ReceiptPolicy::Always {
            outside_domain: false,
        };
        let anyone = ReceiptPolicy::Always {
            outside_domain: true,
        };
        let inside = request(&["carol@EXAMPLE.test"], Some("carol@example.test"));
        assert_eq!(decide(ReceiptPolicy::Ask, &inside, &own()), Decision::Ask);
        assert_eq!(
            decide(ReceiptPolicy::Never, &inside, &own()),
            Decision::Ignore
        );
        assert_eq!(decide(always, &inside, &own()), Decision::Send);
        // Another domain: only when chosen.
        let outside = request(&["dave@other.test"], Some("dave@other.test"));
        assert_eq!(decide(always, &outside, &own()), Decision::Ask);
        assert_eq!(decide(anyone, &outside, &own()), Decision::Send);
        // The local part is compared exactly.
        let case = request(&["Carol@example.test"], Some("carol@example.test"));
        assert_eq!(decide(anyone, &case, &own()), Decision::Ask);
        // No Return-Path, or a different one.
        assert_eq!(
            decide(anyone, &request(&["carol@example.test"], None), &own()),
            Decision::Ask
        );
        let other = request(&["carol@example.test"], Some("bounce@example.test"));
        assert_eq!(decide(anyone, &other, &own()), Decision::Ask);
        // Two distinct addresses; the same one twice is one.
        let two = request(
            &["carol@example.test", "erin@example.test"],
            Some("carol@example.test"),
        );
        assert_eq!(decide(anyone, &two, &own()), Decision::Ask);
        let same = request(
            &["carol@example.test", "carol@Example.test"],
            Some("carol@example.test"),
        );
        assert_eq!(decide(anyone, &same, &own()), Decision::Send);
    }

    #[test]
    fn the_receipt_parses_back_as_a_disposition_report() {
        let r = request_of(ORIGINAL.as_bytes(), &none()).unwrap();
        let from = EmailAddress {
            name: Some("Bob".into()),
            email: "bob@example.test".into(),
        };
        let raw = build_mdn(
            &r,
            &MdnInput {
                from: &from,
                message_id: "mdn-1@example.test",
                date: 1_795_338_300,
                automatic: false,
                version: "0.1.0",
            },
            &Counter,
        );
        let text = String::from_utf8(raw.clone()).unwrap();
        assert!(text.is_ascii());
        assert!(
            !text.contains("\n") || text.split('\n').all(|l| l.is_empty() || l.ends_with('\r'))
        );
        let own_headers = String::from_utf8_lossy(header_block(&raw)).to_ascii_lowercase();
        assert!(
            !own_headers.contains("disposition-notification-to"),
            "no request in a receipt"
        );
        assert!(text.contains("Reporting-UA: nomailer; nomailer 0.1.0\r\n"));
        assert!(text.contains("Final-Recipient: rfc822;bob@example.test\r\n"));
        assert!(text.contains("Original-Message-ID: <orig-1@example.test>\r\n"));
        assert!(text.contains("Disposition: manual-action/MDN-sent-manually; displayed\r\n"));
        assert!(!text.contains("Original-Recipient"));
        let message = MessageParser::default().parse(&raw).unwrap();
        assert_eq!(message.subject(), Some("Read: Báo cáo quý"));
        assert_eq!(message.message_id(), Some("mdn-1@example.test"));
        let to = message.to().unwrap();
        assert_eq!(
            to.first().and_then(|m| m.address()),
            Some("alice@example.test")
        );
        let ct = message.content_type().unwrap();
        assert_eq!(ct.subtype(), Some("report"));
        assert_eq!(
            ct.attribute("report-type"),
            Some("disposition-notification")
        );
        assert!(message.body_text(0).unwrap().contains("Báo cáo quý"));
        assert!(message.parts().any(|p| {
            p.content_type()
                .is_some_and(|c| c.subtype() == Some("rfc822-headers"))
        }));
        // The receipt is not itself a request, and reads as a read report.
        assert!(request_of(&raw, &none()).is_none());
        let summary = report_summary(&raw).unwrap();
        assert_eq!(summary.kind, ReportKind::Read);
        assert_eq!(summary.lines[0].status, ReportStatus::Read);
        assert_eq!(summary.lines[0].recipient, "bob@example.test");
        assert_eq!(summary.lines[0].at, Some(1_795_338_300));
        assert_eq!(summary.lines[0].text(), "Read by bob@example.test");
    }

    #[test]
    fn automatic_receipts_say_so_and_keep_the_original_recipient() {
        let with = ORIGINAL.replace(
            "To: Bob",
            "Original-Recipient: rfc822;bob@example.test\r\nTo: Bob",
        );
        let r = request_of(with.as_bytes(), &none()).unwrap();
        assert_eq!(
            r.original_recipient.as_deref(),
            Some("rfc822;bob@example.test")
        );
        let from = EmailAddress {
            name: None,
            email: "bob@example.test".into(),
        };
        let raw = build_mdn(
            &r,
            &MdnInput {
                from: &from,
                message_id: "m@example.test",
                date: 0,
                automatic: true,
                version: "1",
            },
            &Counter,
        );
        let text = String::from_utf8(raw).unwrap();
        assert!(text.contains("Original-Recipient: rfc822;bob@example.test\r\n"));
        assert!(
            text.contains("Disposition: automatic-action/MDN-sent-automatically; displayed\r\n")
        );
    }

    #[test]
    fn delivery_reports_give_one_line_per_recipient() {
        let raw = "From: MAILER-DAEMON@mx.example.test\r\n\
            To: alice@example.test\r\n\
            Subject: Delivery Status Notification\r\n\
            MIME-Version: 1.0\r\n\
            Content-Type: multipart/report; report-type=delivery-status; boundary=\"b1\"\r\n\
            \r\n\
            --b1\r\n\
            Content-Type: text/plain\r\n\
            \r\n\
            Report.\r\n\
            --b1\r\n\
            Content-Type: message/delivery-status\r\n\
            \r\n\
            Reporting-MTA: dns; mx.example.test\r\n\
            Arrival-Date: Fri, 20 Nov 2026 09:00:00 +0000\r\n\
            \r\n\
            Final-Recipient: rfc822; bob@example.test\r\n\
            Action: delivered\r\n\
            Status: 2.0.0\r\n\
            \r\n\
            Final-Recipient: rfc822;nobody@example.test\r\n\
            Action: failed\r\n\
            Status: 5.1.1 (no such user)\r\n\
            \r\n\
            Final-Recipient: rfc822;slow@example.test\r\n\
            Action: delayed\r\n\
            Status: 4.4.1\r\n\
            \r\n\
            Final-Recipient: rfc822;far@example.test\r\n\
            Action: relayed\r\n\
            Status: 2.0.0\r\n\
            --b1--\r\n";
        let summary = report_summary(raw.as_bytes()).unwrap();
        assert_eq!(summary.kind, ReportKind::Delivery);
        let texts: Vec<String> = summary.lines.iter().map(ReportLine::text).collect();
        assert_eq!(
            texts,
            [
                "Delivered to bob@example.test",
                "Delivery to nobody@example.test failed (5.1.1)",
                "Delivery to slow@example.test is delayed",
                "Relayed to far@example.test",
            ]
        );
        assert!(report_summary(ORIGINAL.as_bytes()).is_none());
    }

    #[test]
    fn a_deleted_disposition_is_reported_as_such() {
        let raw = "From: carol@example.test\r\n\
            Date: Fri, 20 Nov 2026 10:00:00 +0000\r\n\
            Content-Type: multipart/report; report-type=disposition-notification; boundary=b\r\n\
            \r\n\
            --b\r\n\
            Content-Type: message/disposition-notification\r\n\
            \r\n\
            Reporting-UA: x\r\n\
            Final-Recipient: rfc822;carol@example.test\r\n\
            Disposition: manual-action/MDN-sent-manually; deleted\r\n\
            --b--\r\n";
        let summary = report_summary(raw.as_bytes()).unwrap();
        assert_eq!(summary.lines[0].status, ReportStatus::Deleted);
        assert_eq!(summary.lines[0].at, None);
        assert_eq!(
            summary.lines[0].text(),
            "Deleted without being read by carol@example.test"
        );
        let other = raw.replace("; deleted", "; processed");
        assert_eq!(
            report_summary(other.as_bytes()).unwrap().lines[0].status,
            ReportStatus::Processed
        );
    }
}
