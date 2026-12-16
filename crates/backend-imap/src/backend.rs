//! The IMAP Mail backend: reading (the spike of card p0-09) and, since the
//! early start of P5 (D33), changes, drafts and the copy in Sent.

use std::collections::{BTreeMap, HashMap};
use std::fmt;

use async_imap::imap_proto::{
    BodyContentCommon, BodyContentSinglePart, BodyStructure, NameAttribute, Response,
};
use async_imap::types::{Fetch, Mailbox, StatusAttribute, UnsolicitedResponse};
use async_imap::{Client, Session};
use futures_util::TryStreamExt;
use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailAddress, EmailPage, EmailSummary, IdCount,
    IdPage, MailBackend, MailCapabilities, MailError, MailboxRole, PageCursor, PageRequest,
    RemoteEmailId, RemoteMailbox, RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::model::{QuotaStatus, QuotaUsage};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

use crate::credential::{Credential, Xoauth2, xoauth2_payload};
use crate::flags::map_flags;
use crate::refs::{Cursor, EmailRef, MailboxState, uid_set};
use crate::sign_in::SignInError;
use crate::{Endpoint, Security, StreamConnector, headers, utf7};

/// Attributes fetched for a message summary. `References` and the
/// envelope's `In-Reply-To` feed local threading (see "Local threading" in
/// the architecture document); `BODYSTRUCTURE` tells whether the message
/// has a file attached (card ux-18); the three fields that carry importance
/// come with `References` in one header fetch (card ux-21, D67).
pub(crate) const SUMMARY_ITEMS: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE ENVELOPE BODYSTRUCTURE \
     BODY.PEEK[HEADER.FIELDS (REFERENCES IMPORTANCE X-PRIORITY PRIORITY)])";

/// What the server advertised after login.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ServerFeatures {
    pub condstore: bool,
    pub qresync: bool,
    pub special_use: bool,
    pub idle: bool,
    pub moves: bool,
    pub uidplus: bool,
    /// Gmail's extensions; Gmail files sent mail itself.
    pub gmail: bool,
    /// `STATUS` inside `LIST` (RFC 5819).
    pub list_status: bool,
    /// `UNSELECT` (RFC 3691).
    pub unselect: bool,
    /// `QUOTA` (RFC 2087, RFC 9208), or a `QUOTA=RES-` capability.
    pub quota: bool,
}

impl ServerFeatures {
    /// The code path taken in each area, for the compatibility suite (see
    /// "Compatibility suite" in the architecture document).
    pub(crate) fn paths(&self) -> Vec<(&'static str, &'static str)> {
        vec![
            (
                "change tracking",
                if self.qresync {
                    "QRESYNC: CHANGEDSINCE with VANISHED"
                } else if self.condstore {
                    "CONDSTORE: CHANGEDSINCE, removals by UID SEARCH"
                } else {
                    "scan: UID SEARCH UNDELETED over the stored window"
                },
            ),
            (
                "unchanged folders",
                if self.qresync {
                    "skipped by HIGHESTMODSEQ from STATUS"
                } else if self.condstore {
                    "skipped by HIGHESTMODSEQ and MESSAGES from STATUS"
                } else {
                    "selected on every sync"
                },
            ),
            (
                "folder roles",
                if self.special_use {
                    "SPECIAL-USE attributes"
                } else {
                    "guessed from folder names"
                },
            ),
            (
                "folder counts",
                if self.list_status {
                    "LIST-STATUS"
                } else {
                    "STATUS per folder"
                },
            ),
            (
                "move",
                if self.moves {
                    "UID MOVE"
                } else {
                    "UID COPY, then removal"
                },
            ),
            (
                "removal",
                if self.uidplus {
                    "\\Deleted, then UID EXPUNGE"
                } else {
                    "\\Deleted only (no EXPUNGE)"
                },
            ),
            (
                "end of selection",
                if self.unselect {
                    "UNSELECT"
                } else {
                    "selection kept"
                },
            ),
            (
                "new mail",
                if self.idle {
                    "IDLE on a second connection"
                } else {
                    "polling"
                },
            ),
            (
                "mailbox quota",
                if self.quota {
                    "GETQUOTAROOT INBOX, STORAGE resource"
                } else {
                    "not offered"
                },
            ),
            (
                "copy in Sent",
                if self.gmail {
                    "filed by the server (X-GM-EXT-1)"
                } else {
                    "APPEND to Sent"
                },
            ),
            (
                "labels",
                if self.gmail {
                    "views of All Mail by X-GM-LABELS (when \\All is listed)"
                } else {
                    "one copy per folder"
                },
            ),
        ]
    }
}

/// What the server advertised and which code paths the backend takes; the
/// compatibility suite reports it. Capability names only, nothing that
/// identifies the server or the account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerReport {
    /// The `CAPABILITY` response after login, sorted.
    pub capabilities: Vec<String>,
    /// Area and path, in a fixed order.
    pub paths: Vec<(&'static str, &'static str)>,
}

/// An IMAP account over one connection.
pub struct ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    pub(crate) session: Session<S>,
    pub(crate) features: ServerFeatures,
    capabilities: MailCapabilities,
    /// Hierarchy delimiter of each mailbox from the last `LIST`.
    pub(crate) delimiters: HashMap<String, String>,
    /// The selected mailbox and its UIDVALIDITY, which a server does not
    /// change while the mailbox is selected.
    selected: Option<(String, u32)>,
    /// State of each mailbox from the last `LIST`, used once by `changes`
    /// to skip a mailbox that has not changed (QRESYNC only).
    statuses: HashMap<String, MailboxState>,
    /// The capability names advertised after login, sorted.
    advertised: Vec<String>,
    /// The UIDs of one mailbox from the `UID SEARCH` of its first
    /// `list_ids` page, ascending, with the mailbox and its UIDVALIDITY:
    /// later pages of the same listing take their UIDs from it, so a
    /// mailbox is searched once per listing (D49).
    listing: Option<(String, u32, Vec<u32>)>,
    /// Gmail's folders from the last `LIST` (D81); `None` before it or
    /// without `X-GM-EXT-1`.
    pub(crate) gmail: Option<crate::gmail::GmailFolders>,
}

impl<S> fmt::Debug for ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ImapMailBackend")
            .field("features", &self.features)
            .finish_non_exhaustive()
    }
}

pub(crate) fn imap_error(error: async_imap::error::Error) -> MailError {
    use async_imap::error::Error;
    // Server text is left out on purpose: it can echo addresses or mailbox
    // names, and these errors may end up in logs.
    match error {
        Error::Io(e) => MailError::Network(e.kind().to_string()),
        Error::ConnectionLost => MailError::Network("connection lost".into()),
        Error::No(_) => MailError::Protocol("the server answered NO".into()),
        Error::Bad(_) => MailError::Protocol("the server answered BAD".into()),
        Error::Parse(_) => MailError::Protocol("unparseable response".into()),
        Error::Validate(_) => MailError::InvalidReference("invalid character in command".into()),
        Error::Append => MailError::Protocol("append failed".into()),
        // The error enum is non-exhaustive.
        _ => MailError::Protocol("unknown IMAP error".into()),
    }
}

/// How a `NO` answer is to be understood, from its response code (RFC 5530).
/// The library keeps the code, when it does not parse it itself, only inside
/// the error text, so the text is searched for the bracketed code.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// `UNAVAILABLE`, `SERVERBUG`, `LIMIT`, `INUSE`: may work later.
    Temporary,
    /// `NOPERM`, `AUTHORIZATIONFAILED`, `EXPIRED`, `PRIVACYREQUIRED`:
    /// the account may not do this.
    Forbidden,
    /// No code, or one that says the object or credentials are wrong.
    Other,
}

pub(crate) fn refusal_of(text: &str) -> Refusal {
    let has = |codes: &[&str]| {
        let text = text.to_ascii_uppercase();
        codes.iter().any(|c| text.contains(&format!("[{c}]")))
    };
    if has(&["UNAVAILABLE", "SERVERBUG", "LIMIT", "INUSE"]) {
        Refusal::Temporary
    } else if has(&[
        "NOPERM",
        "AUTHORIZATIONFAILED",
        "EXPIRED",
        "PRIVACYREQUIRED",
    ]) {
        Refusal::Forbidden
    } else {
        Refusal::Other
    }
}

/// A write the server refused: transient, forbidden, or rejected.
pub(crate) fn write_error(error: async_imap::error::Error) -> MailError {
    match error {
        async_imap::error::Error::No(text) => match refusal_of(&text) {
            Refusal::Temporary => MailError::Network("server unavailable".into()),
            _ => MailError::Rejected("imapRefused".into()),
        },
        other => imap_error(other),
    }
}

/// Reads one line (up to LF) from a stream that is not yet handed to the
/// IMAP library. Byte by byte, so nothing after the line is consumed.
async fn read_line<P: AsyncRead + Unpin>(stream: &mut P) -> Result<String, MailError> {
    let mut line = Vec::new();
    loop {
        let mut byte = [0u8; 1];
        let n = stream
            .read(&mut byte)
            .await
            .map_err(|e| MailError::Network(e.kind().to_string()))?;
        if n == 0 {
            return Err(MailError::Network("connection closed".into()));
        }
        if byte[0] == b'\n' {
            return Ok(String::from_utf8_lossy(&line).trim_end().to_owned());
        }
        if line.len() > 8192 {
            return Err(MailError::Protocol("line too long".into()));
        }
        line.push(byte[0]);
    }
}

/// Asks a plain connection to switch to TLS (RFC 2595): reads the greeting,
/// sends `STARTTLS` and waits for its answer. Never falls back to plain text.
pub(crate) async fn starttls<P: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut P,
) -> Result<(), MailError> {
    let greeting = read_line(stream).await?;
    let upper = greeting.to_ascii_uppercase();
    if upper.starts_with("* BYE") {
        return Err(MailError::Network("server unavailable".into()));
    }
    if !upper.starts_with("* OK") {
        return Err(MailError::Protocol("unexpected greeting".into()));
    }
    stream
        .write_all(b"T0 STARTTLS\r\n")
        .await
        .map_err(|e| MailError::Network(e.kind().to_string()))?;
    stream
        .flush()
        .await
        .map_err(|e| MailError::Network(e.kind().to_string()))?;
    loop {
        let line = read_line(stream).await?;
        if let Some(rest) = line.strip_prefix("T0 ") {
            return if rest.to_ascii_uppercase().starts_with("OK") {
                Ok(())
            } else {
                Err(MailError::Unsupported(
                    "an IMAP server that does not offer STARTTLS on this port",
                ))
            };
        }
    }
}

/// Reads an IMAP greeting from a stream not yet handed to the IMAP library.
async fn read_greeting<P: AsyncRead + Unpin>(stream: &mut P) -> Result<(), MailError> {
    let greeting = read_line(stream).await?;
    let upper = greeting.to_ascii_uppercase();
    if upper.starts_with("* BYE") {
        return Err(MailError::Network("server unavailable".into()));
    }
    if !upper.starts_with("* OK") {
        return Err(MailError::Protocol("unexpected greeting".into()));
    }
    Ok(())
}

/// Asks for the capabilities over an encrypted stream not yet handed to the
/// IMAP library, and refuses a server that does not list `AUTH=XOAUTH2`
/// (D84): the token is never sent to a server that did not ask for it.
pub(crate) async fn require_xoauth2<P: AsyncRead + AsyncWrite + Unpin>(
    stream: &mut P,
) -> Result<(), MailError> {
    let network = |e: std::io::Error| MailError::Network(e.kind().to_string());
    stream
        .write_all(b"T1 CAPABILITY\r\n")
        .await
        .map_err(network)?;
    stream.flush().await.map_err(network)?;
    let mut offered = false;
    loop {
        let line = read_line(stream).await?;
        let upper = line.to_ascii_uppercase();
        if let Some(rest) = upper.strip_prefix("* CAPABILITY ") {
            offered |= rest.split_whitespace().any(|c| c == "AUTH=XOAUTH2");
        } else if let Some(rest) = upper.strip_prefix("T1 ") {
            if !rest.starts_with("OK") {
                return Err(MailError::Protocol("CAPABILITY refused".into()));
            }
            break;
        }
    }
    if offered {
        Ok(())
    } else {
        Err(MailError::Unsupported(
            "an IMAP server without token sign-in (AUTH=XOAUTH2)",
        ))
    }
}

