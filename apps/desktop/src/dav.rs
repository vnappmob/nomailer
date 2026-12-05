//! CalDAV and CardDAV accounts in the desktop shell (card p5-15, D83): an
//! account without mail whose calendars and address books are on a DAV
//! server, read-only in slice 1.
//!
//! The account row keeps the homes found at sign-in
//! (`dav://<host>/?cal=…&card=…&address=…&via=…`) and the user name; the
//! password is the account's secret under its usual key. Discovery sends no
//! credentials; the password goes only to the host the user saw, after
//! Add. Refresh runs from the account's background thread (the push
//! thread's fallback timer) every 15 minutes, and at once on Sync or
//! Refresh now. See "CalDAV and CardDAV (card p5-15, D83)" in the
//! architecture document.

use std::collections::HashMap;
use std::sync::Mutex;

use nomailer_backend_dav::discover::{Context, Found, Looked};
use nomailer_backend_dav::{DavAccount, DavAddress, Via};
use nomailer_core::backend::mail::MailError;
use nomailer_core::backend::pim::PimKind;
use nomailer_core::model::{Account, AccountId, NewAccount, secret_key};
use nomailer_core::pim::PimStore as _;
use nomailer_core::shell::{Clock, SecretStore as _, Store};
use nomailer_core::sync::SyncReport;
use serde::Serialize;

use crate::mail::{App, Failure, mail_error, store_error};
use crate::platform::SystemClock;
use crate::subscription::{NoMailBackend, NoMailPim};

/// A module opened on a DAV account's calendars or contacts refreshes them
/// when the last refresh is older than this (D83, "Sync timing").
const ON_OPEN_MS: i64 = 5 * 60 * 1000;

/// The event that tells the UI a DAV account's refresh started or ended.
pub const DAV_SYNC: &str = "dav-sync";

/// What the UI shows for one DAV account's refresh: under the account's
/// group in Calendar and Contacts (`cal-calendars-dav`).
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DavSyncDto {
    pub account_id: i64,
    /// A refresh is running.
    pub syncing: bool,
    /// Nothing was stored yet: the first refresh.
    pub first: bool,
    /// The kind of the last refresh's failure (`auth`, `network`, …), or
    /// `None` when it succeeded or none ended yet.
    pub error: Option<&'static str>,
    /// When the last refresh started, milliseconds since the Unix epoch:
    /// "Checked 10:38" (card ux-80, `cal-dav-sync-error`).
    pub checked_at: Option<i64>,
}

#[derive(Debug, Clone, Copy, Default)]
struct Run {
    syncing: bool,
    first: bool,
    error: Option<&'static str>,
    /// When the last refresh started.
    at: Option<i64>,
}

/// Each DAV account's refresh, for the app run.
static RUNS: Mutex<Option<HashMap<i64, Run>>> = Mutex::new(None);

fn with_runs<T>(f: impl FnOnce(&mut HashMap<i64, Run>) -> T) -> T {
    let mut guard = RUNS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f(guard.get_or_insert_with(HashMap::new))
}

fn dto(id: i64, r: Run) -> DavSyncDto {
    DavSyncDto {
        account_id: id,
        syncing: r.syncing,
        first: r.first,
        error: r.error,
        checked_at: r.at,
    }
}

fn publish(app: &App, id: AccountId) {
    use tauri::Emitter;
    let run = with_runs(|m| m.get(&id.0).copied().unwrap_or_default());
    if let Some(handle) = app.handle.get() {
        let _ = handle.emit(DAV_SYNC, dto(id.0, run));
    }
}

/// The error kind the UI branches on.
fn kind_name(kind: nomailer_core::backend::mail::ErrorKind) -> &'static str {
    use nomailer_core::backend::mail::ErrorKind;
    match kind {
        ErrorKind::Auth => "auth",
        ErrorKind::Network => "network",
        _ => "other",
    }
}

/// Builds the backend of a stored DAV account. Nothing is sent yet.
///
/// # Errors
///
/// The stored address cannot be read.
pub fn connect(app: &App, account: &Account, password: &str) -> Result<NoMailBackend, MailError> {
    let address = DavAddress::parse(&account.session_url)
        .ok_or_else(|| MailError::Rejected(nomailer_backend_dav::request::code::INVALID.into()))?;
    Ok(NoMailBackend::new(NoMailPim::Dav(Box::new(
        DavAccount::new(
            app.http.clone(),
            address,
            &account.username,
            password,
            SystemClock.now_unix_millis(),
        ),
    ))))
}

/// Refreshes a DAV account's calendars and contacts as the side-step
/// schedule asks (D79, D83 "Sync timing"): both every 15 minutes, at once
/// with `force` (Sync, Refresh now, a new account), and the kinds the queue
/// just wrote or a module asked for in between. The caller holds the sync
/// lock. Returns the counts of the kinds refreshed together, or a default
/// report when nothing was due.
///
/// # Errors
///
/// The server or the store failed; what is stored stays.
pub async fn refresh(app: &App, account: &Account, force: bool) -> Result<SyncReport, Failure> {
    let id = account.id;
    let now = SystemClock.now_unix_millis();
    let steps = crate::side_steps::take(id, now, force);
    let kinds: Vec<PimKind> = [
        (steps.calendars, PimKind::Calendar),
        (steps.contacts, PimKind::Contacts),
    ]
    .into_iter()
    .filter_map(|(due, k)| due.then_some(k))
    .collect();
    if kinds.is_empty() {
        return Ok(SyncReport::default());
    }
    let first = [PimKind::Calendar, PimKind::Contacts]
        .iter()
        .all(|k| app.store.pim_object_state(id, *k).ok().flatten().is_none());
    with_runs(|m| {
        let r = m.entry(id.0).or_default();
        r.syncing = true;
        r.first = first;
        r.at = Some(now);
    });
    publish(app, id);
    let result = refresh_kinds(app, id, &kinds).await;
    with_runs(|m| {
        let r = m.entry(id.0).or_default();
        r.syncing = false;
        r.first = false;
        r.error = result.as_ref().err().map(|f| kind_name(f.kind));
    });
    publish(app, id);
    result
}

