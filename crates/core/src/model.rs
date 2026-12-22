//! The data model as the store and the UI see it.
//!
//! Every entity is keyed by a local id issued by the store (architecture
//! invariant 6). Server ids appear only as opaque attributes.

use std::collections::BTreeSet;

use crate::backend::mail::{
    EmailAddress, EmailChange, Keyword, MailboxChange, MailboxRole, RemoteEmailId, RemoteMailboxId,
};
use crate::backend::pim::{PimKind, RemoteObjectId};
use crate::backend::submit::{OutgoingReport, RemoteIdentityId, WriteCheckpoint};
use crate::backend::vacation::AutoReplySettings;
use crate::pim::{CollectionId, ObjectId};

/// Local id of an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(pub i64);

/// How fast an account's background work downloads (card perf-07, D109):
/// one per account, kept on this computer. What each means is decided by
/// [`crate::prefetch::pace`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DownloadSpeed {
    /// No pause between steps, several requests at once, not slowed on
    /// battery.
    Fast,
    /// The default: short pauses, two requests at once.
    #[default]
    Standard,
    /// The pacing of D49: one step a second, one request at a time.
    Slow,
}

impl DownloadSpeed {
    /// The name the store and the bridge use.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Fast => "fast",
            Self::Standard => "standard",
            Self::Slow => "slow",
        }
    }

    /// The speed a name stands for; `None` for an unknown name.
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "fast" => Some(Self::Fast),
            "standard" => Some(Self::Standard),
            "slow" => Some(Self::Slow),
            _ => None,
        }
    }
}

/// Local id of a mailbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MailboxId(pub i64);

/// Local id of an email.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct EmailId(pub i64);

/// What is needed to create an account. It holds no secret: the password is
/// kept in the shell's secret store (invariant 8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccount {
    pub name: String,
    pub session_url: String,
    pub username: String,
}

/// A stored account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    pub id: AccountId,
    pub name: String,
    pub session_url: String,
    pub username: String,
    /// The mail backend's sync token, `None` until the first complete sync.
    pub mail_state: Option<String>,
    /// For a linked account (another user's account shared with this
    /// user, cards p4-16 and p4-17): the account it is reached through.
    pub parent: Option<AccountId>,
    /// For a linked account: the server's id of the account.
    pub remote_account: Option<String>,
    /// For a linked account: the owner's address, when known.
    pub owner_email: Option<String>,
    /// The account's colour as an index into the palette, 1 to 8
    /// (`--cal-1` to `--cal-8`); a local preference of this device (card
    /// ux-38, D50). `None` only for an account the store has not coloured.
    pub colour: Option<u8>,
    /// For a CalDAV and CardDAV account found from a mail account (card
    /// p5-15, D83): that mail account. `None` otherwise, and once the mail
    /// account is removed.
    pub paired_with: Option<AccountId>,
    /// A paired account uses its mail account's password: the shell copied
    /// it into the account's own secret item when it was added, and offers
    /// to update both together. False once the pairing ends.
    pub paired_secret: bool,
    /// Whether the account has a section in the folder pane (card ux-42,
    /// slice 7, D88); a local preference of this device. An account that is
    /// off still syncs, still counts in the unified views and keeps its rail
    /// icon.
    pub in_pane: bool,
}

/// A stored email as the same-mailbox check of card ux-41 (D51) compares
/// it with the server: its server id, `Message-ID` and size.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SampleEmail {
    pub id: RemoteEmailId,
    pub message_id: Option<String>,
    pub size: u64,
}

/// How many colours the palette has (`--cal-1` to `--cal-8`).
pub const ACCOUNT_COLOURS: u8 = 8;

/// The colour a new account gets: the first palette entry no other account
/// uses, or, with all eight taken, the entry of its place in the order
/// accounts were added (`existing` is the number of accounts already there).
#[must_use]
pub fn next_account_colour(used: &[u8], existing: usize) -> u8 {
    (1..=ACCOUNT_COLOURS)
        .find(|c| !used.contains(c))
        .unwrap_or_else(|| u8::try_from(existing % usize::from(ACCOUNT_COLOURS)).unwrap_or(0) + 1)
}

