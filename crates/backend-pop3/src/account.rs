//! A POP3 account as the core sees it: one POP3 session, the submission
//! server and the account's identity, behind the same backend traits as the
//! other accounts. See "P6: POP3 account (early, D34)" in the architecture
//! document.

use std::collections::HashMap;
use std::fmt;

use nomailer_backend_imap::{Credential, StreamConnector, managesieve, read_quota_beside, smtp};
use nomailer_core::backend::import::MailImport;
use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailChange, EmailPage, EmailSummary, MailBackend,
    MailCapabilities, MailChanges, MailError, MailboxChange, MailboxRole, PageRequest,
    RemoteEmailId, RemoteMailbox, RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::pim::{
    ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind, RemoteCollection,
    RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::backend::sieve::{SieveScriptInfo, SieveScripts};
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, OutgoingReport, RemoteIdentity,
    RemoteIdentityId, WriteCheckpoint, WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::mime::{self, Copy};
use nomailer_core::model::HERE;
use nomailer_core::model::QuotaStatus;
use nomailer_core::shell::{Clock, Random};
use serde_json::{Map, Value};

use crate::address::{Leave, Pop3Address};
use crate::client::{self, Open};
use crate::summary::summarize;
use crate::token::Seen;

/// Server ids of the fixed local folders.
pub(crate) const INBOX: &str = "inbox";

const FOLDERS: [(&str, &str, MailboxRole); 6] = [
    (INBOX, "Inbox", MailboxRole::Inbox),
    ("drafts", "Drafts", MailboxRole::Drafts),
    ("sent", "Sent", MailboxRole::Sent),
    ("archive", "Archive", MailboxRole::Archive),
    ("junk", "Junk", MailboxRole::Junk),
    ("trash", "Trash", MailboxRole::Trash),
];

/// The id of a downloaded message is `u:` and its UIDL.
const DOWNLOADED: &str = "u:";

/// The checkpoint is not needed: a draft has no server copy.
const CHECKPOINT: &str = "pop3";

/// The identity's id: a POP3 account has one.
const IDENTITY: &str = "primary";

const DAY_MILLIS: i64 = 86_400_000;

/// What the shell knows about the account.
#[derive(Clone)]
pub struct Pop3Settings {
    pub address: Pop3Address,
    /// The user name for both servers.
    pub user: String,
    /// Kept in memory only for the life of the connection (invariant 8).
    pub password: String,
    /// The display name mail is sent with.
    pub name: Option<String>,
}

impl fmt::Debug for Pop3Settings {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Hosts, the user name and the password stay out of logs.
        f.debug_struct("Pop3Settings").finish_non_exhaustive()
    }
}

/// What the current session knows about the server's mailbox. Message
/// numbers are valid for one session only (RFC 1939).
#[derive(Default)]
struct Maildrop {
    numbers: HashMap<String, u32>,
    sizes: HashMap<u32, u64>,
}

/// A POP3 account behind the core's backend traits.
pub struct Pop3Account<C, R, K>
where
    C: StreamConnector,
{
    connector: C,
    settings: Pop3Settings,
    random: R,
    clock: K,
    capabilities: MailCapabilities,
    session: Option<Open<C>>,
    maildrop: Maildrop,
    /// UIDLs to delete when the downloads are released (leave on server
    /// for a number of days).
    expired: Vec<String>,
    /// The copy of the message just sent, for the local Sent folder.
    sent_copy: Option<(String, Vec<u8>)>,
    /// The submission server offers DSN, as last seen in its `EHLO` answer
    /// (or told by the shell with [`Self::set_delivery_receipts`]).
    delivery_receipts: bool,
    /// The shell allows reading the server's Sieve scripts in this run
    /// (card p6-02, D73); see [`Self::allow_sieve_read`].
    sieve_read: bool,
    /// The ManageSieve session for that read.
    sieve_session: Option<managesieve::Client<C::Stream>>,
    /// The shell allows asking the IMAP server on the same host for the
    /// quota in this run (card p5-10, D76); see [`Self::allow_quota_read`].
    quota_read: bool,
}

impl<C: StreamConnector, R, K> fmt::Debug for Pop3Account<C, R, K> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pop3Account").finish_non_exhaustive()
    }
}

fn capabilities() -> MailCapabilities {
    MailCapabilities {
        mailboxes: true,
        email_in_several_mailboxes: false,
        sync_scope: SyncScopeKind::Account,
        change_tracking: ChangeTracking::Exact,
        custom_keywords: true,
        stable_mailbox_ids: true,
        server_preview: false,
        server_threads: false,
        server_search: false,
        list_by_date: false,
        list_ids: false,
    }
}

