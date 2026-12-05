//! Calendar subscriptions in the desktop shell (card l-01, D59): an
//! account without mail whose one calendar is a published iCalendar file.
//!
//! The full address is the account's secret, under its usual secret key;
//! the account row keeps `ics://<host>`. The log redactor learns the
//! address before anything is fetched. Refresh runs from the account's
//! background thread (the push thread's fallback timer) when the interval
//! the file asks for has passed, and at once on Refresh now. See "Calendar
//! subscriptions (card l-01, D59)" in the architecture document.

use std::collections::HashMap;
use std::sync::Mutex;

use nomailer_backend_ics::feed::MIN_REFRESH;
use nomailer_backend_ics::{Address, Preview};
use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
use nomailer_core::backend::mail::{
    ChangeTracking, ChangesOutcome, EmailChange, EmailPage, EmailSummary, MailBackend,
    MailCapabilities, MailChanges, MailError, PageCursor, PageRequest, RemoteEmailId,
    RemoteMailbox, RemoteMailboxId, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::pim::{
    ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind, RemoteCollection,
    RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::backend::sieve::SieveScripts;
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, WriteCheckpoint,
    WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::model::{Account, AccountId, NewAccount, secret_key};
use nomailer_core::pim::PimStore;
use nomailer_core::shell::{Clock, SecretStore as _, Store};
use nomailer_core::sync::SyncReport;
use serde_json::{Map, Value};

use crate::http::ReqwestHttp;
use crate::mail::{App, Failure, mail_error, store_error};
use crate::platform::SystemClock;

/// The subscription backend on the shell's HTTP client.
pub type IcsSubscription = nomailer_backend_ics::Subscription<ReqwestHttp>;

/// The DAV backend on the shell's HTTP client (card p5-15, D83).
pub type DavPim = nomailer_backend_dav::DavAccount<ReqwestHttp>;

/// The calendars and contacts of an account without mail.
pub enum NoMailPim {
    /// A calendar subscription (card l-01, D59).
    Ics(Box<IcsSubscription>),
    /// A CalDAV and CardDAV account (card p5-15, D83).
    Dav(Box<DavPim>),
}

/// An account without mail (a calendar subscription or a CalDAV and
/// CardDAV account) as an account backend: the core's mail traits answer
/// that there is no mail, so the forwarding in `backend.rs` stays uniform;
/// every mail path skips such an account before it gets this far.
pub struct NoMailBackend {
    inner: NoMailPim,
    capabilities: MailCapabilities,
}

/// Forwards a call to the backend inside.
macro_rules! inner {
    ($self:ident, $b:ident => $call:expr) => {
        match &mut $self.inner {
            NoMailPim::Ics($b) => $call,
            NoMailPim::Dav($b) => $call,
        }
    };
}

impl NoMailBackend {
    /// What a DAV account's sync left out, for the log.
    pub fn dav_skipped(&self) -> Option<nomailer_backend_dav::Skipped> {
        match &self.inner {
            NoMailPim::Dav(b) => Some(b.skipped()),
            NoMailPim::Ics(_) => None,
        }
    }

    /// A DAV account's address with what its sync learned (card p5-15,
    /// slice 4: whether the server schedules).
    pub fn dav_address(&self) -> Option<&nomailer_backend_dav::DavAddress> {
        match &self.inner {
            NoMailPim::Dav(b) => Some(b.address()),
            NoMailPim::Ics(_) => None,
        }
    }

    pub fn new(inner: NoMailPim) -> Self {
        Self {
            inner,
            capabilities: MailCapabilities {
                mailboxes: false,
                email_in_several_mailboxes: false,
                sync_scope: SyncScopeKind::Account,
                change_tracking: ChangeTracking::Exact,
                custom_keywords: false,
                stable_mailbox_ids: false,
                server_preview: false,
                server_threads: false,
                server_search: false,
                list_by_date: false,
                list_ids: false,
            },
        }
    }
}

/// Whether an account's backend provides the Mail group: every kind but a
/// calendar subscription and a CalDAV and CardDAV account. Known from the
/// stored server address, so the UI can tell before the first sync.
#[must_use]
pub fn provides_mail(session_url: &str) -> bool {
    !nomailer_backend_ics::is_subscription(session_url)
        && !nomailer_backend_dav::is_dav(session_url)
}

const NO_MAIL: &str = "mail in an account without mail";

fn no_mail() -> MailError {
    MailError::Unsupported(NO_MAIL)
}

impl MailBackend for NoMailBackend {
    fn capabilities(&self) -> &MailCapabilities {
        &self.capabilities
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Err(no_mail())
    }

    async fn list_emails(
        &mut self,
        _mailbox: &RemoteMailboxId,
        _page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        Err(no_mail())
    }

    async fn get_emails(&mut self, _ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Err(no_mail())
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(no_mail())
    }

    async fn fetch_raws(
        &mut self,
        _ids: &[RemoteEmailId],
        _max_bytes: u64,
    ) -> Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError> {
        Err(no_mail())
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Err(no_mail())
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        Err(no_mail())
    }

    async fn list_ids(
        &mut self,
        _mailbox: &RemoteMailboxId,
        _cursor: Option<&PageCursor>,
        _limit: u32,
    ) -> Result<nomailer_core::backend::mail::IdPage, MailError> {
        Err(no_mail())
    }
}

impl MailChanges for NoMailBackend {
    async fn change_email(
        &mut self,
        _email: &RemoteEmailId,
        _change: &EmailChange,
    ) -> Result<(), MailError> {
        Err(no_mail())
    }
}

impl MailSubmission for NoMailBackend {
    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        Err(no_mail())
    }

    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        Err(no_mail())
    }

    async fn save_draft(
        &mut self,
        _message: &OutgoingMessage,
        _folders: &Folders,
        _earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        Err(no_mail())
    }

    async fn send(
        &mut self,
        _message: &OutgoingMessage,
        _folders: &Folders,
        _earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        Err(no_mail())
    }

    async fn discard_draft(
        &mut self,
        _message_id: &str,
        _earlier: Earlier<'_>,
    ) -> Result<(), MailError> {
        Err(no_mail())
    }
}