impl Account {
    /// Key under which the shell's secret store holds this account's
    /// password. A linked account uses its parent's.
    #[must_use]
    pub fn secret_key(&self) -> String {
        secret_key(self.parent.unwrap_or(self.id))
    }

    /// Whether this is a linked account: another user's account reached
    /// through `parent`.
    #[must_use]
    pub fn is_linked(&self) -> bool {
        self.parent.is_some()
    }
}

/// A linked account as the store keeps it (see
/// [`crate::share::reconcile_linked_accounts`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedAccount {
    /// The server's account id; unique among the parent's linked accounts.
    pub remote_account: String,
    pub name: String,
    pub owner_email: Option<String>,
}

/// Key under which the shell's secret store holds an account's password.
#[must_use]
pub fn secret_key(id: AccountId) -> String {
    format!("account-{}", id.0)
}

/// Prefix of the server ids the store gives folders and messages that are
/// only on this computer (local mail, card ux-41, D51): the folders of a
/// backend that downloads mail, kept after the account changed to another
/// protocol. No backend lists, compares or removes them, and changes to
/// them are applied in the store only. Distinct from `local:`, the prefix of
/// a folder waiting to be created on the server.
pub const ON_COMPUTER: &str = "computer:";

/// Server id of the parent folder "On this computer".
pub const ON_COMPUTER_ROOT: &str = "computer:root";

/// Whether a server id names a folder or message that is only on this
/// computer (see [`ON_COMPUTER`]).
#[must_use]
pub fn on_computer(remote_id: &str) -> bool {
    remote_id.starts_with(ON_COMPUTER)
}

/// Prefix of the server ids of folders the user created on an account
/// whose backend keeps its folders in the store only (POP3, card p6-03,
/// D74). The backend never lists them, so the store keeps them when a sync
/// replaces the folder list. Unlike [`ON_COMPUTER`] folders they are
/// ordinary folders of the account: rules file into them and mail moves
/// between them and the account's other folders.
pub const HERE: &str = "here:";

/// Whether a server id names a folder the user created on an account that
/// keeps its folders in the store only (see [`HERE`]).
#[must_use]
pub fn made_here(remote_id: &str) -> bool {
    remote_id.starts_with(HERE)
}

/// A stored mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mailbox {
    pub id: MailboxId,
    pub account: AccountId,
    pub remote_id: RemoteMailboxId,
    pub name: String,
    pub parent: Option<RemoteMailboxId>,
    pub role: Option<MailboxRole>,
    pub total: Option<u32>,
    pub unread: Option<u32>,
    /// How far the listing of this mailbox has gone: the oldest arrival
    /// time listed, in seconds since the Unix epoch. `None` before the
    /// first listing.
    pub list_before: Option<i64>,
    /// The listing reached the oldest email.
    pub list_complete: bool,
    /// Where the header backfill of this mailbox continues (D49): the
    /// backend's opaque cursor, `None` to start at the newest email.
    pub backfill_cursor: Option<String>,
    /// The header backfill reached the oldest email: every summary of the
    /// mailbox is stored, and new ones arrive through changes (D49).
    pub backfill_done: bool,
    /// The user's rights and who the folder is shared with, as the backend
    /// last reported them; `None` means no restriction (cards p4-16, p4-17).
    pub access: Option<crate::share::MailboxAccess>,
    /// The folder is only on this computer (card ux-41, D51): "On this
    /// computer" itself or one of its folders. Its server id starts with
    /// [`ON_COMPUTER`].
    pub local: bool,
    /// For a local folder: the role it had before it became local, so a
    /// local message deleted goes to the local Deleted Items.
    pub local_role: Option<MailboxRole>,
}

/// A row of the message list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailListItem {
    pub id: EmailId,
    pub subject: Option<String>,
    pub from: Vec<EmailAddress>,
    /// The `To` addresses, shown instead of the sender in Sent and Drafts
    /// (card ux-15).
    pub to: Vec<EmailAddress>,
    /// Seconds since the Unix epoch.
    pub received_at: Option<i64>,
    pub keywords: BTreeSet<Keyword>,
    pub preview: Option<String>,
    /// The message has a file attached, as the backend reported it; see
    /// "Message list rows: recipients and attachments" in the architecture
    /// document (card ux-18).
    pub has_attachment: bool,
    /// How important the sender marked the message (card ux-21, D67).
    pub importance: crate::importance::Importance,
    /// The email is in a folder whose role is Sent or Drafts, so a search
    /// result can show its recipients like those folders do (card ux-15).
    pub in_sent_or_drafts: bool,
}

