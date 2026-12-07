//! Message templates and quick text (card ux-57, D62).
//!
//! See the architecture document, "Message templates and quick text". Each
//! item is one RFC 5322 message in a server folder named `Templates`,
//! marked with the header [`HEADER_KIND`]. The local store keeps a row per
//! item; writes go through the operation queue and the sync reads the
//! folder back.

use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use mail_parser::MessageParser;

use crate::backend::mail::{
    EmailAddress, EmailChange, MailBackend, MailChanges, PageRequest, RemoteEmailId, RemoteMailbox,
};
use crate::backend::submit::{MailSubmission, OutgoingMessage};
use crate::compose::{
    format_addresses, html_to_text, inline_images, outgoing_html, parse_addresses,
    sanitize_signature_html,
};
use crate::mime::{self, Copy, encode_words, header};
use crate::model::{AccountId, OperationKind, OperationState};
use crate::queue::QueueError;
use crate::shell::persistence::{Store, StoreError};
use crate::shell::{Clock, Random};

/// The folder that holds the items, matched without regard to case.
pub const FOLDER_NAME: &str = "Templates";
/// The keyword the JMAP backend sets on a stored item, so the mail sync
/// leaves it out without fetching it.
pub const KEYWORD: &str = "$nomailer-template";
/// Marks a message as one of ours: `template` or `quick-text`.
pub const HEADER_KIND: &str = "X-Nomailer-Template";
pub const HEADER_UID: &str = "X-Nomailer-Template-Id";
pub const HEADER_NAME: &str = "X-Nomailer-Template-Name";
pub const HEADER_TRIGGER: &str = "X-Nomailer-Template-Trigger";

/// Longest name, in characters.
pub const MAX_NAME_CHARS: usize = 100;
/// Longest HTML of a quick text, in bytes.
pub const MAX_QUICK_TEXT_BYTES: usize = 20_000;
/// Longest HTML of a template, in bytes (pictures are `data:` URLs inside).
pub const MAX_TEMPLATE_BYTES: usize = 1_500_000;
/// Longest trigger, in characters.
pub const MAX_TRIGGER_CHARS: usize = 20;
/// Most decoded picture bytes in one item, as for a signature.
pub const MAX_PICTURES_BYTES: usize = 512 * 1024;

/// Local id of an item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TemplateId(pub i64);

/// What an item is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum TemplateKind {
    /// A whole message: subject, body and recipients.
    Template,
    /// A short snippet inserted at the cursor.
    QuickText,
}

impl TemplateKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Template => "template",
            Self::QuickText => "quick-text",
        }
    }

    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        match text.trim().to_ascii_lowercase().as_str() {
            "template" => Some(Self::Template),
            "quick-text" => Some(Self::QuickText),
            _ => None,
        }
    }
}

/// A stored item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Template {
    pub id: TemplateId,
    pub account: AccountId,
    /// Names the item across the copies of its message on the server.
    pub uid: String,
    pub kind: TemplateKind,
    pub name: String,
    /// Empty for a quick text.
    pub subject: String,
    /// Sanitized body; pictures are `data:` URLs.
    pub html: String,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    /// For a quick text: what typing it, then a space, inserts the text.
    pub trigger: Option<String>,
    /// The server copy this row was last in step with.
    pub remote_id: Option<RemoteEmailId>,
    /// Time of the last edit, in milliseconds since the Unix epoch.
    pub updated: i64,
}

/// What the user typed when saving an item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplateInput {
    pub kind: TemplateKind,
    pub name: String,
    pub subject: String,
    pub html: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub trigger: Option<String>,
}

/// The items of an account with what the UI needs to show their state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatesView {
    pub templates: Vec<Template>,
    /// Items whose save is queued or being sent.
    pub pending: Vec<TemplateId>,
    /// Why the last save was refused, if it was and the user has not
    /// dismissed it.
    pub error: Option<String>,
}

