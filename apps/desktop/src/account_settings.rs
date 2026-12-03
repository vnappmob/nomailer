//! Changing an account's connection settings in place (card ux-41, D51,
//! slice 1): the stored server address split into the form's fields and
//! joined again, Test (sign-in to every server and the same-mailbox check),
//! and Save for the same mailbox, with a new password swapped in through a
//! staging item of the secret store.
//!
//! See "Changing an account's settings" in the architecture document. A
//! moved mailbox and a change of server type are reported and not saved in
//! this slice. Passwords are never logged; log lines name error kinds and
//! account ids only, and every host and user name is taught to the
//! redactor before anything is tried.

use std::future::Future;
use std::time::Duration;

use nomailer_backend_imap::{AccountAddress, Endpoint, ImapAccount, ImapSettings, Security};
use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_backend_pop3::{Leave, Pop3Account, Pop3Address, Pop3Settings};
use nomailer_core::account_change::{self, Moved, Verdict};
use nomailer_core::backend::mail::{ErrorKind, MailError};
use nomailer_core::model::{Account, AccountId, secret_key};
use nomailer_core::shell::{SecretStore, Store};
use serde::{Deserialize, Serialize};

use crate::backend::AccountBackend;
use crate::connector::TcpConnector;
use crate::mail::{App, Failure, mail_error, store_error};
use crate::platform::{OsRandom, SystemClock};
use crate::secrets::CachedSecrets;

/// Longest a sign-in to one server may take during a test. A `STARTTLS`
/// connection to a port that expects TLS at once waits for a greeting that
/// never comes; this ends it.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(40);

/// The server type of the form: the setup form's choice of protocol, as
/// when adding an account.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Jmap,
    Imap,
    Pop3,
}

/// One server of an IMAP or POP3 account in the form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerFields {
    pub host: String,
    pub port: u16,
    /// `"tls"` (implicit TLS) or `"starttls"`.
    pub security: String,
}

/// The connection settings as the form shows them. Never holds the
/// password.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionSettings {
    pub kind: Kind,
    /// The JMAP server address; empty for the other types.
    #[serde(default)]
    pub server: String,
    pub username: String,
    /// The sending address of an IMAP or POP3 account; empty for JMAP.
    #[serde(default)]
    pub email: String,
    #[serde(default)]
    pub incoming: Option<ServerFields>,
    #[serde(default)]
    pub outgoing: Option<ServerFields>,
    #[serde(default)]
    pub leave_on_server: bool,
    /// With `leave_on_server`: days to keep messages there, 0 for always.
    #[serde(default)]
    pub leave_days: u32,
}

/// What the form is prefilled with, and the server types it offers.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FormDto {
    pub settings: ConnectionSettings,
    pub kinds: Vec<Kind>,
}

fn kind_of(session_url: &str) -> Kind {
    if AccountAddress::is_imap(session_url) {
        Kind::Imap
    } else if Pop3Address::is_pop3(session_url) {
        Kind::Pop3
    } else {
        Kind::Jmap
    }
}

/// The server types an account may change to (the table under "Changing
/// the protocol"): never to POP3 from another type.
fn kinds_for(current: Kind) -> Vec<Kind> {
    match current {
        Kind::Pop3 => vec![Kind::Jmap, Kind::Imap, Kind::Pop3],
        Kind::Jmap | Kind::Imap => vec![Kind::Jmap, Kind::Imap],
    }
}

fn security_name(security: Security) -> &'static str {
    match security {
        Security::Tls => "tls",
        Security::StartTls => "starttls",
    }
}

fn fields(endpoint: &Endpoint) -> ServerFields {
    ServerFields {
        host: endpoint.host.clone(),
        port: endpoint.port,
        security: security_name(endpoint.security).to_owned(),
    }
}

/// Splits the stored server address and user name into the form's fields.
///
/// # Errors
///
/// Fails if the stored address cannot be read.
pub fn split(session_url: &str, username: &str) -> Result<ConnectionSettings, String> {
    let invalid =
        |e: &dyn std::fmt::Display| format!("The stored server address is not valid: {e}.");
    Ok(match kind_of(session_url) {
        Kind::Imap => {
            let a = AccountAddress::parse(session_url).map_err(|e| invalid(&e))?;
            ConnectionSettings {
                kind: Kind::Imap,
                server: String::new(),
                username: username.to_owned(),
                email: a.address.clone(),
                incoming: Some(fields(&a.imap)),
                outgoing: Some(fields(&a.smtp)),
                leave_on_server: false,
                leave_days: 0,
            }
        }
        Kind::Pop3 => {
            let a = Pop3Address::parse(session_url).map_err(|e| invalid(&e))?;
            let (leave_on_server, leave_days) = match a.leave {
                Leave::No => (false, 0),
                Leave::Forever => (true, 0),
                Leave::Days(days) => (true, days),
            };
            ConnectionSettings {
                kind: Kind::Pop3,
                server: String::new(),
                username: username.to_owned(),
                email: a.address.clone(),
                incoming: Some(fields(&a.pop)),
                outgoing: Some(fields(&a.smtp)),
                leave_on_server,
                leave_days,
            }
        }
        Kind::Jmap => ConnectionSettings {
            kind: Kind::Jmap,
            server: session_url.to_owned(),
            username: username.to_owned(),
            email: String::new(),
            incoming: None,
            outgoing: None,
            leave_on_server: false,
            leave_days: 0,
        },
    })
}

/// Where the form's settings point, checked the way a stored address is
/// read back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// The JMAP server address as typed; the session URL is what the
    /// server settles on when signing in.
    Jmap(String),
    Imap(AccountAddress),
    Pop3(Pop3Address),
}

#[cfg(test)]
impl Target {
    /// The stored server address, except for JMAP (see [`Target::Jmap`]).
    pub fn to_url(&self) -> String {
        match self {
            Self::Jmap(server) => server.clone(),
            Self::Imap(a) => a.to_url(),
            Self::Pop3(a) => a.to_url(),
        }
    }
}

fn endpoint(server: Option<&ServerFields>, which: &str) -> Result<Endpoint, String> {
    let server = server.ok_or_else(|| format!("Enter the {which} server."))?;
    let host = server.host.trim();
    let valid = !host.is_empty()
        && (host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-')
            || (host.starts_with('[') && host.ends_with(']')));
    if !valid {
        return Err(format!("Enter the {which} server's host name."));
    }
    if server.port == 0 {
        return Err("Ports are numbers from 1 to 65535.".into());
    }
    let security = match server.security.as_str() {
        "tls" => Security::Tls,
        "starttls" => Security::StartTls,
        _ => return Err("Choose SSL/TLS or STARTTLS for each server.".into()),
    };
    Ok(Endpoint {
        host: host.to_owned(),
        port: server.port,
        security,
    })
}

/// Joins the form's fields into a target and a user name. An empty user
/// name of an IMAP or POP3 account is its sending address, as when adding
/// one.
///
/// # Errors
///
/// Fails with what to correct when a field is missing or not valid.
pub fn join(form: &ConnectionSettings) -> Result<(Target, String), String> {
    let email = form.email.trim();
    let username = match (form.kind, form.username.trim()) {
        (Kind::Jmap, "") => return Err("Enter the user name.".into()),
        (_, "") => email.to_owned(),
        (_, name) => name.to_owned(),
    };
    let check_email = || {
        if email.contains('@') && !email.contains(char::is_whitespace) {
            Ok(())
        } else {
            Err("Enter the sending address, for example name@example.test.".to_owned())
        }
    };
    let target = match form.kind {
        Kind::Jmap => {
            let server = form.server.trim();
            if server.is_empty() {
                return Err("Enter the server address.".into());
            }
            Target::Jmap(server.to_owned())
        }
        Kind::Imap => {
            check_email()?;
            let address = AccountAddress {
                imap: endpoint(form.incoming.as_ref(), "IMAP")?,
                smtp: endpoint(form.outgoing.as_ref(), "SMTP")?,
                address: email.to_owned(),
            };
            Target::Imap(
                AccountAddress::parse(&address.to_url())
                    .map_err(|e| format!("Check the server settings: {e}."))?,
            )
        }
        Kind::Pop3 => {
            check_email()?;
            if form.leave_on_server && form.leave_days > 3650 {
                return Err(
                    "Enter a number of days from 1 to 3650, or 0 to keep messages on the server."
                        .into(),
                );
            }
            let address = Pop3Address {
                pop: endpoint(form.incoming.as_ref(), "POP3")?,
                smtp: endpoint(form.outgoing.as_ref(), "SMTP")?,
                address: email.to_owned(),
                leave: match (form.leave_on_server, form.leave_days) {
                    (false, _) => Leave::No,
                    (true, 0) => Leave::Forever,
                    (true, days) => Leave::Days(days),
                },
            };
            Target::Pop3(
                Pop3Address::parse(&address.to_url())
                    .map_err(|e| format!("Check the server settings: {e}."))?,
            )
        }
    };
    Ok((target, username))
}

