//! The operation queue and the commands that feed it (mail MVP slices 2
//! and 3).
//!
//! Commands write the store and enqueue an operation in one step, then
//! return; nothing here waits for the network except [`run_due`], which the
//! shell calls in the background. See the architecture document, "Mail MVP
//! slice 2", "Operation queue", and "Mail MVP slice 3", "Email changes in
//! the queue".

use std::fmt;

use crate::backend::mail::{
    EmailAddress, EmailChange, EmailSummary, ErrorKind, Keyword, MailBackend, MailChanges,
    MailError, MailboxChange, MailboxRole, PageRequest, RemoteEmailId, RemoteMailboxId,
};
use crate::backend::sieve::SieveScripts;
use crate::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingAttachment, OutgoingMessage, RemoteIdentity,
    WriteCheckpoint,
};
use crate::backend::vacation::{AutoReplies, AutoReplySettings};
use crate::compose::{
    MAX_INLINE_IMAGE_BYTES, ReplyMode, escape_html, html_to_text, inline_images, new_message_id,
    outgoing_html, outgoing_text, reply_seed, sanitize_composed, without_pictures,
};
use crate::model::{
    AccountId, AttachmentId, Draft, DraftAttachment, DraftContent, DraftId, DraftSource,
    DraftStatus, EmailId, Identity, IdentityId, LocalSignature, Mailbox, MailboxId, NewDraft,
    Operation, OperationId, OperationKind, OperationState, ReplySignature, RulesScript,
};
use crate::rules::{self, Parsed, RuleSet};
use crate::shell::persistence::StoreError;
use crate::shell::{Clock, Random, Store};

/// A release time less than this far away is kept in the local queue even
/// when the server could hold the message: a short wait (undo send) is
/// cheaper and surer here than a submission that would be cancelled.
pub const MIN_SERVER_HOLD_SECONDS: i64 = 60;

/// How long after its release time a message held by the server stays in
/// the Outbox before it is dropped from the store, in seconds.
const RELEASED_GRACE_SECONDS: i64 = 60;

/// Seconds to wait before retry `n` (1-based) after a transient failure;
/// later retries use the last value.
const BACKOFF_SECONDS: &[i64] = &[5, 15, 30, 60, 120];

/// Why a queue command failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum QueueError {
    Store(StoreError),
    /// The draft, email or account does not exist.
    NotFound,
    /// The draft is being sent and cannot change.
    NotEditable,
    /// The draft cannot be sent as it is; the text says why.
    Invalid(String),
}

impl fmt::Display for QueueError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Store(e) => e.fmt(f),
            Self::NotFound => f.write_str("the draft or message no longer exists"),
            Self::NotEditable => f.write_str("the message is already being sent"),
            Self::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for QueueError {}

impl From<StoreError> for QueueError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

// ---- commands ------------------------------------------------------------------

/// The address the account sends from by default: its first identity, or
/// its username.
fn default_sender<S: Store>(store: &S, account: AccountId) -> Result<String, QueueError> {
    if let Some(identity) = store.identities(account)?.into_iter().next() {
        return Ok(identity.email);
    }
    Ok(store
        .account(account)?
        .ok_or(QueueError::NotFound)?
        .username)
}

/// The address the account files its own generated messages under.
pub(crate) fn sender_address<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<String, QueueError> {
    default_sender(store, account)
}

/// The account a message written from `account` is sent through, and the
/// address it is sent on behalf of: a linked account (another user's,
/// shared with this user) has no identities or submission of its own, so
/// its messages go through the account it is reached through, on behalf of
/// its owner when the owner's address is known (card p4-16).
///
/// # Errors
///
/// Fails if the account does not exist or the store fails.
pub fn sending_account<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<(AccountId, Option<EmailAddress>), QueueError> {
    let stored = store.account(account)?.ok_or(QueueError::NotFound)?;
    match stored.parent {
        Some(parent) => Ok((parent, owner_address(store, &stored)?)),
        None => Ok((account, None)),
    }
}

/// The owner of a linked account as the address to send on behalf of, when
/// the owner allows it ([`crate::share::may_send_on_behalf`]).
fn owner_address<S: Store>(
    store: &S,
    linked: &crate::model::Account,
) -> Result<Option<EmailAddress>, QueueError> {
    if !crate::share::may_send_on_behalf(store, linked.id)? {
        return Ok(None);
    }
    Ok(linked.owner_email.clone().map(|email| EmailAddress {
        name: Some(linked.name.clone()).filter(|n| !n.trim().is_empty() && *n != email),
        email,
    }))
}

/// Accepts the address a draft of `account` is sent on behalf of only when
/// it is the owner of a linked account reached through `account` who allows
/// it, and then takes the owner's address and name from the store, never
/// from the caller (cards p4-16, p4-17).
fn checked_behalf<S: Store>(
    store: &S,
    account: AccountId,
    mut content: DraftContent,
) -> Result<DraftContent, QueueError> {
    let Some(asked) = content.on_behalf_of.take() else {
        return Ok(content);
    };
    for linked in store.accounts()? {
        if linked.parent != Some(account) {
            continue;
        }
        if let Some(owner) = owner_address(store, &linked)?
            && owner.email.eq_ignore_ascii_case(asked.email.trim())
        {
            content.on_behalf_of = Some(owner);
            return Ok(content);
        }
    }
    Err(QueueError::Invalid(
        "You cannot send on behalf of this address; choose another From address.".into(),
    ))
}

/// Creates an empty draft. It stays local until its first save.
///
/// # Errors
///
/// Fails if the account does not exist or the store fails.
pub fn create_draft<S: Store, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    account: AccountId,
) -> Result<DraftId, QueueError> {
    let (account, on_behalf_of) = sending_account(store, account)?;
    let identity = store.identities(account)?.into_iter().next();
    let sender = default_sender(store, account)?;
    Ok(store.create_draft(&NewDraft {
        account,
        message_id: new_message_id(random, &sender),
        content: DraftContent {
            identity: identity.map(|i| i.id),
            on_behalf_of,
            ..DraftContent::default()
        },
        quote: None,
        in_reply_to: Vec::new(),
        references: Vec::new(),
        source: None,
        now: clock.now_unix_millis(),
    })?)
}

/// Creates a reply or forward of a stored email from its raw message. The
/// identity is the one the original was addressed to, if any.
///
/// # Errors
///
/// Fails if the email does not exist, its raw message cannot be parsed, or
/// the store fails.
pub fn create_reply<S: Store, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    email: EmailId,
    raw: &[u8],
    mode: ReplyMode,
) -> Result<DraftId, QueueError> {
    let locator = store.email_locator(email)?.ok_or(QueueError::NotFound)?;
    let (account, on_behalf_of) = sending_account(store, locator.account)?;
    let identities = store.identities(account)?;
    let mut own: Vec<String> = identities.iter().map(|i| i.email.clone()).collect();
    if let Some(a) = store.account(account)? {
        own.push(a.username);
    }
    if let Some(owner) = &on_behalf_of {
        own.push(owner.email.clone());
    }
    let seed = reply_seed(raw, mode, &own)
        .ok_or_else(|| QueueError::Invalid("the original message could not be read".into()))?;
    let addressed = crate::message::render(raw);
    let identity = identities
        .iter()
        .find(|i| {
            addressed
                .to
                .iter()
                .chain(&addressed.cc)
                .any(|a| a.email.eq_ignore_ascii_case(&i.email))
        })
        .or_else(|| identities.first());
    let sender = match identity {
        Some(i) => i.email.clone(),
        None => default_sender(store, account)?,
    };
    let attach_original = mode == ReplyMode::ForwardAttachment;
    let draft = store.create_draft(&NewDraft {
        account,
        message_id: new_message_id(random, &sender),
        content: DraftContent {
            importance: Default::default(),
            on_behalf_of,
            identity: identity.map(|i| i.id),
            to: seed.to,
            cc: seed.cc,
            bcc: Vec::new(),
            subject: seed.subject.replace(['\r', '\n'], " "),
            body_html: String::new(),
            receipts: crate::model::ReceiptRequests::default(),
        },
        quote: (!attach_original).then_some(seed.quote),
        in_reply_to: seed.in_reply_to,
        references: seed.references,
        // The replied or forwarded mark is set on the original through the
        // draft's account, so it is left out when the original is in a
        // linked account (not covered, see the architecture document).
        source: (account == locator.account).then(|| DraftSource {
            email: locator.remote_id,
            keyword: Keyword::new(match mode {
                ReplyMode::Forward | ReplyMode::ForwardAttachment => Keyword::FORWARDED,
                ReplyMode::Reply | ReplyMode::ReplyAll => Keyword::ANSWERED,
            }),
        }),
        now: clock.now_unix_millis(),
    })?;
    if attach_original {
        // Forward as attachment (card p4-22): the original goes as it is,
        // as a `message/rfc822` part, with no quote.
        let subject = addressed.subject.as_deref().unwrap_or("").trim();
        let name = crate::attachment::safe_file_name(&format!(
            "{}.eml",
            if subject.is_empty() {
                "message"
            } else {
                subject
            }
        ));
        // The user's own sent copy keeps its Bcc; the new recipients must not see it.
        let raw = without_bcc(raw);
        store.add_draft_attachment(
            draft,
            &name,
            "message/rfc822",
            &raw,
            clock.now_unix_millis(),
        )?;
    }
    Ok(draft)
}

/// `raw` with every `Bcc` field of its top-level header removed, folded
/// lines included. The body is left as it is.
fn without_bcc(raw: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(raw.len());
    let mut rest = raw;
    let mut dropping = false;
    while !rest.is_empty() {
        let end = rest
            .iter()
            .position(|&b| b == b'\n')
            .map_or(rest.len(), |i| i + 1);
        let (line, next) = rest.split_at(end);
        if line == b"\r\n" || line == b"\n" {
            // The blank line that ends the header: the rest is the body.
            out.extend_from_slice(rest);
            break;
        }
        let folded = matches!(line.first(), Some(b' ' | b'\t'));
        if !folded {
            dropping = line
                .get(..3)
                .is_some_and(|name| name.eq_ignore_ascii_case(b"bcc"))
                && line[3..]
                    .iter()
                    .find(|&&b| b != b' ' && b != b'\t')
                    .is_some_and(|&b| b == b':');
        }
        if !dropping {
            out.extend_from_slice(line);
        }
        rest = next;
    }
    out
}

fn sanitized(mut content: DraftContent) -> DraftContent {
    content.body_html = sanitize_composed(&content.body_html);
    content.subject = content.subject.replace(['\r', '\n'], " ");
    content
}

/// Stores the draft's new content locally and queues it for the server.
///
/// # Errors
///
/// Fails if the draft is gone, is being sent, or the store fails.
pub fn save_draft<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    draft: DraftId,
    content: DraftContent,
) -> Result<(), QueueError> {
    let account = store.draft(draft)?.ok_or(QueueError::NotFound)?.account;
    let content = checked_behalf(store, account, content)?;
    if store.save_draft(draft, &sanitized(content), clock.now_unix_millis())? {
        Ok(())
    } else {
        Err(editability(store, draft)?)
    }
}

fn editability<S: Store>(store: &S, draft: DraftId) -> Result<QueueError, QueueError> {
    Ok(match store.draft(draft)? {
        None => QueueError::NotFound,
        Some(_) => QueueError::NotEditable,
    })
}

/// Stores the draft's final content and queues it for sending. The UI can
/// close the composer at once.
///
/// # Errors
///
/// Fails if there is no recipient or no sending identity, the draft is gone
/// or already being sent, or the store fails.
pub fn send_draft<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    draft: DraftId,
    content: DraftContent,
) -> Result<(), QueueError> {
    send_draft_at(store, clock, draft, content, None)
}

/// Like [`send_draft`], but the message is not sent before `send_at`
/// (seconds since the Unix epoch): send later and undo send. A server that
/// can hold a message does so when the time is more than
/// [`MIN_SERVER_HOLD_SECONDS`] away; otherwise the send waits in the local
/// queue and happens when the app runs at that time or later. A time that
/// has passed means an immediate send.
///
/// # Errors
///
/// As [`send_draft`].
pub fn send_draft_at<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    draft: DraftId,
    content: DraftContent,
    send_at: Option<i64>,
) -> Result<(), QueueError> {
    let content = sanitized(content);
    if content.to.is_empty() && content.cc.is_empty() && content.bcc.is_empty() {
        return Err(QueueError::Invalid("add at least one recipient".into()));
    }
    let stored = store.draft(draft)?.ok_or(QueueError::NotFound)?;
    let content = checked_behalf(store, stored.account, content)?;
    let identities = store.identities(stored.account)?;
    if !content
        .identity
        .is_some_and(|id| identities.iter().any(|i| i.id == id))
    {
        return Err(QueueError::Invalid(
            "choose a From address; if the list is empty, sync the account first".into(),
        ));
    }
    let now = clock.now_unix_millis();
    let send_at = send_at.filter(|t| *t > now.div_euclid(1000));
    if store.queue_send(draft, &content, now, send_at)? {
        Ok(())
    } else {
        Err(editability(store, draft)?)
    }
}

