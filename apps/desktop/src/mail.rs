//! Glue between the commands and the core: builds the account's backend
//! (JMAP, or IMAP + SMTP) from its stored server address and its Keychain
//! password, and runs the core's sync engine.
//!
//! Log lines state outcomes and counts only, through `crate::logging`, which
//! redacts every line. Error messages never contain message content,
//! addresses or credentials.

use std::collections::HashSet;
use std::sync::mpsc::Sender;
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use nomailer_backend_imap::{AccountAddress, Credential, ImapAccount, ImapSettings, SieveProbe};
use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_backend_pop3::{Pop3Account, Pop3Address, Pop3Settings};
use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::backend::mail::{ErrorKind, MailError};
use nomailer_core::backend::submit::MailSubmission as _;
use nomailer_core::compose::ReplyMode;
use nomailer_core::message::{RenderOptions, RenderedMessage, render_as};
use nomailer_core::model::{Account, AccountId, DraftId, EmailId, NewAccount, secret_key};
use nomailer_core::model::{EmailListItem, MailboxId, SearchFilters};
use nomailer_core::queue::{self, QueueError};
use nomailer_core::search;
use nomailer_core::shell::persistence::StoreError;
use nomailer_core::shell::{Clock, SecretStore, Store};
use nomailer_core::sync::{SyncError, SyncReport, load_older, raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;

use crate::backend::{AccountBackend, ImapBackend, Pop3Backend};
use crate::config::Settings;
use crate::connector::TcpConnector;
use crate::http::ReqwestHttp;
use crate::notify;
use crate::platform::{OsRandom, SystemClock};
use crate::secrets::{CachedSecrets, Keychain};

/// Event sent to every window when the operation queue changed (card
/// p2-37).
pub const QUEUE_CHANGED: &str = "queue-changed";

pub struct App {
    pub store: SqliteStore,
    pub http: ReqwestHttp,
    /// One sync at a time, so two syncs never interleave their changes.
    pub sync_lock: Mutex<()>,
    /// Wakes the operation queue runner after a command queued something.
    pub wake: Mutex<Sender<()>>,
    /// Account passwords, read from the Keychain once per app run and kept
    /// in memory only; see "Security" in the architecture document.
    pub secrets: CachedSecrets<Keychain>,
    pub settings: Settings,
    /// Set once at start-up; notifications are skipped until it is.
    pub handle: OnceLock<tauri::AppHandle>,
    /// Idle IMAP sessions per account (card p5-06).
    pub imap_pools: crate::imap_pool::ImapPools,
    /// Microsoft sign-in (card ux-62): access tokens and the running
    /// sign-in, in process memory only.
    pub oauth: crate::oauth::OAuth,
}

impl App {
    /// Tells the runner to look at the queue now.
    pub fn wake_queue(&self) {
        if let Ok(wake) = self.wake.lock() {
            // The runner only stops with the app.
            let _ = wake.send(());
        }
        // Every local change is queued: a snooze, a follow-up reminder or
        // an event may have a new time (card p2-37).
        crate::due::nudge();
        self.queue_changed();
    }

    /// Tells the windows that the queue changed, so the outbox, failed
    /// changes and pending settings are read on it rather than on a short
    /// timer (card p2-37).
    pub fn queue_changed(&self) {
        if let Some(handle) = self.handle.get() {
            let _ = tauri::Emitter::emit(handle, QUEUE_CHANGED, ());
        }
    }

    /// A sync added or removed linked accounts (cards p4-16, p4-17): push
    /// starts for new ones (their first sync runs at once) and the UI reads
    /// the account list again.
    pub fn note_linked_changed(&self) {
        use tauri::{Emitter, Manager};
        if let Some(handle) = self.handle.get() {
            if let Some(push) = handle.try_state::<std::sync::Arc<crate::push::Push>>() {
                push.start_all();
            }
            let _ = handle.emit(ACCOUNTS_CHANGED, ());
        }
    }
}

/// The event the UI listens to for a changed account list.
pub const ACCOUNTS_CHANGED: &str = "accounts-changed";

/// Why the account could not be reached.
pub struct ConnectError {
    pub message: String,
    pub kind: ErrorKind,
    /// The same attempt may succeed later (network, rate limit).
    pub transient: bool,
}

/// A user-facing error with its kind, as the bridge returns it for sync and
/// password updates (card ux-05).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: ErrorKind,
    pub message: String,
    /// Which server refused, for accounts with two: `"incoming"` or
    /// `"outgoing"` (card p5-12).
    pub server: Option<&'static str>,
    /// What the server said about a refused sign-in, for the user only:
    /// never logged, since it may name the account (card p5-12).
    pub server_says: Option<String>,
}

impl Failure {
    pub fn new(kind: ErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
            server: None,
            server_says: None,
        }
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::new(ErrorKind::Other, message)
    }

    /// The server refused the stored password.
    pub fn refused() -> Self {
        Self::mail(&MailError::Authentication)
    }

    pub(crate) fn mail(e: &MailError) -> Self {
        Self::new(e.kind(), mail_error(e))
    }

    /// A refused sign-in with the server's own words (card p5-12).
    pub(crate) fn sign_in(e: &nomailer_backend_imap::SignInError) -> Self {
        Self {
            server_says: e.server_says.clone(),
            ..Self::mail(&e.error)
        }
    }

    /// The same failure with a prefix naming the server, for accounts with
    /// two servers; `role` is `"incoming"` or `"outgoing"`.
    fn on(self, server: &str, role: &'static str) -> Self {
        Self {
            message: format!("{server}: {}", self.message),
            server: Some(role),
            ..self
        }
    }
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self::other(message)
    }
}

impl From<ConnectError> for Failure {
    fn from(e: ConnectError) -> Self {
        Self::new(e.kind, e.message)
    }
}

pub fn mail_error(e: &MailError) -> String {
    // The own failures of accounts without mail (cards p5-15, l-01).
    if let Some(described) = nomailer_backend_dav::describe(e) {
        return described.to_owned();
    }
    if let Some(described) = nomailer_backend_ics::describe(e) {
        return described.to_owned();
    }
    match e {
        MailError::Authentication => {
            format!("{} Check them and try again.", queue::AUTH_REFUSED)
        }
        MailError::Network(detail) => format!(
            "{} ({detail}). Check the address and your connection.",
            queue::NETWORK_FAILED
        ),
        MailError::InvalidReference(detail) => format!("{detail}."),
        MailError::Rejected(_) | MailError::Unconfirmed => queue::describe(e),
        other => format!("The server could not be used: {other}."),
    }
}

pub fn queue_error(e: &QueueError) -> String {
    match e {
        QueueError::Store(e) => store_error(e),
        QueueError::NotFound => "The draft or message no longer exists.".into(),
        QueueError::NotEditable => "The message is already being sent.".into(),
        QueueError::Invalid(why) => {
            let mut text = why.clone();
            if let Some(first) = text.get(..1) {
                let upper = first.to_ascii_uppercase();
                text.replace_range(..1, &upper);
            }
            if text.ends_with('.') {
                text
            } else {
                format!("{text}.")
            }
        }
    }
}

pub fn store_error(e: &StoreError) -> String {
    format!("The local mail store failed: {}.", e.0)
}

pub(crate) fn sync_failure(e: &SyncError) -> Failure {
    Failure::new(e.kind(), sync_error(e))
}

fn sync_error(e: &SyncError) -> String {
    match e {
        SyncError::Backend(e) => mail_error(e),
        SyncError::Store(e) => store_error(e),
        SyncError::NotFound => "The account or message no longer exists.".into(),
        SyncError::Unsupported(what) => {
            format!("This account needs {what}, which is not supported yet.")
        }
    }
}

/// What discovery found, or why it found nothing.
pub struct DiscoveredServer {
    pub session_url: String,
    pub host: String,
    /// How it was found, as a phrase for the user.
    pub via: &'static str,
    /// `jmap` or `imap`.
    pub protocol: &'static str,
    /// Each server the account would use, for the confirmation step.
    pub servers: Vec<FoundServer>,
    /// The user name to sign in with, when it is not the email address (an
    /// autoconfig file can name the local part only).
    pub username: Option<String>,
    /// How the provider of the servers found expects the user to sign in,
    /// matched on their host names (card p5-12).
    pub sign_in_profile: Option<&'static nomailer_backend_imap::SignInProfile>,
}

/// One server of a discovered account: its role (`jmap`, `imap` or `smtp`),
/// where it is, and how the connection is encrypted (`https`, `tls` or
/// `starttls`).
pub struct FoundServer {
    pub role: &'static str,
    pub host: String,
    pub port: u16,
    pub security: &'static str,
}

impl FoundServer {
    fn of(role: &'static str, endpoint: &nomailer_backend_imap::Endpoint) -> Self {
        Self {
            role,
            host: endpoint.host.clone(),
            port: endpoint.port,
            security: match endpoint.security {
                nomailer_backend_imap::Security::Tls => "tls",
                nomailer_backend_imap::Security::StartTls => "starttls",
            },
        }
    }
}

/// The host and port of an `https` address; 443 when it names none.
fn https_server(url: &str) -> Option<FoundServer> {
    let rest = url.strip_prefix("https://")?;
    let authority = rest.split(['/', '?', '#']).next()?;
    let (host, port) = match authority.rsplit_once(':') {
        Some((h, p))
            if !authority.ends_with(']')
                && !p.is_empty()
                && p.bytes().all(|b| b.is_ascii_digit()) =>
        {
            (h, p.parse().ok()?)
        }
        _ => (authority, 443),
    };
    Some(FoundServer {
        role: "jmap",
        host: host.to_owned(),
        port,
        security: "https",
    })
}

/// Why discovery found nothing.
pub enum Miss {
    /// The text is not an email address.
    BadAddress,
    /// Every place tried, as `address: result` lines.
    NotFound(Vec<String>),
}

/// Looks for the JMAP server of an email address. No password is involved:
/// see `nomailer_backend_jmap::discovery`.
pub async fn discover_server(app: &App, email: &str) -> Result<DiscoveredServer, String> {
    discover_found(app, email).await.map_err(|miss| match miss {
        Miss::BadAddress => "That does not look like an email address.".to_owned(),
        Miss::NotFound(list) => format!(
            "No mail server was found for this address. Enter the server settings your provider gave you under \"Advanced\". Tried: {}",
            list.join("; ")
        ),
    })
}

/// The discovery behind [`discover_server`], with the failure kept
/// structured (also used by Repair, card ux-41).
pub async fn discover_found(app: &App, email: &str) -> Result<DiscoveredServer, Miss> {
    use nomailer_backend_jmap::discovery::{Discovery, discover};
    let dns = crate::dns::SystemDns::new();
    match discover(&app.http, &dns, &crate::platform::SystemClock, email).await {
        Err(_) => Err(Miss::BadAddress),
        Ok(Discovery::Found { candidate, .. }) => Ok(DiscoveredServer {
            servers: https_server(&candidate.session_url).into_iter().collect(),
            session_url: candidate.session_url,
            host: candidate.host,
            via: candidate.via.describe(),
            protocol: "jmap",
            username: None,
            sign_in_profile: None,
        }),
        Ok(Discovery::NotFound { tried }) => {
            // No JMAP server: an IMAP account if the domain publishes both
            // an IMAP and a submission server (P5, D33).
            if let Some(imap) = nomailer_backend_imap::discovery::discover(&dns, email).await {
                let sign_in_profile = nomailer_backend_imap::sign_in::profile_for_hosts(
                    &imap.imap.host,
                    &imap.smtp.host,
                );
                return Ok(DiscoveredServer {
                    sign_in_profile,
                    session_url: imap.to_url(),
                    servers: vec![
                        FoundServer::of("imap", &imap.imap),
                        FoundServer::of("smtp", &imap.smtp),
                    ],
                    host: imap.imap.host,
                    via: "DNS SRV records of your email domain (IMAP and SMTP)",
                    protocol: "imap",
                    username: None,
                });
            }
            // Microsoft 365 and Outlook.com publish no SRV records; their MX
            // host names the provider (card ux-62, D84). Never matched in a
            // build without a registered client id.
            if let Some((_, domain)) = email.rsplit_once('@')
                && let Ok(mx) = nomailer_core::shell::Dns::mx(&dns, domain).await
                && let Some(found) = nomailer_backend_imap::sign_in::profile_for_mx(&mx)
            {
                let address = AccountAddress {
                    imap: found.imap,
                    smtp: found.smtp,
                    address: email.trim().to_owned(),
                };
                return Ok(DiscoveredServer {
                    sign_in_profile: Some(found.profile),
                    session_url: address.to_url(),
                    servers: vec![
                        FoundServer::of("imap", &address.imap),
                        FoundServer::of("smtp", &address.smtp),
                    ],
                    host: address.imap.host,
                    via: "the mail (MX) record of your email domain",
                    protocol: "imap",
                    username: None,
                });
            }
            // Then the autoconfig files of the domain and of its MX host's
            // domain (card p2-auto-01).
            let mut list: Vec<String> = tried
                .iter()
                .map(|a| format!("{}: {}", a.url, a.result))
                .collect();
            match nomailer_core::autoconfig::discover(
                &app.http,
                &dns,
                &crate::platform::SystemClock,
                email,
            )
            .await
            {
                Some(nomailer_core::autoconfig::Discovery::Found { settings, via, .. }) => {
                    return Ok(from_autoconfig(email, &settings, via));
                }
                Some(nomailer_core::autoconfig::Discovery::NotFound { tried }) => {
                    list.extend(tried.iter().map(|a| format!("{}: {}", a.url, a.result)));
                }
                None => {}
            }
            Err(Miss::NotFound(list))
        }
    }
}

fn endpoint(server: &nomailer_core::autoconfig::Server) -> nomailer_backend_imap::Endpoint {
    nomailer_backend_imap::Endpoint {
        host: server.host.clone(),
        port: server.port,
        security: match server.security {
            nomailer_core::autoconfig::Security::Tls => nomailer_backend_imap::Security::Tls,
            nomailer_core::autoconfig::Security::StartTls => {
                nomailer_backend_imap::Security::StartTls
            }
        },
    }
}