async fn refresh_kinds(app: &App, id: AccountId, kinds: &[PimKind]) -> Result<SyncReport, Failure> {
    let mut backend = crate::mail::connect_account(app, id)
        .await
        .map_err(Failure::from)?;
    let mut total = SyncReport::default();
    for kind in kinds {
        let kind = *kind;
        match nomailer_core::pim::sync::sync_kind(&mut backend, &app.store, id, kind).await {
            Ok(report) => {
                if report.supported {
                    crate::logging::info(
                        "sync",
                        &format!(
                            "account {}: dav {} full={} stored={} removed={}",
                            id.0,
                            kind.as_str(),
                            report.full,
                            report.stored,
                            report.removed
                        ),
                    );
                }
                total.full |= report.full;
                total.stored += report.stored;
                total.removed += report.removed;
            }
            Err(e) => {
                crate::logging::warn(
                    "sync",
                    &format!(
                        "account {}: dav {} failed: {:?}",
                        id.0,
                        kind.as_str(),
                        e.kind()
                    ),
                );
                return Err(crate::mail::sync_failure(&e));
            }
        }
    }
    if let crate::backend::AccountBackend::NoMail(b) = &backend
        && let Some(learned) = b.dav_address()
    {
        keep_learned(app, id, learned);
    }
    crate::mail::remember_scheduling(app, id, &backend);
    if let crate::backend::AccountBackend::NoMail(b) = &backend
        && let Some(skipped) = b.dav_skipped()
        && skipped != nomailer_backend_dav::Skipped::default()
    {
        crate::logging::info(
            "sync",
            &format!(
                "account {}: dav skipped not-events={} unreadable={} over-limit={}",
                id.0, skipped.not_events, skipped.unreadable, skipped.over_limit
            ),
        );
    }
    Ok(total)
}

/// Stores what a sync learned about the account's server (whether it
/// schedules, for an account added before slice 4; whether it creates
/// calendars and address books, card ux-80), when the stored address is
/// still the one the sync started from.
fn keep_learned(app: &App, id: AccountId, learned: &DavAddress) {
    let Ok(Some(account)) = app.store.account(id) else {
        return;
    };
    let Some(stored) = DavAddress::parse(&account.session_url) else {
        return;
    };
    let same_servers = stored.cal == learned.cal && stored.card == learned.card;
    let unchanged = stored.scheduling == learned.scheduling
        && stored.create_cal == learned.create_cal
        && stored.create_card == learned.create_card;
    if !same_servers || unchanged {
        return;
    }
    match app
        .store
        .change_connection(id, &learned.session_url(), &account.username, false)
    {
        Ok(()) => {
            crate::logging::info("sync", &format!("account {}: dav server learned", id.0));
            // Whether it creates calendars and address books shows in the
            // account list the windows hold (card ux-80).
            if let Some(handle) = app.handle.get() {
                crate::windows::notify(handle, "accounts");
            }
        }
        Err(e) => crate::logging::warn(
            "sync",
            &format!("account {}: dav server not stored: {e}", id.0),
        ),
    }
}

/// The DAV accounts whose refresh of `kind` is due because a module showing
/// them opened: the last one started more than five minutes ago, or none
/// did in this app run. Each is asked for `kind` at its next sync.
pub fn due_on_open(app: &App, kind: PimKind, now: i64) -> Vec<AccountId> {
    let accounts = app.store.accounts().unwrap_or_default();
    let mut out = Vec::new();
    for a in accounts {
        let Some(address) = DavAddress::parse(&a.session_url) else {
            continue;
        };
        let offers = match kind {
            PimKind::Calendar => address.cal.is_some(),
            PimKind::Contacts => address.card.is_some(),
        };
        let run = with_runs(|m| m.get(&a.id.0).copied().unwrap_or_default());
        if !offers
            || run.syncing
            || run
                .at
                .is_some_and(|at| (0..ON_OPEN_MS).contains(&(now - at)))
        {
            continue;
        }
        crate::side_steps::request(
            a.id,
            crate::side_steps::Steps {
                calendars: kind == PimKind::Calendar,
                contacts: kind == PimKind::Contacts,
                ..crate::side_steps::Steps::NONE
            },
        );
        out.push(a.id);
    }
    out
}

/// Forgets an account's refresh state (removed, or its settings changed).
pub fn forget(id: AccountId) {
    with_runs(|m| {
        m.remove(&id.0);
    });
}

/// Signs in to a stored DAV account with `password` by listing its
/// collections, for a password update; nothing is stored.
///
/// # Errors
///
/// The server refused the password or could not be reached.
pub async fn check(app: &App, account: &Account, password: &str) -> Result<(), Failure> {
    use nomailer_core::backend::pim::PimBackend as _;
    let mut backend =
        connect(app, account, password).map_err(|e| Failure::new(e.kind(), mail_error(&e)))?;
    for kind in [PimKind::Calendar, PimKind::Contacts] {
        if backend.pim_capabilities(kind).is_some() {
            backend
                .list_collections(kind)
                .await
                .map_err(|e| Failure::new(e.kind(), mail_error(&e)))?;
        }
    }
    Ok(())
}

/// The host of a mail account whose address has `domain`, to look for
/// `/.well-known/` there too (D83, "Discovery").
fn mail_host_for(app: &App, domain: &str) -> Option<String> {
    app.store.accounts().ok()?.into_iter().find_map(|a| {
        if !crate::subscription::provides_mail(&a.session_url)
            || nomailer_backend_dav::discover::domain_of(&a.username).as_deref() != Some(domain)
        {
            return None;
        }
        let rest = a.session_url.split_once("://")?.1;
        let host = rest.split(['/', '?', ':']).next()?;
        (!host.is_empty()).then(|| host.to_ascii_lowercase())
    })
}