impl<S> ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    /// Opens a stream through the shell, with implicit TLS or `STARTTLS` as
    /// the endpoint says, and signs in with `credential`.
    pub async fn connect<C>(
        connector: &C,
        endpoint: &Endpoint,
        user: &str,
        credential: &Credential,
    ) -> Result<Self, MailError>
    where
        C: StreamConnector<Stream = S>,
    {
        Self::connect_reporting(connector, endpoint, user, credential)
            .await
            .map_err(|e| e.error)
    }

    /// [`Self::connect`], keeping what the server said when it refused the
    /// login (card p5-12).
    pub async fn connect_reporting<C>(
        connector: &C,
        endpoint: &Endpoint,
        user: &str,
        credential: &Credential,
    ) -> Result<Self, SignInError>
    where
        C: StreamConnector<Stream = S>,
    {
        let network = |e: std::io::Error| MailError::Network(e.kind().to_string());
        match endpoint.security {
            Security::Tls => {
                let stream = connector.connect_tls(endpoint).await.map_err(network)?;
                Self::login_reporting(stream, user, credential).await
            }
            Security::StartTls => {
                let mut plain = connector.connect_plain(endpoint).await.map_err(network)?;
                starttls(&mut plain).await?;
                let mut stream = connector
                    .start_tls(plain, &endpoint.host)
                    .await
                    .map_err(network)?;
                if credential.is_bearer() {
                    // RFC 2595: what was said before TLS is not trusted.
                    require_xoauth2(&mut stream).await?;
                }
                Self::authenticate(Client::new(stream), user, credential).await
            }
        }
    }

    /// Reads the greeting and signs in over an already encrypted stream.
    pub async fn login(stream: S, user: &str, credential: &Credential) -> Result<Self, MailError> {
        Self::login_reporting(stream, user, credential)
            .await
            .map_err(|e| e.error)
    }

    async fn login_reporting(
        mut stream: S,
        user: &str,
        credential: &Credential,
    ) -> Result<Self, SignInError> {
        if credential.is_bearer() {
            // The greeting and `CAPABILITY` are read before the stream is
            // handed to the IMAP library, byte by byte, as for `STARTTLS`.
            read_greeting(&mut stream).await?;
            require_xoauth2(&mut stream).await?;
            return Self::authenticate(Client::new(stream), user, credential).await;
        }
        let mut client = Client::new(stream);
        client
            .read_response()
            .await
            .map_err(|e| MailError::Network(e.kind().to_string()))?
            .ok_or_else(|| MailError::Network("no greeting".into()))?;
        Self::authenticate(client, user, credential).await
    }

    /// Signs in on a client whose greeting was already read: `LOGIN` with a
    /// password, `AUTHENTICATE XOAUTH2` with a token (D84).
    async fn authenticate(
        client: Client<S>,
        user: &str,
        credential: &Credential,
    ) -> Result<Self, SignInError> {
        let refused = |e: async_imap::error::Error| match e {
            async_imap::error::Error::No(text) => match refusal_of(&text) {
                Refusal::Temporary => {
                    SignInError::from(MailError::Network("server unavailable".into()))
                }
                _ => SignInError {
                    error: MailError::Authentication,
                    server_says: crate::sign_in::imap_server_says(&text),
                },
            },
            // Only CR and LF fail validation; they cannot be sent in a
            // quoted string, so this credential cannot be used.
            async_imap::error::Error::Validate(_) => SignInError::from(MailError::Unsupported(
                "a user name or password containing a line break",
            )),
            other => SignInError::from(imap_error(other)),
        };
        let mut session = match credential {
            Credential::Password(password) => client
                .login(user, password)
                .await
                .map_err(|(e, _)| refused(e))?,
            Credential::Bearer(token) => {
                let payload = xoauth2_payload(user, token).ok_or(SignInError::from(
                    MailError::Unsupported("a user name or token containing control characters"),
                ))?;
                client
                    .authenticate("XOAUTH2", Xoauth2::new(payload))
                    .await
                    .map_err(|(e, _)| refused(e))?
            }
        };

        let caps = session.capabilities().await.map_err(imap_error)?;
        let mut advertised: Vec<String> = caps
            .iter()
            .map(|c| match c {
                async_imap::types::Capability::Imap4rev1 => "IMAP4rev1".to_owned(),
                async_imap::types::Capability::Auth(m) => format!("AUTH={m}"),
                async_imap::types::Capability::Atom(a) => a.clone(),
            })
            .collect();
        advertised.sort();
        let qresync = caps.has_str("QRESYNC");
        let features = ServerFeatures {
            // RFC 7162 section 3.2.3: QRESYNC implies CONDSTORE.
            condstore: qresync || caps.has_str("CONDSTORE"),
            qresync,
            special_use: caps.has_str("SPECIAL-USE"),
            idle: caps.has_str("IDLE"),
            moves: caps.has_str("MOVE"),
            uidplus: caps.has_str("UIDPLUS"),
            gmail: caps.has_str("X-GM-EXT-1"),
            list_status: caps.has_str("LIST-STATUS"),
            unselect: caps.has_str("UNSELECT"),
            quota: advertised.iter().any(|c| {
                let c = c.to_ascii_uppercase();
                c == "QUOTA" || c.starts_with("QUOTA=RES-")
            }),
        };
        if features.qresync {
            session
                .run_command_and_check_ok("ENABLE QRESYNC")
                .await
                .map_err(imap_error)?;
        }

        let capabilities = MailCapabilities {
            mailboxes: true,
            // A COPY is a new server object; on Gmail one message is in
            // the folder of each of its labels (D81).
            email_in_several_mailboxes: features.gmail,
            sync_scope: SyncScopeKind::PerMailbox,
            change_tracking: if features.qresync {
                ChangeTracking::Exact
            } else if features.condstore {
                ChangeTracking::ExactExceptRemovals
            } else {
                ChangeTracking::Scan
            },
            // PERMANENTFLAGS is per mailbox; an account-wide answer would be a
            // guess, so the conservative one is given.
            custom_keywords: false,
            // Mailbox ids are names. OBJECTID (RFC 8474) is not used.
            stable_mailbox_ids: false,
            server_preview: false,
            // The core threads IMAP mail locally (see "Local threading").
            server_threads: false,
            server_search: false,
            // The header backfill lists every folder by UID (D49); Load
            // older by date is gone for IMAP.
            list_by_date: false,
            list_ids: true,
        };
        Ok(Self {
            session,
            features,
            capabilities,
            delimiters: HashMap::new(),
            selected: None,
            statuses: HashMap::new(),
            advertised,
            listing: None,
            gmail: None,
        })
    }

    /// The server's capabilities and the code paths taken.
    #[must_use]
    pub fn server_report(&self) -> ServerReport {
        ServerReport {
            capabilities: self.advertised.clone(),
            paths: self.features.paths(),
        }
    }

    /// Checks that the connection still works, before an idle session is
    /// used again.
    ///
    /// # Errors
    ///
    /// Fails if the server does not answer.
    pub async fn noop(&mut self) -> Result<(), MailError> {
        self.session.noop().await.map_err(imap_error)
    }

    /// The server offers IDLE (RFC 2177).
    #[must_use]
    pub fn supports_idle(&self) -> bool {
        self.features.idle
    }

    /// The hierarchy delimiter from the last `LIST`: the one of `INBOX`,
    /// else the smallest one seen (servers use one per namespace, and the
    /// personal namespace holds the user's folders). `None` before any
    /// `LIST` or on a server without hierarchy.
    #[must_use]
    pub fn hierarchy_delimiter(&self) -> Option<String> {
        self.delimiters
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case("INBOX"))
            .map(|(_, d)| d)
            .or_else(|| self.delimiters.values().min())
            .filter(|d| !d.is_empty())
            .cloned()
    }

    /// Lists the mailboxes when no `LIST` has run in this session, so that
    /// [`Self::hierarchy_delimiter`] knows the answer.
    pub(crate) async fn learn_delimiters(&mut self) -> Result<(), MailError> {
        if self.delimiters.is_empty() {
            nomailer_core::backend::MailBackend::list_mailboxes(self).await?;
        }
        Ok(())
    }

    /// Ends the session politely. Errors are ignored: the connection is
    /// dropped either way.
    pub async fn logout(mut self) {
        let _ = self.session.logout().await;
    }

    /// Drops unsolicited responses left from earlier commands. The library
    /// queues them in a bounded channel and discards new ones once it is
    /// full, so it must be emptied before each command whose unsolicited
    /// output matters.
    pub(crate) fn drain_unsolicited(&mut self) -> Vec<UnsolicitedResponse> {
        let mut drained = Vec::new();
        while let Ok(response) = self.session.unsolicited_responses.try_recv() {
            drained.push(response);
        }
        drained
    }

    pub(crate) async fn select(&mut self, mailbox: &str) -> Result<(Mailbox, u32), MailError> {
        self.drain_unsolicited();
        // A failed SELECT leaves no mailbox selected (RFC 3501 section 6.3.1).
        self.selected = None;
        let selected = if self.features.condstore {
            self.session.select_condstore(mailbox).await
        } else {
            self.session.select(mailbox).await
        }
        .map_err(|e| match e {
            async_imap::error::Error::No(text) => match refusal_of(&text) {
                Refusal::Temporary => MailError::Network("server unavailable".into()),
                Refusal::Forbidden => {
                    MailError::Protocol("access to the mailbox was refused".into())
                }
                Refusal::Other => MailError::NotFound,
            },
            other => imap_error(other),
        })?;
        let uid_validity = selected
            .uid_validity
            .ok_or_else(|| MailError::Protocol("mailbox has no UIDVALIDITY".into()))?;
        self.selected = Some((mailbox.to_owned(), uid_validity));
        Ok((selected, uid_validity))
    }

    /// Selects `mailbox` unless it is already selected, and returns its
    /// UIDVALIDITY and whether a `SELECT` was sent. For commands that need
    /// no counters: a body, summaries, a change.
    pub(crate) async fn ensure_selected(
        &mut self,
        mailbox: &str,
    ) -> Result<(u32, bool), MailError> {
        if let Some((name, uid_validity)) = &self.selected
            && name == mailbox
        {
            let uid_validity = *uid_validity;
            self.drain_unsolicited();
            return Ok((uid_validity, false));
        }
        let (_, uid_validity) = self.select(mailbox).await?;
        Ok((uid_validity, true))
    }

    /// Forgets the remembered selection, so the next command selects again.
    pub(crate) fn forget_selection(&mut self) {
        self.selected = None;
    }

    /// The items asked of `STATUS`: the counts, and with `CONDSTORE` the
    /// state that lets `changes` skip an unchanged mailbox (card p2-35).
    fn status_items(&self) -> &'static str {
        if self.features.condstore || self.features.qresync {
            "(MESSAGES UNSEEN UIDNEXT UIDVALIDITY HIGHESTMODSEQ)"
        } else {
            "(MESSAGES UNSEEN)"
        }
    }

    /// Ends the selection before `LIST`, so that every mailbox's `STATUS`
    /// can be trusted (RFC 3501 advises against `STATUS` on the selected
    /// mailbox). Without `UNSELECT` the selection stays, and that mailbox
    /// is not skipped.
    async fn unselect(&mut self) {
        if self.selected.is_some()
            && self.features.unselect
            && self
                .session
                .run_command_and_check_ok("UNSELECT")
                .await
                .is_ok()
        {
            self.selected = None;
        }
    }

    fn state_of(mailbox: &Mailbox, uid_validity: u32) -> MailboxState {
        MailboxState {
            uid_validity,
            uid_next: mailbox.uid_next.unwrap_or(1),
            highest_modseq: mailbox.highest_modseq.unwrap_or(0),
            messages: Some(mailbox.exists),
        }
    }

    pub(crate) async fn search(&mut self, query: &str) -> Result<Vec<u32>, MailError> {
        let found = self.session.uid_search(query).await.map_err(imap_error)?;
        let mut uids: Vec<u32> = found.into_iter().collect();
        uids.sort_unstable();
        Ok(uids)
    }

    pub(crate) async fn fetch(
        &mut self,
        uids: &[u32],
        items: &str,
    ) -> Result<Vec<Fetch>, MailError> {
        if uids.is_empty() {
            return Ok(Vec::new());
        }
        self.session
            .uid_fetch(uid_set(uids), items)
            .await
            .map_err(imap_error)?
            .try_collect()
            .await
            .map_err(imap_error)
    }

    /// Summaries for UIDs in the selected mailbox, newest first. Messages
    /// marked `\Deleted` are left out (RFC 8621 section 4.1.1).
    async fn summaries(
        &mut self,
        mailbox: &str,
        uid_validity: u32,
        uids: &[u32],
    ) -> Result<Vec<EmailSummary>, MailError> {
        // On Gmail with views, a message in All Mail is in the folder of
        // each of its labels (D81).
        let gmail = self
            .gmail
            .as_ref()
            .filter(|g| g.labels() && g.all.as_deref() == Some(mailbox))
            .cloned();
        let items = if gmail.is_some() {
            crate::gmail::LABELLED_SUMMARY_ITEMS
        } else {
            SUMMARY_ITEMS
        };
        let mut fetched = self.fetch(uids, items).await?;
        fetched.sort_by_key(|f| std::cmp::Reverse(f.uid));
        Ok(fetched
            .iter()
            .filter_map(|f| {
                let mut s = summary(f, mailbox, uid_validity)?;
                if let Some(g) = &gmail {
                    s.mailboxes = g.memberships(mailbox, f.gmail_labels());
                }
                Some(s)
            })
            .collect())
    }

    /// The status of a mailbox from `STATUS`, or `None` when the server
    /// refuses it.
    async fn status(&mut self, mailbox: &str) -> Option<Status> {
        let items = self.status_items();
        let status = self.session.status(mailbox, items).await.ok()?;
        Some(Status {
            messages: Some(status.exists),
            unseen: status.unseen,
            uid_next: status.uid_next,
            uid_validity: status.uid_validity,
            highest_modseq: status.highest_modseq,
        })
    }

    /// The state `changes` may compare with a token, if the status has all
    /// of it.
    fn remember_status(&mut self, mailbox: &str, status: &Status) {
        if let (Some(uid_validity), Some(uid_next), Some(highest_modseq), Some(messages)) = (
            status.uid_validity,
            status.uid_next,
            status.highest_modseq,
            status.messages,
        ) {
            self.statuses.insert(
                mailbox.to_owned(),
                MailboxState {
                    uid_validity,
                    uid_next,
                    highest_modseq,
                    messages: Some(messages),
                },
            );
        }
    }
}