/// The form for an account, prefilled from its stored settings.
///
/// # Errors
///
/// Fails for an unknown or linked account, or a stored address that cannot
/// be read.
pub fn form(app: &App, id: AccountId) -> Result<FormDto, String> {
    let account = own_account(&app.store, id)?;
    let settings = split(&account.session_url, &account.username)?;
    Ok(FormDto {
        kinds: kinds_for(settings.kind),
        settings,
    })
}

fn own_account(store: &impl Store, id: AccountId) -> Result<Account, String> {
    let account = store
        .account(id)
        .map_err(|e| store_error(&e))?
        .ok_or("The account no longer exists.")?;
    if account.is_linked() {
        return Err(
            "This mailbox is shared with you; its settings follow the account it is shared through."
                .into(),
        );
    }
    Ok(account)
}

// ---- Test ----

/// The result of signing in to one server.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ServerCheck {
    /// `"incoming"`, `"outgoing"` or, for JMAP, `"server"`.
    pub role: &'static str,
    /// `"JMAP"`, `"IMAP"`, `"POP3"` or `"SMTP"`.
    pub protocol: &'static str,
    pub host: String,
    pub port: u16,
    /// `"https"`, `"tls"` or `"starttls"`.
    pub security: &'static str,
    pub signed_in: bool,
    /// Why it failed: `"auth"`, `"network"`, `"tls"`, `"server"` or
    /// `"other"`.
    pub kind: Option<&'static str>,
    /// What went wrong and what to do, for the user.
    pub message: Option<String>,
    /// What the server said about a refused sign-in (card p5-12); shown to
    /// the user, never logged.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server_says: Option<String>,
}

/// The outcome of a test.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestReport {
    pub servers: Vec<ServerCheck>,
    /// After every server signed in: `"same"` (the settings can be saved),
    /// `"moved"` or `"protocol"` (not available yet in this slice).
    pub verdict: Option<&'static str>,
    /// For `"moved"`: `"fingerprint"`, `"missing"`, `"different"` or
    /// `"nothing"`.
    pub moved_because: Option<&'static str>,
    /// Features the new server offers that the current one did not, and
    /// the other way round, by name.
    pub gained: Vec<&'static str>,
    pub lost: Vec<&'static str>,
    /// Whether the settings may be saved: every server signed in and the
    /// mailbox was compared. A moved mailbox is saved only after the user
    /// confirmed the switch ([`SaveChoices::switch_mailbox`]).
    pub passed: bool,
    /// For a moved mailbox that is rebuilt: the pending changes as the
    /// confirmation shows them (D51, "Confirmation").
    pub pending: Option<PendingDto>,
    /// For a moved mailbox: the mail that stays on this computer after the
    /// switch, as local folders.
    pub local_mail: Option<LocalMailDto>,
    /// For a moved mailbox: the size of the store's copy of the server's
    /// mail, which is downloaded again.
    pub stored_bytes: u64,
    /// A downloading account (POP3) moved to another server of its type:
    /// nothing is rebuilt; the user chooses between new mail only and
    /// everything on the server.
    pub restart_downloads: bool,
}

/// The pending changes sorted for a switch to a moved mailbox.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PendingDto {
    pub kept: Vec<String>,
    pub held: Vec<String>,
    pub not_made: Vec<String>,
    pub held_sends: u32,
    pub unconfirmed_sends: u32,
}

/// Mail only on this computer.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalMailDto {
    pub count: u32,
    pub bytes: u64,
    /// The mail was downloaded by the current settings (POP3) and becomes
    /// local folders with the switch.
    pub from_downloads: bool,
}

/// What the user chose when saving (D51, "Confirmation" and "Choice at the
/// switch").
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SaveChoices {
    /// The user confirmed the switch to a moved mailbox.
    pub switch_mailbox: bool,
    /// A downloading account on a new server of its type: download
    /// everything there again (a message already here, by `Message-ID` and
    /// size, is only recorded as seen); otherwise only new mail.
    pub download_all: bool,
    /// Upload local mail to the server once the account has synced.
    pub upload_local: bool,
}

/// A passed test's connection, for saving.
struct Tested {
    report: TestReport,
    session_url: String,
    username: String,
    /// The connection with the new settings, when asked to keep it.
    backend: Option<AccountBackend>,
}

/// Whether a server type's backend downloads mail (`downloads_mail()`):
/// POP3, the setup form's only such type. Its mail is the only copy.
fn downloads(kind: Kind) -> bool {
    kind == Kind::Pop3
}

fn https_host(url: &str) -> (String, u16) {
    let rest = url
        .strip_prefix("https://")
        .or_else(|| url.strip_prefix("http://"))
        .unwrap_or(url);
    let authority = rest.split('/').next().unwrap_or(rest);
    match authority.rsplit_once(':') {
        Some((host, port)) if !host.ends_with(']') || authority.starts_with('[') => {
            match port.parse() {
                Ok(port) => (host.to_owned(), port),
                Err(_) => (authority.to_owned(), 443),
            }
        }
        _ => (authority.to_owned(), 443),
    }
}

/// The ports a server usually listens on with TLS and with `STARTTLS`.
fn usual_ports(protocol: &str) -> (u16, u16) {
    match protocol {
        "IMAP" => (993, 143),
        "POP3" => (995, 110),
        _ => (465, 587),
    }
}

fn check_of(role: &'static str, protocol: &'static str, e: &Endpoint) -> ServerCheck {
    ServerCheck {
        role,
        protocol,
        host: e.host.clone(),
        port: e.port,
        security: security_name(e.security),
        signed_in: false,
        kind: None,
        message: None,
        server_says: None,
    }
}

impl ServerCheck {
    fn passed(mut self) -> Self {
        self.signed_in = true;
        self
    }

    /// [`Self::failed`] with the server's words about the refusal.
    fn refused(self, e: &nomailer_backend_imap::SignInError, reachable: bool) -> Self {
        Self {
            server_says: e.server_says.clone(),
            ..self.failed(&e.error, reachable)
        }
    }

    /// Fills in why the sign-in failed and what to do. `reachable` says
    /// whether a plain TCP connection to the host and port worked: a
    /// network error after it is a failure to secure the connection.
    fn failed(mut self, e: &MailError, reachable: bool) -> Self {
        let kind = classify(e, reachable);
        let (host, port, protocol) = (&self.host, self.port, self.protocol);
        self.message = Some(match kind {
            "auth" if protocol == "SMTP" => "The SMTP server refused the user name or password. \
                 Check them, or ask your provider whether the SMTP server needs a different user \
                 name."
                .to_owned(),
            "auth" => format!(
                "The {protocol} server refused the user name or password. Check them and try \
                 again."
            ),
            "network" if self.security == "https" => format!(
                "Can't reach {host}. Check the server address, and that this network allows \
                 the connection."
            ),
            "network" => format!(
                "Can't reach {host} on port {port}. Check the host name and port, and that this \
                 network allows the connection."
            ),
            "tls" => {
                let (tls, starttls) = usual_ports(protocol);
                if self.security == "starttls" {
                    format!(
                        "{host} didn't accept a secure connection on port {port} with STARTTLS. \
                         Try SSL/TLS on port {tls}."
                    )
                } else {
                    format!(
                        "{host} didn't accept a secure connection on port {port} with SSL/TLS. \
                         Try STARTTLS on port {starttls}."
                    )
                }
            }
            _ => format!("The {protocol} server refused: {}", mail_error(e)),
        });
        self.kind = Some(kind);
        self
    }
}

/// The error kind of card ux-05, with TLS told apart: the server could be
/// reached, but the connection could not be secured or never answered.
fn classify(e: &MailError, reachable: bool) -> &'static str {
    match e.kind() {
        ErrorKind::Auth => "auth",
        ErrorKind::Network => match e {
            MailError::Network(detail) if detail.contains("unavailable") => "server",
            _ if reachable => "tls",
            _ => "network",
        },
        ErrorKind::Server => "server",
        ErrorKind::Other => "other",
    }
}

/// Whether a plain TCP connection to the endpoint can be opened.
async fn reachable(e: &Endpoint) -> bool {
    use nomailer_backend_imap::StreamConnector as _;
    tokio::time::timeout(Duration::from_secs(10), TcpConnector.connect_plain(e))
        .await
        .is_ok_and(|r| r.is_ok())
}

/// Runs one sign-in with [`SIGN_IN_TIMEOUT`].
async fn timed<T>(f: impl Future<Output = Result<T, MailError>>) -> Result<T, MailError> {
    tokio::time::timeout(SIGN_IN_TIMEOUT, f)
        .await
        .unwrap_or_else(|_| Err(MailError::Network("timed out".into())))
}