/// Moves an editable draft to another account with the composer's latest
/// fields (card ux-10): a new local draft on `account` with a new
/// `Message-ID`, the old draft's quote, threading headers and attachments,
/// and its save queued; the old draft is deleted and the removal of its
/// server copies queued, all in one store transaction. Moving to the
/// draft's own account is an ordinary save. Returns the draft's new id.
///
/// # Errors
///
/// Fails if the draft is gone or being sent, the identity is not one of
/// `account`'s, or the store fails.
pub fn move_draft<S: Store, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    draft: DraftId,
    account: AccountId,
    content: DraftContent,
) -> Result<DraftId, QueueError> {
    let stored = store.draft(draft)?.ok_or(QueueError::NotFound)?;
    if stored.status != DraftStatus::Editing {
        return Err(QueueError::NotEditable);
    }
    if stored.account == account {
        save_draft(store, clock, draft, content)?;
        return Ok(draft);
    }
    let identity = store
        .identities(account)?
        .into_iter()
        .find(|i| Some(i.id) == content.identity)
        .ok_or_else(|| {
            QueueError::Invalid(
                "choose a From address; if the list is empty, sync the account first".into(),
            )
        })?;
    let content = checked_behalf(store, account, content)?;
    let new = NewDraft {
        account,
        message_id: new_message_id(random, &identity.email),
        content: sanitized(content),
        quote: stored.quote,
        in_reply_to: stored.in_reply_to,
        references: stored.references,
        // The original's server id belongs to the old account.
        source: None,
        now: clock.now_unix_millis(),
    };
    match store.move_draft(draft, &new)? {
        Some(id) => Ok(id),
        None => Err(editability(store, draft)?),
    }
}

/// Most attachment bytes one message may carry. Base64 makes the message a
/// third larger, so this stays under the 50 MB the reference server accepts.
pub const MAX_ATTACHMENT_BYTES: usize = 25 * 1024 * 1024;

/// Bytes as text for a message to the user: "800 KB", "37 MB" (decimal, as
/// servers state their limits).
#[must_use]
pub fn size_text(bytes: usize) -> String {
    if bytes >= 1_000_000 {
        format!("{} MB", (bytes + 500_000) / 1_000_000)
    } else {
        format!("{} KB", bytes.div_ceil(1000).max(1))
    }
}

/// The message for an attachment the account's server would refuse: names the
/// file, what the message would carry and the limit (card p4-20).
#[must_use]
pub fn attachment_limit_message(name: &str, would_be: usize, limit: usize) -> String {
    format!(
        "{name} is too large: attachments are limited to {} in total per message and this message would carry {}",
        size_text(limit),
        size_text(would_be)
    )
}

/// [`add_attachment_within`] with the default limit, [`MAX_ATTACHMENT_BYTES`],
/// for an account whose server states none.
///
/// # Errors
///
/// As [`add_attachment_within`].
pub fn add_attachment<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    draft: DraftId,
    name: &str,
    data: &[u8],
) -> Result<AttachmentId, QueueError> {
    add_attachment_within(store, clock, draft, name, data, MAX_ATTACHMENT_BYTES)
}

/// Attaches a file to an editable draft and queues a save. `name` is made
/// safe here; the content type is guessed from its extension. `limit` is the
/// most attachment bytes the draft may carry (the server's, see
/// `MailSubmission::attachment_limit`).
///
/// # Errors
///
/// Fails if the draft is gone or being sent, the file is empty, the draft's
/// attachments would exceed `limit`, or the store fails.
pub fn add_attachment_within<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    draft: DraftId,
    name: &str,
    data: &[u8],
    limit: usize,
) -> Result<AttachmentId, QueueError> {
    match store.draft(draft)? {
        None => return Err(QueueError::NotFound),
        Some(d) if d.status != DraftStatus::Editing => return Err(QueueError::NotEditable),
        Some(_) => {}
    }
    if data.is_empty() {
        return Err(QueueError::Invalid("the file is empty".into()));
    }
    let used: usize = store.draft_attachments(draft)?.iter().map(|a| a.size).sum();
    let would_be = used.saturating_add(data.len());
    if would_be > limit {
        return Err(QueueError::Invalid(attachment_limit_message(
            &crate::attachment::safe_file_name(name),
            would_be,
            limit,
        )));
    }
    let name = crate::attachment::safe_file_name(name);
    let content_type = crate::attachment::guess_content_type(&name);
    match store.add_draft_attachment(draft, &name, content_type, data, clock.now_unix_millis())? {
        Some(id) => Ok(id),
        None => Err(editability(store, draft)?),
    }
}

/// Removes an attachment from an editable draft and queues a save.
///
/// # Errors
///
/// Fails if the draft is gone or being sent, or the store fails.
pub fn remove_attachment<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    draft: DraftId,
    attachment: AttachmentId,
) -> Result<(), QueueError> {
    if store.remove_draft_attachment(draft, attachment, clock.now_unix_millis())? {
        Ok(())
    } else {
        Err(editability(store, draft)?)
    }
}

/// The files attached to a draft, without their content.
///
/// # Errors
///
/// Fails if the store fails.
pub fn attachments<S: Store>(
    store: &S,
    draft: DraftId,
) -> Result<Vec<DraftAttachment>, QueueError> {
    Ok(store.draft_attachments(draft)?)
}

/// Deletes a draft locally and queues the removal of its server copies.
///
/// # Errors
///
/// Fails if the store fails.
pub fn discard_draft<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    draft: DraftId,
) -> Result<(), QueueError> {
    Ok(store.queue_discard(draft, clock.now_unix_millis())?)
}

/// Makes a draft whose send failed, or is still waiting for the network or a
/// retry, editable again; this is how the Outbox edits or cancels a send.
///
/// # Errors
///
/// Fails if the draft is gone, its send is in flight or already done, or the
/// store fails.
pub fn reopen_draft<S: Store>(store: &S, draft: DraftId) -> Result<(), QueueError> {
    if store.reopen_draft(draft)? {
        Ok(())
    } else {
        Err(editability(store, draft)?)
    }
}

/// What [`unschedule`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unscheduled {
    /// The draft can be edited now.
    Editable,
    /// The server holds the message; its cancellation is queued and the
    /// draft becomes editable when the server confirms.
    Queued,
}

/// Takes back a send that has not happened yet (undo send, or Cancel and
/// Edit in the Scheduled view): a send waiting in the local queue is
/// dropped at once; one the server holds is cancelled through the queue.
///
/// # Errors
///
/// Fails if the draft is gone, its send is in flight or already done, or
/// the store fails.
pub fn unschedule<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    draft: DraftId,
) -> Result<Unscheduled, QueueError> {
    let stored = store.draft(draft)?.ok_or(QueueError::NotFound)?;
    if stored.held.is_some() {
        if store.queue_cancel_scheduled(draft, clock.now_unix_millis())? {
            return Ok(Unscheduled::Queued);
        }
        return Err(QueueError::NotFound);
    }
    reopen_draft(store, draft)?;
    Ok(Unscheduled::Editable)
}

/// Retries a draft's failed operations now.
///
/// # Errors
///
/// Fails if the store fails.
pub fn retry<S: Store, C: Clock>(store: &S, clock: &C, draft: DraftId) -> Result<(), QueueError> {
    Ok(store.retry_draft_operations(draft, clock.now_unix_millis())?)
}

/// After the user gave the account a new password: retries the drafts whose
/// save or send failed because the server refused the credentials, and makes
/// every waiting operation of the account due now. Returns how many drafts
/// were retried.
///
/// # Errors
///
/// Fails if the store fails.
pub fn retry_after_sign_in<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<usize, QueueError> {
    let mut retried = 0;
    for entry in outbox(store, clock, account)? {
        if entry.failed && entry.error_kind == Some(ErrorKind::Auth) {
            retry(store, clock, entry.draft)?;
            retried += 1;
        }
    }
    store.wake_operations(account, clock.now_unix_millis())?;
    Ok(retried)
}

/// A draft that is waiting for the server, for the UI's outbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutboxEntry {
    pub draft: DraftId,
    pub subject: String,
    pub to: Vec<EmailAddress>,
    /// True when the draft is queued for sending, false when only a save is
    /// waiting.
    pub sending: bool,
    pub failed: bool,
    pub attempts: u32,
    pub error: Option<String>,
    /// The kind of `error`.
    pub error_kind: Option<ErrorKind>,
    /// The time the user chose for the send, in seconds since the Unix
    /// epoch, when it is still ahead or the server holds the message.
    pub send_at: Option<i64>,
    /// The server holds the message until `send_at`; the app need not be
    /// running then.
    pub held: bool,
    /// The cancellation of a held send is queued.
    pub cancelling: bool,
}

/// Drafts with queued operations, oldest first.
///
/// # Errors
///
/// Fails if the store fails.
pub fn outbox<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<Vec<OutboxEntry>, QueueError> {
    let operations = store.operations(account)?;
    let now = clock.now_unix_millis().div_euclid(1000);
    let mut entries = Vec::new();
    for draft in store.drafts(account)? {
        if draft.held.is_some()
            && draft
                .send_at
                .is_some_and(|t| t + RELEASED_GRACE_SECONDS < now)
        {
            // Released by the server; the store drops it at the next run.
            continue;
        }
        let ops: Vec<&Operation> = operations
            .iter()
            .filter(|o| o.kind.draft() == Some(draft.id))
            .collect();
        if ops.is_empty() && draft.status == DraftStatus::Editing {
            continue;
        }
        let last = ops.last();
        let waiting = draft.send_at.is_some_and(|t| t > now);
        let failed = ops.iter().any(|o| o.state == OperationState::Failed);
        entries.push(OutboxEntry {
            draft: draft.id,
            subject: draft.content.subject.clone(),
            to: draft.content.to.clone(),
            sending: draft.status == DraftStatus::Sending,
            failed,
            attempts: last.map_or(0, |o| o.attempts),
            // A send waiting for its time has nothing to report.
            error: last
                .and_then(|o| o.last_error.clone())
                .filter(|_| failed || !waiting),
            error_kind: last
                .and_then(|o| o.last_error.as_deref())
                .filter(|_| failed || !waiting)
                .map(error_kind),
            send_at: draft.send_at,
            held: draft.held.is_some(),
            cancelling: ops
                .iter()
                .any(|o| matches!(o.kind, OperationKind::CancelScheduled(_))),
        });
    }
    Ok(entries)
}

// ---- email changes (slice 3) ---------------------------------------------------

/// What a change command needs to know about a stored email.
struct Target {
    account: AccountId,
    remote: RemoteEmailId,
    mailboxes: Vec<RemoteMailboxId>,
}

fn target<S: Store>(store: &S, email: EmailId) -> Result<Target, QueueError> {
    let locator = store.email_locator(email)?.ok_or(QueueError::NotFound)?;
    Ok(Target {
        account: locator.account,
        remote: locator.remote_id,
        mailboxes: store.email_mailboxes(email)?,
    })
}

fn queue_change<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    target: &Target,
    change: &EmailChange,
) -> Result<(), QueueError> {
    // Local mail stays in folders on this computer; it reaches the server
    // only through an upload (card ux-41, D51).
    if let EmailChange::Mailboxes { add, .. } = change
        && crate::model::on_computer(&target.remote.0) != crate::model::on_computer(&add.0)
    {
        return Err(QueueError::Invalid(
            crate::housekeeping::MIXED_FOLDERS.into(),
        ));
    }
    check_rights(store, target, change)?;
    if store.queue_email_change(
        target.account,
        &target.remote,
        change,
        clock.now_unix_millis(),
    )? {
        Ok(())
    } else {
        Err(QueueError::NotFound)
    }
}

/// Refuses an email change the folders' rights do not allow (cards p4-16,
/// p4-17; RFC 8621 section 2): keywords need `maySetSeen` or
/// `maySetKeywords` on every folder of the email, leaving a folder needs
/// `mayRemoveItems` on it and entering one `mayAddItems`. Folders without
/// reported rights allow everything; the server has the final word.
fn check_rights<S: Store>(
    store: &S,
    target: &Target,
    change: &EmailChange,
) -> Result<(), QueueError> {
    use crate::share::{mailbox as right, mailbox_allows};
    let folders = store.mailboxes(target.account)?;
    let access = |id: &RemoteMailboxId| {
        folders
            .iter()
            .find(|m| &m.remote_id == id)
            .map(|m| (m.name.clone(), m.access.clone()))
    };
    let refuse = |name: String, what: &str| {
        Err(QueueError::Invalid(format!(
            "You cannot {what} in the folder \u{201c}{name}\u{201d}; you can only read it."
        )))
    };
    match change {
        EmailChange::Keyword { keyword, .. } => {
            let needed = if keyword.as_str() == Keyword::SEEN {
                right::SET_SEEN
            } else {
                right::SET_KEYWORDS
            };
            for m in &target.mailboxes {
                if let Some((name, a)) = access(m)
                    && !mailbox_allows(a.as_ref(), needed)
                {
                    return refuse(name, "change messages");
                }
            }
        }
        EmailChange::Mailboxes {
            remove,
            add,
            replace,
        } => {
            let leaving: Vec<&RemoteMailboxId> = if *replace {
                target.mailboxes.iter().filter(|m| *m != add).collect()
            } else {
                remove.iter().filter(|m| *m != add).collect()
            };
            for m in leaving {
                if let Some((name, a)) = access(m)
                    && !mailbox_allows(a.as_ref(), right::REMOVE_ITEMS)
                {
                    return refuse(name, "move or delete messages");
                }
            }
            if let Some((name, a)) = access(add)
                && !target.mailboxes.contains(add)
                && !mailbox_allows(a.as_ref(), right::ADD_ITEMS)
            {
                return refuse(name, "add messages");
            }
        }
        EmailChange::Destroy => {
            for m in &target.mailboxes {
                if let Some((name, a)) = access(m)
                    && !mailbox_allows(a.as_ref(), right::REMOVE_ITEMS)
                {
                    return refuse(name, "delete messages");
                }
            }
        }
    }
    Ok(())
}

/// The account's mailbox with `role`, as a server id.
fn role_mailbox<S: Store>(
    store: &S,
    account: AccountId,
    role: MailboxRole,
) -> Result<Option<RemoteMailboxId>, StoreError> {
    Ok(store
        .mailboxes(account)?
        .into_iter()
        .find(|m| m.role == Some(role))
        .map(|m| m.remote_id))
}