impl<C, R, K> Pop3Account<C, R, K>
where
    C: StreamConnector,
    R: Random,
    K: Clock,
{
    /// Connects and logs in to the POP3 server. The submission server is
    /// reached only when a message is sent, or by [`Self::check_submission`].
    ///
    /// # Errors
    ///
    /// Fails if the server cannot be reached, cannot be secured, or refuses
    /// the login.
    pub async fn connect(
        connector: C,
        settings: Pop3Settings,
        random: R,
        clock: K,
    ) -> Result<Self, MailError> {
        let session = client::open(
            &connector,
            &settings.address.pop,
            &settings.user,
            &settings.password,
        )
        .await?;
        Ok(Self {
            connector,
            settings,
            random,
            clock,
            capabilities: capabilities(),
            session: Some(session),
            maildrop: Maildrop::default(),
            expired: Vec::new(),
            sent_copy: None,
            delivery_receipts: false,
            sieve_read: false,
            sieve_session: None,
            quota_read: false,
        })
    }

    /// Lets [`SieveScripts::sieve_scripts`] and
    /// [`SieveScripts::sieve_content`] read the server's filters through
    /// ManageSieve on the POP3 host, port 4190, with the account's own
    /// credentials (card p6-02, D73). Without it they answer
    /// [`MailError::Unsupported`], so a sync does not dial the port each
    /// time; the shell allows it at most every few hours.
    pub fn allow_sieve_read(&mut self) {
        self.sieve_read = true;
    }

    /// Lets [`MailBackend::quota`] ask the IMAP server on the POP3 host for
    /// the mailbox quota, with the account's own credentials (card p5-10,
    /// D76). Without it the answer is [`MailError::Unsupported`], so a sync
    /// does not dial the IMAP ports each time; the shell allows it at most
    /// every few hours, and one attempt is made per allowance.
    pub fn allow_quota_read(&mut self) {
        self.quota_read = true;
    }

    /// The ManageSieve session, opened when there is none.
    async fn sieve_client(&mut self) -> Result<&mut managesieve::Client<C::Stream>, MailError> {
        if !self.sieve_read {
            return Err(MailError::Unsupported("reading the server's filters now"));
        }
        if self.sieve_session.is_none() {
            let client = managesieve::connect(
                &self.connector,
                &self.settings.address.pop.host,
                &self.settings.user,
                &self.settings.password,
            )
            .await;
            match client {
                Ok(client) => self.sieve_session = Some(client),
                Err(e) => {
                    // One attempt per run.
                    self.sieve_read = false;
                    return Err(e);
                }
            }
        }
        self.sieve_session
            .as_mut()
            .ok_or_else(|| MailError::Network("not connected".into()))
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
            &Credential::Password(self.settings.password.clone()),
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
            &Credential::Password(self.settings.password.clone()),
        )
        .await
    }

    /// [`Self::check_submission`], keeping what the server said when it
    /// refused the sign-in (card p5-12).
    ///
    /// # Errors
    ///
    /// As for [`Self::check_submission`].
    pub async fn check_submission_reporting(
        &self,
    ) -> Result<(), nomailer_backend_imap::SignInError> {
        smtp::check_reporting(
            &self.connector,
            &self.settings.address.smtp,
            &self.settings.user,
            &Credential::Password(self.settings.password.clone()),
        )
        .await
    }

    /// Ends the session without deleting anything beyond what was released.
    pub async fn logout(mut self) {
        if let Some(mut session) = self.session.take() {
            let _ = session.quit().await;
        }
    }

    fn now_seconds(&self) -> i64 {
        self.clock.now_unix_millis().div_euclid(1000)
    }

    fn today(&self) -> i64 {
        self.clock.now_unix_millis().div_euclid(DAY_MILLIS)
    }

    /// The open session, connecting again if an earlier error closed it.
    async fn session(&mut self) -> Result<&mut Open<C>, MailError> {
        if self.session.is_none() {
            let session = client::open(
                &self.connector,
                &self.settings.address.pop,
                &self.settings.user,
                &self.settings.password,
            )
            .await?;
            self.session = Some(session);
            self.maildrop = Maildrop::default();
        }
        self.session
            .as_mut()
            .ok_or_else(|| MailError::Network("not connected".into()))
    }

    /// Runs `f` on the session; a failure that is not a refusal of one
    /// message leaves the stream in an unknown state, so it is closed.
    async fn with_session<T>(
        &mut self,
        f: impl AsyncFnOnce(&mut Open<C>) -> Result<T, MailError>,
    ) -> Result<T, MailError> {
        let session = self.session().await?;
        let result = f(session).await;
        if matches!(result, Err(MailError::Network(_) | MailError::Protocol(_))) {
            self.session = None;
            self.maildrop = Maildrop::default();
        }
        result
    }

    /// Lists the server's UIDLs and remembers their message numbers.
    async fn refresh_numbers(&mut self) -> Result<Vec<String>, MailError> {
        let listing = self.with_session(async |s| s.uidl().await).await?;
        self.maildrop.numbers = listing.iter().map(|(n, u)| (u.clone(), *n)).collect();
        Ok(listing.into_iter().map(|(_, u)| u).collect())
    }

    /// The message number of a downloaded message in this session.
    async fn number_of(&mut self, id: &RemoteEmailId) -> Result<Option<u32>, MailError> {
        let Some(uidl) = id.0.strip_prefix(DOWNLOADED) else {
            return Err(MailError::InvalidReference(
                "not a downloaded message".into(),
            ));
        };
        if self.maildrop.numbers.is_empty() {
            self.refresh_numbers().await?;
        }
        Ok(self.maildrop.numbers.get(uidl).copied())
    }
}

