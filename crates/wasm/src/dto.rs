//! What the exported functions return, as JSON, in the same shapes as the
//! desktop commands (`apps/desktop/src/commands.rs`), so that the UI's
//! bridge types describe both shells.

use std::collections::HashMap;

use nomailer_core::attachment::AttachmentInfo;
use nomailer_core::backend::mail::{EmailAddress, MailboxRole};
use nomailer_core::compose::{format_addresses, parse_addresses};
use nomailer_core::message::{RenderedMessage, quote_document};
use nomailer_core::model::{
    Account, Conversation, Draft, DraftAttachment, DraftContent, DraftStatus, EmailListItem,
    Identity, IdentityId, Mailbox, MailboxId, ReplySignature,
};
use nomailer_core::queue::{FailedChange, OutboxEntry, SignaturesView};
use nomailer_core::sync::SyncReport;
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    id: i64,
    name: String,
    username: String,
    /// `"server"` for an account that signed in through the browser's OAuth
    /// flow, which signs in again instead of taking a new password.
    #[serde(skip_serializing_if = "Option::is_none")]
    sign_in: Option<&'static str>,
    /// For a linked account (cards p4-16, p4-17): the account it is
    /// reached through.
    parent_id: Option<i64>,
    /// For a linked account: the owner's address, when known.
    owner_email: Option<String>,
    /// For a linked account: the owner allows sending on their behalf.
    send_on_behalf: bool,
    /// The account's colour, 1 to 8 (card ux-38, D50), a local preference.
    colour: Option<u8>,
}

impl From<Account> for AccountDto {
    fn from(a: Account) -> Self {
        Self {
            id: a.id.0,
            name: a.name,
            username: a.username,
            sign_in: None,
            parent_id: a.parent.map(|p| p.0),
            owner_email: a.owner_email,
            send_on_behalf: false,
            colour: a.colour,
        }
    }
}

impl AccountDto {
    /// Says whether the owner of this linked account allows sending on
    /// their behalf.
    #[must_use]
    pub fn sends_on_behalf(mut self, yes: bool) -> Self {
        self.send_on_behalf = yes;
        self
    }

    /// Marks the account as one that signs in through the server.
    #[must_use]
    pub fn signs_in_with_server(mut self, yes: bool) -> Self {
        self.sign_in = yes.then_some("server");
        self
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredServerDto {
    pub session_url: String,
    pub host: String,
    pub via: String,
}

#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct MailboxDto {
    id: i64,
    name: String,
    role: Option<&'static str>,
    parent_id: Option<i64>,
    total: Option<u32>,
    unread: Option<u32>,
    list_complete: bool,
    /// The user may only read the folder's mail (cards p4-16, p4-17).
    read_only: bool,
    /// The user may share the folder.
    can_share: bool,
    /// The folder's rights; `None` when the backend reports none.
    rights: Option<Vec<String>>,
    /// How far the folder's message list is downloaded (D49): in the web
    /// client one page at a time, as the open folder is scrolled.
    backfill: Option<BackfillDto>,
}

/// How far a folder's message list is downloaded (D49).
#[derive(Serialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct BackfillDto {
    /// Messages of the folder in the store.
    stored: u32,
    /// Every message of the folder is in the store.
    done: bool,
}

impl MailboxDto {
    /// Whether this is the folder with local id `id`.
    #[must_use]
    pub fn is(&self, id: i64) -> bool {
        self.id == id
    }

    /// The local id.
    #[cfg(test)]
    #[must_use]
    pub fn id(&self) -> i64 {
        self.id
    }
}

fn role_name(role: MailboxRole) -> &'static str {
    match role {
        MailboxRole::Inbox => "inbox",
        MailboxRole::Sent => "sent",
        MailboxRole::Drafts => "drafts",
        MailboxRole::Trash => "trash",
        MailboxRole::Junk => "junk",
        MailboxRole::Archive => "archive",
        MailboxRole::Snoozed => "snoozed",
    }
}