impl EmailListItem {
    /// True when the email has not been read.
    #[must_use]
    pub fn is_unread(&self) -> bool {
        !self.keywords.contains(&Keyword::new(Keyword::SEEN))
    }

    /// True when the email is flagged.
    #[must_use]
    pub fn is_flagged(&self) -> bool {
        self.keywords.contains(&Keyword::new(Keyword::FLAGGED))
    }
}

/// Narrows a search (card p2-20). Every set field must hold; the default
/// matches everything.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SearchFilters {
    /// Only emails in this mailbox.
    pub mailbox: Option<MailboxId>,
    /// Only emails whose sender's name or address contains this text, without
    /// regard to case.
    pub from: Option<String>,
    /// Only emails the server reports as having an attachment.
    pub has_attachment: bool,
    /// Only emails not read.
    pub unread: bool,
    /// Emails that pass `unread` although they are read: those the user read
    /// while the results were shown (card ux-132, D114).
    pub held: Vec<EmailId>,
    /// Only emails with a recipient (To) whose name or address contains
    /// this text, without regard to case (card p4-19).
    pub to: Option<String>,
    /// Only emails whose subject contains this text, without regard to case.
    pub subject: Option<String>,
    /// Only flagged emails.
    pub flagged: bool,
    /// Only emails received at or after this time, in seconds since the Unix
    /// epoch.
    pub after: Option<i64>,
    /// Only emails received before this time, in seconds since the Unix epoch.
    pub before: Option<i64>,
    /// Only these emails; set by the core to apply the other filters to the
    /// server's results.
    pub within: Option<Vec<EmailId>>,
    /// Only emails with this keyword, for example a category (card p4-23).
    pub keyword: Option<Keyword>,
}

impl SearchFilters {
    /// True when no field narrows the search.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What the message list is sorted by (card p4-19).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SortKey {
    /// When the server received the message.
    #[default]
    Date,
    /// The first sender's name, or address when it has no name.
    From,
    /// The subject without `Re:`, `Fwd:` and the like.
    Subject,
    /// The size of the raw message.
    Size,
    /// Flagged messages first when descending.
    Flagged,
}

/// Which messages of a list are shown (card ux-20, D57): one choice of the
/// list header's Filter menu. The type keeps the name it had when it only
/// held the read states.
///
/// Unread means no `$seen` keyword. For a conversation list, a conversation
/// is unread when any of its messages in the folder is, and read when none
/// is, so those two choices list every conversation exactly once. For the
/// other choices a conversation matches when any of its messages in the
/// folder does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReadFilter {
    #[default]
    All,
    Unread,
    Read,
    /// Messages with the `$flagged` keyword.
    Flagged,
    /// Messages with one of the account's own addresses (an identity, the
    /// sign-in address, a shared account's owner) in `To` or `Cc`.
    ToMe,
    /// Messages the backend reports as having an attachment.
    HasAttachment,
}

impl ReadFilter {
    /// The filter is about being read or not, so [`ListSort::held`] applies.
    #[must_use]
    pub fn by_read_state(self) -> bool {
        matches!(self, Self::Unread | Self::Read)
    }
}

/// The order of the message list, and which messages it shows by read
/// state. Ties are broken by date in the same direction, then by local id,
/// so pages never overlap.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListSort<'a> {
    pub key: SortKey,
    pub descending: bool,
    /// The read-state filter; applied before paging.
    pub read: ReadFilter,
    /// Emails the user marked read or unread while the list was open (card
    /// ux-132, D114): they pass the list's read-state condition (`Unread` or
    /// `Read` here, and that of the Unread view) whatever their state, and
    /// keep the conversation they belong to listed. Every other condition,
    /// the folder among them, still applies, so an email that left the list
    /// for another reason is not listed.
    pub held: &'a [EmailId],
}

impl Default for ListSort<'_> {
    /// Newest first, every message.
    fn default() -> Self {
        Self {
            key: SortKey::Date,
            descending: true,
            read: ReadFilter::All,
            held: &[],
        }
    }
}