/// Sets or removes a keyword, such as [`Keyword::SEEN`] or
/// [`Keyword::FLAGGED`], on an email.
///
/// # Errors
///
/// Fails if the email does not exist or the store fails.
pub fn set_keyword<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    keyword: &str,
    set: bool,
) -> Result<(), QueueError> {
    let target = target(store, email)?;
    let change = EmailChange::Keyword {
        keyword: Keyword::new(keyword),
        set,
    };
    queue_change(store, clock, &target, &change)
}

/// Sets the follow-up flag of an email (card p4-23): the keyword changes of
/// [`crate::followup::changes`], each queued as a keyword change.
///
/// # Errors
///
/// Fails if the email does not exist, a date is not valid, or the store
/// fails.
pub fn set_follow_up<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    target: &crate::followup::FollowUpTarget,
    context: &crate::followup::DateContext,
) -> Result<(), QueueError> {
    crate::followup::apply(store, clock, email, target, context)
}

/// Answers the read-receipt request of a stored email (card p4-14): queues
/// `$mdnsent` on it and, when `send` is set, the receipt after it, as
/// [`OperationKind::SendReport`]. `automatic` marks a receipt sent without
/// asking (policy "Always send"). An email already answered is left alone,
/// so a receipt is never sent twice.
///
/// # Errors
///
/// Fails if the email does not exist, its body is not stored, it asks for
/// no receipt (only when sending), or the store fails.
pub fn answer_receipt<S: Store, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    email: EmailId,
    send: bool,
    automatic: bool,
) -> Result<(), QueueError> {
    use crate::receipts::{MDN_SENT, MdnInput, build_mdn, request_of};

    let item = store.email(email)?.ok_or(QueueError::NotFound)?;
    if item.keywords.contains(&Keyword::new(MDN_SENT)) {
        return Ok(());
    }
    let locator = store.email_locator(email)?.ok_or(QueueError::NotFound)?;
    let account = locator.account;
    let report = if send {
        let raw = store.raw_body(email)?.ok_or_else(|| {
            QueueError::Invalid("The message is not downloaded yet; open it again.".into())
        })?;
        let request = request_of(&raw, &item.keywords).ok_or_else(|| {
            QueueError::Invalid("This message does not ask for a read receipt.".into())
        })?;
        // From the identity the message was addressed to, as a reply is.
        let identities = store.identities(account)?;
        let addressed = crate::message::render(&raw);
        let identity = identities
            .iter()
            .find(|i| {
                addressed
                    .to
                    .iter()
                    .chain(&addressed.cc)
                    .any(|a| a.email.eq_ignore_ascii_case(&i.email))
            })
            .or_else(|| identities.first());
        let from = match identity {
            Some(i) => EmailAddress {
                name: i.name.clone(),
                email: i.email.clone(),
            },
            None => EmailAddress {
                name: None,
                email: default_sender(store, account)?,
            },
        };
        let message_id = new_message_id(random, &from.email);
        let raw = build_mdn(
            &request,
            &MdnInput {
                from: &from,
                message_id: &message_id,
                date: clock.now_unix_millis().div_euclid(1000),
                automatic,
                version: crate::version(),
            },
            random,
        );
        Some(crate::model::PendingReport {
            email: locator.remote_id.clone(),
            report: crate::backend::submit::OutgoingReport {
                message_id,
                identity: identity.map(|i| i.remote_id.clone()),
                from,
                to: request.notify,
                raw,
            },
            checkpoint: None,
            unconfirmed: false,
        })
    } else {
        None
    };
    // The mark goes first, so a server that cannot keep it is found out
    // before anything is sent (RFC 3503 section 3).
    set_keyword(store, clock, email, MDN_SENT, true)?;
    if let Some(report) = report {
        store.queue_report(account, &report, clock.now_unix_millis())?;
    }
    Ok(())
}

/// Unsubscribes from the list of a stored email by mail (card ux-59): the
/// `mailto:` target of its `List-Unsubscribe` field, read again from the
/// stored message (never taken from the caller), is sent as an ordinary
/// message through the send queue, from the identity the email was
/// addressed to, or the account's first. Refused for mail in Junk or marked
/// `$junk`, and when the message names no mail target.
///
/// # Errors
///
/// Fails if the email is gone or not downloaded, may not be unsubscribed
/// from, names no mail target, the account has no identity, or the store
/// fails.
pub fn unsubscribe_by_mail<S: Store, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    email: EmailId,
) -> Result<(), QueueError> {
    if !crate::unsubscribe::may_offer_stored(store, email)? {
        return Err(QueueError::Invalid(
            "Unsubscribing is not offered for this message.".into(),
        ));
    }
    let locator = store.email_locator(email)?.ok_or(QueueError::NotFound)?;
    let raw = store.raw_body(email)?.ok_or_else(|| {
        QueueError::Invalid("The message is not downloaded yet; open it again.".into())
    })?;
    let mail = crate::unsubscribe::of(&raw)
        .and_then(|u| u.mail)
        .ok_or_else(|| {
            QueueError::Invalid("This message gives no address to unsubscribe by mail.".into())
        })?;
    let addressed = crate::message::render(&raw);
    let draft = create_draft(store, random, clock, locator.account)?;
    let sent = (|| {
        let stored = store.draft(draft)?.ok_or(QueueError::NotFound)?;
        let identities = store.identities(stored.account)?;
        let identity = identities
            .iter()
            .find(|i| {
                addressed
                    .to
                    .iter()
                    .chain(&addressed.cc)
                    .any(|a| a.email.eq_ignore_ascii_case(&i.email))
            })
            .or_else(|| identities.first())
            .map(|i| i.id);
        let mut content = stored.content;
        content.identity = identity;
        content.to = vec![EmailAddress {
            name: None,
            email: mail.to,
        }];
        content.subject = mail.subject;
        content.body_html = crate::compose::escape_html(&mail.body).replace('\n', "<br>");
        send_draft(store, clock, draft, content)
    })();
    if sent.is_err() {
        // Best effort: an unsent draft would otherwise stay in Drafts.
        let _ = discard_draft(store, clock, draft);
    }
    sent
}

/// Most messages of one folder a rule is run on: the newest ones the store
/// holds. A folder is only partly stored until it has been listed to its end.
pub const RULE_SCAN_LIMIT: u32 = 5000;

/// The stored messages of `mailbox` that `rule` matches, newest first (card
/// p2-23). Reads only the store; nothing is queued.
///
/// # Errors
///
/// Fails if the folder does not exist, the rule cannot be tested against
/// stored mail (it looks at `Cc`), or the store fails.
pub fn rule_matches<S: Store>(
    store: &S,
    mailbox: MailboxId,
    rule: &rules::Rule,
) -> Result<Vec<rules::Candidate>, QueueError> {
    store.mailbox(mailbox)?.ok_or(QueueError::NotFound)?;
    rules::runnable_on_stored(rule).map_err(QueueError::Invalid)?;
    Ok(store
        .rule_candidates(mailbox, RULE_SCAN_LIMIT)?
        .into_iter()
        .filter(|m| rules::matches(rule, m))
        .collect())
}

/// What [`run_rule`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RuleRun {
    /// Messages the rule matched.
    pub matched: u32,
    /// Messages for which every action was queued.
    pub changed: u32,
    /// Messages for which an action was refused (for example one that
    /// vanished since the count).
    pub failed: u32,
}

/// Runs `rule` on the messages of `mailbox` that it matches: mark as read,
/// flag, then move or delete, each queued like a change the user makes by
/// hand, so it works offline and is sent in order (card p2-23).
///
/// # Errors
///
/// Fails like [`rule_matches`], or when the rule moves to a folder that does
/// not exist on the account.
pub fn run_rule<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
    rule: &rules::Rule,
) -> Result<RuleRun, QueueError> {
    let found = rule_matches(store, mailbox, rule)?;
    let account = store.mailbox(mailbox)?.ok_or(QueueError::NotFound)?.account;
    let destination = match &rule.disposition {
        rules::Disposition::MoveTo(path) => {
            let all = store.mailboxes(account)?;
            let paths = rules::folder_paths(&all, &rule_folder_separator(store, account)?);
            let at = paths.iter().position(|f| &f.path == path).ok_or_else(|| {
                QueueError::Invalid("the folder of the rule does not exist on this account".into())
            })?;
            Some(all.get(at).ok_or(QueueError::NotFound)?.id)
        }
        _ => None,
    };
    let mut run = RuleRun {
        matched: u32::try_from(found.len()).unwrap_or(u32::MAX),
        changed: 0,
        failed: 0,
    };
    for m in &found {
        let apply = || -> Result<(), QueueError> {
            if rule.mark_read && !m.keywords.contains(&Keyword::new(Keyword::SEEN)) {
                set_keyword(store, clock, m.id, Keyword::SEEN, true)?;
            }
            if rule.flag && !m.keywords.contains(&Keyword::new(Keyword::FLAGGED)) {
                set_keyword(store, clock, m.id, Keyword::FLAGGED, true)?;
            }
            match (&rule.disposition, destination) {
                (rules::Disposition::MoveTo(_), Some(to)) => {
                    move_email(store, clock, m.id, Some(mailbox), to)?;
                }
                (rules::Disposition::Delete(_), _) => delete_email(store, clock, m.id)?,
                _ => {}
            }
            Ok(())
        };
        match apply() {
            Ok(()) => run.changed += 1,
            Err(_) => run.failed += 1,
        }
    }
    Ok(run)
}

/// Longest folder name accepted, in characters.
const MAX_FOLDER_NAME: usize = 255;

/// Creates a folder named `name` under `parent` (a top-level folder when
/// `None`). The folder is stored at once as a placeholder and created on the
/// server through the queue, so it can be used, and mail moved into it,
/// while offline. Returns the placeholder.
///
/// # Errors
///
/// Fails if the name is empty, too long, holds a control character or
/// repeats a sibling's name (compared without regard to case), if the
/// account or parent does not exist, or the store fails.
pub fn create_mailbox<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    name: &str,
    parent: Option<MailboxId>,
) -> Result<Mailbox, QueueError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(QueueError::Invalid("Enter a name for the folder.".into()));
    }
    if name.chars().count() > MAX_FOLDER_NAME || name.chars().any(char::is_control) {
        return Err(QueueError::Invalid(
            "That folder name is not valid. Use up to 255 characters without control characters."
                .into(),
        ));
    }
    let parent_remote = match parent {
        Some(p) => {
            let m = store.mailbox(p)?.ok_or(QueueError::NotFound)?;
            if m.account != account {
                return Err(QueueError::NotFound);
            }
            if m.local {
                return Err(QueueError::Invalid(
                    "New folders can't be created on this computer; create them on the server."
                        .into(),
                ));
            }
            if !crate::share::mailbox_allows(m.access.as_ref(), crate::share::mailbox::CREATE_CHILD)
            {
                return Err(QueueError::Invalid(format!(
                    "You cannot create folders in \u{201c}{}\u{201d}.",
                    m.name
                )));
            }
            Some(m.remote_id)
        }
        // Another user's account (cards p4-16, p4-17): only inside a folder
        // they share with that right.
        None if store.account(account)?.is_some_and(|a| a.is_linked()) => {
            return Err(QueueError::Invalid(
                "You cannot create a top-level folder in another person's mailbox; create it \
                 inside a shared folder."
                    .into(),
            ));
        }
        None => None,
    };
    let taken = store
        .mailboxes(account)?
        .into_iter()
        .any(|m| m.parent == parent_remote && m.name.to_lowercase() == name.to_lowercase());
    if taken {
        return Err(QueueError::Invalid(
            "A folder with that name already exists there.".into(),
        ));
    }
    store
        .queue_create_mailbox(account, name, parent, clock.now_unix_millis())?
        .ok_or(QueueError::NotFound)
}

/// Moves an email from the mailbox `from` to `to`. Without `from` (for
/// example from search results) the email leaves every mailbox it is in.
///
/// # Errors
///
/// Fails if the email or a mailbox does not exist, the mailboxes are of
/// another account, the email is not in `from`, or the store fails.
pub fn move_email<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    from: Option<MailboxId>,
    to: MailboxId,
) -> Result<(), QueueError> {
    let target = target(store, email)?;
    let mailbox = |id: MailboxId| -> Result<RemoteMailboxId, QueueError> {
        let m = store.mailbox(id)?.ok_or(QueueError::NotFound)?;
        if m.account == target.account {
            Ok(m.remote_id)
        } else {
            Err(QueueError::NotFound)
        }
    };
    let to = mailbox(to)?;
    let change = match from {
        Some(from) => {
            let from = mailbox(from)?;
            if from == to {
                return Ok(());
            }
            if !target.mailboxes.contains(&from) {
                return Err(QueueError::Invalid(
                    "the message is no longer in that folder".into(),
                ));
            }
            EmailChange::Mailboxes {
                remove: vec![from],
                add: to,
                replace: false,
            }
        }
        None => EmailChange::Mailboxes {
            remove: target.mailboxes.clone(),
            add: to,
            replace: true,
        },
    };
    queue_change(store, clock, &target, &change)
}

/// The emails of the conversation `email` belongs to that are in `mailbox`,
/// oldest first (invariant 6: an email counts in each mailbox it is in). An
/// email without a conversation id is a conversation of one.
pub(crate) fn conversation_in<S: Store>(
    store: &S,
    email: EmailId,
    mailbox: MailboxId,
) -> Result<Vec<EmailId>, QueueError> {
    let remote = store
        .mailbox(mailbox)?
        .ok_or(QueueError::NotFound)?
        .remote_id;
    let mut ids = Vec::new();
    for item in store.conversation_of(email)? {
        if store.email_mailboxes(item.id)?.contains(&remote) {
            ids.push(item.id);
        }
    }
    if ids.is_empty() {
        return Err(QueueError::Invalid(
            "the conversation is no longer in that folder".into(),
        ));
    }
    Ok(ids)
}

