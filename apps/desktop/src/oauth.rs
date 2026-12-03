//! Microsoft 365 and Outlook.com sign-in with OAuth 2.0 (card ux-62, D84).
//! See "Microsoft 365 sign-in (card ux-62, D84)" in the architecture
//! document.
//!
//! The pure parts (PKCE, `state`, the addresses, the answers) are in
//! `nomailer_core::oauth`; this module does the I/O: the listener on the
//! loopback interface that takes the browser's redirect, the code exchange
//! and renewals at the token endpoint, the [`TokenCache`] of access tokens
//! in process memory, and the sign-in commands' state.
//!
//! Secrets (invariant 8): the refresh token is persisted only in the
//! account's OS secret-store item; access tokens live in this process only.
//! No token, code, verifier or `state` is logged, sent to the UI or written
//! to the database; Microsoft's `error_description` is neither logged nor
//! shown (only the error code and the `AADSTS` numbers are logged).

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{Arc, Mutex as StdMutex};
use std::time::Duration;

use nomailer_backend_imap::sign_in::{OAuthProvider, OAuthRefusal, aadsts_codes, oauth_refusal};
use nomailer_core::backend::mail::MailError;
use nomailer_core::oauth::{
    self, AuthorizationRequest, IdClaims, OAuthError, Pkce, Redirect, TokenError, TokenResponse,
};
use nomailer_core::shell::http::{HttpClient, HttpError, HttpRequest};
use nomailer_core::shell::{Clock, Random, SecretStore};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Mutex, Semaphore, mpsc, oneshot};

/// How long the sign-in page may take (D84).
pub const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// The most a request to the loopback listener may hold before its blank
/// line: request line and headers.
const REQUEST_MAX: usize = 8 * 1024;

/// How long one connection to the listener may take to send its request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(10);

/// The most connections the listener serves at once; a further one is
/// closed unanswered, so a local flood cannot exhaust descriptors or tasks.
const CONNECTIONS_MAX: usize = 64;

/// The most a token endpoint answer may hold.
const TOKEN_BODY_MAX: usize = 64 * 1024;

// ---------------------------------------------------------------------------
// The pages the listener serves (design reference `oauth-browser-done`)
// ---------------------------------------------------------------------------

const PAGE_STYLE: &str = "body{margin:0;min-height:100vh;display:grid;place-items:center;\
font:15px/1.5 -apple-system,BlinkMacSystemFont,'Segoe UI',system-ui,sans-serif;\
background:#f5f6f8;color:#1d2330}main{display:grid;justify-items:center;text-align:center;\
gap:10px;max-width:340px;padding:24px}.t{width:40px;height:40px;border-radius:9px;\
background:#2f6fde;color:#fff;display:grid;place-items:center;font-size:23px;font-weight:700}\
.m{width:44px;height:44px;border-radius:50%;display:grid;place-items:center;\
background:#e3ecfb;color:#2458b3}.m.b{background:#fbe5e5;color:#b3261e}\
h1{margin:6px 0 0;font-size:22px;letter-spacing:-.01em}p{margin:0;color:#4b5263}\
small{color:#7a8091;font-size:13px}@media (prefers-color-scheme:dark){body{background:#16181d;\
color:#e8eaf0}.m{background:#22314d;color:#a9c4f5}.m.b{background:#47201f;color:#f2b8b5}\
p{color:#b4b9c6}small{color:#8a90a0}}";

const CHECK: &str = "<svg width=\"22\" height=\"22\" viewBox=\"0 0 16 16\" fill=\"none\" \
stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" stroke-linejoin=\"round\" \
aria-hidden=\"true\"><path d=\"M3.5 8.5l3 3 6-7\"/></svg>";

const CROSS: &str = "<svg width=\"22\" height=\"22\" viewBox=\"0 0 16 16\" fill=\"none\" \
stroke=\"currentColor\" stroke-width=\"2\" stroke-linecap=\"round\" aria-hidden=\"true\">\
<path d=\"M4 4l8 8M12 4l-8 8\"/></svg>";