/// A list across accounts, defined by folder role and keyword only (card
/// ux-38, D50; invariant 5).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnifiedView {
    /// Every email in a folder with the Inbox role.
    AllInboxes,
    /// Emails without `$seen`, outside Junk, Deleted Items, Sent and Drafts.
    Unread,
    /// Emails with `$flagged`, outside Junk and Deleted Items.
    Flagged,
}

impl UnifiedView {
    /// The folder roles whose emails the view leaves out: an email in any
    /// folder with one of these roles is not listed.
    #[must_use]
    pub fn excluded_roles(self) -> &'static [crate::backend::mail::MailboxRole] {
        use crate::backend::mail::MailboxRole;
        match self {
            Self::AllInboxes => &[],
            Self::Unread => &[
                MailboxRole::Junk,
                MailboxRole::Trash,
                MailboxRole::Sent,
                MailboxRole::Drafts,
            ],
            Self::Flagged => &[MailboxRole::Junk, MailboxRole::Trash],
        }
    }
}

/// A row of a unified list: the email with the account that holds it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewEmail {
    pub account: AccountId,
    /// The folders that hold the email, in a view; empty in search results.
    /// The UI tells from them that a held row was moved (card ux-132, D114).
    pub mailboxes: Vec<MailboxId>,
    pub email: EmailListItem,
}

/// A conversation row of a unified list. Conversation ids are per account,
/// so a conversation never spans accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ViewConversation {
    pub account: AccountId,
    pub conversation: Conversation,
}

/// A row of the conversation list: the newest email of a conversation that
/// is in the mailbox, with the conversation's size in that mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conversation {
    /// The newest email of the conversation that is in the mailbox.
    pub latest: EmailListItem,
    /// Emails of the conversation that are in the mailbox.
    pub count: u32,
    /// Of those, the ones not read.
    pub unread: u32,
    /// Any of those has a file attached (card ux-18).
    pub has_attachment: bool,
    /// The size of `latest`'s raw message, its key in the Size order (card
    /// ux-19, D69).
    pub size: u64,
}

/// Where an email lives on the server, for fetching its body.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmailLocator {
    pub account: AccountId,
    pub remote_id: RemoteEmailId,
}

/// Local id of a sending identity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct IdentityId(pub i64);

/// A stored sending identity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub id: IdentityId,
    pub account: AccountId,
    pub remote_id: RemoteIdentityId,
    pub name: Option<String>,
    pub email: String,
    /// Plain-text signature; empty for none.
    pub text_signature: String,
    /// Sanitized HTML signature; empty for none.
    pub html_signature: String,
    /// The signature for replies and forwards, kept on this device only;
    /// `None` when it was never chosen.
    pub reply_signature: Option<ReplySignature>,
}

/// A signature with pictures as this device keeps it (card p2-sig-01). The
/// server holds `server_html`, the same signature without its pictures; the
/// store shows this copy while the server's signature is still that.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalSignature {
    pub text: String,
    pub html: String,
    pub server_html: String,
}

/// Which signature replies and forwards get (card p2-sig-01). A JMAP
/// identity has one signature, so this choice is local.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReplySignature {
    /// The identity's signature for new messages.
    SameAsNew,
    /// No signature.
    NoSignature,
    /// A signature of its own: sanitized HTML and the text derived from it.
    Own { text: String, html: String },
}

/// Local id of a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DraftId(pub i64);

/// Whether a draft can still be edited.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DraftStatus {
    Editing,
    /// Queued for sending; the content is frozen.
    Sending,
}

/// What the composer edits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct DraftContent {
    pub identity: Option<IdentityId>,
    pub to: Vec<EmailAddress>,
    pub cc: Vec<EmailAddress>,
    pub bcc: Vec<EmailAddress>,
    pub subject: String,
    /// The editor's HTML, sanitized by the core.
    pub body_html: String,
    /// The receipts asked for in the composer's Options (card p4-14).
    pub receipts: ReceiptRequests,
    /// The importance the message is sent with (card ux-21, D67); kept on
    /// the saved draft too.
    pub importance: crate::importance::Importance,
    /// The sensitivity the message is sent with (card ux-97, D96); kept on
    /// the saved draft too. A reply or forward starts with the original's.
    pub sensitivity: crate::sensitivity::Sensitivity,
    /// Written in plain text (card ux-97, D96): `body_html` holds one
    /// paragraph per line and the message is sent with a `text/plain` body
    /// only.
    pub plain_text: bool,
    /// Send on behalf of this address (card p4-16): it becomes From and the
    /// identity becomes Sender.
    pub on_behalf_of: Option<EmailAddress>,
}