async fn smtp_check(e: &Endpoint, user: &str, password: &str) -> ServerCheck {
    let check = check_of("outgoing", "SMTP", e);
    let result = tokio::time::timeout(
        SIGN_IN_TIMEOUT,
        nomailer_backend_imap::smtp::check_reporting(
            &TcpConnector,
            e,
            user,
            &nomailer_backend_imap::Credential::Password(password.to_owned()),
        ),
    )
    .await
    .unwrap_or_else(|_| Err(MailError::Network("timed out".into()).into()));
    match result {
        Ok(()) => check.passed(),
        Err(err) => check.refused(&err, reachable(e).await),
    }
}

/// Signs in to every server of `target`, each on its own so that every row
/// of the result says something, and returns the connected mail backend
/// when the incoming server accepted the sign-in.
async fn sign_in(
    app: &App,
    target: &Target,
    username: &str,
    password: &str,
    name: Option<String>,
) -> (Vec<ServerCheck>, Option<(AccountBackend, String)>) {
    match target {
        Target::Jmap(server) => {
            let (host, port) = https_host(server);
            let check = ServerCheck {
                role: "server",
                protocol: "JMAP",
                host,
                port,
                security: "https",
                signed_in: false,
                kind: None,
                message: None,
                server_says: None,
            };
            let credentials = Credentials {
                username: username.to_owned(),
                password: password.to_owned(),
            };
            match timed(JmapMailBackend::connect(
                app.http.clone(),
                server,
                &credentials,
            ))
            .await
            {
                Ok(b) => {
                    let url = b.client().session().url.clone();
                    (
                        vec![check.passed()],
                        Some((AccountBackend::Jmap(Box::new(b)), url)),
                    )
                }
                // No TLS probe for HTTPS: the HTTP library's errors are
                // reported as reaching the server failed.
                Err(e) => (vec![check.failed(&e, false)], None),
            }
        }
        Target::Imap(address) => {
            let incoming = check_of("incoming", "IMAP", &address.imap);
            let settings = ImapSettings {
                address: address.clone(),
                user: username.to_owned(),
                credential: nomailer_backend_imap::Credential::Password(password.to_owned()),
                name,
            };
            let imap = tokio::time::timeout(
                SIGN_IN_TIMEOUT,
                ImapAccount::connect_reporting(TcpConnector, settings, OsRandom, SystemClock),
            )
            .await
            .unwrap_or_else(|_| Err(MailError::Network("timed out".into()).into()));
            let outgoing = smtp_check(&address.smtp, username, password).await;
            match imap {
                Ok(b) => (
                    vec![incoming.passed(), outgoing],
                    Some((AccountBackend::Imap(Box::new(b)), address.to_url())),
                ),
                Err(e) => {
                    let reach = reachable(&address.imap).await;
                    (vec![incoming.refused(&e, reach), outgoing], None)
                }
            }
        }
        Target::Pop3(address) => {
            let incoming = check_of("incoming", "POP3", &address.pop);
            let settings = Pop3Settings {
                address: address.clone(),
                user: username.to_owned(),
                password: password.to_owned(),
                name,
            };
            let pop = timed(Pop3Account::connect(
                TcpConnector,
                settings,
                OsRandom,
                SystemClock,
            ))
            .await;
            let outgoing = smtp_check(&address.smtp, username, password).await;
            match pop {
                Ok(b) => (
                    vec![incoming.passed(), outgoing],
                    Some((AccountBackend::Pop3(Box::new(b)), address.to_url())),
                ),
                Err(e) => {
                    let reach = reachable(&address.pop).await;
                    (vec![incoming.failed(&e, reach), outgoing], None)
                }
            }
        }
    }
}

/// Ends a test connection: an IMAP or POP3 session is logged out, not
/// kept.
async fn close(backend: AccountBackend) {
    match backend {
        AccountBackend::Imap(b) => (*b).logout().await,
        AccountBackend::Pop3(b) => (*b).logout().await,
        AccountBackend::Jmap(_) | AccountBackend::NoMail(_) => {}
    }
}

/// The features a backend offers, by the names the result shows.
fn features(backend: &AccountBackend) -> Vec<&'static str> {
    use nomailer_core::backend::pim::{PimBackend as _, PimKind};
    use nomailer_core::backend::submit::MailSubmission as _;
    let mut out = Vec::new();
    if backend.pim_capabilities(PimKind::Calendar).is_some() {
        out.push("Calendars");
    }
    if backend.pim_capabilities(PimKind::Contacts).is_some() {
        out.push("Contacts");
    }
    if backend
        .pim_capabilities(PimKind::Calendar)
        .is_some_and(|c| c.server_scheduling)
    {
        out.push("Meeting invitations");
    }
    if backend.delayed_send_limit().is_some() {
        out.push("Send later on the server");
    }
    out
}

/// The same features as the last sync with the current settings found
/// them (remembered in the settings file).
fn remembered_features(app: &App, id: AccountId) -> Vec<&'static str> {
    let (calendars, contacts) = crate::mail::modules_of(app, id);
    let mut out = Vec::new();
    if calendars {
        out.push("Calendars");
    }
    if contacts {
        out.push("Contacts");
    }
    if crate::mail::can_schedule(app, id) {
        out.push("Meeting invitations");
    }
    if app
        .settings
        .get()
        .delayed_send_limits
        .contains_key(&id.0.to_string())
    {
        out.push("Send later on the server");
    }
    out
}

/// A typed password as it is sent and kept with the form's servers: without
/// spaces when their sign-in profile asks for an app password (card p5-12).
fn typed_for(form: &ConnectionSettings, typed: Option<&str>) -> Option<String> {
    let typed = typed?;
    Some(match join(form) {
        Ok((Target::Imap(a), _)) => crate::mail::password_for(&a.to_url(), typed),
        Ok((Target::Pop3(a), _)) => crate::mail::password_for(&a.to_url(), typed),
        _ => typed.to_owned(),
    })
}

/// Why the server settings of an OAuth account are not changed here.
pub const OAUTH_FIXED: &str = "This account signs in with Microsoft in your browser; \
     its server settings are set by Microsoft. To use other settings, remove the account \
     and add it again.";

/// The password to test with: the one typed, or the stored one.
async fn password_for(
    app: &App,
    account: &Account,
    typed: Option<&str>,
) -> Result<String, Failure> {
    // The stored secret of an OAuth account is its refresh token, never a
    // password to send (card ux-62, D84).
    if nomailer_backend_imap::AccountAddress::signs_in_with_oauth(&account.session_url) {
        return Err(Failure::other(OAUTH_FIXED));
    }
    if let Some(typed) = typed.filter(|p| !p.is_empty()) {
        return Ok(typed.to_owned());
    }
    match app.secrets.get(&account.secret_key()).await {
        Ok(Some(p)) => Ok(p),
        Ok(None) => Err(Failure::other(
            "No password is saved for this account. Enter it in the Password field.",
        )),
        Err(e) => Err(Failure::other(format!(
            "Could not read the password from the Keychain ({e:?})."
        ))),
    }
}

/// Signs in with the form's settings and decides whether they reach the
/// same mailbox. Writes nothing.
#[allow(clippy::too_many_lines)]
async fn run_test(
    app: &App,
    account: &Account,
    form: &ConnectionSettings,
    typed: Option<&str>,
    keep: bool,
) -> Result<Tested, Failure> {
    let (target, username) = join(form).map_err(Failure::other)?;
    // Teach the log the new names before anything can be logged.
    match &target {
        Target::Jmap(server) => crate::logging::learn_login(&username, server),
        Target::Imap(a) => {
            crate::logging::learn_login(&username, &a.imap.host);
            crate::logging::learn_login(&a.address, &a.smtp.host);
        }
        Target::Pop3(a) => {
            crate::logging::learn_login(&username, &a.pop.host);
            crate::logging::learn_login(&a.address, &a.smtp.host);
        }
    }
    let password = password_for(app, account, typed).await?;
    let name = (!account.name.contains('@') && !account.name.trim().is_empty())
        .then(|| account.name.clone());
    let (servers, connected) = sign_in(app, &target, &username, &password, name).await;
    let all_signed_in = servers.iter().all(|s| s.signed_in);
    let mut report = TestReport {
        servers,
        verdict: None,
        moved_because: None,
        gained: Vec::new(),
        lost: Vec::new(),
        passed: false,
        pending: None,
        local_mail: None,
        stored_bytes: 0,
        restart_downloads: false,
    };
    for s in report.servers.iter().filter(|s| !s.signed_in) {
        crate::logging::info(
            "account",
            &format!(
                "account {}: settings test: {} {} failed ({})",
                account.id.0,
                s.role,
                s.protocol,
                s.kind.unwrap_or("other")
            ),
        );
    }
    let Some((mut backend, session_url)) = connected else {
        return Ok(Tested {
            report,
            session_url: String::new(),
            username,
            backend: None,
        });
    };
    if all_signed_in {
        let new = features(&backend);
        let old = remembered_features(app, account.id);
        report.gained = new.iter().copied().filter(|f| !old.contains(f)).collect();
        report.lost = old.iter().copied().filter(|f| !new.contains(f)).collect();
        let current = kind_of(&account.session_url);
        if form.kind == current {
            match account_change::check(&mut backend, &app.store, account.id).await {
                Ok(Verdict::Same) => {
                    report.verdict = Some("same");
                    report.passed = true;
                }
                Ok(Verdict::Moved(why)) => {
                    report.verdict = Some("moved");
                    report.passed = true;
                    report.moved_because = Some(match why {
                        Moved::Fingerprint => "fingerprint",
                        Moved::Missing => "missing",
                        Moved::Different => "different",
                        Moved::NothingStored => "nothing",
                    });
                    describe_moved(app, account, current, form.kind, &mut report)
                        .map_err(|e| Failure::other(store_error(&e)))?;
                }
                Err(e) => {
                    crate::logging::warn(
                        "account",
                        &format!(
                            "account {}: same-mailbox check failed: {:?}",
                            account.id.0,
                            e.kind()
                        ),
                    );
                    close(backend).await;
                    return Err(Failure::new(
                        e.kind(),
                        "Signed in, but the messages on the server could not be compared \
                         with the ones on this computer. Try again.",
                    ));
                }
            }
        } else {
            // Server ids belong to the backend: another protocol is always
            // a moved mailbox (D51, "Changing the protocol").
            report.verdict = Some("moved");
            report.moved_because = Some("protocol");
            report.passed = true;
            describe_moved(app, account, current, form.kind, &mut report)
                .map_err(|e| Failure::other(store_error(&e)))?;
        }
        crate::logging::info(
            "account",
            &format!(
                "account {}: settings test: signed in, verdict {} ({})",
                account.id.0,
                report.verdict.unwrap_or("none"),
                report.moved_because.unwrap_or("-")
            ),
        );
    }
    let backend = if keep && report.passed {
        Some(backend)
    } else {
        close(backend).await;
        None
    };
    Ok(Tested {
        report,
        session_url,
        username,
        backend,
    })
}

