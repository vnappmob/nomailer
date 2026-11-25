//! Commands for shared folders, calendars and address books (cards p4-16
//! and p4-17). Share lists come from the local store (invariant 1); every
//! share change goes through the operation queue (invariant 2). Only the
//! directory search of the Share dialog asks the server, as typing in a
//! search field does. See "Shared mailboxes, calendars and address books,
//! delegation" in the architecture document.

use std::collections::BTreeSet;
use std::sync::Arc;

use nomailer_core::backend::mail::MailError;
use nomailer_core::backend::pim::PimKind;
use nomailer_core::model::{AccountId, MailboxId};
use nomailer_core::pim::ops::PimError;
use nomailer_core::pim::{CollectionId, PimStore};
use nomailer_core::share::{self, SharePreset, ShareRow, ShareTarget};
use nomailer_core::shell::Store;
use serde::Serialize;
use tauri::State;

use crate::mail::{self, App, store_error};
use crate::platform::SystemClock;

type AppState<'a> = State<'a, Arc<App>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ShareRowDto {
    principal_id: String,
    name: String,
    email: Option<String>,
    /// `reviewer`, `editor` or `owner`; `None` shows "Custom".
    preset: Option<&'static str>,
    pending: bool,
}

impl From<ShareRow> for ShareRowDto {
    fn from(r: ShareRow) -> Self {
        Self {
            principal_id: r.principal,
            name: r.name,
            email: r.email,
            preset: r.preset.map(SharePreset::as_str),
            pending: r.pending,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PrincipalDto {
    id: String,
    name: String,
    email: Option<String>,
    kind: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LinkedSummaryDto {
    account_id: i64,
    name: String,
    owner_email: Option<String>,
    folders: Vec<SharedItemDto>,
    calendars: Vec<SharedItemDto>,
    address_books: Vec<SharedItemDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SharedItemDto {
    name: String,
    preset: Option<&'static str>,
}

fn items(list: Vec<(String, Option<SharePreset>)>) -> Vec<SharedItemDto> {
    list.into_iter()
        .map(|(name, preset)| SharedItemDto {
            name,
            preset: preset.map(SharePreset::as_str),
        })
        .collect()
}

fn parse_preset(name: Option<&str>) -> Result<Option<SharePreset>, String> {
    match name {
        None => Ok(None),
        Some(n) => SharePreset::parse(n)
            .map(Some)
            .ok_or_else(|| "Choose a permission level.".to_owned()),
    }
}

/// Who a folder is shared with, from the store.
#[tauri::command]
pub fn folder_shares(app: AppState<'_>, mailbox_id: i64) -> Result<Vec<ShareRowDto>, String> {
    let folder = app
        .store
        .mailbox(MailboxId(mailbox_id))
        .map_err(|e| store_error(&e))?
        .ok_or("This folder no longer exists.")?;
    let shares = folder.access.and_then(|a| a.share_with).unwrap_or_default();
    let principals = app
        .store
        .principals(principals_account(&app, folder.account)?)
        .map_err(|e| store_error(&e))?;
    let pending = share::pending_folder_shares(&app.store, folder.account, &folder.remote_id)
        .map_err(|e| store_error(&e))?;
    Ok(
        share::share_rows(ShareTarget::Mailbox, &shares, &principals, &pending)
            .into_iter()
            .map(ShareRowDto::from)
            .collect(),
    )
}

/// Who a calendar or address book is shared with, from the store.
#[tauri::command]
pub fn collection_shares(
    app: AppState<'_>,
    collection_id: i64,
) -> Result<Vec<ShareRowDto>, String> {
    let c = app
        .store
        .collection(CollectionId(collection_id))
        .map_err(|e| store_error(&e))?
        .ok_or("This calendar or address book no longer exists.")?;
    let target = target_of(c.kind);
    let principals = app
        .store
        .principals(principals_account(&app, c.account)?)
        .map_err(|e| store_error(&e))?;
    let pending: BTreeSet<String> = c.pending_shares.keys().cloned().collect();
    Ok(
        share::share_rows(target, &c.effective_shares(), &principals, &pending)
            .into_iter()
            .map(ShareRowDto::from)
            .collect(),
    )
}

/// Shares a folder with a principal at a preset, or stops sharing it when
/// `preset` is absent.
#[tauri::command]
pub fn share_folder(
    app: AppState<'_>,
    mailbox_id: i64,
    principal_id: String,
    preset: Option<String>,
) -> Result<(), String> {
    let rights =
        parse_preset(preset.as_deref())?.map(|p| share::preset_rights(ShareTarget::Mailbox, p));
    share::share_mailbox(
        &app.store,
        &SystemClock,
        MailboxId(mailbox_id),
        &principal_id,
        rights.as_ref(),
    )
    .map_err(|e| mail::queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

/// Shares a calendar or address book with a principal at a preset, or
/// stops sharing it when `preset` is absent.
#[tauri::command]
pub fn share_collection(
    app: AppState<'_>,
    collection_id: i64,
    principal_id: String,
    preset: Option<String>,
) -> Result<(), String> {
    let c = app
        .store
        .collection(CollectionId(collection_id))
        .map_err(|e| store_error(&e))?
        .ok_or("This calendar or address book no longer exists.")?;
    let rights =
        parse_preset(preset.as_deref())?.map(|p| share::preset_rights(target_of(c.kind), p));
    share::share_collection(
        &app.store,
        &SystemClock,
        c.id,
        &principal_id,
        rights.as_ref(),
    )
    .map_err(|e| match e {
        PimError::ReadOnly => "You cannot share this calendar or address book.".to_owned(),
        PimError::NotFound => "This calendar or address book no longer exists.".to_owned(),
        PimError::Invalid(why) => sentence(why),
        PimError::Store(e) => store_error(&e),
    })?;
    app.wake_queue();
    Ok(())
}

/// Searches the server's directory for people to share with. Needs the
/// network; the user's own principal is left out.
#[tauri::command]
pub async fn search_principals(
    app: AppState<'_>,
    account_id: i64,
    text: String,
) -> Result<Vec<PrincipalDto>, String> {
    let app = Arc::clone(&app);
    let account = principals_account(&app, AccountId(account_id))?;
    let mut backend = mail::connect_account(&app, account)
        .await
        .map_err(|e| e.message)?;
    let own: Vec<String> = app
        .store
        .account(account)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|a| a.username.to_lowercase())
        .collect();
    let found = share::search_principals(&mut backend, &app.store, account, &text)
        .await
        .map_err(|e| match e {
            MailError::Rejected(_) => "Your server does not let you search its directory; type \
                                       the full address."
                .to_owned(),
            MailError::Unsupported(_) => {
                "Your server does not support sharing with other people.".to_owned()
            }
            other => nomailer_core::queue::describe(&other),
        })?;
    Ok(found
        .into_iter()
        .filter(|p| {
            p.email
                .as_ref()
                .is_none_or(|e| !own.contains(&e.to_lowercase()))
        })
        .map(|p| PrincipalDto {
            id: p.id,
            name: p.name,
            email: p.email,
            kind: p.kind.as_str(),
        })
        .collect())
}

/// What other people share with the user through this account, for
/// Settings, Accounts.
#[tauri::command]
pub fn shared_with_me(app: AppState<'_>, account_id: i64) -> Result<Vec<LinkedSummaryDto>, String> {
    Ok(share::linked_summaries(&app.store, AccountId(account_id))
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|s| LinkedSummaryDto {
            account_id: s.account.0,
            name: s.name,
            owner_email: s.owner_email,
            folders: items(s.folders),
            calendars: items(s.calendars),
            address_books: items(s.address_books),
        })
        .collect())
}

/// A core message as a sentence: first letter upper case, a full stop at
/// the end; safe for any text.
fn sentence(why: &str) -> String {
    let mut chars = why.chars();
    let mut out: String = chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default();
    if !out.is_empty() && !out.ends_with('.') {
        out.push('.');
    }
    out
}

fn target_of(kind: PimKind) -> ShareTarget {
    match kind {
        PimKind::Calendar => ShareTarget::Calendar,
        PimKind::Contacts => ShareTarget::AddressBook,
    }
}

/// Principals belong to the user's own account: a linked account looks
/// them up through its parent.
fn principals_account(app: &App, account: AccountId) -> Result<AccountId, String> {
    let stored = app
        .store
        .account(account)
        .map_err(|e| store_error(&e))?
        .ok_or("The account no longer exists.")?;
    Ok(stored.parent.unwrap_or(account))
}

#[cfg(test)]
mod tests {
    use super::sentence;

    #[test]
    fn messages_become_sentences_whatever_their_text() {
        assert_eq!(
            sentence("choose a permission level"),
            "Choose a permission level."
        );
        assert_eq!(sentence(""), "");
        assert_eq!(sentence("\u{e9}t\u{e9}"), "\u{c9}t\u{e9}.");
        assert_eq!(sentence("done."), "Done.");
    }
}
