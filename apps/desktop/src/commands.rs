//! Commands the UI may call. Each is listed in `build.rs` and granted in
//! `capabilities/main.json`. Queries read only the local store
//! (invariant 1); `add_account`, `add_imap_account`, `sync_account`, `load_message` and
//! `create_reply`, `search_server` and `load_older` may reach the server. Writes go through the operation
//! queue (invariant 2): the commands store them and wake the runner.

use std::collections::HashMap;
use std::sync::Arc;

use nomailer_core::attachment::AttachmentInfo;
use nomailer_core::backend::mail::Keyword;
use nomailer_core::backend::mail::{EmailAddress, MailboxRole};
use nomailer_core::backend::vacation::AutoReplySettings;
use nomailer_core::compose::{ReplyMode, format_addresses, parse_addresses, sanitize_for_editor};
use nomailer_core::message::quote_document;
use nomailer_core::model::{
    Account, AccountId, AttachmentId, Conversation, Draft, DraftContent, DraftId, DraftStatus,
    EmailId, EmailListItem, IdentityId, ListSort, MailboxId, OperationId, ReplySignature,
    SearchFilters, SortKey, UnifiedView,
};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::shell::Store;
use nomailer_core::{housekeeping, queue};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::mail::{self, App, queue_error, store_error};
use crate::platform::{OsRandom, SystemClock};

type AppState<'a> = State<'a, Arc<App>>;
type PushState<'a> = State<'a, Arc<crate::push::Push>>;
type ImportState<'a> = State<'a, Arc<crate::import::Imports>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountDto {
    id: i64,
    name: String,
    username: String,
    /// The account new messages are sent from.
    is_default: bool,
    /// The account's server offers calendars, or it was not synced yet.
    calendar: bool,
    /// Likewise for contacts.
    contacts: bool,
    /// For a linked account (another user's, shared with this user, cards
    /// p4-16 and p4-17): the account it is reached through.
    parent_id: Option<i64>,
    /// For a linked account: the owner's address, when known.
    owner_email: Option<String>,
    /// For a linked account: the owner allows sending on their behalf.
    send_on_behalf: bool,
    /// The account's colour, 1 to 8 (card ux-38, D50), a local preference.
    colour: Option<u8>,
    /// The account has a section in the folder pane (card ux-42, D88), a
    /// local preference.
    in_pane: bool,
    /// The account provides mail (D59); an account without mail has no
    /// place in the Mail module.
    mail: bool,
    /// For an account without mail: the host of its server address, for the
    /// Settings row. The rest of the address is a secret and never leaves
    /// the secret store.
    host: Option<String>,
    /// The account's backend downloads mail (`downloads_mail()`), so its
    /// folders and mail are on this computer only (card p6-03, D74).
    downloads_mail: bool,
    /// The user can create folders on the account (card ux-74): every
    /// account that provides mail; a calendar subscription has none. For a
    /// linked account the folder's own rights decide below the top level.
    can_create_folders: bool,
    /// For such an account: copies of downloaded mail may be left on the
    /// server ("Leave messages on the server").
    leaves_on_server: bool,
    /// How the provider of the account's servers expects the user to sign
    /// in (card p5-12), matched on the stored host names.
    #[serde(skip_serializing_if = "Option::is_none")]
    sign_in_profile: Option<SignInProfileDto>,
    /// `oauth` for an account that signs in through the browser (card
    /// ux-62, D84); absent for one that signs in with a password.
    #[serde(skip_serializing_if = "Option::is_none")]
    sign_in: Option<&'static str>,
    /// Its organization turned sending from mail apps off (SMTP AUTH) when
    /// it was added; cleared once a message is sent.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    sending_off: bool,
    /// The user can create calendars on the account's server (card ux-80):
    /// a CalDAV account whose server takes `MKCALENDAR`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    can_create_calendars: bool,
    /// The user can create address books on the account's server (card
    /// ux-80): a CardDAV account whose server takes extended `MKCOL`.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    can_create_address_books: bool,
    /// For a CalDAV and CardDAV account (card p5-15): its servers, for the
    /// account's Server tab.
    #[serde(skip_serializing_if = "Option::is_none")]
    dav: Option<DavDto>,
    /// For a CalDAV and CardDAV account found from a mail account (card
    /// p5-15, D83): that mail account's id.
    #[serde(skip_serializing_if = "Option::is_none")]
    paired_with: Option<i64>,
    /// Such an account uses its mail account's password.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    paired_secret: bool,
}

/// A CalDAV and CardDAV account's servers as the Server tab shows them.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DavDto {
    /// The calendar home's URL, when the server offers calendars.
    calendars: Option<String>,
    /// The address-book home's URL, when it offers contacts.
    contacts: Option<String>,
    /// The address the server was found from.
    address: String,
    /// `"srv"`, `"well-known"`, `"mail-host"` or `"manual"`.
    via: &'static str,
}

impl DavDto {
    fn of(session_url: &str) -> Option<Self> {
        let d = nomailer_backend_dav::DavAddress::parse(session_url)?;
        Some(Self {
            calendars: d
                .cal
                .as_ref()
                .map(nomailer_backend_dav::url::Url::as_string),
            contacts: d
                .card
                .as_ref()
                .map(nomailer_backend_dav::url::Url::as_string),
            address: d.address.clone(),
            via: d.via.as_str(),
        })
    }
}

/// A sign-in profile as the UI reads it (card p5-12): names for its
/// sentences and the help page; the UI never compares them.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SignInProfileDto {
    provider_name: &'static str,
    service_name: &'static str,
    account_name: &'static str,
    requirement: &'static str,
    /// `"app_password"` or `"oauth"` (card ux-62, D84).
    method: &'static str,
    /// Always `https:`.
    help_url: &'static str,
}

impl From<&nomailer_backend_imap::SignInProfile> for SignInProfileDto {
    fn from(p: &nomailer_backend_imap::SignInProfile) -> Self {
        Self {
            provider_name: p.provider_name,
            service_name: p.service_name,
            account_name: p.account_name,
            requirement: p.requirement,
            method: p.method.as_str(),
            help_url: p.help_url,
        }
    }
}

/// Whether the account's backend downloads mail: the shell picks the
/// backend from the stored address (`AccountBackend`), and POP3 is the one
/// that does.
pub(crate) fn downloads_mail(session_url: &str) -> bool {
    nomailer_backend_pop3::Pop3Address::is_pop3(session_url)
}

/// Whether the user can create calendars and address books on the account's
/// server (card ux-80): known for a DAV account once its server was asked.
fn creates(session_url: &str) -> (bool, bool) {
    nomailer_backend_dav::DavAddress::parse(session_url).map_or((false, false), |d| {
        (
            d.cal.is_some() && d.create_cal == Some(true),
            d.card.is_some() && d.create_card == Some(true),
        )
    })
}

fn leaves_on_server(session_url: &str) -> bool {
    nomailer_backend_pop3::Pop3Address::parse(session_url)
        .is_ok_and(|a| a.leave != nomailer_backend_pop3::Leave::No)
}

