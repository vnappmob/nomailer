//! Read side of the Mail capability group.
//!
//! **Spike draft (card p0-09).** The trait is shaped so that a JMAP backend
//! and an IMAP backend can both implement it:
//!
//! - Server ids are opaque strings owned by the backend. The store keeps them
//!   as attributes of its own local ids (architecture invariant 6); the core
//!   never parses them.
//! - An email lists every mailbox it is in. A backend that cannot tell that
//!   two copies are the same message reports them as two emails.
//! - Sync state is an opaque token. Its scope (the whole account, or one
//!   mailbox) and how precisely changes are reported are declared in
//!   [`MailCapabilities`], so the sync engine branches on capabilities, never
//!   on the protocol (invariant 5).
//! - The trait performs no I/O of its own. A backend reaches the network
//!   through whatever the shell gives it (the HTTP client for JMAP, a byte
//!   stream for IMAP), so the trait itself stays portable to `wasm32`
//!   (invariant 3).

use std::collections::BTreeSet;
use std::fmt;
use std::future::Future;

/// Server id of a mailbox, as the backend reports it. Opaque to the core.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RemoteMailboxId(pub String);

/// Server id of an email, as the backend reports it. Opaque to the core.
///
/// It identifies one server object. It may stop being valid; the backend
/// then reports [`ChangesOutcome::Reset`] for the affected scope.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RemoteEmailId(pub String);

/// Opaque sync state. Only the backend that issued it can interpret it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SyncToken(pub String);

/// Where a message stands in the order its mailbox received mail (card
/// p5-14, D82). Places compare only within one `epoch`; a new epoch means
/// the old places say nothing about the new ones (for IMAP, a new
/// `UIDVALIDITY`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrivalMark {
    pub epoch: String,
    pub place: u64,
}

/// Opaque position in a mailbox listing, issued by the backend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageCursor(pub String);

/// What a mailbox is for, matching the roles in the data model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MailboxRole {
    Inbox,
    Sent,
    Drafts,
    Trash,
    Junk,
    Archive,
    /// Snoozed mail waiting to come back (RFC 9979 `\Snoozed`, card ux-56).
    Snoozed,
}

/// A mailbox as the server describes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteMailbox {
    pub id: RemoteMailboxId,
    /// Display name of this level only, without the parent's name.
    pub name: String,
    pub parent: Option<RemoteMailboxId>,
    pub role: Option<MailboxRole>,
    /// False for a mailbox that exists only to hold children.
    pub can_hold_emails: bool,
    /// Number of emails in the mailbox, if the server reports it.
    pub total_emails: Option<u32>,
    /// Number of emails without `$seen`, if the server reports it.
    pub unread_emails: Option<u32>,
    /// The user's rights and the folder's shares, when the backend reports
    /// them (cards p4-16, p4-17).
    pub access: Option<crate::share::MailboxAccess>,
}

/// A JMAP keyword, for example `$seen`. Stored in lower case.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Keyword(String);

impl Keyword {
    pub const SEEN: &'static str = "$seen";
    pub const FLAGGED: &'static str = "$flagged";
    pub const ANSWERED: &'static str = "$answered";
    pub const DRAFT: &'static str = "$draft";
    pub const FORWARDED: &'static str = "$forwarded";
    pub const JUNK: &'static str = "$junk";
    pub const NOT_JUNK: &'static str = "$notjunk";

    /// Creates a keyword, normalising it to lower case.
    #[must_use]
    pub fn new(name: &str) -> Self {
        Self(name.to_ascii_lowercase())
    }

    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A sender or recipient as it appears in the message header.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailAddress {
    pub name: Option<String>,
    pub email: String,
}

/// The fields the message list needs, without the body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailSummary {
    pub id: RemoteEmailId,
    /// Every mailbox this server object is in. At least one.
    pub mailboxes: Vec<RemoteMailboxId>,
    /// The `Message-ID` header without angle brackets. A hint for threading
    /// and duplicate detection, never an identity: it can be missing,
    /// repeated, or shared by distinct copies.
    pub message_id: Option<String>,
    /// The server's conversation id (JMAP `threadId`), if it has one. Opaque;
    /// emails of one account with the same value belong to one conversation.
    pub thread_id: Option<String>,
    /// The parent chain for local threading, oldest first, without angle
    /// brackets: the message ids of `References`, or the first message id of
    /// `In-Reply-To` when `References` has none. Filled by backends without
    /// server threads; empty otherwise.
    pub references: Vec<String>,
    pub subject: Option<String>,
    pub from: Vec<EmailAddress>,
    pub to: Vec<EmailAddress>,
    /// The `Cc` addresses, for the "To me" filter (card ux-20).
    pub cc: Vec<EmailAddress>,
    /// When the server received the message, in seconds since the Unix epoch.
    pub received_at: Option<i64>,
    pub keywords: BTreeSet<Keyword>,
    /// Size of the raw message in octets.
    pub size: u64,
    /// Short plain-text preview, if the server computes one.
    pub preview: Option<String>,
    /// Whether the server reports an attachment (JMAP `hasAttachment`).
    pub has_attachment: bool,
    /// How important the sender marked the message (card ux-21, D67),
    /// read from its header fields.
    pub importance: crate::importance::Importance,
}