/// The confirmation step for settings from an autoconfig file: an IMAP or a
/// POP3 account with its SMTP server. POP3 leaves messages on the server,
/// the default of the manual form.
fn from_autoconfig(
    email: &str,
    settings: &nomailer_core::autoconfig::Settings,
    via: nomailer_core::autoconfig::Via,
) -> DiscoveredServer {
    use nomailer_core::autoconfig::Protocol;
    let incoming = endpoint(&settings.incoming);
    let smtp = endpoint(&settings.outgoing);
    let pop3 = settings.incoming.protocol == Protocol::Pop3;
    let session_url = if pop3 {
        Pop3Address {
            pop: incoming.clone(),
            smtp: smtp.clone(),
            address: email.trim().to_owned(),
            leave: nomailer_backend_pop3::Leave::Forever,
        }
        .to_url()
    } else {
        AccountAddress {
            imap: incoming.clone(),
            smtp: smtp.clone(),
            address: email.trim().to_owned(),
        }
        .to_url()
    };
    let role = if pop3 { "pop3" } else { "imap" };
    DiscoveredServer {
        session_url,
        servers: vec![
            FoundServer::of(role, &incoming),
            FoundServer::of("smtp", &smtp),
        ],
        sign_in_profile: nomailer_backend_imap::sign_in::profile_for_hosts(
            &incoming.host,
            &smtp.host,
        ),
        host: incoming.host,
        via: via.describe(),
        protocol: role,
        username: (settings.username != email.trim()).then(|| settings.username.clone()),
    }
}

/// Checks the address and credentials with the server, then stores the
/// account and puts the password in the Keychain. An `imap:` or `imaps:`
/// address (from discovery) adds an IMAP account.
// Used by the opt-in server tests; the commands use the `_checked` form.
#[cfg(test)]
pub async fn add_account(
    app: &App,
    server: &str,
    username: &str,
    password: &str,
) -> Result<Account, String> {
    add_account_checked(app, server, username, password)
        .await
        .map_err(|f| f.message)
}

/// [`add_account`], failing with the kind, the server that refused and
/// what it said (card p5-12).
pub async fn add_account_checked(
    app: &App,
    server: &str,
    username: &str,
    password: &str,
) -> Result<Account, Failure> {
    if AccountAddress::is_imap(server) {
        let address = AccountAddress::parse(server)
            .map_err(|e| Failure::other(format!("The server address is not valid: {e}.")))?;
        return add_imap_account_checked(app, address, username, password).await;
    }
    if Pop3Address::is_pop3(server) {
        let address = Pop3Address::parse(server)
            .map_err(|e| Failure::other(format!("The server address is not valid: {e}.")))?;
        return add_pop3_account_checked(app, address, username, password).await;
    }
    // Teach the log what must not appear before anything can be logged.
    crate::logging::learn_login(username, server);
    let session_url = check_jmap(app, server, username, password).await?;
    store_account(
        app,
        &NewAccount {
            name: username.to_owned(),
            session_url,
            username: username.to_owned(),
        },
        password,
    )
    .await
    .map_err(Failure::other)
}

/// The password as it is sent to and stored for the account at
/// `session_url`: without spaces when its servers' sign-in profile asks for
/// an app password (card p5-12), else as typed.
pub(crate) fn password_for(session_url: &str, password: &str) -> String {
    nomailer_backend_imap::sign_in::password_to_send(sign_in_profile(session_url), password)
}

/// The sign-in profile of the servers of an IMAP or POP3 account address
/// (card p5-12); `None` for other accounts and servers without one.
pub(crate) fn sign_in_profile(
    session_url: &str,
) -> Option<&'static nomailer_backend_imap::SignInProfile> {
    use nomailer_backend_imap::sign_in::profile_for_hosts;
    if let Ok(a) = AccountAddress::parse(session_url) {
        profile_for_hosts(&a.imap.host, &a.smtp.host)
    } else if let Ok(a) = Pop3Address::parse(session_url) {
        profile_for_hosts(&a.pop.host, &a.smtp.host)
    } else {
        None
    }
}

/// Signs in to a JMAP server; returns the session URL it settled on.
async fn check_jmap(
    app: &App,
    server: &str,
    username: &str,
    password: &str,
) -> Result<String, Failure> {
    let credentials = Credentials {
        username: username.to_owned(),
        password: password.to_owned(),
    };
    let backend = JmapMailBackend::connect(app.http.clone(), server, &credentials)
        .await
        .map_err(|e| {
            crate::logging::warn("account", &format!("signing in failed: {e}"));
            Failure::mail(&e)
        })?;
    Ok(backend.client().session().url.clone())
}

/// Signs in to both servers of an IMAP account (IMAP login, then SMTP).
async fn check_imap(
    address: &AccountAddress,
    username: &str,
    password: &str,
) -> Result<(), Failure> {
    let settings = ImapSettings {
        address: address.clone(),
        user: username.to_owned(),
        credential: Credential::Password(password.to_owned()),
        name: None,
    };
    // The server's text is not logged: it may name the account.
    let imap = ImapAccount::connect_reporting(TcpConnector, settings, OsRandom, SystemClock)
        .await
        .map_err(|e| {
            crate::logging::warn(
                "account",
                &format!("signing in to IMAP failed: {}", e.error),
            );
            Failure::sign_in(&e).on("IMAP server", "incoming")
        })?;
    let submission = imap.check_submission_reporting().await;
    imap.logout().await;
    submission.map_err(|e| {
        crate::logging::warn(
            "account",
            &format!("signing in to SMTP failed: {}", e.error),
        );
        Failure::sign_in(&e).on("SMTP server", "outgoing")
    })
}

/// Signs in to both servers of a POP3 account (POP3 login, then SMTP).
async fn check_pop3(address: &Pop3Address, username: &str, password: &str) -> Result<(), Failure> {
    let settings = Pop3Settings {
        address: address.clone(),
        user: username.to_owned(),
        password: password.to_owned(),
        name: None,
    };
    let pop3 = Pop3Account::connect(TcpConnector, settings, OsRandom, SystemClock)
        .await
        .map_err(|e| {
            crate::logging::warn("account", &format!("signing in to POP3 failed: {e}"));
            Failure::mail(&e).on("POP3 server", "incoming")
        })?;
    let submission = pop3.check_submission_reporting().await;
    pop3.logout().await;
    submission.map_err(|e| {
        crate::logging::warn(
            "account",
            &format!("signing in to SMTP failed: {}", e.error),
        );
        Failure::sign_in(&e).on("SMTP server", "outgoing")
    })
}

/// Signs in to the stored account's servers with `password`, with its stored
/// username and addresses, as adding the account does.
async fn check_stored(app: &App, account: &Account, password: &str) -> Result<(), Failure> {
    let url = &account.session_url;
    if AccountAddress::is_imap(url) {
        let address = AccountAddress::parse(url)
            .map_err(|e| Failure::other(format!("The stored server address is not valid: {e}.")))?;
        check_imap(&address, &account.username, password).await
    } else if Pop3Address::is_pop3(url) {
        let address = Pop3Address::parse(url)
            .map_err(|e| Failure::other(format!("The stored server address is not valid: {e}.")))?;
        check_pop3(&address, &account.username, password).await
    } else if nomailer_backend_dav::is_dav(url) {
        crate::dav::check(app, account, password).await
    } else if !crate::subscription::provides_mail(url) {
        Err(Failure::other("A calendar subscription has no password."))
    } else {
        check_jmap(app, url, &account.username, password)
            .await
            .map(|_| ())
    }
}

/// Replaces the stored password of an account after the account's servers
/// accepted it (card ux-05). Nothing changes when a sign-in fails. The
/// password is never logged; see "Sign-in errors, stored passwords and
/// refused changes" in the architecture document.
pub async fn update_password(app: &App, id: AccountId, password: &str) -> Result<(), Failure> {
    let account = account(app, id)?;
    if AccountAddress::signs_in_with_oauth(&account.session_url) {
        return Err(Failure::other(
            "This account signs in with Microsoft in your browser. Choose Sign in again.",
        ));
    }
    let password = &password_for(&account.session_url, password);
    // After the spaces of an app password are gone: one of only spaces is empty.
    if password.is_empty() {
        return Err(Failure::other("Enter the new password."));
    }
    check_stored(app, &account, password).await?;
    replace_password(&app.secrets, id, password).await?;
    // A staged password from an interrupted settings change (card ux-41,
    // D51) is older than this one: drop it, so a restart does not move it
    // over the password just stored. Best effort, like what follows.
    let _ = app
        .secrets
        .delete(&crate::account_settings::staging_key(id))
        .await;
    let _ = app.store.clear_pending_secret(id);
    // Sessions signed in with the old password are not reused.
    forget_sessions(app, id).await;
    // The new password is stored: what follows is best effort, so the
    // update is never reported as failed once it took effect.
    match queue::retry_after_sign_in(&app.store, &SystemClock, id) {
        Ok(retried) => crate::logging::info(
            "account",
            &format!(
                "account {}: password updated, {retried} drafts retried",
                id.0
            ),
        ),
        Err(e) => crate::logging::warn(
            "account",
            &format!(
                "account {}: password updated; retrying drafts failed: {}",
                id.0,
                queue_error(&e)
            ),
        ),
    }
    app.wake_queue();
    Ok(())
}

async fn replace_password<S: SecretStore>(
    secrets: &CachedSecrets<S>,
    id: AccountId,
    password: &str,
) -> Result<(), Failure> {
    secrets.set(&secret_key(id), password).await.map_err(|e| {
        Failure::other(format!(
            "Could not save the password in the Keychain ({e:?})."
        ))
    })
}

/// Checks an IMAP account with both servers (IMAP login, then SMTP sign-in)
/// and stores it. See "Adding the account" under "P5: IMAP account (early,
/// D33)" in the architecture document.
// Used by the opt-in server tests; the commands use the `_checked` form.
#[cfg(test)]
pub async fn add_imap_account(
    app: &App,
    address: AccountAddress,
    username: &str,
    password: &str,
) -> Result<Account, String> {
    add_imap_account_checked(app, address, username, password)
        .await
        .map_err(|f| f.message)
}

/// [`add_imap_account`], failing with the details of [`Failure`].
pub async fn add_imap_account_checked(
    app: &App,
    address: AccountAddress,
    username: &str,
    password: &str,
) -> Result<Account, Failure> {
    crate::logging::learn_login(username, &address.imap.host);
    crate::logging::learn_login(&address.address, &address.smtp.host);
    let session_url = address.to_url();
    let password = password_for(&session_url, password);
    check_imap(&address, username, &password).await?;
    store_account(
        app,
        &NewAccount {
            name: address.address.clone(),
            session_url,
            username: username.to_owned(),
        },
        &password,
    )
    .await
    .map_err(Failure::other)
}

/// Checks a POP3 account with both servers (POP3 login, then SMTP sign-in)
/// and stores it. See "Adding the account" under "P6: POP3 account (early,
/// D34)" in the architecture document.
// Used by the opt-in server tests; the commands use the `_checked` form.
#[cfg(test)]
pub async fn add_pop3_account(
    app: &App,
    address: Pop3Address,
    username: &str,
    password: &str,
) -> Result<Account, String> {
    add_pop3_account_checked(app, address, username, password)
        .await
        .map_err(|f| f.message)
}

/// [`add_pop3_account`], failing with the details of [`Failure`].
pub async fn add_pop3_account_checked(
    app: &App,
    address: Pop3Address,
    username: &str,
    password: &str,
) -> Result<Account, Failure> {
    crate::logging::learn_login(username, &address.pop.host);
    crate::logging::learn_login(&address.address, &address.smtp.host);
    let session_url = address.to_url();
    let password = password_for(&session_url, password);
    check_pop3(&address, username, &password).await?;
    store_account(
        app,
        &NewAccount {
            name: address.address.clone(),
            session_url,
            username: username.to_owned(),
        },
        &password,
    )
    .await
    .map_err(Failure::other)
}

/// Stores a checked account with its secret (a password, or the refresh
/// token of an OAuth account, card ux-62).
pub(crate) async fn store_new_account(
    app: &App,
    new: &NewAccount,
    secret: &str,
) -> Result<Account, String> {
    store_account(app, new, secret).await
}

/// Stores a checked account and puts its password in the Keychain.
async fn store_account(app: &App, new: &NewAccount, password: &str) -> Result<Account, String> {
    let id = app.store.create_account(new).map_err(|e| store_error(&e))?;
    if let Err(e) = app.secrets.set(&secret_key(id), password).await {
        // Best effort: an account without its password is useless.
        let _ = app.store.delete_account(id);
        return Err(format!(
            "Could not save the password in the Keychain ({e:?})."
        ));
    }
    let account = app
        .store
        .account(id)
        .map_err(|e| store_error(&e))?
        .ok_or_else(|| "The new account could not be read back.".to_owned())?;
    crate::logging::learn_account(&account);
    crate::logging::info("account", &format!("account {} added", id.0));
    Ok(account)
}

/// Removes an account: waits for a running sync, deletes its password from
/// the secret store, then its rows (which cascade to mail, drafts and queued
/// operations). The server is not contacted, except that the account's
/// waiting IMAP sessions are logged out. If the secret store refuses,
/// nothing else is removed, so the user can try again.
// See `sync` for why the guard is held across awaits.
#[allow(clippy::await_holding_lock)]
pub async fn remove_account(app: &App, id: AccountId) -> Result<(), String> {
    let _guard = app
        .sync_lock
        .lock()
        .map_err(|_| "An earlier sync failed unexpectedly; restart NoMailer.".to_owned())?;
    remove_account_from(&app.store, &app.secrets, id).await?;
    app.oauth.tokens.forget(id.0);
    // A later account with the same id is probed again.
    forget_sessions(app, id).await;
    Ok(())
}

pub(crate) async fn remove_account_from<S: SecretStore>(
    store: &impl Store,
    secrets: &CachedSecrets<S>,
    id: AccountId,
) -> Result<(), String> {
    let account = store
        .account(id)
        .map_err(|e| store_error(&e))?
        .ok_or("The account no longer exists.")?;
    // A linked account uses its parent's password and goes away when the
    // owner stops sharing or the parent is removed (cards p4-16, p4-17).
    if account.is_linked() {
        return Err(
            "This mailbox is shared with you by its owner; it goes away when they stop sharing it."
                .to_owned(),
        );
    }
    secrets
        .delete(&account.secret_key())
        .await
        .map_err(|e| format!("Could not remove the password from the Keychain ({e:?})."))?;
    // A password change that was interrupted leaves its staging item behind
    // (card ux-41, D51); nothing would delete it once the account is gone.
    secrets
        .delete(&crate::account_settings::staging_key(id))
        .await
        .map_err(|e| format!("Could not remove the password from the Keychain ({e:?})."))?;
    store.delete_account(id).map_err(|e| store_error(&e))
}

