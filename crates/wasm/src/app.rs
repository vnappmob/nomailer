//! Glue between the exported functions and the core, as `mail.rs` is on
//! desktop: connects to an account with its password from memory, runs the
//! sync engine, and runs the operation queue in the page.
//!
//! Everything runs on the browser's one thread. Network work that writes to
//! the store (sync, server search, older messages, the queue) takes [`Busy`]
//! so that two of them never interleave their changes.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;

use std::rc::Rc;
use std::time::Duration;
use wasm_bindgen::JsCast;

use nomailer_backend_jmap::discovery::probe;
use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::mail::{ErrorKind, MailBackend, MailError, MailboxRole};
use nomailer_core::backend::pim::{Availability, PimBackend, PimKind};
use nomailer_core::backend::submit::MailSubmission as _;
use nomailer_core::compose::ReplyMode;
use nomailer_core::message::{RenderOptions, RenderedMessage, render_as};
use nomailer_core::model::{
    Account, AccountId, EmailId, EmailListItem, MailboxId, NewAccount, SearchFilters, secret_key,
};
use nomailer_core::pim::ops as pim_ops;
use nomailer_core::queue::{self, QueueError};
use nomailer_core::search;
use nomailer_core::shell::log::{Level, Log};
use nomailer_core::shell::persistence::StoreError;
use nomailer_core::shell::{Clock, SecretStore, Store};
use nomailer_core::sync::{
    BackfillStep, SyncError, SyncReport, backfill_step, load_older, raw_message, sync_account,
};
use nomailer_store_mem::MemStore;

use crate::dto::DiscoveredServerDto;
use crate::log::MemoryLog;
use crate::oauth::{self, BearerError, TokenError, TokenSource};
use crate::shell::{BrowserClock, BrowserRandom, FetchHttp, MemorySecrets, window};

/// How often a waiting task looks again whether the lock is free.
const LOCK_POLL: Duration = Duration::from_millis(50);

/// Longest sleep of the queue runner between checks.
const QUEUE_POLL: Duration = Duration::from_secs(1);

pub struct App {
    pub store: MemStore,
    http: FetchHttp,
    secrets: MemorySecrets,
    busy: Cell<bool>,
    #[cfg_attr(test, allow(dead_code))]
    queue_running: Cell<bool>,
    /// Called with an account id after the queue synced it by itself.
    pub on_changed: RefCell<Option<js_sys::Function>>,
    /// Returns a promise of a valid OAuth access token; set by the page,
    /// which owns the tokens.
    pub token_provider: RefCell<Option<js_sys::Function>>,
    /// Accounts whose server sends meeting invitations for calendar writes,
    /// as the last sync found (the capability, not the protocol).
    pub(crate) scheduling: RefCell<HashSet<i64>>,
    /// Per account, the longest delay in seconds the server holds a message
    /// for sending later, as the last sync found (card p4-13).
    pub(crate) delayed_send: RefCell<std::collections::HashMap<i64, u64>>,
    /// Accounts whose server returns delivery receipts, as the last sync
    /// found (card p4-14).
    pub(crate) delivery_receipts: RefCell<std::collections::HashSet<i64>>,
    /// Per account, the most attachment bytes one message may carry, as the
    /// last sync found (card p4-20).
    pub(crate) attachment_limit: RefCell<std::collections::HashMap<i64, u64>>,
    /// The last log lines, for the problem report.
    pub log: MemoryLog,
    /// The push tasks, one per account (card p4-11).
    pub push: crate::push::Tasks,
    /// Called with `{accountId, error}` as JSON text after a sync the page
    /// started by itself failed, or succeeded again after a failure.
    pub on_sync_error: RefCell<Option<js_sys::Function>>,
}

/// Kept in place of a password for an account that signs in with OAuth. It
/// is not a secret: the tokens never enter this module except for the
/// length of one request.
const OAUTH_MARKER: &str = "oauth:browser";

thread_local! {
    static APP: Rc<App> = Rc::new(App {
        store: MemStore::new(),
        http: FetchHttp,
        secrets: MemorySecrets::default(),
        busy: Cell::new(false),
        queue_running: Cell::new(false),
        on_changed: RefCell::new(None),
        token_provider: RefCell::new(None),
        scheduling: RefCell::new(HashSet::new()),
        delayed_send: RefCell::new(std::collections::HashMap::new()),
        delivery_receipts: RefCell::new(std::collections::HashSet::new()),
        attachment_limit: RefCell::new(std::collections::HashMap::new()),
        log: MemoryLog::default(),
        push: crate::push::Tasks::default(),
        on_sync_error: RefCell::new(None),
    });
}

#[must_use]
pub fn app() -> Rc<App> {
    APP.with(Rc::clone)
}

impl App {
    /// Whether the account signed in through the browser's OAuth flow
    /// rather than with a password.
    #[must_use]
    pub fn signs_in_with_server(&self, id: AccountId) -> bool {
        self.secrets.holds(&secret_key(id), OAUTH_MARKER)
    }