impl AutoReplies for NoMailBackend {
    fn auto_replies_supported(&self) -> bool {
        false
    }

    async fn get_auto_replies(&mut self) -> Result<AutoReplySettings, MailError> {
        Err(no_mail())
    }

    async fn set_auto_replies(&mut self, _settings: &AutoReplySettings) -> Result<(), MailError> {
        Err(no_mail())
    }
}

impl SieveScripts for NoMailBackend {}

impl MailImport for NoMailBackend {
    async fn create_mailbox(
        &mut self,
        _name: &str,
        _parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailboxId, MailError> {
        Err(no_mail())
    }

    async fn import_emails(
        &mut self,
        _emails: Vec<ImportRequest>,
    ) -> Result<Vec<ImportResult>, MailError> {
        Err(no_mail())
    }
}

impl PimBackend for NoMailBackend {
    fn pim_capabilities(&self, kind: PimKind) -> Option<PimCapabilities> {
        match &self.inner {
            NoMailPim::Ics(b) => b.pim_capabilities(kind),
            NoMailPim::Dav(b) => b.pim_capabilities(kind),
        }
    }

    async fn list_collections(
        &mut self,
        kind: PimKind,
    ) -> Result<Vec<RemoteCollection>, MailError> {
        inner!(self, b => b.list_collections(kind).await)
    }

    async fn object_state(&mut self, kind: PimKind) -> Result<SyncToken, MailError> {
        inner!(self, b => b.object_state(kind).await)
    }

    async fn list_objects(
        &mut self,
        kind: PimKind,
        after: Option<&PageCursor>,
        limit: u32,
    ) -> Result<ObjectPage, MailError> {
        inner!(self, b => b.list_objects(kind, after, limit).await)
    }