impl From<Account> for AccountDto {
    fn from(a: Account) -> Self {
        Self {
            id: a.id.0,
            name: a.name,
            username: a.username,
            is_default: false,
            calendar: true,
            contacts: true,
            parent_id: a.parent.map(|p| p.0),
            owner_email: a.owner_email,
            send_on_behalf: false,
            colour: a.colour,
            in_pane: a.in_pane,
            mail: crate::subscription::provides_mail(&a.session_url),
            downloads_mail: downloads_mail(&a.session_url),
            can_create_folders: crate::subscription::provides_mail(&a.session_url),
            leaves_on_server: downloads_mail(&a.session_url) && leaves_on_server(&a.session_url),
            sign_in_profile: mail::sign_in_profile(&a.session_url).map(SignInProfileDto::from),
            sign_in: nomailer_backend_imap::AccountAddress::signs_in_with_oauth(&a.session_url)
                .then_some("oauth"),
            sending_off: false,
            host: (!crate::subscription::provides_mail(&a.session_url)).then(|| {
                match nomailer_backend_dav::DavAddress::parse(&a.session_url) {
                    Some(d) => d.host().to_owned(),
                    None => a
                        .session_url
                        .split_once("://")
                        .map_or("", |(_, h)| h)
                        .to_owned(),
                }
            }),
            can_create_calendars: creates(&a.session_url).0,
            can_create_address_books: creates(&a.session_url).1,
            dav: DavDto::of(&a.session_url),
            paired_with: a.paired_with.map(|p| p.0),
            paired_secret: a.paired_secret,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MailboxDto {
    id: i64,
    name: String,
    role: Option<&'static str>,
    parent_id: Option<i64>,
    total: Option<u32>,
    unread: Option<u32>,
    /// Every email of the mailbox is stored; nothing older to load.
    list_complete: bool,
    /// The user may only read the folder's mail (cards p4-16, p4-17).
    read_only: bool,
    /// The user may share the folder: the server reports its shares and
    /// the user holds `mayShare`.
    can_share: bool,
    /// The folder's rights as the server reported them; `None` when the
    /// backend reports none (no restriction).
    rights: Option<Vec<String>>,
    /// The header backfill of the folder (D49), when the account's server
    /// lists every message id; `None` for accounts that keep Load older.
    backfill: Option<BackfillDto>,
    /// The folder is only on this computer (card ux-41, D51): "On this
    /// computer" or one of its folders.
    local: bool,
}

/// How far a folder's message list is downloaded (D49).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BackfillDto {
    /// Messages of the folder in the store.
    stored: u32,
    /// Every message of the folder is in the store.
    done: bool,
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
    /// For a conversation row, whether the newest email is unread; see
    /// `unread_count` for the rest.
    unread: bool,
    flagged: bool,
    /// Replied to (`$answered`) or forwarded (`$forwarded`); card p4-19.
    answered: bool,
    forwarded: bool,
    preview: Option<String>,
    /// Emails in the conversation that are in the folder; only on
    /// conversation rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    count: Option<u32>,
    /// Of those, the unread ones; only on conversation rows.
    #[serde(skip_serializing_if = "Option::is_none")]
    unread_count: Option<u32>,
    /// Category names in lower case (card p4-23); the UI takes the case
    /// and colour from the master list.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    categories: Vec<String>,
    /// The follow-up's due date, `YYYY-MM-DD`, while flagged.
    #[serde(skip_serializing_if = "Option::is_none")]
    due: Option<String>,
    /// The follow-up was marked complete.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    complete: bool,
    /// The conversation is muted (`$muted`, card p4-22).
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    muted: bool,
    /// The message is pinned (`pin:top`, card ux-56); on a conversation
    /// row, its newest message in the folder.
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
    /// The account that holds the email; only on rows of a unified view
    /// (card ux-38, D50).
    #[serde(skip_serializing_if = "Option::is_none")]
    account_id: Option<i64>,
    /// The folders that hold the email; only on message rows of a unified
    /// view (card ux-132).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    mailbox_ids: Vec<i64>,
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
            answered: e.keywords.contains(&Keyword::new(Keyword::ANSWERED)),
            forwarded: e.keywords.contains(&Keyword::new(Keyword::FORWARDED)),
            muted: e
                .keywords
                .contains(&Keyword::new(nomailer_core::mute::MUTED)),
            pinned: nomailer_core::pin::is_pinned(&e.keywords),
            snoozed_until: nomailer_core::snooze::until(&e.keywords),
            subject: e.subject,
            draft: e.keywords.contains(&Keyword::new(Keyword::DRAFT)),
            from: addresses(e.from),
            to: addresses(e.to),
            has_attachment: e.has_attachment,
            importance: importance_name(e.importance),
            in_sent_or_drafts: e.in_sent_or_drafts,
            received_at: e.received_at,
            preview: e.preview,
            count: None,
            unread_count: None,
            account_id: None,
            mailbox_ids: Vec::new(),
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MessageDto {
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
    /// The reader's policy for remote images: `block`, `ask` or `always`.
    remote_policy: &'static str,
    /// What was decided for this message: `allowed`, `blocked` or `junk`.
    images: &'static str,
    /// Whether "Always from" choices are offered (D52).
    trust: bool,
    /// The sender's domain, when "Always from @domain" may be offered: not
    /// for a public mail provider.
    trust_domain: Option<String>,
    attachments: Vec<AttachmentDto>,
    /// How to leave the list the message came from, when offered (card
    /// ux-59): never for junk mail.
    unsubscribe: Option<crate::unsubscribe::UnsubscribeDto>,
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
pub struct SyncReportDto {
    pub(crate) full: bool,
    pub(crate) stored: usize,
    pub(crate) removed: usize,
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

/// Runs work that awaits the core on a blocking thread. The core's futures
/// are not `Send` (it names no runtime), so they are driven to completion
/// there with the runtime's handle instead of being spawned.
pub(crate) async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| "NoMailer hit an internal error; try again.".to_owned())?
}

pub(crate) fn block_on<F: std::future::Future>(future: F) -> F::Output {
    tauri::async_runtime::handle().block_on(future)
}

#[tauri::command]
pub fn list_accounts(app: AppState<'_>) -> Result<Vec<AccountDto>, String> {
    let accounts = app.store.accounts().map_err(|e| store_error(&e))?;
    // The saved default, or the first account when it is unset or gone;
    // only an account with mail sends messages (D59).
    let senders: Vec<&nomailer_core::model::Account> = accounts
        .iter()
        .filter(|a| crate::subscription::provides_mail(&a.session_url))
        .collect();
    let senders: Vec<i64> = senders.iter().map(|a| a.id.0).collect();
    let saved = app.settings.get();
    let default = effective_default(saved.default_account, &senders);
    let sending_off = saved.sending_off;
    // In the order the user chose (card ux-38, D50); the default above
    // stays the oldest account when none is saved.
    let order = app.store.account_order().map_err(|e| store_error(&e))?;
    let mut accounts = accounts;
    accounts.sort_by_key(|a| {
        order
            .iter()
            .position(|id| *id == a.id)
            .unwrap_or(usize::MAX)
    });
    Ok(accounts
        .into_iter()
        .map(|a| {
            let (_, calendar, contacts) = mail::groups_of(&app, &a);
            let behalf =
                nomailer_core::share::may_send_on_behalf(&app.store, a.id).unwrap_or(false);
            let mut dto = AccountDto::from(a);
            dto.sending_off = sending_off.contains(&dto.id);
            dto.send_on_behalf = behalf;
            dto.is_default = Some(dto.id) == default;
            dto.calendar = calendar;
            dto.contacts = contacts;
            dto
        })
        .collect())
}

/// The account new messages are sent from: the saved choice while that
/// account still sends mail, else the oldest account that does (`senders`
/// is in the order the accounts were added).
fn effective_default(saved: Option<i64>, senders: &[i64]) -> Option<i64> {
    saved
        .filter(|id| senders.contains(id))
        .or_else(|| senders.first().copied())
}

/// The default after the default account `removed` is removed: the first
/// other account with mail in the order of the account list, top to bottom
/// (card ux-65). `order` is the list's order and may name accounts without
/// mail, which never become the default (D59).
fn default_after_removal(order: &[i64], senders: &[i64], removed: i64) -> Option<i64> {
    order
        .iter()
        .copied()
        .find(|id| *id != removed && senders.contains(id))
        .or_else(|| senders.iter().copied().find(|id| *id != removed))
}

/// Records the order of the user's own accounts (card ux-38, D50), set by
/// dragging an account icon on the rail. A preference of this device: it is
/// stored locally and never sent to a server, so it does not go through the
/// queue. Every window reads the account list again.
#[tauri::command]
pub fn set_account_order(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_ids: Vec<i64>,
) -> Result<(), String> {
    let order: Vec<AccountId> = account_ids.into_iter().map(AccountId).collect();
    app.store
        .set_account_order(&order)
        .map_err(|e| store_error(&e))?;
    crate::windows::notify(&handle, "accounts");
    Ok(())
}

/// Sets an account's colour, 1 to 8 (card ux-38, D50, slice 3); `None`
/// gives it the first colour no other account uses. A preference of this
/// device: stored locally and never sent to a server, so it does not go
/// through the queue. Every window reads the account list again.
#[tauri::command]
pub fn set_account_colour(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
    colour: Option<u8>,
) -> Result<(), String> {
    app.store
        .set_account_colour(AccountId(account_id), colour)
        .map_err(|e| store_error(&e))?;
    crate::windows::notify(&handle, "accounts");
    Ok(())
}

/// Shows or hides an account in the folder pane (card ux-42, slice 7, D88).
/// A preference of this device: stored locally and never sent to a server,
/// so it does not go through the queue. Every window reads the account list
/// again.
#[tauri::command]
pub fn set_account_in_pane(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
    in_pane: bool,
) -> Result<(), String> {
    app.store
        .set_account_in_pane(AccountId(account_id), in_pane)
        .map_err(|e| store_error(&e))?;
    crate::windows::notify(&handle, "accounts");
    Ok(())
}

/// Changes an account's display name. The name is only a label on this
/// computer; the server is not told.
#[tauri::command]
pub fn rename_account(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
    name: String,
) -> Result<(), String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name for the account.".to_owned());
    }
    if name.chars().count() > 80 {
        return Err("Use a shorter account name (80 characters at most).".to_owned());
    }
    app.store
        .rename_account(AccountId(account_id), name)
        .map_err(|e| store_error(&e))?;
    crate::windows::notify(&handle, "accounts");
    Ok(())
}

/// Chooses the account new messages are sent from.
#[tauri::command]
pub fn set_default_account(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
) -> Result<(), String> {
    let known = app
        .store
        .account(AccountId(account_id))
        .map_err(|e| store_error(&e))?
        .is_some();
    if !known {
        return Err("That account no longer exists.".to_owned());
    }
    app.settings
        .update(|s| s.default_account = Some(account_id))?;
    crate::windows::notify(&handle, "accounts");
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrivacyDto {
    /// `block`, `ask` or `always`.
    remote_images: &'static str,
    allowed_senders: Vec<String>,
    allowed_domains: Vec<String>,
}

fn privacy_of(app: &crate::mail::App) -> PrivacyDto {
    let s = app.settings.get();
    PrivacyDto {
        remote_images: s.remote_images.name(),
        allowed_senders: s.allowed_senders,
        allowed_domains: s.allowed_domains,
    }
}

#[tauri::command]
pub fn get_privacy(app: AppState<'_>) -> PrivacyDto {
    privacy_of(&app)
}

#[tauri::command]
pub fn set_remote_images(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    policy: String,
) -> Result<(), String> {
    let policy = crate::config::RemoteImages::parse(&policy)
        .ok_or_else(|| "Unknown choice for remote pictures.".to_owned())?;
    app.settings.update(|s| s.remote_images = policy)?;
    crate::windows::notify(&handle, "privacy");
    Ok(())
}

/// Adds a sender whose messages may show remote images. Addresses are kept
/// in lower case; an address that is not plausible is refused.
#[tauri::command]
pub fn allow_images_from(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    email: String,
) -> Result<(), String> {
    let email = email.trim().to_ascii_lowercase();
    if email.len() > 254 || email.chars().any(char::is_whitespace) || !email.contains('@') {
        return Err("That is not an email address.".to_owned());
    }
    app.settings.update(|s| {
        if !s.allowed_senders.contains(&email) {
            s.allowed_senders.push(email);
        }
    })?;
    crate::windows::notify(&handle, "privacy");
    Ok(())
}

/// Adds a domain whose senders may show remote images (D52): the sender's
/// exact domain, never a public mail provider.
#[tauri::command]
pub fn allow_images_from_domain(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    domain: String,
) -> Result<(), String> {
    let domain = valid_trusted_domain(&domain)?;
    app.settings.update(|s| {
        if !s.allowed_domains.contains(&domain) {
            s.allowed_domains.push(domain);
        }
    })?;
    crate::windows::notify(&handle, "privacy");
    Ok(())
}

/// A domain that may be trusted, in lower case.
fn valid_trusted_domain(domain: &str) -> Result<String, String> {
    let domain = domain
        .trim()
        .trim_start_matches('@')
        .trim_end_matches('.')
        .to_ascii_lowercase();
    if domain.len() > 253
        || !domain.contains('.')
        || domain.starts_with('.')
        || !domain
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
    {
        return Err("That is not a domain name.".to_owned());
    }
    if nomailer_core::message::is_public_mail_domain(&domain) {
        return Err(
            "Anyone can have an address at a public mail provider; allow the sender instead."
                .to_owned(),
        );
    }
    Ok(domain)
}

#[tauri::command]
pub fn remove_allowed_domain(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    domain: String,
) -> Result<(), String> {
    let domain = domain.trim().trim_start_matches('@').to_ascii_lowercase();
    app.settings
        .update(|s| s.allowed_domains.retain(|a| *a != domain))?;
    crate::windows::notify(&handle, "privacy");
    Ok(())
}

#[tauri::command]
pub fn remove_allowed_sender(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    email: String,
) -> Result<(), String> {
    let email = email.trim().to_ascii_lowercase();
    app.settings
        .update(|s| s.allowed_senders.retain(|a| *a != email))?;
    crate::windows::notify(&handle, "privacy");
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyFolderDto {
    id: i64,
    name: String,
    role: Option<&'static str>,
    notify: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifyAccountDto {
    account_id: i64,
    folders: Vec<NotifyFolderDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotifySettingsDto {
    dock_badge: bool,
    accounts: Vec<NotifyAccountDto>,
}

/// The notification choices: for each account its folders, with the ones that
/// raise a notification marked (the Inbox alone until the user chooses).
#[tauri::command]
pub fn get_notify_settings(app: AppState<'_>) -> Result<NotifySettingsDto, String> {
    let stored = app.settings.get();
    let mut accounts = Vec::new();
    for a in app.store.accounts().map_err(|e| store_error(&e))? {
        if !crate::subscription::provides_mail(&a.session_url) {
            continue;
        }
        let mailboxes = app.store.mailboxes(a.id).map_err(|e| store_error(&e))?;
        let chosen = crate::mail::watched_mailboxes(&stored, a.id, &mailboxes);
        let mut folders: Vec<_> = mailboxes
            .iter()
            .map(|m| NotifyFolderDto {
                id: m.id.0,
                name: m.name.clone(),
                role: m.role.map(role_name),
                notify: chosen.contains(&m.id),
            })
            .collect();
        // The Inbox first, then the others by name.
        folders.sort_by(|x, y| {
            (x.role != Some("inbox"), x.name.to_lowercase())
                .cmp(&(y.role != Some("inbox"), y.name.to_lowercase()))
        });
        accounts.push(NotifyAccountDto {
            account_id: a.id.0,
            folders,
        });
    }
    Ok(NotifySettingsDto {
        dock_badge: stored.dock_badge,
        accounts,
    })
}

/// Sets the folders of one account that raise a notification.
#[tauri::command]
pub fn set_notify_folders(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
    folder_ids: Vec<i64>,
) -> Result<(), String> {
    let known: Vec<i64> = app
        .store
        .mailboxes(AccountId(account_id))
        .map_err(|e| store_error(&e))?
        .iter()
        .map(|m| m.id.0)
        .collect();
    let ids: Vec<i64> = folder_ids
        .into_iter()
        .filter(|i| known.contains(i))
        .collect();
    app.settings.update(|s| {
        s.notify_mailboxes.insert(account_id.to_string(), ids);
    })?;
    crate::windows::notify(&handle, "notifications");
    Ok(())
}

#[tauri::command]
pub fn set_dock_badge(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    enabled: bool,
) -> Result<(), String> {
    app.settings.update(|s| s.dock_badge = enabled)?;
    if enabled {
        crate::notify::ask_permission_if_wanted(&app);
    }
    crate::notify::refresh_badge(&app);
    crate::windows::notify(&handle, "notifications");
    Ok(())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveredServerDto {
    session_url: String,
    host: String,
    via: String,
    protocol: &'static str,
    servers: Vec<FoundServerDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    username: Option<String>,
    /// Card p5-12.
    #[serde(skip_serializing_if = "Option::is_none")]
    sign_in_profile: Option<SignInProfileDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundServerDto {
    role: &'static str,
    host: String,
    port: u16,
    security: &'static str,
}

/// Opens a help page from the app (a sign-in profile's or a link in a
/// server's text, card p5-12) in the system browser, never in a webview.
/// Only `https:` addresses are opened; the address is not logged.
#[tauri::command]
pub async fn open_link(url: String) -> Result<(), String> {
    let url = https_link(&url).ok_or("Only secure web addresses (https) can be opened.")?;
    open_in_browser(url).await
}

/// Off the thread of the windows: the system may take a while to answer.
async fn open_in_browser(url: tauri::Url) -> Result<(), String> {
    blocking(move || {
        crate::native::open_outside(&url).map_err(|_| "The browser could not be opened.".to_owned())
    })
    .await
}

/// Opens a link of a message body after the user confirmed the warning of
/// a suspicious link (card ux-101, D97): any web address a click in the
/// message would open, `http:` included.
#[tauri::command]
pub async fn open_mail_link(url: String) -> Result<(), String> {
    let url = crate::native::mail_link(&url).ok_or("Only web addresses can be opened.")?;
    open_in_browser(url).await
}

/// Hands an email address to the system's mail program (card ux-141): the
/// app's own `mailto:` links, and an address clicked while there is no
/// account to write from.
#[tauri::command]
pub async fn open_mail_address(address: String) -> Result<(), String> {
    let url =
        crate::native::mail_address(&address).ok_or("Only an email address can be opened.")?;
    blocking(move || {
        crate::native::open_outside(&url)
            .map_err(|_| "The mail program could not be opened.".to_owned())
    })
    .await
}

/// `url` when it is an `https:` address with a host.
fn https_link(url: &str) -> Option<tauri::Url> {
    let url = tauri::Url::parse(url.trim()).ok()?;
    (url.scheme() == "https" && url.host_str().is_some_and(|h| !h.is_empty())).then_some(url)
}

/// Finds the server for an email address without sending a password.
#[tauri::command]
pub async fn discover_server(
    app: AppState<'_>,
    email: String,
) -> Result<DiscoveredServerDto, String> {
    let app = Arc::clone(&app);
    let found = blocking(move || block_on(mail::discover_server(&app, &email))).await?;
    Ok(DiscoveredServerDto {
        session_url: found.session_url,
        host: found.host,
        via: found.via.to_owned(),
        protocol: found.protocol,
        username: found.username,
        sign_in_profile: found.sign_in_profile.map(SignInProfileDto::from),
        servers: found
            .servers
            .into_iter()
            .map(|s| FoundServerDto {
                role: s.role,
                host: s.host,
                port: s.port,
                security: s.security,
            })
            .collect(),
    })
}

#[tauri::command]
pub async fn add_account(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    server: String,
    username: String,
    password: String,
) -> Result<AccountDto, FailureDto> {
    let app_for_permission = Arc::clone(&app);
    let app = Arc::clone(&app);
    let account = blocking_checked(move || {
        block_on(mail::add_account_checked(
            &app, &server, &username, &password,
        ))
    })
    .await?;
    push.watch(account.id);
    crate::notify::ask_permission_if_wanted(&app_for_permission);
    crate::windows::notify(&handle, "accounts");
    Ok(AccountDto::from(account))
}

/// The servers of an IMAP account, as the account form's Advanced part
/// gives them. `security` is `"tls"` (implicit TLS) or `"starttls"`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ImapServersDto {
    imap_host: String,
    imap_port: u16,
    imap_security: String,
    smtp_host: String,
    smtp_port: u16,
    smtp_security: String,
}

fn security(value: &str) -> Result<nomailer_backend_imap::Security, String> {
    match value {
        "tls" => Ok(nomailer_backend_imap::Security::Tls),
        "starttls" => Ok(nomailer_backend_imap::Security::StartTls),
        _ => Err("Choose SSL/TLS or STARTTLS for each server.".into()),
    }
}

/// The account address for the form's fields, checked the way a stored
/// address is read back.
fn imap_address(
    servers: &ImapServersDto,
    email: &str,
) -> Result<nomailer_backend_imap::AccountAddress, String> {
    use nomailer_backend_imap::{AccountAddress, Endpoint};
    let endpoint = |host: &str, port: u16, s: &str| -> Result<Endpoint, String> {
        Ok(Endpoint {
            host: host.trim().to_owned(),
            port,
            security: security(s)?,
        })
    };
    let address = AccountAddress {
        imap: endpoint(
            &servers.imap_host,
            servers.imap_port,
            &servers.imap_security,
        )?,
        smtp: endpoint(
            &servers.smtp_host,
            servers.smtp_port,
            &servers.smtp_security,
        )?,
        address: email.trim().to_owned(),
    };
    AccountAddress::parse(&address.to_url()).map_err(|e| format!("Check the server settings: {e}."))
}

/// Checks an IMAP account with its IMAP and SMTP servers, then stores it.
#[tauri::command]
pub async fn add_imap_account(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    servers: ImapServersDto,
    email: String,
    username: String,
    password: String,
) -> Result<AccountDto, FailureDto> {
    let address = imap_address(&servers, &email)?;
    let username = if username.trim().is_empty() {
        email.trim().to_owned()
    } else {
        username.trim().to_owned()
    };
    let app_for_permission = Arc::clone(&app);
    let app = Arc::clone(&app);
    let account = blocking_checked(move || {
        block_on(mail::add_imap_account_checked(
            &app, address, &username, &password,
        ))
    })
    .await?;
    push.watch(account.id);
    crate::notify::ask_permission_if_wanted(&app_for_permission);
    crate::windows::notify(&handle, "accounts");
    Ok(AccountDto::from(account))
}

/// What an OAuth sign-in step answers (card ux-62, D84): `ok`, or the
/// problem the dialog shows.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct OAuthStepDto {
    ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    signed_in_as: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    account: Option<AccountDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    problem: Option<crate::oauth_sign_in::Problem>,
}

impl OAuthStepDto {
    fn problem(problem: crate::oauth_sign_in::Problem) -> Self {
        Self {
            ok: false,
            signed_in_as: None,
            account: None,
            problem: Some(problem),
        }
    }
}

/// Starts a Microsoft sign-in in the browser (card ux-62, D84); a running
/// one ends first. Fails when no page could be opened.
#[tauri::command]
pub async fn start_oauth_sign_in(
    app: AppState<'_>,
    target: crate::oauth_sign_in::Target,
) -> Result<(), FailureDto> {
    crate::oauth_sign_in::start(&app, target)
        .await
        .map_err(oauth_failure)
}

/// Opens the running sign-in's page again.
#[tauri::command]
pub async fn reopen_oauth_sign_in(app: AppState<'_>) -> Result<(), FailureDto> {
    crate::oauth_sign_in::reopen(&app)
        .await
        .map_err(oauth_failure)
}

fn oauth_failure(problem: crate::oauth_sign_in::Problem) -> FailureDto {
    use crate::oauth_sign_in::Problem;
    FailureDto::from(match problem {
        Problem::NotConfigured => "This build of NoMailer cannot sign in to Microsoft.".to_owned(),
        Problem::Network => {
            "NoMailer could not wait for the browser on this computer. Try again.".to_owned()
        }
        Problem::Other { message } => message,
        _ => "The sign-in could not start. Try again.".to_owned(),
    })
}

/// Ends the running sign-in and forgets what it received.
#[tauri::command]
pub async fn cancel_oauth_sign_in(app: AppState<'_>) -> Result<(), String> {
    crate::oauth_sign_in::cancel(&app).await;
    Ok(())
}

/// Waits for the browser (at most five minutes) and redeems the code.
#[tauri::command]
pub async fn wait_oauth_sign_in(app: AppState<'_>) -> Result<OAuthStepDto, String> {
    let app = Arc::clone(&app);
    Ok(match crate::oauth_sign_in::wait(&app).await {
        Ok(signed_in_as) => OAuthStepDto {
            ok: true,
            signed_in_as: Some(signed_in_as),
            account: None,
            problem: None,
        },
        Err(problem) => OAuthStepDto::problem(problem),
    })
}

/// Checks the mailbox with the token and adds the account, or stores the
/// new sign-in of an existing one.
#[tauri::command]
pub async fn finish_oauth_sign_in(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    options: crate::oauth_sign_in::FinishOptions,
) -> Result<OAuthStepDto, String> {
    use crate::oauth_sign_in::Finished;
    let app_for_permission = Arc::clone(&app);
    let app = Arc::clone(&app);
    let finished = blocking(move || {
        let result = block_on(crate::oauth_sign_in::finish(&app, &options));
        Ok(result.map(|f| match f {
            Finished::Added(account) => (account.id, Some(account_dto(&app, account))),
            Finished::SignedInAgain(id) => (id, None),
        }))
    })
    .await?;
    Ok(match finished {
        Ok((id, account)) => {
            if account.is_some() {
                push.watch(id);
                crate::notify::ask_permission_if_wanted(&app_for_permission);
            } else {
                push.enable(id);
            }
            crate::windows::notify(&handle, "accounts");
            OAuthStepDto {
                ok: true,
                signed_in_as: None,
                account,
                problem: None,
            }
        }
        Err(problem) => OAuthStepDto::problem(problem),
    })
}

/// The DTO of a stored account with its local settings.
fn account_dto(app: &App, account: nomailer_core::model::Account) -> AccountDto {
    let sending_off = app.settings.get().sending_off.contains(&account.id.0);
    let mut dto = AccountDto::from(account);
    dto.sending_off = sending_off;
    dto
}

/// Replaces the stored password of an account once its servers accept the
/// new one (card ux-05). The password is never logged.
#[tauri::command]
pub async fn update_password(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    account_id: i64,
    password: String,
) -> Result<(), FailureDto> {
    let app = Arc::clone(&app);
    let id = AccountId(account_id);
    blocking_checked(move || block_on(mail::update_password(&app, id, &password))).await?;
    push.enable(id);
    crate::windows::notify(&handle, "accounts");
    Ok(())
}

/// The account's connection settings for the "Change account settings"
/// form (card ux-41, D51), split into fields by the shell. Never the
/// password.
#[tauri::command]
pub fn account_settings(
    app: AppState<'_>,
    account_id: i64,
) -> Result<crate::account_settings::FormDto, String> {
    crate::account_settings::form(&app, AccountId(account_id))
}

/// Signs in with the form's settings and checks whether they reach the
/// same mailbox (card ux-41). An empty or missing password tests with the
/// stored one. Writes nothing; the password is never logged.
#[tauri::command]
pub async fn test_account_settings(
    app: AppState<'_>,
    account_id: i64,
    settings: crate::account_settings::ConnectionSettings,
    password: Option<String>,
) -> Result<crate::account_settings::TestReport, FailureDto> {
    let app = Arc::clone(&app);
    blocking_checked(move || {
        block_on(crate::account_settings::test(
            &app,
            AccountId(account_id),
            &settings,
            password.as_deref(),
        ))
    })
    .await
}

/// Repair (card ux-41, slice 2): looks up the settings the account's email
/// domain publishes, without credentials, while signing in with the current
/// settings, and compares the two. Writes nothing.
#[tauri::command]
pub async fn repair_account(
    app: AppState<'_>,
    account_id: i64,
) -> Result<crate::account_settings::RepairReport, FailureDto> {
    let app = Arc::clone(&app);
    blocking_checked(move || block_on(crate::account_settings::repair(&app, AccountId(account_id))))
        .await
}

/// Tests the form's settings again and saves them when they reach the same
/// mailbox (card ux-41, slice 1); then reconnects: push restarts, waiting
/// changes are retried and a sync starts. Nothing is downloaded again.
#[tauri::command]
pub async fn change_account_settings(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    account_id: i64,
    settings: crate::account_settings::ConnectionSettings,
    password: Option<String>,
    choices: Option<crate::account_settings::SaveChoices>,
) -> Result<crate::account_settings::SaveOutcome, FailureDto> {
    let app = Arc::clone(&app);
    let id = AccountId(account_id);
    let saving = Arc::clone(&app);
    let linked_of = |app: &App| -> Vec<AccountId> {
        app.store
            .accounts()
            .unwrap_or_default()
            .into_iter()
            .filter(|a| a.parent == Some(id))
            .map(|a| a.id)
            .collect()
    };
    let linked_before = linked_of(&app);
    let choices = choices.unwrap_or_default();
    let outcome = blocking_checked(move || {
        block_on(crate::account_settings::save(
            &saving,
            id,
            &settings,
            password.as_deref(),
            &choices,
        ))
    })
    .await?;
    if outcome.saved {
        // Push reads the account's settings when it connects: restart it
        // for the account and the accounts reached through it. A switch to
        // a moved mailbox removed the linked accounts (card ux-41).
        let linked = linked_of(&app);
        for gone in linked_before.iter().filter(|a| !linked.contains(a)) {
            push.unwatch(*gone);
        }
        for each in std::iter::once(id).chain(linked) {
            push.unwatch(each);
            push.watch(each);
        }
        let _ = nomailer_core::queue::retry_after_sign_in(
            &app.store,
            &crate::platform::SystemClock,
            id,
        );
        app.wake_queue();
        let syncing = Arc::clone(&app);
        // The result reaches the UI through the account list and the next
        // sync it runs; a failure here is logged by the sync.
        tauri::async_runtime::spawn_blocking(move || {
            let _ = block_on(mail::sync(&syncing, id));
        });
        crate::windows::notify(&handle, "accounts");
    }
    Ok(outcome)
}

/// Uploads a folder on this computer into a server folder of the same
/// account with the import job (card ux-41, D51, slice 5); returns the
/// job's id. Progress arrives as `import-progress`.
#[tauri::command]
pub async fn upload_local_folder(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    imports: State<'_, Arc<crate::import::Imports>>,
    account_id: i64,
    folder_id: i64,
    target_id: i64,
    keep_copy: bool,
) -> Result<i64, String> {
    let (app, imports) = (Arc::clone(&app), Arc::clone(&imports));
    blocking(move || {
        crate::upload::start(
            &app,
            &imports,
            &handle,
            AccountId(account_id),
            &crate::upload::Source::Folder(MailboxId(folder_id)),
            MailboxId(target_id),
            keep_copy,
        )
    })
    .await
}

/// Copies a folder (with its subfolders when asked) into another of the
/// user's own accounts, under `target_parent_id` or at its top level, with
/// the import job (card ux-61, D66); returns the job's id. Progress arrives
/// as `import-progress`.
#[tauri::command]
pub async fn copy_folder_to_account(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    imports: State<'_, Arc<crate::import::Imports>>,
    folder_id: i64,
    include_subfolders: bool,
    target_account_id: i64,
    target_parent_id: Option<i64>,
) -> Result<i64, String> {
    let (app, imports) = (Arc::clone(&app), Arc::clone(&imports));
    blocking(move || {
        crate::copy::start(
            &app,
            &imports,
            &handle,
            MailboxId(folder_id),
            include_subfolders,
            AccountId(target_account_id),
            target_parent_id.map(MailboxId),
        )
    })
    .await
}

/// Uploads chosen local messages (dragged onto a server folder) with the
/// import job (card ux-41, D51, slice 5); returns the job's id.
#[tauri::command]
pub async fn upload_local_emails(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    imports: State<'_, Arc<crate::import::Imports>>,
    account_id: i64,
    email_ids: Vec<i64>,
    target_id: i64,
    keep_copy: bool,
) -> Result<i64, String> {
    let (app, imports) = (Arc::clone(&app), Arc::clone(&imports));
    blocking(move || {
        crate::upload::start(
            &app,
            &imports,
            &handle,
            AccountId(account_id),
            &crate::upload::Source::Emails(email_ids.into_iter().map(EmailId).collect()),
            MailboxId(target_id),
            keep_copy,
        )
    })
    .await
}

/// The account's mail on this computer, its duplicates on the server and
/// the changes a switch held (card ux-41, D51).
#[tauri::command]
pub async fn local_mail_status(
    app: AppState<'_>,
    account_id: i64,
) -> Result<crate::upload::LocalStatus, String> {
    let app = Arc::clone(&app);
    blocking(move || crate::upload::status(&app, AccountId(account_id))).await
}

/// Deletes the local copies of messages the server also holds, after the
/// user confirmed the count (card ux-41, D51, "Duplicates").
#[tauri::command]
pub async fn remove_local_duplicates(app: AppState<'_>, account_id: i64) -> Result<u32, String> {
    let app = Arc::clone(&app);
    blocking(move || crate::upload::remove_duplicates(&app, AccountId(account_id))).await
}

/// Forgets the held changes whose message never reached the new server.
#[tauri::command]
pub async fn dismiss_dropped_changes(app: AppState<'_>, account_id: i64) -> Result<(), String> {
    let app = Arc::clone(&app);
    blocking(move || crate::upload::dismiss_dropped(&app, AccountId(account_id))).await
}

/// The servers of a POP3 account, as the account form's Advanced part gives
/// them, and whether messages stay on the server after they are downloaded
/// (`leave_days` then limits for how long when it is not zero).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pop3ServersDto {
    pop_host: String,
    pop_port: u16,
    pop_security: String,
    smtp_host: String,
    smtp_port: u16,
    smtp_security: String,
    leave_on_server: bool,
    leave_days: u32,
}

/// The POP3 account address for the form's fields, checked the way a stored
/// address is read back.
fn pop3_address(
    servers: &Pop3ServersDto,
    email: &str,
) -> Result<nomailer_backend_pop3::Pop3Address, String> {
    use nomailer_backend_imap::Endpoint;
    use nomailer_backend_pop3::{Leave, Pop3Address};
    let endpoint = |host: &str, port: u16, s: &str| -> Result<Endpoint, String> {
        Ok(Endpoint {
            host: host.trim().to_owned(),
            port,
            security: security(s)?,
        })
    };
    let leave = match (servers.leave_on_server, servers.leave_days) {
        (false, _) => Leave::No,
        (true, 0) => Leave::Forever,
        (true, days) => Leave::Days(days),
    };
    let address = Pop3Address {
        pop: endpoint(&servers.pop_host, servers.pop_port, &servers.pop_security)?,
        smtp: endpoint(
            &servers.smtp_host,
            servers.smtp_port,
            &servers.smtp_security,
        )?,
        address: email.trim().to_owned(),
        leave,
    };
    Pop3Address::parse(&address.to_url()).map_err(|e| format!("Check the server settings: {e}."))
}

/// Checks a POP3 account with its POP3 and SMTP servers, then stores it.
#[tauri::command]
pub async fn add_pop3_account(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    servers: Pop3ServersDto,
    email: String,
    username: String,
    password: String,
) -> Result<AccountDto, FailureDto> {
    let address = pop3_address(&servers, &email)?;
    let username = if username.trim().is_empty() {
        email.trim().to_owned()
    } else {
        username.trim().to_owned()
    };
    let app_for_permission = Arc::clone(&app);
    let app = Arc::clone(&app);
    let account = blocking_checked(move || {
        block_on(mail::add_pop3_account_checked(
            &app, address, &username, &password,
        ))
    })
    .await?;
    push.watch(account.id);
    crate::notify::ask_permission_if_wanted(&app_for_permission);
    crate::windows::notify(&handle, "accounts");
    Ok(AccountDto::from(account))
}

#[tauri::command]
pub async fn remove_account(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    account_id: i64,
) -> Result<(), String> {
    // The default before the removal: when it is the account removed, the
    // next one in the list takes its place (card ux-65).
    let accounts = app.store.accounts().map_err(|e| store_error(&e))?;
    let senders: Vec<i64> = accounts
        .iter()
        .filter(|a| crate::subscription::provides_mail(&a.session_url))
        .map(|a| a.id.0)
        .collect();
    let was_default =
        effective_default(app.settings.get().default_account, &senders) == Some(account_id);
    let order: Vec<i64> = app
        .store
        .account_order()
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|id| id.0)
        .collect();
    let app = Arc::clone(&app);
    let removed = Arc::clone(&app);
    blocking(move || block_on(mail::remove_account(&removed, AccountId(account_id)))).await?;
    if was_default {
        let next = default_after_removal(&order, &senders, account_id);
        app.settings.update(|s| s.default_account = next)?;
    }
    push.unwatch(AccountId(account_id));
    crate::windows::notify(&handle, "accounts");
    Ok(())
}

#[tauri::command]
pub fn get_notifications(app: AppState<'_>) -> bool {
    app.settings.notifications()
}

#[tauri::command]
pub fn set_notifications(app: AppState<'_>, enabled: bool) -> Result<(), String> {
    app.settings.set_notifications(enabled)?;
    if enabled {
        crate::notify::ask_permission_if_wanted(&app);
    }
    Ok(())
}

#[tauri::command]
pub fn list_mailboxes(app: AppState<'_>, account_id: i64) -> Result<Vec<MailboxDto>, String> {
    let mailboxes = app
        .store
        .mailboxes(AccountId(account_id))
        .map_err(|e| store_error(&e))?;
    // The UI reads the folders again after every change of read state, so
    // this keeps the Dock count in step.
    crate::notify::refresh_badge(&app);
    let counts: HashMap<MailboxId, u32> = if mail::backfills(&app, AccountId(account_id)) {
        app.store
            .mailbox_stored_counts(AccountId(account_id))
            .map_err(|e| store_error(&e))?
            .into_iter()
            .collect()
    } else {
        HashMap::new()
    };
    let backfills = mail::backfills(&app, AccountId(account_id));
    // The UI sees local ids only; parents are given by local id too.
    let local: HashMap<_, _> = mailboxes
        .iter()
        .map(|m| (m.remote_id.clone(), m.id.0))
        .collect();
    Ok(mailboxes
        .into_iter()
        .map(|m| MailboxDto {
            id: m.id.0,
            parent_id: m.parent.as_ref().and_then(|p| local.get(p).copied()),
            name: m.name,
            role: m.role.map(role_name),
            total: m.total,
            unread: m.unread,
            list_complete: m.list_complete,
            read_only: nomailer_core::share::mailbox_read_only(m.access.as_ref()),
            // `mayShare` is reported only by servers with JMAP Mail Sharing.
            can_share: m
                .access
                .as_ref()
                .is_some_and(|a| a.rights.contains(nomailer_core::share::mailbox::SHARE))
                && !m.remote_id.0.starts_with("local:"),
            rights: m.access.map(|a| a.rights.into_iter().collect()),
            backfill: (backfills && !m.local).then(|| BackfillDto {
                stored: counts.get(&m.id).copied().unwrap_or(0),
                done: m.backfill_done,
            }),
            local: m.local,
        })
        .collect())
}

/// The folder the user has open, which the header backfill takes first
/// (D49); `None` when the list shows something else.
#[tauri::command]
pub fn focus_mailbox(mailbox_id: Option<i64>, at_end: Option<bool>) {
    crate::backfill::focus(mailbox_id.map(MailboxId), at_end.unwrap_or(false));
}

/// An account's offline mail: the body window and storage limit, what is
/// downloaded, and how the background work stands (card ux-36, D49).
#[tauri::command]
pub fn offline_mail(
    app: AppState<'_>,
    account_id: i64,
    detail: Option<bool>,
) -> Result<crate::backfill::OfflineMailDto, String> {
    crate::backfill::offline_mail(&app, AccountId(account_id), detail.unwrap_or(false))
}

/// Sets an account's body window (months, 0 for all mail) and storage limit
/// (MiB, `None` for no limit). A linked account's parent is changed, and the
/// background work starts again (D49, "Changing the settings").
#[tauri::command]
pub fn set_body_policy(
    app: AppState<'_>,
    account_id: i64,
    window_months: u32,
    cache_mb: Option<u64>,
) -> Result<(), String> {
    if ![0, 1, 3, 6, 12].contains(&window_months) {
        return Err("Choose one of the listed periods.".into());
    }
    let cache_mb = cache_mb.unwrap_or(crate::backfill::NO_LIMIT_MB);
    if cache_mb == 0 || cache_mb > crate::backfill::NO_LIMIT_MB {
        return Err("Choose one of the listed limits.".into());
    }
    app.store
        .set_body_policy(AccountId(account_id), window_months, cache_mb)
        .map_err(|e| store_error(&e))?;
    crate::backfill::policy_changed();
    Ok(())
}

/// Sets how fast an account's background work downloads: `fast`,
/// `standard` or `slow` (card perf-07, D109). A linked account's parent is
/// changed; the next background step uses it.
#[tauri::command]
pub fn set_download_speed(app: AppState<'_>, account_id: i64, speed: String) -> Result<(), String> {
    let speed = nomailer_core::model::DownloadSpeed::parse(&speed)
        .ok_or_else(|| "Choose one of the listed speeds.".to_string())?;
    app.store
        .set_download_speed(AccountId(account_id), speed)
        .map_err(|e| store_error(&e))?;
    crate::backfill::policy_changed();
    Ok(())
}

#[tauri::command]
pub fn list_emails(
    app: AppState<'_>,
    mailbox_id: i64,
    offset: u32,
    limit: u32,
    sort: Option<ListSortDto>,
) -> Result<Vec<EmailRowDto>, String> {
    let held = held_in(sort.as_ref());
    let sort = ListSort {
        held: &held,
        ..sort.map(ListSort::from).unwrap_or_default()
    };
    Ok(app
        .store
        .emails_in_mailbox(MailboxId(mailbox_id), sort, offset, limit.min(500))
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(EmailRowDto::from)
        .collect())
}

#[tauri::command]
pub fn list_conversations(
    app: AppState<'_>,
    mailbox_id: i64,
    offset: u32,
    limit: u32,
    read: Option<String>,
    sort: Option<ListSortDto>,
) -> Result<Vec<EmailRowDto>, String> {
    let held = held_in(sort.as_ref());
    let sort = ListSort {
        held: &held,
        ..conversation_sort(read, sort)
    };
    Ok(app
        .store
        .conversations_sorted(MailboxId(mailbox_id), sort, offset, limit.min(500))
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(EmailRowDto::from)
        .collect())
}

/// The order of a conversation list (card ux-19, D69): the list's sort
/// object, newest first without one, with the `read` argument taking the
/// place of its read filter when given.
fn conversation_sort(read: Option<String>, sort: Option<ListSortDto>) -> ListSort<'static> {
    let mut sort = sort.map(ListSort::from).unwrap_or_default();
    if read.is_some() {
        sort.read = read_filter(read.as_deref());
    }
    sort
}

/// The emails a list's sort object holds (card ux-132).
fn held_in(sort: Option<&ListSortDto>) -> Vec<EmailId> {
    email_ids(sort.map_or(&[], |s| s.held.as_slice()))
}

/// The unified view a UI name stands for (card ux-38, D50).
fn unified_view(name: &str) -> Result<UnifiedView, String> {
    match name {
        "inboxes" => Ok(UnifiedView::AllInboxes),
        "unread" => Ok(UnifiedView::Unread),
        "flagged" => Ok(UnifiedView::Flagged),
        _ => Err(format!("There is no view called {name}.")),
    }
}

/// A page of a unified view over the given accounts (card ux-38, D50).
#[tauri::command]
pub fn list_view_emails(
    app: AppState<'_>,
    view: String,
    account_ids: Vec<i64>,
    offset: u32,
    limit: u32,
    sort: Option<ListSortDto>,
) -> Result<Vec<EmailRowDto>, String> {
    let held = held_in(sort.as_ref());
    let sort = ListSort {
        held: &held,
        ..sort.map(ListSort::from).unwrap_or_default()
    };
    let accounts: Vec<AccountId> = account_ids.into_iter().map(AccountId).collect();
    Ok(app
        .store
        .emails_in_view(
            unified_view(&view)?,
            &accounts,
            sort,
            offset,
            limit.min(500),
        )
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|r| EmailRowDto {
            account_id: Some(r.account.0),
            mailbox_ids: r.mailboxes.iter().map(|m| m.0).collect(),
            ..EmailRowDto::from(r.email)
        })
        .collect())
}

/// A page of All Inboxes over the given accounts as conversations.
#[tauri::command]
pub fn list_view_conversations(
    app: AppState<'_>,
    account_ids: Vec<i64>,
    offset: u32,
    limit: u32,
    read: Option<String>,
    sort: Option<ListSortDto>,
) -> Result<Vec<EmailRowDto>, String> {
    let held = held_in(sort.as_ref());
    let sort = ListSort {
        held: &held,
        ..conversation_sort(read, sort)
    };
    let accounts: Vec<AccountId> = account_ids.into_iter().map(AccountId).collect();
    Ok(nomailer_core::unified::conversations_in_all_inboxes(
        &app.store,
        &accounts,
        sort,
        offset,
        limit.min(500),
    )
    .map_err(|e| store_error(&e))?
    .into_iter()
    .map(|r| EmailRowDto {
        account_id: Some(r.account.0),
        ..EmailRowDto::from(r.conversation)
    })
    .collect())
}

#[tauri::command]
pub fn list_conversation(app: AppState<'_>, email_id: i64) -> Result<Vec<EmailRowDto>, String> {
    Ok(rows(
        app.store
            .conversation_of(EmailId(email_id))
            .map_err(|e| store_error(&e))?,
    ))
}

/// A failure with its kind, as the bridge rejects with it (card ux-05).
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FailureDto {
    kind: &'static str,
    message: String,
    /// The server that refused, for accounts with two: `"incoming"` or
    /// `"outgoing"` (card p5-12).
    #[serde(skip_serializing_if = "Option::is_none")]
    server: Option<&'static str>,
    /// What the server said about a refused sign-in, as plain text
    /// (card p5-12).
    #[serde(skip_serializing_if = "Option::is_none")]
    server_says: Option<String>,
}

impl From<mail::Failure> for FailureDto {
    fn from(f: mail::Failure) -> Self {
        Self {
            kind: f.kind.as_str(),
            message: f.message,
            server: f.server,
            server_says: f.server_says,
        }
    }
}

impl From<String> for FailureDto {
    fn from(message: String) -> Self {
        mail::Failure::other(message).into()
    }
}

/// [`blocking`] for work that fails with a kind.
pub(crate) async fn blocking_checked<T: Send + 'static>(
    work: impl FnOnce() -> Result<T, mail::Failure> + Send + 'static,
) -> Result<T, FailureDto> {
    tauri::async_runtime::spawn_blocking(work)
        .await
        .map_err(|_| FailureDto::from("NoMailer hit an internal error; try again.".to_owned()))?
        .map_err(FailureDto::from)
}