async fn connect_with(app: &App, account: &Account) -> Result<AccountBackend, ConnectError> {
    let started = Instant::now();
    let password = app
        .secrets
        .get(&account.secret_key())
        .await
        .map_err(|e| ConnectError {
            message: format!("Could not read the password from the Keychain ({e:?})."),
            kind: ErrorKind::Other,
            transient: false,
        })?
        .ok_or_else(|| {
            if !nomailer_backend_ics::is_subscription(&account.session_url) {
                ConnectError {
                    message: "The password for this account is missing from the Keychain. \
                         Enter it in Settings, Accounts."
                        .into(),
                    // A new password is what fixes it, so the sign-in banner shows.
                    kind: ErrorKind::Auth,
                    transient: false,
                }
            } else {
                // A calendar subscription's address (card l-01).
                ConnectError {
                    message: "The calendar's address is missing from the Keychain. Use Change \
                         address… in Settings, Accounts."
                        .into(),
                    kind: ErrorKind::Other,
                    transient: false,
                }
            }
        })?;
    // The stored address picks the backend; nothing after this point
    // branches on the protocol (invariant 5).
    let connected = if nomailer_backend_dav::is_dav(&account.session_url) {
        crate::dav::connect(app, account, &password).map(|b| AccountBackend::NoMail(Box::new(b)))
    } else if !crate::subscription::provides_mail(&account.session_url) {
        crate::subscription::connect(app, account, &password)
            .map(|b| AccountBackend::NoMail(Box::new(b)))
    } else if AccountAddress::signs_in_with_oauth(&account.session_url) {
        // The stored secret is the refresh token (card ux-62, D84).
        drop(password);
        connect_imap_oauth(app, account)
            .await
            .map(|b| AccountBackend::Imap(Box::new(b)))
    } else if AccountAddress::is_imap(&account.session_url) {
        connect_imap(app, account, Credential::Password(password))
            .await
            .map(|b| AccountBackend::Imap(Box::new(b)))
    } else if Pop3Address::is_pop3(&account.session_url) {
        connect_pop3(account, password)
            .await
            .map(|b| AccountBackend::Pop3(Box::new(b)))
    } else {
        let credentials = Credentials {
            username: account.username.clone(),
            password,
        };
        JmapMailBackend::connect(app.http.clone(), &account.session_url, &credentials)
            .await
            // A linked account (cards p4-16, p4-17) is another account of
            // the same session, reached with the parent's credentials.
            .and_then(|b| match &account.remote_account {
                Some(remote) => b.for_account(remote),
                None => Ok(b),
            })
            .map(|b| AccountBackend::Jmap(Box::new(b)))
    };
    match connected {
        Ok(backend) => {
            crate::logging::debug(
                "timing",
                &format!(
                    "account {}: connected in {} ms (reused={})",
                    account.id.0,
                    started.elapsed().as_millis(),
                    backend.reused()
                ),
            );
            Ok(backend)
        }
        Err(e) => {
            forget_if_refused(app, account.id, &e).await;
            Err(ConnectError {
                transient: e.is_transient(),
                kind: e.kind(),
                message: mail_error(&e),
            })
        }
    }
}

/// The OAuth client for an account address's servers, when this build has
/// a registered client id (card ux-62, D84).
pub(crate) fn oauth_client(session_url: &str) -> Result<crate::oauth::Client<'static>, MailError> {
    nomailer_backend_imap::sign_in::oauth_provider(sign_in_profile(session_url))
        .and_then(crate::oauth::Client::of)
        .ok_or(MailError::Unsupported(
            "Microsoft sign-in in this build of NoMailer",
        ))
}

/// An access token for an OAuth account, renewed when it expires within
/// five minutes or `refused` names it.
pub(crate) async fn access_token(
    app: &App,
    account: &Account,
    refused: Option<&str>,
) -> Result<String, MailError> {
    let client = oauth_client(&account.session_url)?;
    app.oauth
        .tokens
        .access_token(
            account.id.0,
            &account.secret_key(),
            &app.secrets,
            &app.http,
            &SystemClock,
            &client,
            refused,
        )
        .await
}

/// Connects to an OAuth account with its access token; when the server
/// refuses a token that had not expired, renews it once and tries again
/// (D84).
async fn connect_imap_oauth(app: &App, account: &Account) -> Result<ImapBackend, MailError> {
    let token = access_token(app, account, None).await?;
    match connect_imap(app, account, Credential::Bearer(token.clone())).await {
        Err(MailError::Authentication) => {
            let renewed = access_token(app, account, Some(&token)).await?;
            connect_imap(app, account, Credential::Bearer(renewed)).await
        }
        other => other,
    }
}

async fn connect_imap(
    app: &App,
    account: &Account,
    credential: Credential,
) -> Result<ImapBackend, MailError> {
    let address = AccountAddress::parse(&account.session_url)
        .map_err(|e| MailError::Protocol(e.to_string()))?;
    // The account's name is the sending address unless the user renamed it.
    let name = (!account.name.contains('@') && !account.name.trim().is_empty())
        .then(|| account.name.clone());
    let settings = ImapSettings {
        address,
        user: account.username.clone(),
        credential,
        name,
    };
    let mut backend = ImapAccount::connect_pooled(
        TcpConnector,
        settings,
        OsRandom,
        SystemClock,
        app.imap_pools.of(account.id),
    )
    .await?;
    // What the ManageSieve server offered (card p5-08): the last probe,
    // else what the last sync stored, so the queue can save rules without
    // dialling port 4190 first.
    if let Some(probe) = known_sieve(app, account.id) {
        backend.set_sieve(probe);
    }
    // Whether its rules run on this computer (card p5-14, D82).
    backend.set_rules_on_arrival(rules_on_arrival(app, account.id));
    Ok(backend)
}

/// A connection refused outright: nothing listens on the port.
fn refused_connection(e: &MailError) -> bool {
    matches!(e, MailError::Network(kind) if kind.contains("refused"))
}

/// Takes the account's last ManageSieve probe from `settings.json` when
/// this run has none yet (card p2-36); the file is read once per account
/// and run.
fn restore_sieve(app: &App, id: AccountId) {
    app.imap_pools.restore_sieve(id, || {
        app.settings
            .get()
            .sieve_checks
            .get(&id.0.to_string())
            .cloned()
    });
}

/// What the account's ManageSieve server offered when last probed, in this
/// run or an earlier one, else what the last sync stored.
fn known_sieve(app: &App, id: AccountId) -> Option<SieveProbe> {
    restore_sieve(app, id);
    app.imap_pools.sieve(id).or_else(|| {
        // Rules kept on this computer record what the editor offers, not
        // what a server offered (card p5-14): no probe to go by.
        app.store
            .rules(id)
            .ok()
            .flatten()
            .filter(|r| !matches!(r.script, nomailer_core::model::RulesScript::Local { .. }))
            .map(|r| SieveProbe {
                offered: r.supported,
                extensions: r.extensions,
            })
    })
}

/// Whether the IMAP account's server keeps no rules, so they run on this
/// computer on arrival (card p5-14, D82): the last definite probe, in this
/// run or an earlier one; with none, the mode the last rules step stored
/// (none for a new account).
fn rules_on_arrival(app: &App, id: AccountId) -> bool {
    restore_sieve(app, id);
    if let Some(without) = app.imap_pools.sieve_without_rules(id) {
        return without;
    }
    // No definite answer: the mode the last rules step stored stays; a new
    // account has none and runs no rules here.
    app.store.rules(id).ok().flatten().is_some_and(|r| {
        matches!(
            r.script,
            nomailer_core::model::RulesScript::Local { arrival: true, .. }
        )
    })
}

/// Whether the Rules page should say the check of the account's server is
/// under way (card p5-14): an IMAP account with no definite answer yet.
pub fn rules_checking(app: &App, id: AccountId) -> bool {
    restore_sieve(app, id);
    app.imap_pools.has_pool(id)
        && app.imap_pools.sieve_without_rules(id).is_none()
        // An account whose mode is known keeps it while a probe is retried.
        && !app.store.rules(id).ok().flatten().is_some_and(|r| r.supported)
}

/// Whether the account's ManageSieve server (IMAP) or server filters and
/// quota (POP3) are due to be read again, counting earlier app runs.
fn sieve_due(app: &App, id: AccountId) -> bool {
    restore_sieve(app, id);
    app.imap_pools.sieve_due(id, SystemClock.now_unix_millis())
}

/// Records a probe in this run and in `settings.json`; `claim` as for
/// [`crate::imap_pool::ImapPools::remember_sieve`]. Returns false when the
/// claim no longer held (the account's sessions were dropped since), and
/// nothing was recorded.
pub(crate) fn remember_sieve(
    app: &App,
    id: AccountId,
    probe: SieveProbe,
    retry_soon: bool,
    pending: bool,
    claim: Option<u64>,
) -> bool {
    let Some(check) = app.imap_pools.remember_sieve(
        id,
        probe,
        retry_soon,
        pending,
        SystemClock.now_unix_millis(),
        claim,
    ) else {
        return false;
    };
    // Best effort: without the file, the next app run probes again.
    let _ = app.settings.update(|s| {
        s.sieve_checks.insert(id.0.to_string(), check);
    });
    true
}

/// Forgets the account's IMAP sessions and its last ManageSieve probe, in
/// this run and in `settings.json` (a new password, moved settings, a
/// removed account; card p2-36). A probe under way records nothing.
pub async fn forget_sessions(app: &App, id: AccountId) {
    app.imap_pools.remove(id).await;
    // Best effort: what the file keeps is not restored in this run.
    let _ = app.settings.update(|s| {
        s.sieve_checks.remove(&id.0.to_string());
    });
}

/// Gives a claimed probe up if its thread ends without an answer,
/// including by a panic, so later syncs can probe again.
struct ClaimGuard {
    app: std::sync::Arc<App>,
    id: AccountId,
    claim: u64,
}

impl Drop for ClaimGuard {
    fn drop(&mut self) {
        self.app.imap_pools.abandon_sieve(self.id, self.claim);
    }
}

/// Starts the ManageSieve probe of an IMAP account when the last probe is
/// old enough (card p5-08, D71). It runs on a thread of its own, outside
/// the sync lock, so a host that drops packets to port 4190 holds up
/// neither this sync nor another account's (card p2-36); this sync's rules
/// step uses the last probe. When the new answer differs, the rules step
/// runs again. Without the app's managed state (the test harnesses, or the
/// moments before start-up manages it) it probes here.
async fn start_sieve_probe(app: &App, id: AccountId, backend: &mut AccountBackend) {
    if !matches!(backend, AccountBackend::Imap(_)) || !sieve_due(app, id) {
        return;
    }
    let Some(claim) = app
        .imap_pools
        .claim_sieve(id, SystemClock.now_unix_millis())
    else {
        return;
    };
    let shared = app.handle.get().and_then(|handle| {
        use tauri::Manager;
        handle
            .try_state::<std::sync::Arc<App>>()
            .map(|state| (handle.clone(), std::sync::Arc::clone(&state)))
    });
    let Some((handle, shared)) = shared else {
        let known = known_sieve(app, id);
        probe_sieve(app, id, backend, known, claim).await;
        return;
    };
    let guard = ClaimGuard {
        app: shared,
        id,
        claim,
    };
    let spawned = std::thread::Builder::new()
        .name("sieve-probe".into())
        .spawn(move || {
            crate::commands::block_on(probe_in_background(&guard.app, &handle, id, claim));
            drop(guard);
        });
    // A thread that could not start dropped the guard, which gave the
    // claim up.
    let _ = spawned;
}

/// The probe of [`start_sieve_probe`] on a connection of its own.
async fn probe_in_background(app: &App, handle: &tauri::AppHandle, id: AccountId, claim: u64) {
    let known = known_sieve(app, id);
    let was_without = app.imap_pools.sieve_without_rules(id);
    let Ok(mut backend) = connect_account(app, id).await else {
        // The account's own server cannot be reached now (or the account
        // is gone); the claim is given up and the next sync tries again.
        return;
    };
    let Some(probe) = probe_sieve(app, id, &mut backend, known.clone(), claim).await else {
        // The account was removed or moved meanwhile.
        return;
    };
    drop(backend);
    // A definite answer after none, or the other way, changes where the
    // rules run (card p5-14, D82).
    let changed = known.as_ref().is_none_or(|k| {
        k.supports_rules() != probe.supports_rules() || k.extensions != probe.extensions
    }) || was_without != app.imap_pools.sieve_without_rules(id);
    if !changed {
        return;
    }
    // The rules step of the sync that started the probe used the old
    // answer: read the rules again with the new one.
    crate::side_steps::request(
        id,
        crate::side_steps::Steps {
            rules: true,
            ..crate::side_steps::Steps::NONE
        },
    );
    match sync_side(app, id).await {
        Ok(ran) if ran.rules => {
            use tauri::Emitter;
            // The UI reads the rules again on `mail-changed`.
            let _ = handle.emit(crate::push::MAIL_CHANGED, id.0);
        }
        Ok(_) => {}
        Err(e) => crate::logging::warn("sync", &format!("account {}: rules: {e}", id.0)),
    }
}

/// Probes the ManageSieve server of an IMAP account and records the
/// outcome, as [`failed_probe`] decides for a failure. Logs the outcome
/// without host or user. Returns what the account is taken to offer, or
/// `None` when nothing was recorded (no IMAP account, or its sessions
/// were dropped since the claim).
async fn probe_sieve(
    app: &App,
    id: AccountId,
    backend: &mut AccountBackend,
    known: Option<SieveProbe>,
    claim: u64,
) -> Option<SieveProbe> {
    let started = Instant::now();
    let Some(result) = backend.probe_sieve().await else {
        app.imap_pools.abandon_sieve(id, claim);
        return None;
    };
    // Whether the last answer was definite (card p5-14, D82): a passing
    // failure keeps it, as it keeps rules that worked.
    let failures = app.imap_pools.sieve_failures(id);
    let (probe, retry_soon, pending) = match result {
        Ok(probe) => (probe, false, false),
        Err(e) => {
            crate::logging::debug(
                "sync",
                &format!("account {}: sieve probe failed: {:?}", id.0, e.kind()),
            );
            let outcome = failed_probe(e.is_transient() || refused_connection(&e), failures, known);
            if outcome.2
                && let AccountBackend::Imap(b) = backend
            {
                b.set_sieve(outcome.0.clone());
            }
            outcome
        }
    };
    crate::logging::info(
        "sync",
        &format!(
            "account {}: sieve offered={} rules={} in {} ms",
            id.0,
            probe.offered,
            probe.supports_rules(),
            started.elapsed().as_millis()
        ),
    );
    let kept = remember_sieve(app, id, probe.clone(), retry_soon, pending, Some(claim));
    if kept && let AccountBackend::Imap(b) = backend {
        b.set_rules_on_arrival(rules_on_arrival(app, id));
    }
    kept.then_some(probe)
}