/// Fills in what a switch to a moved mailbox does: the sorted queue, the
/// mail that stays on this computer and the size of what is downloaded
/// again. Reads only.
fn describe_moved(
    app: &App,
    account: &Account,
    current: Kind,
    new: Kind,
    report: &mut TestReport,
) -> Result<(), nomailer_core::shell::persistence::StoreError> {
    use nomailer_core::shell::Clock as _;
    if downloads(current) && downloads(new) {
        // The downloaded mail is the only copy and stays where it is.
        report.restart_downloads = true;
        return Ok(());
    }
    let (plan_lines, local) = {
        let (_, lines) = account_change::sort_queue(
            &app.store,
            account.id,
            downloads(current),
            SystemClock.now_unix_millis(),
        )?;
        (lines, app.store.local_mail_usage(account.id)?)
    };
    report.pending = Some(PendingDto {
        kept: plan_lines.kept,
        held: plan_lines.held,
        not_made: plan_lines.not_made,
        held_sends: plan_lines.held_sends,
        unconfirmed_sends: plan_lines.unconfirmed_sends,
    });
    let stored = app.store.body_usage(account.id)?;
    let mut mail = LocalMailDto {
        count: local.0,
        bytes: local.1,
        from_downloads: false,
    };
    if downloads(current) {
        let downloaded: u32 = app
            .store
            .mailboxes(account.id)?
            .iter()
            .filter(|m| !m.local)
            .map(|m| m.total.unwrap_or(0))
            .sum();
        mail.count += downloaded;
        mail.bytes += stored;
        mail.from_downloads = downloaded > 0;
    } else {
        report.stored_bytes = stored;
    }
    report.local_mail = (mail.count > 0).then_some(mail);
    Ok(())
}

/// Tests the form's settings for an account (card ux-41). Nothing is
/// written to the store, the secret store or a server.
///
/// # Errors
///
/// Fails when the form is not complete, the account cannot be used, or the
/// comparison with the server failed.
pub async fn test(
    app: &App,
    id: AccountId,
    form: &ConnectionSettings,
    password: Option<&str>,
) -> Result<TestReport, Failure> {
    let account = own_account(&app.store, id)?;
    let password = typed_for(form, password);
    Ok(run_test(app, &account, form, password.as_deref(), false)
        .await?
        .report)
}

// ---- Repair ----

/// One setting as set and as found by discovery.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairRow {
    /// `"kind"`, `"server"`, `"security"`, `"outgoing"` or
    /// `"outgoingSecurity"`; the UI words the labels.
    pub key: &'static str,
    pub current: String,
    pub found: String,
    pub differs: bool,
}

/// What discovery found, as form fields.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FoundSettings {
    /// The current settings with the found servers in place; the user name
    /// stays the account's own.
    pub settings: ConnectionSettings,
    /// How it was found, as a phrase for the user.
    pub via: String,
}

/// The outcome of Repair (card ux-41, slice 2).
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RepairReport {
    /// The address discovery was run for.
    pub address: String,
    /// Signing in with the current settings, per server.
    pub servers: Vec<ServerCheck>,
    pub signed_in: bool,
    pub found: Option<FoundSettings>,
    /// Whether the found settings may be offered to the change form: their
    /// server type is one the account may change to.
    pub can_use: bool,
    /// Where discovery looked when it found nothing.
    pub tried: Vec<String>,
    /// `"match"`, `"differs"`, `"jmap"` (a JMAP server where the account
    /// has another type) or `"none"`.
    pub outcome: &'static str,
    /// Empty when nothing was found.
    pub rows: Vec<RepairRow>,
}

fn kind_name(kind: Kind) -> &'static str {
    match kind {
        Kind::Jmap => "JMAP",
        Kind::Imap => "IMAP",
        Kind::Pop3 => "POP3",
    }
}

/// The settings as the comparison shows them: type, server, port and
/// security, outgoing server, outgoing port and security.
fn shown(s: &ConnectionSettings) -> [String; 5] {
    let dash = || "\u{2014}".to_owned();
    let secure = |f: &Option<ServerFields>| {
        f.as_ref()
            .map_or_else(dash, |f| format!("{} \u{b7} {}", f.port, f.security))
    };
    let host = |f: &Option<ServerFields>| f.as_ref().map_or_else(dash, |f| f.host.to_lowercase());
    if s.kind == Kind::Jmap {
        let (h, p) = https_host(&s.server);
        return [
            kind_name(s.kind).to_owned(),
            h.to_lowercase(),
            format!("{p} \u{b7} https"),
            dash(),
            dash(),
        ];
    }
    [
        kind_name(s.kind).to_owned(),
        host(&s.incoming),
        secure(&s.incoming),
        host(&s.outgoing),
        secure(&s.outgoing),
    ]
}

/// Each setting as set and as found, with the rows that differ marked.
/// Hosts are compared without regard to case; a JMAP address by its host
/// and port, since the stored address may be the session's own and the
/// discovered one the well-known one.
pub fn compare(current: &ConnectionSettings, found: &ConnectionSettings) -> Vec<RepairRow> {
    let (a, b) = (shown(current), shown(found));
    ["kind", "server", "security", "outgoing", "outgoingSecurity"]
        .into_iter()
        .zip(a.into_iter().zip(b))
        .map(|(key, (current, found))| RepairRow {
            key,
            differs: current != found,
            current,
            found,
        })
        .collect()
}

/// What discovery cannot know stays the account's own: for a POP3 account
/// found as POP3 again, its "leave on the server" choice (an autoconfig
/// file carries none, and the form is prefilled from the found settings).
fn carry_over(current: &ConnectionSettings, mut found: ConnectionSettings) -> ConnectionSettings {
    if current.kind == Kind::Pop3 && found.kind == Kind::Pop3 {
        found.leave_on_server = current.leave_on_server;
        found.leave_days = current.leave_days;
    }
    found
}

/// Polls two futures together and returns both results.
async fn join2<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    use std::task::Poll;
    let mut a = std::pin::pin!(a);
    let mut b = std::pin::pin!(b);
    let (mut ra, mut rb) = (None, None);
    std::future::poll_fn(|cx| {
        if ra.is_none()
            && let Poll::Ready(v) = a.as_mut().poll(cx)
        {
            ra = Some(v);
        }
        if rb.is_none()
            && let Poll::Ready(v) = b.as_mut().poll(cx)
        {
            rb = Some(v);
        }
        if ra.is_some()
            && rb.is_some()
            && let (Some(x), Some(y)) = (ra.take(), rb.take())
        {
            return Poll::Ready((x, y));
        }
        Poll::Pending
    })
    .await
}