/// Moves every email of the conversation of `email` that is in `from` to
/// `to`, as [`move_email`] does for one. Emails of the conversation that are
/// in other mailboxes stay where they are. Returns how many were moved.
///
/// # Errors
///
/// As [`move_email`]; also if no email of the conversation is in `from`.
pub fn move_conversation<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    from: MailboxId,
    to: MailboxId,
) -> Result<usize, QueueError> {
    let ids = conversation_in(store, email, from)?;
    for id in &ids {
        move_email(store, clock, *id, Some(from), to)?;
    }
    Ok(ids.len())
}

/// Moves every email of the conversation of `email` that is in `mailbox` to
/// Trash, as [`delete_email`] does for one. Returns how many were deleted.
///
/// # Errors
///
/// As [`delete_email`]; also if no email of the conversation is in `mailbox`.
pub fn delete_conversation<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    mailbox: MailboxId,
) -> Result<usize, QueueError> {
    let ids = conversation_in(store, email, mailbox)?;
    for id in &ids {
        delete_email(store, clock, *id)?;
    }
    Ok(ids.len())
}

/// Sets or removes a keyword on every email of the conversation of `email`
/// that is in `mailbox`. Returns how many emails were changed.
///
/// # Errors
///
/// As [`set_keyword`]; also if no email of the conversation is in `mailbox`.
pub fn set_conversation_keyword<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    mailbox: MailboxId,
    keyword: &str,
    set: bool,
) -> Result<usize, QueueError> {
    let ids = conversation_in(store, email, mailbox)?;
    for id in &ids {
        set_keyword(store, clock, *id, keyword, set)?;
    }
    Ok(ids.len())
}

/// Moves an email to the Trash mailbox, out of every other mailbox.
///
/// # Errors
///
/// Fails if the email does not exist, the account has no Trash mailbox,
/// the email is already only in Trash, or the store fails.
pub fn delete_email<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
) -> Result<(), QueueError> {
    let target = target(store, email)?;
    if crate::model::on_computer(&target.remote.0) {
        return delete_local(store, clock, &target);
    }
    let trash = role_mailbox(store, target.account, MailboxRole::Trash)?.ok_or_else(|| {
        QueueError::Invalid(
            "this account has no Deleted Items folder; sync the account and try again".into(),
        )
    })?;
    if target.mailboxes == [trash.clone()] {
        return Err(QueueError::Invalid(
            "the message is already in Deleted Items; delete it permanently from there".into(),
        ));
    }
    let change = EmailChange::Mailboxes {
        remove: target.mailboxes.clone(),
        add: trash,
        replace: true,
    };
    queue_change(store, clock, &target, &change)
}

/// Deletes a local message (card ux-41, D51): into the local folder that
/// was Deleted Items, or for good when it is already there or there is
/// none. Nothing reaches a server.
fn delete_local<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    target: &Target,
) -> Result<(), QueueError> {
    let trash = store
        .mailboxes(target.account)?
        .into_iter()
        .find(|m| m.local && m.local_role == Some(MailboxRole::Trash))
        .map(|m| m.remote_id);
    let change = match trash {
        Some(trash) if target.mailboxes != [trash.clone()] => EmailChange::Mailboxes {
            remove: target.mailboxes.clone(),
            add: trash,
            replace: true,
        },
        _ => EmailChange::Destroy,
    };
    queue_change(store, clock, target, &change)
}

/// Deletes an email permanently. Only an email in the Trash mailbox can be
/// deleted this way; the UI asks for confirmation first. An email that is
/// also in other mailboxes is only removed from Trash.
///
/// # Errors
///
/// Fails if the email does not exist, is not in Trash, or the store fails.
pub fn destroy_email<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
) -> Result<(), QueueError> {
    let target = target(store, email)?;
    if crate::model::on_computer(&target.remote.0) {
        return queue_change(store, clock, &target, &EmailChange::Destroy);
    }
    let trash = role_mailbox(store, target.account, MailboxRole::Trash)?
        .filter(|t| target.mailboxes.contains(t))
        .ok_or_else(|| {
            QueueError::Invalid("only messages in Deleted Items can be deleted permanently".into())
        })?;
    // An email that is also in other mailboxes (invariant 6) only leaves
    // Trash; it is destroyed only when Trash is all that holds it.
    let change = match target.mailboxes.iter().find(|m| **m != trash) {
        Some(other) => EmailChange::Mailboxes {
            remove: vec![trash],
            add: other.clone(),
            replace: false,
        },
        None => EmailChange::Destroy,
    };
    queue_change(store, clock, &target, &change)
}

/// An email change the server refused. Its local effect was undone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FailedChange {
    pub operation: OperationId,
    /// What the user did, for example "Move" or "Mark as read".
    pub action: &'static str,
    /// The email's subject, if it is still stored.
    pub subject: Option<String>,
    pub error: Option<String>,
    /// The kind of `error`.
    pub error_kind: Option<ErrorKind>,
}

pub(crate) fn action(change: &EmailChange, trash: Option<&RemoteMailboxId>) -> &'static str {
    match change {
        EmailChange::Keyword { keyword, set } => match (keyword.as_str(), set) {
            (Keyword::SEEN, true) => "Mark as read",
            (Keyword::SEEN, false) => "Mark as unread",
            (Keyword::FLAGGED, true) => "Flag",
            (Keyword::FLAGGED, false) => "Clear flag",
            _ => "Change",
        },
        EmailChange::Mailboxes { add, .. } if Some(add) == trash => "Delete",
        EmailChange::Mailboxes { .. } => "Move",
        EmailChange::Destroy => "Delete permanently",
    }
}

/// The account's refused email changes, oldest first.
///
/// # Errors
///
/// Fails if the store fails.
pub fn failed_changes<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Vec<FailedChange>, QueueError> {
    let trash = role_mailbox(store, account, MailboxRole::Trash)?;
    let mut list = Vec::new();
    for op in store.operations(account)? {
        if op.state != OperationState::Failed {
            continue;
        }
        if let OperationKind::ChangeEmail { email, change } = &op.kind {
            let subject = store
                .emails_by_remote(account, std::slice::from_ref(email))?
                .into_iter()
                .next()
                .and_then(|e| e.subject);
            list.push(FailedChange {
                operation: op.id,
                action: action(change, trash.as_ref()),
                subject,
                error: op.last_error.clone(),
                error_kind: op.last_error.as_deref().map(error_kind),
            });
        }
        if let OperationKind::ChangeMailbox { change } = &op.kind {
            let folders = store.mailboxes(account)?;
            let name_of = |id: &RemoteMailboxId| {
                folders
                    .iter()
                    .find(|m| &m.remote_id == id)
                    .map(|m| m.name.clone())
            };
            let (action, folder) = match change {
                MailboxChange::Update {
                    mailbox,
                    name,
                    parent,
                } => {
                    let stored = folders.iter().find(|m| &m.remote_id == mailbox);
                    let action = if parent.is_some() && parent.as_ref() == trash.as_ref() {
                        "Delete folder"
                    } else if stored.is_some_and(|m| &m.name != name) {
                        "Rename folder"
                    } else {
                        "Move folder"
                    };
                    (action, Some(name.clone()))
                }
                MailboxChange::Destroy { mailboxes } => (
                    "Delete folder permanently",
                    mailboxes.last().and_then(name_of),
                ),
                MailboxChange::MarkRead { mailbox, .. } => ("Mark all as read", name_of(mailbox)),
                MailboxChange::Empty { mailbox, .. } => ("Empty folder", name_of(mailbox)),
                MailboxChange::Share { mailbox, .. } => ("Share folder", name_of(mailbox)),
            };
            list.push(FailedChange {
                operation: op.id,
                action,
                subject: folder,
                error: op.last_error.clone(),
                error_kind: op.last_error.as_deref().map(error_kind),
            });
        }
    }
    Ok(list)
}

/// Removes a refused email change from the list.
///
/// # Errors
///
/// Fails if it is not a failed email change of the account, or the store
/// fails.
pub fn dismiss_change<S: Store>(
    store: &S,
    account: AccountId,
    operation: OperationId,
) -> Result<(), QueueError> {
    let known = store.operations(account)?.into_iter().any(|o| {
        o.id == operation
            && o.state == OperationState::Failed
            && matches!(
                o.kind,
                OperationKind::ChangeEmail { .. } | OperationKind::ChangeMailbox { .. }
            )
    });
    if !known {
        return Err(QueueError::NotFound);
    }
    Ok(store.finish_operation(operation)?)
}

/// Makes a refused email change again: queues the same change anew, applied
/// to the store at once as when the user made it, and drops the refused one.
/// See "Sign-in errors, stored passwords and refused changes" in the
/// architecture document.
///
/// # Errors
///
/// [`QueueError::NotFound`] if it is not a refused email change of the
/// account; [`QueueError::Invalid`] if the message is no longer stored or
/// the destination folder no longer exists, in which case the refused change
/// stays listed; or the store fails.
pub fn retry_change<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    operation: OperationId,
) -> Result<(), QueueError> {
    let refused = store.operations(account)?.into_iter().find(|o| {
        o.id == operation
            && o.state == OperationState::Failed
            && matches!(
                o.kind,
                OperationKind::ChangeEmail { .. } | OperationKind::ChangeMailbox { .. }
            )
    });
    if refused
        .as_ref()
        .is_some_and(|o| o.last_error.as_deref() == Some(crate::account_change::NOT_MADE))
    {
        // Made for the old server: its ids could name another message or
        // folder on the new one (card ux-41, D51).
        return Err(QueueError::Invalid(
            "This change was made for the old server and can't be made again. Make it again \
             on the message."
                .into(),
        ));
    }
    if let Some(Operation {
        kind: OperationKind::ChangeMailbox { change },
        ..
    }) = &refused
    {
        // The folders must still exist; the change is queued anew as made.
        let folders = store.mailboxes(account)?;
        if !change
            .mailboxes()
            .iter()
            .all(|id| folders.iter().any(|m| &m.remote_id == *id))
        {
            return Err(QueueError::Invalid("the folder no longer exists".into()));
        }
        store.queue_mailbox_change(account, change, clock.now_unix_millis())?;
        return Ok(store.finish_operation(operation)?);
    }
    let Some(Operation {
        kind: OperationKind::ChangeEmail { email, change },
        ..
    }) = refused
    else {
        return Err(QueueError::NotFound);
    };
    if let EmailChange::Mailboxes { add, .. } = &change
        && !store
            .mailboxes(account)?
            .iter()
            .any(|m| &m.remote_id == add)
    {
        return Err(QueueError::Invalid(
            "the destination folder no longer exists".into(),
        ));
    }
    if !store.queue_email_change(account, &email, &change, clock.now_unix_millis())? {
        return Err(QueueError::Invalid("the message no longer exists".into()));
    }
    Ok(store.finish_operation(operation)?)
}

// ---- running the queue ---------------------------------------------------------

/// What one run of the queue did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunReport {
    pub done: usize,
    pub failed: usize,
    pub deferred: usize,
    /// Refused email changes whose local effect was undone.
    pub rolled_back: usize,
}

impl RunReport {
    /// True when something changed on the server, or a rollback left the
    /// stored counts to be refreshed, so a sync is worthwhile.
    #[must_use]
    pub fn changed_server(&self) -> bool {
        self.done > 0 || self.rolled_back > 0
    }
}

