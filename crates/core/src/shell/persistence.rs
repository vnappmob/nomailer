//! Persistence supplied by the shell.
//!
//! The store is SQLite on desktop and in memory on the web, initially (see
//! the architecture document, "Store" and "Mail MVP slice 1"). The trait is
//! synchronous: SQLite calls are local and short, and an in-memory store
//! needs no I/O.

use std::fmt;

use crate::backend::mail::{
    EmailAddress, EmailChange, EmailSummary, MailboxChange, RemoteEmailId, RemoteMailbox,
    RemoteMailboxId,
};
use crate::backend::submit::{RemoteIdentity, WriteCheckpoint};
use crate::backend::vacation::AutoReplySettings;
use crate::model::{
    Account, AccountId, ArrivalState, AttachmentId, AutoRepliesState, Conversation, Draft,
    DraftAttachment, DraftContent, DraftId, EmailId, EmailListItem, EmailLocator, Identity,
    IdentityId, ListSort, LocalSignature, Mailbox, MailboxId, NewAccount, NewDraft, Operation,
    OperationId, PendingReport, QuotaStatus, ReadFilter, ReplySignature, RulesSave, RulesScript,
    RulesState, SearchFilters, UnifiedView, ViewEmail,
};
use crate::pending::{ReadMark, ServerFolders};
use crate::rules::Candidate;
use crate::templates::{Template, TemplateId};

/// Why a store operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError(pub String);

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "local store error: {}", self.0)
    }
}

impl std::error::Error for StoreError {}

/// What local threading needs of one stored email (see
/// [`crate::thread`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ThreadingRow {
    pub email: EmailId,
    pub message_id: Option<String>,
    /// The stored parent chain ([`EmailSummary::references`]).
    pub references: Vec<String>,
    pub subject: Option<String>,
    pub received_at: Option<i64>,
    pub thread_id: Option<String>,
}

/// Emails of one base subject received in a time range, both ends
/// included.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubjectWindow {
    /// As returned by [`crate::thread::base_subject`].
    pub base: String,
    pub from: i64,
    pub to: i64,
}

/// Which stored emails [`Store::threading_rows`] returns: the union of
/// every part.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ThreadingLookup {
    /// Up to this many emails without a thread id, newest first.
    pub unthreaded: u32,
    /// Emails whose message id is one of these, or whose references hold
    /// one of these.
    pub ids: Vec<String>,
    /// Emails with one of these thread ids.
    pub thread_ids: Vec<String>,
    /// Emails whose base subject and date fall in one of these windows.
    pub subjects: Vec<SubjectWindow>,
}

/// Which emails [`Store::emails_without_body`] returns: those of one account
/// without a stored body, for the body prefetch (card ux-35, D49).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BodyQuery {
    /// Only emails received at or after this time (Unix seconds); an email
    /// without a time is then left out. `None` for any time.
    pub received_since: Option<i64>,
    /// An email is left out unless it is in at least one mailbox whose role
    /// is not one of these (it may also be in one that is).
    pub skip_roles: Vec<crate::backend::mail::MailboxRole>,
    /// Only emails of at most this many octets by the server's size.
    pub max_size: u64,
    /// At most this many emails, newest first.
    pub limit: u32,
    /// Only emails in this mailbox, when set (the recent mail of the Inbox,
    /// card perf-07, D109).
    pub mailbox: Option<MailboxId>,
}

/// One body of a batch for [`Store::set_raw_bodies`].
#[derive(Debug, Clone, Copy)]
pub struct BodyWrite<'a> {
    pub email: EmailId,
    /// The raw RFC 5322 message.
    pub raw: &'a [u8],
    /// Its search text, as [`crate::message::search_text`] gives it.
    pub text: &'a str,
}

/// One email [`Store::emails_without_body`] returned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyCandidate {
    pub email: EmailId,
    /// The size the server reported, in octets.
    pub size: u64,
    pub received_at: Option<i64>,
}

/// An account's body window and cache limit (D49), with how far the
/// prefetch may go back once the limit forced it to stop. A linked account
/// has its parent's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyPolicy {
    /// Bodies are prefetched for mail of the last this many months; 0 for
    /// all mail.
    pub window_months: u32,
    /// The most the bodies of the account and its linked accounts may take,
    /// in MiB.
    pub cache_mb: u64,
    /// Set when eviction had to remove bodies inside the window: mail
    /// received at or before this time (Unix seconds) is no longer
    /// prefetched, so the window is in effect shorter. Cleared when the
    /// window or the limit changes.
    pub cut: Option<i64>,
    /// How fast the background downloads (card perf-07, D109); set apart
    /// from the window and the limit, and never clears the cut.
    pub speed: crate::model::DownloadSpeed,
}

impl Default for BodyPolicy {
    fn default() -> Self {
        Self {
            window_months: 3,
            cache_mb: 2048,
            cut: None,
            speed: crate::model::DownloadSpeed::Standard,
        }
    }
}

/// What [`Store::evict_bodies`] removes (D49, "Body cache and eviction").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Eviction<'a> {
    /// Remove bodies until the group's bodies take at most this many
    /// octets, or nothing more may be removed.
    pub target: u64,
    /// Mail received before this time (Unix seconds) is outside the body
    /// window; `None` when the window is all mail.
    pub window_start: Option<i64>,
    /// Bodies inside the window are removed only if their email was
    /// received before this time; `None` allows any. Bodies outside the
    /// window are removed first in any case.
    pub in_window_before: Option<i64>,
    /// Never removed: the bodies of emails with a queued change.
    pub keep: &'a [EmailId],
}

/// What [`Store::evict_bodies`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Evicted {
    pub count: usize,
    pub freed: u64,
    /// The newest receipt time among the removed bodies inside the window,
    /// if any were removed there.
    pub newest_in_window: Option<i64>,
    /// What the group's bodies take afterwards, in octets.
    pub usage: u64,
}

/// Durable storage for the data model. The UI reads only from it.
///
/// Implementations must not store secrets (invariant 8).
pub trait Store {
    /// Creates an account and returns its local id.
    fn create_account(&self, account: &NewAccount) -> Result<AccountId, StoreError>;

    /// Replaces the linked accounts of `parent` (cards p4-16, p4-17) with
    /// `linked`, matched by `remote_account`, in one transaction: new ones
    /// are created, matching ones get the new name and owner address, and
    /// ones not in `linked` are deleted with everything stored for them.
    /// Returns the ids of the accounts created. Changes nothing when
    /// `parent` does not exist or is itself linked.
    fn replace_linked_accounts(
        &self,
        parent: AccountId,
        linked: &[crate::model::LinkedAccount],
    ) -> Result<Vec<AccountId>, StoreError>;