/// Repair (card ux-41, slice 2): runs discovery for the account's address,
/// without credentials, while signing in with the current settings, and
/// compares what was found with what is set. Changes nothing: the found
/// settings reach the password only through the change form's Test, after
/// the user has seen the hosts.
///
/// # Errors
///
/// Fails when the account cannot be used, has no address to look up, or
/// has no saved password.
pub async fn repair(app: &App, id: AccountId) -> Result<RepairReport, Failure> {
    let account = own_account(&app.store, id)?;
    let current = split(&account.session_url, &account.username).map_err(Failure::other)?;
    let address = if current.email.trim().is_empty() {
        current.username.trim().to_owned()
    } else {
        current.email.trim().to_owned()
    };
    if !address.contains('@') {
        return Err(Failure::other(
            "This account has no email address to look up. Use Change account settings instead.",
        ));
    }
    let (target, username) = join(&current).map_err(Failure::other)?;
    let password = password_for(app, &account, None).await?;
    let name = (!account.name.contains('@') && !account.name.trim().is_empty())
        .then(|| account.name.clone());
    let ((servers, connected), discovered) = join2(
        sign_in(app, &target, &username, &password, name),
        crate::mail::discover_found(app, &address),
    )
    .await;
    if let Some((backend, _)) = connected {
        close(backend).await;
    }
    let signed_in = servers.iter().all(|s| s.signed_in);
    let (found, tried) = match discovered {
        Ok(d) => match split(&d.session_url, &current.username).map(|f| carry_over(&current, f)) {
            Ok(settings) => (
                Some(FoundSettings {
                    settings,
                    via: d.via.to_owned(),
                }),
                Vec::new(),
            ),
            Err(_) => (None, Vec::new()),
        },
        Err(crate::mail::Miss::NotFound(list)) => (None, list),
        Err(crate::mail::Miss::BadAddress) => (None, Vec::new()),
    };
    let can_use = found
        .as_ref()
        .is_some_and(|f| kinds_for(current.kind).contains(&f.settings.kind));
    let rows = found
        .as_ref()
        .map(|f| compare(&current, &f.settings))
        .unwrap_or_default();
    let outcome = match &found {
        None => "none",
        Some(f) if f.settings.kind == Kind::Jmap && current.kind != Kind::Jmap => "jmap",
        Some(_) if rows.iter().any(|r| r.differs) => "differs",
        Some(_) => "match",
    };
    crate::logging::info(
        "account",
        &format!(
            "account {}: repair: signed in {signed_in}, outcome {outcome}",
            account.id.0
        ),
    );
    Ok(RepairReport {
        address,
        servers,
        signed_in,
        found,
        can_use,
        tried,
        outcome,
        rows,
    })
}

// ---- Save ----

/// The secret-store item a new password waits in until the store holds the
/// settings that go with it (D51, "Saving").
pub fn staging_key(id: AccountId) -> String {
    format!("{}.next", secret_key(id))
}

fn keychain_failure(what: &str, e: &impl std::fmt::Debug) -> Failure {
    Failure::other(format!("Could not {what} in the Keychain ({e:?})."))
}

/// Step 1: the new password goes to the staging item.
async fn stage<S: SecretStore>(
    secrets: &CachedSecrets<S>,
    id: AccountId,
    password: &str,
) -> Result<(), Failure> {
    secrets
        .set(&staging_key(id), password)
        .await
        .map_err(|e| keychain_failure("save the new password", &e))
}

/// Step 3: moves a staged password into place (write, then delete the
/// staging item) and clears the store's mark. Also finishes a swap an
/// earlier run left half done: with the mark set and no staging item, the
/// password was already moved.
async fn finish_swap<S: SecretStore>(
    store: &impl Store,
    secrets: &CachedSecrets<S>,
    id: AccountId,
) -> Result<(), Failure> {
    let staged = staging_key(id);
    if let Some(password) = secrets
        .get(&staged)
        .await
        .map_err(|e| keychain_failure("read the new password", &e))?
    {
        secrets
            .set(&secret_key(id), &password)
            .await
            .map_err(|e| keychain_failure("save the new password", &e))?;
        secrets
            .delete(&staged)
            .await
            .map_err(|e| keychain_failure("remove the staged password", &e))?;
    }
    store
        .clear_pending_secret(id)
        .map_err(|e| Failure::other(store_error(&e)))
}

/// At start-up, finishes what an interrupted save left: a staging item with
/// the store's mark set is moved into place; one without the mark is from a
/// save that never reached the store and is deleted. Errors are logged and
/// the next start tries again.
pub async fn recover<S: SecretStore>(store: &impl Store, secrets: &CachedSecrets<S>) {
    for account in store.accounts().unwrap_or_default() {
        if account.is_linked() {
            continue;
        }
        let id = account.id;
        let result = match store.pending_secret(id) {
            Ok(true) => finish_swap(store, secrets, id).await.map(|()| "finished"),
            Ok(false) => secrets
                .delete(&staging_key(id))
                .await
                .map(|()| "")
                .map_err(|e| keychain_failure("remove the staged password", &e)),
            Err(e) => Err(Failure::other(store_error(&e))),
        };
        match result {
            Ok("") => {}
            Ok(what) => crate::logging::info(
                "account",
                &format!("account {}: password change {what} at start-up", id.0),
            ),
            Err(e) => crate::logging::warn(
                "account",
                &format!(
                    "account {}: password change not finished at start-up: {:?}",
                    id.0, e.kind
                ),
            ),
        }
    }
}

/// What Save did.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveOutcome {
    /// The settings were saved; otherwise `report` says why not.
    pub saved: bool,
    pub report: TestReport,
}

/// Steps 1 to 3 of "Saving": stages a typed password, stores the new
/// settings with the mark, and moves the password into place.
pub(crate) async fn apply<S: SecretStore>(
    store: &impl Store,
    secrets: &CachedSecrets<S>,
    id: AccountId,
    session_url: &str,
    username: &str,
    password: Option<&str>,
) -> Result<(), Failure> {
    if let Some(password) = password {
        stage(secrets, id, password).await?;
    }
    if let Err(e) = store.change_connection(id, session_url, username, password.is_some()) {
        if password.is_some() {
            // Best effort: a staging item without the mark is deleted at
            // the next start anyway.
            let _ = secrets.delete(&staging_key(id)).await;
        }
        return Err(Failure::other(store_error(&e)));
    }
    if password.is_some() {
        finish_swap(store, secrets, id).await?;
    }
    Ok(())
}

/// Saves new connection settings (card ux-41): waits for a running sync,
/// tests the settings again, and saves them when every server signed in.
/// The same mailbox is reconnected; a moved mailbox (or another protocol)
/// is saved only with `choices.switch_mailbox`, and rebuilt (D51, "The
/// rebuild"), except a downloading account moved to another server of its
/// type, whose downloaded mail stays as it is. The account keeps its local
/// id and everything keyed by it.
///
/// # Errors
///
/// Fails when the account cannot be used, the comparison failed, or the
/// store or the Keychain refused a write; the settings are then unchanged
/// unless the message says otherwise.
// The guard is held across awaits on purpose; see `mail::sync`.
#[allow(clippy::await_holding_lock)]
pub async fn save(
    app: &App,
    id: AccountId,
    form: &ConnectionSettings,
    password: Option<&str>,
    choices: &SaveChoices,
) -> Result<SaveOutcome, Failure> {
    let password = typed_for(form, password);
    let password = password.as_deref();
    let _guard = app
        .sync_lock
        .lock()
        .map_err(|_| Failure::other("An earlier sync failed unexpectedly; restart NoMailer."))?;
    let account = own_account(&app.store, id)?;
    let mut tested = run_test(app, &account, form, password, true).await?;
    let moved = tested.report.verdict == Some("moved");
    if !tested.report.passed || (moved && !choices.switch_mailbox) {
        if let Some(backend) = tested.backend.take() {
            close(backend).await;
        }
        return Ok(SaveOutcome {
            saved: false,
            report: tested.report,
        });
    }
    let typed = password.filter(|p| !p.is_empty());
    let result = if !moved {
        apply(
            &app.store,
            &app.secrets,
            id,
            &tested.session_url,
            &tested.username,
            typed,
        )
        .await
    } else if tested.report.restart_downloads {
        restart_downloads(app, id, &mut tested, typed, choices.download_all).await
    } else {
        switch_mailbox(app, &account, &mut tested, typed, choices).await
    };
    if let Some(backend) = tested.backend.take() {
        close(backend).await;
    }
    result?;
    // Sessions signed in with the old settings are not reused.
    crate::mail::forget_sessions(app, id).await;
    if let Ok(Some(changed)) = app.store.account(id) {
        crate::logging::learn_account(&changed);
    }
    crate::logging::info(
        "account",
        &format!(
            "account {}: settings changed ({}, password {})",
            id.0,
            match (moved, tested.report.restart_downloads) {
                (false, _) => "same mailbox",
                (true, true) => "downloads restarted",
                (true, false) => "moved mailbox rebuilt",
            },
            if typed.is_some() { "changed" } else { "kept" }
        ),
    );
    Ok(SaveOutcome {
        saved: true,
        report: tested.report,
    })
}