    /// Whether the account's server sends meeting invitations, as the last
    /// sync found; `false` before the first sync.
    #[must_use]
    pub fn can_schedule(&self, id: AccountId) -> bool {
        self.scheduling.borrow().contains(&id.0)
    }

    fn remember_delayed_send(&self, id: AccountId, backend: &JmapMailBackend<FetchHttp>) {
        let mut limits = self.attachment_limit.borrow_mut();
        match backend.attachment_limit() {
            Some(max) => {
                limits.insert(id.0, max);
            }
            None => {
                limits.remove(&id.0);
            }
        }
        drop(limits);
        let mut map = self.delayed_send.borrow_mut();
        match backend.delayed_send_limit() {
            Some(max) => {
                map.insert(id.0, max);
            }
            None => {
                map.remove(&id.0);
            }
        }
    }

    fn remember_delivery_receipts(&self, id: AccountId, backend: &JmapMailBackend<FetchHttp>) {
        let mut set = self.delivery_receipts.borrow_mut();
        if backend.delivery_receipts() {
            set.insert(id.0);
        } else {
            set.remove(&id.0);
        }
    }

    fn remember_scheduling(&self, id: AccountId, backend: &JmapMailBackend<FetchHttp>) {
        let can = backend
            .pim_capabilities(PimKind::Calendar)
            .is_some_and(|c| c.server_scheduling);
        let mut set = self.scheduling.borrow_mut();
        if can {
            set.insert(id.0);
        } else {
            set.remove(&id.0);
        }
    }
}

/// Held while network work writes to the store.
struct Busy(Rc<App>);

impl Drop for Busy {
    fn drop(&mut self) {
        self.0.busy.set(false);
    }
}

async fn busy(app: &Rc<App>) -> Busy {
    while app.busy.get() {
        BrowserClock.sleep(LOCK_POLL).await;
    }
    app.busy.set(true);
    Busy(Rc::clone(app))
}

// ---- user-facing error text, as on desktop -----------------------------------

pub fn mail_error(e: &MailError) -> String {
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

pub fn store_error(e: &StoreError) -> String {
    format!("The local mail store failed: {}.", e.0)
}

pub fn queue_error(e: &QueueError) -> String {
    match e {
        QueueError::Store(e) => store_error(e),
        QueueError::NotFound => "The draft or message no longer exists.".into(),
        QueueError::NotEditable => "The message is already being sent.".into(),
        QueueError::Invalid(why) => format!("{why}."),
    }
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

// ---- accounts ------------------------------------------------------------------

/// The web client is served from the JMAP server's origin (see "Signing in
/// and CORS"), so the only server it looks for is the page's own.
pub async fn discover_server(app: &App, email: &str) -> Result<DiscoveredServerDto, String> {
    if nomailer_backend_jmap::discovery::email_domain(email).is_none() {
        return Err("That does not look like an email address.".into());
    }
    let location = window()
        .map(|w| w.location())
        .ok_or("The page's address could not be read.")?;
    let origin = location
        .origin()
        .map_err(|_| "The page's address could not be read.")?;
    let host = location.hostname().unwrap_or_default();
    match probe(&app.http, &format!("{origin}/.well-known/jmap")).await {
        Ok(url) => Ok(DiscoveredServerDto {
            session_url: url,
            host,
            via: "the server this page is served from".into(),
        }),
        Err(why) => Err(format!(
            "No mail server answers at the address of this page ({why}). The web client must be served from your mail server's address."
        )),
    }
}

pub async fn add_account(
    app: &App,
    server: &str,
    username: &str,
    password: &str,
) -> Result<Account, String> {
    let credentials = Credentials {
        username: username.to_owned(),
        password: password.to_owned(),
    };
    let backend = JmapMailBackend::connect(app.http, server, &credentials)
        .await
        .map_err(|e| mail_error(&e))?;
    let id = app
        .store
        .create_account(&NewAccount {
            name: username.to_owned(),
            session_url: backend.client().session().url.clone(),
            username: username.to_owned(),
        })
        .map_err(|e| store_error(&e))?;
    app.secrets
        .set(&secret_key(id), password)
        .await
        .map_err(|_| "The password could not be kept.".to_owned())?;
    account(app, id)
}

/// Adds an account that signed in with OAuth; the page's token provider
/// supplies the access token.
pub async fn add_account_oauth(app: &App, server: &str, username: &str) -> Result<Account, String> {
    let backend = oauth::connect_bearer(app.http, server, &PageTokens(app))
        .await
        .map_err(|e| match e {
            BearerError::Token(e) => e.message,
            BearerError::Mail(e) => mail_error(&e),
        })?;
    let id = app
        .store
        .create_account(&NewAccount {
            name: username.to_owned(),
            session_url: backend.client().session().url.clone(),
            username: username.to_owned(),
        })
        .map_err(|e| store_error(&e))?;
    app.secrets
        .set(&secret_key(id), OAUTH_MARKER)
        .await
        .map_err(|_| "The sign-in could not be kept.".to_owned())?;
    account(app, id)
}

/// The page's sign-in session as the core's token source.
struct PageTokens<'a>(&'a App);

impl TokenSource for PageTokens<'_> {
    async fn token(&self, rejected: Option<&str>) -> Result<String, TokenError> {
        access_token(self.0, rejected).await
    }
}

