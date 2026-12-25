//! The Unsubscribe helper of the reading pane (card ux-59, D65).
//!
//! A mailing list names how to leave it in `List-Unsubscribe` (RFC 2369
//! section 3.2) and, for an HTTPS address that takes a POST without any
//! further step, `List-Unsubscribe-Post` (RFC 8058). Both are untrusted
//! input: anyone can write them into a message. This module reads them
//! strictly, keeps only targets the app can act on safely, and builds the
//! one-click request; it never sends anything itself. See "Unsubscribe
//! (card ux-59, D65)" in the architecture document.
//!
//! What is kept, in this order of preference:
//!
//! 1. one-click: the first `https:` address of `List-Unsubscribe`, when the
//!    message has exactly one `List-Unsubscribe-Post` whose value is
//!    `List-Unsubscribe=One-Click` (RFC 8058 sections 3.1 and 5) and a
//!    `DKIM-Signature` whose `h=` tag names both fields (section 4; the
//!    signature is not verified, see [`Unsubscribe::one_click`]);
//! 2. mail: the first `mailto:` address with exactly one recipient;
//! 3. page: the first `https:` address, opened in the browser.
//!
//! `http:` and every other scheme are never kept.

use std::collections::BTreeSet;

use crate::backend::mail::{Keyword, MailboxRole, RemoteMailboxId};
use crate::model::{EmailId, Mailbox};
use crate::shell::Store;
use crate::shell::http::{HttpError, HttpRequest, HttpResponse};
use crate::shell::persistence::StoreError;

/// Longest `List-Unsubscribe` field value read, unfolded. A longer field is
/// ignored as a whole.
pub const MAX_FIELD_LEN: usize = 8 * 1024;

/// Longest address kept from the field, between its angle brackets.
pub const MAX_URI_LEN: usize = 2048;

/// Most addresses read from one field; the rest are ignored.
const MAX_ITEMS: usize = 8;

/// Longest subject of an unsubscribe message, decoded.
pub const MAX_SUBJECT_LEN: usize = 256;

/// Longest body of an unsubscribe message, decoded.
pub const MAX_BODY_LEN: usize = 1024;

/// Deepest nesting of comments read before the field is ignored.
const MAX_COMMENT_DEPTH: usize = 4;

/// The body of a one-click POST (RFC 8058 sections 3.2 and 5).
pub const ONE_CLICK_BODY: &str = "List-Unsubscribe=One-Click";

/// Most bytes of a one-click answer read; only its status matters.
pub const ONE_CLICK_MAX_BODY: usize = 4096;

/// An unsubscribe message to send (RFC 6068 `mailto:`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnsubscribeMail {
    /// The one recipient.
    pub to: String,
    /// From the `subject` field, or "unsubscribe" when there is none.
    pub subject: String,
    /// From the `body` field, possibly empty.
    pub body: String,
}

/// How a message says it can be unsubscribed from, as read from its
/// header; at least one field is set.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Unsubscribe {
    /// An `https:` address for an RFC 8058 POST. The message has a
    /// `DKIM-Signature` that names both fields, but the core does not verify
    /// signatures, and no shell knows whether the receiving server did: this
    /// is necessary, not sufficient (see D65).
    pub one_click: Option<String>,
    /// A `mailto:` address with one recipient.
    pub mail: Option<UnsubscribeMail>,
    /// An `https:` address to open in the browser. When [`Self::one_click`]
    /// is set this is the same address (RFC 8058 section 3.2: the POST
    /// target is the page of a manual unsubscription).
    pub page: Option<String>,
}

/// What the reading pane offers and what happens on confirmation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnsubscribeAction {
    /// POST [`ONE_CLICK_BODY`] to the address.
    OneClick { url: String },
    /// Queue a message to the address.
    Mail(UnsubscribeMail),
    /// Open the address in the browser.
    Page { url: String },
}

impl UnsubscribeAction {
    /// The domain the action goes to, lower case, for the confirmation:
    /// the host of a web address or the domain of the recipient.
    #[must_use]
    pub fn domain(&self) -> String {
        match self {
            Self::OneClick { url } | Self::Page { url } => host_of(url).unwrap_or_default(),
            Self::Mail(mail) => mail
                .to
                .rsplit_once('@')
                .map(|(_, d)| d.to_ascii_lowercase())
                .unwrap_or_default(),
        }
    }