/// Whether a server folder is the one that holds the items: top level, no
/// role, named `Templates`.
#[must_use]
pub fn is_folder(mailbox: &RemoteMailbox) -> bool {
    mailbox.parent.is_none()
        && mailbox.role.is_none()
        && mailbox.name.eq_ignore_ascii_case(FOLDER_NAME)
}

// ---- validation ----------------------------------------------------------------

fn invalid<T>(why: &str) -> Result<T, QueueError> {
    Err(QueueError::Invalid(why.to_owned()))
}

/// The decoded bytes of all pictures in a sanitized body.
fn picture_bytes(html: &str) -> usize {
    inline_images(html, "x")
        .1
        .iter()
        .map(|part| part.data.len())
        .sum()
}

/// A trigger is 1 to 20 printable characters without white space.
fn clean_trigger(trigger: Option<&str>) -> Result<Option<String>, QueueError> {
    let Some(trigger) = trigger.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(None);
    };
    if trigger.chars().count() > MAX_TRIGGER_CHARS
        || trigger.chars().any(|c| c.is_whitespace() || c.is_control())
    {
        return invalid("A trigger is at most 20 characters without spaces, for example ;thanks.");
    }
    Ok(Some(trigger.to_owned()))
}

fn clean_addresses(text: &str) -> Result<Vec<EmailAddress>, QueueError> {
    if text.trim().is_empty() {
        return Ok(Vec::new());
    }
    parse_addresses(text)
        .map_err(|e| QueueError::Invalid(format!("\"{}\" is not a valid address.", e.entry)))
}

struct Clean {
    name: String,
    subject: String,
    html: String,
    to: Vec<EmailAddress>,
    cc: Vec<EmailAddress>,
    bcc: Vec<EmailAddress>,
    trigger: Option<String>,
}

fn clean(input: &TemplateInput) -> Result<Clean, QueueError> {
    let name = input.name.trim().to_owned();
    if name.is_empty() {
        return invalid("Give it a name.");
    }
    if name.chars().count() > MAX_NAME_CHARS {
        return invalid("The name is at most 100 characters.");
    }
    let html = sanitize_signature_html(&input.html);
    let quick = input.kind == TemplateKind::QuickText;
    if html_to_text(&html).is_empty() && !html.contains("<img") {
        return invalid("There is nothing to insert yet. Type some text first.");
    }
    if html.len()
        > if quick {
            MAX_QUICK_TEXT_BYTES
        } else {
            MAX_TEMPLATE_BYTES
        }
    {
        return invalid(if quick {
            "A quick text is at most 20,000 characters. Use a template for longer text."
        } else {
            "This template is too large. Use smaller pictures."
        });
    }
    if picture_bytes(&html) > MAX_PICTURES_BYTES {
        return invalid("The pictures are too large together. Use smaller pictures.");
    }
    let (subject, to, cc, bcc) = if quick {
        (String::new(), Vec::new(), Vec::new(), Vec::new())
    } else {
        (
            input.subject.trim().to_owned(),
            clean_addresses(&input.to)?,
            clean_addresses(&input.cc)?,
            clean_addresses(&input.bcc)?,
        )
    };
    let trigger = if quick {
        clean_trigger(input.trigger.as_deref())?
    } else {
        None
    };
    Ok(Clean {
        name,
        subject,
        html,
        to,
        cc,
        bcc,
        trigger,
    })
}

// ---- the message on the server --------------------------------------------------

/// Part boundaries derived from the item, so that every attempt to file it
/// builds the same message.
struct Seeded(u64);

impl Random for Seeded {
    fn fill_bytes(&self, buf: &mut [u8]) {
        let mut state = self.0 | 1;
        for b in buf {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            *b = state.to_le_bytes()[0];
        }
    }
}

