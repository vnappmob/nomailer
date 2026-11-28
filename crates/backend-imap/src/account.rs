//! An IMAP account as the core sees it: one IMAP connection, the
//! submission server and the account's identity, behind the same backend
//! traits as a JMAP account. Groups IMAP does not offer (automatic replies,
//! Sieve rules, calendars and contacts, importing into the server) answer
//! "not supported", so the core and the UI hide them by capability.
//!
//! The connection can come from a [`SessionPool`] and go back to it when
//! the account value is dropped (card p5-06).

use std::fmt;
use std::time::{Duration, Instant};

use nomailer_core::backend::import::MailImport;
use nomailer_core::backend::mail::{
    ChangesOutcome, EmailChange, EmailPage, EmailSummary, IdCount, IdPage, MailBackend,
    MailCapabilities, MailChanges, MailError, MailboxChange, MailboxRole, PageCursor, PageRequest,
    RemoteEmailId, RemoteMailbox, RemoteMailboxId, SyncScope, SyncToken,
};
use nomailer_core::backend::pim::{
    ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind, RemoteCollection,
    RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, OutgoingReport, RemoteIdentity,
    RemoteIdentityId, WriteCheckpoint, WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::mime::{self, Copy};
use nomailer_core::shell::{Clock, Random};
use serde_json::{Map, Value};

use crate::pool::{SessionPool, Taken};
use crate::refs::EmailRef;
use crate::smtp::{self, Envelope};
use crate::{AccountAddress, ImapMailBackend, InboxWatch, StreamConnector};

/// What the shell knows about the account.
#[derive(Clone)]
pub struct ImapSettings {
    pub address: AccountAddress,
    /// The user name for both servers.
    pub user: String,
    /// Kept in memory only for the life of the connection (invariant 8).
    pub password: String,
    /// The display name mail is sent with.
    pub name: Option<String>,
}

impl fmt::Debug for ImapSettings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Hosts, the user name and the password stay out of logs.
        f.debug_struct("ImapSettings").finish_non_exhaustive()
    }
}

/// The checkpoint is not needed to find copies (see [`ImapMailBackend`]'s
/// draft handling), so it is a constant.
const CHECKPOINT: &str = "imap";

/// The identity's id: an IMAP account has one.
const IDENTITY: &str = "primary";

/// How long a waiting session may take to answer `NOOP` before a new
/// connection is made instead. Far below the shell's stalled-read timeout,
/// so a connection dropped by a router does not hold up the user.
const NOOP_TIMEOUT: Duration = Duration::from_secs(5);

fn closed() -> MailError {
    MailError::Network("connection closed".into())
}

/// Whether a session whose last command ended with `result` may be used
/// again: not after a network or protocol error, after which its state is
/// unknown, nor after a refused login.
fn keeps_session<T>(result: &Result<T, MailError>) -> bool {
    !matches!(
        result,
        Err(MailError::Network(_) | MailError::Protocol(_) | MailError::Authentication)
    )
}

/// Runs `$call` on the session. The session counts as unusable while the
/// call runs, so one dropped part way (a cancelled future) never goes back
/// to the pool.
macro_rules! on_session {
    ($self:ident, |$b:ident| $call:expr) => {{
        $self.reusable = false;
        let result = match $self.imap.as_mut() {
            Some($b) => $call,
            None => Err(closed()),
        };
        $self.reusable = keeps_session(&result);
        result
    }};
}

/// Like [`on_session`], for reads: a network error on a session taken from
/// the pool is repeated once on a new connection. Writes are not repeated
/// here; the queue retries them.
macro_rules! read {
    ($self:ident, |$b:ident| $call:expr) => {{
        match on_session!($self, |$b| $call) {
            Err(MailError::Network(_)) if $self.reused => {
                $self.reconnect().await?;
                on_session!($self, |$b| $call)
            }
            other => other,
        }
    }};
}

/// An IMAP account behind the core's backend traits.
pub struct ImapAccount<C, R, K>
where
    C: StreamConnector,
{
    /// `None` only after the session was handed on (IDLE, logout) or a
    /// reconnect failed.
    imap: Option<ImapMailBackend<C::Stream>>,
    capabilities: MailCapabilities,
    idle: bool,
    gmail: bool,
    pool: Option<SessionPool<C::Stream>>,
    /// The last command left the session usable.
    reusable: bool,
    /// The session came from the pool.
    reused: bool,
    connector: C,
    settings: ImapSettings,
    random: R,
    clock: K,
    /// The submission server offers DSN, as last seen in its `EHLO` answer
    /// (or told by the shell with [`Self::set_delivery_receipts`]).
    delivery_receipts: bool,
}

