//! The backend of one account: JMAP, IMAP + SMTP, POP3 + SMTP or a calendar
//! subscription, chosen when the shell connects from the account's stored
//! server address. Everything after the
//! connection goes through the core's backend traits, which this type
//! forwards, so the core and the UI branch on capabilities only
//! (invariant 5). See "Account settings" under "P5: IMAP account (early,
//! D33)" in the architecture document.

use nomailer_backend_imap::ImapAccount;
use nomailer_backend_jmap::JmapMailBackend;
use nomailer_backend_pop3::Pop3Account;
use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
use nomailer_core::backend::mail::{
    ChangesOutcome, EmailChange, EmailPage, EmailSummary, IdCount, IdPage, MailBackend,
    MailCapabilities, MailChanges, MailError, MailboxChange, PageCursor, PageRequest,
    RemoteEmailId, RemoteMailbox, RemoteMailboxId, SyncScope, SyncToken,
};
use nomailer_core::backend::pim::{
    Availability, ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind,
    RemoteCollection, RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::backend::sieve::{SieveScriptInfo, SieveScripts};
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, OutgoingReport, RemoteIdentity,
    RemoteIdentityId, WriteCheckpoint, WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use serde_json::{Map, Value};

use crate::connector::TcpConnector;
use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};
use crate::push::{OpenError, Stream, open_stream};

/// An IMAP account on the shell's connections, randomness and clock.
pub type ImapBackend = ImapAccount<TcpConnector, OsRandom, SystemClock>;

/// A POP3 account on the shell's connections, randomness and clock.
pub type Pop3Backend = Pop3Account<TcpConnector, OsRandom, SystemClock>;

/// One account's connection.
pub enum AccountBackend {
    Jmap(Box<JmapMailBackend<ReqwestHttp>>),
    Imap(Box<ImapBackend>),
    Pop3(Box<Pop3Backend>),
    /// A calendar subscription: an account without mail (card l-01, D59).
    NoMail(Box<crate::subscription::NoMailBackend>),
}

impl AccountBackend {
    /// The connection was reused from the account's pool (IMAP), for the
    /// timing log.
    pub(crate) fn reused(&self) -> bool {
        match self {
            Self::Jmap(_) => false,
            Self::Imap(backend) => backend.reused(),
            Self::Pop3(_) | Self::NoMail(_) => false,
        }
    }

    /// Opens the account's push stream: JMAP EventSource, or IDLE on the
    /// inbox for IMAP. The only place outside `mail::connect_with` that
    /// depends on which backend the account has; the push loop itself
    /// only sees a [`Stream`].
    pub(crate) async fn open_watch(
        self,
        http: &ReqwestHttp,
        now: i64,
    ) -> Result<Stream, OpenError> {
        match self {
            Self::Jmap(backend) => open_stream(http, backend.client()).await,
            Self::Imap(backend) => {
                if !backend.supports_idle() {
                    return Err(OpenError::Unavailable);
                }
                backend
                    .watch_inbox()
                    .await
                    .map(|watch| Stream::Idle {
                        watch,
                        last_poll: now,
                    })
                    .map_err(|_| OpenError::Failed)
            }
            // POP3 has no push; the scheduler's fallback polls, which also
            // runs a subscription's refresh when it is due.
            Self::Pop3(_) | Self::NoMail(_) => Err(OpenError::Unavailable),
        }
    }
}

impl AccountBackend {
    /// Whether the account's server returns delivery status notifications
    /// (card p4-14). JMAP knows it from its session; an SMTP server tells it
    /// in its EHLO answer, which is read once (a short sign-in to the
    /// submission server) while `known`, the answer kept by the shell, is
    /// `None`. `None` when the probe failed; the next sync tries again.
    pub(crate) async fn delivery_receipts_support(&mut self, known: Option<bool>) -> Option<bool> {
        match self {
            Self::Jmap(backend) => Some(backend.delivery_receipts()),
            Self::Imap(backend) => {
                if backend.delivery_receipts() {
                    Some(true)
                } else if known.is_some() {
                    known
                } else {
                    backend.probe_submission().await.ok().map(|f| f.dsn)
                }
            }
            Self::NoMail(_) => Some(false),
            Self::Pop3(backend) => {
                if backend.delivery_receipts() {
                    Some(true)
                } else if known.is_some() {
                    known
                } else {
                    backend.probe_submission().await.ok().map(|f| f.dsn)
                }
            }
        }
    }
}