/// Syncs an account. `all` runs every side step too (Sync, F9, start-up;
/// card p2-35, D79); otherwise they run when due.
#[tauri::command]
pub async fn sync_account(
    app: AppState<'_>,
    push: PushState<'_>,
    account_id: i64,
    all: Option<bool>,
) -> Result<SyncReportDto, FailureDto> {
    let app = Arc::clone(&app);
    let all = all.unwrap_or(true);
    let report = blocking_checked(move || {
        let report = block_on(mail::sync_checked(&app, AccountId(account_id), all))?;
        mail::wake_account(&app, AccountId(account_id));
        // Bodies are prefetched by the background thread, which the sync
        // woke (card ux-35, D49).
        Ok(report)
    })
    .await?;
    // The credentials work, so push may run again if it was stopped.
    push.enable(AccountId(account_id));
    Ok(SyncReportDto {
        full: report.full,
        stored: report.stored,
        removed: report.removed,
    })
}

/// Whether opening the account should sync it (card p2-34): not while its
/// push stream is open, nor within a minute of a successful sync.
#[tauri::command]
pub fn sync_due(account_id: i64) -> bool {
    crate::freshness::sync_due(AccountId(account_id))
}

/// The reading pane's view of a rendered message, with the policy and the
/// decision taken for its remote images.
pub(crate) fn message_dto(shown: mail::Shown, remote_policy: &'static str) -> MessageDto {
    use crate::config::ImageDecision;
    let mail::Shown {
        message: m,
        images,
        trust,
    } = shown;
    let trust_domain = m
        .from
        .first()
        .and_then(|a| crate::config::domain_of(&a.email))
        .filter(|d| !nomailer_core::message::is_public_mail_domain(d));
    MessageDto {
        remote_policy,
        images: match images {
            ImageDecision::Allowed => "allowed",
            ImageDecision::Blocked => "blocked",
            ImageDecision::Junk => "junk",
        },
        trust,
        trust_domain,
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
            .and_then(|u| u.action(true))
            .map(|a| crate::unsubscribe::UnsubscribeDto::of(&a)),
    }
}

