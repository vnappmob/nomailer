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
use nomailer_core::shell::{Clock, SecretStore as _, Store};
use nomailer_core::sync::SyncReport;
use serde::Serialize;

use crate::mail::{App, Failure, mail_error, store_error};
use crate::platform::SystemClock;
use crate::subscription::{NoMailBackend, NoMailPim};

/// How often the background thread refreshes a DAV account.
const REFRESH_MS: i64 = 15 * 60 * 1000;

/// When each account was last refreshed (or last failed), for the app run.
static REFRESHED_AT: Mutex<Option<HashMap<i64, i64>>> = Mutex::new(None);

fn last_refresh(id: AccountId) -> Option<i64> {
    REFRESHED_AT
        .lock()
        .ok()
        .and_then(|m| m.as_ref().and_then(|m| m.get(&id.0).copied()))
}

fn note_refresh(id: AccountId, at: i64) {
    if let Ok(mut m) = REFRESHED_AT.lock() {
        m.get_or_insert_with(HashMap::new).insert(id.0, at);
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

/// Refreshes a DAV account's calendars and contacts: every 15 minutes, or at
/// once with `force` (Sync, Refresh now, a new account). The caller holds
/// the sync lock. Returns the counts of both kinds together, or a default
/// report when nothing was due.
///
/// # Errors
///
/// The server or the store failed; what is stored stays.
pub async fn refresh(app: &App, account: &Account, force: bool) -> Result<SyncReport, Failure> {
    let id = account.id;
    let now = SystemClock.now_unix_millis();
    if !force && last_refresh(id).is_some_and(|at| (0..REFRESH_MS).contains(&(now - at))) {
        return Ok(SyncReport::default());
    }
    note_refresh(id, now);
    let mut backend = crate::mail::connect_account(app, id)
        .await
        .map_err(Failure::from)?;
    let mut total = SyncReport::default();
    for kind in [PimKind::Calendar, PimKind::Contacts] {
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
async fn discover(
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
    let id = store
        .create_account(&NewAccount {
            name: "Calendars and contacts".into(),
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
    }
}

/// What the Add account sheet sends when the user chooses Add.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewDavAccount {
    /// The address typed.
    address: String,
    /// The server URL typed, when the user entered one.
    url: Option<String>,
    /// The hosts the sheet showed; the password goes nowhere else.
    hosts: Vec<String>,
    /// A user name other than the address, when entered.
    username: Option<String>,
    password: String,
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
    let NewDavAccount {
        address,
        url,
        hosts,
        username,
        password,
    } = request;
    let app = std::sync::Arc::clone(&app);
    let account = crate::commands::blocking_checked(move || {
        let account = crate::commands::block_on(add(
            &app,
            &address,
            url.as_deref(),
            &hosts,
            username.as_deref(),
            &password,
        ))?;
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