/// A downloading account (POP3) moved to another server of its type: its
/// downloaded mail becomes local folders, and the new server's mail is
/// either all downloaded (what this computer holds, by `Message-ID` and
/// size, only recorded as seen) or only what arrives from now on. The
/// queue runner is held, and the store's change and the new settings are
/// one transaction.
// The queue guard is held across awaits on purpose, as the sync lock is in
// `save`: this future is driven by `block_on` on a blocking thread.
#[allow(clippy::await_holding_lock)]
async fn restart_downloads(
    app: &App,
    id: AccountId,
    tested: &mut Tested,
    typed: Option<&str>,
    download_all: bool,
) -> Result<(), Failure> {
    use nomailer_core::backend::mail::{ChangesOutcome, MailBackend as _, SyncScope};
    let _queue = crate::runner::QUEUE_LOCK
        .lock()
        .map_err(|_| Failure::other("The outgoing queue failed unexpectedly; restart NoMailer."))?;
    let state = if download_all {
        None
    } else {
        let backend = tested
            .backend
            .as_mut()
            .ok_or_else(|| Failure::other("The new server could not be reached. Try again."))?;
        let empty = backend
            .current_state(&SyncScope::Account)
            .await
            .map_err(|e| Failure::mail(&e))?;
        match backend
            .changes(&SyncScope::Account, &empty)
            .await
            .map_err(|e| Failure::mail(&e))?
        {
            // Everything on the server now counts as already downloaded.
            ChangesOutcome::Changes(c) => Some(c.new_state.0),
            ChangesOutcome::Reset { .. } => None,
        }
    };
    if let Some(password) = typed {
        stage(&app.secrets, id, password).await?;
    }
    let connection = account_change::NewConnection {
        session_url: tested.session_url.clone(),
        username: tested.username.clone(),
        pending_secret: typed.is_some(),
    };
    if let Err(e) = app
        .store
        .restart_downloads(id, state.as_deref(), Some(&connection))
    {
        if typed.is_some() {
            let _ = app.secrets.delete(&staging_key(id)).await;
        }
        return Err(Failure::other(store_error(&e)));
    }
    crate::mail::forget_sessions(app, id).await;
    if typed.is_some() {
        finish_swap(&app.store, &app.secrets, id).await?;
    }
    Ok(())
}

/// Queues again, for their time, the sends the old server gave back.
fn requeue_sends(
    app: &App,
    id: AccountId,
    reopened: &[(nomailer_core::model::DraftId, Option<i64>)],
) {
    use nomailer_core::shell::Clock as _;
    let now = SystemClock.now_unix_millis().div_euclid(1000);
    for (draft, send_at) in reopened {
        let Ok(Some(stored)) = app.store.draft(*draft) else {
            continue;
        };
        let at = send_at.filter(|t| *t > now);
        if let Err(e) = nomailer_core::queue::send_draft_at(
            &app.store,
            &SystemClock,
            *draft,
            stored.content,
            at,
        ) {
            crate::logging::warn(
                "account",
                &format!("account {}: a held send was not queued again: {e:?}", id.0),
            );
        }
    }
}

// The queue guard is held across awaits on purpose, as the sync lock is in
// `save`: this future is driven by `block_on` on a blocking thread.
#[allow(clippy::await_holding_lock)]
/// Switches the account to a moved mailbox (D51, "Rebuilding a moved
/// mailbox"): holds the queue runner, cancels the sends the old server
/// holds while it can still be reached, sorts the queue, and stores the
/// rebuild and the new settings in one transaction, with a typed password
/// swapped in through the staging item around it. Before the runner may
/// run again, sessions of the old server are dropped and the new server's
/// identities are listed, so kept sends go out from the right address; the
/// sends the old server gave back are queued again on every path.
async fn switch_mailbox(
    app: &App,
    account: &Account,
    tested: &mut Tested,
    typed: Option<&str>,
    choices: &SaveChoices,
) -> Result<(), Failure> {
    use nomailer_core::shell::Clock as _;
    let id = account.id;
    let _queue = crate::runner::QUEUE_LOCK
        .lock()
        .map_err(|_| Failure::other("The outgoing queue failed unexpectedly; restart NoMailer."))?;
    let reopened = cancel_old_held_sends(app, id).await;
    let current = kind_of(&account.session_url);
    let plan = async {
        let (mut plan, _) = account_change::sort_queue(
            &app.store,
            id,
            downloads(current),
            SystemClock.now_unix_millis(),
        )
        .map_err(|e| Failure::other(store_error(&e)))?;
        plan.connection = Some(account_change::NewConnection {
            session_url: tested.session_url.clone(),
            username: tested.username.clone(),
            pending_secret: typed.is_some(),
        });
        if let Some(password) = typed {
            stage(&app.secrets, id, password).await?;
        }
        if let Err(e) = account_change::rebuild(&app.store, id, &plan) {
            if typed.is_some() {
                // Best effort: a staging item without the mark is deleted at
                // the next start anyway.
                let _ = app.secrets.delete(&staging_key(id)).await;
            }
            return Err(Failure::other(store_error(&e)));
        }
        Ok(plan)
    }
    .await;
    let plan = match plan {
        Ok(plan) => plan,
        Err(e) => {
            // Nothing was switched: the sends go out as they were meant to.
            requeue_sends(app, id, &reopened);
            return Err(e);
        }
    };
    // Committed: nothing may reach the old server from here on.
    crate::mail::forget_sessions(app, id).await;
    if let Some(backend) = tested.backend.as_mut()
        && let Err(e) = nomailer_core::queue::sync_identities(backend, &app.store, id).await
    {
        crate::logging::warn(
            "account",
            &format!(
                "account {}: identities not listed after the switch: {e:?}",
                id.0
            ),
        );
    }
    requeue_sends(app, id, &reopened);
    let swapped = if typed.is_some() {
        finish_swap(&app.store, &app.secrets, id).await
    } else {
        Ok(())
    };
    let local = app
        .store
        .local_mail_usage(id)
        .map_err(|e| Failure::other(store_error(&e)))?;
    let key = id.0.to_string();
    let _ = app.settings.update(|s| {
        // Folder ids of the old server are gone.
        s.notify_mailboxes.remove(&key);
        s.pending_uploads.retain(|a| *a != id.0);
        if choices.upload_local && local.0 > 0 {
            s.pending_uploads.push(id.0);
        }
    });
    crate::logging::info(
        "account",
        &format!(
            "account {}: switch: held={} refused={} dropped={} sends back={} local={}",
            id.0,
            plan.held.len(),
            plan.refused.len(),
            plan.dropped.len(),
            plan.held_sends.len(),
            local.0
        ),
    );
    swapped
}

/// Cancels the sends the old server holds, with the stored (old) settings;
/// best effort within the sign-in time limit. Returns the drafts made
/// editable again with their send time.
async fn cancel_old_held_sends(
    app: &App,
    id: AccountId,
) -> Vec<(nomailer_core::model::DraftId, Option<i64>)> {
    let held = app
        .store
        .drafts(id)
        .map(|d| d.iter().any(|d| d.held.is_some()))
        .unwrap_or(false);
    if !held {
        return Vec::new();
    }
    let attempt = async {
        let mut old = crate::mail::connect_account(app, id)
            .await
            .map_err(|e| MailError::Network(e.message))?;
        let reopened = nomailer_core::queue::cancel_held_sends(&mut old, &app.store, id)
            .await
            .map_err(|e| MailError::Network(e.0));
        close(old).await;
        reopened
    };
    match timed(attempt).await {
        Ok(reopened) => reopened,
        Err(e) => {
            crate::logging::warn(
                "account",
                &format!(
                    "account {}: held sends not cancelled on the old server: {:?}",
                    id.0,
                    e.kind()
                ),
            );
            Vec::new()
        }
    }
}