#[tauri::command]
pub async fn load_message(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    show_images: Option<bool>,
    text_links: Option<bool>,
) -> Result<MessageDto, String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let app = Arc::clone(&app);
    let show_now = show_images.unwrap_or(false);
    let remote_policy = app.settings.get().remote_images.name();
    let text_links = text_links.unwrap_or(false);
    let shown = blocking(move || {
        block_on(mail::load_message_shown(
            &app,
            EmailId(email_id),
            show_now,
            text_links,
        ))
    })
    .await?;
    Ok(message_dto(shown, remote_policy))
}

/// The Unsubscribe the reader confirmed (card ux-59): `kind` (`oneClick`,
/// `mail` or `page`) and `domain` are what the confirmation named. The
/// target is read again from the stored message.
#[tauri::command]
pub async fn unsubscribe(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    kind: String,
    domain: String,
) -> Result<(), String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let app = Arc::clone(&app);
    crate::unsubscribe::run(&app, EmailId(email_id), &kind, &domain).await
}

/// Saves attachment `index` of a message where the user chooses, or, with
/// `open`, writes it to a private temporary folder and opens it with the
/// system's default application. Returns the file name used, or `None` when
/// the user cancelled the dialog.
#[tauri::command]
pub async fn save_attachment(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    index: usize,
    open: bool,
) -> Result<Option<String>, String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let app = Arc::clone(&app);
    blocking(move || {
        let raw = block_on(mail::raw(&app, EmailId(email_id)))?;
        crate::files::save_or_open(&raw, index, open)
    })
    .await
}

/// One attachment that "Save all" could not write (card ux-26).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NotSavedDto {
    name: String,
    reason: String,
}

/// The outcome of "Save all" (card ux-26): the folder's name (never its
/// path), how many files were written and which were not.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveAllDto {
    folder: Option<String>,
    saved: usize,
    failed: Vec<NotSavedDto>,
}

/// Saves the attachments `indexes` of a message into a folder the user
/// chooses (card ux-26). Returns `None` when the dialog was cancelled.
#[tauri::command]
pub async fn save_all_attachments(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    indexes: Vec<usize>,
) -> Result<Option<SaveAllDto>, String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let app = Arc::clone(&app);
    blocking(move || {
        let chosen = crate::files::save_all_in_chosen_folder(
            || block_on(mail::raw(&app, EmailId(email_id))),
            &indexes,
        )?;
        Ok(chosen.map(|(folder, done)| SaveAllDto {
            folder: Some(folder),
            saved: done.saved.len(),
            failed: done
                .failed
                .into_iter()
                .map(|f| NotSavedDto {
                    name: f.name,
                    reason: f.reason,
                })
                .collect(),
        }))
    })
    .await
}

// ---- composing (slice 2) --------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IdentityDto {
    id: i64,
    name: Option<String>,
    email: String,
    /// Sanitized HTML; empty for none.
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
    /// The remote pictures of the original may be loaded in the composer
    /// (card ux-134, D115); otherwise it shows a box in their place.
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
    /// did not fit the account's limit (card ux-92).
    notice: Option<String>,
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