/// What discovery found, for the Add account sheet.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryDto {
    /// `"found"`, `"none"` or `"google"`.
    status: &'static str,
    /// The domain of the address, or the host of the URL entered.
    domain: String,
    /// The calendars' host, when found.
    cal_host: Option<String>,
    /// The contacts' host, when found.
    card_host: Option<String>,
    /// How the first server was found: `"srv"`, `"well-known"`,
    /// `"mail-host"` or `"manual"`.
    via: Option<&'static str>,
    /// The mail server's host, when `via` is `"mail-host"`.
    mail_host: Option<String>,
    /// Where discovery looked, in order: `{dns: domain}` or `{url}`.
    looked: Vec<LookedDto>,
}

#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LookedDto {
    dns: Option<String>,
    url: Option<String>,
}

fn discovery_dto(found: &Found, domain: String, mail_host: Option<String>) -> DiscoveryDto {
    let host = |c: &Option<Context>| c.as_ref().map(|c| c.url.host().to_owned());
    let first = found.cal.as_ref().or(found.card.as_ref());
    DiscoveryDto {
        status: if found.is_google() {
            "google"
        } else if found.is_empty() {
            "none"
        } else {
            "found"
        },
        domain,
        cal_host: host(&found.cal),
        card_host: host(&found.card),
        via: first.map(|c| c.via.as_str()),
        mail_host: first.filter(|c| c.via == Via::MailHost).and(mail_host),
        looked: found
            .looked
            .iter()
            .map(|l| match l {
                Looked::Dns(d) => LookedDto {
                    dns: Some(d.clone()),
                    url: None,
                },
                Looked::Url(u) => LookedDto {
                    dns: None,
                    url: Some(u.clone()),
                },
            })
            .collect(),
    }
}

/// Looks for the servers of an address, or reads a server URL the user
/// entered. Sends no credentials.
pub(crate) async fn discover(
    app: &App,
    address: &str,
    url: Option<&str>,
) -> Result<(Found, DiscoveryDto), Failure> {
    crate::logging::learn_login(address.trim(), url.unwrap_or_default());
    let failure = |e: MailError| Failure::new(e.kind(), mail_error(&e));
    if let Some(url) = url.map(str::trim).filter(|u| !u.is_empty()) {
        let found = nomailer_backend_dav::manual(url).map_err(failure)?;
        let domain = found
            .cal
            .as_ref()
            .map(|c| c.url.hostname().to_owned())
            .unwrap_or_default();
        let dto = discovery_dto(&found, domain, None);
        return Ok((found, dto));
    }
    let domain = nomailer_backend_dav::discover::domain_of(address)
        .ok_or_else(|| Failure::other("Enter an email address, such as name@example.com."))?;
    let mail_host = mail_host_for(app, &domain);
    let dns = crate::dns::SystemDns::new();
    let found = nomailer_backend_dav::find(&app.http, &dns, address, mail_host.as_deref())
        .await
        .map_err(failure)?;
    let dto = discovery_dto(&found, domain, mail_host);
    Ok((found, dto))
}

/// Adds a DAV account: discovers again, refuses when the hosts differ from
/// those the user saw, signs in, and stores the account and its password.
/// The first refresh is the caller's.
///
/// # Errors
///
/// Discovery, sign-in, the store or the secret store failed; nothing is
/// left behind.
pub async fn add(
    app: &App,
    address: &str,
    url: Option<&str>,
    seen_hosts: &[String],
    username: Option<&str>,
    password: &str,
) -> Result<Account, Failure> {
    let (found, dto) = discover(app, address, url).await?;
    let hosts: Vec<String> = [dto.cal_host.clone(), dto.card_host.clone()]
        .into_iter()
        .flatten()
        .collect();
    if found.is_empty() || found.is_google() || hosts.iter().any(|h| !seen_hosts.contains(h)) {
        return Err(Failure::other(
            "The server changed since NoMailer looked. Search again.",
        ));
    }
    let address = address.trim();
    let username = username
        .map(str::trim)
        .filter(|u| !u.is_empty())
        .unwrap_or(address);
    crate::logging::learn_login(username, "");
    let dav = nomailer_backend_dav::sign_in(&app.http, &found, address, username, password)
        .await
        .map_err(|e| Failure::new(e.kind(), mail_error(&e)))?;
    let account = save_new(&app.store, &app.secrets, &dav, username, password).await?;
    crate::logging::learn_account(&account);
    crate::logging::info("account", &format!("account {}: dav added", account.id.0));
    Ok(account)
}

/// Stores a signed-in DAV account: the row with its homes and the password
/// in the secret store.
pub(crate) async fn save_new<S: nomailer_core::shell::SecretStore>(
    store: &impl Store,
    secrets: &crate::secrets::CachedSecrets<S>,
    dav: &DavAddress,
    username: &str,
    password: &str,
) -> Result<Account, Failure> {
    // Named after the login address (card ux-80): a paired account is shown
    // under its mail account, a standalone one under this name.
    let id = store
        .create_account(&NewAccount {
            name: username.to_owned(),
            session_url: dav.session_url(),
            username: username.to_owned(),
        })
        .map_err(|e| Failure::other(store_error(&e)))?;
    if let Err(e) = secrets.set(&secret_key(id), password).await {
        let _ = store.delete_account(id);
        return Err(Failure::other(format!(
            "Could not save the password in the Keychain ({e:?})."
        )));
    }
    store
        .account(id)
        .map_err(|e| Failure::other(store_error(&e)))?
        .ok_or_else(|| Failure::other("The new account could not be read back."))
}