impl<C: StreamConnector, R, K> fmt::Debug for ImapAccount<C, R, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImapAccount")
            .field("imap", &self.imap)
            .field("reused", &self.reused)
            .finish_non_exhaustive()
    }
}

/// Gives a healthy session back to the pool.
impl<C: StreamConnector, R, K> Drop for ImapAccount<C, R, K> {
    fn drop(&mut self) {
        if let (Some(pool), Some(session), true) = (&self.pool, self.imap.take(), self.reusable) {
            // A full pool hands the session back; dropping it closes the
            // socket without LOGOUT, which servers accept.
            drop(pool.put(session, Instant::now()));
        }
    }
}

impl<C, R, K> ImapAccount<C, R, K>
where
    C: StreamConnector,
    R: Random,
    K: Clock,
{
    /// Connects and logs in to the IMAP server. The submission server is
    /// reached only when a message is sent, or by [`Self::check_submission`].
    ///
    /// # Errors
    ///
    /// Fails if the IMAP server cannot be reached or refuses the login.
    pub async fn connect(
        connector: C,
        settings: ImapSettings,
        random: R,
        clock: K,
    ) -> Result<Self, MailError> {
        let imap = ImapMailBackend::connect(
            &connector,
            &settings.address.imap,
            &settings.user,
            &settings.password,
        )
        .await?;
        Ok(Self::with_session(
            imap, false, None, connector, settings, random, clock,
        ))
    }

    /// Like [`Self::connect`], but takes a waiting session from `pool` when
    /// there is one, and gives the session back when this value is dropped.
    /// A session that waited long is checked with `NOOP` first; expired
    /// ones are logged out.
    ///
    /// # Errors
    ///
    /// Fails if no session waits and the IMAP server cannot be reached or
    /// refuses the login.
    pub async fn connect_pooled(
        connector: C,
        settings: ImapSettings,
        random: R,
        clock: K,
        pool: SessionPool<C::Stream>,
    ) -> Result<Self, MailError> {
        Self::connect_pooled_at(connector, settings, random, clock, pool, Instant::now()).await
    }

    pub(crate) async fn connect_pooled_at(
        connector: C,
        settings: ImapSettings,
        random: R,
        clock: K,
        pool: SessionPool<C::Stream>,
        now: Instant,
    ) -> Result<Self, MailError> {
        let (taken, expired) = pool.take(now);
        for session in expired {
            session.logout().await;
        }
        if let Some(Taken { mut session, check }) = taken {
            let alive = !check
                || matches!(
                    tokio::time::timeout(NOOP_TIMEOUT, session.noop()).await,
                    Ok(Ok(()))
                );
            if alive {
                return Ok(Self::with_session(
                    session,
                    true,
                    Some(pool),
                    connector,
                    settings,
                    random,
                    clock,
                ));
            }
        }
        let imap = ImapMailBackend::connect(
            &connector,
            &settings.address.imap,
            &settings.user,
            &settings.password,
        )
        .await?;
        Ok(Self::with_session(
            imap,
            false,
            Some(pool),
            connector,
            settings,
            random,
            clock,
        ))
    }

    fn with_session(
        imap: ImapMailBackend<C::Stream>,
        reused: bool,
        pool: Option<SessionPool<C::Stream>>,
        connector: C,
        settings: ImapSettings,
        random: R,
        clock: K,
    ) -> Self {
        Self {
            capabilities: imap.capabilities().clone(),
            idle: imap.supports_idle(),
            gmail: imap.features.gmail,
            imap: Some(imap),
            pool,
            reusable: true,
            reused,
            connector,
            settings,
            random,
            clock,
            delivery_receipts: false,
        }
    }

    /// The session came from the pool rather than a new connection.
    #[must_use]
    pub fn reused(&self) -> bool {
        self.reused
    }

    /// Signs in to the submission server and leaves; used when the account
    /// is added.
    ///
    /// # Errors
    ///
    /// Fails if the server cannot be reached or refuses the credentials.
    pub async fn check_submission(&self) -> Result<(), MailError> {
        smtp::check(
            &self.connector,
            &self.settings.address.smtp,
            &self.settings.user,
            &self.settings.password,
        )
        .await
    }

    /// Signs in to the submission server and leaves, returning what it
    /// offers; the shell keeps the answer per account and hands it back
    /// with [`Self::set_delivery_receipts`].
    ///
    /// # Errors
    ///
    /// Fails if the server cannot be reached or refuses the credentials.
    pub async fn probe_submission(&mut self) -> Result<smtp::Features, MailError> {
        let features = smtp::probe(
            &self.connector,
            &self.settings.address.smtp,
            &self.settings.user,
            &self.settings.password,
        )
        .await?;
        self.delivery_receipts = features.dsn;
        Ok(features)
    }

    /// What the shell knows of the submission server's DSN support, so
    /// [`MailSubmission::delivery_receipts`] answers without connecting.
    pub fn set_delivery_receipts(&mut self, offered: bool) {
        self.delivery_receipts = offered;
    }

    /// The server's capabilities and the code paths taken, for the
    /// compatibility suite; `None` once the session was handed on.
    #[must_use]
    pub fn server_report(&self) -> Option<crate::backend::ServerReport> {
        self.imap.as_ref().map(ImapMailBackend::server_report)
    }

    /// The server offers IDLE, so [`Self::watch_inbox`] can be used.
    #[must_use]
    pub fn supports_idle(&self) -> bool {
        self.idle
    }

    /// Turns this connection into a watch on the inbox (IDLE).
    ///
    /// # Errors
    ///
    /// Fails if the server has no IDLE or the inbox cannot be selected.
    pub async fn watch_inbox(mut self) -> Result<InboxWatch<C::Stream>, MailError> {
        let imap = self.imap.take().ok_or_else(closed)?;
        InboxWatch::start(imap).await
    }

    /// Ends the IMAP session instead of giving it back to the pool.
    pub async fn logout(mut self) {
        if let Some(imap) = self.imap.take() {
            imap.logout().await;
        }
    }

    fn now(&self) -> i64 {
        self.clock.now_unix_millis().div_euclid(1000)
    }
}

