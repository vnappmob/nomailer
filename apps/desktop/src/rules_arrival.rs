//! Rules that run on this computer on new mail of an IMAP account whose
//! server keeps no rules (card p5-14, D82): the step after a mail sync, and
//! the status-bar line after a catch-up. See "Rules on this computer for
//! IMAP accounts" in the architecture document.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};

use nomailer_core::model::AccountId;
use nomailer_core::rules_sync::{ArrivalRun, apply_on_arrival};
use nomailer_core::shell::Store;
use nomailer_core::sync::SyncReport;
use serde::Serialize;

use crate::backend::AccountBackend;
use crate::mail::App;
use crate::platform::SystemClock;

/// The event the main window's status bar reads after a catch-up that
/// moved mail.
pub const RULES_SORTED: &str = "rules-sorted";

/// Accounts whose rules ran on arrival in this app run: the first step of
/// each is a catch-up.
static RAN: Mutex<BTreeSet<AccountId>> = Mutex::new(BTreeSet::new());

/// One destination folder of a catch-up.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct SortedFolder {
    pub name: String,
    pub count: usize,
}

/// What the status bar shows: "Rules moved N new messages", with the
/// account and the folders in the tooltip.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RulesSorted {
    pub account_id: i64,
    pub account: String,
    pub moved: usize,
    pub folders: Vec<SortedFolder>,
}

/// Runs the account's rules on the mail the sync stored, when its rules
/// run on arrival; returns what to show after a catch-up that moved mail.
/// Failures are logged and do not fail the sync.
pub fn run(
    app: &App,
    id: AccountId,
    backend: &AccountBackend,
    report: &SyncReport,
) -> Option<RulesSorted> {
    let first = !RAN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .contains(&id);
    let ran = match apply_on_arrival(backend, &app.store, &SystemClock, id, report, first) {
        Ok(ran) => ran,
        Err(e) => {
            crate::logging::warn("sync", &format!("account {}: rules on arrival: {e}", id.0));
            return None;
        }
    };
    if nomailer_core::backend::sieve::SieveScripts::rules_on_arrival(backend) {
        RAN.lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(id);
    }
    if ran.changed + ran.failed > 0 {
        crate::logging::info(
            "sync",
            &format!(
                "account {}: rules on arrival changed={} moved={} failed={} catch_up={}",
                id.0,
                ran.changed,
                ran.moved_total(),
                ran.failed,
                ran.catch_up
            ),
        );
        app.wake_queue();
    }
    sorted(app, id, &ran)
}

/// Forgets that the account's rules ran in this app run, as a new app run
/// would.
#[cfg(test)]
pub fn forget(id: AccountId) {
    RAN.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .remove(&id);
}

/// The status-bar line of a catch-up that moved mail.
fn sorted(app: &App, id: AccountId, ran: &ArrivalRun) -> Option<RulesSorted> {
    if !ran.catch_up || ran.moved_total() == 0 {
        return None;
    }
    let folders = ran
        .moved
        .iter()
        .map(|(m, count)| SortedFolder {
            name: app
                .store
                .mailbox(*m)
                .ok()
                .flatten()
                .map(|m| m.name)
                .unwrap_or_default(),
            count: *count,
        })
        .collect();
    let account = app
        .store
        .account(id)
        .ok()
        .flatten()
        .map(|a| a.name)
        .unwrap_or_default();
    Some(RulesSorted {
        account_id: id.0,
        account,
        moved: ran.moved_total(),
        folders,
    })
}

/// Sends the line to the main window.
pub fn announce(app: &App, sorted: &RulesSorted) {
    let Some(handle) = app.handle.get() else {
        return;
    };
    use tauri::Emitter;
    let _ = handle.emit(RULES_SORTED, sorted);
}