impl AccountBackend {
    /// Probes the ManageSieve server on an IMAP account's host (card
    /// p5-08); `None` for other accounts, whose rules (if any) need no
    /// probe.
    /// Lets a POP3 account read the server's filters in this sync, for the
    /// warning about mail they keep from the Inbox (card p6-02, D73).
    /// Returns whether the account reads them at all.
    pub(crate) fn allow_sieve_read(&mut self) -> bool {
        match self {
            Self::Pop3(backend) => {
                backend.allow_sieve_read();
                true
            }
            Self::Jmap(_) | Self::Imap(_) | Self::NoMail(_) => false,
        }
    }

    /// Lets a POP3 account ask the IMAP server on its host for the mailbox
    /// quota in this sync (card p5-10, D76). Other accounts read it
    /// through their own protocol.
    pub(crate) fn allow_quota_read(&mut self) {
        if let Self::Pop3(backend) = self {
            backend.allow_quota_read();
        }
    }

    pub(crate) async fn probe_sieve(
        &mut self,
    ) -> Option<Result<nomailer_backend_imap::SieveProbe, MailError>> {
        match self {
            Self::Imap(backend) => Some(backend.probe_sieve().await),
            Self::Jmap(_) | Self::Pop3(_) | Self::NoMail(_) => None,
        }
    }
}

/// Forwards a call to whichever backend the account has.
macro_rules! forward {
    ($self:ident, $b:ident => $call:expr) => {
        match $self {
            AccountBackend::Jmap($b) => $call,
            AccountBackend::Imap($b) => $call,
            AccountBackend::Pop3($b) => $call,
            AccountBackend::NoMail($b) => $call,
        }
    };
}

impl MailBackend for AccountBackend {
    fn capabilities(&self) -> &MailCapabilities {
        forward!(self, b => b.capabilities())
    }

    fn downloads_mail(&self) -> bool {
        forward!(self, b => b.downloads_mail())
    }

    fn arrival_mark(
        &self,
        id: &RemoteEmailId,
    ) -> Option<nomailer_core::backend::mail::ArrivalMark> {
        forward!(self, b => b.arrival_mark(id))
    }

    async fn release_downloaded(&mut self, downloaded: &[RemoteEmailId]) -> Result<(), MailError> {
        forward!(self, b => b.release_downloaded(downloaded).await)
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        forward!(self, b => b.list_mailboxes().await)
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        forward!(self, b => b.list_emails(mailbox, page).await)
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        forward!(self, b => b.get_emails(ids).await)
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        forward!(self, b => b.fetch_raw(id).await)
    }

    async fn fetch_raws(
        &mut self,
        ids: &[RemoteEmailId],
        max_bytes: u64,
    ) -> Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError> {
        forward!(self, b => b.fetch_raws(ids, max_bytes).await)
    }

    fn raw_fetch(&self) -> nomailer_core::backend::mail::RawFetch {
        forward!(self, b => b.raw_fetch())
    }

    async fn fetch_raw_groups(
        &mut self,
        groups: &[Vec<RemoteEmailId>],
        max_bytes: u64,
    ) -> nomailer_core::backend::mail::RawGroups {
        forward!(self, b => b.fetch_raw_groups(groups, max_bytes).await)
    }

    async fn current_state(&mut self, scope: &SyncScope) -> Result<SyncToken, MailError> {
        forward!(self, b => b.current_state(scope).await)
    }