impl<C: StreamConnector, R, K> ImapAccount<C, R, K> {
    /// Replaces the session with a new connection.
    async fn reconnect(&mut self) -> Result<(), MailError> {
        self.imap = None;
        self.reused = false;
        self.reusable = false;
        let imap = ImapMailBackend::connect(
            &self.connector,
            &self.settings.address.imap,
            &self.settings.user,
            &self.settings.password,
        )
        .await?;
        self.imap = Some(imap);
        self.reusable = true;
        Ok(())
    }
}

impl<C: StreamConnector, R, K> MailBackend for ImapAccount<C, R, K> {
    fn capabilities(&self) -> &MailCapabilities {
        &self.capabilities
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        read!(self, |b| b.list_mailboxes().await)
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        read!(self, |b| b.list_emails(mailbox, page).await)
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        read!(self, |b| b.get_emails(ids).await)
    }

    async fn fingerprint(&mut self) -> Result<Option<String>, MailError> {
        read!(self, |b| b.fingerprint().await)
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        read!(self, |b| b.fetch_raw(id).await)
    }

    async fn fetch_raws(
        &mut self,
        ids: &[RemoteEmailId],
        max_bytes: u64,
    ) -> Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError> {
        read!(self, |b| b.fetch_raws(ids, max_bytes).await)
    }

    async fn current_state(&mut self, scope: &SyncScope) -> Result<SyncToken, MailError> {
        read!(self, |b| b.current_state(scope).await)
    }

    async fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        read!(self, |b| b.changes(scope, since).await)
    }

    async fn list_ids(
        &mut self,
        mailbox: &RemoteMailboxId,
        cursor: Option<&PageCursor>,
        limit: u32,
    ) -> Result<IdPage, MailError> {
        read!(self, |b| b.list_ids(mailbox, cursor, limit).await)
    }

    async fn count_ids(&mut self, mailbox: &RemoteMailboxId) -> Result<IdCount, MailError> {
        read!(self, |b| b.count_ids(mailbox).await)
    }
}

impl<C: StreamConnector, R, K> MailChanges for ImapAccount<C, R, K> {
    async fn change_email(
        &mut self,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        on_session!(self, |b| b.change_email(email, change).await)
    }