/// What `STATUS` told about one mailbox.
#[derive(Debug, Default, Clone, Copy)]
struct Status {
    messages: Option<u32>,
    unseen: Option<u32>,
    uid_next: Option<u32>,
    uid_validity: Option<u32>,
    highest_modseq: Option<u64>,
}

impl Status {
    fn from_attributes(attributes: &[StatusAttribute]) -> Self {
        let mut status = Self::default();
        for a in attributes {
            match a {
                StatusAttribute::Messages(n) => status.messages = Some(*n),
                StatusAttribute::Unseen(n) => status.unseen = Some(*n),
                StatusAttribute::UidNext(n) => status.uid_next = Some(*n),
                StatusAttribute::UidValidity(n) => status.uid_validity = Some(*n),
                StatusAttribute::HighestModSeq(n) => status.highest_modseq = Some(*n),
                _ => {}
            }
        }
        status
    }
}

/// The quota that counts: the `STORAGE` resource (RFC 9208 section 5.1, in
/// units of 1024 octets) of the quota root with the least space left.
/// Resources not listed are not limited (section 4.2.1). A limit of zero is
/// taken as no limit: servers that cannot tell say it so, and a false
/// "mailbox full" is worse than no meter.
pub(crate) fn storage_quota(quotas: &[async_imap::types::Quota]) -> Option<QuotaUsage> {
    use async_imap::types::QuotaResourceName;
    quotas
        .iter()
        .flat_map(|q| q.resources.iter())
        .filter(|r| r.name == QuotaResourceName::Storage && r.limit > 0)
        .map(|r| QuotaUsage {
            used: r.usage.saturating_mul(1024),
            hard_limit: r.limit.saturating_mul(1024),
            soft_limit: None,
            warn_limit: None,
        })
        .min_by_key(|q| q.hard_limit.saturating_sub(q.used))
}

fn lossy(bytes: Option<&[u8]>) -> Option<String> {
    bytes.map(|b| String::from_utf8_lossy(b).into_owned())
}

fn addresses(list: Option<&Vec<async_imap::imap_proto::Address<'_>>>) -> Vec<EmailAddress> {
    list.map(|addresses| {
        addresses
            .iter()
            .filter_map(|a| {
                let local = lossy(a.mailbox.as_deref())?;
                let host = lossy(a.host.as_deref())?;
                Some(EmailAddress {
                    name: a
                        .name
                        .as_deref()
                        .map(headers::decode_text)
                        .filter(|n| !n.is_empty()),
                    email: format!("{local}@{host}"),
                })
            })
            .collect()
    })
    .unwrap_or_default()
}

/// Whether a message's structure holds a file, by the rule of
/// `nomailer_core::attachment::has_attachment`: a part counts when its
/// disposition is `attachment`, or when it has no `inline` disposition, no
/// `Content-ID` and is not text. A forwarded message (`message/rfc822`)
/// counts as a whole.
fn has_attachment(structure: &BodyStructure<'_>) -> bool {
    fn part(common: &BodyContentCommon<'_>, other: &BodyContentSinglePart<'_>, text: bool) -> bool {
        match common
            .disposition
            .as_ref()
            .map(|d| d.ty.to_ascii_lowercase())
        {
            Some(d) if d == "attachment" => true,
            Some(d) if d == "inline" => false,
            _ => other.id.is_none() && !text,
        }
    }
    match structure {
        BodyStructure::Multipart { bodies, .. } => bodies.iter().any(has_attachment),
        BodyStructure::Text { common, other, .. } => part(common, other, true),
        BodyStructure::Basic { common, other, .. }
        | BodyStructure::Message { common, other, .. } => part(common, other, false),
    }
}

fn summary(fetch: &Fetch, mailbox: &str, uid_validity: u32) -> Option<EmailSummary> {
    let uid = fetch.uid?;
    let flags = map_flags(fetch.flags());
    if flags.deleted {
        return None;
    }
    let envelope = fetch.envelope();
    let message_id = envelope
        .and_then(|e| e.message_id.as_deref())
        .and_then(|raw| headers::message_ids(raw).into_iter().next());
    let in_reply_to = envelope
        .and_then(|e| e.in_reply_to.as_deref())
        .and_then(|raw| headers::message_ids(raw).into_iter().next());
    // The parent chain for local threading (RFC 5256 section 3): the
    // message ids of `References`, else the first of `In-Reply-To`.
    let mut references = fetch.header().map(headers::references).unwrap_or_default();
    if references.is_empty() {
        references.extend(in_reply_to);
    }
    Some(EmailSummary {
        importance: fetch
            .header()
            .map(nomailer_core::importance::Importance::of)
            .unwrap_or_default(),
        id: EmailRef {
            mailbox: mailbox.to_owned(),
            uid_validity,
            uid,
        }
        .encode(),
        mailboxes: vec![RemoteMailboxId(mailbox.to_owned())],
        message_id,
        // Computed by the core's local threading.
        thread_id: None,
        references,
        subject: envelope
            .and_then(|e| e.subject.as_deref())
            .map(headers::decode_text),
        from: addresses(envelope.and_then(|e| e.from.as_ref())),
        to: addresses(envelope.and_then(|e| e.to.as_ref())),
        cc: addresses(envelope.and_then(|e| e.cc.as_ref())),
        received_at: fetch.internal_date().map(|d| d.timestamp()),
        keywords: flags.keywords,
        size: u64::from(fetch.size.unwrap_or(0)),
        preview: None,
        has_attachment: fetch.bodystructure().is_some_and(has_attachment),
    })
}