/// The message that stores `template`, the same on every attempt. `from` is
/// the account's own address; the format needs one and the reader ignores
/// it.
#[must_use]
pub fn build_message(template: &Template, from: &str) -> Vec<u8> {
    let seed = template
        .uid
        .bytes()
        .fold(template.updated.unsigned_abs(), |h, b| {
            h.wrapping_mul(1_099_511_628_211) ^ u64::from(b)
        });
    let random = Seeded(seed);
    let message_id = format!("{}.{}@nomailer.invalid", template.uid, template.updated);
    let (html, attachments) = inline_images(&template.html, &template.uid);
    let subject = if template.subject.is_empty() {
        template.name.clone()
    } else {
        template.subject.clone()
    };
    let outgoing = OutgoingMessage {
        importance: Default::default(),
        sensitivity: Default::default(),
        message_id,
        identity: None,
        from: EmailAddress {
            name: None,
            email: from.to_owned(),
        },
        sender: None,
        to: template.to.clone(),
        cc: template.cc.clone(),
        bcc: template.bcc.clone(),
        subject,
        html: outgoing_html(&html, None),
        text: html_to_text(&template.html),
        in_reply_to: Vec::new(),
        references: Vec::new(),
        attachments,
        read_receipt_to: None,
        delivery_receipt: false,
    };
    let body = mime::build(
        &outgoing,
        template.updated.div_euclid(1000),
        &random,
        Copy::Stored,
    );
    let mut head = String::new();
    header(&mut head, HEADER_KIND, template.kind.as_str());
    header(&mut head, HEADER_UID, &template.uid);
    header(&mut head, HEADER_NAME, &encode_words(&template.name));
    if let Some(trigger) = &template.trigger {
        header(&mut head, HEADER_TRIGGER, &encode_words(trigger));
    }
    let mut raw = head.into_bytes();
    raw.extend_from_slice(&body);
    raw
}

/// An item read from a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Parsed {
    pub uid: String,
    pub kind: TemplateKind,
    pub name: String,
    pub subject: String,
    pub html: String,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub trigger: Option<String>,
    /// The message's `Date`, in milliseconds.
    pub date: i64,
}

fn text_header(message: &mail_parser::Message<'_>, name: &str) -> Option<String> {
    let raw = message
        .headers()
        .value(name)
        .and_then(|value| value.as_text().map(|t| t.trim().to_owned()))
        .filter(|t| !t.is_empty())?;
    // Our headers are written as encoded words; the parser leaves the
    // value of a header it does not know as it is, so it is decoded as a
    // `Subject`, which is the same unstructured field.
    if raw.contains("=?") {
        let probe = format!("Subject: {raw}\r\n\r\n");
        if let Some(decoded) = MessageParser::default()
            .parse(probe.as_bytes())
            .and_then(|m| m.subject().map(|s| s.trim().to_owned()))
            .filter(|s| !s.is_empty())
        {
            return Some(decoded);
        }
    }
    Some(raw)
}

