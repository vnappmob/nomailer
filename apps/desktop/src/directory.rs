//! Commands for the organization's directory (card p4-21): the cached
//! listing for the Directory view, Add room and autocomplete comes from the
//! local store (invariant 1); Refresh reads the server again. See
//! "Directory, rooms and event fields" in the architecture document.

use std::sync::Arc;

use nomailer_core::directory::{self, DirectoryState};
use nomailer_core::model::AccountId;
use nomailer_core::share::Principal;
use nomailer_core::shell::Store;
use serde::Serialize;
use tauri::State;

use crate::mail::{self, App, store_error};
use crate::platform::SystemClock;

type AppState<'a> = State<'a, Arc<App>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryEntryDto {
    id: String,
    /// `individual`, `group`, `location`, `resource` or `other`.
    kind: &'static str,
    name: String,
    email: Option<String>,
    description: Option<String>,
}

impl From<Principal> for DirectoryEntryDto {
    fn from(p: Principal) -> Self {
        Self {
            id: p.id,
            kind: p.kind.as_str(),
            name: p.name,
            email: p.email,
            description: p.description,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DirectoryDto {
    /// `listed`, `refused`, `unsupported`, or `unknown` before the first
    /// listing.
    state: &'static str,
    /// When the listing was read, milliseconds since the Unix epoch.
    refreshed_at: Option<i64>,
    /// Every listed principal, by name; the user's own address left out.
    entries: Vec<DirectoryEntryDto>,
}

/// The stored directory serving `account` (its parent's for a linked
/// account).
pub fn directory_of(app: &App, account: AccountId) -> Result<DirectoryDto, String> {
    let dir = directory::directory_account(&app.store, account).map_err(|e| store_error(&e))?;
    let info = app
        .store
        .directory_state(dir)
        .map_err(|e| store_error(&e))?;
    let own: Vec<String> = app
        .store
        .account(dir)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|a| a.username.to_lowercase())
        .collect();
    let entries = app
        .store
        .directory(dir)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .filter(|p| {
            p.email
                .as_ref()
                .is_none_or(|e| !own.contains(&e.to_lowercase()))
        })
        .map(Into::into)
        .collect();
    Ok(DirectoryDto {
        state: info.map_or("unknown", |i| i.state.as_str()),
        refreshed_at: info.map(|i| i.refreshed_at),
        entries,
    })
}

/// The directory from the store; works offline.
#[tauri::command]
pub fn directory_list(app: AppState<'_>, account_id: i64) -> Result<DirectoryDto, String> {
    directory_of(&app, AccountId(account_id))
}

/// Reads the directory from the server now, then returns it.
#[tauri::command]
pub async fn refresh_directory(app: AppState<'_>, account_id: i64) -> Result<DirectoryDto, String> {
    use nomailer_core::shell::Clock;
    let app = Arc::clone(&app);
    let account = AccountId(account_id);
    let dir = directory::directory_account(&app.store, account).map_err(|e| store_error(&e))?;
    let mut backend = mail::connect_account(&app, dir)
        .await
        .map_err(|e| e.message)?;
    let state = directory::refresh(
        &mut backend,
        &app.store,
        dir,
        SystemClock.now_unix_millis(),
        true,
    )
    .await
    .map_err(|e| nomailer_core::queue::describe(&e))?;
    if state == Some(DirectoryState::Listed) {
        crate::logging::info("directory", &format!("account {}: listed", dir.0));
    }
    directory_of(&app, account)
}