    async fn get_objects(
        &mut self,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> Result<Vec<RemoteObject>, MailError> {
        inner!(self, b => b.get_objects(kind, ids).await)
    }

    async fn object_changes(
        &mut self,
        kind: PimKind,
        since: &SyncToken,
    ) -> Result<ObjectChangesOutcome, MailError> {
        inner!(self, b => b.object_changes(kind, since).await)
    }

    async fn find_object(
        &mut self,
        kind: PimKind,
        uid: &str,
    ) -> Result<Option<RemoteObjectId>, MailError> {
        inner!(self, b => b.find_object(kind, uid).await)
    }

    async fn create_object(
        &mut self,
        kind: PimKind,
        collections: &[RemoteCollectionId],
        body: &Map<String, Value>,
        notify: bool,
    ) -> Result<RemoteObjectId, MailError> {
        inner!(self, b => b.create_object(kind, collections, body, notify).await)
    }

    async fn update_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        collections: Option<&[RemoteCollectionId]>,
        patch: &Map<String, Value>,
        notify: bool,
    ) -> Result<(), MailError> {
        inner!(self, b => b.update_object(kind, id, collections, patch, notify).await)
    }

    fn moved_id(&mut self, kind: PimKind, id: &RemoteObjectId) -> Option<RemoteObjectId> {
        inner!(self, b => b.moved_id(kind, id))
    }

    async fn set_collection_color(
        &mut self,
        kind: PimKind,
        id: &RemoteCollectionId,
        color: &str,
    ) -> Result<(), MailError> {
        inner!(self, b => b.set_collection_color(kind, id, color).await)
    }

    async fn create_collection(
        &mut self,
        kind: PimKind,
        name: &str,
    ) -> Result<RemoteCollectionId, MailError> {
        inner!(self, b => b.create_collection(kind, name).await)
    }

    async fn create_collection_keyed(
        &mut self,
        kind: PimKind,
        name: &str,
        key: &str,
    ) -> Result<RemoteCollectionId, MailError> {
        inner!(self, b => b.create_collection_keyed(kind, name, key).await)
    }

    async fn destroy_object(
        &mut self,
        kind: PimKind,
        id: &RemoteObjectId,
        notify: bool,
    ) -> Result<(), MailError> {
        inner!(self, b => b.destroy_object(kind, id, notify).await)
    }
}

/// Builds the backend of a stored subscription from its secret, the full
/// address. Nothing is fetched yet.
///
/// # Errors
///
/// The stored address cannot be read.
pub fn connect(app: &App, account: &Account, secret: &str) -> Result<NoMailBackend, MailError> {
    let address = Address::parse(secret)?;
    // Before the first fetch, so nothing the fetch logs can carry it.
    crate::logging::learn_subscription(address.url());
    let since = app
        .store
        .pim_object_state(account.id, PimKind::Calendar)
        .ok()
        .flatten();
    Ok(NoMailBackend::new(NoMailPim::Ics(Box::new(
        nomailer_backend_ics::Subscription::new(
            app.http.clone(),
            address,
            account.name.clone(),
            since.as_deref(),
            SystemClock.now_unix_millis(),
        ),
    ))))
}

/// Teaches the log redactor the address of every subscription, at start,
/// before any thread can log a line about one (card l-01). A secret that
/// cannot be read is skipped; `connect` learns it before the first fetch.
pub async fn learn_addresses(app: &App) {
    for account in app.store.accounts().unwrap_or_default() {
        if !nomailer_backend_ics::is_subscription(&account.session_url) {
            continue;
        }
        if let Ok(Some(secret)) = app.secrets.get(&account.secret_key()).await {
            crate::logging::learn_subscription(&secret);
            if let Ok(address) = Address::parse(&secret) {
                crate::logging::learn_subscription(address.url());
            }
        }
    }
}

/// When a background refresh of each account last failed, so a feed that
/// fails is not asked again at every tick of the fallback timer. Kept for
/// the app run only.
static FAILED_AT: Mutex<Option<HashMap<i64, i64>>> = Mutex::new(None);

fn failed_recently(id: AccountId, now: i64) -> bool {
    FAILED_AT
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(&id.0).copied()))
        .is_some_and(|at| now - at < MIN_REFRESH * 1000)
}