    /// Adds or updates principals the server reported for `account`.
    fn upsert_principals(
        &self,
        account: AccountId,
        principals: &[crate::share::Principal],
    ) -> Result<(), StoreError>;

    /// The principals stored for `account`, by name.
    fn principals(&self, account: AccountId) -> Result<Vec<crate::share::Principal>, StoreError>;

    /// Stores the directory listing of `account` (card p4-21): every
    /// principal in `listed` is added or updated and marked as listed. When
    /// `complete`, principals not in `listed` are marked as not listed;
    /// they are kept, since shares may name them.
    fn replace_directory(
        &self,
        account: AccountId,
        listed: &[crate::share::Principal],
        complete: bool,
    ) -> Result<(), StoreError>;

    /// The listed principals of `account`, by name.
    fn directory(&self, account: AccountId) -> Result<Vec<crate::share::Principal>, StoreError>;

    /// Records what the last directory listing of `account` found, and when.
    fn set_directory_state(
        &self,
        account: AccountId,
        state: crate::directory::DirectoryState,
        at: i64,
    ) -> Result<(), StoreError>;

    /// The recorded directory state of `account`, if any.
    fn directory_state(
        &self,
        account: AccountId,
    ) -> Result<Option<crate::directory::DirectoryInfo>, StoreError>;

    /// Removes an account and everything stored for it.
    fn delete_account(&self, account: AccountId) -> Result<(), StoreError>;

    /// Every account, oldest first.
    fn accounts(&self) -> Result<Vec<Account>, StoreError>;

    /// The ids of every account in the order the user chose (card ux-38,
    /// D50): the accounts given to `set_account_order` in that order, then
    /// the others oldest first. A local preference of this device; never
    /// sent to a server.
    fn account_order(&self) -> Result<Vec<AccountId>, StoreError>;

    /// Records the order of the given accounts. Accounts left out (linked
    /// accounts, which follow their parent, or accounts added later) come
    /// after them, oldest first. Unknown ids are ignored.
    fn set_account_order(&self, order: &[AccountId]) -> Result<(), StoreError>;

    /// Sets the account's colour, 1 to 8 (an index into the palette; card
    /// ux-38, D50), or `None` to give it the colour a new account would get.
    /// A local preference of this device; never sent to a server. Unknown
    /// accounts are ignored; a colour outside 1 to 8 is an error.
    fn set_account_colour(&self, account: AccountId, colour: Option<u8>) -> Result<(), StoreError>;

    /// Shows or hides the account in the folder pane (card ux-42, slice 7,
    /// D88). A local preference of this device; never sent to a server.
    /// Unknown accounts are ignored.
    fn set_account_in_pane(&self, account: AccountId, in_pane: bool) -> Result<(), StoreError>;

    /// Pairs the account with the mail account it was found from (card
    /// p5-15, D83), or ends the pairing with `None`; `same_secret` records
    /// that it uses that account's password (always false without a pair).
    /// Unknown accounts are ignored; pairing an account with itself is an
    /// error. Removing the mail account ends the pairing.
    fn set_account_pairing(
        &self,
        account: AccountId,
        paired_with: Option<AccountId>,
        same_secret: bool,
    ) -> Result<(), StoreError>;

    /// Changes the account's display name. Unknown accounts are ignored.
    fn rename_account(&self, account: AccountId, name: &str) -> Result<(), StoreError>;

    /// One account, or `None` if it does not exist.
    fn account(&self, account: AccountId) -> Result<Option<Account>, StoreError>;

    /// Records the mail sync token. `None` forces an initial sync next time.
    fn set_mail_state(&self, account: AccountId, state: Option<&str>) -> Result<(), StoreError>;

    // Changing an account's settings (card ux-41, D51).

    /// The opaque server fingerprint the backend reported after the
    /// account's last successful sync, or `None` when none was reported.
    fn server_fingerprint(&self, account: AccountId) -> Result<Option<String>, StoreError>;

    /// Records the server fingerprint. Unknown accounts are ignored.
    fn set_server_fingerprint(
        &self,
        account: AccountId,
        fingerprint: Option<&str>,
    ) -> Result<(), StoreError>;

    /// Replaces the account's connection settings (the server address and
    /// the user name) for the same mailbox, and sets or clears the mark
    /// that a new password waits in the secret store's staging item.
    /// Everything else the account holds is kept. Unknown accounts are
    /// ignored.
    fn change_connection(
        &self,
        account: AccountId,
        session_url: &str,
        username: &str,
        pending_secret: bool,
    ) -> Result<(), StoreError>;

    /// Whether a new password waits in the staging item (D51, "Saving").
    fn pending_secret(&self, account: AccountId) -> Result<bool, StoreError>;

    /// Clears the staging mark once the password was moved into place.
    fn clear_pending_secret(&self, account: AccountId) -> Result<(), StoreError>;

    /// Up to `limit` of a mailbox's emails, newest first, with the fields
    /// the same-mailbox check compares.
    fn email_samples(
        &self,
        mailbox: MailboxId,
        limit: u32,
    ) -> Result<Vec<crate::model::SampleEmail>, StoreError>;

    /// Replaces the account's mailboxes with `mailboxes`, matched by server
    /// id. Local ids of mailboxes that remain are kept; mailboxes that are
    /// gone are removed with their memberships, except folders only on this
    /// computer ([`crate::model::ON_COMPUTER`]), folders waiting to be
    /// created and folders the user made on an account that keeps its
    /// folders in the store ([`crate::model::HERE`]).
    fn replace_mailboxes(
        &self,
        account: AccountId,
        mailboxes: &[RemoteMailbox],
    ) -> Result<(), StoreError>;

    /// The account's mailboxes.
    fn mailboxes(&self, account: AccountId) -> Result<Vec<Mailbox>, StoreError>;

    /// The server ids of the emails stored in `mailbox` that are in no
    /// mailbox outside `within` (server ids), and, with `before`, received
    /// before that time (seconds since the Unix epoch, exclusive): the mail
    /// a deletion of those folders for good removes (card p6-03, D74).
    fn emails_only_in(
        &self,
        mailbox: MailboxId,
        within: &[RemoteMailboxId],
        before: Option<i64>,
    ) -> Result<Vec<RemoteEmailId>, StoreError>;

    /// Inserts or updates emails, matched by server id, and replaces their
    /// mailbox memberships. Memberships in mailboxes the store does not know
    /// are skipped.
    fn upsert_emails(&self, account: AccountId, emails: &[EmailSummary]) -> Result<(), StoreError>;

    // Server answers and the user's changes (card ux-129). Anything read
    // from a server is stored through these, never through
    // `replace_mailboxes` and `upsert_emails`, so that nobody reads an email
    // in the state before a change the user made.