type AppState<'a> = tauri::State<'a, std::sync::Arc<App>>;
type PushState<'a> = tauri::State<'a, std::sync::Arc<crate::push::Push>>;

/// Looks for calendars and contacts from an address, or at a server URL;
/// nothing is sent but unauthenticated probes, nothing is saved.
#[tauri::command]
pub async fn discover_dav(
    app: AppState<'_>,
    address: String,
    url: Option<String>,
) -> Result<DiscoveryDto, crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    crate::commands::blocking_checked(move || {
        crate::commands::block_on(discover(&app, &address, url.as_deref())).map(|(_, d)| d)
    })
    .await
}

/// Tells every window that the account list and the account's calendars
/// and contacts changed.
fn announce(handle: &tauri::AppHandle, id: AccountId) {
    use tauri::Emitter;
    crate::windows::notify(handle, "accounts");
    let kinds = nomailer_core::push::SyncKinds {
        calendar: true,
        contacts: true,
        ..nomailer_core::push::SyncKinds::default()
    };
    if let Some(event) = crate::push::pim_event(id, kinds) {
        let _ = handle.emit(crate::push::PIM_CHANGED, event);
        crate::due::nudge();
    }
}

/// What the Add account sheet sends when the user chooses Add.
#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct NewDavAccount {
    /// The address typed.
    pub(crate) address: String,
    /// The server URL typed, when the user entered one.
    pub(crate) url: Option<String>,
    /// The hosts the sheet showed; the password goes nowhere else.
    pub(crate) hosts: Vec<String>,
    /// A user name other than the address, when entered.
    pub(crate) username: Option<String>,
    /// Empty when `same_password` is set.
    #[serde(default)]
    pub(crate) password: String,
    /// The mail account the servers were found from, or whose address the
    /// user typed (card p5-15, slice 3): the new account is paired with it.
    #[serde(default)]
    pub(crate) paired_with: Option<i64>,
    /// Use the paired mail account's password: the shell copies it into
    /// the new account's own secret item.
    #[serde(default)]
    pub(crate) same_password: bool,
    /// "Create a calendar and an address book on the server" (card ux-80,
    /// `settings-add-account-dav-empty`): after the first refresh, each
    /// kind the server has none of and can create gets one.
    #[serde(default)]
    pub(crate) create_missing: bool,
}

/// The mail account a new DAV account may be paired with: one of the
/// user's own mail accounts (not a linked one).
fn pairable(app: &App, id: AccountId) -> Result<Account, Failure> {
    app.store
        .account(id)
        .map_err(|e| Failure::other(store_error(&e)))?
        .filter(|a| a.parent.is_none() && crate::subscription::provides_mail(&a.session_url))
        .ok_or_else(|| Failure::other("That mail account is gone. Add the calendars by hand."))
}

/// The password of the mail account a new DAV account is paired with,
/// read once to copy it into the new account's own item (D83, "Secret").
async fn mail_password(
    secrets: &impl nomailer_core::shell::SecretStore,
    mail: &Account,
) -> Result<String, Failure> {
    if nomailer_backend_imap::AccountAddress::signs_in_with_oauth(&mail.session_url) {
        return Err(Failure::other(
            "This mail account signs in through the browser. Type the password for the calendars.",
        ));
    }
    match secrets.get(&secret_key(mail.id)).await {
        Ok(Some(p)) if !p.is_empty() => Ok(p),
        _ => Err(Failure::other(
            "The password of the mail account could not be read. Type it here.",
        )),
    }
}

/// Adds a DAV account after the user chose Add: signs in at the hosts they
/// saw, stores the account and fills its calendars and contacts. A failure
/// of that first fill is the account's error state, like a failed sync.
#[tauri::command]
pub async fn add_dav_account(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    push: PushState<'_>,
    request: NewDavAccount,
) -> Result<crate::commands::AccountDto, crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    let account = crate::commands::blocking_checked(move || {
        let create_missing = request.create_missing;
        let account = crate::commands::block_on(add_request(&app, request))?;
        match crate::commands::block_on(crate::mail::refresh_subscription(&app, account.id)) {
            Ok(_) if create_missing => {
                crate::collections::create_missing(&app, account.id);
            }
            Ok(_) => {}
            Err(e) => crate::logging::warn(
                "sync",
                &format!(
                    "account {}: first refresh failed: {:?}",
                    account.id.0, e.kind
                ),
            ),
        }
        Ok(account)
    })
    .await?;
    let id = account.id;
    push.watch(id);
    announce(&handle, id);
    Ok(crate::commands::AccountDto::from(account))
}

/// Adds the DAV account the sheet asked for and pairs it with its mail
/// account: with `same_password`, that account's password is copied into
/// the new account's own item. The first refresh is the caller's.
///
/// # Errors
///
/// As [`add`]; also when the mail account is gone or its password cannot
/// be read.
pub async fn add_request(app: &App, request: NewDavAccount) -> Result<Account, Failure> {
    let NewDavAccount {
        address,
        url,
        hosts,
        username,
        password,
        paired_with,
        same_password,
        create_missing: _,
    } = request;
    let mail = paired_with
        .map(|id| pairable(app, AccountId(id)))
        .transpose()?;
    let password = match (&mail, same_password) {
        (Some(m), true) => mail_password(&app.secrets, m).await?,
        _ => password,
    };
    let mut account = add(
        app,
        &address,
        url.as_deref(),
        &hosts,
        username.as_deref(),
        &password,
    )
    .await?;
    if let Some(m) = &mail {
        // Best effort: an unpaired account still works.
        let _ = app
            .store
            .set_account_pairing(account.id, Some(m.id), same_password);
        // It takes the mail account's colour (settings-acct-sheet-list-dav).
        let _ = app.store.set_account_colour(account.id, m.colour);
        if let Ok(Some(a)) = app.store.account(account.id) {
            account = a;
        }
    }
    Ok(account)
}