/// A valid access token from the page, which renews it when needed, or at
/// once when `rejected` is the token it holds.
async fn access_token(app: &App, rejected: Option<&str>) -> Result<String, TokenError> {
    let refused = |message: &str| TokenError {
        message: message.to_owned(),
        transient: false,
    };
    let provider = app
        .token_provider
        .borrow()
        .clone()
        .ok_or_else(|| refused("Signing in with the server is not set up in this page."))?;
    let argument = rejected.map_or(
        wasm_bindgen::JsValue::UNDEFINED,
        wasm_bindgen::JsValue::from,
    );
    let promise = provider
        .call1(&wasm_bindgen::JsValue::NULL, &argument)
        .map_err(|_| refused("You are not signed in. Sign in again."))?;
    let value = wasm_bindgen_futures::JsFuture::from(js_sys::Promise::resolve(&promise))
        .await
        .map_err(|e| {
            // The page marks the errors after which the sign-in still holds
            // (no connection to the token endpoint, a server error).
            let transient = js_sys::Reflect::get(&e, &"transient".into())
                .ok()
                .and_then(|v| v.as_bool());
            let message = e
                .dyn_ref::<js_sys::Error>()
                .map(|err| String::from(err.message()));
            TokenError::from_page(transient, message)
        })?;
    value
        .as_string()
        .ok_or_else(|| refused("You are not signed in. Sign in again."))
}

pub async fn remove_account(app: &Rc<App>, id: AccountId) -> Result<(), String> {
    let _busy = busy(app).await;
    let account = account(app, id)?;
    // A linked account uses its parent's password and goes away when the
    // owner stops sharing (cards p4-16, p4-17).
    if account.is_linked() {
        return Err(
            "This mailbox is shared with you by its owner; it goes away when they stop sharing it."
                .to_owned(),
        );
    }
    app.push.stop(id.0);
    for linked in app.store.accounts().map_err(|e| store_error(&e))? {
        if linked.parent == Some(id) {
            app.push.stop(linked.id.0);
        }
    }
    let _ = app.secrets.delete(&account.secret_key()).await;
    app.store.delete_account(id).map_err(|e| store_error(&e))
}

/// Replaces the password of an account that signed in with one, after the
/// server accepted the new one (card ux-05). Nothing changes when the
/// sign-in fails.
pub async fn update_password(app: &Rc<App>, id: AccountId, password: &str) -> Result<(), Failure> {
    if password.is_empty() {
        return Err("Enter the new password.".to_owned().into());
    }
    let account = account(app, id)?;
    let stored = app.secrets.get(&account.secret_key()).await.ok().flatten();
    if stored.as_deref() == Some(OAUTH_MARKER) {
        return Err(
            "This account signs in with the server; sign in again instead."
                .to_owned()
                .into(),
        );
    }
    let credentials = Credentials {
        username: account.username.clone(),
        password: password.to_owned(),
    };
    JmapMailBackend::connect(app.http, &account.session_url, &credentials)
        .await
        .map_err(|e| Failure {
            kind: e.kind(),
            message: mail_error(&e),
        })?;
    app.secrets
        .set(&account.secret_key(), password)
        .await
        .map_err(|_| Failure::from("The password could not be kept.".to_owned()))?;
    queue::retry_after_sign_in(&app.store, &BrowserClock, id)
        .map_err(|e| Failure::from(queue_error(&e)))?;
    run_queue(app);
    Ok(())
}

fn account(app: &App, id: AccountId) -> Result<Account, String> {
    app.store
        .account(id)
        .map_err(|e| store_error(&e))?
        .ok_or_else(|| "The account no longer exists.".into())
}

/// Why the account could not be reached.
#[cfg_attr(test, allow(dead_code))]
struct ConnectError {
    message: String,
    kind: ErrorKind,
    transient: bool,
}

/// A user-facing error with its kind, as the bridge rejects with it (card
/// ux-05).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    pub kind: ErrorKind,
    pub message: String,
}

impl From<String> for Failure {
    fn from(message: String) -> Self {
        Self {
            kind: ErrorKind::Other,
            message,
        }
    }
}

async fn connect_with(
    app: &App,
    account: &Account,
) -> Result<JmapMailBackend<FetchHttp>, ConnectError> {
    let password = app
        .secrets
        .get(&account.secret_key())
        .await
        .ok()
        .flatten()
        .ok_or_else(|| ConnectError {
            message: "The password for this account is not known in this tab. Remove the account and add it again.".into(),
            kind: ErrorKind::Other,
            transient: false,
        })?;
    let connected = if password == OAUTH_MARKER {
        match oauth::connect_bearer(app.http, &account.session_url, &PageTokens(app)).await {
            Ok(backend) => Ok(backend),
            Err(BearerError::Token(e)) => {
                return Err(ConnectError {
                    kind: e.kind(),
                    transient: e.transient,
                    message: e.message,
                });
            }
            Err(BearerError::Mail(e)) => Err(e),
        }
    } else {
        let credentials = Credentials {
            username: account.username.clone(),
            password,
        };
        JmapMailBackend::connect(app.http, &account.session_url, &credentials).await
    };
    // A linked account (cards p4-16, p4-17) is another account of the same
    // session, reached with the parent's credentials.
    let connected = connected.and_then(|b| match &account.remote_account {
        Some(remote) => b.for_account(remote),
        None => Ok(b),
    });
    connected.map_err(|e| ConnectError {
        transient: e.is_transient(),
        kind: e.kind(),
        message: mail_error(&e),
    })
}