/// The receipts a draft asks for when it is sent (card p4-14).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReceiptRequests {
    /// `Disposition-Notification-To` with the sender's address.
    pub read: bool,
    /// A delivery status notification, when the server offers them.
    pub delivery: bool,
}

impl ReceiptRequests {
    /// As stored: bit 1 the read receipt, bit 2 the delivery receipt.
    #[must_use]
    pub fn bits(self) -> i64 {
        i64::from(self.read) | i64::from(self.delivery) << 1
    }

    /// From [`Self::bits`]; other bits are ignored.
    #[must_use]
    pub fn from_bits(bits: i64) -> Self {
        Self {
            read: bits & 1 != 0,
            delivery: bits & 2 != 0,
        }
    }
}

/// The original message quoted below a reply or forward. Never edited; both
/// parts are produced by the core from the sanitized original.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Quote {
    pub html: String,
    pub text: String,
}

/// The message a reply or forward was made from, and the keyword the
/// original gets once it is sent (card p4-19): [`Keyword::ANSWERED`] or
/// [`Keyword::FORWARDED`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftSource {
    pub email: RemoteEmailId,
    pub keyword: Keyword,
}

/// A draft to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewDraft {
    pub account: AccountId,
    /// Without angle brackets.
    pub message_id: String,
    pub content: DraftContent,
    pub quote: Option<Quote>,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    /// The message a reply or forward answers.
    pub source: Option<DraftSource>,
    /// Milliseconds since the Unix epoch.
    pub now: i64,
}

/// A stored draft, with what is known about its copies on the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub id: DraftId,
    pub account: AccountId,
    pub message_id: String,
    pub content: DraftContent,
    pub quote: Option<Quote>,
    pub in_reply_to: Vec<String>,
    pub references: Vec<String>,
    /// The message a reply or forward answers.
    pub source: Option<DraftSource>,
    /// The copy the last confirmed save created.
    pub remote_id: Option<RemoteEmailId>,
    /// Point after which unconfirmed copies may exist; see
    /// [`Draft::unconfirmed`].
    pub checkpoint: Option<WriteCheckpoint>,
    /// An attempt after `checkpoint` has an unknown outcome.
    pub unconfirmed: bool,
    pub status: DraftStatus,
    /// Release time of a send chosen by the user (send later, undo send),
    /// in seconds since the Unix epoch; `None` for an immediate send.
    pub send_at: Option<i64>,
    /// The server's id of the submission that holds this message until
    /// `send_at`; set once the server accepted it.
    pub held: Option<String>,
    /// Milliseconds since the Unix epoch.
    pub updated_at: i64,
}

/// Local id of a file attached to a draft.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AttachmentId(pub i64);

/// A file attached to a draft. The content is kept by the store and read
/// separately; it is uploaded to the server whenever the draft is written.
#[derive(Clone, PartialEq, Eq)]
pub struct DraftAttachment {
    pub id: AttachmentId,
    /// A safe file name.
    pub name: String,
    pub content_type: String,
    pub size: usize,
}

impl std::fmt::Debug for DraftAttachment {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // The name may identify the user's files; keep it out of logs.
        f.debug_struct("DraftAttachment")
            .field("id", &self.id)
            .field("size", &self.size)
            .finish()
    }
}

/// What the store holds about an account's automatic replies.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AutoRepliesState {
    /// The account's server offers automatic replies.
    pub supported: bool,
    pub settings: AutoReplySettings,
}