    async fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        forward!(self, b => b.changes(scope, since).await)
    }

    async fn list_before(
        &mut self,
        mailbox: &RemoteMailboxId,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<EmailSummary>, MailError> {
        forward!(self, b => b.list_before(mailbox, before, limit).await)
    }

    fn lists_pages_at_once(&self) -> bool {
        forward!(self, b => b.lists_pages_at_once())
    }

    async fn list_pages(
        &mut self,
        asks: &[nomailer_core::backend::mail::PageAsk],
        limit: u32,
    ) -> nomailer_core::backend::mail::ListedPages {
        forward!(self, b => b.list_pages(asks, limit).await)
    }

    async fn list_ids(
        &mut self,
        mailbox: &RemoteMailboxId,
        cursor: Option<&PageCursor>,
        limit: u32,
    ) -> Result<IdPage, MailError> {
        forward!(self, b => b.list_ids(mailbox, cursor, limit).await)
    }

    async fn count_ids(&mut self, mailbox: &RemoteMailboxId) -> Result<IdCount, MailError> {
        forward!(self, b => b.count_ids(mailbox).await)
    }

    async fn search(&mut self, text: &str, limit: u32) -> Result<Vec<EmailSummary>, MailError> {
        forward!(self, b => b.search(text, limit).await)
    }

    async fn quota(&mut self) -> Result<nomailer_core::model::QuotaStatus, MailError> {
        forward!(self, b => b.quota().await)
    }

    async fn fingerprint(&mut self) -> Result<Option<String>, MailError> {
        forward!(self, b => b.fingerprint().await)
    }

    async fn views(&mut self) -> Result<Vec<RemoteMailboxId>, MailError> {
        forward!(self, b => b.views().await)
    }

    fn shared_accounts(&self) -> Vec<nomailer_core::share::SharedAccount> {
        forward!(self, b => b.shared_accounts())
    }

    fn sharing_supported(&self) -> bool {
        forward!(self, b => b.sharing_supported())
    }

    async fn search_principals(
        &mut self,
        text: &str,
        limit: u32,
    ) -> Result<Vec<nomailer_core::share::Principal>, MailError> {
        forward!(self, b => b.search_principals(text, limit).await)
    }

    async fn list_directory(
        &mut self,
        limit: u32,
    ) -> Result<(Vec<nomailer_core::share::Principal>, bool), MailError> {
        forward!(self, b => b.list_directory(limit).await)
    }

    async fn get_principals(
        &mut self,
        ids: &[String],
    ) -> Result<Vec<nomailer_core::share::Principal>, MailError> {
        forward!(self, b => b.get_principals(ids).await)
    }
}

impl MailChanges for AccountBackend {
    async fn change_email(
        &mut self,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        forward!(self, b => b.change_email(email, change).await)
    }

    async fn create_folder(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailbox, MailError> {
        forward!(self, b => b.create_folder(name, parent).await)
    }

    async fn change_folder(&mut self, change: &MailboxChange) -> Result<(), MailError> {
        forward!(self, b => b.change_folder(change).await)
    }
}

impl MailSubmission for AccountBackend {
    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        forward!(self, b => b.identities().await)
    }

    async fn set_identity_signature(
        &mut self,
        identity: &RemoteIdentityId,
        text: &str,
        html: &str,
    ) -> Result<(), MailError> {
        forward!(self, b => b.set_identity_signature(identity, text, html).await)
    }

    fn templates_supported(&self) -> bool {
        forward!(self, b => b.templates_supported())
    }

