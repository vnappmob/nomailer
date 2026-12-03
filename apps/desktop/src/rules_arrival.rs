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

/// The event the main window's status bar reads while the changes of Run
/// rules now are sent: "Running rules · 12 of 23".
pub const RULES_PROGRESS: &str = "rules-progress";

/// Progress of Run rules now, in messages.
#[derive(Serialize, Clone, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RulesProgress {
    pub account_id: i64,
    pub done: u32,
    pub total: u32,
}

/// The newest operation of the account's queue, as a floor for a run's own.
pub fn queued(app: &App, id: AccountId) -> i64 {
    app.store
        .operations(id)
        .ok()
        .and_then(|o| o.iter().map(|o| o.id.0).max())
        .unwrap_or(0)
}

/// Operations of the run still waiting: those newer than `floor`.
fn waiting(app: &App, id: AccountId, floor: i64) -> usize {
    app.store
        .operations(id)
        .map_or(0, |o| o.iter().filter(|o| o.id.0 > floor).count())
}

/// Messages of a run done, from its `added` operations, `left` of them
/// still waiting.
#[must_use]
pub fn progress(added: usize, left: usize, total: u32) -> u32 {
    if added == 0 {
        return total;
    }
    let left = left.min(added);
    let done = (added - left) as u64 * u64::from(total) / added as u64;
    u32::try_from(done).unwrap_or(total)
}

/// Reports to the main window how far the changes of Run rules now got,
/// until they are sent, two minutes pass without progress, or the account
/// is gone.
pub fn watch_run(
    app: std::sync::Arc<App>,
    handle: tauri::AppHandle,
    id: AccountId,
    floor: i64,
    total: u32,
) {
    use tauri::Emitter;
    let added = waiting(&app, id, floor);
    let _ = std::thread::Builder::new()
        .name("rules-progress".into())
        .spawn(move || {
            let mut last = u32::MAX;
            let mut since = std::time::Instant::now();
            loop {
                let done = progress(added, waiting(&app, id, floor), total);
                if done != last {
                    last = done;
                    since = std::time::Instant::now();
                    let _ = handle.emit(
                        RULES_PROGRESS,
                        RulesProgress {
                            account_id: id.0,
                            done,
                            total,
                        },
                    );
                }
                if done >= total || since.elapsed() > std::time::Duration::from_secs(120) {
                    if done < total {
                        // Offline or failing: the line goes; the changes
                        // wait in the queue like any other.
                        let _ = handle.emit(
                            RULES_PROGRESS,
                            RulesProgress {
                                account_id: id.0,
                                done: total,
                                total,
                            },
                        );
                    }
                    return;
                }
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        });
}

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
#[test]
fn progress_counts_the_runs_operations_done() {
    // The run added 6 operations for 3 messages.
    assert_eq!(progress(6, 6, 3), 0);
    assert_eq!(progress(6, 4, 3), 1);
    assert_eq!(progress(6, 0, 3), 3);
    assert_eq!(progress(0, 0, 2), 2);
}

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