pub(crate) async fn connect(
    app: &App,
    id: AccountId,
) -> Result<JmapMailBackend<FetchHttp>, String> {
    let account = account(app, id)?;
    connect_with(app, &account).await.map_err(|e| e.message)
}

// ---- mail ------------------------------------------------------------------------

pub async fn sync(app: &Rc<App>, id: AccountId) -> Result<SyncReport, Failure> {
    let report = {
        let _busy = busy(app).await;
        let account = account(app, id)?;
        app.log.learn_account(&account);
        let mut backend = connect_with(app, &account).await.map_err(|e| {
            app.log.log(
                Level::Warn,
                "sync",
                &format!("account {}: {}", id.0, e.message),
            );
            Failure {
                kind: e.kind,
                message: e.message,
            }
        })?;
        let report = sync_account(&mut backend, &app.store, id)
            .await
            .map_err(|e| {
                app.log.log(
                    Level::Warn,
                    "sync",
                    &format!("account {} failed: {e:?}", id.0),
                );
                Failure {
                    kind: e.kind(),
                    message: sync_error(&e),
                }
            })?;
        app.log.log(
            Level::Info,
            "sync",
            &format!(
                "account {}: full={} stored={} removed={}",
                id.0, report.full, report.stored, report.removed
            ),
        );
        // New messages of muted conversations leave the Inbox (card p4-22,
        // D46), through the queue, which runs after the sync.
        match nomailer_core::mute::apply(&app.store, &BrowserClock, id) {
            Ok(a) if a.archived + a.marked_read > 0 => app.log.log(
                Level::Info,
                "sync",
                &format!(
                    "account {}: muted archived={} read={}",
                    id.0, a.archived, a.marked_read
                ),
            ),
            Ok(_) => {}
            Err(e) => app
                .log
                .log(Level::Warn, "sync", &format!("account {}: mute: {e}", id.0)),
        }
        // Snoozed mail whose time has come returns to the Inbox (card
        // ux-56, D61), through the queue.
        if let Ok(woken) = nomailer_core::snooze::wake(
            &app.store,
            &BrowserClock,
            Some(id),
            BrowserClock.now_unix_millis(),
        ) && !woken.is_empty()
        {
            app.log.log(
                Level::Info,
                "sync",
                &format!("account {}: snoozed back={}", id.0, woken.len()),
            );
        }
        // The mail is in; a missing identity list only delays sending, and
        // the next sync tries again.
        let _ = queue::sync_identities(&mut backend, &app.store, id).await;
        // Likewise for the automatic reply settings and the rules.
        let _ = queue::sync_auto_replies(&mut backend, &app.store, id).await;
        let _ = queue::sync_rules(&mut backend, &app.store, &BrowserClock, id).await;
        // And for templates and quick text (card ux-57).
        let _ = nomailer_core::templates::sync(&mut backend, &app.store, id).await;
        app.remember_scheduling(id, &backend);
        app.remember_delayed_send(id, &backend);
        app.remember_delivery_receipts(id, &backend);
        // The mailbox quota (card p4-15); a failed read keeps the stored one.
        let _ = nomailer_core::sync::refresh_quota(&mut backend, &app.store, id).await;
        // Accounts others share with the user, and the names of the people
        // the user shares with (cards p4-16, p4-17). The UI reads the
        // account list again after every sync.
        if let Err(e) = nomailer_core::share::refresh_sharing(&mut backend, &app.store, id).await {
            app.log.log(
                Level::Warn,
                "sync",
                &format!("account {}: sharing: {e}", id.0),
            );
        }
        // The organization's directory (card p4-21), at most every 12
        // hours; a failure keeps the stored listing.
        {
            use nomailer_core::shell::Clock;
            if let Err(e) = nomailer_core::directory::refresh(
                &mut backend,
                &app.store,
                id,
                crate::shell::BrowserClock.now_unix_millis(),
                false,
            )
            .await
            {
                app.log.log(
                    Level::Warn,
                    "sync",
                    &format!("account {}: directory: {e}", id.0),
                );
            }
        }
        // Calendars and contacts likewise: the next sync tries again.
        let _ = nomailer_core::pim::sync::sync_calendars_and_contacts(&mut backend, &app.store, id)
            .await;
        report
    };
    // Push (and with it the first sync) for linked accounts found now.
    for linked in app.store.accounts().unwrap_or_default() {
        if linked.parent == Some(id) {
            watch(app, linked.id);
        }
    }
    // The credentials work, so waiting changes may go now.
    let _ = app
        .store
        .wake_operations(id, BrowserClock.now_unix_millis());
    run_queue(app);
    Ok(report)
}