    async fn add_template(&mut self, raw: &[u8]) -> Result<RemoteEmailId, MailError> {
        forward!(self, b => b.add_template(raw).await)
    }

    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        forward!(self, b => b.checkpoint().await)
    }

    async fn save_draft(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        forward!(self, b => b.save_draft(message, folders, earlier).await)
    }

    async fn send(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        forward!(self, b => b.send(message, folders, earlier).await)
    }

    fn delayed_send_limit(&self) -> Option<u64> {
        forward!(self, b => b.delayed_send_limit())
    }

    fn delivery_receipts(&self) -> bool {
        forward!(self, b => b.delivery_receipts())
    }

    async fn send_report(
        &mut self,
        report: &OutgoingReport,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        forward!(self, b => b.send_report(report, folders, earlier).await)
    }

    fn attachment_limit(&self) -> Option<u64> {
        forward!(self, b => b.attachment_limit())
    }

    async fn send_held(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
        release_at: i64,
    ) -> Result<nomailer_core::backend::submit::HeldSend, MailError> {
        forward!(self, b => b.send_held(message, folders, earlier, release_at).await)
    }

    async fn cancel_held(
        &mut self,
        submission: &str,
        message_id: &str,
        folders: &Folders,
    ) -> Result<RemoteEmailId, MailError> {
        forward!(self, b => b.cancel_held(submission, message_id, folders).await)
    }

    async fn discard_draft(
        &mut self,
        message_id: &str,
        earlier: Earlier<'_>,
    ) -> Result<(), MailError> {
        forward!(self, b => b.discard_draft(message_id, earlier).await)
    }

    fn take_sent_copy(&mut self, message_id: &str) -> Option<Vec<u8>> {
        forward!(self, b => b.take_sent_copy(message_id))
    }
}

impl AutoReplies for AccountBackend {
    fn auto_replies_supported(&self) -> bool {
        forward!(self, b => b.auto_replies_supported())
    }

    async fn get_auto_replies(&mut self) -> Result<AutoReplySettings, MailError> {
        forward!(self, b => b.get_auto_replies().await)
    }

    async fn set_auto_replies(&mut self, settings: &AutoReplySettings) -> Result<(), MailError> {
        forward!(self, b => b.set_auto_replies(settings).await)
    }
}

impl SieveScripts for AccountBackend {
    fn sieve_supported(&self) -> bool {
        forward!(self, b => b.sieve_supported())
    }

    fn rules_run_locally(&self) -> bool {
        forward!(self, b => b.rules_run_locally())
    }

    fn rules_on_arrival(&self) -> bool {
        forward!(self, b => b.rules_on_arrival())
    }

    fn sieve_extensions(&self) -> Vec<String> {
        forward!(self, b => b.sieve_extensions())
    }

    fn sieve_folder_separator(&self) -> Option<String> {
        forward!(self, b => b.sieve_folder_separator())
    }

    fn sieve_reserved_scripts(&self) -> Vec<String> {
        forward!(self, b => b.sieve_reserved_scripts())
    }

    async fn sieve_scripts(&mut self) -> Result<Vec<SieveScriptInfo>, MailError> {
        forward!(self, b => b.sieve_scripts().await)
    }

    async fn sieve_content(&mut self, id: &str) -> Result<String, MailError> {
        forward!(self, b => b.sieve_content(id).await)
    }

    async fn store_sieve_script(
        &mut self,
        existing: Option<&str>,
        name: &str,
        content: &str,
        activate: bool,
    ) -> Result<(), MailError> {
        forward!(self, b => b.store_sieve_script(existing, name, content, activate).await)
    }

    async fn delete_sieve_script(&mut self, id: &str) -> Result<(), MailError> {
        forward!(self, b => b.delete_sieve_script(id).await)
    }
}

impl MailImport for AccountBackend {
    fn import_supported(&self) -> bool {
        forward!(self, b => b.import_supported())
    }

    async fn create_mailbox(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailboxId, MailError> {
        forward!(self, b => b.create_mailbox(name, parent).await)
    }

    async fn import_emails(
        &mut self,
        emails: Vec<ImportRequest>,
    ) -> Result<Vec<ImportResult>, MailError> {
        forward!(self, b => b.import_emails(emails).await)
    }
}

impl PimBackend for AccountBackend {
    fn pim_capabilities(&self, kind: PimKind) -> Option<PimCapabilities> {
        forward!(self, b => b.pim_capabilities(kind))
    }