/// Which page of a mailbox listing to return. Listings are ordered newest
/// first by arrival.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageRequest {
    /// Maximum number of emails to return.
    pub limit: u32,
    /// Continue after this cursor; `None` starts at the newest email.
    pub after: Option<PageCursor>,
}

/// One page of a mailbox listing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailPage {
    pub emails: Vec<EmailSummary>,
    /// Cursor for the next page, or `None` if this is the last one.
    pub next: Option<PageCursor>,
    /// Number of emails in the mailbox, if known.
    pub total: Option<u32>,
}

/// One page of a mailbox's ids, newest first (D49).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdPage {
    pub ids: Vec<RemoteEmailId>,
    /// Cursor for the next page, or `None` when this page reached the
    /// oldest email. Opaque to the core (D21).
    pub next: Option<PageCursor>,
    /// Number of ids from the cursor on, this page included, when the
    /// server reports it.
    pub total: Option<u32>,
}

/// How many emails a mailbox holds, counted the way
/// [`MailBackend::list_ids`] lists them, and the sync state the count was
/// taken at (D49, reconciliation).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdCount {
    pub count: u32,
    /// The state of the mailbox's [`SyncScope`] when it was counted, in
    /// the form [`MailBackend::current_state`] gives, when the backend can
    /// tell it. A count is comparable with the store only at the state the
    /// store was synced to.
    pub state: Option<SyncToken>,
}

/// The unit that a [`SyncToken`] covers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncScope {
    /// Every email in the account.
    Account,
    /// The emails in one mailbox.
    Mailbox(RemoteMailboxId),
}

/// Which [`SyncScope`] a backend tracks state for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncScopeKind {
    /// One state for the account (JMAP).
    Account,
    /// One state per mailbox (IMAP).
    PerMailbox,
}

/// How precisely [`MailBackend::changes`] reports what changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangeTracking {
    /// Created, updated and removed emails are listed exactly
    /// (JMAP `changes`, IMAP QRESYNC).
    Exact,
    /// Created and updated emails are listed exactly; removals are reported
    /// as the set of emails still present (IMAP CONDSTORE).
    ExactExceptRemovals,
    /// Created emails are listed; the newest of the other emails still
    /// present (all of them, or a bounded number) are reported as possibly
    /// updated, and removals as the present set (IMAP without CONDSTORE).
    Scan,
}

/// What a mail backend can do. The sync engine and the UI branch on these
/// values, never on the protocol.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MailCapabilities {
    /// The account has more than one mailbox.
    pub mailboxes: bool,
    /// One server object can be in several mailboxes at once.
    pub email_in_several_mailboxes: bool,
    pub sync_scope: SyncScopeKind,
    pub change_tracking: ChangeTracking,
    /// Keywords other than the standard ones can be stored on the server.
    pub custom_keywords: bool,
    /// Mailbox ids survive a rename. When false, a renamed mailbox appears as
    /// a removed one and a new one.
    pub stable_mailbox_ids: bool,
    /// [`EmailSummary::preview`] is filled in by the server.
    pub server_preview: bool,
    /// [`EmailSummary::thread_id`] is filled in by the server.
    pub server_threads: bool,
    /// [`MailBackend::search`] is implemented.
    pub server_search: bool,
    /// [`MailBackend::list_before`] is implemented.
    pub list_by_date: bool,
    /// [`MailBackend::list_ids`] is implemented: the backend can list every
    /// id of a mailbox, so the sync engine fills each folder to the end in
    /// the background (D49).
    pub list_ids: bool,
}

/// How a backend fetches raw messages for the prefetch (card perf-07,
/// D109). A capability: the core branches on it, never on the protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RawFetch {
    /// One group of [`MailBackend::fetch_raw_groups`] costs one request
    /// (JMAP `Blob/get`, an IMAP `UID FETCH`), not one per message.
    pub batched: bool,
    /// Requests the backend may run at once; at least 1. Background work
    /// leaves one of them to the user (D109).
    pub max_parallel: u32,
    /// Whether the speeds of D109 were measured against servers of this
    /// backend; the core paces background work by it.
    pub budget: ServerBudget,
}

/// How hard background work may press a backend's server (card perf-07,
/// D109). A capability the backend declares; the core decides the pacing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ServerBudget {
    /// The speeds were measured against this kind of server: Standard and
    /// Fast as D109 tables them.
    Measured,
    /// Not measured yet: Standard keeps the pace of D49 and Fast pauses a
    /// little after each step, one request at a time.
    #[default]
    Unmeasured,
}

impl Default for RawFetch {
    fn default() -> Self {
        Self {
            batched: false,
            max_parallel: 1,
            budget: ServerBudget::Unmeasured,
        }
    }
}

/// What one group of [`MailBackend::fetch_raw_groups`] brought.
pub type RawGroup = Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError>;