/// The Sieve script the account's rules are read from and written to (D72).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum RulesScript {
    /// No script is active and there is no `nomailer-rules`.
    #[default]
    None,
    /// The active script, whatever its name, or `nomailer-rules` when
    /// nothing is active.
    Script {
        name: String,
        text: String,
        active: bool,
    },
    /// The server's own automatic-reply script is active; `ours` is the
    /// text of `nomailer-rules`, if it exists, which the dialog edits.
    Reserved {
        name: String,
        text: String,
        ours: Option<String>,
    },
    /// The account's rules run on this computer (card p6-02, D73): their
    /// text is in [`crate::shell::Store::local_rules`]. `server` is the
    /// name and text of the server's active Sieve script when it could be
    /// read, for the warning about filters that keep mail from the Inbox.
    /// `arrival`: they apply to mail the server holds, through the queue,
    /// once a sync stored it (card p5-14, D82), not while it is downloaded.
    Local {
        server: Option<(String, String)>,
        arrival: bool,
    },
}

/// Where the local rules of an account that runs them on arrival (card
/// p5-14, D82) stopped: the epoch and the highest place handled (see
/// [`crate::backend::mail::ArrivalMark`]), and when they last ran
/// (milliseconds since the Unix epoch).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArrivalState {
    pub epoch: String,
    pub mark: u64,
    pub at: i64,
}

/// A queued save of the rules (card p5-09, D72): what to write, and what
/// the server must still hold for it to be written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesSave {
    /// The script written.
    pub script: String,
    /// The script that was active when the user saved.
    pub active_before: Option<String>,
    /// Make `script` the active script.
    pub activate: bool,
    /// The text of `script` the server held; `None`: it did not exist.
    pub expected: Option<String>,
    /// The text the edit was made on, and the edit, for applying it again
    /// when the server's script changed.
    pub base: String,
    pub edit: crate::rules::script::RulesEdit,
    /// The new text.
    pub text: String,
    /// A save queued before D72, with its agreement to replace another
    /// active script: it is written as `nomailer-rules` without comparing
    /// texts, as p2-03 did.
    pub legacy: Option<bool>,
}

/// What the store holds about an account's rules.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesState {
    /// The account's server stores Sieve scripts.
    pub supported: bool,
    /// The Sieve extensions the server accepts.
    pub extensions: Vec<String>,
    /// What goes between folder names in a rule's folder path; see
    /// [`crate::backend::sieve::SieveScripts::sieve_folder_separator`].
    pub folder_separator: String,
    pub script: RulesScript,
}

/// A read receipt waiting to be sent (card p4-14).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PendingReport {
    /// The message the receipt answers; its `$mdnsent` change is queued
    /// before the receipt.
    pub email: RemoteEmailId,
    pub report: OutgoingReport,
    /// Point after which a copy may exist; see [`Self::unconfirmed`].
    pub checkpoint: Option<WriteCheckpoint>,
    /// An attempt after `checkpoint` has an unknown outcome.
    pub unconfirmed: bool,
}

/// Local id of a queued operation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct OperationId(pub i64);