impl<C, R, K> Pop3Account<C, R, K>
where
    C: StreamConnector,
    R: Random,
    K: Clock,
{
    /// Deletes the server copies of these downloaded messages that are
    /// still on the server, in one session (D34, D74). Copies made here (a
    /// sent message) have no server copy, and a message already gone is
    /// skipped, so a repeat finds nothing to do.
    async fn delete_copies(&mut self, emails: &[RemoteEmailId]) -> Result<(), MailError> {
        if !emails.iter().any(|e| e.0.starts_with(DOWNLOADED)) {
            return Ok(());
        }
        // The session is fresh for this change: numbers are valid for it
        // only.
        self.maildrop = Maildrop::default();
        self.refresh_numbers().await?;
        let mut doomed: Vec<u32> = emails
            .iter()
            .filter_map(|e| e.0.strip_prefix(DOWNLOADED))
            .filter_map(|uidl| self.maildrop.numbers.get(uidl).copied())
            .collect();
        doomed.sort_unstable();
        doomed.dedup();
        for number in doomed {
            match self.with_session(async |s| s.dele(number).await).await {
                Ok(()) | Err(MailError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        // Deletions take effect when the server confirms QUIT.
        if let Some(mut session) = self.session.take() {
            self.maildrop = Maildrop::default();
            session.quit().await?;
        }
        Ok(())
    }
}

impl<C: StreamConnector, R, K> MailBackend for Pop3Account<C, R, K>
where
    C: StreamConnector,
    R: Random,
    K: Clock,
{
    fn capabilities(&self) -> &MailCapabilities {
        &self.capabilities
    }

    fn downloads_mail(&self) -> bool {
        true
    }

    async fn quota(&mut self) -> Result<QuotaStatus, MailError> {
        if !self.quota_read {
            return Err(MailError::Unsupported("reading the quota now"));
        }
        self.quota_read = false;
        read_quota_beside(
            &self.connector,
            &self.settings.address.pop.host,
            &self.settings.user,
            &self.settings.password,
        )
        .await
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(FOLDERS
            .iter()
            .map(|(id, name, role)| RemoteMailbox {
                access: None,
                id: RemoteMailboxId((*id).into()),
                name: (*name).into(),
                parent: None,
                role: Some(*role),
                can_hold_emails: true,
                total_emails: None,
                unread_emails: None,
            })
            .collect())
    }

    async fn list_emails(
        &mut self,
        _mailbox: &RemoteMailboxId,
        _page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        // Mail arrives through `changes`; the store is the listing.
        Ok(EmailPage {
            emails: Vec::new(),
            next: None,
            total: None,
        })
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        if self.maildrop.numbers.is_empty() {
            self.refresh_numbers().await?;
        }
        if self.maildrop.sizes.is_empty() {
            let sizes = self.with_session(async |s| s.list().await).await?;
            self.maildrop.sizes = sizes.into_iter().collect();
        }
        let now = self.now_seconds();
        let mut out = Vec::new();
        for id in ids {
            let Some(number) = self.number_of(id).await? else {
                continue;
            };
            let header = match self.with_session(async |s| s.top(number).await).await {
                Ok(header) => header,
                // Deleted since the listing: left out, as the trait says.
                Err(MailError::NotFound) => continue,
                Err(e) => return Err(e),
            };
            let size = self.maildrop.sizes.get(&number).copied().unwrap_or(0);
            out.push(summarize(id, &header, size, now));
        }
        Ok(out)
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        let Some(number) = self.number_of(id).await? else {
            return Err(MailError::NotFound);
        };
        self.with_session(async |s| s.retr(number).await).await
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        // Nothing seen yet: the first sync downloads everything.
        Ok(Seen::default().token())
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        let seen = Seen::parse(since)?;
        let on_server = self.refresh_numbers().await?;
        let today = self.today();
        let (next, created) = seen.advance(&on_server, today);
        self.expired = match self.settings.address.leave {
            Leave::Days(days) => next
                .older_than(days, today)
                .into_iter()
                .filter(|u| !created.contains(u))
                .collect(),
            Leave::Forever | Leave::No => Vec::new(),
        };
        Ok(ChangesOutcome::Changes(Changes {
            created: created
                .into_iter()
                .map(|u| RemoteEmailId(format!("{DOWNLOADED}{u}")))
                .collect(),
            updated: Vec::new(),
            // The local copy is the mail: a message that left the server
            // leaves only the seen set.
            removed: Removed::Listed(Vec::new()),
            new_state: next.token(),
        }))
    }

    async fn release_downloaded(&mut self, downloaded: &[RemoteEmailId]) -> Result<(), MailError> {
        let mut doomed: Vec<u32> = Vec::new();
        if self.settings.address.leave == Leave::No {
            for id in downloaded {
                if let Some(number) = self.number_of(id).await? {
                    doomed.push(number);
                }
            }
        }
        for uidl in std::mem::take(&mut self.expired) {
            if let Some(&number) = self.maildrop.numbers.get(&uidl) {
                doomed.push(number);
            }
        }
        doomed.sort_unstable();
        doomed.dedup();
        if self.session.is_none() && doomed.is_empty() {
            return Ok(());
        }
        for number in doomed {
            match self.with_session(async |s| s.dele(number).await).await {
                Ok(()) | Err(MailError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        // Deletions take effect when the server confirms QUIT.
        if let Some(mut session) = self.session.take() {
            self.maildrop = Maildrop::default();
            session.quit().await?;
        }
        Ok(())
    }
}

impl<C: StreamConnector, R, K> MailChanges for Pop3Account<C, R, K>
where
    C: StreamConnector,
    R: Random,
    K: Clock,
{
    async fn change_email(
        &mut self,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        match change {
            // Flags and folders exist only in the local store, which the
            // change already updated.
            EmailChange::Keyword { .. } | EmailChange::Mailboxes { .. } => Ok(()),
            EmailChange::Destroy => {
                // A copy made here (a sent message) has no server copy.
                if !email.0.starts_with(DOWNLOADED) {
                    return Ok(());
                }
                self.delete_copies(std::slice::from_ref(email)).await
            }
        }
    }

    async fn create_folder(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailbox, MailError> {
        // The folder exists only in the local store (card p6-03, D74): it
        // gets an id the store keeps across syncs, and no server is asked.
        let mut bytes = [0u8; 8];
        self.random.fill_bytes(&mut bytes);
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        Ok(RemoteMailbox {
            access: None,
            id: RemoteMailboxId(format!("{HERE}{hex}")),
            name: name.to_owned(),
            parent: parent.cloned(),
            role: None,
            can_hold_emails: true,
            total_emails: None,
            unread_emails: None,
        })
    }

    async fn change_folder(&mut self, change: &MailboxChange) -> Result<(), MailError> {
        // Folders, flags and the placement of mail exist only in the local
        // store, which the change already updated (card p4-19). Mail deleted
        // for good loses its server copy too (D74), as one message does.
        match change {
            MailboxChange::Destroy { emails, .. } | MailboxChange::Empty { emails, .. } => {
                self.delete_copies(emails).await
            }
            MailboxChange::Update { .. }
            | MailboxChange::MarkRead { .. }
            | MailboxChange::Share { .. } => Ok(()),
        }
    }
}

impl<C, R, K> MailSubmission for Pop3Account<C, R, K>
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

    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        Ok(WriteCheckpoint(CHECKPOINT.into()))
    }

    async fn save_draft(
        &mut self,
        _message: &OutgoingMessage,
        _folders: &Folders,
        _earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        // A draft lives in the local drafts table; there is no server copy.
        Ok(WriteOutcome {
            remote_id: None,
            checkpoint: WriteCheckpoint(CHECKPOINT.into()),
            already_sent: false,
        })
    }

    async fn send(
        &mut self,
        message: &OutgoingMessage,
        _folders: &Folders,
        _earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let mut recipients: Vec<String> = Vec::new();
        for a in message.to.iter().chain(&message.cc).chain(&message.bcc) {
            if !recipients.iter().any(|r| r.eq_ignore_ascii_case(&a.email)) {
                recipients.push(a.email.clone());
            }
        }
        let envelope = smtp::Envelope {
            from: self.settings.address.address.clone(),
            recipients,
            dsn: message.delivery_receipt,
        };
        let now = self.now_seconds();
        let delivery = mime::build(message, now, &self.random, Copy::Delivery);
        let features = smtp::submit(
            &self.connector,
            &self.settings.address.smtp,
            &self.settings.user,
            &Credential::Password(self.settings.password.clone()),
            &envelope,
            &delivery,
        )
        .await?;
        self.delivery_receipts = features.dsn;
        // Delivered. The copy for the local Sent folder is handed to the
        // queue by `take_sent_copy`.
        let stored = mime::build(message, now, &self.random, Copy::Stored);
        self.sent_copy = Some((message.message_id.clone(), stored));
        Ok(WriteOutcome {
            remote_id: None,
            checkpoint: WriteCheckpoint(CHECKPOINT.into()),
            already_sent: false,
        })
    }

    fn delivery_receipts(&self) -> bool {
        self.delivery_receipts
    }

    async fn send_report(
        &mut self,
        report: &OutgoingReport,
        _folders: &Folders,
        _earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        // As for `send`, nothing on a POP3 server shows whether an earlier
        // attempt got through; a lost answer after the data is
        // `Unconfirmed` and waits for the user.
        let mut recipients: Vec<String> = Vec::new();
        for a in &report.to {
            if !recipients.iter().any(|r| r.eq_ignore_ascii_case(&a.email)) {
                recipients.push(a.email.clone());
            }
        }
        // The null sender: no report may answer a report (RFC 8098
        // section 3).
        let envelope = smtp::Envelope {
            from: String::new(),
            recipients,
            dsn: false,
        };
        smtp::submit(
            &self.connector,
            &self.settings.address.smtp,
            &self.settings.user,
            &Credential::Password(self.settings.password.clone()),
            &envelope,
            &report.raw,
        )
        .await?;
        self.sent_copy = Some((report.message_id.clone(), report.raw.clone()));
        Ok(WriteOutcome {
            remote_id: None,
            checkpoint: WriteCheckpoint(CHECKPOINT.into()),
            already_sent: false,
        })
    }

    async fn discard_draft(
        &mut self,
        _message_id: &str,
        _earlier: Earlier<'_>,
    ) -> Result<(), MailError> {
        Ok(())
    }

    fn take_sent_copy(&mut self, message_id: &str) -> Option<Vec<u8>> {
        match self.sent_copy.take() {
            Some((id, raw)) if id == message_id => Some(raw),
            _ => None,
        }
    }
}

impl<C: StreamConnector, R, K> AutoReplies for Pop3Account<C, R, K> {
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

/// POP3 downloads the server's Inbox only, so the account's rules run on
/// this computer (card p6-02, D73). The server's filters are only read, for
/// the warning about mail they keep from the Inbox.
impl<C: StreamConnector, R: Random, K: Clock> SieveScripts for Pop3Account<C, R, K> {
    fn rules_run_locally(&self) -> bool {
        true
    }

    async fn sieve_scripts(&mut self) -> Result<Vec<SieveScriptInfo>, MailError> {
        let client = self.sieve_client().await?;
        let listed = client.list_scripts().await;
        if listed.is_err() {
            self.sieve_session = None;
        }
        Ok(listed?
            .into_iter()
            .map(|s| SieveScriptInfo {
                id: s.name.clone(),
                name: s.name,
                active: s.active,
            })
            .collect())
    }

    async fn sieve_content(&mut self, id: &str) -> Result<String, MailError> {
        let client = self.sieve_client().await?;
        let text = client.get_script(id).await;
        // One script is read per run; the session is not kept.
        if let Some(mut client) = self.sieve_session.take() {
            client.logout().await;
        }
        text
    }
}

impl<C: StreamConnector, R, K> MailImport for Pop3Account<C, R, K> {}

/// A POP3 account has no calendars or contacts.
impl<C: StreamConnector, R, K> PimBackend for Pop3Account<C, R, K> {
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
        _after: Option<&nomailer_core::backend::mail::PageCursor>,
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