/// A message for the reading pane. The web client keeps no remote-image
/// settings (D52): images load only when the reader asks for this message
/// (`show_images`, not remembered), and never in Junk. Returns the message
/// and whether the message is in Junk.
pub async fn load_message(
    app: &Rc<App>,
    email: EmailId,
    show_images: bool,
    text_links: bool,
) -> Result<(RenderedMessage, bool), String> {
    let raw = raw(app, email).await?;
    let junk = in_junk(app, email).map_err(|e| store_error(&e))?;
    // In Junk every web link asks first (card ux-101); the web client has
    // no navigation policy, so such a link opens nothing there unless the
    // page takes over the click.
    let mut message = render_as(
        &raw,
        RenderOptions {
            allow_images: show_images && !junk,
            place: nomailer_core::links::Placement { junk, own: false },
            text_links,
        },
    );
    if message.unsubscribe.is_some() && !may_unsubscribe(app, email).map_err(|e| store_error(&e))? {
        message.unsubscribe = None;
    }
    Ok((message, junk))
}

/// Whether Unsubscribe may be offered for a stored email (card ux-59):
/// not junk, not in Deleted Items, not in a linked account.
pub fn may_unsubscribe(app: &Rc<App>, email: EmailId) -> Result<bool, StoreError> {
    nomailer_core::unsubscribe::may_offer_stored(&app.store, email)
}

/// Whether a stored email is in a mailbox with the role Junk.
fn in_junk(app: &Rc<App>, email: EmailId) -> Result<bool, StoreError> {
    let Some(locator) = app.store.email_locator(email)? else {
        return Ok(false);
    };
    let ids = app.store.email_mailboxes(email)?;
    Ok(app
        .store
        .mailboxes(locator.account)?
        .iter()
        .any(|m| m.role == Some(MailboxRole::Junk) && ids.contains(&m.remote_id)))
}

/// The raw message, from the store or fetched and kept.
pub async fn raw(app: &Rc<App>, email: EmailId) -> Result<Vec<u8>, String> {
    if let Some(raw) = app.store.raw_body(email).map_err(|e| store_error(&e))? {
        return Ok(raw);
    }
    let locator = app
        .store
        .email_locator(email)
        .map_err(|e| store_error(&e))?
        .ok_or("The message no longer exists.")?;
    let mut backend = connect(app, locator.account).await?;
    raw_message(
        &mut backend,
        &app.store,
        email,
        BrowserClock.now_unix_millis().div_euclid(1000),
    )
    .await
    .map_err(|e| sync_error(&e))
}

/// Creates a reply or forward draft, fetching the original if needed.
pub async fn create_reply(
    app: &Rc<App>,
    email: EmailId,
    mode: ReplyMode,
) -> Result<queue::ReplyCreated, String> {
    let raw = raw(app, email).await?;
    // The web client states no per-account limit; the default applies.
    queue::create_reply_within(
        &app.store,
        &BrowserRandom,
        &BrowserClock,
        email,
        &raw,
        mode,
        |_| queue::MAX_ATTACHMENT_BYTES,
    )
    .map_err(|e| queue_error(&e))
}

pub async fn search_server(
    app: &Rc<App>,
    id: AccountId,
    text: &str,
    filters: &SearchFilters,
) -> Result<Vec<EmailListItem>, String> {
    let _busy = busy(app).await;
    let mut backend = connect(app, id).await?;
    search::server(&mut backend, &app.store, id, text, filters)
        .await
        .map_err(|e| sync_error(&e))
}

pub async fn older(app: &Rc<App>, mailbox: MailboxId) -> Result<(usize, bool), String> {
    let _busy = busy(app).await;
    let account = app
        .store
        .mailbox(mailbox)
        .map_err(|e| store_error(&e))?
        .ok_or("The folder no longer exists.")?
        .account;
    let mut backend = connect(app, account).await?;
    older_page(&mut backend, &app.store, account, mailbox)
        .await
        .map_err(|e| sync_error(&e))
}

/// Lists one more page of the open folder (D49, slice 5): the web client
/// does not download in the background, so the folder fills as the list
/// is scrolled. Returns the number of summaries stored and whether the
/// folder is now listed to the end. A backend that cannot list ids
/// falls back to the date-based older page.
async fn older_page<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    mailbox: MailboxId,
) -> Result<(usize, bool), SyncError> {
    let stored = store.mailbox(mailbox)?.ok_or(SyncError::NotFound)?;
    if stored.backfill_done {
        return Ok((0, true));
    }
    match backfill_step(backend, store, account, Some(mailbox)).await {
        // The focus comes first in the backfill's order, so a step for
        // another folder means this one was done meanwhile.
        Ok(BackfillStep::More {
            mailbox: m,
            stored,
            done,
        }) if m == mailbox => Ok((stored, done)),
        Ok(BackfillStep::More { .. } | BackfillStep::Done) => Ok((0, true)),
        Ok(BackfillStep::Waiting) => Ok((0, false)),
        Err(SyncError::Unsupported(_)) => load_older(backend, store, mailbox).await,
        Err(e) => Err(e),
    }
}