/// What a queued operation does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OperationKind {
    /// Store the draft's current content on the server.
    SaveDraft(DraftId),
    /// Send the draft.
    Send(DraftId),
    /// Cancel a send the server holds until its release time, and make the
    /// message a draft again (send later).
    CancelScheduled(DraftId),
    /// Remove a deleted draft's copies from the server. The local draft is
    /// already gone, so the operation carries what the backend needs.
    DiscardDraft {
        message_id: String,
        remote_id: Option<RemoteEmailId>,
        unconfirmed_since: Option<WriteCheckpoint>,
    },
    /// Change an email's keywords or mailboxes, or delete it (slice 3).
    /// The change is already applied in the store.
    ChangeEmail {
        email: RemoteEmailId,
        change: EmailChange,
    },
    /// Replace the account's automatic reply settings. The settings are
    /// already stored locally.
    SetAutoReplies(AutoReplySettings),
    /// Rename, move or delete a folder, mark its mail read or empty it
    /// (card p4-19). The change is already applied in the store.
    ChangeMailbox { change: MailboxChange },
    /// Create a folder (card p2-22). A placeholder folder with the remote id
    /// `temp` is already stored locally; it takes the server's id when the
    /// folder exists.
    CreateMailbox {
        temp: RemoteMailboxId,
        name: String,
        parent: Option<RemoteMailboxId>,
    },
    /// Replace the signatures of one identity. They are already stored
    /// locally.
    SetSignature {
        identity: IdentityId,
        text: String,
        html: String,
    },
    /// File a template or quick text on the server (card ux-57). Reads the
    /// item's latest state when it runs.
    SaveTemplate(crate::templates::TemplateId),
    /// Remove the server copy of a deleted template or quick text.
    DeleteTemplate { remote: RemoteEmailId },
    /// Write the account's rules script (D72). The new text is already
    /// stored locally; it is written only if the server still holds what
    /// the save expects.
    SetRules { save: Box<RulesSave> },
    /// Create or update an event or contact card from its stored body and
    /// local patch (P3). Reads the object's latest state when it runs.
    /// `notify` asks the server to send invitations or updates to the
    /// attendees.
    SaveObject { object: ObjectId, notify: bool },
    /// Send a calendar's colour, chosen locally, to the server. Reads the
    /// collection's pending colour when it runs.
    SaveCollection(CollectionId),
    /// Create a calendar or address book the user asked for (card ux-80).
    /// `collection` is the placeholder row shown meanwhile; the name, the
    /// colour and the key are kept here too, so a refused create can be
    /// offered again after the placeholder is gone. The key names the
    /// collection on the server, so a create repeated after a lost answer
    /// finds the one it made.
    CreateCollection {
        collection: CollectionId,
        kind: PimKind,
        name: String,
        color: Option<String>,
        key: String,
    },
    /// Send a read receipt (an MDN) with a null envelope sender and file
    /// its copy in Sent (card p4-14).
    SendReport(Box<PendingReport>),
    /// Remove an event or card from the server; the object is already
    /// hidden locally and is removed when the server confirms.
    DestroyObject {
        object: ObjectId,
        kind: PimKind,
        remote: RemoteObjectId,
        /// Ask the server to send cancellations to the attendees.
        notify: bool,
    },
}

impl OperationKind {
    /// A setting or email change the user made. It is applied locally
    /// first, waits for working credentials instead of failing, and has
    /// its local effect undone when the server refuses it.
    #[must_use]
    pub fn is_user_change(&self) -> bool {
        matches!(
            self,
            Self::ChangeEmail { .. }
                | Self::ChangeMailbox { .. }
                | Self::CreateMailbox { .. }
                | Self::SetAutoReplies(_)
                | Self::SetSignature { .. }
                | Self::SaveTemplate(_)
                | Self::DeleteTemplate { .. }
                | Self::SetRules { .. }
                | Self::SaveObject { .. }
                | Self::SaveCollection(_)
                | Self::CreateCollection { .. }
                | Self::DestroyObject { .. }
        )
    }

    /// A change to an event or contact card, run by `pim::ops::run_due`
    /// rather than the mail queue's `run_due`.
    #[must_use]
    pub fn is_pim(&self) -> bool {
        matches!(
            self,
            Self::SaveObject { .. }
                | Self::SaveCollection(_)
                | Self::CreateCollection { .. }
                | Self::DestroyObject { .. }
        )
    }

    /// The draft the operation reads, if it still exists locally.
    #[must_use]
    pub fn draft(&self) -> Option<DraftId> {
        match self {
            Self::SaveDraft(d) | Self::Send(d) | Self::CancelScheduled(d) => Some(*d),
            Self::DiscardDraft { .. }
            | Self::SendReport(_)
            | Self::ChangeEmail { .. }
            | Self::ChangeMailbox { .. }
            | Self::CreateMailbox { .. }
            | Self::SetAutoReplies(_)
            | Self::SetSignature { .. }
            | Self::SaveTemplate(_)
            | Self::DeleteTemplate { .. }
            | Self::SetRules { .. }
            | Self::SaveObject { .. }
            | Self::SaveCollection(_)
            | Self::CreateCollection { .. }
            | Self::DestroyObject { .. } => None,
        }
    }
}

/// Where an operation is in its life. A finished operation is deleted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OperationState {
    Pending,
    /// Being attempted. Found on start only after a crash; then retried.
    InFlight,
    /// Refused or unconfirmed; waits for the user.
    Failed,
}