fn note_failure(id: AccountId, failed: Option<i64>) {
    if let Ok(mut m) = FAILED_AT.lock() {
        let m = m.get_or_insert_with(HashMap::new);
        match failed {
            Some(at) => {
                m.insert(id.0, at);
            }
            None => {
                m.remove(&id.0);
            }
        }
    }
}

/// Whether a background refresh of the subscription is due at `now`: its
/// interval has passed and it did not fail in the last 15 minutes.
pub fn due(state: Option<&str>, id: AccountId, now: i64) -> bool {
    nomailer_backend_ics::due(state, now) && !failed_recently(id, now)
}

/// Refreshes a subscription: when its interval has passed, or at once with
/// `force` (Refresh now, a new or changed address). The caller holds the
/// sync lock. Returns the counts of the calendar sync, or a default report
/// when nothing was due.
///
/// # Errors
///
/// The fetch or the store failed; what is stored stays.
pub async fn refresh(app: &App, account: &Account, force: bool) -> Result<SyncReport, Failure> {
    let id = account.id;
    let now = SystemClock.now_unix_millis();
    let state = app
        .store
        .pim_object_state(id, PimKind::Calendar)
        .map_err(|e| Failure::other(store_error(&e)))?;
    if !force && !due(state.as_deref(), id, now) {
        return Ok(SyncReport::default());
    }
    let mut backend = crate::mail::connect_account(app, id)
        .await
        .map_err(Failure::from)?;
    match nomailer_core::pim::sync::sync_kind(&mut backend, &app.store, id, PimKind::Calendar).await
    {
        Ok(report) => {
            note_failure(id, None);
            crate::logging::info(
                "sync",
                &format!(
                    "account {}: subscription full={} stored={} removed={}",
                    id.0, report.full, report.stored, report.removed
                ),
            );
            Ok(SyncReport {
                full: report.full,
                stored: report.stored,
                removed: report.removed,
                unknown_removed: 0,
                ..SyncReport::default()
            })
        }
        Err(e) => {
            note_failure(id, Some(now));
            crate::logging::warn(
                "sync",
                &format!("account {}: subscription failed: {:?}", id.0, e.kind()),
            );
            Err(crate::mail::sync_failure(&e))
        }
    }
}

/// Reads an address the user typed and teaches it to the redactor.
fn address(input: &str) -> Result<Address, Failure> {
    // The text as typed may differ from the address fetched (webcal:,
    // spaces); both are secrets.
    crate::logging::learn_subscription(input.trim());
    let address = Address::parse(input).map_err(|e| Failure::other(e.message()))?;
    crate::logging::learn_subscription(address.url());
    Ok(address)
}

/// Fetches an address once, before anything is saved.
///
/// # Errors
///
/// The address is not one, or the fetch failed.
pub async fn preview(app: &App, input: &str) -> Result<(Address, Preview), Failure> {
    let address = address(input)?;
    let preview = nomailer_backend_ics::preview(&app.http, &address)
        .await
        .map_err(|e| Failure::new(e.kind(), mail_error(&e)))?;
    Ok((address, preview))
}

/// Adds a subscription: fetches the address again (nothing is written until
/// that succeeds), stores the account and its address, and gives it the
/// chosen name and colour. The first sync is the caller's.
///
/// # Errors
///
/// The fetch, the store or the secret store failed; nothing is left
/// behind.
pub async fn add(
    app: &App,
    input: &str,
    name: &str,
    colour: Option<u8>,
) -> Result<Account, Failure> {
    let (address, preview) = preview(app, input).await?;
    let account = save_new(&app.store, &app.secrets, &address, &preview, name, colour).await?;
    crate::logging::learn_account(&account);
    crate::logging::info(
        "account",
        &format!("account {}: subscription added", account.id.0),
    );
    Ok(account)
}