/// A fixed page: no script, no external resource, nothing from the request.
fn page(done: bool) -> String {
    let (title, mark, class, heading, text) = if done {
        (
            "NoMailer \u{b7} Signed in",
            CHECK,
            "m",
            "You\u{2019}re signed in",
            "You can close this tab and return to NoMailer.",
        )
    } else {
        (
            "NoMailer \u{b7} Sign-in didn\u{2019}t finish",
            CROSS,
            "m b",
            "Sign-in didn\u{2019}t finish",
            "Return to NoMailer for details.",
        )
    };
    format!(
        "<!doctype html><html lang=\"en\"><head><meta charset=\"utf-8\">\
<meta name=\"viewport\" content=\"width=device-width,initial-scale=1\">\
<meta name=\"color-scheme\" content=\"light dark\"><title>{title}</title>\
<style>{PAGE_STYLE}</style></head><body><main><span class=\"t\">n</span>\
<span class=\"{class}\">{mark}</span><h1>{heading}</h1><p>{text}</p><small>NoMailer</small>\
</main></body></html>"
    )
}

fn response(done: bool) -> Vec<u8> {
    let body = page(done);
    let status = if done { "200 OK" } else { "400 Bad Request" };
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\n\
Content-Length: {}\r\nCache-Control: no-store\r\nPragma: no-cache\r\n\
Referrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; frame-ancestors 'none'\r\n\
Connection: close\r\n\r\n{body}",
        body.len()
    )
    .into_bytes()
}

// ---------------------------------------------------------------------------
// The loopback listener
// ---------------------------------------------------------------------------

/// Listeners on the loopback interface at one port of the system's
/// choosing: `127.0.0.1`, and `[::1]` at the same port when it can be had
/// (a browser may resolve `localhost` to either).
pub struct Loopback {
    listeners: Vec<TcpListener>,
    port: u16,
}

impl Loopback {
    /// Binds the listeners.
    ///
    /// # Errors
    ///
    /// When no port on `127.0.0.1` can be had.
    pub async fn bind() -> std::io::Result<Self> {
        let v4 = TcpListener::bind(SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0)).await?;
        let port = v4.local_addr()?.port();
        let mut listeners = vec![v4];
        if let Ok(v6) =
            TcpListener::bind(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), port)).await
        {
            listeners.push(v6);
        }
        Ok(Self { listeners, port })
    }

    /// The redirect address: Microsoft ignores the port of `localhost`
    /// redirects when matching the registered `http://localhost` (D84).
    #[must_use]
    pub fn redirect_uri(&self) -> String {
        format!("http://localhost:{}", self.port)
    }

    #[cfg(test)]
    pub fn port(&self) -> u16 {
        self.port
    }

    /// Answers requests until one carries `state` with a code or an error,
    /// the deadline passes or `cancel` fires. Every request gets a fixed
    /// page; a request with another path or `state`, or none, gets the
    /// failure page and is otherwise ignored, so a page that guesses the
    /// port can neither complete nor end the sign-in.
    pub async fn serve(
        self,
        state: String,
        timeout: Duration,
        cancel: oneshot::Receiver<()>,
    ) -> Served {
        let (tx, mut rx) = mpsc::unbounded_channel::<Event>();
        let state = Arc::new(state);
        let slots = Arc::new(Semaphore::new(CONNECTIONS_MAX));
        let mut tasks = Vec::new();
        for listener in self.listeners {
            let tx = tx.clone();
            let state = Arc::clone(&state);
            let slots = Arc::clone(&slots);
            tasks.push(tauri::async_runtime::spawn(async move {
                loop {
                    let Ok((stream, peer)) = listener.accept().await else {
                        // Out of descriptors or the like: do not spin.
                        tokio::time::sleep(Duration::from_millis(50)).await;
                        continue;
                    };
                    if !peer.ip().is_loopback() {
                        continue;
                    }
                    let Ok(slot) = Arc::clone(&slots).try_acquire_owned() else {
                        continue;
                    };
                    let tx = tx.clone();
                    let state = Arc::clone(&state);
                    tauri::async_runtime::spawn(async move {
                        let _slot = slot;
                        if let Some(answer) = answer_request(stream, &state).await {
                            let _ = tx.send(Event::Answer(answer));
                        }
                    });
                }
            }));
        }
        {
            let tx = tx.clone();
            tasks.push(tauri::async_runtime::spawn(async move {
                if cancel.await.is_ok() {
                    let _ = tx.send(Event::Cancelled);
                }
            }));
        }
        drop(tx);
        let outcome = match tokio::time::timeout(timeout, rx.recv()).await {
            Ok(Some(Event::Answer(Ok(code)))) => Served::Code(code),
            Ok(Some(Event::Answer(Err(e)))) => Served::Error(e),
            Ok(Some(Event::Cancelled) | None) => Served::Cancelled,
            Err(_) => Served::TimedOut,
        };
        // The listeners close with their tasks.
        for task in tasks {
            task.abort();
        }
        outcome
    }
}