/// The answer of [`MailBackend::fetch_raw_groups`]: each group's, and the
/// requests the backend made for all of them, its fallbacks included, so
/// that the core keeps them within the speed's requests a minute (D109).
#[derive(Debug)]
pub struct RawGroups {
    pub groups: Vec<RawGroup>,
    pub requests: u32,
}

/// One mailbox of [`MailBackend::list_pages`]: where its listing
/// continues and how many pages to list at most (card perf-08).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PageAsk {
    pub mailbox: RemoteMailboxId,
    /// As for [`MailBackend::list_ids`]; `None` starts at the newest.
    pub cursor: Option<PageCursor>,
    pub pages: u32,
}

/// One page of [`MailBackend::list_pages`]: the ids it adds, with the
/// cursor after it, and the summaries of those ids when the backend got
/// them in the same request (an id removed meanwhile has none).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListedPage {
    pub page: IdPage,
    pub summaries: Option<Vec<EmailSummary>>,
}

/// The answer of [`MailBackend::list_pages`]: each mailbox's consecutive
/// pages, in the order asked, and the requests made for all of them.
#[derive(Debug)]
pub struct ListedPages {
    pub mailboxes: Vec<Result<Vec<ListedPage>, MailError>>,
    pub requests: u32,
}

/// How emails were removed since the previous state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Removed {
    /// These emails are gone.
    Listed(Vec<RemoteEmailId>),
    /// The backend cannot list removals. These are all the emails in the
    /// scope that existed at the previous state and still exist; any other
    /// email the store holds for the scope, older than the previous state,
    /// is gone.
    AllExcept(Vec<RemoteEmailId>),
}

/// Changes in one scope since a sync state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Changes {
    pub created: Vec<RemoteEmailId>,
    /// Emails whose keywords or mailboxes may have changed. With
    /// [`ChangeTracking::Scan`] these are the newest emails still present.
    pub updated: Vec<RemoteEmailId>,
    pub removed: Removed,
    pub new_state: SyncToken,
}

/// Result of asking for changes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ChangesOutcome {
    Changes(Changes),
    /// The previous state can no longer be used and every server id in the
    /// scope may now refer to a different email (IMAP UIDVALIDITY changed,
    /// JMAP `cannotCalculateChanges`). The store must resynchronise the
    /// scope from `new_state` and match emails again.
    Reset {
        new_state: SyncToken,
    },
}

/// Why a mail backend call failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailError {
    /// The server refused the credentials.
    Authentication,
    /// The connection failed or was lost.
    Network(String),
    /// The server answered with something the backend cannot use.
    Protocol(String),
    /// The id, cursor or token was not issued by this backend or is stale.
    InvalidReference(String),
    /// The backend does not support the request; callers should have checked
    /// [`MailCapabilities`].
    Unsupported(&'static str),
    /// The requested object no longer exists on the server.
    NotFound,
    /// The server refused a write, for example an invalid address or a
    /// sending identity it does not accept. Retrying does not help.
    Rejected(String),
    /// An earlier write's outcome cannot be determined any more, so the
    /// write is not repeated automatically.
    Unconfirmed,
}

impl MailError {
    /// True when the same request may succeed later without any change:
    /// the network or the server was unavailable.
    #[must_use]
    pub fn is_transient(&self) -> bool {
        matches!(self, Self::Network(_))
    }

    /// The kind of failure, for the UI to decide on without reading text.
    #[must_use]
    pub fn kind(&self) -> ErrorKind {
        match self {
            Self::Authentication => ErrorKind::Auth,
            Self::Network(_) => ErrorKind::Network,
            Self::Protocol(_)
            | Self::InvalidReference(_)
            | Self::Unsupported(_)
            | Self::NotFound
            | Self::Rejected(_)
            | Self::Unconfirmed => ErrorKind::Server,
        }
    }
}

/// What kind of failure a user-facing error is. See "Sign-in errors, stored
/// passwords and refused changes" in the architecture document.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorKind {
    /// The server refused the credentials.
    Auth,
    /// The server could not be reached.
    Network,
    /// The server answered but refused or could not do the request.
    Server,
    /// The local store, the secret store, or anything else.
    Other,
}

impl ErrorKind {
    /// The name the bridge uses.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Auth => "auth",
            Self::Network => "network",
            Self::Server => "server",
            Self::Other => "other",
        }
    }
}

impl fmt::Display for MailError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Authentication => f.write_str("the server refused the credentials"),
            Self::Network(detail) => write!(f, "network error: {detail}"),
            Self::Protocol(detail) => write!(f, "unexpected server response: {detail}"),
            Self::InvalidReference(detail) => write!(f, "invalid or stale reference: {detail}"),
            Self::Unsupported(what) => write!(f, "not supported by this backend: {what}"),
            Self::NotFound => f.write_str("the object no longer exists on the server"),
            Self::Rejected(detail) => write!(f, "the server refused the change: {detail}"),
            Self::Unconfirmed => f.write_str("an earlier attempt may have completed"),
        }
    }
}

impl std::error::Error for MailError {}

/// Read access to a mail account.
///
/// Methods take `&mut self` because a backend may hold one stateful
/// connection (IMAP selects one mailbox at a time). A JMAP backend does not
/// need it but loses nothing by it.
pub trait MailBackend {
    /// What this backend can do. Constant for the life of the connection.
    fn capabilities(&self) -> &MailCapabilities;