/// Stores a fetched subscription: the account row with `ics://<host>` and
/// the full address in the secret store, under the account's secret key.
pub(crate) async fn save_new<S: nomailer_core::shell::SecretStore>(
    store: &impl Store,
    secrets: &crate::secrets::CachedSecrets<S>,
    address: &Address,
    preview: &Preview,
    name: &str,
    colour: Option<u8>,
) -> Result<Account, Failure> {
    let name = name.trim();
    let name = if name.is_empty() {
        preview.name.as_deref().unwrap_or(address.host()).to_owned()
    } else {
        name.to_owned()
    };
    let id = store
        .create_account(&NewAccount {
            name,
            session_url: address.session_url(),
            username: String::new(),
        })
        .map_err(|e| Failure::other(store_error(&e)))?;
    if let Err(e) = secrets.set(&secret_key(id), address.url()).await {
        // Best effort: an account without its address is useless.
        let _ = store.delete_account(id);
        return Err(Failure::other(format!(
            "Could not save the calendar's address in the Keychain ({e:?})."
        )));
    }
    if colour.is_some() {
        let _ = store.set_account_colour(id, colour);
    }
    store
        .account(id)
        .map_err(|e| Failure::other(store_error(&e)))?
        .ok_or_else(|| Failure::other("The new account could not be read back."))
}

/// Changes a subscription's address after a test fetch of the new one; the
/// secret is swapped through the staging item as in D51. The stored events
/// stay until the next refresh, which the caller runs, replaces them.
///
/// # Errors
///
/// The account is not a subscription, the fetch failed, or the store or
/// the secret store refused a write; nothing changes then.
// The guard is held across awaits on purpose; see `mail::sync`.
#[allow(clippy::await_holding_lock)]
pub async fn change_address(app: &App, id: AccountId, input: &str) -> Result<Preview, Failure> {
    let _guard = app
        .sync_lock
        .lock()
        .map_err(|_| Failure::other("An earlier sync failed unexpectedly; restart NoMailer."))?;
    let account = app
        .store
        .account(id)
        .map_err(|e| Failure::other(store_error(&e)))?
        .ok_or_else(|| Failure::other("The account no longer exists."))?;
    if !nomailer_backend_ics::is_subscription(&account.session_url) {
        return Err(Failure::other(
            "This account is not a calendar subscription.",
        ));
    }
    let (address, preview) = preview(app, input).await?;
    crate::account_settings::apply(
        &app.store,
        &app.secrets,
        id,
        &address.session_url(),
        "",
        Some(address.url()),
    )
    .await?;
    // Another file: the next refresh fetches it whole.
    app.store
        .set_pim_object_state(id, PimKind::Calendar, None)
        .map_err(|e| Failure::other(store_error(&e)))?;
    note_failure(id, None);
    if let Ok(Some(changed)) = app.store.account(id) {
        crate::logging::learn_account(&changed);
    }
    crate::logging::info(
        "account",
        &format!("account {}: subscription address changed", id.0),
    );
    Ok(preview)
}

// ---- commands ----------------------------------------------------------------

type AppState<'a> = tauri::State<'a, std::sync::Arc<App>>;
type PushState<'a> = tauri::State<'a, std::sync::Arc<crate::push::Push>>;

/// What the test fetch found, for the subscribe form.
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewDto {
    /// The calendar's own name, when the file gives one.
    name: Option<String>,
    /// Its colour as `#rrggbb`, when the file gives one.
    colour: Option<String>,
    events: usize,
    /// How often it will be refreshed, in minutes.
    refresh_minutes: i64,
    /// The host the address names.
    host: String,
}

fn preview_dto(address: &Address, p: Preview) -> PreviewDto {
    PreviewDto {
        name: p.name,
        colour: p.colour,
        events: p.events,
        refresh_minutes: p.refresh / 60,
        host: address.host().to_owned(),
    }
}

/// Fetches an address once and says what it holds; nothing is saved.
#[tauri::command]
pub async fn preview_subscription(
    app: AppState<'_>,
    address: String,
) -> Result<PreviewDto, crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    crate::commands::blocking_checked(move || {
        crate::commands::block_on(preview(&app, &address)).map(|(a, p)| preview_dto(&a, p))
    })
    .await
}