fn addresses(list: Option<mail_parser::AddressList<'_>>) -> Vec<EmailAddress> {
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

/// Reads a message. Returns `None` for a message that is not ours when
/// `foreign` is false; with `foreign` set (an imported file), any message
/// becomes a template named after its subject. The body is sanitized and
/// its `cid:` pictures become `data:` pictures, within the limits of
/// [`clean`]; anything over a limit is dropped, not refused, since the
/// message is somebody else's.
#[must_use]
pub fn parse_message(raw: &[u8], foreign: bool) -> Option<Parsed> {
    let message = MessageParser::default().parse(raw)?;
    let kind = text_header(&message, HEADER_KIND).and_then(|k| TemplateKind::parse(&k));
    if kind.is_none() && !foreign {
        return None;
    }
    let kind = kind.unwrap_or(TemplateKind::Template);
    let subject = message.subject().unwrap_or_default().trim().to_owned();
    let name = text_header(&message, HEADER_NAME)
        .or_else(|| (!subject.is_empty()).then(|| subject.clone()))
        .unwrap_or_else(|| "Untitled".to_owned());
    let uid = text_header(&message, HEADER_UID)
        .or_else(|| message.message_id().map(str::to_owned))
        .unwrap_or_default();
    let mut html = match crate::charset::html_body(&message) {
        Some(html) => html.into_owned(),
        None => {
            crate::compose::escape_html(&crate::charset::text_body(&message).unwrap_or_default())
                .replace('\n', "<br>")
        }
    };
    for part in message.attachments() {
        let Some(id) = part.content_id() else {
            continue;
        };
        let id = id.trim().trim_start_matches('<').trim_end_matches('>');
        let data = part.decoded();
        let data = data.as_ref();
        if id.is_empty() {
            continue;
        }
        let Some(kind_of) = crate::message::picture_type(data) else {
            continue;
        };
        let url = format!("data:{kind_of};base64,{}", mime::base64(data));
        html = html.replace(&format!("cid:{id}"), &url);
    }
    let html = sanitize_signature_html(&html);
    // The stored message carries its own page wrapper only through the
    // composer's allow-list, so nothing else is left to remove here.
    let quick = kind == TemplateKind::QuickText;
    Some(Parsed {
        uid,
        kind,
        name: name.chars().take(MAX_NAME_CHARS).collect(),
        subject: if quick { String::new() } else { subject },
        html,
        to: if quick {
            Vec::new()
        } else {
            addresses(message.to())
        },
        cc: if quick {
            Vec::new()
        } else {
            addresses(message.cc())
        },
        bcc: if quick {
            Vec::new()
        } else {
            addresses(message.bcc())
        },
        trigger: text_header(&message, HEADER_TRIGGER)
            .filter(|t| quick && !t.chars().any(char::is_whitespace)),
        date: message.date().map_or(0, |d| d.to_timestamp() * 1000),
    })
}

// ---- commands ------------------------------------------------------------------

fn new_uid<R: Random>(random: &R) -> String {
    let mut bytes = [0u8; 16];
    random.fill_bytes(&mut bytes);
    let mut uid = String::with_capacity(32);
    for b in bytes {
        let _ = write!(uid, "{b:02x}");
    }
    uid
}

/// Creates an item, or with `id` replaces what the user edited, and queues
/// its save. Local first (invariants 1 and 2): the item shows at once.
///
/// # Errors
///
/// Fails with a sentence for the user when the input is not acceptable,
/// when a trigger is already used in the account, or if the store fails.
pub fn save<S: Store, C: Clock, R: Random>(
    store: &S,
    clock: &C,
    random: &R,
    account: AccountId,
    id: Option<TemplateId>,
    input: &TemplateInput,
) -> Result<TemplateId, QueueError> {
    if store.account(account)?.is_none_or(|a| a.parent.is_some()) {
        return invalid("Templates are kept with your own accounts, not with a shared one.");
    }
    let clean = clean(input)?;
    let existing = match id {
        Some(id) => Some(store.template(id)?.ok_or(QueueError::NotFound)?),
        None => None,
    };
    if let Some(trigger) = &clean.trigger {
        let taken = store.templates(account)?.into_iter().any(|t| {
            Some(t.id) != id
                && t.trigger
                    .as_deref()
                    .is_some_and(|other| other.eq_ignore_ascii_case(trigger))
        });
        if taken {
            return invalid("Another quick text already uses this trigger.");
        }
    }
    let item = Template {
        id: existing.as_ref().map_or(TemplateId(0), |t| t.id),
        account,
        uid: existing
            .as_ref()
            .map_or_else(|| new_uid(random), |t| t.uid.clone()),
        kind: input.kind,
        name: clean.name,
        subject: clean.subject,
        html: clean.html,
        to: clean.to,
        cc: clean.cc,
        bcc: clean.bcc,
        trigger: clean.trigger,
        remote_id: existing.and_then(|t| t.remote_id),
        updated: clock.now_unix_millis(),
    };
    Ok(store.queue_template(&item, clock.now_unix_millis())?)
}

/// Removes an item and queues the removal of its server copy.
///
/// # Errors
///
/// Fails if the store fails.
pub fn delete<S: Store, C: Clock>(store: &S, clock: &C, id: TemplateId) -> Result<(), QueueError> {
    Ok(store.queue_template_delete(id, clock.now_unix_millis())?)
}

fn template_operations<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Vec<crate::model::Operation>, StoreError> {
    Ok(store
        .operations(account)?
        .into_iter()
        .filter(|o| {
            matches!(
                o.kind,
                OperationKind::SaveTemplate(_) | OperationKind::DeleteTemplate { .. }
            )
        })
        .collect())
}

/// The account's items with the state of their saves, from the store.
///
/// # Errors
///
/// Fails if the store fails.
pub fn view<S: Store>(store: &S, account: AccountId) -> Result<TemplatesView, QueueError> {
    let ops = template_operations(store, account)?;
    let pending = ops
        .iter()
        .filter(|o| o.state != OperationState::Failed)
        .filter_map(|o| match &o.kind {
            OperationKind::SaveTemplate(id) => Some(*id),
            _ => None,
        })
        .collect();
    let error = ops
        .into_iter()
        .rev()
        .find(|o| o.state == OperationState::Failed)
        .map(|o| {
            o.last_error
                .unwrap_or_else(|| "The server refused the change.".into())
        });
    Ok(TemplatesView {
        templates: store.templates(account)?,
        pending,
        error,
    })
}

/// Removes the note about a refused save. A new item whose save was refused
/// never reached the server and is removed with the note; an edited one
/// goes back to the server's version at the next sync.
///
/// # Errors
///
/// Fails if the store fails.
pub fn dismiss_failure<S: Store>(store: &S, account: AccountId) -> Result<(), QueueError> {
    for op in template_operations(store, account)? {
        if op.state != OperationState::Failed {
            continue;
        }
        if let OperationKind::SaveTemplate(id) = &op.kind
            && let Some(item) = store.template(*id)?
            && item.remote_id.is_none()
        {
            store.remove_template_row(*id)?;
        }
        store.finish_operation(op.id)?;
    }
    Ok(())
}

/// The file that exports an item: the stored message itself.
///
/// # Errors
///
/// Fails if the item does not exist or the store fails.
pub fn export<S: Store>(store: &S, id: TemplateId) -> Result<Vec<u8>, QueueError> {
    let item = store.template(id)?.ok_or(QueueError::NotFound)?;
    let from = crate::queue::sender_address(store, item.account)?;
    Ok(build_message(&item, &from))
}

/// How many files an import made into items and how many it left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ImportReport {
    pub imported: usize,
    pub skipped: usize,
}