/// What a failed ManageSieve probe records: the probe, whether to retry
/// soon, whether it is still no answer. A connection that failed or was
/// refused is no answer the first time: the last answer and so the mode
/// stay, and the probe runs again soon. The second in a row is a definite
/// "no rules". A server that answered without what rules need (STARTTLS,
/// PLAIN, the sign-in) is a definite "no rules" at once (card p5-14, D82).
fn failed_probe(
    connection: bool,
    failures: u32,
    known: Option<SieveProbe>,
) -> (SieveProbe, bool, bool) {
    if connection && failures == 0 {
        (known.unwrap_or_default(), true, true)
    } else {
        (SieveProbe::default(), false, false)
    }
}

#[cfg(test)]
mod failed_probe_tests {
    use super::*;
    use crate::imap_pool::ImapPools;

    fn rules() -> SieveProbe {
        SieveProbe {
            offered: true,
            extensions: vec!["fileinto".into(), "imap4flags".into()],
        }
    }

    /// A server that keeps rules stays in server mode after one failed
    /// connection, and goes to rules on this computer after two in a row.
    #[test]
    fn two_failed_connections_in_a_row_flip_the_mode() {
        let pools = ImapPools::default();
        let id = AccountId(1);
        pools.remember_sieve(id, rules(), false, false, 0, None);
        assert_eq!(pools.sieve_without_rules(id), Some(false));
        let (p, soon, pending) = failed_probe(true, pools.sieve_failures(id), Some(rules()));
        assert!(p.supports_rules() && soon && pending);
        pools.remember_sieve(id, p, soon, pending, 1, None);
        assert_eq!(
            pools.sieve_without_rules(id),
            None,
            "no answer: the mode stays"
        );
        let (p, soon, pending) = failed_probe(true, pools.sieve_failures(id), Some(rules()));
        assert!(!p.supports_rules() && !soon && !pending);
        pools.remember_sieve(id, p, soon, pending, 2, None);
        assert_eq!(pools.sieve_without_rules(id), Some(true));
    }

    /// A new account whose first probe fails has no answer and runs no
    /// rules here; a refused sign-in is a definite "no rules".
    #[test]
    fn a_first_failure_is_no_answer_but_a_refused_sign_in_is() {
        let pools = ImapPools::default();
        let (p, soon, pending) = failed_probe(true, 0, None);
        pools.remember_sieve(AccountId(2), p, soon, pending, 0, None);
        assert_eq!(pools.sieve_without_rules(AccountId(2)), None);
        let (p, soon, pending) = failed_probe(false, 0, Some(rules()));
        pools.remember_sieve(AccountId(3), p, soon, pending, 0, None);
        assert_eq!(pools.sieve_without_rules(AccountId(3)), Some(true));
    }
}

async fn connect_pop3(account: &Account, password: String) -> Result<Pop3Backend, MailError> {
    let address =
        Pop3Address::parse(&account.session_url).map_err(|e| MailError::Protocol(e.to_string()))?;
    let name = (!account.name.contains('@') && !account.name.trim().is_empty())
        .then(|| account.name.clone());
    let settings = Pop3Settings {
        address,
        user: account.username.clone(),
        password,
        name,
    };
    Pop3Account::connect(TcpConnector, settings, OsRandom, SystemClock).await
}

/// Drops the remembered password when the server refused it, so the next
/// attempt reads the Keychain again (the password may have been changed).
async fn forget_if_refused(app: &App, id: AccountId, e: &MailError) {
    if matches!(e, MailError::Authentication) {
        forget_password(app, id).await;
    }
}

/// Drops the remembered password after the server refused it elsewhere,
/// for example when opening the push stream. A linked account's password
/// is its parent's.
pub async fn forget_password(app: &App, id: AccountId) {
    let key = app
        .store
        .account(id)
        .ok()
        .flatten()
        .map_or_else(|| secret_key(id), |a| a.secret_key());
    app.secrets.forget(&key).await;
    app.oauth.tokens.forget(id.0);
}

async fn connect(app: &App, account: &Account) -> Result<AccountBackend, String> {
    connect_with(app, account).await.map_err(|e| e.message)
}

/// Connects to an account for the operation queue.
pub async fn connect_account(app: &App, id: AccountId) -> Result<AccountBackend, ConnectError> {
    let account = account(app, id).map_err(|message| ConnectError {
        message,
        kind: ErrorKind::Other,
        transient: false,
    })?;
    connect_with(app, &account).await
}

fn account(app: &App, id: AccountId) -> Result<Account, String> {
    app.store
        .account(id)
        .map_err(|e| store_error(&e))?
        .ok_or_else(|| "The account no longer exists.".into())
}

// The guard is held across awaits on purpose: this future is driven by
// `block_on` on a blocking thread (see `commands::blocking`), never on the
// async executor, so it cannot stall other tasks.
pub async fn sync(app: &App, id: AccountId) -> Result<SyncReport, String> {
    sync_checked(app, id, true).await.map_err(|f| f.message)
}

/// [`sync`], with the kind of a failure (card ux-05). The mail is always
/// brought up to date; the side steps (identities, automatic replies, rules,
/// templates, quota, fingerprint, sharing, directory, calendars and
/// contacts) all run when `all` is set, and otherwise as
/// `crate::side_steps` schedules them (card p2-35, D79).
pub async fn sync_checked(app: &App, id: AccountId, all: bool) -> Result<SyncReport, Failure> {
    // The tray shows "Syncing…" and accounts refused at sign-in (card
    // ux-107).
    let running = crate::tray::SyncRunning::start();
    let result = sync_checked_inner(app, id, all).await;
    match &result {
        Ok(_) => crate::tray::note_sign_in(id, false),
        Err(f) => crate::tray::note_sign_in(id, f.kind == ErrorKind::Auth),
    }
    drop(running);
    result
}

#[allow(clippy::await_holding_lock)]
async fn sync_checked_inner(app: &App, id: AccountId, all: bool) -> Result<SyncReport, Failure> {
    let _guard = app
        .sync_lock
        .lock()
        .map_err(|_| Failure::other("An earlier sync failed unexpectedly; restart NoMailer."))?;
    let started = Instant::now();
    let account = account(app, id)?;
    if nomailer_backend_dav::is_dav(&account.session_url) {
        // Calendars and contacts alone, when their refresh is due (D83).
        return crate::dav::refresh(app, &account, all).await;
    }
    if !crate::subscription::provides_mail(&account.session_url) {
        // No mail: the calendar alone, when its refresh is due (D59).
        return crate::subscription::refresh(app, &account, false).await;
    }
    let mut backend = connect_with(app, &account).await.map_err(|e| {
        crate::logging::warn("sync", &format!("account {}: {}", id.0, e.message));
        Failure::from(e)
    })?;
    let connected_in = started.elapsed();
    let known = inbox_watch(app, id);
    let report = match sync_account(&mut backend, &app.store, id).await {
        Ok(report) => report,
        Err(e) => {
            if let SyncError::Backend(e) = &e {
                forget_if_refused(app, id, e).await;
            }
            crate::logging::warn("sync", &format!("account {} failed: {e:?}", id.0));
            return Err(sync_failure(&e));
        }
    };
    // The time of the mail part, with the connection, so a slow account
    // shows in the log without debug logging (card p2-36).
    crate::logging::info(
        "sync",
        &format!(
            "account {}: full={} stored={} removed={} in {} ms (connect {} ms)",
            id.0,
            report.full,
            report.stored,
            report.removed,
            started.elapsed().as_millis(),
            connected_in.as_millis()
        ),
    );
    if report.unknown_removed > 0 {
        // Ids the server listed as gone that were never stored (an IMAP
        // `VANISHED` range below what was listed); not removals (D49).
        crate::logging::debug(
            "sync",
            &format!(
                "account {}: {} ids listed as gone were not stored",
                id.0, report.unknown_removed
            ),
        );
    }
    // Rules that run on this computer file new Inbox mail through the
    // queue (card p5-14, D82), before muted conversations and before new
    // mail is announced, so a notification follows the destination.
    let sorted = crate::rules_arrival::run(app, id, &backend, &report);
    // New messages of muted conversations leave the Inbox (card p4-22,
    // D46), through the queue.
    match nomailer_core::mute::apply(&app.store, &SystemClock, id) {
        Ok(a) if a.archived + a.marked_read > 0 => {
            crate::logging::info(
                "sync",
                &format!(
                    "account {}: muted archived={} read={}",
                    id.0, a.archived, a.marked_read
                ),
            );
            app.wake_queue();
        }
        Ok(_) => {}
        Err(e) => crate::logging::warn("sync", &format!("account {}: mute: {e}", id.0)),
    }
    // Snoozed mail whose time has come returns to the Inbox (card ux-56,
    // D61); another device may have changed the times since the last check.
    crate::snooze::wake(app, Some(id));
    // The sync may have stored new snooze or reminder times (card p2-37).
    crate::due::nudge();
    // Keyword changes held through a switch to a moved mailbox (card
    // ux-41), and local mail the user chose to upload once the folders are
    // listed.
    crate::account_settings::apply_held(app, id);
    crate::upload::start_pending(app, id);
    remember_scheduling(app, id, &backend);
    remember_backfill(app, id, &backend);
    remember_modules(app, id, &backend);
    remember_send_later(app, id, &backend);
    remember_delivery_receipts(app, id, &mut backend).await;
    // The side steps, when due (card p2-35, D79). A failed one is asked for
    // again, so the next sync tries it.
    let steps = crate::side_steps::take(id, SystemClock.now_unix_millis(), all);
    let failed = side_steps(app, id, &account, &mut backend, steps).await;
    crate::side_steps::request(id, failed);
    notify::refresh_badge(app);
    crate::logging::debug(
        "timing",
        &format!(
            "account {}: sync in {} ms (full={} stored={} removed={})",
            id.0,
            started.elapsed().as_millis(),
            report.full,
            report.stored,
            report.removed
        ),
    );
    // A first or reset sync lists everything; that is not news.
    if let (false, Some(known)) = (report.full, known) {
        announce_new_mail(app, id, &known);
    }
    if let Some(sorted) = sorted {
        crate::rules_arrival::announce(app, &sorted);
    }
    // The server can be reached: the header backfill may go on (D49).
    crate::backfill::synced(id);
    // Opening the account soon after needs no sync of its own (card p2-34).
    crate::freshness::synced(id);
    Ok(report)
}

/// Runs `steps` of an account sync on a connected backend (card p2-35,
/// D79); returns the steps that failed. Each failure is logged or ignored as
/// before: the mail is in, and a missing identity list only delays sending.
async fn side_steps(
    app: &App,
    id: AccountId,
    account: &Account,
    backend: &mut AccountBackend,
    steps: crate::side_steps::Steps,
) -> crate::side_steps::Steps {
    use crate::side_steps::Steps;
    let mut failed = Steps::NONE;
    if steps.identities
        && queue::sync_identities(backend, &app.store, id)
            .await
            .is_err()
    {
        failed.identities = true;
    }
    if steps.auto_replies
        && queue::sync_auto_replies(backend, &app.store, id)
            .await
            .is_err()
    {
        failed.auto_replies = true;
    }
    if steps.rules {
        // An IMAP account's ManageSieve server is checked again when that
        // is due (card p5-08), beside the sync (card p2-36).
        start_sieve_probe(app, id, backend).await;
    }
    // A POP3 allowance to read the quota is used up by the read below,
    // so it reads the quota whichever step opened it (QA, card p2-35).
    let mut read_quota = steps.quota;
    if steps.rules || steps.quota {
        // A POP3 account reads the server's filters at most as often as an
        // IMAP account probes ManageSieve (card p6-02, D73); in between the
        // stored answer stands. The same throttle covers the POP3 quota,
        // which dials the IMAP ports of the host (card p5-10, D76).
        // The time of the last read is kept across app runs (card p2-36).
        let reading = sieve_due(app, id) && backend.allow_sieve_read();
        if reading {
            backend.allow_quota_read();
            read_quota = true;
        }
        if steps.rules
            && queue::sync_rules(backend, &app.store, &SystemClock, id)
                .await
                .is_err()
        {
            failed.rules = true;
        }
        if reading {
            remember_sieve(app, id, SieveProbe::default(), false, false, None);
        }
    }
    // Templates and quick text (card ux-57).
    if steps.templates
        && nomailer_core::templates::sync(backend, &app.store, id)
            .await
            .is_err()
    {
        failed.templates = true;
    }
    // The mailbox quota (card p4-15); a failed read keeps the stored one.
    if read_quota
        && nomailer_core::sync::refresh_quota(backend, &app.store, id)
            .await
            .is_err()
    {
        failed.quota = true;
    }
    // The server fingerprint for the same-mailbox check of card ux-41
    // (D51); a failed read keeps the stored one.
    if steps.fingerprint
        && !account.is_linked()
        && let Err(e) =
            nomailer_core::account_change::remember_fingerprint(backend, &app.store, id).await
    {
        crate::logging::debug(
            "sync",
            &format!("account {}: fingerprint: {:?}", id.0, e.kind()),
        );
        failed.fingerprint = true;
    }
    if steps.sharing {
        // Accounts others share with the user, and the names of the people
        // the user shares with (cards p4-16, p4-17).
        let linked_before = linked_ids(app, id);
        if let Err(e) = nomailer_core::share::refresh_sharing(backend, &app.store, id).await {
            crate::logging::warn("sync", &format!("account {}: sharing: {e}", id.0));
            failed.sharing = true;
        }
        // The organization's directory (card p4-21), at most every 12
        // hours; a failure keeps the stored listing.
        use nomailer_core::shell::Clock;
        if let Err(e) = nomailer_core::directory::refresh(
            backend,
            &app.store,
            id,
            SystemClock.now_unix_millis(),
            false,
        )
        .await
        {
            crate::logging::warn("sync", &format!("account {}: directory: {e}", id.0));
            failed.sharing = true;
        }
        if linked_ids(app, id) != linked_before {
            crate::logging::info(
                "sync",
                &format!("account {}: shared accounts changed", id.0),
            );
            app.note_linked_changed();
        }
    }
    // Calendars and contacts (P3); a failure is logged.
    {
        use nomailer_core::backend::pim::PimKind;
        use nomailer_core::pim::sync::sync_kind;
        for (wanted, kind) in [
            (steps.calendars, PimKind::Calendar),
            (steps.contacts, PimKind::Contacts),
        ] {
            if wanted && let Err(e) = sync_kind(backend, &app.store, id, kind).await {
                crate::logging::warn("sync", &format!("account {}: {kind:?}: {e}", id.0));
                match kind {
                    PimKind::Calendar => failed.calendars = true,
                    PimKind::Contacts => failed.contacts = true,
                }
            }
        }
    }
    failed
}