/// Tells every window that the account list and the account's calendar
/// changed.
fn announce(handle: &tauri::AppHandle, id: AccountId) {
    use tauri::Emitter;
    crate::windows::notify(handle, "accounts");
    let calendar = nomailer_core::push::SyncKinds {
        calendar: true,
        ..nomailer_core::push::SyncKinds::default()
    };
    if let Some(event) = crate::push::pim_event(id, calendar) {
        let _ = handle.emit(crate::push::PIM_CHANGED, event);
        crate::due::nudge();
    }
}

/// Subscribes to an address: fetches it, stores the account with the name
/// and colour chosen, and fills its calendar. A failure of that first fill
/// is the account's error state, like a failed sync; the account stays.
#[tauri::command]
pub async fn add_subscription(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    address: String,
    name: String,
    colour: Option<u8>,
) -> Result<crate::commands::AccountDto, crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    let account = crate::commands::blocking_checked(move || {
        let account = crate::commands::block_on(add(&app, &address, &name, colour))?;
        if let Err(e) =
            crate::commands::block_on(crate::mail::refresh_subscription(&app, account.id))
        {
            crate::logging::warn(
                "sync",
                &format!(
                    "account {}: first refresh failed: {:?}",
                    account.id.0, e.kind
                ),
            );
        }
        Ok(account)
    })
    .await?;
    let id = account.id;
    push.watch(id);
    announce(&handle, id);
    Ok(crate::commands::AccountDto::from(account))
}

/// Changes a subscription's address after a test fetch, then refreshes it.
#[tauri::command]
pub async fn change_subscription_address(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
    address: String,
) -> Result<PreviewDto, crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    let id = AccountId(account_id);
    let dto = crate::commands::blocking_checked(move || {
        let preview = crate::commands::block_on(change_address(&app, id, &address))?;
        let host = app
            .store
            .account(id)
            .ok()
            .flatten()
            .map(|a| {
                a.session_url
                    .split_once("://")
                    .map_or("", |(_, h)| h)
                    .to_owned()
            })
            .unwrap_or_default();
        let _ = crate::commands::block_on(crate::mail::refresh_subscription(&app, id));
        Ok(PreviewDto {
            name: preview.name,
            colour: preview.colour,
            events: preview.events,
            refresh_minutes: preview.refresh / 60,
            host,
        })
    })
    .await?;
    announce(&handle, id);
    Ok(dto)
}