    /// The action's kind as the bridge names it: `oneClick`, `mail` or
    /// `page`.
    #[must_use]
    pub fn kind(&self) -> &'static str {
        match self {
            Self::OneClick { .. } => "oneClick",
            Self::Mail(_) => "mail",
            Self::Page { .. } => "page",
        }
    }
}

impl Unsubscribe {
    /// The action to offer. `one_click_possible` is false where the shell
    /// cannot send the POST itself (the web shell, whose requests are
    /// subject to the browser's cross-origin rules); the mail or page
    /// target is offered instead.
    #[must_use]
    pub fn action(&self, one_click_possible: bool) -> Option<UnsubscribeAction> {
        if one_click_possible && let Some(url) = &self.one_click {
            return Some(UnsubscribeAction::OneClick { url: url.clone() });
        }
        if let Some(mail) = &self.mail {
            return Some(UnsubscribeAction::Mail(mail.clone()));
        }
        self.page
            .as_ref()
            .map(|url| UnsubscribeAction::Page { url: url.clone() })
    }
}

/// Reads the unsubscribe targets of a raw message from its header, or
/// `None` when it names none the app can use.
#[must_use]
pub fn of(raw: &[u8]) -> Option<Unsubscribe> {
    let fields = header_fields(crate::receipts::header_block(raw));
    let mut lists = fields
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("List-Unsubscribe"));
    let list = lists.next()?;
    if lists.next().is_some() {
        // "There MUST be no more than one of each field present in any
        // given message" (RFC 2369 section 3): which one is meant is
        // unknown, so neither is used.
        return None;
    }
    let uris = parse_field(&list.1)?;
    let mut found = Unsubscribe::default();
    for uri in &uris {
        if let Some(rest) = strip_prefix_ignore_case(uri, "https:") {
            if found.page.is_none()
                && let Some(url) = https_url(rest)
            {
                found.page = Some(url);
            }
        } else if let Some(rest) = strip_prefix_ignore_case(uri, "mailto:")
            && found.mail.is_none()
        {
            found.mail = mailto(rest);
        }
    }
    if found.page.is_some() && one_click_declared(&fields) {
        found.one_click.clone_from(&found.page);
    }
    (found.page.is_some() || found.mail.is_some()).then_some(found)
}

/// Whether unsubscribing may be offered for a message by where it is: never
/// for mail in Junk or Deleted Items or marked `$junk`, since acting on it
/// would confirm to a sender of unwanted mail that the address is read.
#[must_use]
pub fn may_offer(
    keywords: &BTreeSet<Keyword>,
    held: &[RemoteMailboxId],
    mailboxes: &[Mailbox],
) -> bool {
    let junk_keyword = keywords
        .iter()
        .any(|k| k.as_str().eq_ignore_ascii_case(Keyword::JUNK));
    let in_junk = mailboxes
        .iter()
        .filter(|m| held.contains(&m.remote_id))
        .any(|m| {
            [m.role, m.local_role]
                .iter()
                .any(|r| matches!(r, Some(MailboxRole::Junk | MailboxRole::Trash)))
        });
    !junk_keyword && !in_junk
}

/// Whether unsubscribing may be offered for a stored email: [`may_offer`],
/// and never in a linked account (another user's mailbox shared with this
/// user), where it would act for the owner on the owner's subscription.
///
/// # Errors
///
/// Fails if the store fails.
pub fn may_offer_stored<S: Store>(store: &S, email: EmailId) -> Result<bool, StoreError> {
    let Some(item) = store.email(email)? else {
        return Ok(false);
    };
    let Some(locator) = store.email_locator(email)? else {
        return Ok(false);
    };
    if store
        .account(locator.account)?
        .is_none_or(|a| a.parent.is_some())
    {
        return Ok(false);
    }
    let held = store.email_mailboxes(email)?;
    let mailboxes = store.mailboxes(locator.account)?;
    Ok(may_offer(&item.keywords, &held, &mailboxes))
}

/// The RFC 8058 request for `url`: a POST of [`ONE_CLICK_BODY`] as a form
/// (section 3.2, as in the examples of section 8), with no cookie, no
/// authorization and no other context (section 3.1). The shell's client
/// for it must follow no redirect and reach public addresses only.
#[must_use]
pub fn one_click_request(url: &str) -> HttpRequest {
    HttpRequest {
        method: "POST".into(),
        url: url.to_owned(),
        headers: vec![(
            "Content-Type".into(),
            "application/x-www-form-urlencoded".into(),
        )],
        body: ONE_CLICK_BODY.as_bytes().to_vec(),
        max_body: Some(ONE_CLICK_MAX_BODY),
    }
}