    /// Every mailbox in the account.
    fn list_mailboxes(&mut self) -> impl Future<Output = Result<Vec<RemoteMailbox>, MailError>>;

    /// A page of email summaries in a mailbox, newest first.
    fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> impl Future<Output = Result<EmailPage, MailError>>;

    /// Summaries of specific emails, for example after [`Self::changes`].
    /// Emails that no longer exist are left out.
    fn get_emails(
        &mut self,
        ids: &[RemoteEmailId],
    ) -> impl Future<Output = Result<Vec<EmailSummary>, MailError>>;

    /// The raw RFC 5322 message.
    fn fetch_raw(&mut self, id: &RemoteEmailId)
    -> impl Future<Output = Result<Vec<u8>, MailError>>;

    /// How this backend fetches raw messages for the prefetch (card perf-07,
    /// D109): whether one group of [`Self::fetch_raw_groups`] is one request,
    /// and how many requests it may run at once. The default: one request
    /// per message, one at a time.
    fn raw_fetch(&self) -> RawFetch {
        RawFetch::default()
    }

    /// Fetches several groups of raw messages, each as
    /// [`Self::fetch_raws`] fetches one, with at most `max_bytes` per
    /// group, and answers each group on its own, in the order given: a
    /// group that failed does not lose the others. A backend whose
    /// [`RawFetch::max_parallel`] is above 1 may fetch groups at once. The
    /// default fetches them one after another, and counts one request per
    /// group when [`RawFetch::batched`], otherwise one per message and one
    /// per group.
    fn fetch_raw_groups(
        &mut self,
        groups: &[Vec<RemoteEmailId>],
        max_bytes: u64,
    ) -> impl Future<Output = RawGroups> {
        async move {
            let batched = self.raw_fetch().batched;
            let mut out = Vec::with_capacity(groups.len());
            let mut requests: u32 = 0;
            for group in groups {
                let per = if batched {
                    1
                } else {
                    u32::try_from(group.len())
                        .unwrap_or(u32::MAX)
                        .saturating_add(1)
                };
                requests = requests.saturating_add(per);
                out.push(self.fetch_raws(group, max_bytes).await);
            }
            RawGroups {
                groups: out,
                requests,
            }
        }
    }

    /// Several raw messages at once, for the body prefetch (card ux-35,
    /// D49). The caller chooses `ids` so that their sizes as the server
    /// reported them add up to at most `max_bytes`; an implementation that
    /// fetches one at a time stops before the next one once it received
    /// `max_bytes` octets. Messages the server no longer has are left out;
    /// the others come in any order with their ids. The default calls
    /// [`Self::fetch_raw`] for each id.
    fn fetch_raws(
        &mut self,
        ids: &[RemoteEmailId],
        max_bytes: u64,
    ) -> impl Future<Output = Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError>> {
        async move {
            let mut out = Vec::with_capacity(ids.len());
            let mut received: u64 = 0;
            for id in ids {
                if received >= max_bytes {
                    break;
                }
                match self.fetch_raw(id).await {
                    Ok(raw) => {
                        received = received.saturating_add(raw.len() as u64);
                        out.push((id.clone(), raw));
                    }
                    Err(MailError::NotFound) => {}
                    Err(e) => return Err(e),
                }
            }
            Ok(out)
        }
    }

    /// The account's mailbox quota: `Limited`, `Unlimited` when the server
    /// offers quota but sets no limit on this mailbox, or `Unsupported`
    /// when it does not report quota (card p5-11, D77). Called after a
    /// sync; a failure is ignored by the caller.
    fn quota(&mut self) -> impl Future<Output = Result<crate::model::QuotaStatus, MailError>> {
        async { Ok(crate::model::QuotaStatus::Unsupported) }
    }

    /// An opaque fingerprint of the server mailbox this connection
    /// reaches, which changes when the server ids the store keeps would no
    /// longer be valid (card ux-41, D51): a JMAP backend gives its mail
    /// account id, an IMAP backend the `UIDVALIDITY` of `INBOX`. `None`
    /// when the backend has none (the default; POP3). Read after a sync and
    /// when new settings are tested.
    fn fingerprint(&mut self) -> impl Future<Output = Result<Option<String>, MailError>> {
        async { Ok(None) }
    }

    /// Accounts of other users that this account's session lists (cards
    /// p4-16, p4-17), read when the backend connected; the default is none.
    fn shared_accounts(&self) -> Vec<crate::share::SharedAccount> {
        Vec::new()
    }

    /// True when the server has a directory of principals to search and
    /// can share folders, calendars and address books with them.
    fn sharing_supported(&self) -> bool {
        false
    }

    /// Principals whose name, address or description contains `text`, at
    /// most `limit`. Fails with [`MailError::Rejected`] when the server
    /// refuses directory searches.
    fn search_principals(
        &mut self,
        _text: &str,
        _limit: u32,
    ) -> impl Future<Output = Result<Vec<crate::share::Principal>, MailError>> {
        async { Err(MailError::Unsupported("searching the directory")) }
    }