/// Refresh now: fetches the subscription at once.
#[tauri::command]
pub async fn refresh_subscription(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    account_id: i64,
) -> Result<crate::commands::SyncReportDto, crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    let id = AccountId(account_id);
    let report = crate::commands::blocking_checked(move || {
        crate::commands::block_on(crate::mail::refresh_subscription(&app, id))
    })
    .await?;
    push.enable(id);
    announce(&handle, id);
    Ok(crate::commands::SyncReportDto {
        full: report.full,
        stored: report.stored,
        removed: report.removed,
    })
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::{HashMap, VecDeque};
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    use nomailer_core::redact::Redactor;
    use nomailer_core::report::{self, ReportInput};
    use nomailer_core::shell::HttpClient;
    use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
    use nomailer_core::shell::secrets::{SecretError, SecretStore};
    use nomailer_store_sqlite::SqliteStore;

    use super::*;
    use crate::secrets::CachedSecrets;

    const TYPED: &str =
        "webcal://cal.example.test/published/s3cr3t-token/basic.ics?key=pr1vate-key";
    const SECRET_PARTS: [&str; 3] = ["s3cr3t-token", "pr1vate-key", "/published/"];
    /// The parts of the address that are secrets; plain words of its path
    /// may stay in a log line.
    const TOKENS: [&str; 2] = ["s3cr3t-token", "pr1vate-key"];

    const ICS: &[u8] = b"BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//t//t//EN\r\nX-WR-CALNAME:Synthetic\r\nBEGIN:VEVENT\r\nUID:e1@example.test\r\nDTSTAMP:20261101T000000Z\r\nDTSTART:20261201T080000Z\r\nDURATION:PT1H\r\nSUMMARY:Synthetic event\r\nBEGIN:VALARM\r\nACTION:DISPLAY\r\nTRIGGER:-PT15M\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    fn now<F: Future>(future: F) -> F::Output {
        let mut future = pin!(future);
        match future
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the fakes never wait"),
        }
    }

    #[derive(Default)]
    struct Fake {
        items: RefCell<HashMap<String, String>>,
    }

    impl SecretStore for Fake {
        async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
            Ok(self.items.borrow().get(key).cloned())
        }
        async fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
            self.items.borrow_mut().insert(key.into(), secret.into());
            Ok(())
        }
        async fn delete(&self, key: &str) -> Result<(), SecretError> {
            self.items.borrow_mut().remove(key);
            Ok(())
        }
    }

    #[derive(Default)]
    struct Scripted {
        responses: RefCell<VecDeque<HttpResponse>>,
    }

    impl HttpClient for &Scripted {
        async fn send(&self, _request: HttpRequest) -> Result<HttpResponse, HttpError> {
            self.responses
                .borrow_mut()
                .pop_front()
                .ok_or(HttpError::Network("no scripted response".into()))
        }
    }

    fn temp_dir(name: &str) -> std::path::PathBuf {
        let d = std::env::temp_dir().join(format!("nomailer-l01-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    /// Every byte the database wrote, its journal included.
    fn database_bytes(dir: &std::path::Path) -> Vec<u8> {
        let mut out = Vec::new();
        for entry in std::fs::read_dir(dir).unwrap() {
            out.extend(std::fs::read(entry.unwrap().path()).unwrap());
        }
        out
    }

    fn contains(haystack: &[u8], needle: &str) -> bool {
        haystack
            .windows(needle.len())
            .any(|w| w == needle.as_bytes())
    }

    #[test]
    fn only_subscriptions_lack_mail() {
        assert!(!provides_mail("ics://cal.example.test"));
        assert!(provides_mail("https://mail.example.test/jmap"));
        assert!(provides_mail("imap://x"));
        assert!(!provides_mail("dav://dav.example.test/?cal=x"));
    }

    #[test]
    fn mail_paths_skip_an_account_without_mail() {
        let dir = temp_dir("skip");
        let store = SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap();
        let mail = store
            .create_account(&NewAccount {
                name: "Mail".into(),
                session_url: "https://mail.example.test/jmap".into(),
                username: "user@example.test".into(),
            })
            .unwrap();
        let secrets = CachedSecrets::new(Fake::default());
        let address = Address::parse(TYPED).unwrap();
        let preview = Preview {
            name: Some("Synthetic".into()),
            colour: None,
            events: 1,
            refresh: 3600,
        };
        let sub = now(save_new(&store, &secrets, &address, &preview, "", None)).unwrap();
        let kept: Vec<AccountId> = crate::mail::mail_accounts(store.accounts().unwrap())
            .iter()
            .map(|a| a.id)
            .collect();
        // The header backfill, body prefetch, notifications and the Dock
        // badge go through this list.
        assert_eq!(kept, [mail]);
        assert!(!provides_mail(&sub.session_url));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_address_stays_in_the_secret_store_and_out_of_the_database() {
        let dir = temp_dir("db");
        let store = SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap();
        let secrets = CachedSecrets::new(Fake::default());
        let address = Address::parse(TYPED).unwrap();
        let preview = Preview {
            name: Some("Synthetic".into()),
            colour: Some("#40e0d0".into()),
            events: 1,
            refresh: 3600,
        };
        let account = now(save_new(&store, &secrets, &address, &preview, " ", Some(3))).unwrap();
        assert_eq!(account.name, "Synthetic");
        assert_eq!(account.session_url, "ics://cal.example.test");
        assert_eq!(account.username, "");
        assert_eq!(account.colour, Some(3));
        assert_eq!(
            now(secrets.get(&account.secret_key())).unwrap().as_deref(),
            Some("https://cal.example.test/published/s3cr3t-token/basic.ics?key=pr1vate-key")
        );
        // A sync stores the events and the state, neither with the address.
        let http = Scripted::default();
        http.responses.borrow_mut().push_back(HttpResponse {
            status: 200,
            headers: vec![("ETag".into(), "\"v1\"".into())],
            body: ICS.to_vec(),
        });
        let mut backend = nomailer_backend_ics::Subscription::new(
            &http,
            address,
            account.name.clone(),
            None,
            1_800_000_000_000,
        );
        let report = now(nomailer_core::pim::sync::sync_kind(
            &mut backend,
            &store,
            account.id,
            PimKind::Calendar,
        ))
        .unwrap();
        assert_eq!(report.stored, 1);
        // Ten minutes before the event: its alarm of 15 minutes would be due,
        // had it been kept.
        struct At(i64);
        impl Clock for At {
            fn now_unix_millis(&self) -> i64 {
                self.0
            }
            async fn sleep(&self, _: std::time::Duration) {}
        }
        let due_now = nomailer_core::pim::reminders::due(
            &store,
            &At(1_796_111_400_000),
            account.id,
            "Etc/UTC",
        )
        .unwrap();
        assert!(due_now.is_empty(), "a subscription never adds reminders");
        drop(store);
        let bytes = database_bytes(&dir);
        assert!(contains(&bytes, "cal.example.test"));
        assert!(contains(&bytes, "Synthetic event"));
        for part in SECRET_PARTS {
            assert!(!contains(&bytes, part), "{part} reached the database");
        }
        // Removing the account removes its secret and its events.
        let store = SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap();
        now(crate::mail::remove_account_from(
            &store, &secrets, account.id,
        ))
        .unwrap();
        assert_eq!(now(secrets.get(&account.secret_key())).unwrap(), None);
        assert!(
            store
                .remote_object_ids(account.id, PimKind::Calendar)
                .unwrap()
                .is_empty()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_and_the_problem_report_never_show_the_address() {
        let mut redactor = Redactor::new();
        let address = Address::parse(TYPED).unwrap();
        crate::logging::learn_secret_url(&mut redactor, TYPED);
        crate::logging::learn_secret_url(&mut redactor, address.url());
        let account = nomailer_core::model::Account {
            id: AccountId(7),
            name: "Synthetic".into(),
            session_url: address.session_url(),
            username: String::new(),
            mail_state: None,
            parent: None,
            remote_account: None,
            owner_email: None,
            colour: Some(1),
            paired_with: None,
            paired_secret: false,
            in_pane: true,
        };
        report::learn_accounts(&mut redactor, std::slice::from_ref(&account));
        let lines: Vec<String> = [
            format!("sync: GET {} failed", address.url()),
            format!("sync: the user typed {TYPED}"),
            "sync: a path /published/s3cr3t-token/basic.ics on its own".to_owned(),
            "sync: a token s3cr3t-token alone, and key=pr1vate-key".to_owned(),
            "sync: host cal.example.test".to_owned(),
        ]
        .iter()
        .map(|l| redactor.redact(l))
        .collect();
        for line in &lines {
            for part in TOKENS {
                assert!(!line.contains(part), "{part} in {line}");
            }
            assert!(!line.contains("cal.example.test"), "{line}");
        }
        let input = ReportInput {
            generated_at: 0,
            app_version: "0".into(),
            core_version: "0".into(),
            os: "test".into(),
            arch: "test".into(),
            accounts: Vec::new(),
            log_lines: lines,
        };
        let text = report::render(&input, &redactor);
        for part in TOKENS {
            assert!(!text.contains(part));
        }
        // Plain words of the path are not learned on their own.
        assert_eq!(
            redactor.redact("calendar sync: published key"),
            "calendar sync: published key"
        );
    }

    #[test]
    fn a_failure_holds_off_the_background_refresh_for_15_minutes() {
        let id = AccountId(987_654);
        let now = 1_800_000_000_000;
        assert!(due(None, id, now));
        note_failure(id, Some(now));
        assert!(!due(None, id, now + 14 * 60_000));
        assert!(due(None, id, now + 15 * 60_000));
        note_failure(id, None);
        assert!(due(None, id, now));
    }
}