/// Makes items from message files. A file of ours keeps its kind, name and
/// trigger; another message becomes a template named after its subject. A
/// file whose uid the account already has replaces that item.
///
/// # Errors
///
/// Fails if the store fails.
pub fn import<S: Store, C: Clock, R: Random>(
    store: &S,
    clock: &C,
    random: &R,
    account: AccountId,
    files: &[Vec<u8>],
) -> Result<ImportReport, QueueError> {
    let mut report = ImportReport::default();
    for raw in files {
        let Some(parsed) = parse_message(raw, true) else {
            report.skipped += 1;
            continue;
        };
        let existing = store
            .templates(account)?
            .into_iter()
            .find(|t| !parsed.uid.is_empty() && t.uid == parsed.uid);
        let input = TemplateInput {
            kind: parsed.kind,
            name: parsed.name,
            subject: parsed.subject,
            html: parsed.html,
            to: format_addresses(&parsed.to),
            cc: format_addresses(&parsed.cc),
            bcc: format_addresses(&parsed.bcc),
            // A trigger already in use is left out rather than refusing
            // the whole file.
            trigger: parsed.trigger,
        };
        let id = existing.as_ref().map(|t| t.id);
        let mut result = save(store, clock, random, account, id, &input);
        if result.is_err() && input.trigger.is_some() {
            let without = TemplateInput {
                trigger: None,
                ..input
            };
            result = save(store, clock, random, account, id, &without);
        }
        match result {
            Ok(_) => report.imported += 1,
            Err(QueueError::Store(e)) => return Err(QueueError::Store(e)),
            Err(_) => report.skipped += 1,
        }
    }
    Ok(report)
}