enum Event {
    Answer(Result<String, OAuthError>),
    Cancelled,
}

/// How the listener ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Served {
    /// The authorization code.
    Code(String),
    /// The provider's error.
    Error(OAuthError),
    TimedOut,
    Cancelled,
}

/// Reads one request (at most [`REQUEST_MAX`] bytes before the blank line,
/// within [`REQUEST_TIMEOUT`]), answers it with a fixed page and closes the
/// connection. Returns the code or the provider's error when the request is
/// an answer to this sign-in.
async fn answer_request(mut stream: TcpStream, state: &str) -> Option<Result<String, OAuthError>> {
    let head = tokio::time::timeout(REQUEST_TIMEOUT, read_head(&mut stream))
        .await
        .ok()
        .flatten();
    let redirect = head
        .as_deref()
        .and_then(request_query)
        .map_or(Redirect::NotOurs, |q| oauth::parse_redirect(q, state));
    let done = matches!(redirect, Redirect::Code(_));
    let _ = stream.write_all(&response(done)).await;
    let _ = stream.shutdown().await;
    match redirect {
        Redirect::Code(code) => Some(Ok(code)),
        Redirect::Error(e) => Some(Err(e)),
        Redirect::NotOurs => None,
    }
}

/// The request line and headers, or `None` when the connection closes
/// first or they are too long.
async fn read_head(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::new();
    let mut buf = [0u8; 1024];
    loop {
        let n = stream.read(&mut buf).await.ok()?;
        if n == 0 {
            return None;
        }
        head.extend_from_slice(&buf[..n]);
        if let Some(end) = head.windows(4).position(|w| w == b"\r\n\r\n") {
            if end > REQUEST_MAX {
                return None;
            }
            head.truncate(end);
            return String::from_utf8(head).ok();
        }
        if head.len() > REQUEST_MAX + 3 {
            return None;
        }
    }
}

/// The query of a `GET /?…` request line; `None` for another method or
/// path.
fn request_query(head: &str) -> Option<&str> {
    let line = head.lines().next()?;
    let mut parts = line.split(' ');
    let (method, target, version) = (parts.next()?, parts.next()?, parts.next()?);
    if method != "GET" || !version.starts_with("HTTP/1.") || parts.next().is_some() {
        return None;
    }
    let (path, query) = target.split_once('?').unwrap_or((target, ""));
    (path == "/").then_some(query)
}

// ---------------------------------------------------------------------------
// The token endpoint
// ---------------------------------------------------------------------------

/// The provider and client id a token request goes to.
#[derive(Debug, Clone, Copy)]
pub struct Client<'a> {
    pub provider: &'a OAuthProvider,
    pub client_id: &'a str,
    /// The token endpoint; the provider's own outside tests.
    pub token_url: &'a str,
}

impl Client<'static> {
    /// The client of this build for `provider`, `None` without a
    /// registered client id.
    #[must_use]
    pub fn of(provider: &'static OAuthProvider) -> Option<Self> {
        Some(Self {
            provider,
            client_id: provider.client_id()?,
            token_url: provider.token_url,
        })
    }
}