/// The refresh state of every DAV account that has one, for a window that
/// just opened.
#[tauri::command]
pub fn dav_sync_states() -> Vec<DavSyncDto> {
    with_runs(|m| m.iter().map(|(id, r)| dto(*id, *r)).collect())
}

/// The Calendar or Contacts module opened: refreshes the DAV accounts of
/// that kind whose last refresh is older than five minutes (D83, "Sync
/// timing"). Returns once they are done; the UI follows them through
/// [`DAV_SYNC`] and `pim-changed`.
#[tauri::command]
pub async fn sync_pim_on_open(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    kind: String,
) -> Result<Vec<i64>, crate::commands::FailureDto> {
    use tauri::Emitter;
    let kind = PimKind::parse(&kind).ok_or_else(|| {
        crate::commands::FailureDto::from("Unknown kind of calendar data.".to_owned())
    })?;
    let app = std::sync::Arc::clone(&app);
    let due = due_on_open(&app, kind, SystemClock.now_unix_millis());
    let ids: Vec<i64> = due.iter().map(|a| a.0).collect();
    let synced = crate::commands::blocking_checked(move || {
        let mut out = Vec::new();
        for id in due {
            match crate::commands::block_on(crate::mail::sync_checked(&app, id, false)) {
                Ok(_) => out.push(id),
                Err(e) => crate::logging::warn(
                    "sync",
                    &format!("account {}: refresh on open failed: {:?}", id.0, e.kind),
                ),
            }
        }
        Ok(out)
    })
    .await?;
    for id in synced {
        let kinds = nomailer_core::push::SyncKinds {
            calendar: kind == PimKind::Calendar,
            contacts: kind == PimKind::Contacts,
            ..nomailer_core::push::SyncKinds::default()
        };
        if let Some(event) = crate::push::pim_event(id, kinds) {
            let _ = handle.emit(crate::push::PIM_CHANGED, event);
            crate::due::nudge();
        }
    }
    Ok(ids)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_dto_says_how_the_server_was_found() {
        let mut found = nomailer_backend_dav::manual("https://dav.example.test/dav/").unwrap();
        found.card = None;
        let dto = discovery_dto(&found, "dav.example.test".into(), None);
        assert_eq!(dto.status, "found");
        assert_eq!(dto.cal_host.as_deref(), Some("dav.example.test"));
        assert_eq!(dto.card_host, None);
        assert_eq!(dto.via, Some("manual"));
        let none = discovery_dto(&Found::default(), "example.test".into(), Some("m".into()));
        assert_eq!((none.status, none.mail_host), ("none", None));
    }
}

/// The user ticked or cleared "Same password as …" on a paired account, or
/// changed one password without the other (card p5-15, slice 3).
#[tauri::command]
pub fn set_dav_same_password(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
    same: bool,
) -> Result<(), String> {
    let id = AccountId(account_id);
    let account = app
        .store
        .account(id)
        .map_err(|e| store_error(&e))?
        .ok_or("The account is gone.")?;
    app.store
        .set_account_pairing(id, account.paired_with, same)
        .map_err(|e| store_error(&e))?;
    crate::windows::notify(&handle, "accounts");
    Ok(())
}

/// Pairs a stored DAV account with one of the user's own mail accounts, or
/// ends its pairing with `mail` set to `None` (card ux-82, "Pairing after
/// adding" in the architecture document).
///
/// Pairing takes the mail account's colour when the pairing changes. With
/// `same_password`, the mail account's password is read, `sign_in` must
/// accept it for the DAV servers, and only then is it written into the DAV
/// account's own secret item; without it nothing is copied. Unpairing an
/// account that used the mail account's password makes sure its own item
/// holds a password (copying the mail account's when the item is empty) and
/// keeps the colour. Nothing is synced and nothing changes on the server.
///
/// # Errors
///
/// The account is not a DAV account, the mail account is not one of the
/// user's own mail accounts, its password cannot be read, `sign_in`
/// refused it, or the store or the secret store failed. Nothing is stored
/// when the sign-in fails.
pub(crate) async fn set_pairing<F, Fut>(
    store: &impl Store,
    secrets: &impl nomailer_core::shell::SecretStore,
    id: AccountId,
    mail: Option<AccountId>,
    same_password: bool,
    sign_in: F,
) -> Result<(), Failure>
where
    F: FnOnce(Account, String) -> Fut,
    Fut: std::future::Future<Output = Result<(), Failure>>,
{
    let account = store
        .account(id)
        .map_err(|e| Failure::other(store_error(&e)))?
        .ok_or_else(|| Failure::other("The account is gone."))?;
    if DavAddress::parse(&account.session_url).is_none() {
        return Err(Failure::other(
            "This is not a calendars and contacts account.",
        ));
    }
    let Some(mail_id) = mail else {
        if account.paired_secret
            && let Some(previous) = account.paired_with
        {
            // A Keychain that cannot be read is not an empty item: the
            // account's own password may differ from the mail account's.
            let own = secrets.get(&secret_key(id)).await.map_err(|e| {
                Failure::other(format!(
                    "Could not read the password from the Keychain ({e:?})."
                ))
            })?;
            if own.is_none_or(|p| p.is_empty())
                && let Ok(Some(p)) = secrets.get(&secret_key(previous)).await
                && !p.is_empty()
            {
                secrets.set(&secret_key(id), &p).await.map_err(|e| {
                    Failure::other(format!(
                        "Could not save the password in the Keychain ({e:?})."
                    ))
                })?;
            }
        }
        store
            .set_account_pairing(id, None, false)
            .map_err(|e| Failure::other(store_error(&e)))?;
        crate::logging::info("account", &format!("account {}: unpaired", id.0));
        return Ok(());
    };
    let mail = store
        .account(mail_id)
        .map_err(|e| Failure::other(store_error(&e)))?
        .filter(|a| {
            a.id != id && a.parent.is_none() && crate::subscription::provides_mail(&a.session_url)
        })
        .ok_or_else(|| Failure::other("That mail account is gone."))?;
    // The account's own password, put back if the store refuses the pairing.
    let mut previous = None;
    if same_password {
        let password = mail_password(secrets, &mail).await?;
        sign_in(account.clone(), password.clone()).await?;
        previous = secrets.get(&secret_key(id)).await.ok().flatten();
        secrets.set(&secret_key(id), &password).await.map_err(|e| {
            Failure::other(format!(
                "Could not save the password in the Keychain ({e:?})."
            ))
        })?;
    }
    if let Err(e) = store.set_account_pairing(id, Some(mail.id), same_password) {
        if let Some(p) = previous {
            let _ = secrets.set(&secret_key(id), &p).await;
        }
        return Err(Failure::other(store_error(&e)));
    }
    if account.paired_with != Some(mail.id)
        && let Some(colour) = mail.colour
    {
        // Best effort, as when it is added paired: the pairing stands.
        let _ = store.set_account_colour(id, Some(colour));
    }
    crate::logging::info(
        "account",
        &format!("account {}: paired with account {}", id.0, mail.id.0),
    );
    Ok(())
}