// ---- the queue's side ----------------------------------------------------------

/// Runs a queued save: files the message, then removes the copy before it.
pub(crate) async fn run_save<B, S>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    id: TemplateId,
) -> Result<(), crate::backend::mail::MailError>
where
    B: MailSubmission + MailChanges,
    S: Store,
{
    // Not an error: the item was deleted after the save was queued, and its
    // deletion is queued behind it.
    let Some(item) = store.template(id).map_err(store_failed)? else {
        return Ok(());
    };
    if !backend.templates_supported() {
        // A device-only account: the local row is the only copy.
        return Ok(());
    }
    let from = crate::queue::sender_address(store, account)
        .map_err(|_| crate::backend::mail::MailError::NotFound)?;
    let raw = build_message(&item, &from);
    let added = backend.add_template(&raw).await?;
    if let Some(old) = &item.remote_id
        && old != &added
    {
        match backend.change_email(old, &EmailChange::Destroy).await {
            Ok(()) | Err(crate::backend::mail::MailError::NotFound) => {}
            Err(e) => return Err(e),
        }
    }
    store
        .set_template_remote(id, Some(&added))
        .map_err(store_failed)?;
    Ok(())
}

fn store_failed(_: StoreError) -> crate::backend::mail::MailError {
    crate::backend::mail::MailError::Protocol("the local store failed".into())
}