    /// Called before a request whose answer will be stored, by
    /// [`crate::pending::ServerRead`]. Until [`Self::end_server_read`] with
    /// the same mark, the store remembers the changes that finish
    /// ([`Self::finish_operation`] of an operation in flight, and
    /// [`Self::complete_mailbox_creation`]). In memory only.
    fn begin_server_read(&self) -> Result<ReadMark, StoreError>;

    fn end_server_read(&self, mark: ReadMark);

    /// Stores emails the server answered to a request sent at `asked`, as
    /// [`Self::upsert_emails`] does, with the user's changes applied that
    /// are waiting, in flight, or finished since `asked`
    /// ([`crate::pending::UserChanges::lay_over`]), in one transaction. An
    /// email the user deleted for good is not stored. Folder counts are not
    /// touched.
    fn store_server_emails(
        &self,
        account: AccountId,
        emails: &[EmailSummary],
        asked: ReadMark,
    ) -> Result<(), StoreError>;

    /// Stores a folder list the server answered to a request sent at
    /// `asked`, as [`Self::replace_mailboxes`] does, with the same changes
    /// applied to the folders, to their counts
    /// ([`crate::pending::UserChanges::folders`]) and to the emails given
    /// with it, in one transaction. A folder created for the user since
    /// `asked` is kept.
    fn store_server_mailboxes(
        &self,
        account: AccountId,
        folders: &ServerFolders<'_>,
        asked: ReadMark,
    ) -> Result<(), StoreError>;

    /// The emails stored before `until` with a change in flight or finished
    /// over an answer that did not show it
    /// ([`crate::pending::LaidOver::hidden`]), those of
    /// [`Self::read_emails_again`] and of [`Self::undo_email_change`]. The
    /// next sync reads them again, so that a change made elsewhere after the
    /// user's wins in the end. In memory only; clearing the account's mail,
    /// rebuilding or deleting the account forgets them, with the server ids
    /// they name.
    fn hidden_emails(
        &self,
        account: AccountId,
        until: ReadMark,
    ) -> Result<Vec<RemoteEmailId>, StoreError>;

    /// Forgets the emails [`Self::hidden_emails`] returned for `until`.
    fn forget_hidden_emails(&self, account: AccountId, until: ReadMark) -> Result<(), StoreError>;

    /// Adds to [`Self::hidden_emails`] those of `emails` with a change that is
    /// waiting, in flight, or finished since `asked`: kept although an answer
    /// to a request sent then no longer lists them.
    fn read_emails_again(
        &self,
        account: AccountId,
        emails: &[RemoteEmailId],
        asked: ReadMark,
    ) -> Result<(), StoreError>;

    /// The emails with a change that is waiting, in flight, or finished
    /// since `asked`.
    fn emails_with_changes(
        &self,
        account: AccountId,
        asked: ReadMark,
    ) -> Result<Vec<RemoteEmailId>, StoreError>;