    /// The server's whole directory (card p4-21): every principal, at most
    /// `limit`, and whether that was all of them. Fails with
    /// [`MailError::Unsupported`] when the server has no directory and
    /// [`MailError::Rejected`] when it refuses to list it.
    fn list_directory(
        &mut self,
        _limit: u32,
    ) -> impl Future<Output = Result<(Vec<crate::share::Principal>, bool), MailError>> {
        async { Err(MailError::Unsupported("listing the directory")) }
    }

    /// The principals with these ids that the server knows.
    fn get_principals(
        &mut self,
        _ids: &[String],
    ) -> impl Future<Output = Result<Vec<crate::share::Principal>, MailError>> {
        async { Ok(Vec::new()) }
    }

    /// True when the server is only a place to download mail from (POP3):
    /// the local store holds the only copy of every message, so the sync
    /// engine fetches each new message's raw body together with its summary,
    /// never removes a stored message because the server no longer lists
    /// it, and tells the backend through [`Self::release_downloaded`] when
    /// the bodies are safely stored. Constant for the life of the
    /// connection. See "P6: POP3 account (early, D34)" in the architecture
    /// document.
    fn downloads_mail(&self) -> bool {
        false
    }

    /// The message's place in the order its mailbox received mail, read
    /// from its id without I/O, for rules that run on new mail once (card
    /// p5-14, D82). `None` when the backend has no such order.
    fn arrival_mark(&self, id: &RemoteEmailId) -> Option<ArrivalMark> {
        let _ = id;
        None
    }

    /// The mailboxes that are views of messages other mailboxes hold (Gmail
    /// labels, D81): every email listed in a view is also listed in one of
    /// the account's other mailboxes, whose summaries name the view among
    /// its memberships. The sync engine never lists a view or asks for its
    /// changes, the header backfill and the count check (D49) skip it, and
    /// its listing state follows the other mailboxes. Only with
    /// [`SyncScopeKind::PerMailbox`]. A backend may read the folder list
    /// to answer; the default is none.
    fn views(&mut self) -> impl Future<Output = Result<Vec<RemoteMailboxId>, MailError>> {
        async { Ok(Vec::new()) }
    }

    /// Called by the sync engine of a backend with [`Self::downloads_mail`]
    /// at the end of every sync, after the raw bodies of `downloaded` are in
    /// the store and before the new sync state is stored. The backend may
    /// delete its server copies of them (and of any it has decided to
    /// expire) and ends its session.
    fn release_downloaded(
        &mut self,
        downloaded: &[RemoteEmailId],
    ) -> impl Future<Output = Result<(), MailError>> {
        let _ = downloaded;
        async { Ok(()) }
    }

    /// The current state of a scope. Taken before an initial listing so that
    /// changes made during the listing are picked up by the next
    /// [`Self::changes`] call.
    fn current_state(
        &mut self,
        scope: &SyncScope,
    ) -> impl Future<Output = Result<SyncToken, MailError>>;

    /// What changed in a scope since `since`. Applying the result must be
    /// idempotent: an email created just before the new state was taken may
    /// be reported again next time.
    fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> impl Future<Output = Result<ChangesOutcome, MailError>>;

    /// Up to `limit` summaries in a mailbox received at or before `before`
    /// (seconds since the Unix epoch), newest first; `None` starts at the
    /// newest email. Only when [`MailCapabilities::list_by_date`] is set.
    fn list_before(
        &mut self,
        _mailbox: &RemoteMailboxId,
        _before: Option<i64>,
        _limit: u32,
    ) -> impl Future<Output = Result<Vec<EmailSummary>, MailError>> {
        async { Err(MailError::Unsupported("listing by date")) }
    }

    /// Up to `limit` ids of a mailbox, newest first, continuing after
    /// `cursor` (`None` starts at the newest). A backend may return fewer
    /// than `limit` per page without having reached the end; only
    /// [`IdPage::next`] being `None` says it did. Fails with
    /// [`MailError::InvalidReference`] for a cursor it cannot continue (a
    /// stale one), after which the listing starts again at the newest. Only
    /// when [`MailCapabilities::list_ids`] is set. See "Mail sync coverage"
    /// in the architecture document (D49).
    fn list_ids(
        &mut self,
        _mailbox: &RemoteMailboxId,
        _cursor: Option<&PageCursor>,
        _limit: u32,
    ) -> impl Future<Output = Result<IdPage, MailError>> {
        async { Err(MailError::Unsupported("listing ids")) }
    }

    /// The number of ids [`MailBackend::list_ids`] would list for a mailbox
    /// now, and the state it was counted at, for the reconciliation check
    /// (D49). Only when [`MailCapabilities::list_ids`] is set.
    fn count_ids(
        &mut self,
        _mailbox: &RemoteMailboxId,
    ) -> impl Future<Output = Result<IdCount, MailError>> {
        async { Err(MailError::Unsupported("counting ids")) }
    }

    /// Whether [`Self::list_pages`] lists several pages at once, with their
    /// summaries (card perf-08). The default: no, and the engine lists one
    /// page per step with [`Self::list_ids`].
    fn lists_pages_at_once(&self) -> bool {
        false
    }