/// Runs only the side steps that are due for an account, without its mail:
/// push named nothing but calendars, contacts or account settings (cards
/// p4-10, p2-35). Returns the steps that ran.
///
/// # Errors
///
/// The connection's failure, as a message to log; the steps are asked for
/// again.
#[allow(clippy::await_holding_lock)]
pub async fn sync_side(app: &App, id: AccountId) -> Result<crate::side_steps::Steps, String> {
    // Held across awaits for the reason given at `sync`.
    let _guard = app
        .sync_lock
        .lock()
        .map_err(|_| "an earlier sync failed unexpectedly".to_owned())?;
    let account = account(app, id)?;
    let steps = crate::side_steps::take(id, SystemClock.now_unix_millis(), false);
    if steps.is_empty() {
        return Ok(steps);
    }
    let mut backend = match connect_with(app, &account).await {
        Ok(b) => b,
        Err(e) => {
            crate::side_steps::request(id, steps);
            return Err(e.message);
        }
    };
    let failed = side_steps(app, id, &account, &mut backend, steps).await;
    crate::side_steps::request(id, failed);
    notify::refresh_badge(app);
    Ok(steps)
}

/// Refreshes a calendar subscription now (Refresh now, a new or changed
/// address; card l-01), waiting for a running sync.
///
/// # Errors
///
/// As [`crate::subscription::refresh`].
#[allow(clippy::await_holding_lock)]
pub async fn refresh_subscription(app: &App, id: AccountId) -> Result<SyncReport, Failure> {
    let _guard = app
        .sync_lock
        .lock()
        .map_err(|_| Failure::other("An earlier sync failed unexpectedly; restart NoMailer."))?;
    let account = account(app, id)?;
    if nomailer_backend_dav::is_dav(&account.session_url) {
        return crate::dav::refresh(app, &account, true).await;
    }
    if crate::subscription::provides_mail(&account.session_url) {
        return Err(Failure::other(
            "This account is not a calendar subscription.",
        ));
    }
    crate::subscription::refresh(app, &account, true).await
}

/// The linked accounts of `parent`, for noticing a change.
fn linked_ids(app: &App, parent: AccountId) -> Vec<AccountId> {
    app.store
        .accounts()
        .unwrap_or_default()
        .into_iter()
        .filter(|a| a.parent == Some(parent))
        .map(|a| a.id)
        .collect()
}

/// Records whether the account's backend lists every id of a folder, so
/// the UI shows the backfill's progress instead of Load older (D49,
/// invariant 5: the UI asks the capability).
fn remember_backfill(app: &App, id: AccountId, backend: &AccountBackend) {
    use nomailer_core::backend::mail::MailBackend;
    let caps = backend.capabilities();
    let can = caps.list_ids && !backend.downloads_mail();
    let search = caps.server_search;
    let known = app.settings.get();
    if known.backfill_accounts.contains(&id.0) == can
        && known.server_search_accounts.contains(&id.0) == search
    {
        return;
    }
    let _ = app.settings.update(|s| {
        s.backfill_accounts.retain(|a| *a != id.0);
        if can {
            s.backfill_accounts.push(id.0);
        }
        s.server_search_accounts.retain(|a| *a != id.0);
        if search {
            s.server_search_accounts.push(id.0);
        }
    });
}

/// Whether the UI shows the backfill's progress for the account's folders.
pub fn backfills(app: &App, id: AccountId) -> bool {
    app.settings.get().backfill_accounts.contains(&id.0)
}

/// Records whether the account's server sends meeting invitations, or its
/// invitations go out as mail (card p5-15), for the event editor
/// (invariant 5: the UI asks the capability).
pub(crate) fn remember_scheduling(app: &App, id: AccountId, backend: &AccountBackend) {
    use nomailer_core::backend::pim::{PimBackend, PimKind};
    let caps = backend.pim_capabilities(PimKind::Calendar);
    let can = caps.as_ref().is_some_and(|c| c.server_scheduling);
    let mail = caps.as_ref().is_some_and(|c| c.imip_scheduling);
    let replies = caps.as_ref().is_some_and(|c| c.server_replies);
    let settings = app.settings.get();
    if settings.scheduling_accounts.contains(&id.0) == can
        && settings.imip_accounts.contains(&id.0) == mail
        && settings.server_reply_accounts.contains(&id.0) == replies
    {
        return;
    }
    let _ = app.settings.update(|s| {
        s.scheduling_accounts.retain(|a| *a != id.0);
        s.imip_accounts.retain(|a| *a != id.0);
        s.server_reply_accounts.retain(|a| *a != id.0);
        if can {
            s.scheduling_accounts.push(id.0);
        }
        if mail {
            s.imip_accounts.push(id.0);
        }
        if replies {
            s.server_reply_accounts.push(id.0);
        }
    });
}

/// Records whether the account's server offers calendars and contacts, so
/// the module rail hides what a mail-only account lacks (invariant 5: the
/// capability, not the protocol).
fn remember_modules(app: &App, id: AccountId, backend: &AccountBackend) {
    use nomailer_core::backend::pim::{PimBackend, PimKind};
    let lacks = |kind| backend.pim_capabilities(kind).is_none();
    let (calendar, contacts) = (lacks(PimKind::Calendar), lacks(PimKind::Contacts));
    let settings = app.settings.get();
    if settings.no_calendar_accounts.contains(&id.0) == calendar
        && settings.no_contacts_accounts.contains(&id.0) == contacts
    {
        return;
    }
    let _ = app.settings.update(|s| {
        for (list, lacking) in [
            (&mut s.no_calendar_accounts, calendar),
            (&mut s.no_contacts_accounts, contacts),
        ] {
            list.retain(|a| *a != id.0);
            if lacking {
                list.push(id.0);
            }
        }
    });
}

/// Records the longest delay the account's server accepts for sending
/// later, so the composer can offer it while offline (card p4-13).
fn remember_send_later(app: &App, id: AccountId, backend: &AccountBackend) {
    remember_attachment_limit(app, id, backend.attachment_limit());
    let limit = backend.delayed_send_limit();
    let key = id.0.to_string();
    if app.settings.get().delayed_send_limits.get(&key).copied() == limit {
        return;
    }
    let _ = app.settings.update(|s| match limit {
        Some(max) => {
            s.delayed_send_limits.insert(key, max);
        }
        None => {
            s.delayed_send_limits.remove(&key);
        }
    });
}

/// Records whether the account's server returns delivery receipts, so the
/// composer can offer the option while offline (card p4-14).
async fn remember_delivery_receipts(app: &App, id: AccountId, backend: &mut AccountBackend) {
    let key = id.0.to_string();
    let known = app.settings.get().delivery_receipts.get(&key).copied();
    let Some(offered) = backend.delivery_receipts_support(known).await else {
        return;
    };
    if known == Some(offered) {
        return;
    }
    let _ = app.settings.update(|s| {
        s.delivery_receipts.insert(key, offered);
    });
}

/// Records the most attachment bytes the account's server accepts, so
/// attaching can refuse a file that does not fit while offline (card p4-20).
pub fn remember_attachment_limit(app: &App, id: AccountId, limit: Option<u64>) {
    let key = id.0.to_string();
    if app.settings.get().attachment_limits.get(&key).copied() == limit {
        return;
    }
    let _ = app.settings.update(|s| match limit {
        Some(max) => {
            s.attachment_limits.insert(key, max);
        }
        None => {
            s.attachment_limits.remove(&key);
        }
    });
}

/// The most attachment bytes a draft's account allows: what its server
/// stated, else the core's default.
pub fn attachment_limit_of(app: &App, draft: DraftId) -> usize {
    match app.store.draft(draft).ok().flatten().map(|d| d.account) {
        Some(account) => attachment_limit_for(app, account),
        None => queue::MAX_ATTACHMENT_BYTES,
    }
}

/// The attachment limit of drafts of `account`.
pub fn attachment_limit_for(app: &App, account: AccountId) -> usize {
    app.settings
        .get()
        .attachment_limits
        .get(&account.0.to_string())
        .copied()
        .and_then(|l| usize::try_from(l).ok())
        .unwrap_or(queue::MAX_ATTACHMENT_BYTES)
}

/// The attachment limit the account's server stated, as remembered after
/// the last sync (card p4-20); bounds event attachments too (card p4-22).
pub fn max_upload(app: &App, id: AccountId) -> Option<u64> {
    app.settings
        .get()
        .attachment_limits
        .get(&id.0.to_string())
        .copied()
}

/// Whether the account's server offers calendars and contacts, as the last
/// sync found; `true` before the first sync.
pub fn modules_of(app: &App, id: AccountId) -> (bool, bool) {
    let settings = app.settings.get();
    (
        !settings.no_calendar_accounts.contains(&id.0),
        !settings.no_contacts_accounts.contains(&id.0),
    )
}

/// The capability groups an account provides: mail, calendars, contacts
/// (D59). Calendars and contacts as the last sync found them (unknown counts
/// as offered); mail from the stored server address, so an account without
/// mail never shows in the Mail module, not even before its first sync.
pub fn groups_of(app: &App, account: &Account) -> (bool, bool, bool) {
    if let Some(dav) = nomailer_backend_dav::DavAddress::parse(&account.session_url) {
        return (false, dav.cal.is_some(), dav.card.is_some());
    }
    if !crate::subscription::provides_mail(&account.session_url) {
        return (false, true, false);
    }
    let (calendar, contacts) = modules_of(app, account.id);
    (true, calendar, contacts)
}

/// The accounts that provide mail (D59), for the paths that only concern
/// mail: the header backfill and body prefetch, notifications and the Dock
/// badge.
pub fn mail_accounts(accounts: Vec<Account>) -> Vec<Account> {
    accounts
        .into_iter()
        .filter(|a| crate::subscription::provides_mail(&a.session_url))
        .collect()
}

/// Whether an account provides mail (D59); every mail path skips one that
/// does not.
pub fn has_mail(app: &App, id: AccountId) -> bool {
    app.store
        .account(id)
        .ok()
        .flatten()
        .is_none_or(|a| crate::subscription::provides_mail(&a.session_url))
}

/// Whether the account's server sends meeting invitations, as the last sync
/// found.
pub fn can_schedule(app: &App, id: AccountId) -> bool {
    app.settings.get().scheduling_accounts.contains(&id.0)
}

/// Whether the account's invitations go out as mail through its paired mail
/// account (card p5-15, D83), as the last sync found.
pub fn schedules_by_mail(app: &App, id: AccountId) -> bool {
    app.settings.get().imip_accounts.contains(&id.0)
}

/// Whether the account's server sends the user's replies to invitations
/// itself, as the last sync found.
pub fn replies_by_server(app: &App, id: AccountId) -> bool {
    app.settings.get().server_reply_accounts.contains(&id.0)
}

/// Free/busy of `addresses` from the server (a read on a user action, like
/// server search). Every address is not available when the account cannot
/// be reached.
#[allow(clippy::await_holding_lock)]
pub async fn availability(
    app: &App,
    id: AccountId,
    addresses: &[String],
    own: &[String],
    from: i64,
    until: i64,
) -> Vec<nomailer_core::backend::pim::Availability> {
    use nomailer_core::backend::pim::{Availability, PimBackend};
    let none = || vec![Availability::NotAvailable; addresses.len()];
    let Ok(account) = account(app, id) else {
        return none();
    };
    let Ok(mut backend) = connect(app, &account).await else {
        return none();
    };
    backend
        .availability(addresses, own, from, until)
        .await
        .unwrap_or_else(|e| {
            crate::logging::warn("calendar", &format!("free/busy lookup failed: {e:?}"));
            none()
        })
}

/// The folders of an account that raise a notification: the ones the user
/// chose in Settings (only those that still exist), or the Inbox alone when
/// nothing was chosen.
pub fn watched_mailboxes(
    settings: &crate::config::Stored,
    id: AccountId,
    mailboxes: &[nomailer_core::model::Mailbox],
) -> Vec<MailboxId> {
    match settings.notify_mailboxes.get(&id.0.to_string()) {
        Some(chosen) => mailboxes
            .iter()
            .filter(|m| chosen.contains(&m.id.0))
            .map(|m| m.id)
            .collect(),
        None => mailboxes
            .iter()
            .filter(|m| m.role == Some(MailboxRole::Inbox))
            .map(|m| m.id)
            .collect(),
    }
}

fn watched_of(app: &App, id: AccountId) -> Vec<MailboxId> {
    app.store
        .mailboxes(id)
        .map(|m| watched_mailboxes(&app.settings.get(), id, &m))
        .unwrap_or_default()
}

/// The newest messages already stored in the watched folders, or `None`
/// when there is no such folder yet or the store cannot be read.
fn inbox_watch(app: &App, id: AccountId) -> Option<HashSet<EmailId>> {
    watch_of(&app.store, &watched_of(app, id))
}

/// The newest [`notify::WATCH`] messages of each folder, taken before a
/// sync; what is new after it is announced. Taken around syncs only, never
/// around backfill pages, so mail the header backfill stored between two
/// syncs is already known when the next one starts (D49).
fn watch_of(store: &impl Store, folders: &[MailboxId]) -> Option<HashSet<EmailId>> {
    if folders.is_empty() {
        return None;
    }
    let mut known = HashSet::new();
    for folder in folders {
        let rows = store
            .emails_in_mailbox(
                *folder,
                nomailer_core::model::ListSort::default(),
                0,
                notify::WATCH,
            )
            .ok()?;
        known.extend(rows.into_iter().map(|e| e.id));
    }
    Some(known)
}