/// The UI sees local ids only; parents are given by local id too.
#[must_use]
pub fn mailboxes(list: Vec<Mailbox>, counts: &HashMap<MailboxId, u32>) -> Vec<MailboxDto> {
    let local: HashMap<_, _> = list.iter().map(|m| (m.remote_id.clone(), m.id.0)).collect();
    list.into_iter()
        .map(|m| MailboxDto {
            id: m.id.0,
            parent_id: m.parent.as_ref().and_then(|p| local.get(p).copied()),
            name: m.name,
            role: m.role.map(role_name),
            total: m.total,
            unread: m.unread,
            list_complete: m.list_complete,
            read_only: nomailer_core::share::mailbox_read_only(m.access.as_ref()),
            can_share: m
                .access
                .as_ref()
                .is_some_and(|a| a.rights.contains(nomailer_core::share::mailbox::SHARE))
                && !m.remote_id.0.starts_with("local:"),
            rights: m.access.map(|a| a.rights.into_iter().collect()),
            backfill: Some(BackfillDto {
                stored: counts.get(&m.id).copied().unwrap_or(0),
                done: m.backfill_done,
            }),
        })
        .collect()
}

#[derive(Serialize)]
pub struct AddressDto {
    name: Option<String>,
    email: String,
}

impl From<EmailAddress> for AddressDto {
    fn from(a: EmailAddress) -> Self {
        Self {
            name: a.name,
            email: a.email,
        }
    }
}

fn addresses(list: Vec<EmailAddress>) -> Vec<AddressDto> {
    list.into_iter()
        .map(|a| AddressDto {
            name: a.name,
            email: a.email,
        })
        .collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmailRowDto {
    id: i64,
    subject: Option<String>,
    from: Vec<AddressDto>,
    received_at: Option<i64>,
    unread: bool,
    flagged: bool,
    answered: bool,
    forwarded: bool,
    preview: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    unread_count: Option<u32>,
    /// Category names in lower case (card p4-23).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    categories: Vec<String>,
    /// The follow-up's due date, `YYYY-MM-DD`, while flagged.
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    complete: bool,
    /// The conversation is muted (card p4-22).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    muted: bool,
    /// The message is pinned (card ux-56).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pinned: bool,
    /// When a snoozed message comes back, seconds since the Unix epoch
    /// (card ux-56).
    #[serde(skip_serializing_if = "Option::is_none")]
    snoozed_until: Option<i64>,
    /// The `To` addresses, shown instead of the sender in Sent and Drafts
    /// (card ux-15).
    to: Vec<AddressDto>,
    /// The message, or on a conversation row any of its messages in the
    /// folder, has a file attached (card ux-18).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    has_attachment: bool,
    /// `high` or `low` when the sender marked the message so (card ux-21,
    /// D67); absent for normal.
    #[serde(skip_serializing_if = "Option::is_none")]
    importance: Option<&'static str>,
    /// The email is in a Sent or Drafts folder (card ux-15).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    in_sent_or_drafts: bool,
    /// The email has the `$draft` keyword (card ux-15).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    draft: bool,
}

/// The importance as the UI reads it: only High and Low are sent (card
/// ux-21, D67).
fn importance_name(i: nomailer_core::importance::Importance) -> Option<&'static str> {
    (i != nomailer_core::importance::Importance::Normal).then(|| i.as_str())
}

impl From<EmailListItem> for EmailRowDto {
    fn from(e: EmailListItem) -> Self {
        let follow_up = nomailer_core::followup::state(&e.keywords);
        Self {
            categories: nomailer_core::category::names(&e.keywords),
            due: follow_up.due,
            complete: follow_up.complete,
            id: e.id.0,
            unread: e.is_unread(),
            flagged: e.is_flagged(),
            answered: e
                .keywords
                .contains(&nomailer_core::backend::mail::Keyword::new("$answered")),
            forwarded: e
                .keywords
                .contains(&nomailer_core::backend::mail::Keyword::new("$forwarded")),
            muted: e
                .keywords
                .contains(&nomailer_core::backend::mail::Keyword::new(
                    nomailer_core::mute::MUTED,
                )),
            pinned: nomailer_core::pin::is_pinned(&e.keywords),
            snoozed_until: nomailer_core::snooze::until(&e.keywords),
            subject: e.subject,
            draft: e
                .keywords
                .contains(&nomailer_core::backend::mail::Keyword::new(
                    nomailer_core::backend::mail::Keyword::DRAFT,
                )),
            from: addresses(e.from),
            to: addresses(e.to),
            has_attachment: e.has_attachment,
            importance: importance_name(e.importance),
            in_sent_or_drafts: e.in_sent_or_drafts,
            received_at: e.received_at,
            preview: e.preview,
            count: None,
            unread_count: None,
        }
    }
}