    /// Applies `undo` to a stored email as [`Self::apply_email_change`]
    /// does, then the changes that are waiting or in flight, its own and those
    /// of whole folders ([`crate::pending::undo_changes`]), in one
    /// transaction. The result is a guess at the server's state, so the
    /// email is added to [`Self::hidden_emails`].
    fn undo_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        undo: &[EmailChange],
    ) -> Result<(), StoreError>;

    /// Removes emails by server id, with their bodies. Unknown ids are
    /// ignored. Returns how many stored emails were removed.
    fn remove_emails(&self, account: AccountId, ids: &[RemoteEmailId])
    -> Result<usize, StoreError>;

    /// Removes every email of the account, with their bodies, and forgets
    /// how far each mailbox was listed or backfilled and each mailbox's
    /// sync token.
    fn clear_emails(&self, account: AccountId) -> Result<(), StoreError>;

    /// A page of a mailbox's emails in the order of `sort` (card p4-19).
    fn emails_in_mailbox(
        &self,
        mailbox: MailboxId,
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError>;

    /// A page of a unified view over `accounts` in the order of `sort`
    /// (card ux-38, D50): every email that the view's folder role or
    /// keyword selects in those accounts, once each, with its account.
    /// Accounts not given are left out; none given lists nothing.
    fn emails_in_view(
        &self,
        view: UnifiedView,
        accounts: &[AccountId],
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<ViewEmail>, StoreError>;

    /// The `limit` newest emails of a mailbox with the fields a rule looks at
    /// (card p2-23), newest first.
    fn rule_candidates(&self, mailbox: MailboxId, limit: u32)
    -> Result<Vec<Candidate>, StoreError>;

    /// A page of a mailbox's conversations, newest first. A conversation is
    /// listed when at least one of its emails is in the mailbox (invariant
    /// 6); its row is the newest of those, and the counts cover those only.
    /// Emails without a conversation id are conversations of one.
    fn conversations_in_mailbox(
        &self,
        mailbox: MailboxId,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Conversation>, StoreError> {
        self.conversations_by_read(mailbox, ReadFilter::All, offset, limit)
    }

    /// [`Self::conversations_in_mailbox`] limited by read state (card
    /// ux-20, D57): `Unread` lists the conversations with at least one
    /// unread email in the mailbox, `Read` those with none. A row is still
    /// the conversation's newest email in the mailbox, with its own counts.
    fn conversations_by_read(
        &self,
        mailbox: MailboxId,
        read: ReadFilter,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Conversation>, StoreError> {
        let sort = ListSort {
            read,
            ..ListSort::default()
        };
        self.conversations_sorted(mailbox, sort, offset, limit)
    }

    /// A page of a mailbox's conversations in the order of `sort` (card
    /// ux-19, D69), limited by `sort.read` as in
    /// [`Self::conversations_by_read`]. Every key is the row's own: the
    /// newest email of the conversation in the mailbox. Ties are broken by
    /// that email's date, then local id, in the same direction, as in
    /// [`Self::emails_in_mailbox`]; pinned conversations come first.
    fn conversations_sorted(
        &self,
        mailbox: MailboxId,
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Conversation>, StoreError>;

    /// Every stored email of the conversation `email` belongs to, in any
    /// mailbox, oldest first; just `email` if it has no conversation id.
    fn conversation_of(&self, email: EmailId) -> Result<Vec<EmailListItem>, StoreError>;

    /// Server ids of up to `limit` stored emails that have no conversation
    /// id, newest first: rows stored before schema version 5.
    fn emails_without_thread(
        &self,
        account: AccountId,
        limit: u32,
    ) -> Result<Vec<RemoteEmailId>, StoreError>;

    /// The threading inputs of the account's emails that `lookup` selects,
    /// each email once, in no particular order.
    fn threading_rows(
        &self,
        account: AccountId,
        lookup: &ThreadingLookup,
    ) -> Result<Vec<ThreadingRow>, StoreError>;

    /// Sets the thread ids computed by local threading. Emails of other
    /// accounts and unknown emails are ignored.
    fn set_thread_ids(
        &self,
        account: AccountId,
        threads: &[(EmailId, String)],
    ) -> Result<(), StoreError>;

    /// One email's list fields, or `None` if it does not exist.
    fn email(&self, email: EmailId) -> Result<Option<EmailListItem>, StoreError>;

    /// Where an email lives on the server, or `None` if it does not exist.
    fn email_locator(&self, email: EmailId) -> Result<Option<EmailLocator>, StoreError>;

    /// Sets every mailbox's total and unread counts of the account from the
    /// stored emails, for a backend that cannot report counts (POP3).
    fn recount_mailboxes(&self, account: AccountId) -> Result<(), StoreError>;

    /// The local id of the email with this server id, or `None`.
    fn email_by_remote(
        &self,
        account: AccountId,
        remote: &RemoteEmailId,
    ) -> Result<Option<EmailId>, StoreError>;

    /// The stored raw message, or `None` if it has not been fetched.
    fn raw_body(&self, email: EmailId) -> Result<Option<Vec<u8>>, StoreError>;

    /// Whether the reader chose "Show images" for this email. A local
    /// preference: it is never sent to the server.
    fn images_shown(&self, email: EmailId) -> Result<bool, StoreError>;

    /// Remembers that the reader chose "Show images" for this email, so it
    /// opens with its remote images from now on (where the policy allows
    /// asking). It goes when the email is removed.
    fn show_images(&self, email: EmailId) -> Result<(), StoreError>;

    /// Stores the raw message of an email, fetched at `fetched_at` (Unix
    /// seconds), with its size. The time the body was last opened is
    /// cleared.
    fn set_raw_body(&self, email: EmailId, raw: &[u8], fetched_at: i64) -> Result<(), StoreError>;

    /// Records that the reader opened an email at `at` (Unix seconds), for
    /// the eviction order of the body cache (D49). Does nothing when its
    /// body is not stored.
    fn set_body_opened(&self, email: EmailId, at: i64) -> Result<(), StoreError>;

    /// Records whether an email has a file attached, for backends whose
    /// summaries cannot tell and whose sync downloads the whole message
    /// (POP3, card ux-18). An unknown email is ignored.
    fn set_has_attachment(&self, email: EmailId, value: bool) -> Result<(), StoreError>;

    /// The account's emails whose raw message is not stored, as `query`
    /// selects them, newest first. For the body prefetch (card ux-35, D49).
    fn emails_without_body(
        &self,
        account: AccountId,
        query: &BodyQuery,
    ) -> Result<Vec<BodyCandidate>, StoreError>;

    /// The body window and cache limit of an account; a linked account has
    /// its parent's. Defaults for an unknown account.
    fn body_policy(&self, account: AccountId) -> Result<BodyPolicy, StoreError>;

    /// Sets the body window and cache limit of an account (a linked
    /// account's parent's), and clears the cut, so that the prefetch starts
    /// again. Unknown accounts are ignored.
    fn set_body_policy(
        &self,
        account: AccountId,
        window_months: u32,
        cache_mb: u64,
    ) -> Result<(), StoreError>;

    /// Sets how fast the account's background work downloads (a linked
    /// account's parent's), without clearing the cut (card perf-07, D109).
    /// Unknown accounts are ignored.
    fn set_download_speed(
        &self,
        account: AccountId,
        speed: crate::model::DownloadSpeed,
    ) -> Result<(), StoreError>;

    /// Stores a batch of raw messages fetched at `fetched_at`, each with its
    /// search text, as [`Store::set_raw_body`] and [`Store::set_body_text`]
    /// do one at a time (card perf-07, D109). A store that can, writes the
    /// whole batch in one transaction; the default stores them one by one.
    fn set_raw_bodies(&self, bodies: &[BodyWrite<'_>], fetched_at: i64) -> Result<(), StoreError> {
        for b in bodies {
            self.set_raw_body(b.email, b.raw, fetched_at)?;
            self.set_body_text(b.email, b.text)?;
        }
        Ok(())
    }

    /// Records the cut of [`BodyPolicy::cut`] on the account (a linked
    /// account's parent).
    fn set_body_cut(&self, account: AccountId, cut: Option<i64>) -> Result<(), StoreError>;

    /// The octets the stored bodies of an account and of every account
    /// linked to the same parent take (D40, D49).
    fn body_usage(&self, account: AccountId) -> Result<u64, StoreError>;

    /// The octets of searchable body text the store keeps for an account
    /// and every account linked to the same parent (card ux-36, D49). It is
    /// not part of [`Store::body_usage`] and eviction never removes it. A
    /// store that indexes no body text reports 0.
    fn search_text_usage(&self, account: AccountId) -> Result<u64, StoreError>;

    /// Removes stored bodies of an account and of every account linked to
    /// the same parent, in one transaction, until they take at most
    /// `eviction.target` octets (D49): first bodies of mail received before
    /// the window (or with no time), least recently opened first (one never
    /// opened counts as opened when fetched); then bodies inside the
    /// window, oldest received first, only of mail received before
    /// `in_window_before`. Never removed: bodies of emails in a Drafts
    /// mailbox and of the emails in `keep`. Only the raw message goes; the
    /// summary and the searchable text stay. The caller never asks for an
    /// account that downloads its mail (POP3), whose store holds the only
    /// copy.
    fn evict_bodies(&self, account: AccountId, eviction: &Eviction) -> Result<Evicted, StoreError>;

    // Identities, drafts and the operation queue (slice 2). Every method
    // that changes a draft and the queue together does so in one
    // transaction, so a crash never leaves one without the other.

    /// Replaces the account's identities, matched by server id. Local ids of
    /// identities that remain are kept.
    fn replace_identities(
        &self,
        account: AccountId,
        identities: &[RemoteIdentity],
    ) -> Result<(), StoreError>;

    /// The account's identities, in server order, with their signatures.
    fn identities(&self, account: AccountId) -> Result<Vec<Identity>, StoreError>;

    /// Stores new signatures for an identity and queues sending them, due
    /// at `now`, in one transaction. A waiting or failed earlier save of the
    /// same identity is dropped. Returns false, changing nothing, if the
    /// identity does not exist. `replace_identities` keeps the stored
    /// signatures of an identity whose save is waiting.
    fn queue_signature(
        &self,
        identity: IdentityId,
        text: &str,
        html: &str,
        now: i64,
    ) -> Result<bool, StoreError>;

    /// The account's templates and quick text, by name.
    fn templates(&self, account: AccountId) -> Result<Vec<Template>, StoreError>;

    fn template(&self, id: TemplateId) -> Result<Option<Template>, StoreError>;

    fn template_by_uid(
        &self,
        account: AccountId,
        uid: &str,
    ) -> Result<Option<Template>, StoreError>;

    /// Inserts the item (its `id` is ignored) or, when the account already
    /// has its `uid`, replaces that row, and queues
    /// [`crate::model::OperationKind::SaveTemplate`] due at `now` in the
    /// same transaction. A waiting or failed earlier save of the item is
    /// dropped. Returns the item's id.
    fn queue_template(&self, item: &Template, now: i64) -> Result<TemplateId, StoreError>;

    /// Removes the item and its waiting saves, and queues
    /// [`crate::model::OperationKind::DeleteTemplate`] when it has a server
    /// copy. An item that does not exist is skipped.
    fn queue_template_delete(&self, id: TemplateId, now: i64) -> Result<(), StoreError>;

    /// Inserts or replaces a row by `uid` without queueing anything: what a
    /// sync read from the server. Returns the item's id.
    fn save_template_row(&self, item: &Template) -> Result<TemplateId, StoreError>;

    fn remove_template_row(&self, id: TemplateId) -> Result<(), StoreError>;

    /// Records the server copy the row is in step with.
    fn set_template_remote(
        &self,
        id: TemplateId,
        remote: Option<&RemoteEmailId>,
    ) -> Result<(), StoreError>;

    /// Stores or, with `None`, removes the identity's local copy of a
    /// signature with pictures. `identities` returns its `html` and `text`
    /// in place of the stored signature while that is still `server_html`.
    /// Returns false, changing nothing, if the identity does not exist.
    fn set_local_signature(
        &self,
        identity: IdentityId,
        local: Option<&LocalSignature>,
    ) -> Result<bool, StoreError>;

    /// Stores the identity's choice of signature for replies and forwards.
    /// It is local: nothing is queued and `replace_identities` keeps it.
    /// Returns false, changing nothing, if the identity does not exist.
    fn set_reply_signature(
        &self,
        identity: IdentityId,
        reply: &ReplySignature,
    ) -> Result<bool, StoreError>;

    /// Creates a draft without queueing anything; it reaches the server on
    /// its first save.
    fn create_draft(&self, draft: &NewDraft) -> Result<DraftId, StoreError>;

    /// One draft, or `None` if it does not exist.
    fn draft(&self, draft: DraftId) -> Result<Option<Draft>, StoreError>;

    /// The account's drafts, oldest first.
    fn drafts(&self, account: AccountId) -> Result<Vec<Draft>, StoreError>;

    /// The local draft whose `Message-ID` matches a stored email's.
    fn draft_for_email(&self, email: EmailId) -> Result<Option<DraftId>, StoreError>;

    /// Replaces an editable draft's content and makes sure one save is
    /// queued, due at `now`. Returns false, changing nothing, if the draft
    /// is gone or no longer editable.
    fn save_draft(
        &self,
        draft: DraftId,
        content: &DraftContent,
        now: i64,
    ) -> Result<bool, StoreError>;

    /// Removes an editable draft's quote (card ux-91, D89). Returns false,
    /// changing nothing, if the draft is gone or no longer editable.
    fn drop_draft_quote(&self, draft: DraftId) -> Result<bool, StoreError>;

    /// Replaces an editable draft's content, freezes it, drops its queued
    /// saves and queues the send, due at `now`. `send_at` is the release
    /// time in seconds, kept on the draft; the send operation does not send
    /// before it. Returns false, changing nothing, if the draft is gone or
    /// no longer editable.
    fn queue_send(
        &self,
        draft: DraftId,
        content: &DraftContent,
        now: i64,
        send_at: Option<i64>,
    ) -> Result<bool, StoreError>;

    /// Records that the server accepted the send of `draft` and holds it
    /// until its release time as submission `submission`; the send
    /// operation is finished by the caller. The draft stays, frozen, until
    /// [`Self::purge_released`] or [`Self::reopen_held`].
    fn record_send_held(&self, draft: DraftId, submission: &str) -> Result<(), StoreError>;

    /// Makes a draft whose send the server held editable again after the
    /// submission was cancelled: its server copy is `remote_id`, and the
    /// release time and the hold are cleared. Drops its queued
    /// `CancelScheduled` operation. Returns false if the draft is gone.
    fn reopen_held(&self, draft: DraftId, remote_id: &RemoteEmailId) -> Result<bool, StoreError>;

    /// Deletes the drafts held on the server whose release time, in
    /// seconds, is before `before`, and returns how many.
    fn purge_released(&self, before: i64) -> Result<usize, StoreError>;

    /// Queues the cancellation of a send held on the server, due at `now`.
    /// Returns false if the draft is not held.
    fn queue_cancel_scheduled(&self, draft: DraftId, now: i64) -> Result<bool, StoreError>;

    /// The mailbox quota last read from the account's server;
    /// `Unsupported` when none was stored.
    fn quota(&self, account: AccountId) -> Result<QuotaStatus, StoreError>;

    /// Replaces the account's stored quota; `Unsupported` removes it.
    fn set_quota(&self, account: AccountId, quota: QuotaStatus) -> Result<(), StoreError>;

    /// Makes a draft whose send failed or is still waiting editable again
    /// and drops that send. A send that is in flight cannot be taken back.
    /// Returns false if the draft is gone or its send is not failed or
    /// waiting.
    fn reopen_draft(&self, draft: DraftId) -> Result<bool, StoreError>;

    /// Deletes a draft with its queued operations and, if it may have
    /// copies on the server, queues their removal, due at `now`.
    fn queue_discard(&self, draft: DraftId, now: i64) -> Result<(), StoreError>;

    /// Moves an editable draft to another account in one transaction (card
    /// ux-10): creates `new` with copies of the old draft's attachments and
    /// queues its save, then deletes the old draft as `queue_discard` does,
    /// queueing the removal of copies it may have on its account's server.
    /// All due at `new.now`. Returns the new draft, or `None`, changing
    /// nothing, if the old draft is gone or no longer editable.
    fn move_draft(&self, draft: DraftId, new: &NewDraft) -> Result<Option<DraftId>, StoreError>;

    /// Queues the removal of draft copies of `message_id` whose local draft
    /// is already gone, due at `now`.
    fn queue_discard_copies(
        &self,
        account: AccountId,
        message_id: &str,
        remote_id: Option<&RemoteEmailId>,
        unconfirmed_since: Option<&WriteCheckpoint>,
        now: i64,
    ) -> Result<(), StoreError>;

    /// Records the checkpoint before an attempt on a draft and whether an
    /// attempt after it is unconfirmed.
    fn set_draft_checkpoint(
        &self,
        draft: DraftId,
        checkpoint: Option<&WriteCheckpoint>,
        unconfirmed: bool,
    ) -> Result<(), StoreError>;

    /// Records a confirmed save: the new copy and the checkpoint after it.
    /// Returns false if the draft no longer exists.
    fn record_draft_saved(
        &self,
        draft: DraftId,
        remote_id: &RemoteEmailId,
        checkpoint: &WriteCheckpoint,
    ) -> Result<bool, StoreError>;

    /// Attaches a file to an editable draft and makes sure one save is
    /// queued, due at `now`. Returns `None`, changing nothing, if the draft
    /// is gone or no longer editable.
    fn add_draft_attachment(
        &self,
        draft: DraftId,
        name: &str,
        content_type: &str,
        data: &[u8],
        now: i64,
    ) -> Result<Option<AttachmentId>, StoreError>;

    /// Removes a file from an editable draft and makes sure one save is
    /// queued. Returns false if the draft is gone or no longer editable.
    fn remove_draft_attachment(
        &self,
        draft: DraftId,
        attachment: AttachmentId,
        now: i64,
    ) -> Result<bool, StoreError>;

    /// The files attached to a draft, oldest first, without content.
    fn draft_attachments(&self, draft: DraftId) -> Result<Vec<DraftAttachment>, StoreError>;

    /// The content of an attached file.
    fn draft_attachment_data(
        &self,
        attachment: AttachmentId,
    ) -> Result<Option<Vec<u8>>, StoreError>;

    /// Deletes a draft that was sent, with its operations.
    fn delete_draft(&self, draft: DraftId) -> Result<(), StoreError>;

    /// Pending operations due at `now`, oldest first, across accounts.
    fn due_operations(&self, now: i64) -> Result<Vec<Operation>, StoreError>;

    /// When the next pending operation is due, if any.
    fn next_due(&self) -> Result<Option<i64>, StoreError>;

    /// The account's operations in every state, oldest first.
    fn operations(&self, account: AccountId) -> Result<Vec<Operation>, StoreError>;

    /// Marks an operation in flight and counts the attempt. Returns false if
    /// it is gone or no longer pending (dropped or superseded meanwhile).
    fn begin_attempt(&self, op: OperationId) -> Result<bool, StoreError>;

    /// Deletes a finished operation.
    fn finish_operation(&self, op: OperationId) -> Result<(), StoreError>;

    /// Puts an operation back to pending, due at `next_attempt_at`.
    fn defer_operation(
        &self,
        op: OperationId,
        next_attempt_at: i64,
        error: &str,
    ) -> Result<(), StoreError>;

    /// Marks an operation failed; it waits for the user.
    fn fail_operation(&self, op: OperationId, error: &str) -> Result<(), StoreError>;

    /// Makes a draft's failed operations pending and due at `now`.
    fn retry_draft_operations(&self, draft: DraftId, now: i64) -> Result<(), StoreError>;

    /// Makes the account's pending operations due at `now` at the latest.
    fn wake_operations(&self, account: AccountId, now: i64) -> Result<(), StoreError>;

    /// Puts operations left in flight by a crash back to pending. Called once
    /// on start, before the queue runs.
    fn reset_in_flight(&self) -> Result<(), StoreError>;

    // Email changes, older pages and search (slice 3).

    /// One mailbox, or `None` if it does not exist.
    fn mailbox(&self, mailbox: MailboxId) -> Result<Option<Mailbox>, StoreError>;

    /// The server ids of the mailboxes a stored email is in.
    fn email_mailboxes(&self, email: EmailId) -> Result<Vec<RemoteMailboxId>, StoreError>;

    /// Applies a change to a stored email: its keywords, its memberships
    /// and the stored counts of the mailboxes involved; a destroy removes
    /// it. Memberships in mailboxes the store does not know are skipped.
    /// Returns false, changing nothing, if the email is not stored.
    fn apply_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<bool, StoreError>;

    /// Applies a change as [`Store::apply_email_change`] does and queues it,
    /// due at `now`, in one transaction. A keyword change drops a waiting
    /// change of the same keyword on the same email. Returns false, changing
    /// nothing, if the email is not stored.
    fn queue_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        change: &EmailChange,
        now: i64,
    ) -> Result<bool, StoreError>;

    // Folder changes (card p4-19).

    /// Applies a folder change to the store (see "P4: folder and list
    /// housekeeping" in the architecture document): an update renames or
    /// moves the folder; a destroy removes the folders with the emails that
    /// are only in them; marking read sets `$seen` on the folder's emails
    /// received before the bound; emptying removes the folder's emails
    /// received before the bound (or only their membership, for emails also
    /// in another folder) and the children. Counts are adjusted as for
    /// email changes. Folders the store does not know are skipped; applying
    /// a change twice has no further effect.
    fn apply_mailbox_change(
        &self,
        account: AccountId,
        change: &MailboxChange,
    ) -> Result<(), StoreError>;

    /// Applies a change as [`Store::apply_mailbox_change`] does and queues
    /// it, due at `now`, in one transaction. An update drops a waiting
    /// update of the same folder; marking read drops a waiting mark of the
    /// same folder if nothing was queued after it.
    fn queue_mailbox_change(
        &self,
        account: AccountId,
        change: &MailboxChange,
        now: i64,
    ) -> Result<(), StoreError>;

    /// As [`Store::queue_mailbox_change`], and stores `local_rules` as the
    /// account's local rules in the same transaction: rules that follow a
    /// renamed or moved folder (card p6-03, D74).
    fn queue_mailbox_change_with_rules(
        &self,
        account: AccountId,
        change: &MailboxChange,
        local_rules: &str,
        now: i64,
    ) -> Result<(), StoreError>;

    // Folder creation (card p2-22).

    /// Stores a placeholder folder named `name` under `parent` and queues
    /// creating it, due at `now`, in one transaction. The placeholder's
    /// remote id starts with `local:` until the server's id replaces it.
    /// Returns `None`, changing nothing, if the account or the parent does
    /// not exist.
    fn queue_create_mailbox(
        &self,
        account: AccountId,
        name: &str,
        parent: Option<MailboxId>,
        now: i64,
    ) -> Result<Option<Mailbox>, StoreError>;

    /// Gives the placeholder `temp` the identity of the folder the server
    /// created: the stored folder, its children, its emails and the waiting
    /// operations that name it all move to the server's id. If a sync has
    /// already stored the folder, the placeholder is merged into it.
    fn complete_mailbox_creation(
        &self,
        account: AccountId,
        temp: &RemoteMailboxId,
        created: &RemoteMailbox,
    ) -> Result<(), StoreError>;

    /// Removes a placeholder folder the server refused to create, with its
    /// children.
    fn discard_placeholder_mailbox(
        &self,
        account: AccountId,
        temp: &RemoteMailboxId,
    ) -> Result<(), StoreError>;

    // Automatic replies (card p2-08).

    /// What the store holds about the account's automatic replies, or
    /// `None` if no sync has looked at them yet.
    fn auto_replies(&self, account: AccountId) -> Result<Option<AutoRepliesState>, StoreError>;

    /// Records whether the account offers automatic replies, keeping any
    /// stored settings.
    fn set_auto_replies_support(
        &self,
        account: AccountId,
        supported: bool,
    ) -> Result<(), StoreError>;

    /// Stores the settings the server holds and marks the account as
    /// supporting them.
    fn replace_auto_replies(
        &self,
        account: AccountId,
        settings: &AutoReplySettings,
    ) -> Result<(), StoreError>;

    /// Stores new settings and queues sending them, due at `now`, in one
    /// transaction. A waiting or failed earlier save is dropped. Returns
    /// false, changing nothing, if the account does not exist.
    fn queue_auto_replies(
        &self,
        account: AccountId,
        settings: &AutoReplySettings,
        now: i64,
    ) -> Result<bool, StoreError>;

    // Rules as Sieve (card p2-03).

    /// What the store holds about the account's rules, or `None` if no sync
    /// has looked at them yet.
    fn rules(&self, account: AccountId) -> Result<Option<RulesState>, StoreError>;

    /// Stores what the server holds: whether it offers Sieve, its
    /// extensions, what separates nested folder names in a rule and the
    /// script in effect.
    fn replace_rules(
        &self,
        account: AccountId,
        supported: bool,
        extensions: &[String],
        folder_separator: &str,
        script: &RulesScript,
    ) -> Result<(), StoreError>;

    /// Stores the save's text as the active script `save.script` and queues
    /// the save, due at `now`, in one transaction (D72). A waiting or
    /// failed earlier save is dropped. Returns false, changing nothing, if
    /// the account does not exist.
    fn queue_rules(
        &self,
        account: AccountId,
        save: &RulesSave,
        now: i64,
    ) -> Result<bool, StoreError>;

    /// The text of the account's rules that run on this computer (card
    /// p6-02, D73), or `None` if none were saved. Kept apart from what the
    /// server holds, so a sync or a change of protocol never replaces it.
    fn local_rules(&self, account: AccountId) -> Result<Option<String>, StoreError>;

    /// Stores the text of the account's local rules. Returns false,
    /// changing nothing, if the account does not exist.
    fn set_local_rules(&self, account: AccountId, text: &str) -> Result<bool, StoreError>;

    /// Where the account's rules that run on arrival stopped (card p5-14,
    /// D82), or `None` when there is no mark.
    fn arrival_mark(&self, account: AccountId) -> Result<Option<ArrivalState>, StoreError>;

    /// Records, or with `None` drops, the account's arrival mark. Returns
    /// false, changing nothing, if the account does not exist.
    fn set_arrival_mark(
        &self,
        account: AccountId,
        state: Option<&ArrivalState>,
    ) -> Result<bool, StoreError>;

    /// The mailbox's own sync token, for backends that keep sync state per
    /// mailbox (D21); `None` before its first complete listing.
    fn mailbox_sync_state(&self, mailbox: MailboxId) -> Result<Option<String>, StoreError>;

    /// Records the mailbox's sync token. `None` makes the next sync list
    /// the mailbox from scratch.
    fn set_mailbox_sync_state(
        &self,
        mailbox: MailboxId,
        state: Option<&str>,
    ) -> Result<(), StoreError>;

    /// Server ids of every stored email in the mailbox.
    fn remote_ids_in_mailbox(&self, mailbox: MailboxId) -> Result<Vec<RemoteEmailId>, StoreError>;

    /// Records how far a mailbox's listing has gone.
    fn set_mailbox_listing(
        &self,
        mailbox: MailboxId,
        before: Option<i64>,
        complete: bool,
    ) -> Result<(), StoreError>;

    /// Records how far a mailbox's header backfill has gone (D49): the
    /// backend's cursor for the next page, and whether it reached the
    /// oldest email.
    fn set_mailbox_backfill(
        &self,
        mailbox: MailboxId,
        cursor: Option<&str>,
        done: bool,
    ) -> Result<(), StoreError>;

    /// The stored count and the server's total at which the last repair of
    /// each of the account's mailboxes ended without making them agree
    /// (card ux-39, D49), so the check does not repeat it until either
    /// changes. Mailboxes without such counts are left out.
    fn repaired_counts(
        &self,
        account: AccountId,
    ) -> Result<Vec<(MailboxId, u32, Option<u32>)>, StoreError>;

    /// Records the counts a repair of the mailbox ended at, or forgets them
    /// with `None`. [`Store::clear_emails`] forgets them too.
    fn set_repaired_counts(
        &self,
        mailbox: MailboxId,
        counts: Option<(u32, Option<u32>)>,
    ) -> Result<(), StoreError>;

    /// The ids of `ids` that the account has no stored email for, in the
    /// order given (the backfill's lacking-ids query, D49).
    fn missing_remote_ids(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<RemoteEmailId>, StoreError>;

    /// How many stored emails each of the account's mailboxes holds, for
    /// the backfill's progress (D49). Mailboxes without emails may be left
    /// out.
    fn mailbox_stored_counts(
        &self,
        account: AccountId,
    ) -> Result<Vec<(MailboxId, u32)>, StoreError>;

    /// Stores the searchable plain text of an email's body.
    fn set_body_text(&self, email: EmailId, text: &str) -> Result<(), StoreError>;

    /// The account's emails that match `query` and `filters`, newest first.
    /// `query` is an FTS5 expression built by the core from quoted strings
    /// only; without one, the filters alone select the emails.
    fn search_emails(
        &self,
        account: AccountId,
        query: Option<&str>,
        filters: &SearchFilters,
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError>;

    /// The senders of the account's `scan` newest stored emails, newest
    /// first, each address once (compared without regard to case). For
    /// recipient suggestions; reads only the store.
    fn recent_senders(
        &self,
        account: AccountId,
        scan: u32,
    ) -> Result<Vec<EmailAddress>, StoreError>;

    /// The addresses of the From and To fields of the account's `scan`
    /// newest stored emails, each once (compared without regard to case),
    /// with the name last seen, the date of the newest email naming it and
    /// the number of emails naming it, newest address first. For recipient
    /// suggestions (card ux-95, D90); reads only the store.
    fn recent_correspondents(
        &self,
        account: AccountId,
        scan: u32,
    ) -> Result<Vec<Correspondent>, StoreError>;

    /// Stops suggesting `email` for `account` until an email naming it newer
    /// than `at` (seconds since the epoch) is stored. A local preference of
    /// the device: never sent to a server, not queued (card ux-95, D90).
    fn dismiss_suggestion(
        &self,
        account: AccountId,
        email: &str,
        at: i64,
    ) -> Result<(), StoreError>;

    /// The dismissed suggestions of the account: lower-case address and the
    /// time it was dismissed.
    fn dismissed_suggestions(&self, account: AccountId) -> Result<Vec<(String, i64)>, StoreError>;

    /// The account's emails sent from or to any of `addresses` (lower
    /// case), newest first, at most `limit`. Answered from an index on the
    /// address, not by scanning the mailbox. Only the From and To fields are
    /// known to the store; Cc and Bcc are not matched.
    fn emails_with_addresses(
        &self,
        account: AccountId,
        addresses: &[String],
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError>;

    /// Stored emails by server id, in the order given; unknown ids are
    /// skipped.
    fn emails_by_remote(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<EmailListItem>, StoreError>;

    // Receipts and follow-up flags (cards p4-14 and p4-23).

    /// The account's emails with a keyword that starts with `prefix` (lower
    /// case), newest first; for example the follow-up reminders.
    fn emails_with_keyword_prefix(
        &self,
        account: AccountId,
        prefix: &str,
    ) -> Result<Vec<EmailListItem>, StoreError>;

    /// Queues a read receipt as [`crate::model::OperationKind::SendReport`],
    /// due at `now`.
    fn queue_report(
        &self,
        account: AccountId,
        report: &PendingReport,
        now: i64,
    ) -> Result<(), StoreError>;

    /// Records the checkpoint of a queued report and whether an attempt
    /// after it has an unknown outcome, as [`Store::set_draft_checkpoint`]
    /// does for a draft. An operation that is gone is skipped.
    fn set_report_checkpoint(
        &self,
        op: OperationId,
        checkpoint: Option<&WriteCheckpoint>,
        unconfirmed: bool,
    ) -> Result<(), StoreError>;

    // Changing an account's settings: a moved mailbox and local mail (card
    // ux-41, D51, slices 3 to 5). See "Changing an account's settings" in
    // the architecture document.

    /// The server id, `Message-ID` and size of each stored email of the
    /// account among `ids`; ids not stored are left out.
    fn samples_by_remote(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<crate::model::SampleEmail>, StoreError>;

    /// Drops the store's copy of the server's data for the account and
    /// rewrites what is kept as `plan` says, in one transaction (D51, "The
    /// rebuild"): folders and messages that are not local mail, bodies,
    /// quota, directory, principals, calendars and contacts (except the new
    /// objects `plan` holds), linked accounts with their rows, identities
    /// (their signatures held by address), the sync token and fingerprint;
    /// with `plan.keep_downloaded`, the account's folders become local
    /// folders under "On this computer" first.
    fn rebuild_account(
        &self,
        account: AccountId,
        plan: &crate::account_change::RebuildPlan,
    ) -> Result<(), StoreError>;

    /// The account's held keyword changes, oldest first.
    fn held_changes(
        &self,
        account: AccountId,
    ) -> Result<Vec<crate::account_change::HeldChange>, StoreError>;

    /// Removes held changes (applied, or dismissed by the user).
    fn remove_held_changes(&self, ids: &[i64]) -> Result<(), StoreError>;

    /// Marks held changes as dropped: their message never appeared.
    fn drop_held_changes(&self, ids: &[i64]) -> Result<(), StoreError>;

    /// The account's emails with this `Message-ID` that are not local mail.
    fn emails_by_message_id(
        &self,
        account: AccountId,
        message_id: &str,
    ) -> Result<Vec<EmailId>, StoreError>;

    /// The number and stored size of the account's local mail (messages in
    /// folders on this computer).
    fn local_mail_usage(&self, account: AccountId) -> Result<(u32, u64), StoreError>;

    /// Local messages of the account whose `Message-ID` and size match a
    /// message of the account on the server (D51, "Duplicates").
    fn local_duplicates(&self, account: AccountId) -> Result<Vec<EmailId>, StoreError>;

    /// Deletes local messages of the account for good; other ids are left
    /// alone. Returns how many were deleted.
    fn delete_local_emails(&self, account: AccountId, ids: &[EmailId])
    -> Result<usize, StoreError>;

    /// Whether the account holds a local message with this `Message-ID`
    /// and size (a backend that downloads mail, downloading everything on
    /// a new server again, records such a message as seen).
    fn has_local_copy(
        &self,
        account: AccountId,
        message_id: &str,
        size: u64,
    ) -> Result<bool, StoreError>;

    /// For a backend that downloads mail, moved to another server: the
    /// downloaded mail becomes local folders under "On this computer" (its
    /// server ids name nothing there), its pending email and folder changes
    /// are dropped (made in the store already), the sync token is replaced
    /// by `state`, and `connection` is saved, in one transaction.
    fn restart_downloads(
        &self,
        account: AccountId,
        state: Option<&str>,
        connection: Option<&crate::account_change::NewConnection>,
    ) -> Result<(), StoreError>;
}

/// An address seen in the From or To field of stored emails (card ux-95).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Correspondent {
    pub address: EmailAddress,
    /// Date of the newest email that names the address; 0 when unknown.
    pub last_at: i64,
    /// Emails in the scan that name the address.
    pub count: u32,
}

/// Counts the addresses of emails read newest first, for
/// [`Store::recent_correspondents`]; shared by the stores so both answer the
/// same way.
#[derive(Default)]
pub struct RecipientTally {
    order: Vec<String>,
    seen: std::collections::HashMap<String, Correspondent>,
}

impl RecipientTally {
    /// Records one email: its addresses (an address named twice in one
    /// email counts once) and its date. Emails must be added newest first,
    /// so the first name and date seen for an address are the newest.
    pub fn add(&mut self, addresses: &[EmailAddress], at: i64) {
        let mut here = std::collections::HashSet::new();
        for a in addresses {
            let key = a.email.trim().to_lowercase();
            if key.is_empty() || !here.insert(key.clone()) {
                continue;
            }
            match self.seen.get_mut(&key) {
                Some(c) => c.count += 1,
                None => {
                    self.order.push(key.clone());
                    self.seen.insert(
                        key,
                        Correspondent {
                            address: a.clone(),
                            last_at: at,
                            count: 1,
                        },
                    );
                }
            }
        }
    }

    /// The addresses, newest first.
    #[must_use]
    pub fn finish(mut self) -> Vec<Correspondent> {
        let seen = &mut self.seen;
        self.order.iter().filter_map(|k| seen.remove(k)).collect()
    }
}