/// The account's folders as the UI shows them, with how many messages of
/// each are stored.
pub fn mailbox_list(app: &App, account: AccountId) -> Result<Vec<crate::dto::MailboxDto>, String> {
    let list = app.store.mailboxes(account).map_err(|e| store_error(&e))?;
    let counts = app
        .store
        .mailbox_stored_counts(account)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .collect();
    Ok(crate::dto::mailboxes(list, &counts))
}

// ---- the operation queue -------------------------------------------------------

/// Starts the queue runner unless it runs already. It sends what is due,
/// sleeps until the next operation is due (checking every second, so a new
/// change is picked up), and stops when nothing is pending.
pub fn run_queue(app: &Rc<App>) {
    // Unit tests run natively, where there is no event loop to spawn on.
    #[cfg(test)]
    let _ = app;
    #[cfg(not(test))]
    start_queue(app);
}

#[cfg(not(test))]
fn start_queue(app: &Rc<App>) {
    if app.queue_running.replace(true) {
        return;
    }
    let app = Rc::clone(app);
    wasm_bindgen_futures::spawn_local(async move {
        loop {
            let now = BrowserClock.now_unix_millis();
            let Ok(next) = app.store.next_due() else {
                break;
            };
            match next {
                None => break,
                Some(due) if due <= now => run_due_accounts(&app, now).await,
                Some(due) => {
                    let wait = u64::try_from(due - now).unwrap_or(0);
                    BrowserClock
                        .sleep(Duration::from_millis(wait).min(QUEUE_POLL))
                        .await;
                }
            }
        }
        app.queue_running.set(false);
    });
}

#[cfg_attr(test, allow(dead_code))]
async fn run_due_accounts(app: &Rc<App>, now: i64) {
    let Ok(due) = app.store.due_operations(now) else {
        BrowserClock.sleep(QUEUE_POLL).await;
        return;
    };
    let mut accounts: Vec<AccountId> = due.iter().map(|o| o.account).collect();
    accounts.sort();
    accounts.dedup();
    for id in accounts {
        let changed = {
            let _busy = busy(app).await;
            let Ok(account) = account(app, id) else {
                continue;
            };
            let mut backend = match connect_with(app, &account).await {
                Ok(backend) => backend,
                Err(ConnectError {
                    message, transient, ..
                }) => {
                    app.log.learn_account(&account);
                    app.log.log(
                        Level::Warn,
                        "queue",
                        &format!("account {}: postponed: {message}", id.0),
                    );
                    let _ = queue::postpone_due(&app.store, &BrowserClock, id, &message, transient);
                    continue;
                }
            };
            // Mail operations first, then calendar and contact ones, which
            // share the operations table but run in their own loop.
            let result = match queue::run_due(&mut backend, &app.store, &BrowserClock, id).await {
                Ok(mail) => pim_ops::run_due(&mut backend, &app.store, &BrowserClock, id)
                    .await
                    .map(|pim| mail.changed_server() || pim.changed_server()),
                Err(e) => Err(e),
            };
            match result {
                Ok(changed) => changed,
                Err(e) => {
                    app.log.learn_account(&account);
                    app.log
                        .log(Level::Warn, "queue", &format!("account {}: {e:?}", id.0));
                    BrowserClock.sleep(QUEUE_POLL).await;
                    false
                }
            }
        };
        if changed {
            // Show the server's result; a failed sync shows on the next one.
            if sync_quietly(app, id).await {
                notify_changed(app, id);
            }
        }
    }
}

#[cfg_attr(test, allow(dead_code))]
async fn sync_quietly(app: &Rc<App>, id: AccountId) -> bool {
    let _busy = busy(app).await;
    let Ok(mut backend) = connect(app, id).await else {
        return false;
    };
    let ok = sync_account(&mut backend, &app.store, id).await.is_ok();
    let _ =
        nomailer_core::pim::sync::sync_calendars_and_contacts(&mut backend, &app.store, id).await;
    ok
}

#[cfg_attr(test, allow(dead_code))]
fn notify_changed(app: &App, id: AccountId) {
    if let Some(handler) = app.on_changed.borrow().as_ref() {
        #[allow(clippy::cast_precision_loss)]
        let id = id.0 as f64;
        let _ = handler.call1(&wasm_bindgen::JsValue::NULL, &id.into());
    }
}

// ---- push (card p4-11) ------------------------------------------------------------

/// Starts push for an account unless it runs already. The task ends when
/// the account is removed.
pub fn watch(app: &Rc<App>, id: AccountId) {
    let Some(generation) = app.push.start(id.0) else {
        return;
    };
    // Unit tests run natively, where there is no event loop to spawn on.
    #[cfg(test)]
    let _ = generation;
    #[cfg(not(test))]
    {
        let page = Page {
            app: Rc::clone(app),
            id,
            generation,
            failed: Cell::new(false),
        };
        wasm_bindgen_futures::spawn_local(async move {
            crate::push::run(&page).await;
        });
    }
}