/// Why a token request failed.
#[derive(Debug, PartialEq, Eq)]
pub enum Redeem {
    /// The network or the provider failed; the same request may work later.
    Unavailable(String),
    /// The provider refused the request.
    Refused(OAuthError),
    /// The answer could not be used.
    Malformed(&'static str),
}

impl Redeem {
    /// The error a connection reports: a refused grant needs the user
    /// (kind `auth`, "Sign in again…"); an unreachable or failing provider
    /// is a network failure that keeps everything.
    #[must_use]
    pub fn mail_error(&self) -> MailError {
        match self {
            Self::Unavailable(what) => MailError::Network(what.clone()),
            Self::Refused(e) if oauth_refusal(e) == OAuthRefusal::Temporary => {
                MailError::Network("the sign-in service is unavailable".into())
            }
            Self::Refused(_) => MailError::Authentication,
            Self::Malformed(what) => MailError::Protocol((*what).into()),
        }
    }
}

/// Posts a form to the token endpoint and reads the answer.
async fn redeem<H: HttpClient>(
    http: &H,
    client: &Client<'_>,
    body: String,
) -> Result<TokenResponse, Redeem> {
    let answer = http
        .send(HttpRequest {
            method: "POST".into(),
            url: client.token_url.to_owned(),
            headers: vec![
                (
                    "Content-Type".into(),
                    "application/x-www-form-urlencoded".into(),
                ),
                ("Accept".into(), "application/json".into()),
            ],
            body: body.into_bytes(),
            max_body: Some(TOKEN_BODY_MAX),
        })
        .await
        .map_err(|e| {
            Redeem::Unavailable(match e {
                HttpError::Network(kind) => kind,
                HttpError::Timeout => "timed out".into(),
            })
        })?;
    if answer.status >= 500 {
        return Err(Redeem::Unavailable(format!(
            "the sign-in service answered {}",
            answer.status
        )));
    }
    if answer.body.len() > TOKEN_BODY_MAX {
        return Err(Redeem::Malformed("an answer too long"));
    }
    oauth::parse_token_response(answer.status, &answer.body).map_err(|e| match e {
        TokenError::Refused(e) => {
            log_refusal("token", &e);
            Redeem::Refused(e)
        }
        TokenError::Malformed(what) => Redeem::Malformed(what),
    })
}

/// Logs an error code and its `AADSTS` numbers, never the description.
pub fn log_refusal(step: &str, e: &OAuthError) {
    crate::logging::warn(
        "oauth",
        &format!(
            "{step} refused: {} {:?}",
            e.error
                .chars()
                .filter(char::is_ascii_alphanumeric)
                .take(40)
                .collect::<String>(),
            aadsts_codes(e)
        ),
    );
}

/// Trades the authorization code for tokens (RFC 6749 section 4.1.3 with
/// the PKCE verifier).
pub async fn exchange_code<H: HttpClient>(
    http: &H,
    client: &Client<'_>,
    code: &str,
    redirect_uri: &str,
    verifier: &str,
) -> Result<TokenResponse, Redeem> {
    let body = oauth::code_exchange_body(
        code,
        client.client_id,
        redirect_uri,
        verifier,
        client.provider.scopes,
    );
    redeem(http, client, body).await
}

// ---------------------------------------------------------------------------
// Access tokens in process memory
// ---------------------------------------------------------------------------

struct Cached {
    token: String,
    /// Milliseconds since the epoch.
    expires_at: i64,
}

/// The access tokens of OAuth accounts, held in process memory only
/// (invariant 8), one entry per account. One renewal runs per account at a
/// time; other callers wait for its result. Deliberately no `Debug`.
#[derive(Default)]
pub struct TokenCache {
    entries: StdMutex<HashMap<i64, Arc<Mutex<Option<Cached>>>>>,
}

impl TokenCache {
    fn slot(&self, account: i64) -> Arc<Mutex<Option<Cached>>> {
        let mut entries = self
            .entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        Arc::clone(entries.entry(account).or_default())
    }

    /// Drops the account's access token (refused sign-in, removal).
    pub fn forget(&self, account: i64) {
        self.entries
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .remove(&account);
    }

    /// Puts a token just received from a sign-in.
    pub async fn put(&self, account: i64, token: &TokenResponse, now_ms: i64) {
        *self.slot(account).lock().await = Some(Cached {
            token: token.access_token.clone(),
            expires_at: oauth::expires_at(now_ms, token.expires_in),
        });
    }