enum OpError {
    Mail(MailError),
    Store(StoreError),
    /// The operation no longer applies (its draft was deleted or changed
    /// state); it is dropped.
    Gone,
    /// The account is not ready (no Drafts folder known yet); retried later.
    NotReady(&'static str),
    /// The draft cannot be sent as it is.
    Invalid(&'static str),
}

impl From<MailError> for OpError {
    fn from(e: MailError) -> Self {
        Self::Mail(e)
    }
}

impl From<StoreError> for OpError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

/// The sentence every shell and the queue use for refused credentials; a
/// shell may add advice after it. [`error_kind`] relies on it.
pub const AUTH_REFUSED: &str = "The server refused the username or password.";

/// How every text about an unreachable server starts. [`error_kind`] relies
/// on it.
pub const NETWORK_FAILED: &str = "Could not reach the server";

/// The kind of a stored error text (`Operation::last_error`). The queue
/// keeps only the text, which the core and the shells always write from
/// fixed wording, so the kind is recovered from it; see "Sign-in errors,
/// stored passwords and refused changes" in the architecture document. A
/// text this does not recognise is [`ErrorKind::Other`].
#[must_use]
pub fn error_kind(text: &str) -> ErrorKind {
    const SERVER: [&str; 8] = [
        "The server ",
        "The rules ",
        "Another Sieve script ",
        "The destination folder is full",
        "The mailbox is full",
        "The message ",
        "The folder could not be created",
        "nomailer could not c",
    ];
    if text.starts_with(AUTH_REFUSED) {
        ErrorKind::Auth
    } else if text.starts_with(NETWORK_FAILED) {
        ErrorKind::Network
    } else if SERVER.iter().any(|p| text.starts_with(p)) {
        ErrorKind::Server
    } else {
        ErrorKind::Other
    }
}

/// User-facing text for a failed operation. It never quotes server text,
/// which could contain addresses.
#[must_use]
pub fn describe(e: &MailError) -> String {
    match e {
        MailError::Authentication => AUTH_REFUSED.into(),
        MailError::Network(detail) => format!("{NETWORK_FAILED} ({detail})."),
        MailError::Rejected(kind) => match kind.as_str() {
            "forbiddenFrom" => "The server does not allow sending from this address.".into(),
            "forbiddenToSend" => "The server does not allow this account to send mail.".into(),
            "tooManyRecipients" => "The message has more recipients than the server allows.".into(),
            "noRecipients" | "invalidRecipients" => {
                "The server refused one or more recipient addresses.".into()
            }
            "tooLarge" => "The message is larger than the server accepts.".into(),
            "overQuota" => "The mailbox is full.".into(),
            _ => "The server refused the message.".into(),
        },
        MailError::Unconfirmed => {
            "nomailer could not confirm whether this message was already sent. \
             Check Sent Items; choose Retry only if it is not there."
                .into()
        }
        other => format!("The server could not be used: {other}."),
    }
}

pub(crate) fn backoff_millis(attempts: u32) -> i64 {
    let index = usize::try_from(attempts.saturating_sub(1)).unwrap_or(usize::MAX);
    let seconds = BACKOFF_SECONDS
        .get(index)
        .or(BACKOFF_SECONDS.last())
        .copied()
        .unwrap_or(120);
    seconds * 1000
}

/// Runs the account's due operations, oldest first. Stops at the first
/// transient failure, since the next operation would most likely fail the
/// same way.
///
/// # Errors
///
/// Fails only if the store fails; operation failures are recorded on the
/// operations.
pub async fn run_due<
    B: MailBackend + MailSubmission + MailChanges + AutoReplies + SieveScripts,
    S: Store,
    C: Clock,
>(
    backend: &mut B,
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<RunReport, StoreError> {
    let mut report = RunReport::default();
    // Messages the server held and has released are no longer of interest.
    store.purge_released(clock.now_unix_millis().div_euclid(1000) - RELEASED_GRACE_SECONDS)?;
    // Calendar and contact operations run in `pim::ops::run_due`.
    let due: Vec<Operation> = store
        .due_operations(clock.now_unix_millis())?
        .into_iter()
        .filter(|o| o.account == account && !o.kind.is_pim())
        .collect();
    let mut stopped: Option<String> = None;
    // A created folder gives its placeholder id to the server's, which
    // changes the operations that name it: later ones are read again.
    let mut renamed = false;
    for op in due {
        let op = if renamed {
            match store
                .operations(account)?
                .into_iter()
                .find(|o| o.id == op.id)
            {
                Some(fresh) => fresh,
                None => continue,
            }
        } else {
            op
        };
        if let Some(error) = &stopped {
            // The server just failed; the rest waits as long, without an
            // attempt counted.
            store.defer_operation(op.id, clock.now_unix_millis() + backoff_millis(1), error)?;
            continue;
        }
        if let Some(wait_until) = earlier_change(store, &op)? {
            // An older change of the same email waits out a backoff; this
            // one follows it, so the user's last action wins. No attempt
            // is counted.
            store.defer_operation(
                op.id,
                wait_until.max(clock.now_unix_millis() + 1000),
                "Waiting for an earlier change to this message.",
            )?;
            continue;
        }
        if names_placeholder(&op.kind) {
            // The folder is not on the server yet; its creation is queued
            // before this change and has not finished.
            store.defer_operation(
                op.id,
                clock.now_unix_millis() + backoff_millis(1),
                "Waiting for the folder to be created.",
            )?;
            continue;
        }
        if let OperationKind::Send(id) = &op.kind
            && let Some(until) = local_wait(backend, store, *id, clock.now_unix_millis())?
        {
            // Not before the time the user chose, and the server cannot
            // hold it: it waits here. No attempt is counted.
            store.defer_operation(op.id, until, "Waiting for the time chosen for sending.")?;
            report.deferred += 1;
            continue;
        }
        if !store.begin_attempt(op.id)? {
            continue;
        }
        let attempts = op.attempts + 1;
        match execute(backend, store, &op, clock.now_unix_millis()).await {
            Ok(()) | Err(OpError::Gone) => {
                renamed |= matches!(op.kind, OperationKind::CreateMailbox { .. });
                store.finish_operation(op.id)?;
                report.done += 1;
            }
            Err(OpError::Store(e)) => {
                // Best effort, so the operation is not left in flight.
                let _ = store.defer_operation(
                    op.id,
                    clock.now_unix_millis() + backoff_millis(attempts),
                    "The local mail store failed.",
                );
                return Err(e);
            }
            Err(OpError::Mail(MailError::Authentication)) if op.kind.is_user_change() => {
                // A change waits for working credentials rather than being
                // rolled back.
                store.defer_operation(
                    op.id,
                    clock.now_unix_millis() + backoff_millis(attempts),
                    &describe(&MailError::Authentication),
                )?;
                report.deferred += 1;
                stopped = Some(describe(&MailError::Authentication));
            }
            Err(OpError::Mail(e)) if e.is_transient() => {
                store.defer_operation(
                    op.id,
                    clock.now_unix_millis() + backoff_millis(attempts),
                    &describe(&e),
                )?;
                report.deferred += 1;
                stopped = Some(describe(&e));
            }
            Err(OpError::NotReady(why)) => {
                store.defer_operation(
                    op.id,
                    clock.now_unix_millis() + backoff_millis(attempts),
                    why,
                )?;
                report.deferred += 1;
            }
            Err(OpError::Mail(e)) if op.kind.is_user_change() => {
                let text = match (&op.kind, &e) {
                    (OperationKind::SetSignature { .. }, MailError::Rejected(kind))
                        if kind == "invalidProperties" =>
                    {
                        "The server did not accept this signature.".to_owned()
                    }
                    (OperationKind::CreateMailbox { .. }, MailError::Rejected(_)) => {
                        "The server did not create the folder. Check that no folder with \
                         that name exists there."
                            .to_owned()
                    }
                    (OperationKind::ChangeMailbox { .. }, MailError::Rejected(_)) => {
                        "The server did not make this change to the folder.".to_owned()
                    }
                    _ => describe_change(&e),
                };
                store.fail_operation(op.id, &text)?;
                report.failed += 1;
                match &op.kind {
                    OperationKind::ChangeEmail { email, change } => {
                        roll_back(backend, store, op.account, email, change).await?;
                    }
                    OperationKind::SetSignature { .. } => {
                        roll_back_signature(backend, store, op.account).await?;
                    }
                    OperationKind::ChangeMailbox { change } => {
                        roll_back_mailbox(backend, store, op.account, change).await?;
                    }
                    OperationKind::CreateMailbox { temp, .. } => {
                        // Changes waiting to move mail into the folder
                        // cannot happen; they are undone with it.
                        for waiting in store.operations(op.account)? {
                            if let OperationKind::ChangeEmail { email, change } = &waiting.kind
                                && change.names_mailbox(temp)
                            {
                                store.fail_operation(
                                    waiting.id,
                                    "The folder could not be created.",
                                )?;
                                roll_back(backend, store, op.account, email, change).await?;
                            }
                        }
                        store.discard_placeholder_mailbox(op.account, temp)?;
                    }
                    // A refused save keeps the local item and shows the
                    // reason; the next sync or the user's dismissal settles
                    // it (see `templates::dismiss_failure`).
                    OperationKind::SaveTemplate(_) | OperationKind::DeleteTemplate { .. } => {}
                    OperationKind::SetRules { .. } => {
                        // The server's script replaces the stored one, so
                        // the dialog shows what is really in effect.
                        let _ = read_rules(backend, store, clock, op.account).await;
                    }
                    _ => roll_back_auto_replies(backend, store, op.account).await?,
                }
                report.rolled_back += 1;
            }
            Err(OpError::Mail(e)) => {
                if e == MailError::Unconfirmed
                    && let Some(draft) = op.kind.draft()
                {
                    // The user decides; a retry starts from a new checkpoint.
                    store.set_draft_checkpoint(draft, None, false)?;
                }
                if e == MailError::Unconfirmed && matches!(op.kind, OperationKind::SendReport(_)) {
                    store.set_report_checkpoint(op.id, None, false)?;
                }
                let text = match (&op.kind, &e) {
                    (OperationKind::SaveDraft(_), MailError::Unconfirmed) => {
                        "nomailer could not check for earlier copies of this draft. \
                         Retry saves it again; an extra copy may stay in Drafts."
                            .to_owned()
                    }
                    _ => describe(&e),
                };
                store.fail_operation(op.id, &text)?;
                report.failed += 1;
            }
            Err(OpError::Invalid(why)) => {
                store.fail_operation(op.id, why)?;
                report.failed += 1;
            }
        }
    }
    Ok(report)
}

/// Records a failure to reach the account at all (no connection, no
/// password) on every operation due for it, counting an attempt for each:
/// transient failures are retried with backoff, others wait for the user.
///
/// # Errors
///
/// Fails if the store fails.
pub fn postpone_due<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    error: &str,
    transient: bool,
) -> Result<(), StoreError> {
    let now = clock.now_unix_millis();
    for op in store
        .due_operations(now)?
        .into_iter()
        .filter(|o| o.account == account)
    {
        if !store.begin_attempt(op.id)? {
            continue;
        }
        // Email changes keep waiting: failing one would undo what the user
        // did because the account could not be reached.
        if transient || op.kind.is_user_change() {
            store.defer_operation(op.id, now + backoff_millis(op.attempts + 1), error)?;
        } else {
            store.fail_operation(op.id, error)?;
        }
    }
    Ok(())
}

/// Where drafts and sent messages of the account are filed.
fn folders<S: Store>(store: &S, account: AccountId) -> Result<Folders, OpError> {
    let mailboxes = store.mailboxes(account)?;
    let role = |r: MailboxRole| {
        mailboxes
            .iter()
            .find(|m| m.role == Some(r))
            .map(|m| m.remote_id.clone())
    };
    let drafts = role(MailboxRole::Drafts).ok_or(OpError::NotReady(
        "Waiting for the account's Drafts folder; sync the account.",
    ))?;
    Ok(Folders {
        drafts,
        sent: role(MailboxRole::Sent),
    })
}

/// Builds the message for the server from a stored draft. The receipts the
/// draft asks for are only requested when it is `sending`: a saved draft
/// carries none.
fn outgoing<S: Store>(
    store: &S,
    draft: &Draft,
    sending: bool,
) -> Result<(OutgoingMessage, Folders), OpError> {
    let folders = folders(store, draft.account)?;
    let identities = store.identities(draft.account)?;
    let identity = draft
        .content
        .identity
        .and_then(|id| identities.iter().find(|i| i.id == id));
    let from = match identity {
        Some(i) => EmailAddress {
            name: i.name.clone(),
            email: i.email.clone(),
        },
        None => EmailAddress {
            name: None,
            email: store.account(draft.account)?.ok_or(OpError::Gone)?.username,
        },
    };
    // Sending on behalf of another address (card p4-16): it is From, and
    // the identity that submits the message is Sender.
    let (from, sender) = match &draft.content.on_behalf_of {
        Some(owner) if !owner.email.eq_ignore_ascii_case(&from.email) => {
            (owner.clone(), Some(from))
        }
        _ => (from, None),
    };
    let quote = draft.quote.as_ref();
    // Pictures of the body (a signature's) go out as inline parts, never as
    // `data:` or remote sources (card p2-sig-01).
    let (body, inline) = inline_images(&draft.content.body_html, &draft.message_id);
    let message = OutgoingMessage {
        message_id: draft.message_id.clone(),
        identity: identity.map(|i| i.remote_id.clone()),
        to: draft.content.to.clone(),
        cc: draft.content.cc.clone(),
        bcc: draft.content.bcc.clone(),
        subject: draft.content.subject.clone(),
        html: outgoing_html(&body, quote),
        text: outgoing_text(&draft.content.body_html, quote),
        in_reply_to: draft.in_reply_to.clone(),
        references: draft.references.clone(),
        attachments: store
            .draft_attachments(draft.id)?
            .into_iter()
            .map(|a| {
                let data = store.draft_attachment_data(a.id)?.ok_or(OpError::Gone)?;
                Ok(OutgoingAttachment {
                    name: a.name,
                    content_type: a.content_type,
                    data,
                    content_id: None,
                })
            })
            .chain(inline.into_iter().map(Ok))
            .collect::<Result<_, OpError>>()?,
        read_receipt_to: (sending && draft.content.receipts.read).then(|| from.clone()),
        delivery_receipt: sending && draft.content.receipts.delivery,
        importance: draft.content.importance,
        from,
        sender,
    };
    Ok((message, folders))
}

/// Takes a checkpoint if the draft has none and marks it unconfirmed, before
/// the request leaves. Returns the checkpoint and whether an earlier attempt
/// after it was already unconfirmed.
async fn prepare_attempt<B: MailSubmission, S: Store>(
    backend: &mut B,
    store: &S,
    draft: &Draft,
) -> Result<(WriteCheckpoint, bool), OpError> {
    let (checkpoint, unconfirmed) = match &draft.checkpoint {
        Some(c) => (c.clone(), draft.unconfirmed),
        None => (backend.checkpoint().await?, false),
    };
    store.set_draft_checkpoint(draft.id, Some(&checkpoint), true)?;
    Ok((checkpoint, unconfirmed))
}

/// Cancels a send the server holds and makes the message a draft again;
/// one released meanwhile was sent, and its draft goes.
async fn cancel_held<B: MailSubmission, S: Store>(
    backend: &mut B,
    store: &S,
    id: DraftId,
) -> Result<(), OpError> {
    let draft = store.draft(id)?.ok_or(OpError::Gone)?;
    let Some(submission) = draft.held.clone() else {
        return Err(OpError::Gone);
    };
    let (_, folders) = outgoing(store, &draft, false)?;
    match backend
        .cancel_held(&submission, &draft.message_id, &folders)
        .await
    {
        Ok(copy) => {
            store.reopen_held(id, &copy)?;
            Ok(())
        }
        // Released meanwhile: it was sent, so nothing is left to take back.
        Err(MailError::Rejected(kind)) if kind == "cannotUnsend" => {
            store.delete_draft(id)?;
            Ok(())
        }
        Err(e) => Err(e.into()),
    }
}

/// Before a switch to a moved mailbox (card ux-41, D51): cancels each send
/// the old server holds, with a connection to the old server, so it can be
/// queued again on the new one. Returns the drafts made editable again with
/// the time they were to be sent; the others stay held (the old server
/// could not be asked, or refused) and the switch reports them.
///
/// # Errors
///
/// Fails if the store does; a server failure only leaves a send held.
pub async fn cancel_held_sends<B: MailSubmission, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<Vec<(DraftId, Option<i64>)>, StoreError> {
    let mut reopened = Vec::new();
    for draft in store.drafts(account)? {
        if draft.held.is_none() {
            continue;
        }
        match cancel_held(backend, store, draft.id).await {
            Ok(()) => {
                if store.draft(draft.id)?.is_some() {
                    reopened.push((draft.id, draft.send_at));
                }
            }
            Err(OpError::Store(e)) => return Err(e),
            Err(_) => {}
        }
    }
    Ok(reopened)
}

async fn execute<
    B: MailBackend + MailSubmission + MailChanges + AutoReplies + SieveScripts,
    S: Store,
>(
    backend: &mut B,
    store: &S,
    op: &Operation,
    now: i64,
) -> Result<(), OpError> {
    match &op.kind {
        // Filtered out by `run_due`; run by `pim::ops::run_due`.
        OperationKind::SaveObject { .. }
        | OperationKind::SaveCollection(_)
        | OperationKind::DestroyObject { .. } => {
            Err(OpError::NotReady("Waiting for calendar and contacts sync."))
        }
        OperationKind::SaveDraft(id) => {
            let draft = store.draft(*id)?.ok_or(OpError::Gone)?;
            if draft.status != DraftStatus::Editing {
                return Err(OpError::Gone);
            }
            let (message, folders) = outgoing(store, &draft, false)?;
            let (checkpoint, unconfirmed) = prepare_attempt(backend, store, &draft).await?;
            let earlier = Earlier {
                known: draft.remote_id.as_ref(),
                unconfirmed_since: unconfirmed.then_some(&checkpoint),
            };
            let result = backend.save_draft(&message, &folders, earlier).await;
            // The user may have discarded the draft while this save was in
            // flight; whatever the save created must then go too.
            let orphan = |remote: Option<&RemoteEmailId>, since: Option<&WriteCheckpoint>| {
                store.queue_discard_copies(op.account, &draft.message_id, remote, since, now)
            };
            match result {
                Ok(outcome) => {
                    if let Some(remote_id) = &outcome.remote_id
                        && !store.record_draft_saved(*id, remote_id, &outcome.checkpoint)?
                    {
                        orphan(Some(remote_id), None)?;
                    }
                    Ok(())
                }
                Err(_) if store.draft(*id)?.is_none() => {
                    // The draft is gone: this operation ends here and the
                    // discard looks for what the attempt may have created.
                    orphan(None, Some(&checkpoint))?;
                    Err(OpError::Gone)
                }
                Err(e) => Err(e.into()),
            }
        }
        OperationKind::Send(id) => {
            let draft = store.draft(*id)?.ok_or(OpError::Gone)?;
            if draft.status != DraftStatus::Sending {
                return Err(OpError::Gone);
            }
            let (message, folders) = outgoing(store, &draft, true)?;
            if message.identity.is_none() {
                return Err(OpError::Invalid(
                    "The From address is no longer available; edit the message and choose another.",
                ));
            }
            let (checkpoint, unconfirmed) = prepare_attempt(backend, store, &draft).await?;
            let earlier = Earlier {
                known: draft.remote_id.as_ref(),
                unconfirmed_since: unconfirmed.then_some(&checkpoint),
            };
            if let Some(release) = server_hold(backend, &draft, now) {
                // The server keeps the message until `release`. It stays in
                // the store, frozen, so the Scheduled view can show and
                // cancel it.
                let held = backend
                    .send_held(&message, &folders, earlier, release)
                    .await?;
                store.record_send_held(*id, &held.submission)?;
                return Ok(());
            }
            backend.send(&message, &folders, earlier).await?;
            // A backend with no server folder for it hands over the copy,
            // which is then kept in the local Sent folder. The message is
            // delivered, so a failure here does not fail the send.
            if let Some(raw) = backend.take_sent_copy(&message.message_id) {
                let _ = store_sent_copy(
                    store,
                    op.account,
                    &SentCopy::of(&message),
                    &folders,
                    &raw,
                    now,
                );
            }
            // The original of a reply or forward is marked as answered or
            // forwarded (card p4-19); a message no longer stored is skipped.
            if let Some(source) = &draft.source {
                let change = EmailChange::Keyword {
                    keyword: source.keyword.clone(),
                    set: true,
                };
                store.queue_email_change(op.account, &source.email, &change, now)?;
            }
            store.delete_draft(*id)?;
            Ok(())
        }
        OperationKind::CancelScheduled(id) => cancel_held(backend, store, *id).await,
        OperationKind::SendReport(pending) => {
            // RFC 3503 section 3: no receipt unless `$mdnsent` could be
            // stored. Its change is queued first; if the server refused it,
            // the rollback took it off the stored message.
            if let Some(original) = store
                .emails_by_remote(op.account, std::slice::from_ref(&pending.email))?
                .first()
                && !original
                    .keywords
                    .contains(&Keyword::new(crate::receipts::MDN_SENT))
            {
                return Err(OpError::Invalid(
                    "The read receipt was not sent because the server did not keep the \
                     mark that it was answered.",
                ));
            }
            // After a switch to a moved mailbox (card ux-41) the identity the
            // report was made with is the old server's: the identity with the
            // same address takes its place.
            let mut report = pending.report.clone();
            let identities = store.identities(op.account)?;
            if !report
                .identity
                .as_ref()
                .is_some_and(|id| identities.iter().any(|i| &i.remote_id == id))
            {
                report.identity = identities
                    .iter()
                    .find(|i| i.email.eq_ignore_ascii_case(&report.from.email))
                    .map(|i| i.remote_id.clone());
            }
            let report = &report;
            if report.identity.is_none() {
                return Err(OpError::Invalid(
                    "The read receipt was not sent: the address it would come from is no longer available.",
                ));
            }
            let folders = folders(store, op.account)?;
            let (checkpoint, unconfirmed) = match &pending.checkpoint {
                Some(c) => (c.clone(), pending.unconfirmed),
                None => (backend.checkpoint().await?, false),
            };
            store.set_report_checkpoint(op.id, Some(&checkpoint), true)?;
            let earlier = Earlier {
                known: None,
                unconfirmed_since: unconfirmed.then_some(&checkpoint),
            };
            backend.send_report(report, &folders, earlier).await?;
            if let Some(raw) = backend.take_sent_copy(&report.message_id) {
                let subject = crate::message::render(&raw).subject.unwrap_or_default();
                let copy = SentCopy {
                    message_id: &report.message_id,
                    thread: &report.message_id,
                    subject: &subject,
                    from: &report.from,
                    to: &report.to,
                    has_attachment: false,
                };
                let _ = store_sent_copy(store, op.account, &copy, &folders, &raw, now);
            }
            Ok(())
        }
        OperationKind::DiscardDraft {
            message_id,
            remote_id,
            unconfirmed_since,
        } => {
            let earlier = Earlier {
                known: remote_id.as_ref(),
                unconfirmed_since: unconfirmed_since.as_ref(),
            };
            backend.discard_draft(message_id, earlier).await?;
            Ok(())
        }
        OperationKind::SetAutoReplies(settings) => {
            if !backend.auto_replies_supported() {
                return Err(OpError::Invalid(
                    "This account no longer offers automatic replies.",
                ));
            }
            Ok(backend.set_auto_replies(settings).await?)
        }
        OperationKind::SetSignature {
            identity,
            text,
            html,
        } => {
            let remote = store
                .identities(op.account)?
                .into_iter()
                .find(|i| i.id == *identity)
                .map(|i| i.remote_id);
            match remote {
                Some(remote) => Ok(backend.set_identity_signature(&remote, text, html).await?),
                // The identity is gone from the account; nothing to save.
                None => Ok(()),
            }
        }
        OperationKind::SaveTemplate(id) => {
            Ok(crate::templates::run_save(backend, store, op.account, *id).await?)
        }
        OperationKind::DeleteTemplate { remote } => {
            match backend.change_email(remote, &EmailChange::Destroy).await {
                Ok(()) | Err(MailError::NotFound) => Ok(()),
                Err(e) => Err(e.into()),
            }
        }
        OperationKind::SetRules {
            rules,
            replace_foreign,
        } => Ok(store_rules(backend, rules, *replace_foreign).await?),
        // Local mail is only in the store, which the change already updated
        // (card ux-41, D51): no backend is contacted for it.
        OperationKind::ChangeEmail { email, .. } if crate::model::on_computer(&email.0) => Ok(()),
        OperationKind::ChangeMailbox { change }
            if change
                .mailboxes()
                .iter()
                .all(|m| crate::model::on_computer(&m.0)) =>
        {
            Ok(())
        }
        OperationKind::ChangeEmail { email, change } => {
            match backend.change_email(email, change).await {
                // Gone from the server: nothing left to change; the next
                // sync removes it locally.
                Ok(()) | Err(MailError::NotFound) => Ok(()),
                Err(e) => Err(e.into()),
            }
        }
        OperationKind::ChangeMailbox { change } => match backend.change_folder(change).await {
            // Gone from the server: nothing left to change; the next sync
            // removes it locally.
            Ok(()) | Err(MailError::NotFound) => Ok(()),
            Err(e) => Err(e.into()),
        },
        OperationKind::CreateMailbox { temp, name, parent } => {
            // An earlier attempt may have created the folder and lost the
            // answer; creating it again would be refused as a duplicate and
            // undo the user's folder and the mail moved into it. So a retry
            // first looks for a folder with the same parent and name, as an
            // import does (card p1-exit-01).
            if op.attempts > 0 {
                let found = backend.list_mailboxes().await?.into_iter().find(|m| {
                    m.parent.as_ref() == parent.as_ref() && m.name.eq_ignore_ascii_case(name)
                });
                if let Some(found) = found {
                    store.complete_mailbox_creation(op.account, temp, &found)?;
                    return Ok(());
                }
            }
            let created = backend.create_folder(name, parent.as_ref()).await?;
            store.complete_mailbox_creation(op.account, temp, &created)?;
            Ok(())
        }
    }
}

/// The release time, in seconds, the server should hold `draft` until, when
/// it has one that is far enough away and within what the server accepts.
fn server_hold<B: MailSubmission>(backend: &B, draft: &Draft, now_millis: i64) -> Option<i64> {
    let at = draft.send_at?;
    let ahead = at - now_millis.div_euclid(1000);
    let max = i64::try_from(backend.delayed_send_limit()?).unwrap_or(i64::MAX);
    (ahead > MIN_SERVER_HOLD_SECONDS && ahead <= max).then_some(at)
}

/// When the send of `draft` must wait in the local queue: the release time
/// in milliseconds, if it is still ahead and the server will not hold the
/// message.
fn local_wait<B: MailSubmission, S: Store>(
    backend: &B,
    store: &S,
    draft: DraftId,
    now_millis: i64,
) -> Result<Option<i64>, StoreError> {
    let Some(d) = store.draft(draft)? else {
        return Ok(None);
    };
    let Some(at) = d.send_at else {
        return Ok(None);
    };
    if at <= now_millis.div_euclid(1000) || server_hold(backend, &d, now_millis).is_some() {
        return Ok(None);
    }
    Ok(Some(at.saturating_mul(1000)))
}

/// Stores the copy of a sent message in the Sent folder, for a backend that
/// cannot file it on a server. Its server id is `l:` and the `Message-ID`,
/// so storing it twice replaces the copy.
/// What the local Sent copy of a message is listed with.
struct SentCopy<'a> {
    message_id: &'a str,
    thread: &'a str,
    subject: &'a str,
    from: &'a EmailAddress,
    to: &'a [EmailAddress],
    has_attachment: bool,
}

impl<'a> SentCopy<'a> {
    fn of(message: &'a OutgoingMessage) -> Self {
        Self {
            message_id: &message.message_id,
            thread: message
                .references
                .first()
                .or(message.in_reply_to.first())
                .unwrap_or(&message.message_id),
            subject: &message.subject,
            from: &message.from,
            to: &message.to,
            has_attachment: !message.attachments.is_empty(),
        }
    }
}

fn store_sent_copy<S: Store>(
    store: &S,
    account: AccountId,
    message: &SentCopy<'_>,
    folders: &Folders,
    raw: &[u8],
    now_millis: i64,
) -> Result<(), StoreError> {
    let Some(sent) = folders.sent.clone() else {
        return Ok(());
    };
    let id = RemoteEmailId(format!("l:{}", message.message_id));
    let summary = EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: id.clone(),
        mailboxes: vec![sent],
        message_id: Some(message.message_id.to_owned()),
        thread_id: Some(message.thread.to_owned()),
        references: Vec::new(),
        subject: Some(message.subject.to_owned()),
        from: vec![message.from.clone()],
        to: message.to.to_vec(),
        received_at: Some(now_millis.div_euclid(1000)),
        keywords: [Keyword::new(Keyword::SEEN)].into(),
        size: raw.len() as u64,
        preview: None,
        has_attachment: message.has_attachment,
    };
    store.upsert_emails(account, std::slice::from_ref(&summary))?;
    if let Some(email) = store.email_by_remote(account, &id)? {
        crate::sync::store_body(store, email, raw, now_millis.div_euclid(1000))?;
    }
    Ok(())
}