/// Tells the account's push task that its sign-in works again.
pub fn enable_push(app: &App, id: AccountId) {
    app.push.enable(id.0);
}

/// An open push stream: the body's reader and the read in flight, which a
/// wait that timed out leaves for the next one, so no chunk is lost.
#[cfg_attr(test, allow(dead_code))]
pub struct OpenStream {
    reader: web_sys::ReadableStreamDefaultReader,
    pending: Option<js_sys::Promise>,
}

/// One account's push task in the page.
#[cfg_attr(test, allow(dead_code))]
struct Page {
    app: Rc<App>,
    id: AccountId,
    generation: u64,
    /// The last sync or stream this task started failed and the page was
    /// told; the next success tells it the error is gone.
    failed: Cell<bool>,
}

#[cfg_attr(test, allow(dead_code))]
impl Page {
    fn tell(&self, outcome: Result<(), &Failure>) {
        let failed_before = self.failed.replace(outcome.is_err());
        let error = match outcome {
            Err(f) => serde_json::json!({ "kind": f.kind.as_str(), "message": f.message }),
            Ok(()) if failed_before => serde_json::Value::Null,
            Ok(()) => return,
        };
        let event = serde_json::json!({ "accountId": self.id.0, "error": error }).to_string();
        if let Some(handler) = self.app.on_sync_error.borrow().as_ref() {
            let _ = handler.call1(&wasm_bindgen::JsValue::NULL, &event.into());
        }
    }

    fn note(&self, level: Level, text: &str) {
        self.app
            .log
            .log(level, "push", &format!("account {}: {text}", self.id.0));
    }

    fn refused(&self) -> crate::push::OpenError {
        self.note(Level::Warn, "push stopped: sign-in refused");
        self.tell(Err(&Failure {
            kind: ErrorKind::Auth,
            message: mail_error(&MailError::Authentication),
        }));
        crate::push::OpenError::Refused
    }
}

impl crate::push::Host for Page {
    type Stream = OpenStream;

    fn now(&self) -> i64 {
        BrowserClock.now_unix_millis()
    }

    fn jitter(&self) -> f64 {
        use nomailer_core::shell::Random;
        let mut bytes = [0u8; 4];
        BrowserRandom.fill_bytes(&mut bytes);
        f64::from(u32::from_le_bytes(bytes)) / (f64::from(u32::MAX) + 1.0)
    }

    fn running(&self) -> bool {
        self.app.push.is_current(self.id.0, self.generation)
            && self.app.store.account(self.id).ok().flatten().is_some()
    }

    fn visible(&self) -> bool {
        self.app.push.visible()
    }

    fn take_enable(&self) -> bool {
        self.app.push.take_enable(self.id.0)
    }

    async fn sync(&self) {
        let outcome = sync(&self.app, self.id).await;
        self.tell(outcome.as_ref().map(|_| ()));
        notify_changed(&self.app, self.id);
    }

    async fn open(&self) -> Result<(OpenStream, String), crate::push::OpenError> {
        use crate::push::OpenError;
        use crate::shell::{Opened, open_stream};
        let Ok(account) = account(&self.app, self.id) else {
            return Err(OpenError::Unavailable);
        };
        let backend = match connect_with(&self.app, &account).await {
            Ok(backend) => backend,
            Err(e) if e.transient => return Err(OpenError::Failed),
            Err(e) => {
                self.note(Level::Warn, "push stopped: the account cannot be reached");
                self.tell(Err(&Failure {
                    kind: e.kind,
                    message: e.message,
                }));
                return Err(OpenError::Unavailable);
            }
        };
        let types = crate::push::push_types();
        let Some(mut request) = backend
            .client()
            .event_source_request(&types, nomailer_core::push::PING_SECONDS)
        else {
            self.note(Level::Info, "the server offers no event stream");
            return Err(OpenError::Unavailable);
        };
        let remote = backend.client().session().account_id.clone();
        let mut opened = open_stream(&request).await;
        // A token the server refuses here was accepted for the session a
        // moment ago (revoked, or expired early): renew it once.
        if let Ok(Opened::Status(401 | 403)) = opened {
            let bearer = request
                .headers
                .iter()
                .find(|(k, _)| k == "Authorization")
                .and_then(|(_, v)| v.strip_prefix("Bearer "))
                .map(str::to_owned);
            if let Some(rejected) = bearer {
                match access_token(&self.app, Some(&rejected)).await {
                    Ok(token) => {
                        for (k, v) in &mut request.headers {
                            if k == "Authorization" {
                                *v = format!("Bearer {token}");
                            }
                        }
                        opened = open_stream(&request).await;
                    }
                    Err(e) if e.transient => return Err(OpenError::Failed),
                    Err(_) => return Err(self.refused()),
                }
            }
        }
        match opened {
            Ok(Opened::Stream(reader)) => Ok((
                OpenStream {
                    reader,
                    pending: None,
                },
                remote,
            )),
            Ok(Opened::Status(401 | 403)) => Err(self.refused()),
            Ok(Opened::NoBody) => {
                self.note(Level::Info, "the browser cannot read a stream; polling");
                Err(OpenError::Unavailable)
            }
            Ok(Opened::Status(_) | Opened::NotEvents) | Err(_) => {
                self.note(Level::Info, "push stream could not be opened; will retry");
                Err(OpenError::Failed)
            }
        }
    }