    /// An access token valid for at least five more minutes. When the cached
    /// one is not, or is `refused` (the server refused it although it had
    /// not expired), the refresh token in the secret store under `key` is
    /// redeemed first. A rotated refresh token is written to the secret
    /// store before the new access token is used; when that write fails the
    /// old one is kept, which stays valid until its own expiry (D84).
    ///
    /// # Errors
    ///
    /// [`MailError::Authentication`] when there is no refresh token or the
    /// provider refused it (the user must sign in again), a network error
    /// when the provider could not be reached; see [`Redeem::mail_error`].
    #[allow(clippy::too_many_arguments)]
    pub async fn access_token<S: SecretStore, H: HttpClient, K: Clock>(
        &self,
        account: i64,
        key: &str,
        secrets: &S,
        http: &H,
        clock: &K,
        client: &Client<'_>,
        refused: Option<&str>,
    ) -> Result<String, MailError> {
        let slot = self.slot(account);
        let mut cached = slot.lock().await;
        if let Some(c) = cached.as_ref() {
            let stale =
                refused.is_some_and(|r| oauth::constant_time_eq(r.as_bytes(), c.token.as_bytes()));
            if !stale && !oauth::needs_renewal(clock.now_unix_millis(), c.expires_at) {
                return Ok(c.token.clone());
            }
        }
        *cached = None;
        let refresh = secrets
            .get(key)
            .await
            .map_err(|_| MailError::Network("the Keychain could not be read".into()))?
            .filter(|t| !t.is_empty())
            .ok_or(MailError::Authentication)?;
        let body = oauth::refresh_body(&refresh, client.client_id, client.provider.scopes);
        let answer = redeem(http, client, body).await.map_err(|e| {
            crate::logging::warn(
                "oauth",
                &format!("account {account}: renewing the sign-in failed"),
            );
            e.mail_error()
        })?;
        if let Some(rotated) = answer.refresh_token.as_deref()
            && rotated != refresh
            && secrets.set(key, rotated).await.is_err()
        {
            crate::logging::warn(
                "oauth",
                &format!(
                    "account {account}: keeping the earlier sign-in; the Keychain refused the new one"
                ),
            );
        }
        let now = clock.now_unix_millis();
        *cached = Some(Cached {
            token: answer.access_token.clone(),
            expires_at: oauth::expires_at(now, answer.expires_in),
        });
        Ok(answer.access_token)
    }
}

// ---------------------------------------------------------------------------
// One sign-in at a time
// ---------------------------------------------------------------------------

/// What a sign-in is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Purpose {
    /// Adding the account at `server` (an IMAP address) for `email`.
    Add { server: String, email: String },
    /// Signing the account in again; `email` is its address.
    Again { account: i64, email: String },
}

impl Purpose {
    #[must_use]
    pub fn email(&self) -> &str {
        match self {
            Self::Add { email, .. } | Self::Again { email, .. } => email,
        }
    }
}

/// Tokens of a completed browser step, waiting for the mailbox check.
pub struct Redeemed {
    pub token: TokenResponse,
    pub claims: IdClaims,
    /// When the token was received, milliseconds since the epoch.
    pub received: i64,
}

/// The running sign-in. Deliberately no `Debug`: it holds secrets.
pub struct Running {
    pub id: u64,
    pub purpose: Purpose,
    /// The authorization address, for Open the page again.
    pub url: String,
    pub redirect_uri: String,
    pub verifier: String,
    pub served: Option<tauri::async_runtime::JoinHandle<Served>>,
    pub cancel: Option<oneshot::Sender<()>>,
    pub redeemed: Option<Redeemed>,
}

/// The sign-in state of the app: one sign-in at a time (D84).
#[derive(Default)]
pub struct SignIns {
    running: Mutex<Option<Running>>,
    next: StdMutex<u64>,
    /// The address whose last attempt ended with "needs an administrator's
    /// approval", so a following `AADSTS65004` reads as "came back after
    /// asking" (D84).
    after_admin: StdMutex<Option<String>>,
}