/// Makes the held keyword changes whose message the new server now holds
/// (card ux-41, D51), after a sync or a backfill step; wakes the queue when
/// one was made.
pub fn apply_held(app: &App, id: AccountId) {
    match account_change::apply_held_changes(&app.store, &SystemClock, id) {
        Ok(r) if r.applied + r.dropped > 0 => {
            crate::logging::info(
                "account",
                &format!(
                    "account {}: held changes applied={} dropped={} waiting={}",
                    id.0, r.applied, r.dropped, r.waiting
                ),
            );
            if r.applied > 0 {
                app.wake_queue();
            }
        }
        Ok(_) => {}
        Err(e) => crate::logging::warn(
            "account",
            &format!("account {}: held changes: {}", id.0, store_error(&e)),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::HashMap;

    use nomailer_core::model::NewAccount;
    use nomailer_core::shell::secrets::SecretError;
    use nomailer_store_sqlite::SqliteStore;

    use super::*;

    fn run<F: std::future::Future>(f: F) -> F::Output {
        tauri::async_runtime::block_on(f)
    }

    // ---- Repair ----

    fn jmap_form(server: &str) -> ConnectionSettings {
        ConnectionSettings {
            kind: Kind::Jmap,
            server: server.into(),
            username: "user@example.test".into(),
            email: String::new(),
            incoming: None,
            outgoing: None,
            leave_on_server: false,
            leave_days: 0,
        }
    }

    fn differing(rows: &[RepairRow]) -> Vec<&'static str> {
        rows.iter().filter(|r| r.differs).map(|r| r.key).collect()
    }

    #[test]
    fn compare_marks_only_the_rows_that_differ() {
        let current = imap_form();
        assert!(differing(&compare(&current, &current)).is_empty());
        let mut found = imap_form();
        found.incoming.as_mut().unwrap().host = "mail.example.test".into();
        found.outgoing.as_mut().unwrap().security = "tls".into();
        found.outgoing.as_mut().unwrap().port = 465;
        assert_eq!(
            differing(&compare(&current, &found)),
            ["server", "outgoingSecurity"]
        );
    }

    #[test]
    fn compare_ignores_the_case_of_hosts_and_the_path_of_a_jmap_address() {
        let mut found = imap_form();
        found.incoming.as_mut().unwrap().host = "IMAP.Example.Test".into();
        assert!(differing(&compare(&imap_form(), &found)).is_empty());
        let a = jmap_form("https://mail.example.test/jmap/session");
        let b = jmap_form("https://Mail.example.test/.well-known/jmap");
        assert!(differing(&compare(&a, &b)).is_empty());
        let c = jmap_form("https://mail.example.test:8443/.well-known/jmap");
        assert_eq!(differing(&compare(&a, &c)), ["security"]);
    }

    #[test]
    fn compare_a_change_of_server_type_marks_the_type_and_the_servers() {
        let rows = compare(
            &imap_form(),
            &jmap_form("https://mail.example.test/.well-known/jmap"),
        );
        assert_eq!(
            differing(&rows),
            ["kind", "server", "security", "outgoing", "outgoingSecurity"]
        );
        assert_eq!(rows[0].current, "IMAP");
        assert_eq!(rows[0].found, "JMAP");
    }

    #[test]
    fn found_settings_keep_the_accounts_user_name() {
        // As `repair` builds them: the discovered address split with the
        // account's own user name.
        let (target, _) = join(&imap_form()).unwrap();
        let found = split(&target.to_url(), "local-part").unwrap();
        assert_eq!(found.username, "local-part");
        assert_eq!(found.email, "user@example.test");
    }

    #[test]
    fn found_pop3_settings_keep_the_accounts_leave_on_server_choice() {
        let mut current = imap_form();
        current.kind = Kind::Pop3;
        current.leave_on_server = true;
        current.leave_days = 30;
        let mut found = current.clone();
        found.leave_on_server = true;
        found.leave_days = 0;
        let kept = carry_over(&current, found.clone());
        assert_eq!((kept.leave_on_server, kept.leave_days), (true, 30));
        current.leave_on_server = false;
        assert!(!carry_over(&current, found.clone()).leave_on_server);
        // Another type on either side: the found values stand.
        current.kind = Kind::Imap;
        assert_eq!(carry_over(&current, found.clone()), found);
    }

    #[test]
    fn join2_returns_both_results_and_polls_both() {
        let (a, b) = run(join2(
            async {
                tokio::time::sleep(Duration::from_millis(20)).await;
                1
            },
            async { 2 },
        ));
        assert_eq!((a, b), (1, 2));
    }

    // ---- split and join ----

    fn imap_form() -> ConnectionSettings {
        ConnectionSettings {
            kind: Kind::Imap,
            server: String::new(),
            username: "user@example.test".into(),
            email: "user@example.test".into(),
            incoming: Some(ServerFields {
                host: "imap.example.test".into(),
                port: 993,
                security: "tls".into(),
            }),
            outgoing: Some(ServerFields {
                host: "smtp.example.test".into(),
                port: 587,
                security: "starttls".into(),
            }),
            leave_on_server: false,
            leave_days: 0,
        }
    }

    #[test]
    fn imap_settings_split_and_join_back() {
        let form = imap_form();
        let (target, username) = join(&form).unwrap();
        assert!(matches!(target, Target::Imap(_)));
        assert_eq!(username, "user@example.test");
        let url = target.to_url();
        assert!(AccountAddress::is_imap(&url));
        assert_eq!(split(&url, &username).unwrap(), form);
    }

    #[test]
    fn pop3_settings_split_and_join_back() {
        for (leave_on_server, leave_days) in [(false, 0), (true, 0), (true, 30)] {
            let mut form = imap_form();
            form.kind = Kind::Pop3;
            form.incoming = Some(ServerFields {
                host: "pop.example.test".into(),
                port: 110,
                security: "starttls".into(),
            });
            form.leave_on_server = leave_on_server;
            form.leave_days = leave_days;
            let (target, username) = join(&form).unwrap();
            let url = target.to_url();
            assert!(Pop3Address::is_pop3(&url));
            assert_eq!(split(&url, &username).unwrap(), form);
        }
    }

    #[test]
    fn every_stored_form_of_the_address_splits_and_joins_back_unchanged() {
        let imap = |imap: (Security, u16), smtp: (Security, u16), address: &str| {
            AccountAddress {
                imap: Endpoint {
                    host: "imap.example.test".into(),
                    port: imap.1,
                    security: imap.0,
                },
                smtp: Endpoint {
                    host: "[::1]".into(),
                    port: smtp.1,
                    security: smtp.0,
                },
                address: address.into(),
            }
            .to_url()
        };
        let mut urls = Vec::new();
        for imap_sec in [(Security::Tls, 993), (Security::StartTls, 143)] {
            for smtp_sec in [(Security::Tls, 465), (Security::StartTls, 587)] {
                for address in [
                    "user@example.test",
                    "first.last+tag@example.test",
                    "a&b=c%d@example.test",
                    "uni\u{e9}@example.test",
                ] {
                    urls.push(imap(imap_sec, smtp_sec, address));
                }
            }
        }
        urls.push(imap(
            (Security::Tls, 1993),
            (Security::StartTls, 2525),
            "u@example.test",
        ));
        for leave in [Leave::No, Leave::Forever, Leave::Days(7)] {
            for pop in [(Security::Tls, 995), (Security::StartTls, 110)] {
                urls.push(
                    Pop3Address {
                        pop: Endpoint {
                            host: "pop.example.test".into(),
                            port: pop.1,
                            security: pop.0,
                        },
                        smtp: Endpoint {
                            host: "smtp.example.test".into(),
                            port: 587,
                            security: Security::StartTls,
                        },
                        address: "first.last+tag@example.test".into(),
                        leave,
                    }
                    .to_url(),
                );
            }
        }
        for url in urls {
            let form = split(&url, "user@example.test").unwrap();
            let (target, _) = join(&form).unwrap_or_else(|e| panic!("{url}: {e}"));
            assert_eq!(target.to_url(), url);
        }
    }

    #[test]
    fn jmap_settings_split_and_join_back() {
        let form = split(
            "https://mail.example.test/jmap/session",
            "user@example.test",
        )
        .unwrap();
        assert_eq!(form.kind, Kind::Jmap);
        assert_eq!(form.server, "https://mail.example.test/jmap/session");
        assert!(form.incoming.is_none() && form.email.is_empty());
        let (target, username) = join(&form).unwrap();
        assert_eq!(
            target,
            Target::Jmap("https://mail.example.test/jmap/session".into())
        );
        assert_eq!(username, "user@example.test");
    }

    #[test]
    fn join_trims_and_defaults_the_user_name() {
        let mut form = imap_form();
        form.username = "  ".into();
        form.incoming.as_mut().unwrap().host = " imap.example.test ".into();
        let (target, username) = join(&form).unwrap();
        assert_eq!(username, "user@example.test");
        let Target::Imap(a) = target else {
            panic!("an IMAP target")
        };
        assert_eq!(a.imap.host, "imap.example.test");
    }

    #[test]
    fn join_says_what_to_correct() {
        let mut form = imap_form();
        form.incoming.as_mut().unwrap().host = "imap example".into();
        assert_eq!(
            join(&form).unwrap_err(),
            "Enter the IMAP server's host name."
        );
        let mut form = imap_form();
        form.outgoing.as_mut().unwrap().port = 0;
        assert_eq!(
            join(&form).unwrap_err(),
            "Ports are numbers from 1 to 65535."
        );
        let mut form = imap_form();
        form.outgoing.as_mut().unwrap().security = "none".into();
        assert_eq!(
            join(&form).unwrap_err(),
            "Choose SSL/TLS or STARTTLS for each server."
        );
        let mut form = imap_form();
        form.email = "nobody".into();
        assert!(
            join(&form)
                .unwrap_err()
                .starts_with("Enter the sending address")
        );
        let mut form = split("https://mail.example.test", "u").unwrap();
        form.server = " ".into();
        assert_eq!(join(&form).unwrap_err(), "Enter the server address.");
        form.server = "https://mail.example.test".into();
        form.username = String::new();
        assert_eq!(join(&form).unwrap_err(), "Enter the user name.");
    }

    #[test]
    fn server_types_never_change_to_pop3() {
        assert_eq!(kinds_for(Kind::Jmap), [Kind::Jmap, Kind::Imap]);
        assert_eq!(kinds_for(Kind::Imap), [Kind::Jmap, Kind::Imap]);
        assert_eq!(kinds_for(Kind::Pop3), [Kind::Jmap, Kind::Imap, Kind::Pop3]);
    }

    #[test]
    fn https_hosts_and_ports_are_read_from_the_address() {
        assert_eq!(
            https_host("https://mail.example.test/jmap"),
            ("mail.example.test".into(), 443)
        );
        assert_eq!(
            https_host("https://mail.example.test:8443/jmap"),
            ("mail.example.test".into(), 8443)
        );
        assert_eq!(
            https_host("mail.example.test"),
            ("mail.example.test".into(), 443)
        );
    }

    #[test]
    fn errors_are_classified_with_tls_told_apart() {
        let net = MailError::Network("other error".into());
        assert_eq!(classify(&MailError::Authentication, true), "auth");
        assert_eq!(classify(&net, false), "network");
        assert_eq!(classify(&net, true), "tls");
        assert_eq!(
            classify(&MailError::Network("server unavailable".into()), true),
            "server"
        );
        assert_eq!(
            classify(&MailError::Protocol("unexpected".into()), true),
            "server"
        );
        let e = Endpoint {
            host: "imap.example.test".into(),
            port: 143,
            security: Security::StartTls,
        };
        let failed = check_of("incoming", "IMAP", &e).failed(&net, true);
        assert_eq!(failed.kind, Some("tls"));
        assert_eq!(
            failed.message.as_deref(),
            Some(
                "imap.example.test didn't accept a secure connection on port 143 with \
                 STARTTLS. Try SSL/TLS on port 993."
            )
        );
        let smtp = Endpoint {
            host: "smtp.example.test".into(),
            port: 587,
            security: Security::StartTls,
        };
        let refused = check_of("outgoing", "SMTP", &smtp).failed(&MailError::Authentication, true);
        assert!(
            refused
                .message
                .unwrap()
                .starts_with("The SMTP server refused")
        );
        let gone = check_of("outgoing", "SMTP", &smtp).failed(&net, false);
        assert_eq!(
            gone.message.as_deref(),
            Some(
                "Can't reach smtp.example.test on port 587. Check the host name and port, and \
                 that this network allows the connection."
            )
        );
    }

    // ---- the secret-store swap ----

    /// A secret store that can fail its next write or delete, to stop a
    /// save after any step.
    #[derive(Default)]
    struct Flaky {
        items: RefCell<HashMap<String, String>>,
        fail_set: RefCell<Option<String>>,
        fail_delete: RefCell<Option<String>>,
    }

    /// Takes the planned failure when it is for `key`.
    fn fails(plan: &RefCell<Option<String>>, key: &str) -> bool {
        let hit = plan.borrow().as_deref() == Some(key);
        if hit {
            plan.borrow_mut().take();
        }
        hit
    }

    impl SecretStore for Flaky {
        async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
            Ok(self.items.borrow().get(key).cloned())
        }

        async fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
            if fails(&self.fail_set, key) {
                return Err(SecretError::Unavailable("stopped".into()));
            }
            self.items.borrow_mut().insert(key.into(), secret.into());
            Ok(())
        }

        async fn delete(&self, key: &str) -> Result<(), SecretError> {
            if fails(&self.fail_delete, key) {
                return Err(SecretError::Unavailable("stopped".into()));
            }
            self.items.borrow_mut().remove(key);
            Ok(())
        }
    }

    fn setup() -> (SqliteStore, CachedSecrets<Flaky>, AccountId) {
        let store = SqliteStore::open_in_memory().unwrap();
        let id = store
            .create_account(&NewAccount {
                name: "Work".into(),
                session_url: "https://old.example.test/jmap".into(),
                username: "user@example.test".into(),
            })
            .unwrap();
        let secrets = CachedSecrets::new(Flaky::default());
        run(secrets.set(&secret_key(id), "old-password")).unwrap();
        (store, secrets, id)
    }

    /// What a fresh start finds: the Keychain itself, without the cache.
    fn restarted(secrets: CachedSecrets<Flaky>) -> CachedSecrets<Flaky> {
        let fresh = Flaky::default();
        *fresh.items.borrow_mut() = secrets.inner().items.borrow().clone();
        CachedSecrets::new(fresh)
    }

    fn state(
        store: &SqliteStore,
        secrets: &CachedSecrets<Flaky>,
        id: AccountId,
    ) -> (String, Option<String>, bool, String) {
        (
            run(secrets.get(&secret_key(id)))
                .unwrap()
                .unwrap_or_default(),
            run(secrets.get(&staging_key(id))).unwrap(),
            store.pending_secret(id).unwrap(),
            store.account(id).unwrap().unwrap().session_url,
        )
    }

    const NEW: &str = "https://new.example.test/jmap";

    #[test]
    fn a_save_swaps_the_password_and_leaves_no_staging_item() {
        let (store, secrets, id) = setup();
        assert_eq!(id, AccountId(1));
        run(apply(
            &store,
            &secrets,
            id,
            NEW,
            "user@example.test",
            Some("new-password"),
        ))
        .unwrap();
        assert_eq!(
            state(&store, &secrets, id),
            ("new-password".into(), None, false, NEW.into())
        );
    }

    #[test]
    fn a_save_without_a_password_keeps_the_stored_one() {
        let (store, secrets, id) = setup();
        run(apply(&store, &secrets, id, NEW, "other@example.test", None)).unwrap();
        assert_eq!(
            state(&store, &secrets, id),
            ("old-password".into(), None, false, NEW.into())
        );
        assert_eq!(
            store.account(id).unwrap().unwrap().username,
            "other@example.test"
        );
    }

    #[test]
    fn stopped_after_staging_the_old_settings_and_password_stay() {
        // The store write never happened: the staging item is left alone
        // by the run and deleted by the next start.
        let (store, secrets, id) = setup();
        run(stage(&secrets, id, "new-password")).unwrap();
        let secrets = restarted(secrets);
        run(recover(&store, &secrets));
        assert_eq!(
            state(&store, &secrets, id),
            (
                "old-password".into(),
                None,
                false,
                "https://old.example.test/jmap".into()
            )
        );
    }

    #[test]
    fn a_failed_staging_write_changes_nothing() {
        let (store, secrets, id) = setup();
        secrets_inner(&secrets)
            .fail_set
            .replace(Some(staging_key(id)));
        assert!(
            run(apply(
                &store,
                &secrets,
                id,
                NEW,
                "user@example.test",
                Some("new")
            ))
            .is_err()
        );
        assert_eq!(
            state(&store, &secrets, id),
            (
                "old-password".into(),
                None,
                false,
                "https://old.example.test/jmap".into()
            )
        );
    }

    #[test]
    fn stopped_before_the_move_the_next_start_finishes_it() {
        let (store, secrets, id) = setup();
        // Step 3's write fails, as if the app stopped there.
        secrets_inner(&secrets)
            .fail_set
            .replace(Some(secret_key(id)));
        assert!(
            run(apply(
                &store,
                &secrets,
                id,
                NEW,
                "user@example.test",
                Some("new-password")
            ))
            .is_err()
        );
        assert!(store.pending_secret(id).unwrap());
        let secrets = restarted(secrets);
        run(recover(&store, &secrets));
        assert_eq!(
            state(&store, &secrets, id),
            ("new-password".into(), None, false, NEW.into())
        );
    }

    #[test]
    fn stopped_before_deleting_the_staging_item_the_next_start_finishes_it() {
        let (store, secrets, id) = setup();
        secrets_inner(&secrets)
            .fail_delete
            .replace(Some(staging_key(id)));
        assert!(
            run(apply(
                &store,
                &secrets,
                id,
                NEW,
                "user@example.test",
                Some("new-password")
            ))
            .is_err()
        );
        let secrets = restarted(secrets);
        run(recover(&store, &secrets));
        assert_eq!(
            state(&store, &secrets, id),
            ("new-password".into(), None, false, NEW.into())
        );
    }

    #[test]
    fn stopped_before_clearing_the_mark_the_next_start_clears_it() {
        let (store, secrets, id) = setup();
        run(stage(&secrets, id, "new-password")).unwrap();
        store
            .change_connection(id, NEW, "user@example.test", true)
            .unwrap();
        run(secrets.set(&secret_key(id), "new-password")).unwrap();
        run(secrets.delete(&staging_key(id))).unwrap();
        let secrets = restarted(secrets);
        run(recover(&store, &secrets));
        assert_eq!(
            state(&store, &secrets, id),
            ("new-password".into(), None, false, NEW.into())
        );
    }

    fn secrets_inner(secrets: &CachedSecrets<Flaky>) -> &Flaky {
        secrets.inner()
    }
}