fn announce_new_mail(app: &App, id: AccountId, known: &HashSet<EmailId>) {
    if !app.settings.notifications() {
        return;
    }
    let Some(handle) = app.handle.get() else {
        return;
    };
    let mut rows = Vec::new();
    for folder in watched_of(app, id) {
        let Ok(more) = app.store.emails_in_mailbox(
            folder,
            nomailer_core::model::ListSort::default(),
            0,
            notify::WATCH,
        ) else {
            return;
        };
        rows.extend(more.into_iter().map(|e| (folder, e)));
    }
    rows.sort_by_key(|(_, e)| std::cmp::Reverse(e.received_at));
    let shown = notify::plan(id, &notify::fresh_in(known, &rows));
    notify::show(handle, &shown);
}

/// Returns a message for the reading pane, fetching its body on first open.
/// The commands use [`load_message_shown`]; the opt-in server tests use this.
#[cfg(test)]
pub async fn load_message(
    app: &App,
    email: EmailId,
    show_now: bool,
) -> Result<RenderedMessage, String> {
    Ok(load_message_shown(app, email, show_now, false)
        .await?
        .message)
}

/// A rendered message with the decision taken for its remote images.
pub struct Shown {
    pub message: RenderedMessage,
    pub images: crate::config::ImageDecision,
    /// Whether trusting the sender or its domain would change the decision's
    /// ground: not for the user's own reply or forward (D116).
    pub trust: bool,
}

/// Like [`load_message`], with the remote-image decision. With `text_links`,
/// addresses written as plain text become links (card ux-140).
pub async fn load_message_shown(
    app: &App,
    email: EmailId,
    show_now: bool,
    text_links: bool,
) -> Result<Shown, String> {
    if let Some(raw) = app.store.raw_body(email).map_err(|e| store_error(&e))? {
        opened(app, email);
        return render_for(app, email, &raw, show_now, text_links);
    }
    let locator = app
        .store
        .email_locator(email)
        .map_err(|e| store_error(&e))?
        .ok_or("The message no longer exists.")?;
    let started = Instant::now();
    let account = account(app, locator.account)?;
    let mut backend = connect(app, &account).await?;
    let raw = raw_message(
        &mut backend,
        &app.store,
        email,
        crate::platform::unix_seconds(),
    )
    .await
    .map_err(|e| sync_error(&e))?;
    crate::logging::debug(
        "timing",
        &format!(
            "account {}: body fetched in {} ms",
            account.id.0,
            started.elapsed().as_millis()
        ),
    );
    opened(app, email);
    render_for(app, email, &raw, show_now, text_links)
}

/// Records that the reader opened a message, for the eviction order of the
/// body cache (D49). Best effort: a failure only affects which body is
/// evicted first.
fn opened(app: &App, email: EmailId) {
    let _ = app
        .store
        .set_body_opened(email, crate::platform::unix_seconds());
}

/// Logs out IMAP sessions that waited too long; called by the queue
/// runner, which wakes at least once a minute.
pub async fn close_idle_connections(app: &App) {
    let closed = app.imap_pools.close_idle().await;
    if closed > 0 {
        crate::logging::debug("timing", &format!("closed {closed} idle IMAP sessions"));
    }
}

/// Renders a message under the user's remote-image policy (Settings,
/// Privacy; card ux-45, D52). Images stay blocked unless the policy, the
/// trust list, the message's folder or the reader's choice says otherwise,
/// and never load in Junk. The reader's choice ("Show images", `show_now`)
/// is remembered in the store, so the message opens with its images from
/// then on.
fn render_for(
    app: &App,
    email: EmailId,
    raw: &[u8],
    show_now: bool,
    text_links: bool,
) -> Result<Shown, String> {
    render_remembered(
        &app.store,
        &app.settings.get(),
        email,
        raw,
        show_now,
        text_links,
    )
}

pub(crate) fn render_remembered(
    store: &impl Store,
    settings: &crate::config::Stored,
    email: EmailId,
    raw: &[u8],
    show_now: bool,
    text_links: bool,
) -> Result<Shown, String> {
    if show_now {
        store.show_images(email).map_err(|e| store_error(&e))?;
    }
    let shown = show_now || store.images_shown(email).map_err(|e| store_error(&e))?;
    let place = placement(store, email).map_err(|e| store_error(&e))?;
    let own = own_decision(
        store,
        settings,
        email,
        Some(raw),
        place,
        shown,
        &mut HashSet::new(),
    )
    .map_err(|e| store_error(&e))?;
    let mut shown = match own {
        Some(images) => render_decided(raw, place, text_links, |_| images),
        None => render_under(settings, raw, place, shown, text_links),
    };
    // The copy's sender is the user: trusting that address would change
    // nothing here, so only Show images is offered.
    shown.trust = own.is_none();
    if shown.message.unsubscribe.is_some() && !may_unsubscribe(store, email)? {
        shown.message.unsubscribe = None;
    }
    Ok(shown)
}

/// Whether Unsubscribe may be offered for a stored email (card ux-59):
/// not junk, not in Deleted Items, not in a linked account.
pub(crate) fn may_unsubscribe(store: &impl Store, email: EmailId) -> Result<bool, String> {
    nomailer_core::unsubscribe::may_offer_stored(store, email).map_err(|e| store_error(&e))
}

/// Whether a stored email is in Junk, or in Sent or Drafts, by the roles of
/// the mailboxes it is in (never by its `From`, which anyone can forge).
fn placement(
    store: &impl Store,
    email: EmailId,
) -> Result<crate::config::Placement, nomailer_core::shell::persistence::StoreError> {
    let Some(locator) = store.email_locator(email)? else {
        return Ok(crate::config::Placement::default());
    };
    let ids = store.email_mailboxes(email)?;
    let mut place = crate::config::Placement::default();
    for m in store.mailboxes(locator.account)? {
        if !ids.contains(&m.remote_id) {
            continue;
        }
        match m.role {
            Some(MailboxRole::Junk) => place.junk = true,
            Some(MailboxRole::Sent | MailboxRole::Drafts) => place.own = true,
            _ => {}
        }
    }
    Ok(place)
}

/// Where a message is, as far as links are concerned (cards ux-101, ux-142).
pub(crate) fn link_placement(
    app: &App,
    email: EmailId,
) -> Result<nomailer_core::links::Placement, String> {
    let place = placement(&app.store, email).map_err(|e| store_error(&e))?;
    Ok(nomailer_core::links::Placement {
        junk: place.junk,
        own: place.own,
    })
}

/// Whether the composer may load the remote pictures of a draft's original
/// (card ux-134, D115): the decision of D52 for the message the draft
/// answers or forwards, taken again every time the draft is opened. False
/// when the draft records no original or it is no longer stored.
pub(crate) fn draft_pictures_allowed(
    store: &impl Store,
    settings: &crate::config::Stored,
    draft: &nomailer_core::model::Draft,
) -> Result<bool, nomailer_core::shell::persistence::StoreError> {
    let Some(source) = &draft.source else {
        return Ok(false);
    };
    let Some(email) = store.email_by_remote(draft.account, &source.email)? else {
        return Ok(false);
    };
    Ok(
        stored_decision(store, settings, email, &mut HashSet::new())?
            == crate::config::ImageDecision::Allowed,
    )
}

/// The decision for a message in Sent or Drafts (D116). It may carry the
/// remote pictures of a message it answers or forwards, so under `ask` they
/// load on their own only when that message is named without doubt, stored,
/// and allowed itself; else after Show images on this copy (`show_now`).
/// `always` holds here too, except for an original known to be in Junk.
/// `None` for a message in another folder, which D52 decides. `raw` is the
/// message when the caller holds it; `seen` ends a circle.
fn own_decision(
    store: &impl Store,
    settings: &crate::config::Stored,
    email: EmailId,
    raw: Option<&[u8]>,
    place: crate::config::Placement,
    show_now: bool,
    seen: &mut HashSet<EmailId>,
) -> Result<Option<crate::config::ImageDecision>, nomailer_core::shell::persistence::StoreError> {
    use crate::config::{ImageDecision, RemoteImages};
    if place.junk || !place.own {
        return Ok(None);
    }
    // What holds while nothing is known about the original.
    let unknown = match settings.remote_images {
        RemoteImages::Block => return Ok(Some(ImageDecision::Blocked)),
        _ if show_now => return Ok(Some(ImageDecision::Allowed)),
        RemoteImages::Always => ImageDecision::Allowed,
        RemoteImages::Ask => ImageDecision::Blocked,
    };
    let stored = match raw {
        Some(_) => None,
        None => store.raw_body(email)?,
    };
    let originals = raw
        .or(stored.as_deref())
        .and_then(nomailer_core::message::answered);
    let (Some(originals), Some(locator), true) =
        (originals, store.email_locator(email)?, seen.insert(email))
    else {
        return Ok(Some(unknown));
    };
    let mut decision = ImageDecision::Allowed;
    for id in originals {
        let lookup = nomailer_core::shell::persistence::ThreadingLookup {
            ids: vec![id.clone()],
            ..Default::default()
        };
        let mut found = false;
        for row in store.threading_rows(locator.account, &lookup)? {
            // The rows also hold the messages that refer to this one.
            if row.message_id.as_ref() != Some(&id) {
                continue;
            }
            // Anyone can repeat a `Message-ID`: every copy must allow it.
            if stored_decision(store, settings, row.email, seen)? != ImageDecision::Allowed {
                return Ok(Some(ImageDecision::Blocked));
            }
            found = true;
        }
        if !found {
            decision = unknown;
        }
    }
    Ok(Some(decision))
}

/// The remote-image decision for a stored message, as the reading pane
/// would take it now. Blocked when it is not stored.
fn stored_decision(
    store: &impl Store,
    settings: &crate::config::Stored,
    email: EmailId,
    seen: &mut HashSet<EmailId>,
) -> Result<crate::config::ImageDecision, nomailer_core::shell::persistence::StoreError> {
    let Some(message) = store.email(email)? else {
        return Ok(crate::config::ImageDecision::Blocked);
    };
    let place = placement(store, email)?;
    let shown = store.images_shown(email)?;
    if let Some(own) = own_decision(store, settings, email, None, place, shown, seen)? {
        return Ok(own);
    }
    Ok(crate::config::decide_images(
        settings,
        message.from.first().map(|a| a.email.as_str()),
        place,
        shown,
    ))
}

/// Renders `raw` under the settings for a message at `place`.
pub(crate) fn render_under(
    settings: &crate::config::Stored,
    raw: &[u8],
    place: crate::config::Placement,
    show_now: bool,
    text_links: bool,
) -> Shown {
    render_decided(raw, place, text_links, |sender| {
        crate::config::decide_images(settings, sender, place, show_now)
    })
}

/// Renders `raw`, with its images when `decide`, given the sender, allows
/// them, and with addresses in its text as links when `text_links` is set.
fn render_decided(
    raw: &[u8],
    place: crate::config::Placement,
    text_links: bool,
    decide: impl FnOnce(Option<&str>) -> crate::config::ImageDecision,
) -> Shown {
    use crate::config::ImageDecision;
    // Links ask first in Junk, and a differing link text does not in Sent
    // or Drafts (card ux-101, D97).
    let links = nomailer_core::links::Placement {
        junk: place.junk,
        own: place.own,
    };
    let render = |allow_images| {
        render_as(
            raw,
            RenderOptions {
                allow_images,
                place: links,
                text_links,
            },
        )
    };
    let blocked = render(false);
    let images = decide(blocked.from.first().map(|a| a.email.as_str()));
    // A message without remote references needs no second pass.
    let message = if images == ImageDecision::Allowed && blocked.blocked_remote > 0 {
        render(true)
    } else {
        blocked
    };
    Shown {
        message,
        images,
        trust: true,
    }
}

/// The raw message of a stored email, fetched on first use.
pub async fn raw(app: &App, email: EmailId) -> Result<Vec<u8>, String> {
    if let Some(raw) = app.store.raw_body(email).map_err(|e| store_error(&e))? {
        return Ok(raw);
    }
    let locator = app
        .store
        .email_locator(email)
        .map_err(|e| store_error(&e))?
        .ok_or("The message no longer exists.")?;
    let account = account(app, locator.account)?;
    let mut backend = connect(app, &account).await?;
    raw_message(
        &mut backend,
        &app.store,
        email,
        crate::platform::unix_seconds(),
    )
    .await
    .map_err(|e| sync_error(&e))
}

/// The bytes of an event attachment (card p4-22): from the store, or
/// downloaded from the account's server and kept.
pub async fn event_attachment(
    app: &App,
    account_id: AccountId,
    attachment: &nomailer_core::pim::attach::EventAttachment,
) -> Result<Vec<u8>, String> {
    use nomailer_core::shell::Clock;
    if let Some(data) = nomailer_core::pim::attach::stored_data(&app.store, account_id, attachment)
        .map_err(|e| store_error(&e))?
    {
        return Ok(data);
    }
    let account = account(app, account_id)?;
    let mut backend = connect(app, &account).await?;
    nomailer_core::pim::attach::download(
        &mut backend,
        &app.store,
        account_id,
        attachment,
        SystemClock.now_unix_millis(),
    )
    .await
    .map_err(|e| match e {
        MailError::NotFound => "The attachment is no longer on the server.".to_owned(),
        e => nomailer_core::pim::ops::describe(&e),
    })
}

/// Creates a reply or forward draft, fetching the original if needed.
pub async fn create_reply(
    app: &App,
    email: EmailId,
    mode: ReplyMode,
) -> Result<queue::ReplyCreated, String> {
    // The body is fetched through the usual path when it is not stored, so a
    // forward can carry the original's attachments for every kind of account.
    let raw = raw(app, email).await?;
    queue::create_reply_within(
        &app.store,
        &OsRandom,
        &SystemClock,
        email,
        &raw,
        mode,
        |account| attachment_limit_for(app, account),
    )
    .map_err(|e| queue_error(&e))
}

// See `sync` for why the guard is held across awaits.
/// Asks the server for emails matching `text` and returns them as stored.
#[allow(clippy::await_holding_lock)]
pub async fn search_server(
    app: &App,
    id: AccountId,
    text: &str,
    filters: &SearchFilters,
) -> Result<Vec<EmailListItem>, String> {
    let _guard = app
        .sync_lock
        .lock()
        .map_err(|_| "An earlier sync failed unexpectedly; restart NoMailer.".to_owned())?;
    let account = account(app, id)?;
    let mut backend = connect(app, &account).await?;
    search::server(&mut backend, &app.store, id, text, filters)
        .await
        .map_err(|e| sync_error(&e))
}