/// What the one-click answer means for the reader: `Ok` for a 2xx status,
/// otherwise a message that says what went wrong and what to do.
///
/// # Errors
///
/// Any answer but a 2xx status, and any failure to get one.
pub fn one_click_outcome(answer: Result<HttpResponse, HttpError>) -> Result<(), String> {
    const LATER: &str = "Try again later, or open the list's unsubscribe page from the message.";
    match answer {
        Ok(response) if (200..300).contains(&response.status) => Ok(()),
        Ok(response) if (300..400).contains(&response.status) => Err(format!(
            "The list's server answered with a redirect, which one-click unsubscribing does not follow; you may still be subscribed. {LATER}"
        )),
        Ok(response) => Err(format!(
            "The list's server refused the request (HTTP {}). {LATER}",
            response.status
        )),
        Err(HttpError::Timeout) => {
            Err(format!("The list's server did not answer in time. {LATER}"))
        }
        Err(HttpError::Network(_)) => {
            Err(format!("The list's server could not be reached. {LATER}"))
        }
    }
}

/// Whether a host name may be the target of a request the app sends on
/// behalf of untrusted mail: a domain name of at least two labels that is
/// not `localhost` and not under a name reserved for local use. Addresses
/// are refused here and checked again after resolution by the shell.
#[must_use]
pub fn is_public_host_name(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    if host.is_empty() || host.len() > 253 || !host.contains('.') {
        return false;
    }
    let local_suffixes = [".localhost", ".local", ".internal", ".home.arpa", ".arpa"];
    if host == "localhost" || local_suffixes.iter().any(|s| host.ends_with(s)) {
        return false;
    }
    let labels_ok = host.split('.').all(|l| {
        !l.is_empty()
            && l.len() <= 63
            && !l.starts_with('-')
            && !l.ends_with('-')
            && l.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
    });
    // A last label that starts with a digit would let URL parsers and
    // `inet_aton` read the name as an IPv4 address (`127.0.0.0x1`); no
    // top-level domain starts with one.
    let tld_ok = host
        .rsplit('.')
        .next()
        .is_some_and(|t| t.bytes().next().is_some_and(|b| b.is_ascii_alphabetic()));
    labels_ok && tld_ok
}

// ---- reading the header -----------------------------------------------------

/// The fields of a header block this module reads, as (name, unfolded
/// value), in order: `List-Unsubscribe`, `List-Unsubscribe-Post` and
/// `DKIM-Signature`. Other fields and lines that are not fields are skipped.
fn header_fields(block: &[u8]) -> Vec<(String, Vec<u8>)> {
    const READ: [&str; 3] = [
        "List-Unsubscribe",
        "List-Unsubscribe-Post",
        "DKIM-Signature",
    ];
    let mut fields: Vec<(String, Vec<u8>)> = Vec::new();
    // Whether the field being continued is one of those read.
    let mut reading = false;
    for line in block.split(|&b| b == b'\n') {
        let line = line.strip_suffix(b"\r").unwrap_or(line);
        if line.first().is_some_and(|b| *b == b' ' || *b == b'\t') {
            if reading
                && let Some((_, value)) = fields.last_mut()
                && value.len() <= MAX_FIELD_LEN
            {
                value.extend_from_slice(line);
            }
            continue;
        }
        reading = false;
        let Some(colon) = line.iter().position(|&b| b == b':') else {
            continue;
        };
        let name = &line[..colon];
        if !READ.iter().any(|r| r.as_bytes().eq_ignore_ascii_case(name)) {
            continue;
        }
        reading = true;
        fields.push((
            String::from_utf8_lossy(name).into_owned(),
            line[colon + 1..].to_vec(),
        ));
    }
    fields
}