/// The user paired a DAV account with a mail account, changed the pairing
/// or ended it in the account's General tab or with Pair on the mail
/// account (card ux-82); see [`set_pairing`]. With `same_password`, the
/// mail account's password is sent only to the DAV account's own servers.
#[tauri::command]
pub async fn set_dav_pairing(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
    mail_id: Option<i64>,
    same_password: bool,
) -> Result<(), crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    let id = AccountId(account_id);
    crate::commands::blocking_checked(move || {
        let app = &app;
        crate::commands::block_on(set_pairing(
            &app.store,
            &app.secrets,
            id,
            mail_id.map(AccountId),
            same_password,
            |account, password| async move { check(app, &account, &password).await },
        ))
    })
    .await?;
    crate::windows::notify(&handle, "accounts");
    announce(&handle, id);
    Ok(())
}

/// The homes a change of a DAV account's servers, or Repair, offers.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct DavServersDto {
    pub calendars: Option<String>,
    pub contacts: Option<String>,
    /// They differ from the stored ones.
    pub changed: bool,
}

/// The stored account and its password, for a DAV account.
async fn stored_dav(app: &App, id: AccountId) -> Result<(Account, DavAddress, String), Failure> {
    let account = app
        .store
        .account(id)
        .map_err(|e| Failure::other(store_error(&e)))?
        .ok_or_else(|| Failure::other("The account is gone."))?;
    let dav = DavAddress::parse(&account.session_url)
        .ok_or_else(|| Failure::other("This is not a calendars and contacts account."))?;
    let password = app
        .secrets
        .get(&secret_key(id))
        .await
        .ok()
        .flatten()
        .ok_or_else(|| {
            Failure::new(
                nomailer_core::backend::mail::ErrorKind::Auth,
                "Enter the password again in the Server tab.".to_owned(),
            )
        })?;
    Ok((account, dav, password))
}

/// A home the user typed: `https:` only.
fn home(text: Option<&str>) -> Result<Option<nomailer_backend_dav::url::Url>, Failure> {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(None),
        Some(t) => nomailer_backend_dav::url::Url::parse(t)
            .map(Some)
            .map_err(|_| {
                Failure::other(
                    "This address is not secure. Use an address that starts with https://.",
                )
            }),
    }
}

/// Tests a DAV account's servers as typed and, with `save`, stores them;
/// see [`change_dav_servers`].
///
/// # Errors
///
/// A home is not `https:`, the sign-in or listing failed, or the store
/// failed; nothing is stored then.
pub async fn change_servers(
    app: &App,
    id: AccountId,
    calendars: Option<&str>,
    contacts: Option<&str>,
    save: bool,
) -> Result<DavServersDto, Failure> {
    let (account, stored, password) = stored_dav(app, id).await?;
    let cal = home(calendars)?;
    let card = home(contacts)?;
    if cal.is_none() && card.is_none() {
        return Err(Failure::other(
            "Enter the address of the calendars or the contacts.",
        ));
    }
    // Another calendar server is asked again whether it schedules.
    let scheduling = if cal == stored.cal {
        stored.scheduling.clone()
    } else {
        nomailer_backend_dav::Scheduling::Unknown
    };
    let next = DavAddress {
        create_cal: if cal == stored.cal {
            stored.create_cal
        } else {
            None
        },
        create_card: if card == stored.card {
            stored.create_card
        } else {
            None
        },
        cal,
        card,
        address: stored.address.clone(),
        via: stored.via,
        scheduling,
    };
    let changed = next != stored;
    let mut trial = account.clone();
    trial.session_url = next.session_url();
    check(app, &trial, &password).await?;
    if save && changed {
        app.store
            .change_connection(id, &trial.session_url, &account.username, false)
            .map_err(|e| Failure::other(store_error(&e)))?;
        crate::logging::info("account", &format!("account {}: dav servers changed", id.0));
        if let Err(e) = crate::mail::refresh_subscription(app, id).await {
            crate::logging::warn(
                "sync",
                &format!("account {}: refresh failed: {:?}", id.0, e.kind),
            );
        }
    }
    Ok(DavServersDto {
        calendars: next.cal.as_ref().map(|u| u.as_string()),
        contacts: next.card.as_ref().map(|u| u.as_string()),
        changed,
    })
}