fn special_use(attributes: &[NameAttribute<'_>]) -> Option<MailboxRole> {
    attributes.iter().find_map(|a| match a {
        NameAttribute::Sent => Some(MailboxRole::Sent),
        NameAttribute::Drafts => Some(MailboxRole::Drafts),
        NameAttribute::Trash => Some(MailboxRole::Trash),
        NameAttribute::Junk => Some(MailboxRole::Junk),
        NameAttribute::Archive => Some(MailboxRole::Archive),
        // RFC 9979 section 8.1; parsed as an extension attribute.
        NameAttribute::Extension(name) if name.eq_ignore_ascii_case("\\snoozed") => {
            Some(MailboxRole::Snoozed)
        }
        _ => None,
    })
}

/// Common names of special-use folders, most usual first. A guess; see
/// "Special-use folders" in the architecture document.
const ROLE_NAMES: &[(MailboxRole, &[&str])] = &[
    (
        MailboxRole::Sent,
        &["sent", "sent items", "sent messages", "sent mail"],
    ),
    (MailboxRole::Drafts, &["drafts", "draft"]),
    (
        MailboxRole::Trash,
        &["trash", "deleted items", "deleted messages"],
    ),
    (
        MailboxRole::Junk,
        &["junk", "junk e-mail", "junk email", "spam"],
    ),
    (MailboxRole::Archive, &["archive", "archives"]),
];

/// The role a folder's name suggests, with the name's rank among the names
/// of that role (0 is the most usual).
fn role_by_name(name: &str) -> Option<(MailboxRole, usize)> {
    let lower = name.to_lowercase();
    ROLE_NAMES.iter().find_map(|(role, names)| {
        names
            .iter()
            .position(|n| *n == lower)
            .map(|rank| (*role, rank))
    })
}

/// One listed folder, as role assignment sees it.
struct RoleInput {
    inbox: bool,
    /// The role its special-use attribute gives, if any.
    attribute: Option<MailboxRole>,
    /// The decoded name of a selectable top-level folder; `None` otherwise.
    guessable_name: Option<String>,
}

/// Roles for listed folders, at most one folder per role. INBOX first, then
/// special-use attributes in listing order; each role no attribute claims
/// falls back to the best-known top-level name, so a server that marks only
/// some folders (or none) still gets the rest. Among several names for one
/// role the rank, then the name decide, never the listing order.
fn assign_roles(folders: &[RoleInput]) -> Vec<Option<MailboxRole>> {
    let mut roles = vec![None; folders.len()];
    let mut taken = Vec::new();
    for (i, f) in folders.iter().enumerate() {
        let role = if f.inbox {
            Some(MailboxRole::Inbox)
        } else {
            f.attribute
        };
        if let Some(role) = role
            && !taken.contains(&role)
        {
            roles[i] = Some(role);
            taken.push(role);
        }
    }
    let mut guesses: Vec<(usize, &str, MailboxRole, usize)> = folders
        .iter()
        .enumerate()
        .filter(|(_, f)| !f.inbox && f.attribute.is_none())
        .filter_map(|(i, f)| {
            let name = f.guessable_name.as_deref()?;
            role_by_name(name).map(|(role, rank)| (i, name, role, rank))
        })
        .collect();
    guesses.sort_by(|a, b| (a.3, a.1, a.0).cmp(&(b.3, b.1, b.0)));
    for (i, _, role, _) in guesses {
        if !taken.contains(&role) {
            roles[i] = Some(role);
            taken.push(role);
        }
    }
    roles
}

/// UIDs below `below` reported in `VANISHED (EARLIER)` responses. Only
/// messages that existed at the previous state can have vanished since, and
/// clamping keeps a hostile range such as `1:4294967295` from being expanded
/// into billions of UIDs.
fn vanished(responses: &[UnsolicitedResponse], below: u32) -> Vec<u32> {
    let mut uids = Vec::new();
    for response in responses {
        if let UnsolicitedResponse::Other(data) = response
            && let Response::Vanished {
                earlier: true,
                uids: ranges,
            } = data.parsed()
        {
            for range in ranges {
                let start = (*range.start()).max(1);
                let end = (*range.end()).min(below.saturating_sub(1));
                if start <= end {
                    uids.extend(start..=end);
                }
            }
        }
    }
    uids.sort_unstable();
    uids.dedup();
    uids
}

impl<S> MailBackend for ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    fn capabilities(&self) -> &MailCapabilities {
        &self.capabilities
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        self.statuses.clear();
        self.unselect().await;
        self.drain_unsolicited();
        // RFC 6154 section 2: plain LIST MAY carry special-use attributes;
        // the RETURN option makes them certain where it is supported. With
        // LIST-STATUS the counts come in the same command.
        let mut returns = Vec::new();
        if self.features.special_use {
            returns.push("SPECIAL-USE".to_owned());
        }
        if self.features.list_status {
            returns.push(format!("STATUS {}", self.status_items()));
        }
        let pattern = if returns.is_empty() {
            "\"*\"".to_owned()
        } else {
            format!("\"*\" RETURN ({})", returns.join(" "))
        };
        let names: Vec<_> = self
            .session
            .list(Some(""), Some(&pattern))
            .await
            .map_err(imap_error)?
            .try_collect()
            .await
            .map_err(imap_error)?;
        let mut mailboxes = Vec::new();
        let mut role_inputs = Vec::new();
        self.delimiters.clear();
        let mut gmail = self
            .features
            .gmail
            .then(crate::gmail::GmailFolders::default);
        // On Gmail, All Mail is where Archive puts mail (D81): it takes the
        // Archive role unless a folder carries `\Archive`.
        let all_is_archive = self.features.gmail
            && !names
                .iter()
                .any(|n| n.attributes().contains(&NameAttribute::Archive));
        for n in &names {
            let full = n.name();
            if let Some(d) = n.delimiter() {
                self.delimiters.insert(full.to_owned(), d.to_owned());
            }
            let (parent, leaf) = match n.delimiter() {
                Some(d) if !d.is_empty() => match full.rsplit_once(d) {
                    Some((parent, leaf)) if !parent.is_empty() => {
                        (Some(RemoteMailboxId(parent.to_owned())), leaf)
                    }
                    _ => (None, full),
                },
                _ => (None, full),
            };
            let selectable = !n.attributes().iter().any(|a| match a {
                NameAttribute::NoSelect => true,
                NameAttribute::Extension(e) => e.eq_ignore_ascii_case("\\NonExistent"),
                _ => false,
            });
            if let Some(g) = gmail.as_mut() {
                g.add(full, utf7::decode(full), n.attributes());
            }
            let attribute = match special_use(n.attributes()) {
                None if all_is_archive && n.attributes().contains(&NameAttribute::All) => {
                    Some(MailboxRole::Archive)
                }
                other => other,
            };
            role_inputs.push(RoleInput {
                // RFC 9051 section 5.1: INBOX is case-insensitive.
                inbox: full.eq_ignore_ascii_case("INBOX"),
                attribute,
                guessable_name: (parent.is_none() && selectable).then(|| utf7::decode(leaf)),
            });
            mailboxes.push(RemoteMailbox {
                access: None,
                id: RemoteMailboxId(full.to_owned()),
                name: utf7::decode(leaf),
                parent,
                role: None,
                can_hold_emails: selectable,
                total_emails: None,
                unread_emails: None,
            });
        }
        for (m, role) in mailboxes.iter_mut().zip(assign_roles(&role_inputs)) {
            m.role = role;
        }
        self.gmail = gmail;
        // LIST-STATUS answers arrive as STATUS responses beside the names;
        // the library hands them over as unsolicited ones.
        let mut listed: HashMap<String, Status> = HashMap::new();
        for response in self.drain_unsolicited() {
            if let UnsolicitedResponse::Status {
                mailbox,
                attributes,
            } = response
            {
                listed.insert(mailbox, Status::from_attributes(&attributes));
            }
        }
        for m in mailboxes.iter_mut().filter(|m| m.can_hold_emails) {
            // A mailbox the server or the library left out is asked alone.
            let status = match listed.get(&m.id.0) {
                Some(s) if s.messages.is_some() => Some(*s),
                _ => self.status(&m.id.0).await,
            };
            if let Some(status) = status {
                m.total_emails = status.messages;
                m.unread_emails = Some(status.unseen.unwrap_or(0));
                self.remember_status(&m.id.0, &status);
            }
        }
        Ok(mailboxes)
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        // A summary from Gmail's All Mail needs the folder list for its
        // labels (D81); a `LIST` ends the selection, so it comes first.
        self.gmail_folders().await?;
        let (selected, uid_validity) = self.select(&mailbox.0).await?;
        let query = match page.after.as_ref().map(Cursor::decode).transpose()? {
            Some(cursor) if cursor.uid_validity != uid_validity => {
                return Err(MailError::InvalidReference(
                    "UIDVALIDITY changed; restart the listing".into(),
                ));
            }
            Some(cursor) if cursor.before_uid <= 1 => None,
            Some(cursor) => Some(format!("UID 1:{} UNDELETED", cursor.before_uid - 1)),
            None => Some("UNDELETED".to_owned()),
        };
        let Some(query) = query else {
            return Ok(EmailPage {
                emails: Vec::new(),
                next: None,
                total: Some(selected.exists),
            });
        };
        // The whole UID list is fetched for every page. ESEARCH or sequence
        // ranges would avoid that; see the spike notes.
        let all = self.search(&query).await?;
        let limit = usize::try_from(page.limit).unwrap_or(usize::MAX);
        let start = all.len().saturating_sub(limit);
        let page_uids = &all[start..];
        let emails = self.summaries(&mailbox.0, uid_validity, page_uids).await?;
        let next = match page_uids.first() {
            Some(&lowest) if start > 0 => Some(
                Cursor {
                    uid_validity,
                    before_uid: lowest,
                }
                .encode(),
            ),
            _ => None,
        };
        Ok(EmailPage {
            emails,
            next,
            total: Some(selected.exists),
        })
    }

    async fn quota(&mut self) -> Result<QuotaStatus, MailError> {
        if !self.features.quota {
            return Ok(QuotaStatus::Unsupported);
        }
        match self.session.get_quota_root("INBOX").await {
            // No root, no `STORAGE` resource or a limit of zero: the server
            // offers quota but this mailbox has none (card p5-11, D77).
            Ok((_, quotas)) => {
                Ok(storage_quota(&quotas).map_or(QuotaStatus::Unlimited, QuotaStatus::Limited))
            }
            // A refusal (no permission, or no quota for this mailbox) is
            // "no limit", not a fault of the connection.
            Err(async_imap::error::Error::No(_)) => Ok(QuotaStatus::Unlimited),
            Err(e) => Err(imap_error(e)),
        }
    }

    async fn fingerprint(&mut self) -> Result<Option<String>, MailError> {
        // Every stored id carries its folder's UIDVALIDITY; the Inbox's
        // stands for the mailbox (card ux-41, D51).
        let (uid_validity, _) = self.ensure_selected("INBOX").await?;
        Ok(Some(format!("imap1:{uid_validity}")))
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        // As in `list_emails`: Gmail's labels need the folder list.
        self.gmail_folders().await?;
        let mut by_mailbox: BTreeMap<(String, u32), Vec<u32>> = BTreeMap::new();
        for id in ids {
            let r = EmailRef::decode(id)?;
            by_mailbox
                .entry((r.mailbox, r.uid_validity))
                .or_default()
                .push(r.uid);
        }
        let mut out = Vec::new();
        for ((mailbox, wanted_validity), mut uids) in by_mailbox {
            let (uid_validity, _) = match self.ensure_selected(&mailbox).await {
                Err(MailError::NotFound) => continue,
                other => other?,
            };
            if uid_validity != wanted_validity {
                continue;
            }
            uids.sort_unstable();
            uids.dedup();
            out.extend(self.summaries(&mailbox, uid_validity, &uids).await?);
        }
        Ok(out)
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        let r = EmailRef::decode(id)?;
        loop {
            let (uid_validity, selected_now) = self.ensure_selected(&r.mailbox).await?;
            if uid_validity != r.uid_validity {
                return Err(MailError::NotFound);
            }
            // BODY.PEEK leaves \Seen unchanged.
            let fetched = self.fetch(&[r.uid], "(UID BODY.PEEK[])").await?;
            // Not the first answer for the UID: an unsolicited FETCH of its
            // flags may come before the body.
            let body = fetched
                .iter()
                .filter(|f| f.uid == Some(r.uid))
                .find_map(Fetch::body)
                .map(<[u8]>::to_vec);
            match body {
                Some(body) => return Ok(body),
                // A server may announce a new message only on SELECT.
                None if !selected_now => self.forget_selection(),
                None => return Err(MailError::NotFound),
            }
        }
    }

    /// One `UID FETCH` per group, one group at a time (card perf-07, D109).
    fn raw_fetch(&self) -> nomailer_core::backend::mail::RawFetch {
        nomailer_core::backend::mail::RawFetch {
            batched: true,
            max_parallel: 1,
            // No IMAP server was measured at the speeds of D109.
            budget: nomailer_core::backend::mail::ServerBudget::Unmeasured,
        }
    }

    /// One `UID FETCH … BODY.PEEK[]` per mailbox of the batch (card ux-35);
    /// the caller keeps a batch within its byte limit by the sizes the
    /// server reported, so the limit is not checked again here.
    async fn fetch_raws(
        &mut self,
        ids: &[RemoteEmailId],
        _max_bytes: u64,
    ) -> Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError> {
        // By mailbox, in the order each mailbox first appears.
        type Group = (String, u32, Vec<(u32, RemoteEmailId)>);
        let mut groups: Vec<Group> = Vec::new();
        for id in ids {
            let r = EmailRef::decode(id)?;
            match groups
                .iter_mut()
                .find(|(m, v, _)| *m == r.mailbox && *v == r.uid_validity)
            {
                Some((_, _, uids)) => uids.push((r.uid, id.clone())),
                None => groups.push((r.mailbox, r.uid_validity, vec![(r.uid, id.clone())])),
            }
        }
        let mut out = Vec::with_capacity(ids.len());
        for (mailbox, wanted_validity, mut wanted) in groups {
            loop {
                let (uid_validity, selected_now) = self.ensure_selected(&mailbox).await?;
                if uid_validity != wanted_validity {
                    break;
                }
                let mut uids: Vec<u32> = wanted.iter().map(|(uid, _)| *uid).collect();
                uids.sort_unstable();
                uids.dedup();
                // BODY.PEEK leaves \Seen unchanged.
                let fetched = self.fetch(&uids, "(UID BODY.PEEK[])").await?;
                wanted.retain(|(uid, id)| {
                    match fetched
                        .iter()
                        .filter(|f| f.uid == Some(*uid))
                        .find_map(Fetch::body)
                    {
                        Some(body) => {
                            out.push((id.clone(), body.to_vec()));
                            false
                        }
                        None => true,
                    }
                });
                // A server may announce a new message only on SELECT, as in
                // `fetch_raw`; what is still missing after it is gone.
                if wanted.is_empty() || selected_now {
                    break;
                }
                self.forget_selection();
            }
        }
        Ok(out)
    }

    async fn current_state(&mut self, scope: &SyncScope) -> Result<SyncToken, MailError> {
        let SyncScope::Mailbox(mailbox) = scope else {
            return Err(MailError::Unsupported("account-wide sync state"));
        };
        let (selected, uid_validity) = self.select(&mailbox.0).await?;
        Ok(Self::state_of(&selected, uid_validity).encode())
    }

    async fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        let SyncScope::Mailbox(mailbox) = scope else {
            return Err(MailError::Unsupported("account-wide sync state"));
        };
        let old = MailboxState::decode(since)?;
        // A mailbox whose state from this sync's LIST shows no change since
        // the token is not selected: with QRESYNC every change raises
        // HIGHESTMODSEQ; with CONDSTORE alone the message count must match
        // too (card p2-35). The status is used once. The token it gives
        // carries the count, as one from `SELECT` would.
        if let Some(status) = self.statuses.remove(&mailbox.0)
            && (self.features.condstore || self.features.qresync)
            && status.unchanged_since(&old, self.features.qresync)
            && self
                .selected
                .as_ref()
                .is_none_or(|(name, _)| name != &mailbox.0)
        {
            return Ok(ChangesOutcome::Changes(Changes {
                created: Vec::new(),
                updated: Vec::new(),
                removed: Removed::Listed(Vec::new()),
                new_state: status.encode(),
            }));
        }
        let (selected, uid_validity) = self.select(&mailbox.0).await?;
        let mut new = Self::state_of(&selected, uid_validity);
        if uid_validity != old.uid_validity {
            return Ok(ChangesOutcome::Reset {
                new_state: new.encode(),
            });
        }
        let to_id = |uid: u32| {
            EmailRef {
                mailbox: mailbox.0.clone(),
                uid_validity,
                uid,
            }
            .encode()
        };

        // `n:*` matches the highest UID even when it is below n (RFC 9051
        // section 6.4.9), so the result is filtered.
        let created: Vec<u32> = self
            .search(&format!("UID {}:*", old.uid_next.max(1)))
            .await?
            .into_iter()
            .filter(|&uid| uid >= old.uid_next)
            .collect();
        if let Some(&highest) = created.last() {
            new.uid_next = new.uid_next.max(highest.saturating_add(1));
        }

        // Messages that existed at the previous state.
        let old_range = (old.uid_next > 1).then(|| format!("1:{}", old.uid_next - 1));
        let (updated, removed) = match old_range {
            None => (Vec::new(), Removed::Listed(Vec::new())),
            // A mailbox with NOMODSEQ has no mod-sequences, so it falls back
            // to a scan even on a CONDSTORE server.
            Some(range) if self.features.condstore && old.highest_modseq > 0 => {
                let modifier = if self.features.qresync {
                    format!("(CHANGEDSINCE {} VANISHED)", old.highest_modseq)
                } else {
                    format!("(CHANGEDSINCE {})", old.highest_modseq)
                };
                self.drain_unsolicited();
                let fetched: Vec<Fetch> = self
                    .session
                    .uid_fetch(&range, format!("(UID FLAGS) {modifier}"))
                    .await
                    .map_err(imap_error)?
                    .try_collect()
                    .await
                    .map_err(imap_error)?;
                // A message that gained \Deleted is gone for the core
                // (RFC 8621 section 4.1.1), not updated.
                let mut updated: Vec<u32> = Vec::new();
                let mut deleted: Vec<u32> = Vec::new();
                for f in &fetched {
                    if let Some(uid) = f.uid {
                        if map_flags(f.flags()).deleted {
                            deleted.push(uid);
                        } else {
                            updated.push(uid);
                        }
                    }
                }
                updated.sort_unstable();
                let removed = if self.features.qresync {
                    let unsolicited = self.drain_unsolicited();
                    let mut gone = vanished(&unsolicited, old.uid_next);
                    gone.extend(deleted);
                    gone.sort_unstable();
                    gone.dedup();
                    Removed::Listed(gone.into_iter().map(to_id).collect())
                } else {
                    let present = self.search(&format!("UID {range} UNDELETED")).await?;
                    Removed::AllExcept(present.into_iter().map(to_id).collect())
                };
                (updated, removed)
            }
            Some(range) => {
                let present = self.search(&format!("UID {range} UNDELETED")).await?;
                let ids: Vec<RemoteEmailId> = present.iter().copied().map(to_id).collect();
                // Flags are read again for the newest messages only: with
                // every folder stored in full (D49), all of them would mean
                // every summary of the folder on every sync.
                let newest = present[present.len().saturating_sub(SCAN_REFRESH)..].to_vec();
                (newest, Removed::AllExcept(ids))
            }
        };

        Ok(ChangesOutcome::Changes(Changes {
            created: created.into_iter().map(to_id).collect(),
            updated: updated.into_iter().map(to_id).collect(),
            removed,
            new_state: new.encode(),
        }))
    }

    async fn list_ids(
        &mut self,
        mailbox: &RemoteMailboxId,
        cursor: Option<&PageCursor>,
        limit: u32,
    ) -> Result<IdPage, MailError> {
        let cursor = cursor.map(Cursor::decode).transpose()?;
        // The first page selects again, so it sees mail that arrived on a
        // selection kept from an earlier command; later pages only list
        // below the first one.
        let uid_validity = match cursor {
            None => self.select(&mailbox.0).await?.1,
            Some(_) => self.ensure_selected(&mailbox.0).await?.0,
        };
        if let Some(c) = cursor
            && c.uid_validity != uid_validity
        {
            self.listing = None;
            return Err(MailError::InvalidReference(
                "UIDVALIDITY changed; restart the listing".into(),
            ));
        }
        let cached = cursor.is_some()
            && self
                .listing
                .as_ref()
                .is_some_and(|(name, validity, _)| name == &mailbox.0 && *validity == uid_validity);
        if !cached {
            // Without ESEARCH ranges: the IMAP library does not parse
            // ESEARCH answers, so the plain set is read (D49).
            let all = self.search("UNDELETED").await?;
            self.listing = Some((mailbox.0.clone(), uid_validity, all));
        }
        let all = self
            .listing
            .as_ref()
            .map_or(&[][..], |(_, _, uids)| uids.as_slice());
        let below = cursor.map_or(u32::MAX, |c| c.before_uid);
        let end = all.partition_point(|&uid| uid < below);
        let limit = usize::try_from(limit.clamp(1, ID_BATCH)).unwrap_or(1);
        let start = end.saturating_sub(limit);
        let page = &all[start..end];
        let ids = page
            .iter()
            .rev()
            .map(|&uid| {
                EmailRef {
                    mailbox: mailbox.0.clone(),
                    uid_validity,
                    uid,
                }
                .encode()
            })
            .collect();
        let next = match page.first() {
            Some(&lowest) if start > 0 => Some(
                Cursor {
                    uid_validity,
                    before_uid: lowest,
                }
                .encode(),
            ),
            _ => None,
        };
        Ok(IdPage {
            ids,
            next,
            total: u32::try_from(end).ok(),
        })
    }

    async fn views(&mut self) -> Result<Vec<RemoteMailboxId>, MailError> {
        Ok(self
            .gmail_folders()
            .await?
            .map(crate::gmail::GmailFolders::views)
            .unwrap_or_default())
    }

    async fn count_ids(&mut self, mailbox: &RemoteMailboxId) -> Result<IdCount, MailError> {
        let (selected, uid_validity) = self.select(&mailbox.0).await?;
        let state = Self::state_of(&selected, uid_validity).encode();
        let count = self.search("UNDELETED").await?.len();
        Ok(IdCount {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            state: Some(state),
        })
    }
}