/// A stored operation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Operation {
    pub id: OperationId,
    pub account: AccountId,
    pub kind: OperationKind,
    pub state: OperationState,
    pub attempts: u32,
    /// Milliseconds since the Unix epoch.
    pub next_attempt_at: i64,
    /// User-facing text of the last failure. Never contains message
    /// content, addresses or credentials.
    pub last_error: Option<String>,
}

/// How full an account's mailbox is, from the server's quota (card p4-15).
/// Sizes are in bytes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaUsage {
    pub used: u64,
    /// The limit above which the server refuses new mail.
    pub hard_limit: u64,
    /// A limit below `hard_limit` from which the server restricts some
    /// operations, when it sets one.
    pub soft_limit: Option<u64>,
    /// A limit from which the server advises a warning, when it sets one.
    pub warn_limit: Option<u64>,
}

/// What an account's server says about mailbox space (card p5-11, D77).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaStatus {
    /// The server sets a limit on mail bytes.
    Limited(QuotaUsage),
    /// The server offers quota but this mailbox has no limit.
    Unlimited,
    /// The server does not report quota, or it was never read.
    Unsupported,
}

impl QuotaStatus {
    /// The usage when a limit is set.
    #[must_use]
    pub fn limited(self) -> Option<QuotaUsage> {
        match self {
            Self::Limited(q) => Some(q),
            _ => None,
        }
    }
}

impl QuotaUsage {
    /// Percent of the hard limit in use, rounded down; 100 when the limit
    /// is zero.
    #[must_use]
    pub fn percent(&self) -> u8 {
        if self.hard_limit == 0 {
            return 100;
        }
        let p = u128::from(self.used) * 100 / u128::from(self.hard_limit);
        u8::try_from(p.min(100)).unwrap_or(100)
    }

    /// The level the UI shows: a warning from 90 percent (or the server's
    /// own warning limit, when that comes first), an error at the limit.
    #[must_use]
    pub fn level(&self) -> QuotaLevel {
        if self.used >= self.hard_limit {
            QuotaLevel::Full
        } else if self.percent() >= 90
            || self.warn_limit.is_some_and(|w| w > 0 && self.used >= w)
            || self.soft_limit.is_some_and(|s| s > 0 && self.used >= s)
        {
            QuotaLevel::Near
        } else {
            QuotaLevel::Ok
        }
    }
}

/// See [`QuotaUsage::level`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QuotaLevel {
    Ok,
    Near,
    Full,
}

#[cfg(test)]
mod quota_tests {
    use super::*;

    #[test]
    fn the_status_gives_the_usage_only_when_limited() {
        let q = quota(1, 2);
        assert_eq!(QuotaStatus::Limited(q).limited(), Some(q));
        assert_eq!(QuotaStatus::Unlimited.limited(), None);
        assert_eq!(QuotaStatus::Unsupported.limited(), None);
    }

    fn quota(used: u64, hard: u64) -> QuotaUsage {
        QuotaUsage {
            used,
            hard_limit: hard,
            soft_limit: None,
            warn_limit: None,
        }
    }

    #[test]
    fn the_level_turns_at_ninety_percent_and_at_the_limit() {
        assert_eq!(quota(0, 1000).level(), QuotaLevel::Ok);
        assert_eq!(quota(899, 1000).level(), QuotaLevel::Ok);
        assert_eq!(quota(900, 1000).level(), QuotaLevel::Near);
        assert_eq!(quota(999, 1000).level(), QuotaLevel::Near);
        assert_eq!(quota(1000, 1000).level(), QuotaLevel::Full);
        assert_eq!(quota(1500, 1000).level(), QuotaLevel::Full);
        assert_eq!(quota(1500, 1000).percent(), 100, "capped");
        assert_eq!(quota(1, 3).percent(), 33, "rounded down");
        assert_eq!(quota(5, 0).level(), QuotaLevel::Full, "no room at all");
    }

    #[test]
    fn the_servers_own_limits_can_warn_earlier() {
        let mut q = quota(500, 1000);
        q.warn_limit = Some(400);
        assert_eq!(q.level(), QuotaLevel::Near);
        q.warn_limit = None;
        q.soft_limit = Some(500);
        assert_eq!(q.level(), QuotaLevel::Near);
        // A limit of zero means none was meant.
        q.soft_limit = Some(0);
        assert_eq!(q.level(), QuotaLevel::Ok);
    }
}