impl From<Conversation> for EmailRowDto {
    fn from(c: Conversation) -> Self {
        Self {
            count: Some(c.count),
            unread_count: Some(c.unread),
            has_attachment: c.has_attachment,
            ..Self::from(c.latest)
        }
    }
}

#[must_use]
pub fn rows<T: Into<EmailRowDto>>(list: Vec<T>) -> Vec<EmailRowDto> {
    list.into_iter().map(Into::into).collect()
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentDto {
    index: usize,
    name: String,
    content_type: String,
    size: usize,
    inline: bool,
    shown_in_body: bool,
}

impl From<AttachmentInfo> for AttachmentDto {
    fn from(a: AttachmentInfo) -> Self {
        Self {
            index: a.index,
            name: a.name,
            content_type: a.content_type,
            size: a.size,
            inline: a.inline,
            shown_in_body: a.shown_in_body,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageDto {
    subject: Option<String>,
    from: Vec<AddressDto>,
    to: Vec<AddressDto>,
    cc: Vec<AddressDto>,
    date: Option<i64>,
    text: Option<String>,
    /// The text in parts with its addresses as links (card ux-140), when
    /// asked for and there is one.
    #[serde(skip_serializing_if = "Option::is_none")]
    text_segments: Option<Vec<TextSegmentDto>>,
    /// A sanitized document for a sandboxed frame.
    html: Option<String>,
    blocked_remote: usize,
    /// Trackers removed in every mode (card ux-60, D64), their hosts (at
    /// most ten) and the number of different hosts.
    trackers_blocked: usize,
    tracker_hosts: Vec<String>,
    tracker_host_total: usize,
    /// Always `ask`: the web client asks per message (D52).
    remote_policy: &'static str,
    /// `allowed`, `blocked` or `junk`.
    images: &'static str,
    /// No trust list on the web: "Always from" is never offered.
    trust: bool,
    trust_domain: Option<String>,
    attachments: Vec<AttachmentDto>,
    /// How to leave the list (card ux-59): never one-click on the web,
    /// where the browser's cross-origin rules stop the POST.
    unsubscribe: Option<UnsubscribeDto>,
    /// `high` or `low` when the sender marked the message so (card ux-21,
    /// D67); absent for normal.
    #[serde(skip_serializing_if = "Option::is_none")]
    importance: Option<&'static str>,
    /// `personal`, `private` or `confidential` when the sender marked the
    /// message so (card ux-97, D96); absent for normal.
    #[serde(skip_serializing_if = "Option::is_none")]
    sensitivity: Option<&'static str>,
    /// The web links of the body (card ux-101, D97).
    links: Vec<LinkDto>,
}

/// A part of a plain-text body (card ux-140); `href` makes it a link.
#[derive(Serialize)]
pub struct TextSegmentDto {
    text: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    href: Option<String>,
}

fn segments(
    parts: Option<Vec<nomailer_core::autolink::TextSegment>>,
) -> Option<Vec<TextSegmentDto>> {
    let dto = |p: nomailer_core::autolink::TextSegment| TextSegmentDto {
        text: p.text,
        href: p.href,
    };
    parts.map(|parts| parts.into_iter().map(dto).collect())
}

/// A web link of a message body (card ux-101, D97): what the hover chip
/// and the warning before a suspicious link show.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkDto {
    /// The `href` as the document carries it (a stand-in address for a
    /// suspicious link).
    href: String,
    url: String,
    host: String,
    ascii_host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    registrable: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shown_host: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    userinfo: Option<String>,
    /// `userinfo`, `mismatch`, `numeric`, `punycode`, `junk`, in that order.
    reasons: Vec<&'static str>,
}

impl From<nomailer_core::links::MessageLink> for LinkDto {
    fn from(l: nomailer_core::links::MessageLink) -> Self {
        Self {
            href: l.href,
            url: l.url,
            host: l.host,
            ascii_host: l.ascii_host,
            registrable: l.registrable,
            shown_host: l.shown_host,
            userinfo: l.userinfo,
            reasons: l.reasons.iter().map(|r| r.as_str()).collect(),
        }
    }
}

/// The action Unsubscribe offers; the shape matches the desktop's.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UnsubscribeDto {
    kind: &'static str,
    domain: String,
    to: Option<String>,
    subject: Option<String>,
    body: Option<String>,
}

impl UnsubscribeDto {
    #[must_use]
    pub fn of(action: &nomailer_core::unsubscribe::UnsubscribeAction) -> Self {
        use nomailer_core::unsubscribe::UnsubscribeAction;
        let (to, subject, body) = match action {
            UnsubscribeAction::Mail(m) => (
                Some(m.to.clone()),
                Some(m.subject.clone()),
                Some(m.body.clone()),
            ),
            _ => (None, None, None),
        };
        Self {
            kind: action.kind(),
            domain: action.domain(),
            to,
            subject,
            body,
        }
    }
}

impl MessageDto {
    /// A message rendered with images when `shown`, never in Junk.
    pub fn shown(m: RenderedMessage, shown: bool, junk: bool) -> Self {
        let images = if junk {
            "junk"
        } else if shown {
            "allowed"
        } else {
            "blocked"
        };
        Self {
            images,
            ..Self::from(m)
        }
    }
}

impl From<RenderedMessage> for MessageDto {
    fn from(m: RenderedMessage) -> Self {
        Self {
            remote_policy: "ask",
            images: "blocked",
            trust: false,
            trust_domain: None,
            subject: m.subject,
            from: addresses(m.from),
            to: addresses(m.to),
            cc: addresses(m.cc),
            date: m.date,
            text: m.text,
            text_segments: segments(m.text_segments),
            html: m.html,
            blocked_remote: m.blocked_remote,
            trackers_blocked: m.trackers.count,
            tracker_hosts: m.trackers.hosts,
            tracker_host_total: m.trackers.host_total,
            attachments: m.attachments.into_iter().map(Into::into).collect(),
            importance: importance_name(m.importance),
            sensitivity: (m.sensitivity != nomailer_core::sensitivity::Sensitivity::Normal)
                .then(|| m.sensitivity.as_str()),
            links: m.links.into_iter().map(Into::into).collect(),
            unsubscribe: m
                .unsubscribe
                .and_then(|u| u.action(false))
                .map(|a| UnsubscribeDto::of(&a)),
        }
    }
}

#[derive(Serialize)]
pub struct SyncReportDto {
    full: bool,
    stored: usize,
    removed: usize,
}

impl From<SyncReport> for SyncReportDto {
    fn from(r: SyncReport) -> Self {
        Self {
            full: r.full,
            stored: r.stored,
            removed: r.removed,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityDto {
    id: i64,
    name: Option<String>,
    email: String,
    html_signature: String,
    reply_signature: Option<ReplySignatureDto>,
}

/// The reply-signature choice as the UI sends and reads it (card
/// p2-sig-01): `mode` is `same`, `none` or `own`; `html` matters for `own`.
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReplySignatureDto {
    mode: String,
    #[serde(default)]
    html: String,
}

impl From<ReplySignature> for ReplySignatureDto {
    fn from(r: ReplySignature) -> Self {
        let (mode, html) = match r {
            ReplySignature::SameAsNew => ("same", String::new()),
            ReplySignature::NoSignature => ("none", String::new()),
            ReplySignature::Own { html, .. } => ("own", html),
        };
        Self {
            mode: mode.into(),
            html,
        }
    }
}

impl ReplySignatureDto {
    /// The core's value; the text of an own signature is derived when it is
    /// saved.
    pub fn into_core(self) -> Result<ReplySignature, String> {
        match self.mode.as_str() {
            "same" => Ok(ReplySignature::SameAsNew),
            "none" => Ok(ReplySignature::NoSignature),
            "own" => Ok(ReplySignature::Own {
                text: String::new(),
                html: self.html,
            }),
            other => Err(format!("unknown reply signature mode {other:?}")),
        }
    }
}

impl From<Identity> for IdentityDto {
    fn from(i: Identity) -> Self {
        Self {
            id: i.id.0,
            name: i.name,
            email: i.email,
            html_signature: i.html_signature,
            reply_signature: i.reply_signature.map(Into::into),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedChangeDto {
    operation_id: i64,
    action: &'static str,
    subject: Option<String>,
    error: Option<String>,
    error_kind: Option<&'static str>,
}

impl From<FailedChange> for FailedChangeDto {
    fn from(f: FailedChange) -> Self {
        Self {
            operation_id: f.operation.0,
            action: f.action,
            subject: f.subject,
            error: f.error,
            error_kind: f.error_kind.map(|k| k.as_str()),
        }
    }
}

#[derive(Serialize)]
pub struct OlderDto {
    pub stored: usize,
    pub complete: bool,
}

// ---- composing ---------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftDto {
    id: i64,
    account_id: i64,
    identity_id: Option<i64>,
    to: String,
    cc: String,
    bcc: String,
    subject: String,
    body_html: String,
    /// The quoted original as a sanitized document for a sandboxed frame.
    quote: Option<String>,
    /// The quoted original made ready for the editor, for "Edit original"
    /// (card ux-91, D89).
    quote_editable: Option<String>,
    /// Always false: the web client remembers no Show images, so the
    /// composer shows a box in place of the original's remote pictures
    /// (card ux-134, D115). They are sent all the same.
    show_remote_pictures: bool,
    /// A reply or forward: it has a quote or `References`.
    is_reply: bool,
    /// Queued for sending; the content can no longer change.
    sending: bool,
    receipts: ReceiptsDto,
    /// `low`, `normal` or `high` (card ux-21, D67).
    importance: &'static str,
    /// Written in plain text (card ux-97, D96).
    plain_text: bool,
    /// `normal`, `personal`, `private` or `confidential` (card ux-97, D96).
    sensitivity: &'static str,
    /// Sent on behalf of this address (card p4-16).
    on_behalf_of: Option<AddressDto>,
    /// Set only when a forward is created: the original's attachments that
    /// did not fit the limit (card ux-92).
    pub notice: Option<String>,
}

/// The receipts a draft asks for (card p4-14).
#[derive(Serialize, Deserialize, Default, Clone, Copy)]
pub struct ReceiptsDto {
    read: bool,
    delivery: bool,
}

impl From<ReceiptsDto> for nomailer_core::model::ReceiptRequests {
    fn from(r: ReceiptsDto) -> Self {
        Self {
            read: r.read,
            delivery: r.delivery,
        }
    }
}

impl From<Draft> for DraftDto {
    fn from(d: Draft) -> Self {
        Self {
            on_behalf_of: d.content.on_behalf_of.clone().map(AddressDto::from),
            id: d.id.0,
            account_id: d.account.0,
            identity_id: d.content.identity.map(|i| i.0),
            to: format_addresses(&d.content.to),
            cc: format_addresses(&d.content.cc),
            bcc: format_addresses(&d.content.bcc),
            subject: d.content.subject,
            body_html: d.content.body_html,
            // An original without a usable id leaves no references (D116).
            is_reply: d.quote.is_some() || !d.references.is_empty() || d.source.is_some(),
            quote_editable: d
                .quote
                .as_ref()
                .map(|q| nomailer_core::compose::sanitize_for_editor(&q.html)),
            quote: d.quote.map(|q| quote_document(&q.html, false)),
            show_remote_pictures: false,
            sending: d.status == DraftStatus::Sending,
            receipts: ReceiptsDto {
                read: d.content.receipts.read,
                delivery: d.content.receipts.delivery,
            },
            importance: d.content.importance.as_str(),
            plain_text: d.content.plain_text,
            sensitivity: d.content.sensitivity.as_str(),
            notice: None,
        }
    }
}

/// What the composer sends back. Recipients are the fields as typed.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftFieldsDto {
    identity_id: Option<i64>,
    to: String,
    cc: String,
    bcc: String,
    subject: String,
    body_html: String,
    #[serde(default)]
    receipts: ReceiptsDto,
    /// `low`, `normal` or `high`; absent is normal (card ux-21, D67).
    #[serde(default)]
    importance: Option<String>,
    /// Written in plain text (card ux-97, D96); absent is HTML.
    #[serde(default)]
    plain_text: bool,
    /// `normal`, `personal`, `private` or `confidential`; absent is normal
    /// (card ux-97, D96).
    #[serde(default)]
    sensitivity: Option<String>,
    /// Send on behalf of this address (card p4-16); absent for none.
    #[serde(default)]
    on_behalf_of: Option<AddressInputDto>,
    /// "Edit original" moved the quote into the body (card ux-91, D89).
    #[serde(default)]
    pub drop_quote: bool,
}

/// An address the composer sends back.
#[derive(Deserialize)]
pub struct AddressInputDto {
    name: Option<String>,
    email: String,
}

impl DraftFieldsDto {
    pub fn parse(json: &str) -> Result<Self, String> {
        serde_json::from_str(json).map_err(|_| "The message could not be read.".to_owned())
    }

    pub fn content(self) -> Result<DraftContent, String> {
        let parse = |field: &str| {
            parse_addresses(field)
                .map_err(|e| format!("\u{201c}{}\u{201d} is not a valid email address.", e.entry))
        };
        Ok(DraftContent {
            plain_text: self.plain_text,
            sensitivity: self
                .sensitivity
                .as_deref()
                .map(nomailer_core::sensitivity::Sensitivity::from_name)
                .unwrap_or_default(),
            importance: self
                .importance
                .as_deref()
                .map(nomailer_core::importance::Importance::from_name)
                .unwrap_or_default(),
            on_behalf_of: match self.on_behalf_of {
                Some(a) if !a.email.trim().is_empty() => Some(EmailAddress {
                    name: a.name.filter(|n| !n.trim().is_empty()),
                    email: a.email.trim().to_owned(),
                }),
                _ => None,
            },
            identity: self.identity_id.map(IdentityId),
            to: parse(&self.to)?,
            cc: parse(&self.cc)?,
            bcc: parse(&self.bcc)?,
            subject: self.subject,
            body_html: self.body_html,
            receipts: self.receipts.into(),
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OutboxDto {
    draft_id: i64,
    subject: String,
    to: Vec<AddressDto>,
    sending: bool,
    failed: bool,
    attempts: u32,
    error: Option<String>,
    error_kind: Option<&'static str>,
    send_at: Option<i64>,
    held: bool,
    cancelling: bool,
}

/// The mailbox quota of an account (card p4-15); sizes in bytes.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QuotaDto {
    used: u64,
    limit: u64,
    percent: u8,
    level: &'static str,
}

impl From<nomailer_core::model::QuotaUsage> for QuotaDto {
    fn from(q: nomailer_core::model::QuotaUsage) -> Self {
        use nomailer_core::model::QuotaLevel;
        Self {
            used: q.used,
            limit: q.hard_limit,
            percent: q.percent(),
            level: match q.level() {
                QuotaLevel::Ok => "ok",
                QuotaLevel::Near => "near",
                QuotaLevel::Full => "full",
            },
        }
    }
}

/// What the bridge reports about an account's mailbox space (card p5-11,
/// D77): the usage when a limit is set, `{ "unlimited": true }` when the
/// server offers quota but sets no limit, and null when it does not report
/// quota.
#[derive(Serialize)]
#[serde(untagged)]
pub enum QuotaStateDto {
    Limited(QuotaDto),
    Unlimited { unlimited: bool },
}

impl QuotaStateDto {
    pub fn from_status(status: nomailer_core::model::QuotaStatus) -> Option<Self> {
        use nomailer_core::model::QuotaStatus;
        match status {
            QuotaStatus::Limited(q) => Some(Self::Limited(q.into())),
            QuotaStatus::Unlimited => Some(Self::Unlimited { unlimited: true }),
            QuotaStatus::Unsupported => None,
        }
    }
}

impl From<OutboxEntry> for OutboxDto {
    fn from(o: OutboxEntry) -> Self {
        Self {
            draft_id: o.draft.0,
            subject: o.subject,
            to: addresses(o.to),
            sending: o.sending,
            failed: o.failed,
            attempts: o.attempts,
            error: o.error,
            error_kind: o.error_kind.map(|k| k.as_str()),
            send_at: o.send_at,
            held: o.held,
            cancelling: o.cancelling,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftAttachmentDto {
    id: i64,
    name: String,
    content_type: String,
    size: usize,
}

impl From<DraftAttachment> for DraftAttachmentDto {
    fn from(a: DraftAttachment) -> Self {
        Self {
            id: a.id.0,
            name: a.name,
            content_type: a.content_type,
            size: a.size,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureStateDto {
    /// Identities whose signature save is waiting for the server.
    pending: Vec<i64>,
    /// Why the last save was refused.
    error: Option<String>,
}

impl From<SignaturesView> for SignatureStateDto {
    fn from(v: SignaturesView) -> Self {
        Self {
            pending: v.pending.into_iter().map(|i| i.0).collect(),
            error: v.error,
        }
    }
}

/// The filters of a server search, as the desktop's `SearchFiltersDto`.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchFiltersDto {
    mailbox_id: Option<i64>,
    from: Option<String>,
    #[serde(default)]
    has_attachment: bool,
    #[serde(default)]
    unread: bool,
    /// Emails read while the results are shown, which pass `unread` (card
    /// ux-132).
    #[serde(default)]
    held: Vec<i64>,
    /// Seconds since the Unix epoch, inclusive.
    after: Option<i64>,
    /// Seconds since the Unix epoch, exclusive.
    before: Option<i64>,
    to: Option<String>,
    subject: Option<String>,
    #[serde(default)]
    flagged: bool,
    /// A category name (card p4-23).
    category: Option<String>,
}

impl From<SearchFiltersDto> for nomailer_core::model::SearchFilters {
    fn from(f: SearchFiltersDto) -> Self {
        // A name that cannot be a category matches nothing.
        let keyword = f
            .category
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(|n| {
                nomailer_core::category::keyword_for(n)
                    .unwrap_or_else(|_| nomailer_core::backend::mail::Keyword::new("category:"))
            });
        Self {
            mailbox: f.mailbox_id.map(nomailer_core::model::MailboxId),
            from: f.from,
            has_attachment: f.has_attachment,
            unread: f.unread,
            held: email_ids(&f.held),
            after: f.after,
            before: f.before,
            within: None,
            to: f.to,
            subject: f.subject,
            flagged: f.flagged,
            keyword,
        }
    }
}

/// The read-state filter a UI name stands for (card ux-20, D57).
pub fn read_filter(name: Option<&str>) -> nomailer_core::model::ReadFilter {
    use nomailer_core::model::ReadFilter;
    match name {
        Some("unread") => ReadFilter::Unread,
        Some("read") => ReadFilter::Read,
        Some("flagged") => ReadFilter::Flagged,
        Some("toMe") => ReadFilter::ToMe,
        Some("attachments") => ReadFilter::HasAttachment,
        _ => ReadFilter::All,
    }
}

/// The order of the message list, as the desktop's `ListSortDto`.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSortDto {
    key: String,
    descending: bool,
    /// `all`, `unread` or `read`; absent means `all` (card ux-20).
    #[serde(default)]
    read: Option<String>,
    /// Emails read (or marked unread) while the list is open: they stay in a
    /// list by read state (card ux-132, D114).
    #[serde(default)]
    held: Vec<i64>,
}

impl ListSortDto {
    pub fn held(&self) -> Vec<nomailer_core::model::EmailId> {
        email_ids(&self.held)
    }
}

/// Local ids as the UI sends them.
fn email_ids(ids: &[i64]) -> Vec<nomailer_core::model::EmailId> {
    ids.iter()
        .copied()
        .map(nomailer_core::model::EmailId)
        .collect()
}

/// `held` is left empty: the caller lends it.
impl From<ListSortDto> for nomailer_core::model::ListSort<'_> {
    fn from(s: ListSortDto) -> Self {
        use nomailer_core::model::SortKey;
        Self {
            key: match s.key.as_str() {
                "from" => SortKey::From,
                "subject" => SortKey::Subject,
                "size" => SortKey::Size,
                "flagged" => SortKey::Flagged,
                _ => SortKey::Date,
            },
            descending: s.descending,
            read: read_filter(s.read.as_deref()),
            held: &[],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_filters_read_the_desktop_shape() {
        let f: SearchFiltersDto = serde_json::from_str(
            r#"{"mailboxId":4,"from":"pilot@example.test","hasAttachment":true,"after":10}"#,
        )
        .unwrap();
        let f: nomailer_core::model::SearchFilters = f.into();
        assert_eq!(f.mailbox, Some(nomailer_core::model::MailboxId(4)));
        assert_eq!(f.from.as_deref(), Some("pilot@example.test"));
        assert!(f.has_attachment && !f.unread);
        assert_eq!((f.after, f.before), (Some(10), None));
    }
}

// ---- receipts and follow-up flags (cards p4-14, p4-23) ------------------------

/// One line of a report summary; the desktop's `ReportLineDto`.
#[derive(Serialize)]
pub struct ReportLineDto {
    status: &'static str,
    text: String,
    at: Option<i64>,
}

/// What a received delivery or read report says.
#[derive(Serialize)]
pub struct ReportSummaryDto {
    kind: &'static str,
    lines: Vec<ReportLineDto>,
}

impl From<nomailer_core::receipts::ReportSummary> for ReportSummaryDto {
    fn from(summary: nomailer_core::receipts::ReportSummary) -> Self {
        use nomailer_core::receipts::{ReportKind, ReportStatus};
        Self {
            kind: match summary.kind {
                ReportKind::Delivery => "delivery",
                ReportKind::Read => "read",
            },
            lines: summary
                .lines
                .into_iter()
                .map(|l| ReportLineDto {
                    status: match l.status {
                        ReportStatus::Delivered => "delivered",
                        ReportStatus::Failed(_) => "failed",
                        ReportStatus::Delayed => "delayed",
                        ReportStatus::Relayed | ReportStatus::Expanded => "relayed",
                        ReportStatus::Read => "read",
                        ReportStatus::Deleted => "deleted",
                        ReportStatus::Processed => "processed",
                    },
                    text: l.text(),
                    at: l.at,
                })
                .collect(),
        }
    }
}

/// What the follow-up menu chose; the desktop's `FollowUpTargetDto`.
#[derive(Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum FollowUpTargetDto {
    Today,
    Tomorrow,
    ThisWeek,
    NextWeek,
    NoDate,
    Custom {
        #[serde(default)]
        due: Option<String>,
        #[serde(default, rename = "remindAt")]
        remind_at: Option<i64>,
    },
    Complete,
    Clear,
}

impl From<FollowUpTargetDto> for nomailer_core::followup::FollowUpTarget {
    fn from(t: FollowUpTargetDto) -> Self {
        match t {
            FollowUpTargetDto::Today => Self::Today,
            FollowUpTargetDto::Tomorrow => Self::Tomorrow,
            FollowUpTargetDto::ThisWeek => Self::ThisWeek,
            FollowUpTargetDto::NextWeek => Self::NextWeek,
            FollowUpTargetDto::NoDate => Self::NoDate,
            FollowUpTargetDto::Custom { due, remind_at } => Self::Custom { due, remind_at },
            FollowUpTargetDto::Complete => Self::Complete,
            FollowUpTargetDto::Clear => Self::Clear,
        }
    }
}

/// The user's day, from the page's clock and zone.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DateContextDto {
    today: String,
    offset_minutes: i64,
    reminders: bool,
}

impl From<DateContextDto> for nomailer_core::followup::DateContext {
    fn from(c: DateContextDto) -> Self {
        Self {
            today: c.today,
            offset_minutes: c.offset_minutes,
            reminders: c.reminders,
        }
    }
}