/// True for an email change that moves mail into or out of a folder that
/// only exists locally so far.
fn names_placeholder(kind: &OperationKind) -> bool {
    match kind {
        OperationKind::ChangeEmail { change, .. } => change.names_placeholder(),
        OperationKind::ChangeMailbox { change } => change.names_placeholder(),
        _ => false,
    }
}

/// For an email change, when the next attempt of an older change of the
/// same email that is still waiting is due; `None` when nothing waits
/// before it.
fn earlier_change<S: Store>(store: &S, op: &Operation) -> Result<Option<i64>, StoreError> {
    let older = |o: &Operation| o.id < op.id && o.state != OperationState::Failed;
    Ok(match &op.kind {
        OperationKind::ChangeEmail { email, .. } => store
            .operations(op.account)?
            .into_iter()
            .filter(older)
            .filter(
                |o| matches!(&o.kind, OperationKind::ChangeEmail { email: e, .. } if e == email),
            )
            .map(|o| o.next_attempt_at)
            .max(),
        // A read receipt follows the `$mdnsent` change of its message.
        OperationKind::SendReport(pending) => store
            .operations(op.account)?
            .into_iter()
            .filter(older)
            .filter(|o| {
                matches!(&o.kind, OperationKind::ChangeEmail { email: e, .. } if *e == pending.email)
            })
            .map(|o| o.next_attempt_at)
            .max(),
        // A folder change follows an older change that names one of its
        // folders (card p4-19).
        OperationKind::ChangeMailbox { change } => {
            let named = change.mailboxes();
            store
                .operations(op.account)?
                .into_iter()
                .filter(older)
                .filter(|o| match &o.kind {
                    OperationKind::ChangeMailbox { change: c } => {
                        c.mailboxes().iter().any(|m| named.contains(m))
                    }
                    _ => false,
                })
                .map(|o| o.next_attempt_at)
                .max()
        }
        _ => None,
    })
}