    /// Up to `pages` consecutive pages of each asked mailbox, each of up to
    /// `limit` ids, as [`Self::list_ids`] lists them from the ask's cursor:
    /// a page's [`IdPage::next`] continues after it, and a mailbox's pages
    /// stop at its end, so fewer may come back. A backend that
    /// [`Self::lists_pages_at_once`] may send the requests at once and
    /// return the summaries with the ids; every page it returns must follow
    /// the one before without a gap, and it returns fewer pages when it
    /// cannot tell. A mailbox that failed does not lose the others. The
    /// default lists the pages one after another without summaries, one
    /// request each (card perf-08).
    fn list_pages(&mut self, asks: &[PageAsk], limit: u32) -> impl Future<Output = ListedPages> {
        async move {
            let mut mailboxes = Vec::with_capacity(asks.len());
            let mut requests: u32 = 0;
            for ask in asks {
                let mut pages: Vec<ListedPage> = Vec::new();
                let mut cursor = ask.cursor.clone();
                let mut failed = None;
                for _ in 0..ask.pages.max(1) {
                    requests = requests.saturating_add(1);
                    match self.list_ids(&ask.mailbox, cursor.as_ref(), limit).await {
                        Ok(page) => {
                            cursor.clone_from(&page.next);
                            let end = page.next.is_none();
                            pages.push(ListedPage {
                                page,
                                summaries: None,
                            });
                            if end {
                                break;
                            }
                        }
                        Err(e) => {
                            failed = Some(e);
                            break;
                        }
                    }
                }
                mailboxes.push(match failed {
                    // Pages already listed are kept; the failure comes
                    // back on the next step if it lasts.
                    Some(_) if !pages.is_empty() => Ok(pages),
                    Some(e) => Err(e),
                    None => Ok(pages),
                });
            }
            ListedPages {
                mailboxes,
                requests,
            }
        }
    }

    /// Up to `limit` summaries of emails matching the user's `text`, newest
    /// first. Only when [`MailCapabilities::server_search`] is set.
    fn search(
        &mut self,
        _text: &str,
        _limit: u32,
    ) -> impl Future<Output = Result<Vec<EmailSummary>, MailError>> {
        async { Err(MailError::Unsupported("server search")) }
    }
}

/// A change the user made to one email, as the operation queue sends it.
/// Every variant is idempotent: applying it twice has the effect of
/// applying it once. See the architecture document, "Mail MVP slice 3".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EmailChange {
    /// Sets or removes a keyword.
    Keyword { keyword: Keyword, set: bool },
    /// Removes the email from the mailboxes in `remove` and adds it to
    /// `add`. With `replace`, every other membership is removed too.
    Mailboxes {
        remove: Vec<RemoteMailboxId>,
        add: RemoteMailboxId,
        replace: bool,
    },
    /// Deletes the email permanently.
    Destroy,
}

impl EmailChange {
    /// Applies the change to an email's keywords and memberships. Returns
    /// false for [`EmailChange::Destroy`], which removes the email.
    pub fn apply(
        &self,
        keywords: &mut BTreeSet<Keyword>,
        mailboxes: &mut BTreeSet<RemoteMailboxId>,
    ) -> bool {
        match self {
            Self::Keyword { keyword, set } => {
                if *set {
                    keywords.insert(keyword.clone());
                } else {
                    keywords.remove(keyword);
                }
                true
            }
            Self::Mailboxes {
                remove,
                add,
                replace,
            } => {
                if *replace {
                    mailboxes.clear();
                } else {
                    for m in remove {
                        mailboxes.remove(m);
                    }
                }
                mailboxes.insert(add.clone());
                true
            }
            Self::Destroy => false,
        }
    }

    /// Changes that undo this one locally, as far as that is possible
    /// without the server; used only when the server's state cannot be
    /// fetched after a refusal. Empty for [`EmailChange::Destroy`].
    #[must_use]
    pub fn undo(&self) -> Vec<Self> {
        match self {
            Self::Keyword { keyword, set } => vec![Self::Keyword {
                keyword: keyword.clone(),
                set: !set,
            }],
            Self::Mailboxes { remove, add, .. } => {
                let mut undo = Vec::new();
                for (i, back) in remove.iter().enumerate() {
                    undo.push(Self::Mailboxes {
                        remove: if i == 0 {
                            vec![add.clone()]
                        } else {
                            Vec::new()
                        },
                        add: back.clone(),
                        replace: false,
                    });
                }
                undo
            }
            Self::Destroy => Vec::new(),
        }
    }
}

impl EmailChange {
    /// True when the change names the mailbox `id`.
    #[must_use]
    pub fn names_mailbox(&self, id: &RemoteMailboxId) -> bool {
        matches!(self, Self::Mailboxes { remove, add, .. } if add == id || remove.contains(id))
    }

    /// True when the change names a mailbox that exists only locally so far
    /// (its id starts with `local:`).
    #[must_use]
    pub fn names_placeholder(&self) -> bool {
        let local = |id: &RemoteMailboxId| id.0.starts_with("local:");
        matches!(self, Self::Mailboxes { remove, add, .. } if local(add) || remove.iter().any(local))
    }
}