/// Reads the folder and brings the local rows in step with it.
///
/// # Errors
///
/// Fails if the backend or the store fails.
pub async fn sync<B, S>(backend: &mut B, store: &S, account: AccountId) -> Result<(), QueueError>
where
    B: MailBackend + MailSubmission + MailChanges,
    S: Store,
{
    // A linked account is another user's; its templates are theirs.
    if store.account(account)?.is_none_or(|a| a.parent.is_some()) {
        return Ok(());
    }
    if !backend.templates_supported() {
        return Ok(());
    }
    let describe =
        |e: &crate::backend::mail::MailError| QueueError::Invalid(crate::queue::describe(e));
    let folders: Vec<_> = backend
        .list_mailboxes()
        .await
        .map_err(|e| describe(&e))?
        .into_iter()
        .filter(is_folder)
        .collect();
    let mut server_ids: Vec<RemoteEmailId> = Vec::new();
    for folder in folders.iter().filter(|f| f.can_hold_emails) {
        let mut after = None;
        loop {
            let page = backend
                .list_emails(&folder.id, &PageRequest { limit: 100, after })
                .await
                .map_err(|e| describe(&e))?;
            server_ids.extend(page.emails.into_iter().map(|e| e.id));
            match page.next {
                Some(next) => after = Some(next),
                None => break,
            }
        }
    }
    let operations = template_operations(store, account)?;
    let waiting_rows: HashSet<TemplateId> = operations
        .iter()
        .filter_map(|o| match &o.kind {
            OperationKind::SaveTemplate(id) => Some(*id),
            _ => None,
        })
        .collect();
    let deleting: HashSet<&RemoteEmailId> = operations
        .iter()
        .filter_map(|o| match &o.kind {
            OperationKind::DeleteTemplate { remote } => Some(remote),
            _ => None,
        })
        .collect();
    let local = store.templates(account)?;
    let known: HashMap<&RemoteEmailId, &Template> = local
        .iter()
        .filter_map(|t| t.remote_id.as_ref().map(|r| (r, t)))
        .collect();

    // What the server holds, newest copy of each uid first.
    let mut copies: HashMap<String, Vec<(RemoteEmailId, Parsed)>> = HashMap::new();
    for id in &server_ids {
        if deleting.contains(id) {
            continue;
        }
        if let Some(row) = known.get(id) {
            copies.entry(row.uid.clone()).or_default().push((
                id.clone(),
                Parsed {
                    uid: row.uid.clone(),
                    kind: row.kind,
                    name: row.name.clone(),
                    subject: row.subject.clone(),
                    html: row.html.clone(),
                    to: row.to.clone(),
                    cc: row.cc.clone(),
                    bcc: row.bcc.clone(),
                    trigger: row.trigger.clone(),
                    date: row.updated,
                },
            ));
            continue;
        }
        let raw = match backend.fetch_raw(id).await {
            Ok(raw) => raw,
            Err(crate::backend::mail::MailError::NotFound) => continue,
            Err(e) => return Err(describe(&e)),
        };
        if let Some(parsed) = parse_message(&raw, false)
            && !parsed.uid.is_empty()
        {
            copies
                .entry(parsed.uid.clone())
                .or_default()
                .push((id.clone(), parsed));
        }
    }

    // Items the server holds a copy of, whichever copy it is now.
    let held: HashSet<String> = copies.keys().cloned().collect();
    for (uid, mut list) in copies {
        list.sort_by(|a, b| b.1.date.cmp(&a.1.date).then_with(|| b.0.cmp(&a.0)));
        let mut list = list.into_iter();
        let Some((winner_id, winner)) = list.next() else {
            continue;
        };
        // Older copies of the same item: left by a save whose answer was
        // lost. Removing them is best effort; the next sync tries again.
        for (extra, _) in list {
            let _ = backend.change_email(&extra, &EmailChange::Destroy).await;
        }
        let row = store.template_by_uid(account, &uid)?;
        if let Some(row) = &row
            && (waiting_rows.contains(&row.id) || row.remote_id.as_ref() == Some(&winner_id))
        {
            continue;
        }
        let item = Template {
            id: row.as_ref().map_or(TemplateId(0), |r| r.id),
            account,
            uid,
            kind: winner.kind,
            name: winner.name,
            subject: winner.subject,
            html: winner.html,
            to: winner.to,
            cc: winner.cc,
            bcc: winner.bcc,
            trigger: winner.trigger,
            remote_id: Some(winner_id),
            updated: winner.date,
        };
        store.save_template_row(&item)?;
    }
    // An item the server holds no copy of any more was removed elsewhere,
    // unless a change of its own is waiting. (An edit made on another
    // device is a new message with the same uid, so it counts as held.)
    for row in &local {
        if row.remote_id.is_some() && !held.contains(&row.uid) && !waiting_rows.contains(&row.id) {
            store.remove_template_row(row.id)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(kind: TemplateKind) -> Template {
        Template {
            id: TemplateId(1),
            account: AccountId(1),
            uid: "0a1b2c".into(),
            kind,
            name: "Weekly update ä".into(),
            subject: if kind == TemplateKind::Template {
                "Status for the week".into()
            } else {
                String::new()
            },
            html: "<p>Hello <b>team</b></p>".into(),
            to: vec![EmailAddress {
                name: Some("Team".into()),
                email: "team@example.test".into(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            trigger: (kind == TemplateKind::QuickText).then(|| ";wk".into()),
            remote_id: None,
            updated: 1_700_000_000_000,
        }
    }

    #[test]
    fn a_template_survives_the_message() {
        let item = sample(TemplateKind::Template);
        let raw = build_message(&item, "me@example.test");
        let parsed = parse_message(&raw, false).expect("ours");
        assert_eq!(parsed.uid, item.uid);
        assert_eq!(parsed.kind, TemplateKind::Template);
        assert_eq!(parsed.name, item.name);
        assert_eq!(parsed.subject, item.subject);
        assert!(parsed.html.contains("<b>team</b>"));
        assert_eq!(parsed.to, item.to);
        assert_eq!(parsed.date, item.updated);
    }

    #[test]
    fn a_quick_text_keeps_its_trigger_and_has_no_recipients() {
        let item = sample(TemplateKind::QuickText);
        let raw = build_message(&item, "me@example.test");
        let parsed = parse_message(&raw, false).expect("ours");
        assert_eq!(parsed.kind, TemplateKind::QuickText);
        assert_eq!(parsed.trigger.as_deref(), Some(";wk"));
        assert!(parsed.subject.is_empty() && parsed.to.is_empty());
    }

    #[test]
    fn a_picture_travels_as_an_inline_part_and_comes_back_as_data() {
        let mut item = sample(TemplateKind::Template);
        let png = "data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
        item.html = format!("<p>Logo</p><p><img src=\"{png}\" alt=\"logo\"></p>");
        let raw = build_message(&item, "me@example.test");
        let text = String::from_utf8_lossy(&raw);
        assert!(text.contains("cid:") && !text.contains("data:image"));
        let parsed = parse_message(&raw, false).expect("ours");
        assert!(parsed.html.contains("data:image/png;base64,"));
        assert!(!parsed.html.contains("cid:"));
    }

    #[test]
    fn a_message_of_another_program_is_not_ours() {
        let raw = b"From: a@example.test\r\nSubject: Hi\r\n\r\nbody\r\n";
        assert!(parse_message(raw, false).is_none());
        let imported = parse_message(raw, true).expect("as a template");
        assert_eq!(imported.name, "Hi");
        assert_eq!(imported.kind, TemplateKind::Template);
    }

    #[test]
    fn hostile_html_is_sanitized_when_read() {
        let raw = format!(
            "{HEADER_KIND}: template\r\n{HEADER_UID}: u1\r\nFrom: a@example.test\r\nSubject: S\r\n\
             Content-Type: text/html\r\n\r\n<p onclick=\"x()\">hi</p><script>bad()</script>\
             <img src=\"https://tracker.example.test/p.gif\">"
        );
        let parsed = parse_message(raw.as_bytes(), false).expect("ours");
        assert!(!parsed.html.contains("script") && !parsed.html.contains("onclick"));
        assert!(!parsed.html.contains("tracker.example.test"));
    }

    #[test]
    fn the_folder_is_the_top_level_one_without_a_role() {
        let mut m = RemoteMailbox {
            id: crate::backend::mail::RemoteMailboxId("1".into()),
            name: "templates".into(),
            parent: None,
            role: None,
            can_hold_emails: true,
            total_emails: None,
            unread_emails: None,
            access: None,
        };
        assert!(is_folder(&m));
        m.role = Some(crate::backend::mail::MailboxRole::Drafts);
        assert!(!is_folder(&m));
        m.role = None;
        m.parent = Some(crate::backend::mail::RemoteMailboxId("0".into()));
        assert!(!is_folder(&m));
    }

    #[test]
    fn input_is_checked() {
        let base = TemplateInput {
            kind: TemplateKind::QuickText,
            name: "x".into(),
            subject: String::new(),
            html: "<p>ok</p>".into(),
            to: String::new(),
            cc: String::new(),
            bcc: String::new(),
            trigger: Some("bad trigger".into()),
        };
        assert!(clean(&base).is_err());
        let ok = TemplateInput {
            trigger: Some(";ok".into()),
            ..base.clone()
        };
        assert!(clean(&ok).is_ok());
        let empty = TemplateInput {
            html: "<p></p>".into(),
            ..ok.clone()
        };
        assert!(clean(&empty).is_err());
        let nameless = TemplateInput {
            name: "  ".into(),
            ..ok
        };
        assert!(clean(&nameless).is_err());
    }
}