    async fn wait(&self, stream: Option<&mut OpenStream>, until: i64) -> crate::push::Wake {
        use crate::push::Wake;
        use wasm_bindgen_futures::JsFuture;
        let millis = (until - self.now()).clamp(0, crate::push::MAX_WAIT_MS);
        let push = &self.app.push;
        let id = self.id.0;
        let timer = crate::shell::timer(i32::try_from(millis).unwrap_or(i32::MAX), |resolve| {
            push.set_waker(id, resolve);
        });
        let Some(open) = stream else {
            let _ = JsFuture::from(timer).await;
            return Wake::Timeout;
        };
        let read = open
            .pending
            .get_or_insert_with(|| open.reader.read())
            .clone();
        let race = js_sys::Promise::race(&js_sys::Array::of2(&read, &timer));
        match JsFuture::from(race).await {
            Err(_) => {
                open.pending = None;
                Wake::Ended
            }
            // The timer and the wake resolve with nothing.
            Ok(value) if value.is_undefined() => Wake::Timeout,
            Ok(result) => {
                open.pending = None;
                let done = js_sys::Reflect::get(&result, &"done".into())
                    .ok()
                    .and_then(|d| d.as_bool())
                    .unwrap_or(true);
                let chunk = js_sys::Reflect::get(&result, &"value".into())
                    .ok()
                    .and_then(|v| v.dyn_into::<js_sys::Uint8Array>().ok());
                match chunk {
                    Some(bytes) if !done => Wake::Data(bytes.to_vec()),
                    _ => Wake::Ended,
                }
            }
        }
    }

    fn close(&self, stream: OpenStream) {
        let _ = stream.reader.cancel();
    }
}

/// Free/busy of `addresses` from the server (a read on a user action, like
/// server search; nothing is stored, so no lock is taken). Every address is
/// not available when the account cannot be reached.
pub async fn availability(
    app: &App,
    id: AccountId,
    addresses: &[String],
    own: &[String],
    from: i64,
    until: i64,
) -> Vec<Availability> {
    let none = || vec![Availability::NotAvailable; addresses.len()];
    let Ok(mut backend) = connect(app, id).await else {
        return none();
    };
    backend
        .availability(addresses, own, from, until)
        .await
        .unwrap_or_else(|_| none())
}

/// Creates a folder: it exists locally at once and on the server through the
/// queue. Returns it as the folder list shows it.
pub fn create_mailbox(
    app: &Rc<App>,
    account: i64,
    name: &str,
    parent: Option<i64>,
) -> Result<Option<crate::dto::MailboxDto>, String> {
    let created = queue::create_mailbox(
        &app.store,
        &BrowserClock,
        AccountId(account),
        name,
        parent.map(MailboxId),
    )
    .map_err(|e| queue_error(&e))?;
    run_queue(app);
    Ok(mailbox_list(app, created.account)?
        .into_iter()
        .find(|m| m.is(created.id.0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pim::testutil::account as test_account;

    #[test]
    fn a_new_folder_exists_at_once_under_its_parent() {
        let (app, id) = test_account();
        let top = create_mailbox(&app, id.0, "  Projects ", None)
            .unwrap()
            .unwrap();
        let json = serde_json::to_value(&top).unwrap();
        assert_eq!(json["name"], "Projects");
        assert_eq!(json["parentId"], serde_json::Value::Null);
        let child = create_mailbox(&app, id.0, "2027", Some(top.id()))
            .unwrap()
            .unwrap();
        assert_eq!(
            serde_json::to_value(&child).unwrap()["parentId"],
            json["id"]
        );
        assert_eq!(app.store.mailboxes(id).unwrap().len(), 2);
    }

    #[test]
    fn folders_report_how_far_their_list_is_downloaded() {
        let (app, id) = test_account();
        crate::pim::testutil::message(&app, id, b"Subject: a\r\n\r\nb\r\n");
        let mailbox = app.store.mailboxes(id).unwrap()[0].id;
        let list = |app: &App| serde_json::to_value(mailbox_list(app, id).unwrap()).unwrap();
        let first = list(&app);
        assert_eq!(first[0]["backfill"]["stored"], 1);
        assert_eq!(first[0]["backfill"]["done"], false);
        app.store
            .set_mailbox_backfill(mailbox, Some("5:0"), true)
            .unwrap();
        assert_eq!(list(&app)[0]["backfill"]["done"], true);
    }

    #[test]
    fn a_blank_folder_name_is_refused() {
        let (app, id) = test_account();
        let err = create_mailbox(&app, id.0, "   ", None).unwrap_err();
        assert!(err.contains("Enter a name"));
    }
}