/// A change the user made to a folder, as the operation queue sends it
/// (card p4-19). Every variant is idempotent. See the architecture document,
/// "P4: folder and list housekeeping".
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MailboxChange {
    /// Gives the folder this name and parent (rename, move, and delete into
    /// Deleted Items).
    Update {
        mailbox: RemoteMailboxId,
        name: String,
        parent: Option<RemoteMailboxId>,
    },
    /// Deletes the folders for good, in this order (deepest first), with
    /// the mail that is only in them.
    Destroy {
        mailboxes: Vec<RemoteMailboxId>,
        /// The server ids of the stored mail the change removes, when its
        /// copies may be left on a server that does not delete them with
        /// the folder (a backend that downloads mail, D74); empty
        /// otherwise. Other backends ignore it.
        emails: Vec<RemoteEmailId>,
    },
    /// Marks the folder's mail received before `before` (seconds since the
    /// Unix epoch, exclusive) as read.
    MarkRead {
        mailbox: RemoteMailboxId,
        before: i64,
    },
    /// Removes the folder's mail received before `before`: mail only in it
    /// is deleted for good, other mail leaves it. Then deletes `children`,
    /// deepest first.
    Empty {
        mailbox: RemoteMailboxId,
        before: i64,
        children: Vec<RemoteMailboxId>,
        /// As for [`Self::Destroy`]: the stored mail removed, for a backend
        /// that must delete its server copies one by one (D74).
        emails: Vec<RemoteEmailId>,
    },
    /// Shares the folder with `principal` with these rights, or stops
    /// sharing it with `None` (cards p4-16, p4-17).
    Share {
        mailbox: RemoteMailboxId,
        principal: String,
        rights: Option<crate::share::Rights>,
    },
}

impl MailboxChange {
    /// Every folder the change names.
    #[must_use]
    pub fn mailboxes(&self) -> Vec<&RemoteMailboxId> {
        match self {
            Self::Update {
                mailbox, parent, ..
            } => std::iter::once(mailbox).chain(parent).collect(),
            Self::Destroy { mailboxes, .. } => mailboxes.iter().collect(),
            Self::MarkRead { mailbox, .. } => vec![mailbox],
            Self::Empty {
                mailbox, children, ..
            } => std::iter::once(mailbox).chain(children).collect(),
            Self::Share { mailbox, .. } => vec![mailbox],
        }
    }

    /// True when the change names a folder that exists only locally so far.
    #[must_use]
    pub fn names_placeholder(&self) -> bool {
        self.mailboxes().iter().any(|m| m.0.starts_with("local:"))
    }
}

/// Writes to emails: keywords, mailbox membership and deletion.
pub trait MailChanges {
    /// Applies `change` to the email on the server. Must be safe to repeat.
    /// Fails with [`MailError::NotFound`] if the email no longer exists and
    /// with [`MailError::Rejected`] if the server refuses the change.
    fn change_email(
        &mut self,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> impl Future<Output = Result<(), MailError>>;

    /// Creates a mailbox named `name` under `parent` (at the top level when
    /// `None`) and returns it. Fails with [`MailError::Rejected`] if the
    /// server refuses, for example because the name is taken.
    fn create_folder(
        &mut self,
        _name: &str,
        _parent: Option<&RemoteMailboxId>,
    ) -> impl Future<Output = Result<RemoteMailbox, MailError>> {
        async { Err(MailError::Unsupported("creating folders")) }
    }

    /// Applies a folder change on the server (card p4-19). Must be safe to
    /// repeat: a folder that is already gone counts as destroyed, and an
    /// update that already took effect succeeds. Fails with
    /// [`MailError::Rejected`] if the server refuses.
    fn change_folder(
        &mut self,
        _change: &MailboxChange,
    ) -> impl Future<Output = Result<(), MailError>> {
        async { Err(MailError::Unsupported("changing folders")) }
    }
}

#[cfg(test)]
mod tests {
    //! An account-scoped, multi-mailbox backend in memory, standing in for
    //! JMAP. It shows that the trait does not assume IMAP's per-mailbox
    //! model; the IMAP side is tested in `nomailer-backend-imap`.

    use super::*;

    struct MemoryBackend {
        caps: MailCapabilities,
        emails: Vec<EmailSummary>,
        state: u32,
    }

    fn summary(id: &str, mailboxes: &[&str]) -> EmailSummary {
        EmailSummary {
            importance: Default::default(),
            cc: Vec::new(),
            id: RemoteEmailId(id.into()),
            mailboxes: mailboxes
                .iter()
                .map(|m| RemoteMailboxId((*m).into()))
                .collect(),
            message_id: None,
            thread_id: None,
            references: Vec::new(),
            subject: None,
            from: Vec::new(),
            to: Vec::new(),
            received_at: None,
            keywords: BTreeSet::new(),
            size: 0,
            preview: Some(String::new()),
            has_attachment: false,
        }
    }

    impl MailBackend for MemoryBackend {
        fn capabilities(&self) -> &MailCapabilities {
            &self.caps
        }