/// Undoes the local effect of a refused folder change: the server's folder
/// list replaces the stored one, the newest page of each folder the change
/// named is listed again, and the pending changes are applied on top. Best
/// effort: what cannot be fetched now is corrected by the next sync.
async fn roll_back_mailbox<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    change: &MailboxChange,
) -> Result<(), StoreError> {
    if let Ok(list) = backend.list_mailboxes().await {
        store.replace_mailboxes(account, &list)?;
        let page = PageRequest {
            limit: crate::sync::INITIAL_PAGE,
            after: None,
        };
        for remote in change.mailboxes() {
            let Some(local) = store
                .mailboxes(account)?
                .into_iter()
                .find(|m| &m.remote_id == remote)
            else {
                continue;
            };
            if let Ok(listing) = backend.list_emails(remote, &page).await {
                store.upsert_emails(account, &listing.emails)?;
                let oldest = listing.emails.iter().filter_map(|e| e.received_at).min();
                store.set_mailbox_listing(local.id, oldest, listing.next.is_none())?;
            }
        }
    }
    crate::sync::reapply_pending(store, account)
}

/// Undoes the local effect of a refused change. The server wins: the
/// email's summary is fetched again and replaces the stored one; only if
/// that fails is the change undone locally. Pending changes are applied
/// again on top either way.
async fn roll_back<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    email: &RemoteEmailId,
    change: &EmailChange,
) -> Result<(), StoreError> {
    let ids = std::slice::from_ref(email);
    match backend.get_emails(ids).await {
        Ok(found) if found.is_empty() => {
            store.remove_emails(account, ids)?;
        }
        Ok(found) => store.upsert_emails(account, &found)?,
        Err(_) => {
            for undo in change.undo() {
                store.apply_email_change(account, email, &undo)?;
            }
        }
    }
    crate::sync::reapply_pending(store, account)
}

/// User-facing text for a refused email change. Never quotes the server.
#[must_use]
pub fn describe_change(e: &MailError) -> String {
    match e {
        MailError::Rejected(kind) => match kind.as_str() {
            "forbidden" => "The server does not allow this change.".into(),
            "invalidProperties" => {
                "The server did not accept these automatic reply settings.".into()
            }
            "foreignScript" => "Another Sieve script is active on the server. Open Rules to \
                 review it and choose whether to replace it."
                .into(),
            "unsupportedExtension" => {
                "The server does not support a Sieve feature these rules need.".into()
            }
            "invalidScript" | "invalidSieve" => "The server did not accept the rules.".into(),
            "tooLarge" => "The rules are too large for the server.".into(),
            "sieveSignIn" => "The server's rules service did not accept the account's \
                 password. Ask the server's administrator whether rules are enabled for this \
                 account."
                .into(),
            "overQuota" => "The destination folder is full.".into(),
            "tooManyKeywords" | "tooManyMailboxes" => {
                "The server does not allow more flags or folders on this message.".into()
            }
            _ => "The server refused the change.".into(),
        },
        MailError::Network(_) => format!("{NETWORK_FAILED}."),
        MailError::Protocol(_) | MailError::InvalidReference(_) => {
            "The server gave an answer nomailer could not use.".into()
        }
        other => describe(other),
    }
}

// ---- automatic replies (card p2-08) ---------------------------------------------

/// What the dialog shows: the settings in effect locally, and whether a
/// save is waiting or was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoRepliesView {
    pub supported: bool,
    pub settings: AutoReplySettings,
    /// A save is queued or being sent.
    pub pending: bool,
    /// Why the last save was refused, if it was and the user has not
    /// dismissed it.
    pub error: Option<String>,
}

fn auto_replies_operation<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Option<Operation>, StoreError> {
    Ok(store
        .operations(account)?
        .into_iter()
        .rev()
        .find(|o| matches!(o.kind, OperationKind::SetAutoReplies(_))))
}

/// The account's automatic reply settings from the store. Accounts the
/// store has not looked at yet are reported as unsupported, so the UI shows
/// nothing until a sync has asked the server.
///
/// # Errors
///
/// Fails if the store fails.
pub fn auto_replies<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<AutoRepliesView, QueueError> {
    let state = store.auto_replies(account)?;
    let op = auto_replies_operation(store, account)?;
    Ok(AutoRepliesView {
        supported: state.as_ref().is_some_and(|s| s.supported),
        settings: state.map(|s| s.settings).unwrap_or_default(),
        pending: op
            .as_ref()
            .is_some_and(|o| o.state != OperationState::Failed),
        error: op.filter(|o| o.state == OperationState::Failed).map(|o| {
            o.last_error
                .unwrap_or_else(|| "The server refused the change.".into())
        }),
    })
}

fn clean(text: Option<String>, single_line: bool) -> Option<String> {
    let text = text?;
    let text = if single_line {
        text.replace(['\r', '\n'], " ")
    } else {
        text.replace("\r\n", "\n")
    };
    let text = text.trim().to_owned();
    (!text.is_empty()).then_some(text)
}

/// Stores new automatic reply settings and queues them for the server. The
/// UI can close the dialog at once. The HTML part is dropped: the UI edits
/// plain text only.
///
/// # Errors
///
/// Fails if the account does not offer automatic replies, the settings are
/// not usable (switched on without a message, or ending before they start),
/// the account is gone, or the store fails.
pub fn save_auto_replies<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    settings: AutoReplySettings,
) -> Result<(), QueueError> {
    if !store.auto_replies(account)?.is_some_and(|s| s.supported) {
        return Err(QueueError::Invalid(
            "this account does not offer automatic replies".into(),
        ));
    }
    let settings = AutoReplySettings {
        subject: clean(settings.subject, true),
        text: clean(settings.text, false),
        html: None,
        ..settings
    };
    if let (Some(from), Some(until)) = (settings.from, settings.until)
        && until <= from
    {
        return Err(QueueError::Invalid(
            "the end of the period must be after its start".into(),
        ));
    }
    if settings.enabled && settings.text.is_none() {
        return Err(QueueError::Invalid(
            "write the message to send before switching automatic replies on".into(),
        ));
    }
    if store.queue_auto_replies(account, &settings, clock.now_unix_millis())? {
        Ok(())
    } else {
        Err(QueueError::NotFound)
    }
}

/// Removes a refused save from the dialog.
///
/// # Errors
///
/// Fails if the store fails.
pub fn dismiss_auto_replies_failure<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<(), QueueError> {
    if let Some(op) = auto_replies_operation(store, account)?
        && op.state == OperationState::Failed
    {
        store.finish_operation(op.id)?;
    }
    Ok(())
}

/// Reads whether the account offers automatic replies and, if it does, the
/// server's settings. The server's settings replace the stored ones unless
/// a save is waiting, so a sync never undoes a change not yet sent.
///
/// # Errors
///
/// Fails if the backend or the store fails.
pub async fn sync_auto_replies<B: AutoReplies, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<(), QueueError> {
    let supported = backend.auto_replies_supported();
    store.set_auto_replies_support(account, supported)?;
    if !supported {
        return Ok(());
    }
    let waiting =
        auto_replies_operation(store, account)?.is_some_and(|o| o.state != OperationState::Failed);
    if waiting {
        return Ok(());
    }
    let settings = backend
        .get_auto_replies()
        .await
        .map_err(|e| QueueError::Invalid(describe(&e)))?;
    store.replace_auto_replies(account, &settings)?;
    Ok(())
}

/// After a refused save the server's settings replace the stored ones, so
/// the dialog shows what is really in effect. If they cannot be read, the
/// stored settings stay and the refusal is still shown.
async fn roll_back_auto_replies<B: AutoReplies, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<(), StoreError> {
    if let Ok(settings) = backend.get_auto_replies().await {
        store.replace_auto_replies(account, &settings)?;
    }
    Ok(())
}

// ---- rules as Sieve (card p2-03) -------------------------------------------------

/// The name of the script nomailer owns. Any other script is foreign.
pub const RULES_SCRIPT: &str = "nomailer-rules";

/// What the Rules dialog shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesView {
    pub supported: bool,
    /// The rules in effect locally. Empty when a foreign script is active.
    pub rules: RuleSet,
    /// Another program's active script: its name and text, read-only.
    pub foreign: Option<(String, String)>,
    /// A save is queued or being sent.
    pub pending: bool,
    /// Why the last save was refused, if it was and the user has not
    /// dismissed it.
    pub error: Option<String>,
}

fn rules_operation<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Option<Operation>, StoreError> {
    Ok(store
        .operations(account)?
        .into_iter()
        .rev()
        .find(|o| matches!(o.kind, OperationKind::SetRules { .. })))
}

/// The account's rules from the store. Accounts the store has not looked at
/// yet are reported as unsupported, so the UI shows nothing until a sync has
/// asked the server.
///
/// # Errors
///
/// Fails if the store fails.
pub fn rules<S: Store>(store: &S, account: AccountId) -> Result<RulesView, QueueError> {
    let state = store.rules(account)?;
    let op = rules_operation(store, account)?;
    let supported = state.as_ref().is_some_and(|s| s.supported);
    let (rules, foreign) = match state.map(|s| s.script) {
        Some(RulesScript::Own(rules)) => (rules, None),
        Some(RulesScript::Foreign { name, text }) => (RuleSet::default(), Some((name, text))),
        Some(RulesScript::None) | None => (RuleSet::default(), None),
    };
    Ok(RulesView {
        supported,
        rules,
        foreign,
        pending: op
            .as_ref()
            .is_some_and(|o| o.state != OperationState::Failed),
        error: op.filter(|o| o.state == OperationState::Failed).map(|o| {
            o.last_error
                .unwrap_or_else(|| "The server refused the change.".into())
        }),
    })
}

/// Stores new rules and queues them for the server. The UI can close the
/// dialog at once.
///
/// `replace_foreign` is the user's agreement to replace another program's
/// active script; without it, saving is refused while one is active.
///
/// # Errors
///
/// Fails if the account does not offer rules, a rule is not usable or needs
/// an extension the server lacks, a foreign script is active and replacing
/// it was not agreed, the account is gone, or the store fails.
pub fn save_rules<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    rules: RuleSet,
    replace_foreign: bool,
) -> Result<(), QueueError> {
    let Some(state) = store.rules(account)?.filter(|s| s.supported) else {
        return Err(QueueError::Invalid(
            "this account does not offer rules".into(),
        ));
    };
    rules::generate(&rules, &state.extensions).map_err(|e| QueueError::Invalid(e.to_string()))?;
    if matches!(state.script, RulesScript::Foreign { .. }) && !replace_foreign {
        return Err(QueueError::Invalid(
            "another Sieve script is active; agree to replace it first".into(),
        ));
    }
    if store.queue_rules(account, &rules, replace_foreign, clock.now_unix_millis())? {
        Ok(())
    } else {
        Err(QueueError::NotFound)
    }
}

/// Removes a refused save from the dialog.
///
/// # Errors
///
/// Fails if the store fails.
pub fn dismiss_rules_failure<S: Store>(store: &S, account: AccountId) -> Result<(), QueueError> {
    if let Some(op) = rules_operation(store, account)?
        && op.state == OperationState::Failed
    {
        store.finish_operation(op.id)?;
    }
    Ok(())
}

/// The script in effect on the server.
struct InEffect {
    script: RulesScript,
    /// The id of our script, if the server has one.
    ours: Option<String>,
    /// Our script is intact but nothing is active: another program (or the
    /// server, when automatic replies were switched on and off) deactivated
    /// it.
    deactivated: bool,
}

/// What separates nested folder names in the account's rules, as stored at
/// the last sync (card p5-08).
///
/// # Errors
///
/// Fails if the store fails.
pub fn rule_folder_separator<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<String, StoreError> {
    Ok(store.rules(account)?.map_or_else(
        || rules::DEFAULT_FOLDER_SEPARATOR.to_owned(),
        |s| s.folder_separator,
    ))
}

/// The account's folders as its rules name them.
///
/// # Errors
///
/// Fails if the store fails.
pub fn rule_folders<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Vec<rules::FolderPath>, StoreError> {
    let separator = rule_folder_separator(store, account)?;
    Ok(rules::folder_paths(&store.mailboxes(account)?, &separator))
}