/// Check against published settings for a DAV account; see
/// [`repair_dav`].
///
/// # Errors
///
/// Discovery finds nothing, points to another site, or the sign-in fails.
pub async fn repair(app: &App, id: AccountId) -> Result<DavServersDto, Failure> {
    let (account, stored, password) = stored_dav(app, id).await?;
    let (found, _) = discover(app, &stored.address, None).await?;
    if found.is_empty() || found.is_google() {
        return Err(Failure::other(
            "The address no longer publishes calendars or contacts. The servers below stay as they are.",
        ));
    }
    let known: Vec<&nomailer_backend_dav::url::Url> = [stored.cal.as_ref(), stored.card.as_ref()]
        .into_iter()
        .flatten()
        .collect();
    let trusted = [found.cal.as_ref(), found.card.as_ref()]
        .into_iter()
        .flatten()
        .all(|c| {
            known
                .iter()
                .any(|k| nomailer_backend_dav::url::host_allowed(k, &c.url))
        });
    if !trusted {
        return Err(Failure::other(
            "The address now points to another site. Check with your provider, then change the servers by hand.",
        ));
    }
    let fresh = nomailer_backend_dav::sign_in(
        &app.http,
        &found,
        &stored.address,
        &account.username,
        &password,
    )
    .await
    .map_err(|e| Failure::new(e.kind(), mail_error(&e)))?;
    Ok(DavServersDto {
        calendars: fresh.cal.as_ref().map(|u| u.as_string()),
        contacts: fresh.card.as_ref().map(|u| u.as_string()),
        changed: fresh.cal != stored.cal || fresh.card != stored.card,
    })
}

/// Tests a DAV account's servers as the user edited them (the homes in the
/// Server tab, `settings-acct-sheet-dav`), with its stored password sent
/// only to the hosts the user typed; with `save`, stores them once they
/// answer and refreshes the account. Nothing is stored when a test fails.
#[tauri::command]
pub async fn change_dav_servers(
    handle: tauri::AppHandle,
    app: AppState<'_>,
    account_id: i64,
    calendars: Option<String>,
    contacts: Option<String>,
    save: bool,
) -> Result<DavServersDto, crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    let id = AccountId(account_id);
    let dto = crate::commands::blocking_checked(move || {
        crate::commands::block_on(change_servers(
            &app,
            id,
            calendars.as_deref(),
            contacts.as_deref(),
            save,
        ))
    })
    .await?;
    if save {
        announce(&handle, id);
    }
    Ok(dto)
}

/// Check against published settings (Repair) for a DAV account: discovers
/// again from the stored address and, when the servers found are the
/// stored hosts or share their parent domain, signs in there with the
/// stored password to read the homes. Changes nothing; the Server tab
/// fills its form when they moved, and the user tests and saves.
#[tauri::command]
pub async fn repair_dav(
    app: AppState<'_>,
    account_id: i64,
) -> Result<DavServersDto, crate::commands::FailureDto> {
    let app = std::sync::Arc::clone(&app);
    let id = AccountId(account_id);
    crate::commands::blocking_checked(move || crate::commands::block_on(repair(&app, id))).await
}

#[cfg(test)]
mod pairing_tests {
    //! Card ux-82: pairing a stored DAV account, and ending its pairing,
    //! with an in-memory store and secret store; the sign-in is replaced.
    use super::*;
    use nomailer_core::shell::secrets::SecretError;
    use nomailer_store_sqlite::SqliteStore;
    use std::cell::{Cell, RefCell};
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    const MAIL_URL: &str = "imaps://imap.example.test:993?smtp=smtp.example.test:465";
    const DAV_URL: &str = "dav://cal.example.test/?cal=https%3A%2F%2Fcal.example.test%2Fu%2F&address=minh%40example.test&via=manual";

    fn run<T>(future: impl Future<Output = T>) -> T {
        match pin!(future).poll(&mut Context::from_waker(Waker::noop())) {
            Poll::Ready(output) => output,
            Poll::Pending => panic!("the fakes never wait"),
        }
    }

    #[derive(Default)]
    struct Fake {
        items: RefCell<HashMap<String, String>>,
        /// Reads fail, as a locked or denied Keychain does.
        broken: Cell<bool>,
    }

    impl nomailer_core::shell::SecretStore for Fake {
        async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
            if self.broken.get() {
                return Err(SecretError::Unavailable("locked".into()));
            }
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

    impl Fake {
        fn item(&self, id: AccountId) -> Option<String> {
            self.items.borrow().get(&secret_key(id)).cloned()
        }
        fn put(&self, id: AccountId, secret: &str) {
            self.items
                .borrow_mut()
                .insert(secret_key(id), secret.into());
        }
    }

    struct Setup {
        store: SqliteStore,
        secrets: Fake,
        mail: AccountId,
        dav: AccountId,
    }

    /// A mail account in colour 2 with "mail-secret", and a standalone DAV
    /// account in colour 5 with "own-secret".
    fn setup() -> Setup {
        let store = SqliteStore::open_in_memory().unwrap();
        let new = |name: &str, url: &str| {
            store
                .create_account(&NewAccount {
                    name: name.into(),
                    session_url: url.into(),
                    username: "minh@example.test".into(),
                })
                .unwrap()
        };
        let mail = new("Personal", MAIL_URL);
        let dav = new("minh@example.test", DAV_URL);
        store.set_account_colour(mail, Some(2)).unwrap();
        store.set_account_colour(dav, Some(5)).unwrap();
        let secrets = Fake::default();
        secrets.put(mail, "mail-secret");
        secrets.put(dav, "own-secret");
        Setup {
            store,
            secrets,
            mail,
            dav,
        }
    }

    fn pair(
        s: &Setup,
        mail: Option<AccountId>,
        same: bool,
        accept: bool,
    ) -> (Result<(), Failure>, Vec<String>) {
        let tried = RefCell::new(Vec::new());
        let result = run(set_pairing(
            &s.store,
            &s.secrets,
            s.dav,
            mail,
            same,
            |_, password| {
                tried.borrow_mut().push(password);
                async move {
                    if accept {
                        Ok(())
                    } else {
                        Err(Failure::new(
                            nomailer_core::backend::mail::ErrorKind::Auth,
                            "refused".to_owned(),
                        ))
                    }
                }
            },
        ));
        (result, tried.into_inner())
    }