/// The angle-bracket addresses of a `List-Unsubscribe` value, following
/// the rules of RFC 2369 section 2: whitespace inside the brackets is
/// ignored, a field that does not start with `<` (after whitespace and
/// comments) is ignored, anything after an address is ignored unless a
/// comma comes first, and a sub-item that is not an address ends the list.
fn parse_field(value: &[u8]) -> Option<Vec<String>> {
    if value.len() > MAX_FIELD_LEN || !value.is_ascii() {
        return None;
    }
    let mut uris = Vec::new();
    let mut i = skip_cfws(value, 0)?;
    loop {
        if value.get(i) != Some(&b'<') {
            // Rule 1 for the first item, rule 3 for later ones.
            break;
        }
        let close = i + 1 + value[i + 1..].iter().position(|&b| b == b'>')?;
        let uri: String = value[i + 1..close]
            .iter()
            .filter(|b| !b.is_ascii_whitespace())
            .map(|&b| char::from(b))
            .collect();
        if uri.is_empty() || uri.len() > MAX_URI_LEN || uri.contains('<') {
            break;
        }
        uris.push(uri);
        if uris.len() >= MAX_ITEMS {
            break;
        }
        // Rule 2: only a comma continues the list.
        let Some(next) = skip_cfws(value, close + 1) else {
            break;
        };
        if value.get(next) != Some(&b',') {
            break;
        }
        let Some(next) = skip_cfws(value, next + 1) else {
            break;
        };
        i = next;
    }
    (!uris.is_empty()).then_some(uris)
}

/// The position after any whitespace and comments from `i`, or `None` for
/// an unclosed or too deeply nested comment.
fn skip_cfws(value: &[u8], mut i: usize) -> Option<usize> {
    let mut depth = 0usize;
    while let Some(&b) = value.get(i) {
        match b {
            b'(' => {
                depth += 1;
                if depth > MAX_COMMENT_DEPTH {
                    return None;
                }
            }
            b')' if depth > 0 => depth -= 1,
            b'\\' if depth > 0 => i += 1,
            _ if depth > 0 || b.is_ascii_whitespace() => {}
            _ => return Some(i),
        }
        i += 1;
    }
    (depth == 0).then_some(i)
}

/// Whether the header declares one-click (RFC 8058): exactly one
/// `List-Unsubscribe-Post` with the single value of section 5, and a
/// `DKIM-Signature` that names both fields in `h=` (section 4).
fn one_click_declared(fields: &[(String, Vec<u8>)]) -> bool {
    let mut posts = fields
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("List-Unsubscribe-Post"));
    let (Some(post), None) = (posts.next(), posts.next()) else {
        return false;
    };
    let value = String::from_utf8_lossy(&post.1);
    if !value.trim().eq_ignore_ascii_case(ONE_CLICK_BODY) {
        return false;
    }
    fields
        .iter()
        .filter(|(n, _)| n.eq_ignore_ascii_case("DKIM-Signature"))
        .any(|(_, v)| dkim_signs_list_fields(v))
}

/// Whether a `DKIM-Signature` value has an `h=` tag naming both
/// `List-Unsubscribe` and `List-Unsubscribe-Post` (RFC 6376 section 3.5
/// tag list; whitespace is ignored around the names).
fn dkim_signs_list_fields(value: &[u8]) -> bool {
    let value = String::from_utf8_lossy(value);
    value.split(';').any(|tag| {
        let Some((name, list)) = tag.split_once('=') else {
            return false;
        };
        if name.trim() != "h" {
            return false;
        }
        let names: Vec<String> = list
            .split(':')
            .map(|n| {
                n.chars()
                    .filter(|c| !c.is_whitespace())
                    .collect::<String>()
                    .to_ascii_lowercase()
            })
            .collect();
        names.iter().any(|n| n == "list-unsubscribe")
            && names.iter().any(|n| n == "list-unsubscribe-post")
    })
}

// ---- addresses --------------------------------------------------------------

fn strip_prefix_ignore_case<'a>(s: &'a str, prefix: &str) -> Option<&'a str> {
    let head = s.get(..prefix.len())?;
    head.eq_ignore_ascii_case(prefix)
        .then(|| &s[prefix.len()..])
}

/// Characters allowed in the path and query of a kept web address: RFC 3986
/// unreserved, sub-delims, `:`, `@`, `/`, `?` and `%` (checked as an escape).
fn is_uri_char(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/?%".contains(&b)
}