/// The separator the backend reports, else the stored one.
fn backend_folder_separator<B: SieveScripts, S: Store>(
    backend: &B,
    store: &S,
    account: AccountId,
) -> Result<String, StoreError> {
    match backend.sieve_folder_separator() {
        Some(separator) if !separator.is_empty() => Ok(separator),
        _ => rule_folder_separator(store, account),
    }
}

/// The script in effect: the active one, else ours.
async fn script_in_effect<B: SieveScripts>(backend: &mut B) -> Result<InEffect, MailError> {
    let scripts = backend.sieve_scripts().await?;
    let ours = scripts.iter().find(|s| s.name == RULES_SCRIPT);
    let shown = scripts.iter().find(|s| s.active).or(ours);
    let Some(shown) = shown else {
        return Ok(InEffect {
            script: RulesScript::None,
            ours: None,
            deactivated: false,
        });
    };
    let text = backend.sieve_content(&shown.id).await?;
    let script = match (shown.name == RULES_SCRIPT, rules::parse(&text)) {
        (true, Parsed::Own(rules)) => RulesScript::Own(rules),
        _ => RulesScript::Foreign {
            name: shown.name.clone(),
            text,
        },
    };
    Ok(InEffect {
        deactivated: !shown.active && matches!(script, RulesScript::Own(_)),
        script,
        ours: ours.map(|s| s.id.clone()),
    })
}

async fn read_rules<B: SieveScripts, S: Store, C: Clock>(
    backend: &mut B,
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<(), QueueError> {
    let found = script_in_effect(backend)
        .await
        .map_err(|e| QueueError::Invalid(describe(&e)))?;
    let separator = backend_folder_separator(backend, store, account)?;
    store.replace_rules(
        account,
        true,
        &backend.sieve_extensions(),
        &separator,
        &found.script,
    )?;
    if let (true, RulesScript::Own(rules)) = (found.deactivated, &found.script) {
        // Activating our own intact script replaces nothing, so it needs no
        // question; it goes through the queue like any save.
        store.queue_rules(account, rules, false, clock.now_unix_millis())?;
    }
    Ok(())
}

/// Reads whether the account stores Sieve scripts and, if it does, the
/// script in effect. The server's script replaces the stored rules unless a
/// save is waiting, so a sync never undoes a change not yet sent. If our
/// script is intact but not active and no other script is, it is activated
/// again through the queue.
///
/// # Errors
///
/// Fails if the backend or the store fails.
pub async fn sync_rules<B: SieveScripts, S: Store, C: Clock>(
    backend: &mut B,
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<(), QueueError> {
    if !backend.sieve_supported() {
        let separator = backend_folder_separator(backend, store, account)?;
        store.replace_rules(account, false, &[], &separator, &RulesScript::None)?;
        return Ok(());
    }
    let waiting =
        rules_operation(store, account)?.is_some_and(|o| o.state != OperationState::Failed);
    if waiting {
        let script = store.rules(account)?.map(|s| s.script).unwrap_or_default();
        let separator = backend_folder_separator(backend, store, account)?;
        store.replace_rules(
            account,
            true,
            &backend.sieve_extensions(),
            &separator,
            &script,
        )?;
        return Ok(());
    }
    read_rules(backend, store, clock, account).await
}

/// Writes the script. Another program's script is never replaced unless the
/// user agreed; the check reads the server again, since it may have changed
/// since the dialog was filled.
async fn store_rules<B: SieveScripts>(
    backend: &mut B,
    rules: &RuleSet,
    replace_foreign: bool,
) -> Result<(), MailError> {
    if !backend.sieve_supported() {
        return Err(MailError::Rejected("unsupportedExtension".into()));
    }
    let found = script_in_effect(backend).await?;
    if matches!(found.script, RulesScript::Foreign { .. }) && !replace_foreign {
        return Err(MailError::Rejected("foreignScript".into()));
    }
    let text = rules::generate(rules, &backend.sieve_extensions()).map_err(|e| match e {
        rules::RuleError::Unsupported(_) => MailError::Rejected("unsupportedExtension".into()),
        rules::RuleError::Invalid(_) => MailError::Rejected("invalidScript".into()),
    })?;
    backend
        .store_sieve_script(found.ours.as_deref(), RULES_SCRIPT, &text)
        .await
}

/// Fetches the account's identities and stores them.
///
/// # Errors
///
/// Fails if the backend or the store fails.
pub async fn sync_identities<B: MailSubmission, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<(), QueueError> {
    let identities = backend
        .identities()
        .await
        .map_err(|e| QueueError::Invalid(describe(&e)))?;
    store.replace_identities(account, &clean_signatures(identities))?;
    Ok(())
}

// ---- signatures (card p2-02) -----------------------------------------------------

/// Sanitizes the signatures of identities read from a server, which are
/// not trusted (invariant 7), and makes the HTML signature the one the UI
/// edits: a server that holds only a text signature gets it as HTML.
fn clean_signatures(identities: Vec<RemoteIdentity>) -> Vec<RemoteIdentity> {
    identities
        .into_iter()
        .map(|mut i| {
            let (text, html) = normalize_signature(&i.text_signature, &i.html_signature);
            i.text_signature = text;
            i.html_signature = html;
            i
        })
        .collect()
}

/// The signature pair to keep for what a server holds or a user typed.
/// The HTML is sanitized; the text is derived from it, and an HTML signature
/// that is empty falls back to the text one, escaped.
fn normalize_signature(text: &str, html: &str) -> (String, String) {
    let mut html = crate::compose::sanitize_signature_html(html);
    if html_to_text(&html).is_empty() {
        html = if text.trim().is_empty() {
            String::new()
        } else {
            text_paragraphs(text)
        };
    }
    let text = html_to_text(&html);
    (text, html)
}

/// Plain text as HTML paragraphs, one per block separated by blank lines,
/// with single line breaks kept.
fn text_paragraphs(text: &str) -> String {
    text.replace("\r\n", "\n")
        .trim()
        .split("\n\n")
        .filter(|block| !block.trim().is_empty())
        .map(|block| {
            let lines: Vec<String> = block.lines().map(escape_html).collect();
            format!("<p>{}</p>", lines.join("<br>"))
        })
        .collect()
}

/// What the signatures dialog shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignaturesView {
    pub identities: Vec<Identity>,
    /// An identity whose save is queued or being sent.
    pub pending: Vec<IdentityId>,
    /// Why the last save was refused, if it was and the user has not
    /// dismissed it.
    pub error: Option<String>,
}

fn signature_operations<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Vec<Operation>, StoreError> {
    Ok(store
        .operations(account)?
        .into_iter()
        .filter(|o| matches!(o.kind, OperationKind::SetSignature { .. }))
        .collect())
}

/// The account's identities with their signatures, from the store.
///
/// # Errors
///
/// Fails if the store fails.
pub fn signatures<S: Store>(store: &S, account: AccountId) -> Result<SignaturesView, QueueError> {
    let ops = signature_operations(store, account)?;
    let pending = ops
        .iter()
        .filter(|o| o.state != OperationState::Failed)
        .filter_map(|o| match &o.kind {
            OperationKind::SetSignature { identity, .. } => Some(*identity),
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
    Ok(SignaturesView {
        identities: store.identities(account)?,
        pending,
        error,
    })
}

/// Most bytes, decoded, that the pictures of one signature may take
/// together (card p2-sig-01).
pub const MAX_SIGNATURE_IMAGES_BYTES: usize = 512 * 1024;

/// Refuses a signature whose pictures are over the limits, with a sentence
/// for the user. Checked on the editor's HTML, before the sanitizer would
/// drop an oversized picture without a word.
fn check_signature_images(html: &str) -> Result<(), QueueError> {
    let too_big = || {
        QueueError::Invalid(format!(
            "a picture in a signature can be at most {} KB, and all its pictures together {} KB; use a smaller picture",
            MAX_INLINE_IMAGE_BYTES / 1024,
            MAX_SIGNATURE_IMAGES_BYTES / 1024
        ))
    };
    let mut total = 0usize;
    let mut rest = html;
    while let Some(at) = rest.find("data:") {
        let tail = &rest[at..];
        let end = tail
            .find(|c: char| c == '"' || c == '\'' || c == ')' || c.is_whitespace())
            .unwrap_or(tail.len());
        let url = &tail[..end];
        // The decoded size of clean base64, without decoding it.
        let decoded = url.split_once(',').map_or(0, |(_, p)| {
            p.bytes()
                .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
                .count()
                * 3
                / 4
        });
        if decoded > MAX_INLINE_IMAGE_BYTES {
            return Err(too_big());
        }
        total += decoded;
        rest = &tail[end.max(5)..];
    }
    if total > MAX_SIGNATURE_IMAGES_BYTES {
        return Err(too_big());
    }
    Ok(())
}

/// Stores an identity's signatures. The signature for new messages is
/// queued for the server when it changed (the UI can close the dialog at
/// once); the choice for replies and forwards is local and stored as it is.
/// The HTML is sanitized here and the plain text derived from it.
///
/// # Errors
///
/// Fails if a signature's pictures are over the limits, the identity does
/// not belong to the account, or the store fails.
pub fn save_signature<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    identity: IdentityId,
    html: &str,
    reply: Option<&ReplySignature>,
) -> Result<(), QueueError> {
    let Some(current) = store
        .identities(account)?
        .into_iter()
        .find(|i| i.id == identity)
    else {
        return Err(QueueError::NotFound);
    };
    check_signature_images(html)?;
    if let Some(ReplySignature::Own { html, .. }) = reply {
        check_signature_images(html)?;
    }
    if let Some(reply) = reply {
        let reply = match reply {
            ReplySignature::Own { html, .. } => {
                let (text, html) = normalize_signature("", html);
                ReplySignature::Own { text, html }
            }
            other => other.clone(),
        };
        if !store.set_reply_signature(identity, &reply)? {
            return Err(QueueError::NotFound);
        }
    }
    let (text, html) = normalize_signature("", html);
    if html == current.html_signature && text == current.text_signature {
        return Ok(());
    }
    // Servers hold no pictures (the reference server refuses a signature of
    // 2 KB or more), so the server gets the signature without them and this
    // device keeps the full one.
    let (server_text, server_html) = normalize_signature("", &without_pictures(&html));
    let local = (server_html != html).then(|| LocalSignature {
        text,
        html,
        server_html: server_html.clone(),
    });
    if !store.set_local_signature(identity, local.as_ref())? {
        return Err(QueueError::NotFound);
    }
    if store.queue_signature(
        identity,
        &server_text,
        &server_html,
        clock.now_unix_millis(),
    )? {
        Ok(())
    } else {
        Err(QueueError::NotFound)
    }
}

/// Removes refused signature saves from the dialog.
///
/// # Errors
///
/// Fails if the store fails.
pub fn dismiss_signature_failure<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<(), QueueError> {
    for op in signature_operations(store, account)? {
        if op.state == OperationState::Failed {
            store.finish_operation(op.id)?;
        }
    }
    Ok(())
}

/// After a refused save the server's signatures replace the stored ones.
/// If they cannot be read, the stored ones stay and the refusal is still
/// shown.
async fn roll_back_signature<B: MailSubmission, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<(), StoreError> {
    if let Ok(identities) = backend.identities().await {
        store.replace_identities(account, &clean_signatures(identities))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn every_mail_error() -> Vec<MailError> {
        let mut all = vec![
            MailError::Authentication,
            MailError::Network("timed out".into()),
            MailError::Protocol("bad answer".into()),
            MailError::InvalidReference("stale".into()),
            MailError::Unsupported("search"),
            MailError::NotFound,
            MailError::Unconfirmed,
        ];
        for kind in [
            "forbiddenFrom",
            "forbiddenToSend",
            "tooManyRecipients",
            "invalidRecipients",
            "tooLarge",
            "overQuota",
            "forbidden",
            "invalidProperties",
            "foreignScript",
            "unsupportedExtension",
            "invalidScript",
            "tooManyKeywords",
            "somethingNew",
        ] {
            all.push(MailError::Rejected(kind.into()));
        }
        all
    }

    #[test]
    fn the_kind_of_a_stored_text_is_the_kind_of_its_error() {
        for e in every_mail_error() {
            assert_eq!(error_kind(&describe(&e)), e.kind(), "{e:?}");
            assert_eq!(error_kind(&describe_change(&e)), e.kind(), "{e:?}");
        }
    }

    #[test]
    fn fixed_queue_texts_have_their_kinds() {
        for (text, kind) in [
            ("The folder could not be created.", ErrorKind::Server),
            (
                "The server did not accept this signature.",
                ErrorKind::Server,
            ),
            ("The local mail store failed.", ErrorKind::Other),
            (
                "Waiting for the account's Drafts folder; sync the account.",
                ErrorKind::Other,
            ),
            (
                "The server refused the username or password. Check them and try again.",
                ErrorKind::Auth,
            ),
            (
                "Could not reach the server (timed out). Check the address and your connection.",
                ErrorKind::Network,
            ),
            (
                "Could not read the password from the Keychain (x).",
                ErrorKind::Other,
            ),
        ] {
            assert_eq!(error_kind(text), kind, "{text}");
        }
    }

    #[test]
    fn backoff_grows_then_stays() {
        assert_eq!(backoff_millis(1), 5_000);
        assert_eq!(backoff_millis(4), 60_000);
        assert_eq!(backoff_millis(5), 120_000);
        assert_eq!(backoff_millis(50), 120_000);
        assert_eq!(backoff_millis(0), 5_000);
    }

    #[test]
    fn descriptions_do_not_quote_the_server() {
        let text = describe(&MailError::Rejected(
            "invalidProperties <x@example.org>".into(),
        ));
        assert_eq!(text, "The server refused the message.");
        assert!(describe(&MailError::Unconfirmed).contains("Sent Items"));
    }
}