        async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
            Ok(Vec::new())
        }

        async fn list_emails(
            &mut self,
            mailbox: &RemoteMailboxId,
            page: &PageRequest,
        ) -> Result<EmailPage, MailError> {
            let emails: Vec<_> = self
                .emails
                .iter()
                .filter(|e| e.mailboxes.contains(mailbox))
                .take(page.limit as usize)
                .cloned()
                .collect();
            Ok(EmailPage {
                emails,
                next: None,
                total: None,
            })
        }

        async fn get_emails(
            &mut self,
            ids: &[RemoteEmailId],
        ) -> Result<Vec<EmailSummary>, MailError> {
            Ok(self
                .emails
                .iter()
                .filter(|e| ids.contains(&e.id))
                .cloned()
                .collect())
        }

        async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
            Err(MailError::NotFound)
        }

        async fn current_state(&mut self, scope: &SyncScope) -> Result<SyncToken, MailError> {
            match scope {
                SyncScope::Account => Ok(SyncToken(self.state.to_string())),
                SyncScope::Mailbox(_) => Err(MailError::Unsupported("per-mailbox state")),
            }
        }

        async fn changes(
            &mut self,
            _scope: &SyncScope,
            since: &SyncToken,
        ) -> Result<ChangesOutcome, MailError> {
            let new_state = SyncToken(self.state.to_string());
            Ok(if since == &new_state {
                ChangesOutcome::Changes(Changes {
                    created: Vec::new(),
                    updated: Vec::new(),
                    removed: Removed::Listed(Vec::new()),
                    new_state,
                })
            } else {
                ChangesOutcome::Reset { new_state }
            })
        }
    }

    /// Polls a future that is ready on its first poll.
    fn now<F: Future>(future: F) -> F::Output {
        use std::pin::pin;
        use std::task::{Context, Poll, Waker};
        let mut future = pin!(future);
        match future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the in-memory backend never waits"),
        }
    }

    #[test]
    fn one_email_listed_in_two_mailboxes() {
        let mut backend = MemoryBackend {
            caps: MailCapabilities {
                mailboxes: true,
                email_in_several_mailboxes: true,
                sync_scope: SyncScopeKind::Account,
                change_tracking: ChangeTracking::Exact,
                custom_keywords: true,
                stable_mailbox_ids: true,
                server_preview: true,
                server_threads: true,
                server_search: false,
                list_by_date: false,
                list_ids: false,
            },
            emails: vec![summary("e1", &["inbox", "project"])],
            state: 7,
        };
        let page = PageRequest {
            limit: 10,
            after: None,
        };
        let inbox = now(backend.list_emails(&RemoteMailboxId("inbox".into()), &page)).unwrap();
        let project = now(backend.list_emails(&RemoteMailboxId("project".into()), &page)).unwrap();
        assert_eq!(inbox.emails[0].id, project.emails[0].id);
        assert_eq!(inbox.emails[0].mailboxes.len(), 2);

        let state = now(backend.current_state(&SyncScope::Account)).unwrap();
        assert!(matches!(
            now(backend.changes(&SyncScope::Account, &state)).unwrap(),
            ChangesOutcome::Changes(_)
        ));
        assert!(matches!(
            now(backend.changes(&SyncScope::Account, &SyncToken("1".into()))).unwrap(),
            ChangesOutcome::Reset { .. }
        ));
    }

    #[test]
    fn changes_apply_and_undo() {
        let m = |id: &str| RemoteMailboxId(id.into());
        let mut keywords = BTreeSet::new();
        let mut boxes: BTreeSet<_> = [m("inbox"), m("project")].into();
        let flag = EmailChange::Keyword {
            keyword: Keyword::new(Keyword::FLAGGED),
            set: true,
        };
        assert!(flag.apply(&mut keywords, &mut boxes));
        assert!(flag.apply(&mut keywords, &mut boxes));
        assert_eq!(keywords.len(), 1);

        let to_archive = EmailChange::Mailboxes {
            remove: vec![m("inbox")],
            add: m("archive"),
            replace: false,
        };
        to_archive.apply(&mut keywords, &mut boxes);
        assert_eq!(boxes, [m("archive"), m("project")].into());
        for undo in to_archive.undo() {
            undo.apply(&mut keywords, &mut boxes);
        }
        assert_eq!(boxes, [m("inbox"), m("project")].into());

        let trash = EmailChange::Mailboxes {
            remove: vec![m("inbox"), m("project")],
            add: m("trash"),
            replace: true,
        };
        trash.apply(&mut keywords, &mut boxes);
        assert_eq!(boxes, [m("trash")].into());
        for undo in trash.undo() {
            undo.apply(&mut keywords, &mut boxes);
        }
        assert_eq!(boxes, [m("inbox"), m("project")].into());
        assert!(!EmailChange::Destroy.apply(&mut keywords, &mut boxes));
        assert!(EmailChange::Destroy.undo().is_empty());
    }

    #[test]
    fn keywords_are_lower_case() {
        assert_eq!(Keyword::new("$Seen").as_str(), Keyword::SEEN);
    }
}