impl SignIns {
    /// Starts a sign-in: binds the listener, builds the authorization
    /// address and serves it in the background. A running sign-in is
    /// cancelled first. Returns the address to open.
    ///
    /// # Errors
    ///
    /// When no loopback port can be had.
    pub async fn start(
        &self,
        purpose: Purpose,
        provider: &OAuthProvider,
        client_id: &str,
        random: &impl Random,
        timeout: Duration,
    ) -> std::io::Result<String> {
        self.cancel().await;
        let loopback = Loopback::bind().await?;
        let redirect_uri = loopback.redirect_uri();
        let pkce = Pkce::new(random);
        let state = oauth::new_state(random);
        let url = oauth::authorization_url(&AuthorizationRequest {
            endpoint: provider.authorize_url,
            client_id,
            redirect_uri: &redirect_uri,
            scopes: provider.scopes,
            state: &state,
            challenge: &pkce.challenge,
            login_hint: Some(purpose.email()),
            extra: provider.extra,
        });
        let (cancel, cancelled) = oneshot::channel();
        let served = tauri::async_runtime::spawn(loopback.serve(state, timeout, cancelled));
        let id = {
            let mut next = self
                .next
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            *next += 1;
            *next
        };
        *self.running.lock().await = Some(Running {
            id,
            purpose,
            url: url.clone(),
            redirect_uri,
            verifier: pkce.verifier,
            served: Some(served),
            cancel: Some(cancel),
            redeemed: None,
        });
        Ok(url)
    }

    #[cfg(test)]
    pub async fn with_running_id(&self) -> u64 {
        self.running.lock().await.as_ref().map_or(0, |r| r.id)
    }

    /// The address of the running sign-in, for Open the page again.
    pub async fn url(&self) -> Option<String> {
        self.running.lock().await.as_ref().map(|r| r.url.clone())
    }

    /// Ends the sign-in `id` if it is still the running one. A step that
    /// finds its own sign-in failed uses this, so it never ends a newer
    /// sign-in started meanwhile.
    pub async fn cancel_id(&self, id: u64) {
        let mut running = self.running.lock().await;
        if running.as_ref().is_some_and(|r| r.id == id)
            && let Some(mut r) = running.take()
            && let Some(cancel) = r.cancel.take()
        {
            let _ = cancel.send(());
        }
    }

    /// Ends the running sign-in, if any, and forgets its secrets.
    pub async fn cancel(&self) {
        if let Some(mut running) = self.running.lock().await.take()
            && let Some(cancel) = running.cancel.take()
        {
            let _ = cancel.send(());
        }
    }

    /// Takes the listener of the running sign-in, to wait on it without
    /// holding the lock; `None` when none runs or another caller waits.
    pub async fn take_served(&self) -> Option<(u64, tauri::async_runtime::JoinHandle<Served>)> {
        let mut running = self.running.lock().await;
        let r = running.as_mut()?;
        Some((r.id, r.served.take()?))
    }

    /// Runs `f` on the running sign-in when it is still `id`.
    pub async fn with<T>(&self, id: u64, f: impl FnOnce(&mut Running) -> T) -> Option<T> {
        let mut running = self.running.lock().await;
        running.as_mut().filter(|r| r.id == id).map(f)
    }

    /// The running sign-in, taken out (finishing it).
    pub async fn take(&self) -> Option<Running> {
        self.running.lock().await.take()
    }

    /// Puts a sign-in taken out with [`SignIns::take`] back, so the user can
    /// finish it with another choice; dropped when another has started
    /// meanwhile.
    pub async fn put_back(&self, running: Running) {
        let mut slot = self.running.lock().await;
        if slot.is_none() {
            *slot = Some(running);
        }
    }

    /// Records whether the last attempt for `email` ended with "needs an
    /// administrator's approval".
    pub fn note_admin(&self, email: &str, admin: bool) {
        let mut after = self
            .after_admin
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        *after = admin.then(|| email.to_ascii_lowercase());
    }

    /// Whether the last attempt for `email` ended with "needs an
    /// administrator's approval".
    #[must_use]
    pub fn was_admin(&self, email: &str) -> bool {
        self.after_admin
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .as_deref()
            .is_some_and(|e| e.eq_ignore_ascii_case(email))
    }
}

/// The app's OAuth state.
#[derive(Default)]
pub struct OAuth {
    pub tokens: TokenCache,
    pub sign_ins: SignIns,
}

#[cfg(test)]
#[path = "oauth_tests.rs"]
mod tests;