impl DraftDto {
    /// `pictures`: the original's remote pictures may be loaded
    /// ([`mail::draft_pictures_allowed`]).
    fn new(d: Draft, pictures: bool) -> Self {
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
            quote_editable: d.quote.as_ref().map(|q| sanitize_for_editor(&q.html)),
            quote: d.quote.map(|q| quote_document(&q.html, pictures)),
            show_remote_pictures: pictures,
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
    /// Missing keeps none asked for, as before card p4-14.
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
    /// "Edit original" moved the quote into the body (card ux-91, D89):
    /// the save removes it. Absent keeps it.
    #[serde(default)]
    drop_quote: bool,
}

/// An address the composer sends back.
#[derive(Deserialize)]
pub struct AddressInputDto {
    name: Option<String>,
    email: String,
}

impl DraftFieldsDto {
    fn content(self) -> Result<DraftContent, String> {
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
    /// Seconds since the Unix epoch; set while a send waits for its time.
    send_at: Option<i64>,
    /// The server holds the message until `send_at`.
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
    /// `ok`, `near` or `full`.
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

fn draft_dto(app: &App, id: DraftId) -> Result<DraftDto, String> {
    let draft = app
        .store
        .draft(id)
        .map_err(|e| store_error(&e))?
        .ok_or("The draft no longer exists.")?;
    let pictures = mail::draft_pictures_allowed(&app.store, &app.settings.get(), &draft)
        .map_err(|e| store_error(&e))?;
    Ok(DraftDto::new(draft, pictures))
}

#[tauri::command]
pub fn list_identities(app: AppState<'_>, account_id: i64) -> Result<Vec<IdentityDto>, String> {
    Ok(app
        .store
        .identities(AccountId(account_id))
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|i| IdentityDto {
            id: i.id.0,
            name: i.name,
            email: i.email,
            html_signature: i.html_signature,
            reply_signature: i.reply_signature.map(Into::into),
        })
        .collect())
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SignatureStateDto {
    /// Identities whose signature save is waiting for the server.
    pending: Vec<i64>,
    /// Why the last save was refused.
    error: Option<String>,
}

#[tauri::command]
pub fn get_signature_state(
    app: AppState<'_>,
    account_id: i64,
) -> Result<SignatureStateDto, String> {
    let view = queue::signatures(&app.store, AccountId(account_id)).map_err(|e| queue_error(&e))?;
    Ok(SignatureStateDto {
        pending: view.pending.into_iter().map(|i| i.0).collect(),
        error: view.error,
    })
}

#[tauri::command]
pub fn set_signature(
    app: AppState<'_>,
    account_id: i64,
    identity_id: i64,
    html: String,
    reply: Option<ReplySignatureDto>,
) -> Result<(), String> {
    let reply = reply.map(ReplySignatureDto::into_core).transpose()?;
    let result = queue::save_signature(
        &app.store,
        &SystemClock,
        AccountId(account_id),
        IdentityId(identity_id),
        &html,
        reply.as_ref(),
    );
    queued(&app, result)
}

#[tauri::command]
pub fn dismiss_signature_failure(app: AppState<'_>, account_id: i64) -> Result<(), String> {
    queue::dismiss_signature_failure(&app.store, AccountId(account_id)).map_err(|e| queue_error(&e))
}

#[tauri::command]
pub fn create_draft(app: AppState<'_>, account_id: i64) -> Result<DraftDto, String> {
    let id = queue::create_draft(&app.store, &OsRandom, &SystemClock, AccountId(account_id))
        .map_err(|e| queue_error(&e))?;
    draft_dto(&app, id)
}

/// A new message from the `mailto:` address of a clicked link (card ux-141,
/// D119), from the account of the message `email_id`, or from `account_id`
/// for an opened file. A message window can name only its own message.
#[tauri::command]
pub fn create_address_draft(
    webview: tauri::Webview,
    app: AppState<'_>,
    address: String,
    email_id: Option<i64>,
    account_id: Option<i64>,
) -> Result<DraftDto, String> {
    crate::windows::own_message(webview.label(), email_id.unwrap_or_default())?;
    let place = match (email_id, account_id) {
        (Some(email), _) => queue::AddressIn::Email(EmailId(email)),
        (None, Some(account)) => queue::AddressIn::File(AccountId(account)),
        (None, None) => return Err("There is no account to write from.".into()),
    };
    let id = queue::create_address_draft(&app.store, &OsRandom, &SystemClock, place, &address)
        .map_err(|e| queue_error(&e))?;
    draft_dto(&app, id)
}

#[tauri::command]
pub async fn create_reply(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    mode: String,
) -> Result<DraftDto, String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let mode = match mode.as_str() {
        "reply" => ReplyMode::Reply,
        "replyAll" => ReplyMode::ReplyAll,
        "forward" => ReplyMode::Forward,
        "forwardAttachment" => ReplyMode::ForwardAttachment,
        _ => return Err("Unknown reply mode.".into()),
    };
    let app = Arc::clone(&app);
    blocking(move || {
        let made = block_on(mail::create_reply(&app, EmailId(email_id), mode))?;
        let mut dto = draft_dto(&app, made.draft)?;
        dto.notice = made.notice;
        Ok(dto)
    })
    .await
}

#[tauri::command]
pub fn load_draft(app: AppState<'_>, draft_id: i64) -> Result<DraftDto, String> {
    draft_dto(&app, DraftId(draft_id))
}

#[tauri::command]
pub fn save_draft(app: AppState<'_>, draft_id: i64, fields: DraftFieldsDto) -> Result<(), String> {
    let save = if fields.drop_quote {
        queue::save_draft_dropping_quote
    } else {
        queue::save_draft
    };
    save(
        &app.store,
        &SystemClock,
        DraftId(draft_id),
        fields.content()?,
    )
    .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

/// Moves a draft to the account of the identity the user chose (card
/// ux-10) and returns it with its new id.
#[tauri::command]
pub fn move_draft(
    app: AppState<'_>,
    draft_id: i64,
    account_id: i64,
    fields: DraftFieldsDto,
) -> Result<DraftDto, String> {
    drop_quote_if_asked(&app, draft_id, &fields)?;
    let id = queue::move_draft(
        &app.store,
        &OsRandom,
        &SystemClock,
        DraftId(draft_id),
        AccountId(account_id),
        fields.content()?,
    )
    .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    draft_dto(&app, id)
}

#[tauri::command]
pub fn send_draft(
    app: AppState<'_>,
    draft_id: i64,
    fields: DraftFieldsDto,
    send_at: Option<i64>,
) -> Result<(), String> {
    drop_quote_if_asked(&app, draft_id, &fields)?;
    queue::send_draft_at(
        &app.store,
        &SystemClock,
        DraftId(draft_id),
        fields.content()?,
        send_at,
    )
    .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

/// "Edit original" moved the quote into the body (card ux-91, D89): a send
/// or move that comes before the save that drops it must not carry it.
fn drop_quote_if_asked(
    app: &AppState<'_>,
    draft_id: i64,
    fields: &DraftFieldsDto,
) -> Result<(), String> {
    if fields.drop_quote {
        nomailer_core::shell::Store::drop_draft_quote(&app.store, DraftId(draft_id))
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

#[tauri::command]
pub fn discard_draft(app: AppState<'_>, draft_id: i64) -> Result<(), String> {
    queue::discard_draft(&app.store, &SystemClock, DraftId(draft_id))
        .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

#[tauri::command]
pub fn reopen_draft(app: AppState<'_>, draft_id: i64) -> Result<(), String> {
    queue::reopen_draft(&app.store, DraftId(draft_id)).map_err(|e| queue_error(&e))
}

/// Takes back a send that has not happened yet: `"editable"` when the draft
/// can be edited now, `"queued"` when the server holds the message and its
/// cancellation is queued (card p4-13).
#[tauri::command]
pub fn unschedule_draft(app: AppState<'_>, draft_id: i64) -> Result<&'static str, String> {
    let result = queue::unschedule(&app.store, &SystemClock, DraftId(draft_id))
        .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(match result {
        queue::Unscheduled::Editable => "editable",
        queue::Unscheduled::Queued => "queued",
    })
}

/// The longest delay, in seconds, the account's server holds a message for
/// sending later, as the last sync found; `None` when it cannot.
#[tauri::command]
pub fn delayed_send_limit(app: AppState<'_>, account_id: i64) -> Option<u64> {
    app.settings
        .get()
        .delayed_send_limits
        .get(&account_id.to_string())
        .copied()
}

/// The mailbox quota last read from the account's server (card p4-15).
#[tauri::command]
pub fn account_quota(app: AppState<'_>, account_id: i64) -> Result<Option<QuotaStateDto>, String> {
    Ok(QuotaStateDto::from_status(
        app.store
            .quota(AccountId(account_id))
            .map_err(|e| store_error(&e))?,
    ))
}

#[tauri::command]
pub fn retry_draft(app: AppState<'_>, draft_id: i64) -> Result<(), String> {
    queue::retry(&app.store, &SystemClock, DraftId(draft_id)).map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

#[tauri::command]
pub fn draft_for_email(app: AppState<'_>, email_id: i64) -> Result<Option<i64>, String> {
    Ok(app
        .store
        .draft_for_email(EmailId(email_id))
        .map_err(|e| store_error(&e))?
        .map(|d| d.0))
}

#[tauri::command]
pub fn list_outbox(app: AppState<'_>, account_id: i64) -> Result<Vec<OutboxDto>, String> {
    Ok(
        queue::outbox(&app.store, &SystemClock, AccountId(account_id))
            .map_err(|e| queue_error(&e))?
            .into_iter()
            .map(|o| OutboxDto {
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
            })
            .collect(),
    )
}

// ---- changes to emails, search and older pages (slice 3) ----------------------

fn rows(list: Vec<EmailListItem>) -> Vec<EmailRowDto> {
    list.into_iter().map(EmailRowDto::from).collect()
}

/// Runs a queue command and wakes the runner.
fn queued(app: &App, result: Result<(), queue::QueueError>) -> Result<(), String> {
    result.map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

#[tauri::command]
pub fn set_read(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    read: bool,
) -> Result<(), String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let result = queue::set_keyword(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        Keyword::SEEN,
        read,
    );
    queued(&app, result)
}

#[tauri::command]
pub fn set_flagged(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    flagged: bool,
) -> Result<(), String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let result = queue::set_keyword(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        Keyword::FLAGGED,
        flagged,
    );
    queued(&app, result)
}

/// Mutes or unmutes the conversation of an email (card p4-22, D46): the
/// keyword `$muted` on every stored message of it, through the queue.
#[tauri::command]
pub fn mute_conversation(app: AppState<'_>, email_id: i64, muted: bool) -> Result<(), String> {
    let result =
        nomailer_core::mute::set(&app.store, &SystemClock, EmailId(email_id), muted).map(drop);
    queued(&app, result)
}

/// Snoozes an email until `until` (seconds since the Unix epoch) from the
/// folder `mailbox_id` (card ux-56, D61): the keyword with the time, then a
/// move to the Snoozed folder, created when missing, all through the queue.
/// With `conversation`, every message of its conversation in the folder.
#[tauri::command]
pub fn snooze_email(
    app: AppState<'_>,
    email_id: i64,
    mailbox_id: Option<i64>,
    until: i64,
    conversation: bool,
) -> Result<(), String> {
    let email = EmailId(email_id);
    let result = match (conversation, mailbox_id) {
        (true, Some(m)) => nomailer_core::snooze::snooze_conversation(
            &app.store,
            &SystemClock,
            email,
            MailboxId(m),
            until,
        )
        .map(drop),
        _ => nomailer_core::snooze::snooze(
            &app.store,
            &SystemClock,
            email,
            mailbox_id.map(MailboxId),
            until,
        ),
    };
    queued(&app, result)
}

/// Brings a snoozed email back to the Inbox now (card ux-56).
#[tauri::command]
pub fn unsnooze_email(app: AppState<'_>, email_id: i64) -> Result<(), String> {
    let result =
        nomailer_core::snooze::unsnooze(&app.store, &SystemClock, EmailId(email_id)).map(drop);
    queued(&app, result)
}

/// Pins or unpins an email (card ux-56, D61): the keyword `pin:top`, through
/// the queue. With `conversation` and a folder, the conversation in that
/// folder.
#[tauri::command]
pub fn pin_email(
    app: AppState<'_>,
    email_id: i64,
    mailbox_id: Option<i64>,
    pinned: bool,
    conversation: bool,
) -> Result<(), String> {
    let email = EmailId(email_id);
    let result = match (conversation, mailbox_id) {
        (true, Some(m)) => nomailer_core::pin::set_conversation(
            &app.store,
            &SystemClock,
            email,
            MailboxId(m),
            pinned,
        )
        .map(drop),
        _ => nomailer_core::pin::set(&app.store, &SystemClock, email, pinned).map(drop),
    };
    queued(&app, result)
}

/// The decoded bytes of attachment `index` of a stored message, for the
/// preview (card p4-22). Fetches the body when it is not stored yet.
#[tauri::command]
pub async fn attachment_data(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
    index: usize,
) -> Result<tauri::ipc::Response, String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let app = Arc::clone(&app);
    blocking(move || {
        let raw = block_on(mail::raw(&app, EmailId(email_id)))?;
        let (_, bytes) = nomailer_core::attachment::extract(&raw, index)
            .ok_or("The attachment no longer exists.")?;
        Ok(tauri::ipc::Response::new(bytes))
    })
    .await
}

#[tauri::command]
pub fn move_email(
    app: AppState<'_>,
    email_id: i64,
    from_mailbox_id: Option<i64>,
    to_mailbox_id: i64,
) -> Result<(), String> {
    let result = queue::move_email(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        from_mailbox_id.map(MailboxId),
        MailboxId(to_mailbox_id),
    );
    queued(&app, result)
}

/// The read-state filter a UI name stands for (card ux-20, D57): `unread`
/// or `read`; anything else, or none, shows every message.
pub(crate) fn read_filter(name: Option<&str>) -> nomailer_core::model::ReadFilter {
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

/// The order of the message list (card p4-19).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ListSortDto {
    /// `date`, `from`, `subject`, `size` or `flagged`.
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

/// Local ids as the UI sends them.
fn email_ids(ids: &[i64]) -> Vec<EmailId> {
    ids.iter().copied().map(EmailId).collect()
}

/// `held` is left empty: the caller lends it.
impl From<ListSortDto> for ListSort<'_> {
    fn from(s: ListSortDto) -> Self {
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

/// Renames a folder through the queue (card p4-19).
#[tauri::command]
pub fn rename_mailbox(app: AppState<'_>, mailbox_id: i64, name: String) -> Result<(), String> {
    let result =
        housekeeping::rename_mailbox(&app.store, &SystemClock, MailboxId(mailbox_id), &name);
    queued(&app, result)
}

/// Moves a folder under `parent_id`, or to the top level without one.
#[tauri::command]
pub fn move_mailbox(
    app: AppState<'_>,
    mailbox_id: i64,
    parent_id: Option<i64>,
) -> Result<(), String> {
    let result = housekeeping::move_mailbox(
        &app.store,
        &SystemClock,
        MailboxId(mailbox_id),
        parent_id.map(MailboxId),
    );
    queued(&app, result)
}

fn deletion_name(d: housekeeping::FolderDeletion) -> &'static str {
    match d {
        housekeeping::FolderDeletion::ToDeletedItems => "deletedItems",
        housekeeping::FolderDeletion::Permanently => "permanently",
    }
}

/// What deleting the folder would do: `deletedItems` or `permanently`.
#[tauri::command]
pub fn folder_deletion(app: AppState<'_>, mailbox_id: i64) -> Result<&'static str, String> {
    housekeeping::deletion(&app.store, MailboxId(mailbox_id))
        .map(deletion_name)
        .map_err(|e| queue_error(&e))
}

/// Deletes a folder (into Deleted Items, or for good when it is there);
/// returns which. The UI asks first.
#[tauri::command]
pub fn delete_mailbox(app: AppState<'_>, mailbox_id: i64) -> Result<&'static str, String> {
    let copies = server_copies(&app, MailboxId(mailbox_id))?;
    let done =
        housekeeping::delete_mailbox_with(&app.store, &SystemClock, MailboxId(mailbox_id), copies)
            .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(deletion_name(done))
}

#[tauri::command]
pub fn mark_mailbox_read(app: AppState<'_>, mailbox_id: i64) -> Result<(), String> {
    let result = housekeeping::mark_mailbox_read(&app.store, &SystemClock, MailboxId(mailbox_id));
    queued(&app, result)
}

/// Empties Deleted Items or Junk for good. The UI asks first.
#[tauri::command]
pub fn empty_mailbox(app: AppState<'_>, mailbox_id: i64) -> Result<(), String> {
    let copies = server_copies(&app, MailboxId(mailbox_id))?;
    let result =
        housekeeping::empty_mailbox_with(&app.store, &SystemClock, MailboxId(mailbox_id), copies);
    queued(&app, result)
}

/// Whether deleting the folder's mail for good must also delete copies
/// left on the server: its account's backend downloads mail (D74).
fn server_copies(app: &App, mailbox: MailboxId) -> Result<bool, String> {
    let Some(m) = app.store.mailbox(mailbox).map_err(|e| store_error(&e))? else {
        return Ok(false);
    };
    Ok(app
        .store
        .account(m.account)
        .map_err(|e| store_error(&e))?
        .is_some_and(|a| downloads_mail(&a.session_url)))
}

/// Junk (`junk` true) or Not junk for a message shown in `from_mailbox_id`.
#[tauri::command]
pub fn mark_junk(
    app: AppState<'_>,
    email_id: i64,
    from_mailbox_id: Option<i64>,
    junk: bool,
) -> Result<(), String> {
    let result = housekeeping::mark_junk(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        from_mailbox_id.map(MailboxId),
        junk,
    );
    queued(&app, result)
}

/// Creates a folder under `parent_id` (a top-level folder without one). The
/// folder exists locally at once and is created on the server through the
/// queue.
#[tauri::command]
pub fn create_mailbox(
    app: AppState<'_>,
    account_id: i64,
    name: String,
    parent_id: Option<i64>,
) -> Result<MailboxDto, String> {
    let created = queue::create_mailbox(
        &app.store,
        &SystemClock,
        AccountId(account_id),
        &name,
        parent_id.map(MailboxId),
    )
    .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    let parent_id = match &created.parent {
        Some(p) => app
            .store
            .mailboxes(created.account)
            .map_err(|e| store_error(&e))?
            .into_iter()
            .find(|m| &m.remote_id == p)
            .map(|m| m.id.0),
        None => None,
    };
    Ok(MailboxDto {
        id: created.id.0,
        name: created.name,
        role: None,
        parent_id,
        total: created.total,
        unread: created.unread,
        list_complete: created.list_complete,
        read_only: false,
        can_share: false,
        rights: None,
        // A folder created here is new and empty: nothing to download.
        backfill: None,
        local: false,
    })
}

#[tauri::command]
pub fn delete_email(
    webview: tauri::Webview,
    app: AppState<'_>,
    email_id: i64,
) -> Result<(), String> {
    crate::windows::own_message(webview.label(), email_id)?;
    let result = queue::delete_email(&app.store, &SystemClock, EmailId(email_id));
    queued(&app, result)
}

/// Moves every email of the conversation of `email_id` that is in
/// `from_mailbox_id` (conversation view; each change is queued on its own).
#[tauri::command]
pub fn move_conversation(
    app: AppState<'_>,
    email_id: i64,
    from_mailbox_id: i64,
    to_mailbox_id: i64,
) -> Result<(), String> {
    let result = queue::move_conversation(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        MailboxId(from_mailbox_id),
        MailboxId(to_mailbox_id),
    )
    .map(drop);
    queued(&app, result)
}

/// Moves every email of the conversation that is in `mailbox_id` to Trash.
#[tauri::command]
pub fn delete_conversation(
    app: AppState<'_>,
    email_id: i64,
    mailbox_id: i64,
) -> Result<(), String> {
    let result = queue::delete_conversation(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        MailboxId(mailbox_id),
    )
    .map(drop);
    queued(&app, result)
}

/// Flags or unflags every email of the conversation that is in `mailbox_id`.
#[tauri::command]
pub fn set_conversation_flagged(
    app: AppState<'_>,
    email_id: i64,
    mailbox_id: i64,
    flagged: bool,
) -> Result<(), String> {
    let result = queue::set_conversation_keyword(
        &app.store,
        &SystemClock,
        EmailId(email_id),
        MailboxId(mailbox_id),
        Keyword::FLAGGED,
        flagged,
    )
    .map(drop);
    queued(&app, result)
}

#[tauri::command]
pub fn destroy_email(app: AppState<'_>, email_id: i64) -> Result<(), String> {
    let result = queue::destroy_email(&app.store, &SystemClock, EmailId(email_id));
    queued(&app, result)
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

#[tauri::command]
pub fn list_failed_changes(
    app: AppState<'_>,
    account_id: i64,
) -> Result<Vec<FailedChangeDto>, String> {
    Ok(queue::failed_changes(&app.store, AccountId(account_id))
        .map_err(|e| queue_error(&e))?
        .into_iter()
        .map(|f| FailedChangeDto {
            operation_id: f.operation.0,
            action: f.action,
            subject: f.subject,
            error: f.error,
            error_kind: f.error_kind.map(|k| k.as_str()),
        })
        .collect())
}

/// Makes a refused email change again (card ux-05).
#[tauri::command]
pub fn retry_change(app: AppState<'_>, account_id: i64, operation_id: i64) -> Result<(), String> {
    let result = queue::retry_change(
        &app.store,
        &SystemClock,
        AccountId(account_id),
        OperationId(operation_id),
    );
    queued(&app, result)
}

#[tauri::command]
pub fn dismiss_change(app: AppState<'_>, account_id: i64, operation_id: i64) -> Result<(), String> {
    queue::dismiss_change(&app.store, AccountId(account_id), OperationId(operation_id))
        .map_err(|e| queue_error(&e))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoRepliesDto {
    /// The account's server offers automatic replies; the UI shows the
    /// feature only then.
    supported: bool,
    enabled: bool,
    /// Milliseconds since the Unix epoch.
    from: Option<i64>,
    until: Option<i64>,
    subject: String,
    message: String,
    /// The server holds an HTML version, which saving replaces.
    has_html: bool,
    /// A save is waiting for the server.
    pending: bool,
    /// Why the last save was refused.
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoRepliesFields {
    enabled: bool,
    from: Option<i64>,
    until: Option<i64>,
    subject: String,
    message: String,
}

#[tauri::command]
pub fn get_auto_replies(app: AppState<'_>, account_id: i64) -> Result<AutoRepliesDto, String> {
    let view =
        queue::auto_replies(&app.store, AccountId(account_id)).map_err(|e| queue_error(&e))?;
    Ok(AutoRepliesDto {
        supported: view.supported,
        enabled: view.settings.enabled,
        from: view.settings.from,
        until: view.settings.until,
        subject: view.settings.subject.unwrap_or_default(),
        message: view.settings.text.unwrap_or_default(),
        has_html: view.settings.html.is_some(),
        pending: view.pending,
        error: view.error,
    })
}

#[tauri::command]
pub fn set_auto_replies(
    app: AppState<'_>,
    account_id: i64,
    fields: AutoRepliesFields,
) -> Result<(), String> {
    let result = queue::save_auto_replies(
        &app.store,
        &SystemClock,
        AccountId(account_id),
        AutoReplySettings {
            enabled: fields.enabled,
            from: fields.from,
            until: fields.until,
            subject: Some(fields.subject),
            text: Some(fields.message),
            html: None,
        },
    );
    queued(&app, result)
}

#[tauri::command]
pub fn dismiss_auto_replies_failure(app: AppState<'_>, account_id: i64) -> Result<(), String> {
    queue::dismiss_auto_replies_failure(&app.store, AccountId(account_id))
        .map_err(|e| queue_error(&e))
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionDto {
    /// `from`, `to`, `cc`, `subject` or `attachment`.
    kind: String,
    /// The text to look for; empty for `attachment`.
    text: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleDto {
    name: String,
    enabled: bool,
    conditions: Vec<ConditionDto>,
    mark_read: bool,
    flag: bool,
    /// `keep`, `move` or `delete`.
    action: String,
    /// The folder of a `move`; the UI leaves it empty for the others.
    folder: String,
    stop: bool,
}

fn rule_from_dto(dto: RuleDto, trash: Option<&str>) -> Result<Rule, String> {
    let condition = |c: ConditionDto| match c.kind.as_str() {
        "attachment" => Ok(Condition::HasAttachment),
        "from" | "to" | "cc" | "subject" => Ok(Condition::Contains {
            field: match c.kind.as_str() {
                "from" => Field::From,
                "to" => Field::To,
                "cc" => Field::Cc,
                _ => Field::Subject,
            },
            text: c.text.trim().to_owned(),
        }),
        _ => Err("A rule has a condition NoMailer does not know.".to_owned()),
    };
    let disposition = match dto.action.as_str() {
        "keep" => Disposition::Keep,
        "move" => Disposition::MoveTo(dto.folder),
        "delete" => Disposition::Delete(
            trash
                .ok_or("This account has no Trash folder to delete into.")?
                .to_owned(),
        ),
        _ => return Err("A rule has an action NoMailer does not know.".into()),
    };
    Ok(Rule {
        name: dto.name.trim().to_owned(),
        enabled: dto.enabled,
        conditions: dto
            .conditions
            .into_iter()
            .map(condition)
            .collect::<Result<_, _>>()?,
        mark_read: dto.mark_read,
        flag: dto.flag,
        disposition,
        stop: dto.stop,
    })
}

/// The account's rules as the Rules dialog shows them (D72); the JSON is
/// written by the core, which the web shell shares.
#[tauri::command]
pub fn get_rules(app: AppState<'_>, account_id: i64) -> Result<serde_json::Value, String> {
    let account = AccountId(account_id);
    let view = queue::rules(&app.store, account).map_err(|e| queue_error(&e))?;
    let folders = queue::rule_folders(&app.store, account).map_err(|e| store_error(&e))?;
    let roles: Vec<Option<&str>> = folders.iter().map(|f| f.role.map(role_name)).collect();
    let paths: Vec<String> = folders.into_iter().map(|f| f.path).collect();
    let mut json = nomailer_core::rules::json::view_json(&view, &paths);
    // The rule editor's folder list groups the standard folders and the
    // ones the user made, as a tree (card p6-03).
    let separator =
        queue::rule_folder_separator(&app.store, account).map_err(|e| store_error(&e))?;
    if let Some(o) = json.as_object_mut() {
        o.insert("folderRoles".into(), serde_json::json!(roles));
        o.insert("folderSeparator".into(), serde_json::json!(separator));
        // The server's answer about rules is not in yet (card p5-14).
        o.insert(
            "checking".into(),
            serde_json::json!(!view.supported && mail::rules_checking(&app, account)),
        );
    }
    Ok(json)
}

/// What Run rules now counted or did (card p5-14, D82).
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalRunDto {
    total: u32,
    matched: u32,
    changed: u32,
    failed: u32,
}

/// Run rules now for an account whose rules run on this computer on
/// arrival (card p5-14): the rules of `blocks` on the stored mail of the
/// folder at `folder` (a path of the rules' folder list). Without `run` it
/// only counts, reading the store; with it the changes are queued.
#[tauri::command]
pub fn run_local_rules(
    app: AppState<'_>,
    handle: tauri::AppHandle,
    account_id: i64,
    blocks: Vec<usize>,
    folder: String,
    subfolders: bool,
    run: bool,
) -> Result<LocalRunDto, String> {
    let before = if run {
        crate::rules_arrival::queued(&app, AccountId(account_id))
    } else {
        0
    };
    let out = nomailer_core::rules_sync::run_local_now(
        &app.store,
        &SystemClock,
        AccountId(account_id),
        &blocks,
        &folder,
        subfolders,
        run,
    )
    .map_err(|e| queue_error(&e))?;
    if run && out.changed > 0 {
        app.wake_queue();
        crate::rules_arrival::watch_run(
            Arc::clone(&app),
            handle,
            AccountId(account_id),
            before,
            out.changed,
        );
    }
    Ok(LocalRunDto {
        total: out.total,
        matched: out.matched,
        changed: out.changed,
        failed: out.failed,
    })
}

/// Deletes the rules kept on this computer after the account's server
/// began to keep rules (card p5-14, D82).
#[tauri::command]
pub fn delete_kept_rules(app: AppState<'_>, account_id: i64) -> Result<(), String> {
    nomailer_core::rules_sync::delete_local_rules(&app.store, AccountId(account_id))
        .map_err(|e| queue_error(&e))
}

/// Saves the rules the dialog edited on `base` while the server was
/// expected to hold `expected`. Answers `{ conflict }`: null when the save
/// was queued, else what applying it again to the changed script gives.
#[tauri::command]
pub fn set_rules(
    app: AppState<'_>,
    account_id: i64,
    base: String,
    expected: Option<String>,
    edit: serde_json::Value,
    replace_reserved: bool,
) -> Result<serde_json::Value, String> {
    let account = AccountId(account_id);
    let paths = queue::rule_folders(&app.store, account).map_err(|e| store_error(&e))?;
    let trash = paths
        .iter()
        .find(|f| f.role == Some(MailboxRole::Trash))
        .map(|f| f.path.as_str());
    let edit = nomailer_core::rules::json::edit_from_json(&edit, trash)?;
    let outcome = queue::save_rules(
        &app.store,
        &SystemClock,
        account,
        &base,
        expected.as_deref(),
        &edit,
        replace_reserved,
    )
    .map_err(|e| queue_error(&e))?;
    Ok(match outcome {
        queue::SaveOutcome::Queued => {
            app.wake_queue();
            serde_json::json!({ "conflict": null })
        }
        queue::SaveOutcome::Changed(c) => {
            serde_json::json!({ "conflict": nomailer_core::rules::json::conflict_json(&c) })
        }
    })
}

/// Adds a sender to the account's blocked senders (card p4-19).
#[tauri::command]
pub fn block_sender(app: AppState<'_>, account_id: i64, address: String) -> Result<(), String> {
    let result =
        housekeeping::block_sender(&app.store, &SystemClock, AccountId(account_id), &address);
    queued(&app, result)
}

#[tauri::command]
pub fn unblock_sender(app: AppState<'_>, account_id: i64, address: String) -> Result<(), String> {
    let result =
        housekeeping::unblock_sender(&app.store, &SystemClock, AccountId(account_id), &address);
    queued(&app, result)
}

/// Turns the UI's rule into the core's, checking the folder and finding Trash.
fn rule_for_run(app: &App, mailbox: MailboxId, dto: RuleDto) -> Result<Rule, String> {
    let account = app
        .store
        .mailbox(mailbox)
        .map_err(|e| store_error(&e))?
        .ok_or("That folder no longer exists.")?
        .account;
    let paths = queue::rule_folders(&app.store, account).map_err(|e| store_error(&e))?;
    let trash = paths
        .iter()
        .find(|f| f.role == Some(MailboxRole::Trash))
        .map(|f| f.path.as_str());
    if dto.action == "move" && !paths.iter().any(|f| f.path == dto.folder) {
        return Err("The folder the rule moves to does not exist on this account.".into());
    }
    rule_from_dto(dto, trash)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleRunDto {
    /// Messages of the folder that the rule matches.
    matched: u32,
    /// Messages whose changes were queued (zero for a count).
    changed: u32,
    /// Messages a change was refused for.
    failed: u32,
}

/// How many stored messages of a folder a rule matches. Reads the store only.
#[tauri::command]
pub fn count_rule_matches(
    app: AppState<'_>,
    mailbox_id: i64,
    rule: RuleDto,
) -> Result<RuleRunDto, String> {
    let mailbox = MailboxId(mailbox_id);
    let rule = rule_for_run(&app, mailbox, rule)?;
    let found = queue::rule_matches(&app.store, mailbox, &rule).map_err(|e| queue_error(&e))?;
    Ok(RuleRunDto {
        matched: u32::try_from(found.len()).unwrap_or(u32::MAX),
        changed: 0,
        failed: 0,
    })
}

/// Runs a rule on the stored messages of a folder; every change goes
/// through the operation queue.
#[tauri::command]
pub fn run_rule_now(
    app: AppState<'_>,
    mailbox_id: i64,
    rule: RuleDto,
) -> Result<RuleRunDto, String> {
    let mailbox = MailboxId(mailbox_id);
    let rule = rule_for_run(&app, mailbox, rule)?;
    let run =
        queue::run_rule(&app.store, &SystemClock, mailbox, &rule).map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(RuleRunDto {
        matched: run.matched,
        changed: run.changed,
        failed: run.failed,
    })
}

#[tauri::command]
pub fn dismiss_rules_failure(app: AppState<'_>, account_id: i64) -> Result<(), String> {
    queue::dismiss_rules_failure(&app.store, AccountId(account_id)).map_err(|e| queue_error(&e))
}

/// The filters of a search as the UI sends them (card p2-20).
#[derive(Deserialize, Default)]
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

impl From<SearchFiltersDto> for SearchFilters {
    fn from(f: SearchFiltersDto) -> Self {
        // A name that cannot be a category matches nothing it could name.
        let keyword = f
            .category
            .as_deref()
            .filter(|n| !n.trim().is_empty())
            .map(|n| {
                nomailer_core::category::keyword_for(n)
                    .unwrap_or_else(|_| Keyword::new("category:"))
            });
        Self {
            mailbox: f.mailbox_id.map(MailboxId),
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

/// Off the main thread, like [`search_local_in`]: it runs as the user types
/// (D111), and a command on the main thread would hold the keys back.
#[tauri::command]
pub async fn search_local(
    app: AppState<'_>,
    account_id: i64,
    text: String,
    filters: Option<SearchFiltersDto>,
) -> Result<Vec<EmailRowDto>, String> {
    let app = Arc::clone(&app);
    let filters = filters.map(SearchFilters::from).unwrap_or_default();
    blocking(move || {
        nomailer_core::search::local(&app.store, AccountId(account_id), &text, &filters)
            .map(rows)
            .map_err(|e| store_error(&e))
    })
    .await
}

/// One place a search with a scope looks (card ux-42, slice 6, D68).
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SearchTargetDto {
    account_id: i64,
    mailbox_id: Option<i64>,
}

/// The local search of several accounts or folders, merged newest first;
/// rows carry their account.
#[tauri::command]
pub async fn search_local_in(
    app: AppState<'_>,
    targets: Vec<SearchTargetDto>,
    text: String,
    filters: Option<SearchFiltersDto>,
) -> Result<Vec<EmailRowDto>, String> {
    let app = Arc::clone(&app);
    let filters = filters.map(SearchFilters::from).unwrap_or_default();
    use nomailer_core::search::SearchTarget;
    let targets: Vec<SearchTarget> = targets
        .into_iter()
        .map(|t| SearchTarget {
            account: AccountId(t.account_id),
            mailbox: t.mailbox_id.map(MailboxId),
        })
        .collect();
    blocking(move || {
        Ok(
            nomailer_core::search::local_in(&app.store, &targets, &text, &filters)
                .map_err(|e| store_error(&e))?
                .into_iter()
                .map(|r| EmailRowDto {
                    account_id: Some(r.account.0),
                    ..EmailRowDto::from(r.email)
                })
                .collect(),
        )
    })
    .await
}

#[tauri::command]
pub async fn search_server(
    app: AppState<'_>,
    account_id: i64,
    text: String,
    filters: Option<SearchFiltersDto>,
) -> Result<Vec<EmailRowDto>, String> {
    let app = Arc::clone(&app);
    let filters = filters.map(SearchFilters::from).unwrap_or_default();
    blocking(move || {
        block_on(mail::search_server(
            &app,
            AccountId(account_id),
            &text,
            &filters,
        ))
    })
    .await
    .map(rows)
}

#[derive(Serialize)]
pub struct OlderDto {
    stored: usize,
    complete: bool,
}

#[tauri::command]
pub async fn load_older(app: AppState<'_>, mailbox_id: i64) -> Result<OlderDto, String> {
    let app = Arc::clone(&app);
    let (stored, complete) =
        blocking(move || block_on(mail::older(&app, MailboxId(mailbox_id)))).await?;
    Ok(OlderDto { stored, complete })
}

// ---- attachments in the composer (P1) -------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DraftAttachmentDto {
    id: i64,
    name: String,
    content_type: String,
    size: usize,
}

pub(crate) fn draft_attachments(
    app: &App,
    draft: DraftId,
) -> Result<Vec<DraftAttachmentDto>, String> {
    Ok(queue::attachments(&app.store, draft)
        .map_err(|e| queue_error(&e))?
        .into_iter()
        .map(|a| DraftAttachmentDto {
            id: a.id.0,
            name: a.name,
            content_type: a.content_type,
            size: a.size,
        })
        .collect())
}

#[tauri::command]
pub fn list_draft_attachments(
    app: AppState<'_>,
    draft_id: i64,
) -> Result<Vec<DraftAttachmentDto>, String> {
    draft_attachments(&app, DraftId(draft_id))
}

/// The name and content of one file attached to a draft; the file must belong
/// to the draft.
pub(crate) fn attachment_of_draft(
    app: &App,
    draft_id: i64,
    attachment_id: i64,
) -> Result<(String, Vec<u8>), String> {
    let gone = || "The attachment no longer exists.".to_string();
    let listed = queue::attachments(&app.store, DraftId(draft_id)).map_err(|e| queue_error(&e))?;
    let found = listed.into_iter().find(|a| a.id.0 == attachment_id);
    let name = found.ok_or_else(gone)?.name;
    let data = app
        .store
        .draft_attachment_data(AttachmentId(attachment_id))
        .map_err(|e| store_error(&e))?
        .ok_or_else(gone)?;
    Ok((name, data))
}

/// Saves a file attached to a draft where the user chooses, or with `open`
/// opens a copy of it with the system's default application (Office files in
/// the composer, card ux-142). A composer window reaches its own draft only.
#[tauri::command]
pub async fn save_draft_attachment(
    webview: tauri::Webview,
    app: AppState<'_>,
    draft_id: i64,
    attachment_id: i64,
    open: bool,
) -> Result<Option<String>, String> {
    let caller = webview.label();
    if caller != "main" && caller != format!("composer-{draft_id}") {
        return Err("This window can only reach its own draft.".into());
    }
    let app = Arc::clone(&app);
    blocking(move || {
        let (name, data) = attachment_of_draft(&app, draft_id, attachment_id)?;
        crate::files::save_or_open_bytes(&name, &data, open, &format!("d{attachment_id}"))
    })
    .await
}

/// The bytes of one file attached to a draft, for the composer's preview and
/// for placing a picture in the body (card ux-96). Read only; the file must
/// belong to the draft.
#[tauri::command]
pub async fn draft_attachment_data(
    app: AppState<'_>,
    draft_id: i64,
    attachment_id: i64,
) -> Result<tauri::ipc::Response, String> {
    let app = Arc::clone(&app);
    blocking(move || {
        let (_, data) = attachment_of_draft(&app, draft_id, attachment_id)?;
        Ok(tauri::ipc::Response::new(data))
    })
    .await
}

/// Lets the user pick files and attaches them to the draft. Returns the
/// draft's attachments afterwards; a cancelled dialog changes nothing.
#[tauri::command]
pub async fn attach_files(
    app: AppState<'_>,
    draft_id: i64,
) -> Result<Vec<DraftAttachmentDto>, String> {
    let app = Arc::clone(&app);
    blocking(move || {
        let draft = DraftId(draft_id);
        let used: usize = queue::attachments(&app.store, draft)
            .map_err(|e| queue_error(&e))?
            .iter()
            .map(|a| a.size)
            .sum();
        let limit = mail::attachment_limit_of(&app, draft);
        for file in crate::files::pick_files(used, limit)? {
            queue::add_attachment_within(
                &app.store,
                &SystemClock,
                draft,
                &file.name,
                &file.data,
                limit,
            )
            .map_err(|e| queue_error(&e))?;
        }
        app.wake_queue();
        draft_attachments(&app, draft)
    })
    .await
}

/// Decodes the percent-encoding `encodeURIComponent` produced for a header
/// value; anything malformed is kept as it is.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&b) = bytes.get(i) {
        let hex = bytes
            .get(i + 1..i + 3)
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match (b, hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            _ => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Attaches an image the user pasted or inserted in the composer. The bytes
/// come as the raw request body (no copy through JSON); the draft id and the
/// percent-encoded file name come as the headers `x-draft-id` and
/// `x-file-name`. It is stored like a picked file (the draft-attachment path,
/// saved through the queue) and returns the draft's attachments.
#[tauri::command]
pub async fn attach_image(
    app: AppState<'_>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<DraftAttachmentDto>, String> {
    attach_raw(app, request, true).await
}

/// Attaches a file of any type that the page already holds as bytes (a file
/// pasted from the Finder, card ux-92); otherwise as [`attach_image`]. Files
/// dropped on the window do not come this way: their paths are read by the
/// shell (`drop_in::attach_dropped_file`).
#[tauri::command]
pub async fn attach_pasted_file(
    app: AppState<'_>,
    request: tauri::ipc::Request<'_>,
) -> Result<Vec<DraftAttachmentDto>, String> {
    attach_raw(app, request, false).await
}

async fn attach_raw(
    app: AppState<'_>,
    request: tauri::ipc::Request<'_>,
    images_only: bool,
) -> Result<Vec<DraftAttachmentDto>, String> {
    let tauri::ipc::InvokeBody::Raw(data) = request.body() else {
        return Err("The file could not be read.".into());
    };
    let header = |name: &str| {
        request
            .headers()
            .get(name)
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let draft = DraftId(
        header("x-draft-id")
            .and_then(|v| v.parse().ok())
            .ok_or("The draft is missing.")?,
    );
    let name = percent_decode(&header("x-file-name").unwrap_or_default());
    if images_only && !crate::files::is_image_name(&name) {
        return Err("Only PNG, JPEG, GIF and WebP images can be added this way. Use Attach for other files.".into());
    }
    let data = data.clone();
    let app = Arc::clone(&app);
    blocking(move || {
        let limit = mail::attachment_limit_of(&app, draft);
        queue::add_attachment_within(&app.store, &SystemClock, draft, &name, &data, limit)
            .map_err(|e| queue_error(&e))?;
        app.wake_queue();
        draft_attachments(&app, draft)
    })
    .await
}

#[tauri::command]
pub fn remove_attachment(
    app: AppState<'_>,
    draft_id: i64,
    attachment_id: i64,
) -> Result<Vec<DraftAttachmentDto>, String> {
    let draft = DraftId(draft_id);
    queue::remove_attachment(&app.store, &SystemClock, draft, AttachmentId(attachment_id))
        .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    draft_attachments(&app, draft)
}

// ---- logs and problem reports (P2, ux-127) ----------------------------------------

/// The problem report as it would be saved, for the user to read first.
#[tauri::command]
pub async fn preview_problem_report(app: AppState<'_>) -> Result<String, String> {
    let app = Arc::clone(&app);
    blocking(move || crate::report::build(&app)).await
}

/// Writes one line about an uncaught error of a page (card p2-41) to the log
/// at `Error` level with target `ui`, so it appears in the problem report.
/// The line is cut and redacted like every other (invariant 8). At most 60
/// lines a minute are written, whatever the pages send (sec-05).
#[tauri::command]
pub fn log_ui_error(line: String) {
    if let Some(log) = crate::logging::get() {
        crate::logging::write_ui_error_limited(log, &line);
    }
}

/// The redactor of the log, taught every stored account, as for the report.
fn report_redactor(app: &App) -> Result<nomailer_core::redact::Redactor, String> {
    let redactor = crate::logging::get().map(crate::logging::FileLog::redactor);
    let accounts = app.store.accounts().map_err(|e| store_error(&e))?;
    let mut redactor = redactor.unwrap_or_default();
    nomailer_core::report::learn_accounts(&mut redactor, &accounts);
    Ok(redactor)
}

/// What the user chose in About of Report a problem (card ux-127).
#[derive(Deserialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub struct ProblemChoiceDto {
    label: String,
    /// `signIn`, `notSent` or `serverError`.
    kind: String,
    account_id: Option<i64>,
}

impl ProblemChoiceDto {
    fn problem(&self) -> Option<nomailer_core::support::Problem> {
        Some(nomailer_core::support::Problem {
            label: self.label.clone(),
            kind: nomailer_core::support::ProblemKind::parse(&self.kind)?,
            account: self.account_id.map(AccountId),
        })
    }
}

/// Asks where to save the report and writes `text`, the text the user was
/// shown. It is redacted once more, so a changed text cannot carry a
/// forbidden string into the file. From Report a problem (card ux-127),
/// `about` and `description` are written above it, redacted too. Returns
/// the file name, or `None` when the user cancelled the dialog.
#[tauri::command]
pub async fn save_problem_report(
    app: AppState<'_>,
    text: String,
    about: Option<ProblemChoiceDto>,
    description: Option<String>,
) -> Result<Option<String>, String> {
    let app = Arc::clone(&app);
    blocking(move || {
        let text = match description {
            Some(description) => {
                let problem = about.as_ref().and_then(ProblemChoiceDto::problem);
                nomailer_core::support::file_text(problem.as_ref(), &description, Some(&text))
            }
            None => text,
        };
        let text = report_redactor(&app)?.redact(&text);
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(nomailer_core::support::REPORT_FILE)
            .save_file()
        else {
            return Ok(None);
        };
        std::fs::write(&path, text).map_err(|e| format!("Cannot save the report: {e}"))?;
        crate::logging::info("report", "problem report saved");
        Ok(Some(path.file_name().and_then(|n| n.to_str()).map_or_else(
            || nomailer_core::support::REPORT_FILE.to_owned(),
            nomailer_core::attachment::safe_file_name,
        )))
    })
    .await
}

/// Settings, Diagnostics, "Support contact" (card ux-127, D104).
#[tauri::command]
pub fn support_contact(app: AppState<'_>) -> String {
    app.settings.get().support_contact
}

/// Stores the support contact; empty clears it, anything but one email
/// address is refused and nothing is stored.
#[tauri::command]
pub fn set_support_contact(app: AppState<'_>, address: String) -> Result<(), String> {
    let address = checked_support_contact(&address)?;
    app.settings.update(|s| s.support_contact = address)
}

fn checked_support_contact(address: &str) -> Result<String, String> {
    let address = address.trim();
    if address.is_empty() || nomailer_core::support::is_address(address) {
        Ok(address.to_owned())
    } else {
        Err("Enter an email address, for example support@example.test.".into())
    }
}

/// What Report a problem sends (card ux-127).
#[derive(Deserialize, Debug)]
#[serde(rename_all = "camelCase")]
pub struct ProblemReportMessageDto {
    account_id: i64,
    about: Option<ProblemChoiceDto>,
    description: String,
    /// The report the user previewed, or `None` when not included.
    report: Option<String>,
}

/// Builds the message to the support contact and queues it for sending
/// from the user's account, like any message (card ux-127, D104). The
/// report is redacted once more here, as for Save, so a changed text cannot
/// carry a forbidden string. Returns the draft id the Outbox lists.
#[tauri::command]
pub async fn send_problem_report(
    app: AppState<'_>,
    message: ProblemReportMessageDto,
) -> Result<i64, String> {
    let app = Arc::clone(&app);
    blocking(move || {
        let to = app.settings.get().support_contact;
        if to.trim().is_empty() {
            return Err("No support contact is set. Set one in Settings, Diagnostics.".into());
        }
        let account = AccountId(message.account_id);
        let accounts: Vec<AccountId> = app
            .store
            .accounts()
            .map_err(|e| store_error(&e))?
            .iter()
            .map(|a| a.id)
            .collect();
        let problem = message.about.as_ref().and_then(ProblemChoiceDto::problem);
        let redactor = report_redactor(&app)?;
        let report = message.report.map(|text| {
            nomailer_core::support::attachment_text(
                &redactor.redact(&text),
                problem.as_ref(),
                &accounts,
            )
        });
        let report = nomailer_core::support::SupportReport {
            to,
            problem,
            description: message.description,
            app_line: nomailer_core::support::app_line(
                env!("CARGO_PKG_VERSION"),
                &nomailer_core::support::system_name(std::env::consts::OS),
                std::env::consts::ARCH,
            ),
            report,
        };
        let draft = nomailer_core::support::queue_report(
            &app.store,
            &OsRandom,
            &SystemClock,
            account,
            &report,
            mail::attachment_limit_for(&app, account),
        )
        .map_err(|e| queue_error(&e))?;
        crate::logging::info("report", "problem report queued for the support contact");
        app.wake_queue();
        Ok(draft.0)
    })
    .await
}

// ---- PST import (P2: PST import) ----------------------------------------------

/// Lets the user pick a PST file; returns its folder tree, or nothing when
/// the user cancels.
#[tauri::command]
pub async fn import_pick_pst(
    imports: ImportState<'_>,
) -> Result<Option<crate::import::PreviewDto>, String> {
    let imports = Arc::clone(&imports);
    blocking(move || crate::import::pick(&imports)).await
}

#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn import_start(
    app: AppState<'_>,
    imports: ImportState<'_>,
    handle: tauri::AppHandle,
    token: String,
    account_id: i64,
    folders: Vec<String>,
    target: String,
    calendar_target: Option<String>,
    contacts_target: Option<String>,
) -> Result<i64, String> {
    let app = Arc::clone(&app);
    let imports = Arc::clone(&imports);
    blocking(move || {
        crate::import::start(
            &app,
            &imports,
            &handle,
            &token,
            AccountId(account_id),
            &folders,
            &crate::import::Targets {
                mail: &target,
                calendar: calendar_target.as_deref().unwrap_or(""),
                contacts: contacts_target.as_deref().unwrap_or(""),
            },
        )
    })
    .await
}

#[tauri::command]
pub fn import_jobs(
    app: AppState<'_>,
    imports: ImportState<'_>,
) -> Result<Vec<crate::import::JobDto>, String> {
    crate::import::jobs(&app, &imports)
}

#[tauri::command]
pub fn import_stop(imports: ImportState<'_>, job_id: i64) {
    crate::import::stop(&imports, nomailer_core::import::ImportJobId(job_id));
}

#[tauri::command]
pub fn import_resume(
    app: AppState<'_>,
    imports: ImportState<'_>,
    handle: tauri::AppHandle,
    job_id: i64,
) -> Result<(), String> {
    crate::import::resume(
        &app,
        &imports,
        &handle,
        nomailer_core::import::ImportJobId(job_id),
    )
}

#[tauri::command]
pub fn import_discard(
    app: AppState<'_>,
    imports: ImportState<'_>,
    job_id: i64,
) -> Result<(), String> {
    crate::import::discard(&app, &imports, nomailer_core::import::ImportJobId(job_id))
}

#[tauri::command]
pub fn import_report(
    app: AppState<'_>,
    imports: ImportState<'_>,
    job_id: i64,
) -> Result<crate::import::ReportDto, String> {
    crate::import::report(&app, &imports, nomailer_core::import::ImportJobId(job_id))
}

// ---- calendar and contacts files (P3: import from Outlook) --------------------

/// Lets the user pick a `.ics` file (`calendar`) or a `.vcf` or CSV file
/// (`contacts`); returns it by token, or nothing when the user cancels.
#[tauri::command]
pub async fn import_pim_pick(
    imports: ImportState<'_>,
    kind: String,
) -> Result<Option<crate::import_pim::FileDto>, String> {
    let imports = Arc::clone(&imports);
    blocking(move || crate::import_pim::pick(&imports, &kind)).await
}

/// What the picked file holds. For a CSV file, `mapping` and `encoding`
/// override what the header and the bytes suggest.
#[tauri::command]
pub async fn import_pim_preview(
    imports: ImportState<'_>,
    token: String,
    encoding: Option<String>,
    mapping: Option<Vec<crate::import_pim::MappingDto>>,
) -> Result<crate::import_pim::PreviewDto, String> {
    let imports = Arc::clone(&imports);
    blocking(move || {
        crate::import_pim::preview(&imports, &token, encoding.as_deref(), mapping.as_deref())
    })
    .await
}

/// Imports the picked file into an existing calendar or address book, or
/// into a new one with the given name.
#[tauri::command]
#[allow(clippy::too_many_arguments)]
pub async fn import_pim_run(
    app: AppState<'_>,
    imports: ImportState<'_>,
    token: String,
    account_id: i64,
    collection_id: Option<i64>,
    new_name: Option<String>,
    encoding: Option<String>,
    mapping: Option<Vec<crate::import_pim::MappingDto>>,
) -> Result<crate::import_pim::RunDto, String> {
    let app = Arc::clone(&app);
    let imports = Arc::clone(&imports);
    blocking(move || {
        block_on(crate::import_pim::run(
            &app,
            &imports,
            &token,
            AccountId(account_id),
            collection_id,
            new_name.as_deref(),
            encoding.as_deref(),
            mapping.as_deref(),
        ))
    })
    .await
}

#[cfg(test)]
mod default_account_tests {
    use super::{default_after_removal, effective_default};

    #[test]
    fn the_saved_default_holds_while_it_sends_mail() {
        assert_eq!(effective_default(Some(3), &[1, 2, 3]), Some(3));
        assert_eq!(effective_default(Some(9), &[1, 2, 3]), Some(1));
        assert_eq!(effective_default(None, &[2, 1]), Some(2));
        assert_eq!(effective_default(None, &[]), None);
    }

    /// Card ux-65: removing the default makes the next account in the list,
    /// top to bottom, the default; never a calendar subscription.
    #[test]
    fn removing_the_default_picks_the_first_other_account_in_list_order() {
        // The list shows 4, 1, 7 (a subscription), 2; account 1 is the oldest.
        let order = [4, 1, 7, 2];
        let senders = [1, 2, 4];
        assert_eq!(default_after_removal(&order, &senders, 4), Some(1));
        assert_eq!(default_after_removal(&order, &senders, 1), Some(4));
        assert_eq!(default_after_removal(&[7, 2, 1], &senders, 1), Some(2));
        // Accounts missing from the order (none was ever saved) fall back to age.
        assert_eq!(default_after_removal(&[], &senders, 1), Some(2));
        assert_eq!(default_after_removal(&order, &[4], 4), None);
    }
}

#[cfg(test)]
mod support_tests {
    use super::{ProblemChoiceDto, ProblemReportMessageDto, checked_support_contact};
    use nomailer_core::model::AccountId;
    use nomailer_core::support::ProblemKind;

    /// Card ux-127: the setting takes one address or nothing.
    #[test]
    fn the_support_contact_is_one_address_or_empty() {
        assert_eq!(
            checked_support_contact(" support@example.test ").unwrap(),
            "support@example.test"
        );
        assert_eq!(checked_support_contact("  ").unwrap(), "");
        for bad in [
            "support",
            "a@b",
            "Support <s@example.test>",
            "a@example.test b",
        ] {
            assert_eq!(
                checked_support_contact(bad).unwrap_err(),
                "Enter an email address, for example support@example.test."
            );
        }
    }

    #[test]
    fn the_bridge_message_is_read() {
        let m: ProblemReportMessageDto = serde_json::from_str(
            r#"{"accountId":2,"about":{"label":"Work can't sign in","kind":"signIn","accountId":3},"description":"x","report":null}"#,
        )
        .unwrap();
        assert_eq!(m.account_id, 2);
        assert!(m.report.is_none());
        let p = m.about.unwrap().problem().unwrap();
        assert_eq!(p.kind, ProblemKind::SignIn);
        assert_eq!(p.account, Some(AccountId(3)));
        let other = ProblemChoiceDto {
            label: "Something else".into(),
            kind: "other".into(),
            account_id: None,
        };
        assert!(other.problem().is_none());
    }
}

#[cfg(test)]
mod attach_image_tests {
    use super::percent_decode;

    #[test]
    fn header_names_are_decoded() {
        assert_eq!(percent_decode("image-1.png"), "image-1.png");
        assert_eq!(percent_decode("b%C3%A1o%20c%C3%A1o.png"), "báo cáo.png");
        assert_eq!(percent_decode("100%.png"), "100%.png");
        assert_eq!(percent_decode("%zz"), "%zz");
    }
}

#[cfg(test)]
mod imap_form_tests {
    use super::{ImapServersDto, imap_address};
    use nomailer_backend_imap::Security;

    fn servers(imap_security: &str) -> ImapServersDto {
        ImapServersDto {
            imap_host: " imap.example.test ".into(),
            imap_port: 143,
            imap_security: imap_security.into(),
            smtp_host: "smtp.example.test".into(),
            smtp_port: 465,
            smtp_security: "tls".into(),
        }
    }

    #[test]
    fn form_fields_become_an_account_address() {
        let address = imap_address(&servers("starttls"), "user@example.test").unwrap();
        assert_eq!(address.imap.host, "imap.example.test");
        assert_eq!(address.imap.security, Security::StartTls);
        assert_eq!(address.smtp.port, 465);
        assert_eq!(address.address, "user@example.test");
    }

    #[test]
    fn bad_fields_are_refused() {
        assert!(imap_address(&servers("none"), "user@example.test").is_err());
        assert!(imap_address(&servers("tls"), "not an address").is_err());
        let mut bad_host = servers("tls");
        bad_host.imap_host = "imap example".into();
        assert!(imap_address(&bad_host, "user@example.test").is_err());
    }
}

#[cfg(test)]
mod trusted_domain_tests {
    use super::valid_trusted_domain;

    /// D52: a sender's exact domain may be trusted, never a public mail
    /// provider, and nothing that is not a domain name.
    #[test]
    fn only_plain_non_public_domains_are_trusted() {
        assert_eq!(
            valid_trusted_domain(" @Shop.Example.TEST. ").as_deref(),
            Ok("shop.example.test")
        );
        for refused in [
            "gmail.com",
            "Outlook.com",
            "yahoo.co.uk",
            "example",
            ".example.test",
            "a b.example.test",
            "x@example.test",
            "",
        ] {
            assert!(valid_trusted_domain(refused).is_err(), "{refused}");
        }
    }
}

/// Card p5-12: links open only when `https:`, failures carry the refusing
/// server and its words, and accounts on a profile's hosts report it.
#[cfg(test)]
mod sign_in_profile_tests {
    use super::{FailureDto, SignInProfileDto, https_link};
    use crate::mail::{self, Failure};
    use nomailer_core::backend::mail::{ErrorKind, MailError};

    #[test]
    fn only_https_addresses_with_a_host_open() {
        assert!(https_link("https://support.google.com/accounts/answer/185833").is_some());
        assert!(https_link(" https://example.test/help ").is_some());
        for refused in [
            "http://example.test/",
            "javascript:alert(1)",
            "file:///etc/passwd",
            "mailto:user@example.test",
            "https://",
            "not a url",
        ] {
            assert!(https_link(refused).is_none(), "{refused}");
        }
    }

    #[test]
    fn a_failure_carries_the_server_and_its_words() {
        let e = nomailer_backend_imap::SignInError {
            error: MailError::Authentication,
            server_says: Some("Application-specific password required".into()),
        };
        let mut f = Failure::sign_in(&e);
        f.server = Some("incoming");
        let json = serde_json::to_value(FailureDto::from(f)).unwrap();
        assert_eq!(json["kind"], "auth");
        assert_eq!(json["server"], "incoming");
        assert_eq!(json["serverSays"], "Application-specific password required");
        // Nothing extra for a failure without them.
        let json =
            serde_json::to_value(FailureDto::from(Failure::new(ErrorKind::Other, "x"))).unwrap();
        assert!(json.get("server").is_none() && json.get("serverSays").is_none());
    }

    #[test]
    fn accounts_on_a_profiles_hosts_report_it_and_lose_spaces() {
        let gmail = "imaps://imap.gmail.com:993/?smtp=submission://smtp.gmail.com:587&address=user%40example.test";
        let apple = "imaps://imap.mail.me.com:993/?smtp=submission://smtp.mail.me.com:587&address=user%40example.test";
        let other = "imaps://imap.example.test:993/?smtp=submission://smtp.example.test:587&address=user%40example.test";
        let profile = mail::sign_in_profile(gmail)
            .map(SignInProfileDto::from)
            .unwrap();
        let json = serde_json::to_value(&profile).unwrap();
        assert_eq!(json["providerName"], "Google");
        assert_eq!(json["method"], "app_password");
        assert_eq!(
            json["helpUrl"],
            "https://support.google.com/accounts/answer/185833"
        );
        assert_eq!(mail::sign_in_profile(apple).unwrap().provider_name, "Apple");
        assert!(mail::sign_in_profile(other).is_none());
        assert!(mail::sign_in_profile("https://mail.example.test/jmap").is_none());
        assert_eq!(
            mail::password_for(gmail, "abcd efgh ijkl mnop"),
            "abcdefghijklmnop"
        );
        assert_eq!(mail::password_for(other, "with space"), "with space");
        assert_eq!(
            mail::password_for("https://mail.example.test/jmap", " a b "),
            " a b "
        );
    }
}

#[cfg(test)]
mod creates_tests {
    use super::creates;

    #[test]
    fn creating_collections_is_a_dav_accounts_capability_once_known() {
        let home = "https%3A%2F%2Fdav.example.test%2Fu%2F";
        let url = |q: &str| {
            format!(
                "dav://dav.example.test/?cal={home}&card={home}&address=u%40example.test&via=manual{q}"
            )
        };
        assert_eq!(creates(&url("&mkcal=1&mkcard=1")), (true, true));
        assert_eq!(creates(&url("&mkcal=1&mkcard=0")), (true, false));
        assert_eq!(creates(&url("")), (false, false), "not checked yet");
        assert_eq!(
            creates(&format!(
                "dav://dav.example.test/?cal={home}&address=u&via=manual&mkcard=1"
            )),
            (false, false),
            "no address-book home"
        );
        assert_eq!(
            creates("https://jmap.example.test/.well-known/jmap"),
            (false, false)
        );
    }
}