/// Messages whose flags a sync without `CONDSTORE` reads again: the
/// newest by UID. Flag changes another client makes to older messages are
/// not seen on such servers (D49).
const SCAN_REFRESH: usize = 500;

/// Most ids in one `list_ids` page, so that the summaries the engine then
/// asks for go in one `UID FETCH` of at most this many messages (D49).
const ID_BATCH: u32 = 250;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockStream;
    use nomailer_core::backend::mail::{Keyword, PageCursor};

    const USER: &str = "user@example.org";
    const PASSWORD: &str = "test-password";

    #[test]
    fn the_snoozed_attribute_gives_the_role() {
        // RFC 9979 section 8.1; the parser keeps it as an extension.
        let attrs = [
            NameAttribute::Extension("\\HasNoChildren".into()),
            NameAttribute::Extension("\\Snoozed".into()),
        ];
        assert_eq!(special_use(&attrs), Some(MailboxRole::Snoozed));
        assert_eq!(
            special_use(&[NameAttribute::Extension("\\Scheduled".into())]),
            None
        );
    }

    async fn open(transcript: &str) -> (ImapMailBackend<MockStream>, MockStream) {
        let stream = MockStream::from_transcript(transcript);
        let backend = ImapMailBackend::login(
            stream.clone(),
            USER,
            &crate::Credential::Password(PASSWORD.into()),
        )
        .await
        .unwrap();
        (backend, stream)
    }

    fn inbox() -> RemoteMailboxId {
        RemoteMailboxId("INBOX".into())
    }

    fn id(uid_validity: u32, uid: u32, mailbox: &str) -> RemoteEmailId {
        RemoteEmailId(format!("{uid_validity}.{uid}.{mailbox}"))
    }

    fn token(uid_validity: u32, uid_next: u32, modseq: u64) -> SyncToken {
        SyncToken(format!("imap1:{uid_validity}:{uid_next}:{modseq}"))
    }

    /// A token with the message count (card p2-35).
    fn counted(uid_validity: u32, uid_next: u32, modseq: u64, messages: u32) -> SyncToken {
        SyncToken(format!(
            "imap2:{uid_validity}:{uid_next}:{modseq}:{messages}"
        ))
    }

    #[tokio::test]
    async fn login_declares_capabilities_from_server_extensions() {
        let (b, _) = open(include_str!("../fixtures/login-plain.imap")).await;
        assert_eq!(b.capabilities().change_tracking, ChangeTracking::Scan);
        assert_eq!(b.capabilities().sync_scope, SyncScopeKind::PerMailbox);
        assert!(!b.capabilities().email_in_several_mailboxes);

        let (b, _) = open(include_str!("../fixtures/login-condstore.imap")).await;
        assert_eq!(
            b.capabilities().change_tracking,
            ChangeTracking::ExactExceptRemovals
        );
    }

    #[tokio::test]
    async fn the_server_report_names_capabilities_and_paths() {
        let path = |b: &ImapMailBackend<MockStream>, area: &str| {
            b.server_report()
                .paths
                .into_iter()
                .find(|(a, _)| *a == area)
                .unwrap()
                .1
        };
        let (plain, _) = open(include_str!("../fixtures/login-plain.imap")).await;
        let report = plain.server_report();
        assert!(report.capabilities.contains(&"IMAP4rev1".to_owned()));
        assert!(!report.capabilities.contains(&"QRESYNC".to_owned()));
        assert!(report.capabilities.windows(2).all(|w| w[0] <= w[1]));
        assert!(path(&plain, "change tracking").starts_with("scan"));
        assert_eq!(path(&plain, "folder roles"), "guessed from folder names");
        assert_eq!(path(&plain, "move"), "UID COPY, then removal");
        assert_eq!(path(&plain, "new mail"), "polling");

        let (qresync, _) = open(include_str!("../fixtures/login-qresync.imap")).await;
        assert!(path(&qresync, "change tracking").starts_with("QRESYNC"));
        assert!(
            qresync
                .server_report()
                .capabilities
                .contains(&"QRESYNC".to_owned())
        );
    }

    #[tokio::test]
    async fn without_special_use_or_list_status_roles_come_from_names() {
        let (mut b, stream) = open(include_str!("../fixtures/list-by-name.imap")).await;
        let boxes = b.list_mailboxes().await.unwrap();
        assert!(stream.remaining().is_empty());
        let role = |name: &str| boxes.iter().find(|m| m.id.0 == name).unwrap().role;
        assert_eq!(role("INBOX"), Some(MailboxRole::Inbox));
        assert_eq!(role("Sent Messages"), Some(MailboxRole::Sent));
        assert_eq!(role("Drafts"), Some(MailboxRole::Drafts));
        assert_eq!(role("Deleted Messages"), Some(MailboxRole::Trash));
        assert_eq!(role("Junk E-mail"), Some(MailboxRole::Junk));
        assert_eq!(role("Archive"), Some(MailboxRole::Archive));
        assert_eq!(role("Receipts"), None);
        let receipts = boxes.iter().find(|m| m.id.0 == "Receipts").unwrap();
        assert_eq!(
            (receipts.total_emails, receipts.unread_emails),
            (Some(3), Some(3))
        );
    }

    #[tokio::test]
    async fn roles_no_attribute_claims_fall_back_to_names() {
        let (mut b, stream) = open(include_str!("../fixtures/list-partial-special-use.imap")).await;
        let boxes = b.list_mailboxes().await.unwrap();
        assert!(stream.remaining().is_empty());
        let role = |name: &str| boxes.iter().find(|m| m.id.0 == name).unwrap().role;
        assert_eq!(role("INBOX"), Some(MailboxRole::Inbox));
        // Attributes win, and a name never takes a role one already gave.
        assert_eq!(role("Sent Messages"), Some(MailboxRole::Sent));
        assert_eq!(role("Sent"), None);
        assert_eq!(role("Deleted Messages"), Some(MailboxRole::Trash));
        // Roles no attribute claims come from top-level names.
        assert_eq!(role("Drafts"), Some(MailboxRole::Drafts));
        assert_eq!(role("Junk"), Some(MailboxRole::Junk));
        assert_eq!(role("Spam"), None);
        assert_eq!(role("Archive"), Some(MailboxRole::Archive));
        assert_eq!(role("Clients/Archive"), None);
        assert_eq!(role("Clients"), None);
    }

    #[test]
    fn name_fallback_does_not_depend_on_the_listing_order() {
        let pick = |names: &[&'static str]| {
            let folders: Vec<RoleInput> = names
                .iter()
                .map(|n| RoleInput {
                    inbox: false,
                    attribute: None,
                    guessable_name: Some((*n).to_owned()),
                })
                .collect();
            let roles = assign_roles(&folders);
            names
                .iter()
                .zip(roles)
                .filter_map(|(n, r)| r.map(|_| *n))
                .collect::<Vec<_>>()
        };
        assert_eq!(pick(&["Spam", "Junk"]), ["Junk"]);
        assert_eq!(pick(&["Junk", "Spam"]), ["Junk"]);
        assert_eq!(pick(&["Sent Mail", "Sent Items"]), ["Sent Items"]);
        assert_eq!(pick(&["Sent Items", "Sent Mail"]), ["Sent Items"]);
        // Two attributes for one role: the first listed keeps it, and the
        // second gets no name guess either.
        let folders = [
            RoleInput {
                inbox: false,
                attribute: Some(MailboxRole::Sent),
                guessable_name: Some("Outbox copies".into()),
            },
            RoleInput {
                inbox: false,
                attribute: Some(MailboxRole::Sent),
                guessable_name: Some("Drafts".into()),
            },
        ];
        assert_eq!(assign_roles(&folders), [Some(MailboxRole::Sent), None]);
    }

    #[tokio::test]
    async fn refused_login_is_an_authentication_error() {
        let stream = MockStream::from_transcript(include_str!("../fixtures/login-refused.imap"));
        let err = ImapMailBackend::login(
            stream,
            USER,
            &crate::Credential::Password("wrong-password".into()),
        )
        .await
        .unwrap_err();
        assert_eq!(err, MailError::Authentication);
    }

    #[tokio::test]
    async fn mailboxes_get_roles_parents_and_selectability() {
        let (mut b, stream) = open(include_str!("../fixtures/login-qresync.imap")).await;
        assert_eq!(b.capabilities().change_tracking, ChangeTracking::Exact);
        let boxes = b.list_mailboxes().await.unwrap();
        assert!(stream.remaining().is_empty());

        let find = |name: &str| boxes.iter().find(|m| m.id.0 == name).unwrap();
        assert_eq!(find("INBOX").role, Some(MailboxRole::Inbox));
        assert_eq!(find("Sent Items").role, Some(MailboxRole::Sent));
        assert_eq!(find("Deleted Items").role, Some(MailboxRole::Trash));
        assert_eq!(find("Junk").role, Some(MailboxRole::Junk));
        assert!(!find("Projects").can_hold_emails);
        let alpha = find("Projects/Alpha");
        assert_eq!(alpha.name, "Alpha");
        assert_eq!(alpha.parent, Some(RemoteMailboxId("Projects".into())));
        assert_eq!(alpha.role, None);
        assert_eq!(
            (find("INBOX").total_emails, find("INBOX").unread_emails),
            (Some(12), Some(3))
        );
        // A refused STATUS leaves the counts unknown; NoSelect gets none.
        assert_eq!(find("Junk").unread_emails, None);
        assert_eq!(find("Projects").total_emails, None);
    }

    #[tokio::test]
    async fn listing_pages_newest_first_and_fetches_raw() {
        let (mut b, stream) = open(include_str!("../fixtures/list-pages.imap")).await;
        let first = b
            .list_emails(
                &inbox(),
                &PageRequest {
                    limit: 2,
                    after: None,
                },
            )
            .await
            .unwrap();
        assert_eq!(first.total, Some(4));
        let ids: Vec<_> = first.emails.iter().map(|e| e.id.clone()).collect();
        assert_eq!(
            ids,
            [id(1_700_000_001, 5, "INBOX"), id(1_700_000_001, 3, "INBOX")]
        );
        assert_eq!(first.next, Some(PageCursor("1700000001:3".into())));

        let report = &first.emails[1];
        assert_eq!(report.mailboxes, [inbox()]);
        assert_eq!(report.subject.as_deref(), Some("Quarterly report"));
        assert_eq!(report.message_id.as_deref(), Some("report-1@example.org"));
        assert_eq!(report.from[0].email, "alice@example.org");
        assert_eq!(report.from[0].name.as_deref(), Some("Alice Example"));
        assert_eq!(report.size, 2048);
        // 2026-11-17T09:00:05Z
        assert_eq!(report.received_at, Some(1_794_906_005));
        let keywords: Vec<_> = report.keywords.iter().map(Keyword::as_str).collect();
        assert_eq!(keywords, ["$forwarded", "$seen"]);
        // A PDF attached; a picture in the body (`Content-ID`) is not a file.
        assert!(report.has_attachment);
        assert!(!first.emails[0].has_attachment);
        // Encoded words are decoded.
        assert_eq!(first.emails[0].subject.as_deref(), Some("Café"));
        assert_eq!(first.emails[0].message_id, None);

        let second = b
            .list_emails(
                &inbox(),
                &PageRequest {
                    limit: 2,
                    after: first.next.clone(),
                },
            )
            .await
            .unwrap();
        // UID 2 gained \Deleted between SEARCH and FETCH and is hidden.
        let ids: Vec<_> = second.emails.iter().map(|e| e.id.clone()).collect();
        assert_eq!(ids, [id(1_700_000_001, 1, "INBOX")]);
        assert!(!second.emails[0].has_attachment);
        assert_eq!(second.next, None);

        let raw = b.fetch_raw(&id(1_700_000_001, 5, "INBOX")).await.unwrap();
        let raw = String::from_utf8(raw).unwrap();
        assert!(raw.starts_with("From: bob@example.com\r\n"));
        assert!(raw.ends_with("Coffee at ten?\r\n"));
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn qresync_lists_created_updated_and_vanished() {
        let (mut b, stream) = open(include_str!("../fixtures/changes-qresync.imap")).await;
        let outcome = b
            .changes(&SyncScope::Mailbox(inbox()), &token(1_700_000_001, 8, 100))
            .await
            .unwrap();
        let ChangesOutcome::Changes(c) = outcome else {
            panic!("expected changes, got {outcome:?}");
        };
        let v = 1_700_000_001;
        assert_eq!(c.created, [id(v, 8, "INBOX"), id(v, 9, "INBOX")]);
        assert_eq!(c.updated, [id(v, 6, "INBOX")]);
        assert_eq!(
            c.removed,
            Removed::Listed(vec![
                id(v, 2, "INBOX"),
                id(v, 3, "INBOX"),
                id(v, 5, "INBOX")
            ])
        );
        assert_eq!(c.new_state, counted(v, 10, 130, 6));
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn vanished_ranges_are_clamped_to_the_previous_state() {
        let (mut b, stream) = open(include_str!("../fixtures/changes-vanished-wide.imap")).await;
        let ChangesOutcome::Changes(c) = b
            .changes(&SyncScope::Mailbox(inbox()), &token(1_700_000_001, 8, 100))
            .await
            .unwrap()
        else {
            panic!("expected changes");
        };
        let v = 1_700_000_001;
        assert_eq!(
            c.removed,
            Removed::Listed(vec![
                id(v, 2, "INBOX"),
                id(v, 6, "INBOX"),
                id(v, 7, "INBOX")
            ])
        );
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn condstore_reports_removals_as_present_set() {
        let (mut b, stream) = open(include_str!("../fixtures/changes-condstore.imap")).await;
        let outcome = b
            .changes(&SyncScope::Mailbox(inbox()), &token(1_700_000_001, 8, 100))
            .await
            .unwrap();
        let ChangesOutcome::Changes(c) = outcome else {
            panic!("expected changes, got {outcome:?}");
        };
        let v = 1_700_000_001;
        assert!(c.created.is_empty(), "UID 7 from `8:*` is not new");
        assert_eq!(c.updated, [id(v, 4, "INBOX")]);
        assert_eq!(
            c.removed,
            Removed::AllExcept(vec![
                id(v, 1, "INBOX"),
                id(v, 4, "INBOX"),
                id(v, 7, "INBOX")
            ])
        );
        assert_eq!(c.new_state, counted(v, 8, 120, 3));
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn scan_reports_every_present_email_as_updated() {
        let (mut b, stream) = open(include_str!("../fixtures/changes-scan.imap")).await;
        let outcome = b
            .changes(&SyncScope::Mailbox(inbox()), &token(1_700_000_001, 4, 0))
            .await
            .unwrap();
        let ChangesOutcome::Changes(c) = outcome else {
            panic!("expected changes, got {outcome:?}");
        };
        let v = 1_700_000_001;
        assert_eq!(c.created, [id(v, 4, "INBOX")]);
        assert_eq!(c.updated, [id(v, 1, "INBOX"), id(v, 3, "INBOX")]);
        assert_eq!(
            c.removed,
            Removed::AllExcept(vec![id(v, 1, "INBOX"), id(v, 3, "INBOX")])
        );
        assert_eq!(c.new_state, counted(v, 5, 0, 3));
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn uidvalidity_change_resets_the_scope() {
        let (mut b, stream) = open(include_str!("../fixtures/changes-uidvalidity.imap")).await;
        let scope = SyncScope::Mailbox(inbox());
        let outcome = b
            .changes(&scope, &token(1_700_000_001, 8, 0))
            .await
            .unwrap();
        let fresh = b.current_state(&scope).await.unwrap();
        assert_eq!(fresh, counted(1_800_000_000, 2, 0, 1));
        // Nothing but the new state: no created, updated or removed ids.
        assert_eq!(outcome, ChangesOutcome::Reset { new_state: fresh });
        assert!(stream.remaining().is_empty());
    }

    /// A login transcript with the given capabilities, then `GETQUOTAROOT
    /// INBOX` answered with `answer` (server lines, tag placeholders as in
    /// the fixtures).
    fn quota_transcript(capabilities: &str, answer: &str) -> String {
        let mut t = format!(
            "S: * OK Test server ready\nC: LOGIN \"{USER}\" \"{PASSWORD}\"\n\
             S: {{tag}} OK Logged in\nC: CAPABILITY\nS: * CAPABILITY {capabilities}\n\
             S: {{tag}} OK CAPABILITY completed\n"
        );
        t.push_str("C: GETQUOTAROOT \"INBOX\"\n");
        t.push_str(answer);
        t
    }

    async fn quota_of(capabilities: &str, answer: &str) -> Result<QuotaStatus, MailError> {
        let (mut b, stream) = open(&quota_transcript(capabilities, answer)).await;
        let q = b.quota().await;
        assert!(stream.remaining().is_empty());
        q
    }

    fn usage(used_kib: u64, limit_kib: u64) -> QuotaStatus {
        QuotaStatus::Limited(QuotaUsage {
            used: used_kib * 1024,
            hard_limit: limit_kib * 1024,
            soft_limit: None,
            warn_limit: None,
        })
    }

    #[tokio::test]
    async fn quota_reads_the_storage_resource_in_kibibytes() {
        // RFC 9208 section 4.1.2: both resources listed, only STORAGE counts.
        let answer = "S: * QUOTAROOT INBOX \"#user/alice\"\n\
                      S: * QUOTA \"#user/alice\" (MESSAGE 42 1000 STORAGE 104 10923847)\n\
                      S: {tag} OK Getquotaroot complete\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA QUOTA=RES-STORAGE", answer)
                .await
                .unwrap(),
            usage(104, 10_923_847)
        );
    }

    #[tokio::test]
    async fn quota_without_the_capability_sends_nothing() {
        let (mut b, stream) = open(&quota_transcript("IMAP4rev1", "")).await;
        // The transcript expects GETQUOTAROOT; it must stay unsent.
        assert_eq!(b.quota().await.unwrap(), QuotaStatus::Unsupported);
        assert_eq!(stream.remaining().len(), 1);
    }

    #[tokio::test]
    async fn quota_is_offered_by_the_resource_capability_alone() {
        let answer = "S: * QUOTAROOT INBOX \"\"\nS: * QUOTA \"\" (STORAGE 10 512)\n\
                      S: {tag} OK done\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA=RES-STORAGE", answer)
                .await
                .unwrap(),
            usage(10, 512)
        );
    }

    #[tokio::test]
    async fn quota_with_no_root_or_no_limits_is_unlimited() {
        let no_root = "S: * QUOTAROOT INBOX\nS: {tag} OK done\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA", no_root).await.unwrap(),
            QuotaStatus::Unlimited
        );
        // An empty list means no limit in the root (section 4.2.1).
        let empty = "S: * QUOTAROOT INBOX \"\"\nS: * QUOTA \"\" ()\nS: {tag} OK done\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA", empty).await.unwrap(),
            QuotaStatus::Unlimited
        );
    }

    #[tokio::test]
    async fn quota_with_messages_only_is_unlimited() {
        let answer = "S: * QUOTAROOT INBOX \"\"\nS: * QUOTA \"\" (MESSAGE 42 1000)\n\
                      S: {tag} OK done\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA", answer).await.unwrap(),
            QuotaStatus::Unlimited
        );
    }

    #[tokio::test]
    async fn quota_takes_the_root_with_the_least_space_left() {
        let answer = "S: * QUOTAROOT INBOX \"user\" \"partition\"\n\
                      S: * QUOTA \"user\" (STORAGE 500 10000)\n\
                      S: * QUOTA \"partition\" (STORAGE 9000 9500)\n\
                      S: {tag} OK done\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA", answer).await.unwrap(),
            usage(9000, 9500)
        );
    }

    #[tokio::test]
    async fn quota_reads_quoted_unquoted_and_literal_root_names() {
        let answer = "S: * QUOTAROOT \"INBOX\" Plain \"with space\" {#}\n\
                      L: lit\n\
                      S: \n\
                      S: * QUOTA Plain (storage 1 100)\n\
                      S: * QUOTA \"with space\" (STORAGE 70 100)\n\
                      S: {tag} OK done\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA", answer).await.unwrap(),
            usage(70, 100)
        );
    }

    #[tokio::test]
    async fn quota_ignores_a_zero_limit_and_other_resources() {
        let answer = "S: * QUOTAROOT INBOX \"\"\n\
                      S: * QUOTA \"\" (ANNOTATION-STORAGE 1 2 STORAGE 5 0)\nS: {tag} OK done\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA", answer).await.unwrap(),
            QuotaStatus::Unlimited
        );
    }

    #[tokio::test]
    async fn a_refused_quota_command_is_no_limit() {
        let answer = "S: {tag} NO [NOPERM] Permission denied\n";
        assert_eq!(
            quota_of("IMAP4rev1 QUOTA", answer).await.unwrap(),
            QuotaStatus::Unlimited
        );
    }

    #[tokio::test]
    async fn the_fingerprint_is_the_uidvalidity_of_the_inbox() {
        let (mut b, stream) = open(include_str!("../fixtures/fingerprint.imap")).await;
        assert_eq!(
            b.fingerprint().await.unwrap().as_deref(),
            Some("imap1:1700000001")
        );
        assert_eq!(
            b.fingerprint().await.unwrap().as_deref(),
            Some("imap1:1700000001")
        );
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn copies_are_separate_emails_and_stale_ids_are_left_out() {
        let (mut b, stream) = open(include_str!("../fixtures/get-emails.imap")).await;
        let got = b
            .get_emails(&[
                id(1_700_000_001, 1, "INBOX"),
                id(1_700_000_002, 7, "Projects/Alpha"),
                id(1_700_000_000, 1, "Archive"),
            ])
            .await
            .unwrap();
        assert_eq!(got.len(), 2);
        assert_ne!(got[0].id, got[1].id);
        // Same Message-ID, different server objects with their own keywords.
        assert_eq!(got[0].message_id, got[1].message_id);
        assert_ne!(got[0].keywords, got[1].keywords);
        assert!(got.iter().all(|e| e.mailboxes.len() == 1));
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn importance_is_read_from_the_header_fields_fetched_with_the_summary() {
        use nomailer_core::importance::Importance;
        let (mut b, stream) = open(include_str!("../fixtures/get-emails-importance.imap")).await;
        let got = b
            .get_emails(&[
                id(1_700_000_001, 1, "INBOX"),
                id(1_700_000_001, 2, "INBOX"),
                id(1_700_000_001, 3, "INBOX"),
            ])
            .await
            .unwrap();
        let level = |subject: &str| {
            got.iter()
                .find(|e| e.subject.as_deref() == Some(subject))
                .map(|e| e.importance)
        };
        // Importance beats X-Priority; X-Priority's text after the digit is
        // ignored; a message with neither is normal.
        assert_eq!(level("Urgent"), Some(Importance::High));
        assert_eq!(level("Later"), Some(Importance::Low));
        assert_eq!(level("Plain"), Some(Importance::Normal));
        let plain = got.iter().find(|e| e.subject.as_deref() == Some("Plain"));
        assert_eq!(plain.unwrap().references, ["one@example.org"]);
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn list_status_skips_unchanged_mailboxes_once() {
        let (mut b, stream) = open(include_str!("../fixtures/list-status-skip.imap")).await;
        let body = b.fetch_raw(&id(1_700_000_001, 5, "INBOX")).await.unwrap();
        assert!(body.ends_with(b"Body.\r\n"));
        let boxes = b.list_mailboxes().await.unwrap();
        let counts: Vec<_> = boxes
            .iter()
            .map(|m| (m.id.0.as_str(), m.total_emails, m.unread_emails))
            .collect();
        assert_eq!(
            counts,
            [
                ("INBOX", Some(6), Some(2)),
                ("Archive", Some(3), Some(0)),
                ("Sent", Some(1), Some(0)),
            ]
        );
        let unchanged = token(1_700_000_001, 10, 130);
        let ChangesOutcome::Changes(c) = b
            .changes(&SyncScope::Mailbox(inbox()), &unchanged)
            .await
            .unwrap()
        else {
            panic!("expected changes");
        };
        assert!(c.created.is_empty() && c.updated.is_empty());
        assert_eq!(c.removed, Removed::Listed(Vec::new()));
        // The token from before the count was kept gains it.
        assert_eq!(c.new_state, counted(1_700_000_001, 10, 130, 6));
        let archive = RemoteMailboxId("Archive".into());
        let ChangesOutcome::Changes(c) = b
            .changes(&SyncScope::Mailbox(archive), &token(1_700_000_009, 39, 70))
            .await
            .unwrap()
        else {
            panic!("expected changes");
        };
        assert_eq!(c.created, [id(1_700_000_009, 39, "Archive")]);
        // The status is not used a second time: the server is asked.
        assert_eq!(stream.remaining().len(), 3);
        b.changes(&SyncScope::Mailbox(inbox()), &unchanged)
            .await
            .unwrap();
        assert!(stream.remaining().is_empty());
    }

    /// The poll of folders IDLE does not watch (card p2-35): on a server
    /// with CONDSTORE but not QRESYNC, only folders whose status changed
    /// are selected, and an expunge that leaves HIGHESTMODSEQ alone is
    /// seen by the message count.
    #[tokio::test]
    async fn condstore_poll_selects_only_changed_folders() {
        let stream = MockStream::from_transcript(include_str!("../fixtures/poll-condstore.imap"));
        let mut b = ImapMailBackend::login(
            stream.clone(),
            "user@example.test",
            &crate::Credential::Password(PASSWORD.into()),
        )
        .await
        .unwrap();
        b.list_mailboxes().await.unwrap();
        let changes = |name: &str| SyncScope::Mailbox(RemoteMailboxId(name.into()));
        let get = |outcome: ChangesOutcome| match outcome {
            ChangesOutcome::Changes(c) => c,
            ChangesOutcome::Reset { .. } => panic!("expected changes"),
        };
        // Unchanged: answered from the status, nothing sent.
        let left = stream.remaining().len();
        let inbox = get(b
            .changes(&changes("INBOX"), &counted(1_700_000_001, 10, 130, 6))
            .await
            .unwrap());
        assert!(inbox.created.is_empty() && inbox.updated.is_empty());
        assert_eq!(inbox.removed, Removed::Listed(Vec::new()));
        assert_eq!(inbox.new_state, counted(1_700_000_001, 10, 130, 6));
        assert_eq!(stream.remaining().len(), left);
        // UIDNEXT moved: the new message.
        let archive = get(b
            .changes(&changes("Archive"), &counted(1_700_000_009, 39, 77, 2))
            .await
            .unwrap());
        assert_eq!(archive.created, [id(1_700_000_009, 39, "Archive")]);
        // HIGHESTMODSEQ moved: the flagged message.
        let projects = get(b
            .changes(&changes("Projects"), &counted(1_700_000_011, 5, 50, 4))
            .await
            .unwrap());
        assert_eq!(projects.updated, [id(1_700_000_011, 2, "Projects")]);
        // Only MESSAGES moved: the expunged message is gone.
        let sent = get(b
            .changes(&changes("Sent"), &counted(1_700_000_010, 3, 5, 2))
            .await
            .unwrap());
        assert_eq!(
            sent.removed,
            Removed::AllExcept(vec![id(1_700_000_010, 2, "Sent")])
        );
        assert_eq!(sent.new_state, counted(1_700_000_010, 3, 5, 1));
        assert!(stream.remaining().is_empty());
    }

    /// A message read elsewhere and later marked unread there (card ux-76):
    /// only HIGHESTMODSEQ and UNSEEN move, so the folder's unread count comes
    /// from each poll's STATUS and the folder is selected for the changed
    /// flags, although UIDNEXT and the message count are unchanged.
    #[tokio::test]
    async fn a_read_state_changed_elsewhere_is_polled() {
        let stream =
            MockStream::from_transcript(include_str!("../fixtures/poll-seen-elsewhere.imap"));
        let mut b = ImapMailBackend::login(
            stream.clone(),
            "user@example.test",
            &crate::Credential::Password(PASSWORD.into()),
        )
        .await
        .unwrap();
        let unread = |boxes: Vec<RemoteMailbox>| boxes[0].unread_emails;
        let poll = |outcome: ChangesOutcome| match outcome {
            ChangesOutcome::Changes(c) => c,
            ChangesOutcome::Reset { .. } => panic!("expected changes"),
        };
        assert_eq!(unread(b.list_mailboxes().await.unwrap()), Some(2));
        let unchanged = counted(1_700_000_001, 10, 130, 6);
        let first = poll(
            b.changes(&SyncScope::Mailbox(inbox()), &unchanged)
                .await
                .unwrap(),
        );
        assert!(first.updated.is_empty());
        assert_eq!(first.new_state, unchanged);

        // Read elsewhere.
        assert_eq!(unread(b.list_mailboxes().await.unwrap()), Some(1));
        let read = poll(
            b.changes(&SyncScope::Mailbox(inbox()), &unchanged)
                .await
                .unwrap(),
        );
        assert_eq!(read.updated, [id(1_700_000_001, 7, "INBOX")]);
        assert!(read.created.is_empty());
        assert_eq!(read.new_state, counted(1_700_000_001, 10, 131, 6));

        // Marked unread elsewhere.
        assert_eq!(unread(b.list_mailboxes().await.unwrap()), Some(2));
        let unread_again = poll(
            b.changes(&SyncScope::Mailbox(inbox()), &read.new_state)
                .await
                .unwrap(),
        );
        assert_eq!(unread_again.updated, [id(1_700_000_001, 7, "INBOX")]);
        assert_eq!(unread_again.new_state, counted(1_700_000_001, 10, 132, 6));
        assert!(stream.remaining().is_empty());
    }

    /// A token from before the count was kept is not trusted without
    /// QRESYNC: the folder is selected once and gets a token with it.
    #[tokio::test]
    async fn an_old_token_is_not_trusted_without_qresync() {
        let stream = MockStream::from_transcript(include_str!("../fixtures/poll-condstore.imap"));
        let mut b = ImapMailBackend::login(
            stream.clone(),
            "user@example.test",
            &crate::Credential::Password(PASSWORD.into()),
        )
        .await
        .unwrap();
        b.list_mailboxes().await.unwrap();
        // Archive's status matches this token in all but the count, which
        // the token lacks; the transcript's Archive steps follow.
        let outcome = b
            .changes(
                &SyncScope::Mailbox(RemoteMailboxId("Archive".into())),
                &token(1_700_000_009, 39, 77),
            )
            .await
            .unwrap();
        let ChangesOutcome::Changes(c) = outcome else {
            panic!("expected changes");
        };
        assert_eq!(c.new_state, counted(1_700_000_009, 40, 78, 3));
    }

    /// Without CONDSTORE a flag change does not show in STATUS, so every
    /// folder is selected, also one whose counts are unchanged.
    #[tokio::test]
    async fn without_condstore_every_folder_is_selected() {
        let stream = MockStream::from_transcript(include_str!("../fixtures/poll-nocondstore.imap"));
        let mut b = ImapMailBackend::login(
            stream.clone(),
            "user@example.test",
            &crate::Credential::Password(PASSWORD.into()),
        )
        .await
        .unwrap();
        b.list_mailboxes().await.unwrap();
        let outcome = b
            .changes(
                &SyncScope::Mailbox(inbox()),
                &counted(1_700_000_001, 3, 0, 2),
            )
            .await
            .unwrap();
        let ChangesOutcome::Changes(c) = outcome else {
            panic!("expected changes");
        };
        assert!(c.created.is_empty());
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn a_body_missing_on_the_remembered_selection_is_fetched_after_select() {
        let (mut b, stream) = open(include_str!("../fixtures/fetch-raw-reselect.imap")).await;
        let first = b.fetch_raw(&id(1_700_000_001, 5, "INBOX")).await.unwrap();
        assert!(first.ends_with(b"First.\r\n"));
        let second = b.fetch_raw(&id(1_700_000_001, 6, "INBOX")).await.unwrap();
        assert!(second.ends_with(b"Second.\r\n"));
        assert!(stream.remaining().is_empty());
    }

    /// Bodies for the prefetch (card ux-35): one `UID FETCH` per mailbox; a
    /// message gone from the server and an id of an older `UIDVALIDITY` are
    /// left out without an error.
    #[tokio::test]
    async fn raw_messages_are_fetched_per_mailbox() {
        let (mut b, stream) = open(include_str!("../fixtures/fetch-raws.imap")).await;
        let ids = [
            id(1_700_000_001, 7, "INBOX"),
            id(1_700_000_002, 3, "Archive"),
            id(1_700_000_001, 5, "INBOX"),
            id(1_700_000_001, 9, "INBOX"),
            id(1_600_000_000, 4, "Archive"),
        ];
        let got = b.fetch_raws(&ids, 8 * 1024 * 1024).await.unwrap();
        let found: Vec<&RemoteEmailId> = got.iter().map(|(id, _)| id).collect();
        // In the order asked within each mailbox.
        assert_eq!(found, vec![&ids[0], &ids[2], &ids[1]]);
        assert!(got[0].1.ends_with(b"Seventh.\r\n"));
        assert!(got[2].1.ends_with(b"Archived.\r\n"));
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn account_scope_and_foreign_ids_are_rejected() {
        let (mut b, stream) = open(include_str!("../fixtures/login-plain.imap")).await;
        assert_eq!(
            b.current_state(&SyncScope::Account).await,
            Err(MailError::Unsupported("account-wide sync state"))
        );
        assert!(matches!(
            b.fetch_raw(&RemoteEmailId("Mabc".into())).await,
            Err(MailError::InvalidReference(_))
        ));
        assert!(matches!(
            b.changes(&SyncScope::Mailbox(inbox()), &SyncToken("s1".into()))
                .await,
            Err(MailError::InvalidReference(_))
        ));
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn nomodseq_mailbox_on_a_condstore_server_falls_back_to_a_scan() {
        let (mut b, stream) = open(include_str!("../fixtures/changes-nomodseq.imap")).await;
        assert_eq!(
            b.capabilities().change_tracking,
            ChangeTracking::ExactExceptRemovals
        );
        let scope = SyncScope::Mailbox(inbox());
        let ChangesOutcome::Changes(c) = b
            .changes(&scope, &token(1_700_000_001, 4, 0))
            .await
            .unwrap()
        else {
            panic!("expected changes");
        };
        let v = 1_700_000_001;
        assert_eq!(c.created, [id(v, 4, "INBOX")]);
        assert_eq!(c.updated, [id(v, 1, "INBOX"), id(v, 3, "INBOX")]);
        assert_eq!(
            c.removed,
            Removed::AllExcept(vec![id(v, 1, "INBOX"), id(v, 3, "INBOX")])
        );
        // The mailbox has no HIGHESTMODSEQ, so the new state carries 0.
        assert_eq!(c.new_state, counted(v, 5, 0, 3));
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn listing_edge_cases_cursor_and_limit() {
        let (mut b, stream) = open(include_str!("../fixtures/list-edges.imap")).await;
        let page = |limit, after: Option<&str>| PageRequest {
            limit,
            after: after.map(|c| PageCursor(c.into())),
        };
        // A cursor from another UIDVALIDITY is stale.
        let err = b
            .list_emails(&inbox(), &page(2, Some("1600000000:3")))
            .await
            .unwrap_err();
        assert!(matches!(err, MailError::InvalidReference(_)), "{err:?}");
        // Nothing lies below UID 1: an empty last page, no search.
        let last = b
            .list_emails(&inbox(), &page(2, Some("1700000001:1")))
            .await
            .unwrap();
        assert!(last.emails.is_empty());
        assert_eq!(last.next, None);
        assert_eq!(last.total, Some(4));
        // A page size of 0 returns nothing and fetches nothing.
        let empty = b.list_emails(&inbox(), &page(0, None)).await.unwrap();
        assert!(empty.emails.is_empty());
        assert_eq!(empty.next, None);
        assert!(stream.remaining().is_empty());
    }

    /// The header backfill's listing (D49): ids newest first by UID, one
    /// `UID SEARCH` per listing, later pages from its answer; the count for
    /// the reconciliation at the state of a fresh `SELECT`; a cursor from
    /// another UIDVALIDITY is refused.
    #[tokio::test]
    async fn ids_are_listed_by_uid_with_one_search_per_listing() {
        let (mut b, stream) = open(include_str!("../fixtures/list-ids-qresync.imap")).await;
        assert!(b.capabilities().list_ids && !b.capabilities().list_by_date);
        let v = 1_700_000_001;
        let first = b.list_ids(&inbox(), None, 3).await.unwrap();
        assert_eq!(
            first.ids,
            [id(v, 12, "INBOX"), id(v, 9, "INBOX"), id(v, 8, "INBOX")]
        );
        assert_eq!(first.total, Some(7));
        let next = first.next.unwrap();
        assert_eq!(next.0, "1700000001:8");
        let second = b.list_ids(&inbox(), Some(&next), 3).await.unwrap();
        assert_eq!(
            second.ids,
            [id(v, 5, "INBOX"), id(v, 3, "INBOX"), id(v, 2, "INBOX")]
        );
        assert_eq!(second.total, Some(4));
        let last = b.list_ids(&inbox(), second.next.as_ref(), 3).await.unwrap();
        assert_eq!(
            (last.ids, last.next, last.total),
            (vec![id(v, 1, "INBOX")], None, Some(1))
        );

        let counted = b.count_ids(&inbox()).await.unwrap();
        assert_eq!(counted.count, 7);
        assert_eq!(counted.state, Some(self::counted(v, 13, 40, 8)));

        let stale = PageCursor("1600000000:9".into());
        let err = b.list_ids(&inbox(), Some(&stale), 3).await.unwrap_err();
        assert!(matches!(err, MailError::InvalidReference(_)), "{err:?}");
        assert!(stream.remaining().is_empty());
    }

    /// A mailbox reset between two pages: the cursor names the old
    /// UIDVALIDITY and is refused, so the engine starts the mailbox again;
    /// the new listing searches the new mailbox.
    #[tokio::test]
    async fn a_uidvalidity_change_between_pages_refuses_the_cursor() {
        let (mut b, stream) = open(include_str!("../fixtures/list-ids-uidvalidity.imap")).await;
        let first = b.list_ids(&inbox(), None, 2).await.unwrap();
        assert_eq!(first.next, Some(PageCursor("1700000001:2".into())));
        let archive = b
            .list_ids(&RemoteMailboxId("Archive".into()), None, 2)
            .await
            .unwrap();
        assert!(archive.ids.is_empty() && archive.next.is_none());
        let err = b
            .list_ids(&inbox(), first.next.as_ref(), 2)
            .await
            .unwrap_err();
        assert!(matches!(err, MailError::InvalidReference(_)), "{err:?}");
        let again = b.list_ids(&inbox(), None, 2).await.unwrap();
        assert_eq!(
            again.ids,
            [id(1_800_000_000, 2, "INBOX"), id(1_800_000_000, 1, "INBOX")]
        );
        assert!(stream.remaining().is_empty());
    }

    /// A page is at most 250 ids, so the summaries the engine asks for next
    /// go in one `UID FETCH` of a bounded size.
    #[tokio::test]
    async fn id_pages_are_bounded_for_one_fetch() {
        let (mut b, stream) = open(include_str!("../fixtures/list-ids-wide.imap")).await;
        let mut cursor = None;
        let mut sizes = Vec::new();
        loop {
            let page = b.list_ids(&inbox(), cursor.as_ref(), 500).await.unwrap();
            sizes.push(page.ids.len());
            cursor = page.next;
            if cursor.is_none() {
                break;
            }
        }
        assert_eq!(sizes, [250, 250, 100]);
        assert!(stream.remaining().is_empty());
    }

    /// Without CONDSTORE a sync reads the flags of the newest 500 messages
    /// present, not of every message of a complete folder (D49); removals
    /// still compare the whole present set.
    #[tokio::test]
    async fn a_scan_reads_the_flags_of_the_newest_messages_only() {
        let (mut b, stream) = open(include_str!("../fixtures/changes-scan-wide.imap")).await;
        let since = token(1_700_000_001, 601, 0);
        let ChangesOutcome::Changes(c) = b
            .changes(&SyncScope::Mailbox(inbox()), &since)
            .await
            .unwrap()
        else {
            panic!("expected changes");
        };
        assert_eq!(c.updated.len(), 500);
        assert_eq!(c.updated.first(), Some(&id(1_700_000_001, 101, "INBOX")));
        let Removed::AllExcept(present) = c.removed else {
            panic!("expected the present set");
        };
        assert_eq!(present.len(), 600);
        assert!(c.created.is_empty());
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn fetch_raw_after_a_uidvalidity_change_is_not_found() {
        let (mut b, stream) = open(include_str!("../fixtures/fetch-raw-stale.imap")).await;
        assert_eq!(
            b.fetch_raw(&id(1_700_000_001, 1, "INBOX")).await,
            Err(MailError::NotFound)
        );
        assert!(stream.remaining().is_empty());
    }

    #[tokio::test]
    async fn select_refusals_are_told_apart() {
        let scope = SyncScope::Mailbox(inbox());
        let (mut b, _) = open(include_str!("../fixtures/select-nonexistent.imap")).await;
        assert_eq!(b.current_state(&scope).await, Err(MailError::NotFound));
        // Refused access is not "the mailbox is gone".
        let (mut b, _) = open(include_str!("../fixtures/select-noperm.imap")).await;
        assert!(matches!(
            b.current_state(&scope).await,
            Err(MailError::Protocol(_))
        ));
        // A temporary condition may be retried.
        let (mut b, _) = open(include_str!("../fixtures/select-unavailable.imap")).await;
        let err = b.current_state(&scope).await.unwrap_err();
        assert!(err.is_transient(), "{err:?}");
    }

    async fn login_error(transcript: &str) -> MailError {
        let stream = MockStream::from_transcript(transcript);
        ImapMailBackend::login(stream, USER, &crate::Credential::Password(PASSWORD.into()))
            .await
            .unwrap_err()
    }

    #[tokio::test]
    async fn login_failures_other_than_refused_credentials() {
        // A temporary refusal must not tell the user the password is wrong.
        let err = login_error(include_str!("../fixtures/login-unavailable.imap")).await;
        assert!(err.is_transient(), "{err:?}");
        assert_eq!(
            login_error(include_str!("../fixtures/login-bad.imap")).await,
            MailError::Protocol("the server answered BAD".into())
        );
        // BYE and then the connection closes.
        assert!(matches!(
            login_error(include_str!("../fixtures/login-bye.imap")).await,
            MailError::Network(_)
        ));
        // The connection closes before the greeting.
        assert_eq!(
            login_error("").await,
            MailError::Network("no greeting".into())
        );
    }

    #[tokio::test]
    async fn a_password_with_a_line_break_is_not_reported_as_an_invalid_reference() {
        let stream = MockStream::from_transcript(include_str!("../fixtures/login-plain.imap"));
        let err = ImapMailBackend::login(
            stream.clone(),
            USER,
            &crate::Credential::Password("line\nbreak".into()),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, MailError::Unsupported(_)), "{err:?}");
        // Nothing was sent.
        assert_eq!(stream.remaining().len(), 2);
    }

    #[test]
    fn library_errors_map_to_mail_errors_without_server_text() {
        use async_imap::error::Error;
        let io = |kind| Error::Io(std::io::Error::from(kind));
        assert_eq!(
            imap_error(io(std::io::ErrorKind::TimedOut)),
            MailError::Network("timed out".into())
        );
        assert_eq!(
            imap_error(Error::ConnectionLost),
            MailError::Network("connection lost".into())
        );
        for (error, expected) in [
            (
                Error::No("alice@example.test".into()),
                "the server answered NO",
            ),
            (
                Error::Bad("alice@example.test".into()),
                "the server answered BAD",
            ),
            (
                Error::Parse(async_imap::error::ParseError::Invalid(vec![])),
                "unparseable response",
            ),
            (Error::Append, "append failed"),
        ] {
            assert_eq!(imap_error(error), MailError::Protocol(expected.into()));
        }
        assert_eq!(
            imap_error(Error::Validate(async_imap::error::ValidateError('\n'))),
            MailError::InvalidReference("invalid character in command".into())
        );
    }
}