    async fn create_folder(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailbox, MailError> {
        on_session!(self, |b| b.create_folder(name, parent).await)
    }

    async fn change_folder(&mut self, change: &MailboxChange) -> Result<(), MailError> {
        on_session!(self, |b| b.change_folder(change).await)
    }
}

impl<C, R, K> MailSubmission for ImapAccount<C, R, K>
where
    C: StreamConnector,
    R: Random,
    K: Clock,
{
    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        Ok(vec![RemoteIdentity {
            id: RemoteIdentityId(IDENTITY.into()),
            name: self.settings.name.clone(),
            email: self.settings.address.address.clone(),
            text_signature: String::new(),
            html_signature: String::new(),
        }])
    }

    fn templates_supported(&self) -> bool {
        true
    }

    async fn add_template(&mut self, raw: &[u8]) -> Result<RemoteEmailId, MailError> {
        on_session!(self, |b| b.file_template(raw).await)
    }

    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        Ok(WriteCheckpoint(CHECKPOINT.into()))
    }

    async fn save_draft(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        _earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let raw = mime::build(message, self.now(), &self.random, Copy::Stored);
        let saved = on_session!(self, |b| b
            .replace_draft(&folders.drafts, &message.message_id, &raw)
            .await)?;
        Ok(WriteOutcome {
            remote_id: saved.as_ref().map(EmailRef::encode),
            checkpoint: WriteCheckpoint(CHECKPOINT.into()),
            already_sent: false,
        })
    }

    async fn send(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let done = |already_sent| WriteOutcome {
            remote_id: None,
            checkpoint: WriteCheckpoint(CHECKPOINT.into()),
            already_sent,
        };
        // A copy in Sent shows that an earlier attempt got through.
        if earlier.unconfirmed_since.is_some()
            && let Some(sent) = &folders.sent
        {
            let (_, found) =
                on_session!(self, |b| b.copies(sent, &message.message_id, false).await)?;
            if !found.is_empty() {
                let _ = on_session!(self, |b| b
                    .remove_drafts(&folders.drafts, &message.message_id)
                    .await);
                return Ok(done(true));
            }
        }
        let mut recipients: Vec<String> = Vec::new();
        for a in message.to.iter().chain(&message.cc).chain(&message.bcc) {
            if !recipients.iter().any(|r| r.eq_ignore_ascii_case(&a.email)) {
                recipients.push(a.email.clone());
            }
        }
        let envelope = Envelope {
            from: self.settings.address.address.clone(),
            recipients,
            dsn: message.delivery_receipt,
        };
        let now = self.now();
        let delivery = mime::build(message, now, &self.random, Copy::Delivery);
        let features = smtp::submit(
            &self.connector,
            &self.settings.address.smtp,
            &self.settings.user,
            &self.settings.password,
            &envelope,
            &delivery,
        )
        .await?;
        self.delivery_receipts = features.dsn;
        // The message is delivered. What follows is filing; a failure there
        // must not make the queue send it again.
        if !self.gmail
            && let Some(sent) = &folders.sent
        {
            let stored = mime::build(message, now, &self.random, Copy::Stored);
            let _ = on_session!(self, |b| b.append(sent, "(\\Seen)", &stored).await);
        }
        let _ = on_session!(self, |b| b
            .remove_drafts(&folders.drafts, &message.message_id)
            .await);
        Ok(done(false))
    }

    fn delivery_receipts(&self) -> bool {
        self.delivery_receipts
    }

    async fn send_report(
        &mut self,
        report: &OutgoingReport,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let done = |already_sent| WriteOutcome {
            remote_id: None,
            checkpoint: WriteCheckpoint(CHECKPOINT.into()),
            already_sent,
        };
        // A copy in Sent shows that an earlier attempt got through.
        if earlier.unconfirmed_since.is_some()
            && let Some(sent) = &folders.sent
        {
            let (_, found) =
                on_session!(self, |b| b.copies(sent, &report.message_id, false).await)?;
            if !found.is_empty() {
                return Ok(done(true));
            }
        }
        let mut recipients: Vec<String> = Vec::new();
        for a in &report.to {
            if !recipients.iter().any(|r| r.eq_ignore_ascii_case(&a.email)) {
                recipients.push(a.email.clone());
            }
        }
        // The null sender: no report may answer a report (RFC 8098
        // section 3).
        let envelope = Envelope {
            from: String::new(),
            recipients,
            dsn: false,
        };
        smtp::submit(
            &self.connector,
            &self.settings.address.smtp,
            &self.settings.user,
            &self.settings.password,
            &envelope,
            &report.raw,
        )
        .await?;
        // Sent. Filing the copy must not make the queue send it again.
        if !self.gmail
            && let Some(sent) = &folders.sent
        {
            let _ = on_session!(self, |b| b.append(sent, "(\\Seen)", &report.raw).await);
        }
        Ok(done(false))
    }

    async fn discard_draft(
        &mut self,
        message_id: &str,
        earlier: Earlier<'_>,
    ) -> Result<(), MailError> {
        let drafts = match earlier.known.map(EmailRef::decode).transpose()? {
            Some(known) => RemoteMailboxId(known.mailbox),
            None => match on_session!(self, |b| b.mailbox_with_role(MailboxRole::Drafts).await)? {
                Some(drafts) => drafts,
                None => return Ok(()),
            },
        };
        on_session!(self, |b| b.remove_drafts(&drafts, message_id).await)
    }
}