    async fn list_collections(
        &mut self,
        kind: PimKind,
    ) -> Result<Vec<RemoteCollection>, MailError> {
        forward!(self, b => b.list_collections(kind).await)
    }

    async fn object_state(&mut self, kind: PimKind) -> Result<SyncToken, MailError> {
        forward!(self, b => b.object_state(kind).await)
    }

    async fn list_objects(
        &mut self,
        kind: PimKind,
        after: Option<&PageCursor>,
        limit: u32,
    ) -> Result<ObjectPage, MailError> {
        forward!(self, b => b.list_objects(kind, after, limit).await)
    }

    async fn get_objects(
        &mut self,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> Result<Vec<RemoteObject>, MailError> {
        forward!(self, b => b.get_objects(kind, ids).await)
    }

    async fn object_changes(
        &mut self,
        kind: PimKind,
        since: &SyncToken,
    ) -> Result<ObjectChangesOutcome, MailError> {
        forward!(self, b => b.object_changes(kind, since).await)
    }

    async fn find_object(
        &mut self,
        kind: PimKind,
        uid: &str,
    ) -> Result<Option<RemoteObjectId>, MailError> {
        forward!(self, b => b.find_object(kind, uid).await)
    }

    async fn create_object(
        &mut self,
        kind: PimKind,
        collections: &[RemoteCollectionId],
        body: &Map<String, Value>,
        notify: bool,
    ) -> Result<RemoteObjectId, MailError> {
        forward!(self, b => b.create_object(kind, collections, body, notify).await)
    }

    async fn update_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        collections: Option<&[RemoteCollectionId]>,
        patch: &Map<String, Value>,
        notify: bool,
    ) -> Result<(), MailError> {
        forward!(self, b => b.update_object(kind, id, collections, patch, notify).await)
    }

    fn moved_id(&mut self, kind: PimKind, id: &RemoteObjectId) -> Option<RemoteObjectId> {
        forward!(self, b => b.moved_id(kind, id))
    }

    async fn set_collection_color(
        &mut self,
        kind: PimKind,
        id: &RemoteCollectionId,
        color: &str,
    ) -> Result<(), MailError> {
        forward!(self, b => b.set_collection_color(kind, id, color).await)
    }

    async fn set_collection_share(
        &mut self,
        kind: PimKind,
        id: &RemoteCollectionId,
        principal: &str,
        rights: Option<&nomailer_core::share::Rights>,
    ) -> Result<(), MailError> {
        forward!(self, b => b.set_collection_share(kind, id, principal, rights).await)
    }

    async fn create_collection(
        &mut self,
        kind: PimKind,
        name: &str,
    ) -> Result<RemoteCollectionId, MailError> {
        forward!(self, b => b.create_collection(kind, name).await)
    }

    async fn create_collection_keyed(
        &mut self,
        kind: PimKind,
        name: &str,
        key: &str,
    ) -> Result<RemoteCollectionId, MailError> {
        forward!(self, b => b.create_collection_keyed(kind, name, key).await)
    }

    async fn destroy_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        notify: bool,
    ) -> Result<(), MailError> {
        forward!(self, b => b.destroy_object(kind, id, notify).await)
    }

    async fn availability(
        &mut self,
        addresses: &[String],
        own: &[String],
        from: i64,
        until: i64,
    ) -> Result<Vec<Availability>, MailError> {
        forward!(self, b => b.availability(addresses, own, from, until).await)
    }

    async fn upload_blob(
        &mut self,
        kind: PimKind,
        content_type: &str,
        data: Vec<u8>,
    ) -> Result<String, MailError> {
        forward!(self, b => b.upload_blob(kind, content_type, data).await)
    }

    async fn download_blob(
        &mut self,
        kind: PimKind,
        blob_id: &str,
        content_type: &str,
    ) -> Result<Vec<u8>, MailError> {
        forward!(self, b => b.download_blob(kind, blob_id, content_type).await)
    }

    fn max_upload(&self) -> Option<u64> {
        forward!(self, b => b.max_upload())
    }
}