/// Stores the next older page of a mailbox.
#[allow(clippy::await_holding_lock)]
pub async fn older(app: &App, mailbox: MailboxId) -> Result<(usize, bool), String> {
    let _guard = app
        .sync_lock
        .lock()
        .map_err(|_| "An earlier sync failed unexpectedly; restart NoMailer.".to_owned())?;
    let stored = app
        .store
        .mailbox(mailbox)
        .map_err(|e| store_error(&e))?
        .ok_or("The folder no longer exists.")?;
    let account = account(app, stored.account)?;
    let mut backend = connect(app, &account).await?;
    load_older(&mut backend, &app.store, mailbox)
        .await
        .map_err(|e| sync_error(&e))
}

/// Makes the account's waiting operations due now, after a successful sync
/// showed that the server can be reached.
pub fn wake_account(app: &App, id: AccountId) {
    let _ = app.store.wake_operations(id, SystemClock.now_unix_millis());
    app.wake_queue();
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use nomailer_core::shell::secrets::SecretError;

    use super::*;

    /// Mail the header backfill stores between two syncs is old mail: the
    /// next sync's watch, taken before it, already holds it, so only the
    /// sync's own new message is announced (D49).
    #[test]
    fn backfilled_mail_is_not_announced() {
        use nomailer_core::backend::mail::{
            EmailSummary, MailboxRole, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
        };
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&nomailer_core::model::NewAccount {
                name: "a@example.test".into(),
                session_url: "https://example.test/jmap".into(),
                username: "a@example.test".into(),
            })
            .unwrap();
        store
            .replace_mailboxes(
                account,
                &[RemoteMailbox {
                    id: RemoteMailboxId("in".into()),
                    name: "Inbox".into(),
                    parent: None,
                    role: Some(MailboxRole::Inbox),
                    can_hold_emails: true,
                    total_emails: None,
                    unread_emails: None,
                    access: None,
                }],
            )
            .unwrap();
        let inbox = store.mailboxes(account).unwrap()[0].id;
        let unread = |id: &str, at: i64| EmailSummary {
            importance: Default::default(),
            cc: Vec::new(),
            id: RemoteEmailId(id.into()),
            mailboxes: vec![RemoteMailboxId("in".into())],
            message_id: None,
            thread_id: None,
            references: Vec::new(),
            subject: Some(id.into()),
            from: Vec::new(),
            to: Vec::new(),
            received_at: Some(at),
            keywords: std::collections::BTreeSet::new(),
            size: 1,
            preview: None,
            has_attachment: false,
        };
        // The first sync stored one message; the backfill then stores
        // older unread ones, with no watch around its pages.
        store
            .upsert_emails(account, &[unread("first", 1000)])
            .unwrap();
        let backfilled: Vec<_> = (0..10).map(|i| unread(&format!("old{i}"), i)).collect();
        store.upsert_emails(account, &backfilled).unwrap();
        // The next sync brings one new message.
        let known = watch_of(&store, &[inbox]).unwrap();
        store
            .upsert_emails(account, &[unread("new", 2000)])
            .unwrap();
        let after = store
            .emails_in_mailbox(
                inbox,
                nomailer_core::model::ListSort::default(),
                0,
                notify::WATCH,
            )
            .unwrap();
        let fresh: Vec<_> = notify::fresh(&known, &after)
            .into_iter()
            .map(|e| e.subject.clone().unwrap_or_default())
            .collect();
        assert_eq!(fresh, ["new"]);
    }

    /// "Show images" on one message stays in effect when it is opened again,
    /// and only for that message.
    /// D52: Junk never loads remote images, by the role of the mailbox the
    /// email is in; Sent and Drafts follow D116.
    #[test]
    fn the_folder_of_a_message_decides_its_images() {
        use crate::config::ImageDecision;
        let store = SqliteStore::open_in_memory().unwrap();
        let (account, _) = two_accounts(&store);
        use nomailer_core::backend::mail::{RemoteMailbox, RemoteMailboxId};
        let mailbox = |id: &str, role| RemoteMailbox {
            id: RemoteMailboxId(id.into()),
            name: id.into(),
            parent: None,
            role: Some(role),
            can_hold_emails: true,
            total_emails: None,
            unread_emails: None,
            access: None,
        };
        store
            .replace_mailboxes(
                account,
                &[
                    mailbox("in", MailboxRole::Inbox),
                    mailbox("junk", MailboxRole::Junk),
                    mailbox("sent", MailboxRole::Sent),
                    mailbox("drafts", MailboxRole::Drafts),
                ],
            )
            .unwrap();
        let summary = |id: &str, mailbox: &str| nomailer_core::backend::mail::EmailSummary {
            importance: Default::default(),
            cc: Vec::new(),
            id: nomailer_core::backend::mail::RemoteEmailId(id.into()),
            mailboxes: vec![RemoteMailboxId(mailbox.into())],
            message_id: None,
            thread_id: None,
            references: Vec::new(),
            subject: None,
            from: vec![nomailer_core::backend::mail::EmailAddress {
                name: None,
                email: "news@shop.example.test".into(),
            }],
            to: Vec::new(),
            received_at: Some(1),
            keywords: Default::default(),
            size: 1,
            preview: None,
            has_attachment: false,
        };
        store
            .upsert_emails(
                account,
                &[
                    summary("i", "in"),
                    summary("j", "junk"),
                    summary("s", "sent"),
                    summary("d", "drafts"),
                ],
            )
            .unwrap();
        let id = |r: &str| {
            store
                .email_by_remote(
                    account,
                    &nomailer_core::backend::mail::RemoteEmailId(r.into()),
                )
                .unwrap()
                .unwrap()
        };
        let raw = b"From: News <news@shop.example.test>\r\nTo: a@example.test\r\n\
            Subject: Hi\r\nContent-Type: text/html\r\n\r\n\
            <p>Hi</p><img src=\"http://img.example.test/a.png\">";
        let trusted = crate::config::Stored {
            allowed_domains: vec!["shop.example.test".into()],
            ..Default::default()
        };
        let ask = crate::config::Stored::default();
        let open = |settings: &crate::config::Stored, r: &str, show| {
            render_remembered(&store, settings, id(r), raw, show, false).unwrap()
        };
        // Inbox: blocked until trusted; the http: image is upgraded once allowed.
        assert_eq!(open(&ask, "i", false).images, ImageDecision::Blocked);
        let shown = open(&trusted, "i", false);
        assert_eq!(shown.images, ImageDecision::Allowed);
        assert!(
            shown
                .message
                .html
                .unwrap()
                .contains("https://img.example.test/a.png")
        );
        // Junk: never, not even for a trusted domain or on request.
        let junk = open(&trusted, "j", true);
        assert_eq!(junk.images, ImageDecision::Junk);
        assert_eq!(junk.message.blocked_remote, 1);
        // Sent and Drafts: not on their own, since these name no original (D116).
        assert_eq!(open(&ask, "s", false).images, ImageDecision::Blocked);
        assert_eq!(open(&ask, "d", false).images, ImageDecision::Blocked);

        // The composer follows the same decision for the message a draft
        // forwards, each time it is opened (card ux-134, D115).
        let forward = |r: &str| {
            let id = queue::create_reply(
                &store,
                &OsRandom,
                &SystemClock,
                id(r),
                raw,
                ReplyMode::Forward,
            )
            .unwrap();
            store.draft(id).unwrap().unwrap()
        };
        let allowed = |settings: &crate::config::Stored, d: &nomailer_core::model::Draft| {
            draft_pictures_allowed(&store, settings, d).unwrap()
        };
        let (inbox, junk, sent) = (forward("i"), forward("j"), forward("s"));
        assert!(!allowed(&ask, &inbox));
        assert!(allowed(&trusted, &inbox));
        // An original in Sent whose headers are not stored may itself be a
        // reply that carries pictures (D116).
        assert!(!allowed(&ask, &sent));
        store.show_images(id("s")).unwrap();
        assert!(allowed(&ask, &sent));
        let always = crate::config::Stored {
            remote_images: crate::config::RemoteImages::Always,
            ..Default::default()
        };
        assert!(allowed(&always, &inbox));
        store.show_images(id("j")).unwrap();
        assert!(!allowed(&always, &junk) && !allowed(&trusted, &junk));
        // Show images on the original, then under "Never load".
        store.show_images(id("i")).unwrap();
        assert!(allowed(&ask, &inbox));
        let never = crate::config::Stored {
            remote_images: crate::config::RemoteImages::Block,
            ..Default::default()
        };
        assert!(!allowed(&never, &inbox));
        // No original on record, or one no longer stored: blocked.
        let mut unknown = inbox.clone();
        unknown.source = None;
        assert!(!allowed(&always, &unknown));
        let mut gone = inbox;
        if let Some(source) = &mut gone.source {
            source.email = nomailer_core::backend::mail::RemoteEmailId("gone".into());
        }
        assert!(!allowed(&always, &gone));
    }

    /// D116: a reply or forward in Sent or Drafts carries the original's
    /// remote pictures, so it takes the original's decision when it is
    /// shown. The headers are those NoMailer writes.
    #[test]
    fn a_sent_copy_follows_the_message_it_answers_or_forwards() {
        use crate::config::{ImageDecision, RemoteImages, Stored};
        use nomailer_core::backend::mail::{
            EmailAddress, EmailSummary, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
        };
        let store = SqliteStore::open_in_memory().unwrap();
        let (account, _) = two_accounts(&store);
        let mailbox = |id: &str, role| RemoteMailbox {
            id: RemoteMailboxId(id.into()),
            name: id.into(),
            parent: None,
            role: Some(role),
            can_hold_emails: true,
            total_emails: None,
            unread_emails: None,
            access: None,
        };
        let roles = [
            mailbox("in", MailboxRole::Inbox),
            mailbox("junk", MailboxRole::Junk),
            mailbox("sent", MailboxRole::Sent),
            mailbox("drafts", MailboxRole::Drafts),
        ];
        store.replace_mailboxes(account, &roles).unwrap();
        // Stores a message with its body, as after it was opened once.
        let put = |id: &str, folder: &str, from: &str, headers: &str| {
            let subject = if headers.contains("Subject:") {
                ""
            } else {
                "Subject: Hi\r\n"
            };
            let raw = format!(
                "From: {from}\r\nTo: a@example.test\r\nMessage-ID: <{id}@example.test>\r\n{headers}\
                 {subject}Content-Type: text/html\r\n\r\n\
                 <p>Hi</p><img src=\"https://img.example.test/a.png\">"
            );
            let summary = EmailSummary {
                importance: Default::default(),
                cc: Vec::new(),
                id: RemoteEmailId(id.into()),
                mailboxes: vec![RemoteMailboxId(folder.into())],
                message_id: Some(format!("{id}@example.test")),
                thread_id: None,
                references: Vec::new(),
                subject: None,
                from: vec![EmailAddress {
                    name: None,
                    email: from.into(),
                }],
                to: Vec::new(),
                received_at: Some(1),
                keywords: Default::default(),
                size: 1,
                preview: None,
                has_attachment: false,
            };
            store.upsert_emails(account, &[summary]).unwrap();
            let email = store
                .email_by_remote(account, &RemoteEmailId(id.into()))
                .unwrap()
                .unwrap();
            store.set_raw_body(email, raw.as_bytes(), 0).unwrap();
            (email, raw)
        };
        let me = "me@own.example.test";
        let reply = |to: &str| {
            format!(
                "In-Reply-To: <{to}@example.test>\r\nReferences: <x@example.test> <{to}@example.test>\r\n"
            )
        };
        let forward = |of: &str| {
            format!("Subject: Fwd: Hi\r\nReferences: <in-ok@example.test> <{of}@example.test>\r\n")
        };
        let (blocked, _) = put("in-new", "in", "news@shop.example.test", "");
        put("in-ok", "in", "friend@known.example.test", "");
        put("in-junk", "junk", "friend@known.example.test", "");
        let ask = Stored {
            // The user's own domain is trusted, which must not count here.
            allowed_domains: vec!["known.example.test".into(), "own.example.test".into()],
            ..Stored::default()
        };
        let with = |remote_images| Stored {
            remote_images,
            ..ask.clone()
        };
        let (always, never) = (with(RemoteImages::Always), with(RemoteImages::Block));
        let open = |s: &Stored, m: &(EmailId, String), show| {
            let shown = render_remembered(&store, s, m.0, m.1.as_bytes(), show, false).unwrap();
            assert_eq!(
                shown.message.html.unwrap().contains("img.example.test"),
                shown.images == ImageDecision::Allowed
            );
            shown.images
        };
        let mut n = 0;
        let mut own = |folder: &str, headers: &str| {
            n += 1;
            put(&format!("own{n}"), folder, me, headers)
        };
        for folder in ["sent", "drafts"] {
            for headers in [reply, forward as fn(&str) -> String] {
                let of_new = own(folder, &headers("in-new"));
                let of_ok = own(folder, &headers("in-ok"));
                let of_junk = own(folder, &headers("in-junk"));
                let of_gone = own(folder, &headers("in-gone"));
                assert_eq!(open(&ask, &of_new, false), ImageDecision::Blocked);
                assert_eq!(open(&always, &of_new, false), ImageDecision::Allowed);
                assert_eq!(open(&ask, &of_ok, false), ImageDecision::Allowed);
                assert_eq!(open(&never, &of_ok, false), ImageDecision::Blocked);
                // Always is the user's choice for everything but known junk.
                assert_eq!(open(&always, &of_junk, false), ImageDecision::Blocked);
                assert_eq!(open(&always, &of_gone, false), ImageDecision::Allowed);
                for m in [&of_junk, &of_gone] {
                    assert_eq!(open(&ask, m, false), ImageDecision::Blocked);
                    assert_eq!(open(&never, m, true), ImageDecision::Blocked);
                }
            }
            // Nothing says what this one carries.
            let fresh = own(folder, "");
            assert_eq!(open(&ask, &fresh, false), ImageDecision::Blocked);
            assert_eq!(open(&always, &fresh, false), ImageDecision::Allowed);
            assert_eq!(open(&never, &fresh, true), ImageDecision::Blocked);
            assert_eq!(open(&ask, &fresh, true), ImageDecision::Allowed);
            assert_eq!(open(&ask, &fresh, false), ImageDecision::Allowed);
        }
        // A reply to one's own message follows the chain to the first original.
        let second = own("sent", &reply("own1"));
        assert_eq!(open(&ask, &second, false), ImageDecision::Blocked);
        // Show images works on the copy itself, and is remembered.
        let shown = own("sent", &reply("in-junk"));
        assert_eq!(open(&ask, &shown, true), ImageDecision::Allowed);
        assert_eq!(open(&ask, &shown, false), ImageDecision::Allowed);
        // Two copies that name each other.
        let circle = put("a", "sent", me, &reply("b"));
        put("b", "sent", me, &reply("a"));
        assert_eq!(open(&ask, &circle, false), ImageDecision::Blocked);
        // A hostile original whose headers name an allowed message.
        for folder in ["in", "junk"] {
            for (n, headers) in [
                "Message-ID: <e@evil.test>\r\nReferences: <e@evil.test> <in-ok@example.test>\r\n",
                "Message-ID: <in- ok@example.test>\r\n",
                "Message-ID: <in-\u{1}ok@example.test>\r\n",
                "Message-ID: <>\r\nReferences: <in-ok@example.test>\r\n",
                "In-Reply-To: <in-ok@example.test>\r\n",
            ]
            .into_iter()
            .enumerate()
            {
                let (original, _) = put(&format!("e{n}-{folder}"), folder, "x@evil.test", "");
                let raw = format!("From: x@evil.test\r\n{headers}Subject: Hi\r\n\r\nHi\r\n");
                for mode in [ReplyMode::Reply, ReplyMode::Forward] {
                    let draft = queue::create_reply(
                        &store,
                        &OsRandom,
                        &SystemClock,
                        original,
                        raw.as_bytes(),
                        mode,
                    )
                    .unwrap();
                    let draft = store.draft(draft).unwrap().unwrap();
                    let list = |ids: &[String]| {
                        ids.iter()
                            .map(|i| format!("<{i}>"))
                            .collect::<Vec<_>>()
                            .join(" ")
                    };
                    let mut written = format!("Subject: {}\r\n", draft.content.subject);
                    for (name, ids) in [
                        ("In-Reply-To", &draft.in_reply_to),
                        ("References", &draft.references),
                    ] {
                        if !ids.is_empty() {
                            written.push_str(&format!("{name}: {}\r\n", list(ids)));
                        }
                    }
                    for own_folder in ["sent", "drafts"] {
                        let copy = own(own_folder, &written);
                        assert_eq!(
                            open(&ask, &copy, false),
                            ImageDecision::Blocked,
                            "{headers:?} {mode:?} {folder} {own_folder}"
                        );
                    }
                }
            }
        }
        // The decision is taken when the message is shown.
        let late = own("sent", &forward("in-new"));
        assert_eq!(open(&ask, &late, false), ImageDecision::Blocked);
        store.show_images(blocked).unwrap();
        assert_eq!(open(&ask, &late, false), ImageDecision::Allowed);
        assert_eq!(open(&ask, &second, false), ImageDecision::Allowed);
    }

    #[test]
    fn unsubscribe_is_never_offered_for_junk_mail() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (account, _) = two_accounts(&store);
        use nomailer_core::backend::mail::{RemoteMailbox, RemoteMailboxId};
        let mailbox = |id: &str, role| RemoteMailbox {
            id: RemoteMailboxId(id.into()),
            name: id.into(),
            parent: None,
            role: Some(role),
            can_hold_emails: true,
            total_emails: None,
            unread_emails: None,
            access: None,
        };
        store
            .replace_mailboxes(
                account,
                &[
                    mailbox("in", MailboxRole::Inbox),
                    mailbox("junk", MailboxRole::Junk),
                ],
            )
            .unwrap();
        let summary =
            |id: &str, mailbox: &str, junk: bool| nomailer_core::backend::mail::EmailSummary {
                importance: Default::default(),
                id: nomailer_core::backend::mail::RemoteEmailId(id.into()),
                mailboxes: vec![RemoteMailboxId(mailbox.into())],
                message_id: None,
                thread_id: None,
                references: Vec::new(),
                subject: None,
                from: Vec::new(),
                to: Vec::new(),
                cc: Vec::new(),
                received_at: Some(1),
                keywords: if junk {
                    [nomailer_core::backend::mail::Keyword::new("$junk")]
                        .into_iter()
                        .collect()
                } else {
                    Default::default()
                },
                size: 1,
                preview: None,
                has_attachment: false,
            };
        store
            .upsert_emails(
                account,
                &[
                    summary("i", "in", false),
                    summary("j", "junk", false),
                    summary("k", "in", true),
                ],
            )
            .unwrap();
        let id = |r: &str| {
            store
                .email_by_remote(
                    account,
                    &nomailer_core::backend::mail::RemoteEmailId(r.into()),
                )
                .unwrap()
                .unwrap()
        };
        let raw = b"From: news@example.test\r\nList-Unsubscribe: <mailto:leave@example.test>\r\n\r\nHi\r\n";
        let ask = crate::config::Stored::default();
        let offered = |r: &str| {
            render_remembered(&store, &ask, id(r), raw, false, false)
                .unwrap()
                .message
                .unsubscribe
                .is_some()
        };
        assert!(offered("i"));
        assert!(!offered("j"), "in Junk");
        assert!(!offered("k"), "marked $junk");
    }

    #[test]
    fn show_images_is_remembered_for_the_message() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (account, _) = two_accounts(&store);
        let summary = |id: &str| nomailer_core::backend::mail::EmailSummary {
            importance: Default::default(),
            cc: Vec::new(),
            id: nomailer_core::backend::mail::RemoteEmailId(id.into()),
            mailboxes: Vec::new(),
            message_id: None,
            thread_id: None,
            references: Vec::new(),
            subject: None,
            from: Vec::new(),
            to: Vec::new(),
            received_at: Some(1),
            keywords: Default::default(),
            size: 1,
            preview: None,
            has_attachment: false,
        };
        store
            .upsert_emails(account, &[summary("e1"), summary("e2")])
            .unwrap();
        let id = |r: &str| {
            store
                .email_by_remote(
                    account,
                    &nomailer_core::backend::mail::RemoteEmailId(r.into()),
                )
                .unwrap()
                .unwrap()
        };
        let (first, second) = (id("e1"), id("e2"));
        let raw = b"From: News <news@example.test>\r\nTo: a@example.test\r\n\
            Subject: Hi\r\nContent-Type: text/html\r\n\r\n\
            <p>Hi</p><img src=\"https://img.example.test/a.png\">";
        let ask = crate::config::Stored {
            remote_images: crate::config::RemoteImages::Ask,
            ..Default::default()
        };
        let open = |email, show| {
            render_remembered(&store, &ask, email, raw, show, false)
                .unwrap()
                .message
        };
        assert_eq!(open(first, false).blocked_remote, 1);
        assert_eq!(open(first, true).blocked_remote, 0);
        assert_eq!(open(first, false).blocked_remote, 0);
        assert_eq!(open(second, false).blocked_remote, 1);
        // The policy still wins: "never" blocks a remembered message.
        let block = crate::config::Stored {
            remote_images: crate::config::RemoteImages::Block,
            ..Default::default()
        };
        assert_eq!(
            render_remembered(&store, &block, first, raw, false, false)
                .unwrap()
                .message
                .blocked_remote,
            1
        );
    }

    #[test]
    fn https_server_reads_host_and_port_of_a_session_address() {
        let s = https_server("https://mail.example.test/.well-known/jmap").unwrap();
        assert_eq!(
            (s.role, s.host.as_str(), s.port, s.security),
            ("jmap", "mail.example.test", 443, "https")
        );
        let s = https_server("https://mail.example.test:8443/jmap/session").unwrap();
        assert_eq!((s.host.as_str(), s.port), ("mail.example.test", 8443));
        assert!(https_server("http://mail.example.test/").is_none());
        assert!(https_server("imaps://mail.example.test").is_none());
    }

    #[derive(Default)]
    struct Fake {
        items: RefCell<HashMap<String, String>>,
        refuse_delete: bool,
        refuse_set: bool,
    }

    impl SecretStore for Fake {
        async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
            Ok(self.items.borrow().get(key).cloned())
        }
        async fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
            if self.refuse_set {
                return Err(SecretError::Unavailable("denied".into()));
            }
            self.items.borrow_mut().insert(key.into(), secret.into());
            Ok(())
        }
        async fn delete(&self, key: &str) -> Result<(), SecretError> {
            if self.refuse_delete {
                return Err(SecretError::Unavailable("denied".into()));
            }
            self.items.borrow_mut().remove(key);
            Ok(())
        }
    }

    fn two_accounts(store: &SqliteStore) -> (AccountId, AccountId) {
        let make = |n: &str| {
            store
                .create_account(&NewAccount {
                    name: n.into(),
                    session_url: "http://127.0.0.1:1/".into(),
                    username: n.into(),
                })
                .unwrap()
        };
        (make("one"), make("two"))
    }

    fn run<F: std::future::Future>(f: F) -> F::Output {
        tauri::async_runtime::block_on(f)
    }

    #[test]
    fn removing_an_account_deletes_its_password_and_keeps_the_others() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (one, two) = two_accounts(&store);
        let secrets = CachedSecrets::new(Fake::default());
        run(secrets.set(&secret_key(one), "p1")).unwrap();
        run(secrets.set(&secret_key(two), "p2")).unwrap();
        run(remove_account_from(&store, &secrets, one)).unwrap();
        assert!(store.account(one).unwrap().is_none());
        assert!(store.account(two).unwrap().is_some());
        assert_eq!(run(secrets.get(&secret_key(one))).unwrap(), None);
        assert_eq!(
            run(secrets.get(&secret_key(two))).unwrap().as_deref(),
            Some("p2")
        );
    }

    #[test]
    fn removing_an_account_also_deletes_a_staged_password() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (one, _) = two_accounts(&store);
        let secrets = CachedSecrets::new(Fake::default());
        let staged = crate::account_settings::staging_key(one);
        run(secrets.set(&secret_key(one), "p1")).unwrap();
        run(secrets.set(&staged, "next")).unwrap();
        run(remove_account_from(&store, &secrets, one)).unwrap();
        assert_eq!(run(secrets.get(&staged)).unwrap(), None);
    }

    #[test]
    fn a_refused_password_delete_keeps_the_account() {
        let store = SqliteStore::open_in_memory().unwrap();
        let (one, _) = two_accounts(&store);
        let secrets = CachedSecrets::new(Fake {
            refuse_delete: true,
            ..Fake::default()
        });
        let error = run(remove_account_from(&store, &secrets, one)).unwrap_err();
        assert!(error.contains("Keychain"));
        assert!(store.account(one).unwrap().is_some());
    }

    #[test]
    fn removing_an_unknown_account_is_an_error() {
        let store = SqliteStore::open_in_memory().unwrap();
        let secrets = CachedSecrets::new(Fake::default());
        assert!(run(remove_account_from(&store, &secrets, AccountId(9))).is_err());
    }

    #[test]
    fn a_new_password_replaces_the_stored_one_and_the_remembered_one() {
        let secrets = CachedSecrets::new(Fake::default());
        let id = AccountId(3);
        run(secrets.set(&secret_key(id), "old")).unwrap();
        run(replace_password(&secrets, id, "new")).unwrap();
        assert_eq!(
            run(secrets.get(&secret_key(id))).unwrap().as_deref(),
            Some("new")
        );
    }

    #[test]
    fn a_refused_keychain_write_keeps_the_old_password() {
        let fake = Fake {
            refuse_set: true,
            ..Fake::default()
        };
        fake.items
            .borrow_mut()
            .insert(secret_key(AccountId(3)), "old".into());
        let secrets = CachedSecrets::new(fake);
        let failure = run(replace_password(&secrets, AccountId(3), "new")).unwrap_err();
        assert_eq!(failure.kind, ErrorKind::Other);
        assert!(failure.message.contains("Keychain"));
        assert!(!failure.message.contains("new"));
        assert_eq!(
            run(secrets.get(&secret_key(AccountId(3))))
                .unwrap()
                .as_deref(),
            Some("old")
        );
    }

    #[test]
    fn failures_keep_the_kind_of_the_error() {
        let refused = Failure::mail(&MailError::Authentication).on("SMTP server", "outgoing");
        assert_eq!(refused.kind, ErrorKind::Auth);
        assert!(
            refused
                .message
                .starts_with("SMTP server: The server refused")
        );
        assert_eq!(
            queue::error_kind(&mail_error(&MailError::Authentication)),
            ErrorKind::Auth
        );
        assert_eq!(
            queue::error_kind(&mail_error(&MailError::Network("timed out".into()))),
            ErrorKind::Network
        );
        let sync = sync_failure(&SyncError::Store(StoreError("disk".into())));
        assert_eq!(sync.kind, ErrorKind::Other);
    }

    #[test]
    fn autoconfig_settings_become_an_account_address() {
        use nomailer_core::autoconfig::{Protocol, Security, Server, Settings, Via};
        let server = |protocol, host: &str, port, security| Server {
            protocol,
            host: host.into(),
            port,
            security,
        };
        let imap = Settings {
            incoming: server(Protocol::Imap, "imap.example.test", 993, Security::Tls),
            outgoing: server(Protocol::Smtp, "smtp.example.test", 587, Security::StartTls),
            username: "user".into(),
        };
        let found = from_autoconfig("user@example.test", &imap, Via::Domain);
        assert_eq!(found.protocol, "imap");
        assert_eq!(found.host, "imap.example.test");
        assert_eq!(found.username.as_deref(), Some("user"));
        let address = AccountAddress::parse(&found.session_url).unwrap();
        assert_eq!(address.smtp.port, 587);
        assert_eq!(address.address, "user@example.test");
        assert_eq!(
            found.servers.iter().map(|s| s.security).collect::<Vec<_>>(),
            ["tls", "starttls"]
        );

        let pop = Settings {
            incoming: server(Protocol::Pop3, "pop.example.test", 995, Security::Tls),
            username: "user@example.test".into(),
            ..imap
        };
        let found = from_autoconfig("user@example.test", &pop, Via::MxDomain);
        assert_eq!(found.protocol, "pop3");
        assert_eq!(found.username, None);
        let address = Pop3Address::parse(&found.session_url).unwrap();
        assert_eq!(address.pop.host, "pop.example.test");
        assert_eq!(address.leave, nomailer_backend_pop3::Leave::Forever);
        assert!(found.via.contains("autoconfig"));
    }
}
