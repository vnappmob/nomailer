//! Calendars and address books the user creates (card ux-80): from the empty
//! state of an account whose server can create them (`cal-dav-empty`,
//! `contacts-dav-empty`) and after Add account (`settings-add-account-dav-
//! empty`). The core stores a placeholder and queues the create; this module
//! offers the commands, the state of each create for the UI and the refused
//! ones with Try again.

use std::collections::HashSet;
use std::sync::Arc;

use nomailer_core::backend::pim::PimKind;
use nomailer_core::model::{AccountId, OperationId, OperationKind, OperationState};
use nomailer_core::pim::ops::{self, PimError};
use nomailer_core::pim::{CollectionId, PimStore as _};
use nomailer_core::shell::Store as _;
use serde::Serialize;

use crate::mail::{App, store_error};
use crate::platform::{OsRandom, SystemClock};

type AppState<'a> = tauri::State<'a, Arc<App>>;

/// The kind named by the UI: `calendar` or `contacts`.
fn kind_of(kind: &str) -> Result<PimKind, String> {
    PimKind::parse(kind).ok_or_else(|| "Choose a calendar or an address book.".to_owned())
}

fn noun(kind: PimKind) -> &'static str {
    match kind {
        PimKind::Calendar => "calendar",
        PimKind::Contacts => "address book",
    }
}

fn create_error(kind: PimKind, e: &PimError) -> String {
    match e {
        PimError::Store(e) => store_error(e),
        PimError::Invalid(why) => format!("The {} cannot be created: {why}.", noun(kind)),
        PimError::NotFound => "That create is no longer waiting. Try creating it again.".into(),
        PimError::ReadOnly => format!("This account cannot create a {}.", noun(kind)),
    }
}

/// The collections of the account whose create waits for the server: tried
/// and deferred (offline, or the server could not be reached), shown as
/// "Waiting to create <name> on <host>".
pub fn waiting(app: &App, account: AccountId) -> HashSet<CollectionId> {
    app.store
        .operations(account)
        .unwrap_or_default()
        .into_iter()
        .filter(|o| o.state == OperationState::Pending && o.last_error.is_some())
        .filter_map(|o| match o.kind {
            OperationKind::CreateCollection { collection, .. } => Some(collection),
            _ => None,
        })
        .collect()
}

/// Stores a calendar or address book the user created and wakes the queue.
///
/// # Errors
///
/// The name or colour cannot be used, or the store failed.
pub fn create(
    app: &App,
    account: AccountId,
    kind: PimKind,
    name: &str,
    color: Option<&str>,
) -> Result<CollectionId, String> {
    let id = ops::create_collection(
        &app.store,
        &OsRandom,
        &SystemClock,
        account,
        kind,
        name,
        color,
    )
    .map_err(|e| create_error(kind, &e))?;
    crate::logging::info(
        "queue",
        &format!("account {}: create {} queued", account.0, kind.as_str()),
    );
    app.wake_queue();
    Ok(id)
}

/// Creates a calendar (`kind` `calendar`, with a colour) or an address book
/// (`contacts`) on the account's server through the operation queue. It is
/// listed at once.
#[tauri::command]
pub fn create_collection(
    app: AppState<'_>,
    account_id: i64,
    kind: String,
    name: String,
    color: Option<String>,
) -> Result<i64, String> {
    let kind = kind_of(&kind)?;
    create(&app, AccountId(account_id), kind, &name, color.as_deref()).map(|c| c.0)
}

/// A create the server refused, for the red line under the account's
/// group: "Couldn't create <name>: <reason>." with Try again.
#[derive(Serialize, Debug, Clone, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RefusedCreateDto {
    operation_id: i64,
    /// `calendar` or `contacts`.
    kind: &'static str,
    name: String,
    reason: String,
}

/// The account's refused creates of calendars and address books.
#[tauri::command]
pub fn refused_creates(
    app: AppState<'_>,
    account_id: i64,
) -> Result<Vec<RefusedCreateDto>, String> {
    Ok(ops::refused_creates(&app.store, AccountId(account_id))
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|r| RefusedCreateDto {
            operation_id: r.operation.0,
            kind: r.kind.as_str(),
            name: r.name,
            reason: r.reason,
        })
        .collect())
}

/// Try again for a refused create: queues the same calendar or address book
/// again.
#[tauri::command]
pub fn retry_create_collection(
    app: AppState<'_>,
    account_id: i64,
    operation_id: i64,
) -> Result<i64, String> {
    let account = AccountId(account_id);
    let id = ops::retry_create(
        &app.store,
        &OsRandom,
        &SystemClock,
        account,
        OperationId(operation_id),
    )
    .map_err(|e| create_error(PimKind::Calendar, &e))?;
    app.wake_queue();
    Ok(id.0)
}

/// What Add account creates on a server without calendars or address books
/// when the user left "Create a calendar and an address book on the server"
/// ticked (`settings-add-account-dav-empty`): after the first refresh, a
/// "Calendar" or "Contacts" for each kind the account has a home for, no
/// collection of and the server creates. Returns the kinds queued.
pub fn create_missing(app: &App, account: AccountId) -> Vec<PimKind> {
    let Ok(Some(row)) = app.store.account(account) else {
        return Vec::new();
    };
    let Some(dav) = nomailer_backend_dav::DavAddress::parse(&row.session_url) else {
        return Vec::new();
    };
    let mut made = Vec::new();
    for (kind, home, can, name) in [
        (
            PimKind::Calendar,
            dav.cal.is_some(),
            dav.create_cal,
            "Calendar",
        ),
        (
            PimKind::Contacts,
            dav.card.is_some(),
            dav.create_card,
            "Contacts",
        ),
    ] {
        let empty = app
            .store
            .collections(account, kind)
            .is_ok_and(|c| c.is_empty());
        if home && can == Some(true) && empty && create(app, account, kind, name, None).is_ok() {
            made.push(kind);
        }
    }
    made
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_and_errors_read_plainly() {
        assert_eq!(kind_of("calendar"), Ok(PimKind::Calendar));
        assert_eq!(kind_of("contacts"), Ok(PimKind::Contacts));
        assert!(kind_of("mail").is_err());
        assert_eq!(
            create_error(PimKind::Contacts, &PimError::Invalid("enter a name")),
            "The address book cannot be created: enter a name."
        );
    }
}