    fn stored(s: &Setup) -> Account {
        s.store.account(s.dav).unwrap().unwrap()
    }

    #[test]
    fn pairing_without_the_password_copies_nothing_and_takes_the_colour() {
        let s = setup();
        let (result, tried) = pair(&s, Some(s.mail), false, true);
        result.unwrap();
        assert!(tried.is_empty(), "no sign-in without the shared password");
        let a = stored(&s);
        assert_eq!(a.paired_with, Some(s.mail));
        assert!(!a.paired_secret);
        assert_eq!(a.colour, Some(2));
        assert_eq!(s.secrets.item(s.dav).as_deref(), Some("own-secret"));
    }

    #[test]
    fn the_shared_password_is_tried_before_it_is_stored() {
        let s = setup();
        let (result, tried) = pair(&s, Some(s.mail), true, true);
        result.unwrap();
        assert_eq!(tried, ["mail-secret"]);
        let a = stored(&s);
        assert_eq!((a.paired_with, a.paired_secret), (Some(s.mail), true));
        assert_eq!(s.secrets.item(s.dav).as_deref(), Some("mail-secret"));
        assert_eq!(s.secrets.item(s.mail).as_deref(), Some("mail-secret"));
    }

    #[test]
    fn a_refused_shared_password_stores_nothing() {
        let s = setup();
        let (result, tried) = pair(&s, Some(s.mail), true, false);
        assert_eq!(
            result.unwrap_err().kind,
            nomailer_core::backend::mail::ErrorKind::Auth
        );
        assert_eq!(tried, ["mail-secret"]);
        let a = stored(&s);
        assert_eq!(
            (a.paired_with, a.paired_secret, a.colour),
            (None, false, Some(5))
        );
        assert_eq!(s.secrets.item(s.dav).as_deref(), Some("own-secret"));
    }

    #[test]
    fn a_mail_password_that_cannot_be_read_stores_nothing() {
        let s = setup();
        s.secrets.items.borrow_mut().remove(&secret_key(s.mail));
        let (result, tried) = pair(&s, Some(s.mail), true, true);
        assert!(result.is_err());
        assert!(tried.is_empty());
        assert_eq!(stored(&s).paired_with, None);
        assert_eq!(s.secrets.item(s.dav).as_deref(), Some("own-secret"));
    }

    #[test]
    fn unpairing_keeps_the_colour_and_the_password_in_use() {
        let s = setup();
        pair(&s, Some(s.mail), true, true).0.unwrap();
        let (result, tried) = pair(&s, None, false, true);
        result.unwrap();
        assert!(tried.is_empty());
        let a = stored(&s);
        assert_eq!(
            (a.paired_with, a.paired_secret, a.colour),
            (None, false, Some(2))
        );
        assert_eq!(s.secrets.item(s.dav).as_deref(), Some("mail-secret"));
        // A later change of the mail account's password does not reach it.
        s.secrets.put(s.mail, "changed");
        assert_eq!(s.secrets.item(s.dav).as_deref(), Some("mail-secret"));
    }

    #[test]
    fn unpairing_a_shared_password_without_an_own_item_copies_it() {
        let s = setup();
        pair(&s, Some(s.mail), true, true).0.unwrap();
        s.secrets.items.borrow_mut().remove(&secret_key(s.dav));
        pair(&s, None, false, true).0.unwrap();
        assert_eq!(s.secrets.item(s.dav).as_deref(), Some("mail-secret"));
    }

    #[test]
    fn unpairing_with_an_unreadable_keychain_changes_nothing() {
        let s = setup();
        pair(&s, Some(s.mail), true, true).0.unwrap();
        s.secrets.put(s.dav, "own-again");
        s.secrets.broken.set(true);
        assert!(pair(&s, None, false, true).0.is_err());
        s.secrets.broken.set(false);
        assert_eq!(stored(&s).paired_with, Some(s.mail));
        assert_eq!(s.secrets.item(s.dav).as_deref(), Some("own-again"));
    }

    #[test]
    fn unpairing_an_own_password_copies_nothing() {
        let s = setup();
        pair(&s, Some(s.mail), false, true).0.unwrap();
        s.secrets.items.borrow_mut().remove(&secret_key(s.dav));
        pair(&s, None, false, true).0.unwrap();
        assert_eq!(s.secrets.item(s.dav), None);
        assert_eq!(stored(&s).paired_with, None);
    }

    #[test]
    fn keeping_the_pairing_keeps_a_colour_chosen_since() {
        let s = setup();
        pair(&s, Some(s.mail), false, true).0.unwrap();
        s.store.set_account_colour(s.dav, Some(7)).unwrap();
        pair(&s, Some(s.mail), true, true).0.unwrap();
        assert_eq!(stored(&s).colour, Some(7));
        assert!(stored(&s).paired_secret);
    }

    #[test]
    fn only_a_mail_account_of_the_user_can_be_paired() {
        let s = setup();
        let other = s
            .store
            .create_account(&NewAccount {
                name: "Other calendars".into(),
                session_url: DAV_URL.into(),
                username: "x@example.test".into(),
            })
            .unwrap();
        assert!(pair(&s, Some(other), false, true).0.is_err());
        assert!(pair(&s, Some(s.dav), false, true).0.is_err());
        assert_eq!(stored(&s).paired_with, None);
        let calls = Cell::new(0);
        let not_dav = run(set_pairing(
            &s.store,
            &s.secrets,
            s.mail,
            None,
            false,
            |_, _| {
                calls.set(calls.get() + 1);
                async { Ok(()) }
            },
        ));
        assert!(not_dav.is_err());
        assert_eq!(calls.get(), 0);
    }
}