impl<C: StreamConnector, R, K> AutoReplies for ImapAccount<C, R, K> {
    fn auto_replies_supported(&self) -> bool {
        false
    }

    async fn get_auto_replies(&mut self) -> Result<AutoReplySettings, MailError> {
        Err(MailError::Unsupported("automatic replies"))
    }

    async fn set_auto_replies(&mut self, _settings: &AutoReplySettings) -> Result<(), MailError> {
        Err(MailError::Unsupported("automatic replies"))
    }
}

impl<C: StreamConnector, R, K> SieveScripts for ImapAccount<C, R, K> {}

/// Uploading local mail (card ux-41, D51, slice 5) with `APPEND`.
impl<C, R, K> MailImport for ImapAccount<C, R, K>
where
    C: StreamConnector,
    R: Random,
    K: Clock,
{
    fn import_supported(&self) -> bool {
        true
    }

    async fn create_mailbox(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailboxId, MailError> {
        on_session!(self, |b| b.create_folder(name, parent).await).map(|m| m.id)
    }

    async fn import_emails(
        &mut self,
        emails: Vec<nomailer_core::backend::import::ImportRequest>,
    ) -> Result<Vec<nomailer_core::backend::import::ImportResult>, MailError> {
        let mut out = Vec::with_capacity(emails.len());
        for request in &emails {
            out.push(on_session!(self, |b| b.import_one(request).await)?);
        }
        Ok(out)
    }
}

/// An IMAP account has no calendars or contacts; CalDAV and CardDAV pairing
/// comes later in P5.
impl<C: StreamConnector, R, K> PimBackend for ImapAccount<C, R, K> {
    fn pim_capabilities(&self, _kind: PimKind) -> Option<PimCapabilities> {
        None
    }

    async fn list_collections(
        &mut self,
        _kind: PimKind,
    ) -> Result<Vec<RemoteCollection>, MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn object_state(&mut self, _kind: PimKind) -> Result<SyncToken, MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn list_objects(
        &mut self,
        _kind: PimKind,
        _after: Option<&PageCursor>,
        _limit: u32,
    ) -> Result<ObjectPage, MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn get_objects(
        &mut self,
        _kind: PimKind,
        _ids: &[RemoteObjectId],
    ) -> Result<Vec<RemoteObject>, MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn object_changes(
        &mut self,
        _kind: PimKind,
        _since: &SyncToken,
    ) -> Result<ObjectChangesOutcome, MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn find_object(
        &mut self,
        _kind: PimKind,
        _uid: &str,
    ) -> Result<Option<RemoteObjectId>, MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn create_object(
        &mut self,
        _kind: PimKind,
        _collections: &[RemoteCollectionId],
        _body: &Map<String, Value>,
        _notify: bool,
    ) -> Result<RemoteObjectId, MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn update_object(
        &mut self,
        _kind: PimKind,
        _id: &RemoteObjectId,
        _collections: Option<&[RemoteCollectionId]>,
        _patch: &Map<String, Value>,
        _notify: bool,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn set_collection_color(
        &mut self,
        _kind: PimKind,
        _id: &RemoteCollectionId,
        _color: &str,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }

    async fn destroy_object(
        &mut self,
        _kind: PimKind,
        _id: &RemoteObjectId,
        _notify: bool,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("calendars and contacts"))
    }
}