/// A strict `https:` address from what follows the scheme: `//`, a public
/// host name with no user part and no port other than 443, then a path and
/// query of [`is_uri_char`] with valid `%` escapes. The fragment is
/// dropped. Returns the address with a lower-case scheme and host.
fn https_url(rest: &str) -> Option<String> {
    let rest = rest.strip_prefix("//")?;
    let rest = rest.split('#').next().unwrap_or_default();
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    let (authority, tail) = rest.split_at(end);
    if authority.contains('@') {
        return None;
    }
    let host = match authority.rsplit_once(':') {
        Some((host, "443")) => host,
        Some(_) => return None,
        None => authority,
    };
    if !is_public_host_name(host) {
        return None;
    }
    if !tail.bytes().all(is_uri_char) || !valid_escapes(tail) {
        return None;
    }
    let tail = if tail.is_empty() { "/" } else { tail };
    Some(format!("https://{}{tail}", host.to_ascii_lowercase()))
}

fn valid_escapes(s: &str) -> bool {
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            if !(b.get(i + 1).is_some_and(u8::is_ascii_hexdigit)
                && b.get(i + 2).is_some_and(u8::is_ascii_hexdigit))
            {
                return false;
            }
            i += 3;
        } else {
            i += 1;
        }
    }
    true
}

/// The host of a kept web address.
fn host_of(url: &str) -> Option<String> {
    let rest = url.strip_prefix("https://")?;
    let end = rest.find(['/', '?']).unwrap_or(rest.len());
    Some(rest[..end].to_ascii_lowercase())
}

/// A `mailto:` address (RFC 6068) with exactly one recipient in its path
/// and no `to` field; only `subject` and `body` are kept. Control
/// characters are refused in the subject and folded to line breaks in the
/// body, so nothing from the field can add a header to the message.
fn mailto(rest: &str) -> Option<UnsubscribeMail> {
    let (path, query) = rest.split_once('?').unwrap_or((rest, ""));
    if !valid_escapes(path) || !valid_escapes(query) {
        return None;
    }
    let to = percent_decode(path)?;
    if !is_plain_address(&to) {
        return None;
    }
    let mut subject = None;
    let mut body = None;
    for pair in query.split('&').filter(|p| !p.is_empty()) {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        let key = percent_decode(key)?.to_ascii_lowercase();
        let value = percent_decode(value)?;
        match key.as_str() {
            // A second recipient would be hidden from the confirmation.
            "to" | "cc" | "bcc" => return None,
            "subject" if subject.is_none() => {
                if value.chars().any(|c| c.is_control() || is_format_char(c))
                    || value.chars().count() > MAX_SUBJECT_LEN
                {
                    return None;
                }
                subject = Some(value.trim().to_owned());
            }
            "body" if body.is_none() => {
                let text = value.replace("\r\n", "\n").replace('\r', "\n");
                if text
                    .chars()
                    .any(|c| (c.is_control() && c != '\n' && c != '\t') || is_format_char(c))
                    || text.chars().count() > MAX_BODY_LEN
                {
                    return None;
                }
                body = Some(text);
            }
            _ => {}
        }
    }
    Some(UnsubscribeMail {
        to,
        subject: subject
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "unsubscribe".to_owned()),
        body: body.unwrap_or_default(),
    })
}

/// Invisible formatting characters (Unicode category Cf) that could make the
/// subject or body shown in the confirmation read differently from what is
/// sent: bidirectional controls, zero-width characters, the byte-order
/// mark, soft hyphen and other format characters of the common blocks.
pub(crate) fn is_format_char(c: char) -> bool {
    matches!(
        c,
        '\u{ad}'
            | '\u{600}'..='\u{605}'
            | '\u{61c}'
            | '\u{6dd}'
            | '\u{70f}'
            | '\u{180e}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{206f}'
            | '\u{feff}'
            | '\u{fff9}'..='\u{fffb}'
            | '\u{e0001}'
            | '\u{e0020}'..='\u{e007f}'
    )
}

/// Percent-decodes to UTF-8, or `None` when the result is not UTF-8.
fn percent_decode(s: &str) -> Option<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

/// One plain address `local@domain`: a printable ASCII local part without
/// separators, and a public host name as the domain.
fn is_plain_address(s: &str) -> bool {
    let Some((local, domain)) = s.rsplit_once('@') else {
        return false;
    };
    !local.is_empty()
        && local.len() <= 64
        && local
            .bytes()
            .all(|b| b.is_ascii_graphic() && !b"\"(),:;<>@[\\]".contains(&b))
        && !local.starts_with('.')
        && !local.ends_with('.')
        && is_public_host_name(domain)
}

#[cfg(test)]
#[path = "unsubscribe_tests.rs"]
mod tests;
