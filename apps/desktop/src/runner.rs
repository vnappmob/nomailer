//! Runs the core's operation queue in the background.
//!
//! One thread waits until the next operation is due, or until a command
//! wakes it, and then runs the due operations account by account. The core
//! decides what to do and when to retry; this module only supplies the
//! connection and the waiting.

use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use nomailer_core::model::AccountId;
use nomailer_core::pim::ops as pim_ops;
use nomailer_core::queue::{RunReport, postpone_due, run_due};
use nomailer_core::shell::{Clock, Store};

use crate::logging;
use crate::mail::{self, App, ConnectError};
use crate::platform::SystemClock;

/// Held while the runner sends an account's operations, and by a switch to
/// a moved mailbox (card ux-41, D51) while it sorts and rewrites the queue,
/// so no operation runs against the old server meanwhile. Never held while
/// waiting for the sync lock: the switch takes the sync lock first.
pub static QUEUE_LOCK: Mutex<()> = Mutex::new(());

/// Longest sleep between checks, so a clock change cannot stall the queue.
const MAX_IDLE: Duration = Duration::from_secs(60);

/// Starts the runner. Operations left in flight by a crash are retried.
pub fn start(app: Arc<App>, wake: Receiver<()>) {
    // Best effort: if this fails, the store is unusable and every command
    // reports it.
    let _ = app.store.reset_in_flight();
    std::thread::spawn(move || {
        // Invitations held for a calendar write that finished before the
        // app last quit (card ux-83).
        crate::held_invitations::release(&app);
        loop {
            let now = SystemClock.now_unix_millis();
            let next = app.store.next_due().ok().flatten();
            if next.is_some_and(|n| n <= now) {
                run_once(&app);
                continue;
            }
            let wait = next.map_or(MAX_IDLE, |n| {
                Duration::from_millis(u64::try_from(n - now).unwrap_or(0)).min(MAX_IDLE)
            });
            match wake.recv_timeout(wait) {
                Ok(()) | Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => return,
            }
            tauri::async_runtime::handle().block_on(mail::close_idle_connections(&app));
        }
    });
}

fn run_once(app: &App) {
    let now = SystemClock.now_unix_millis();
    let Ok(due) = app.store.due_operations(now) else {
        // The store failed; wait before trying again rather than spinning.
        std::thread::sleep(Duration::from_secs(5));
        return;
    };
    let mut accounts: Vec<AccountId> = due.iter().map(|o| o.account).collect();
    accounts.dedup();
    for account in accounts {
        tauri::async_runtime::handle().block_on(run_account(app, account));
    }
    // What was sent, refused or postponed shows in the outbox (card p2-37).
    app.queue_changed();
}

// The guard is held across awaits on purpose: this future is driven by
// `block_on` on the runner's own thread.
#[allow(clippy::await_holding_lock)]
async fn run_account(app: &App, account: AccountId) {
    let started = std::time::Instant::now();
    let Ok(held) = QUEUE_LOCK.lock() else {
        return;
    };
    let mut backend = match mail::connect_account(app, account).await {
        Ok(backend) => backend,
        Err(ConnectError {
            message, transient, ..
        }) => {
            logging::warn(
                "queue",
                &format!(
                    "account {}: not connected (transient={transient}): {message}",
                    account.0
                ),
            );
            let _ = postpone_due(&app.store, &SystemClock, account, &message, transient);
            let creating = creating_kinds(&app.store.operations(account).unwrap_or_default());
            announce_creates(app, account, creating);
            return;
        }
    };
    // What the user changed, so the sync after the run reads it back as the
    // server holds it (card p2-35, D79).
    let written = app
        .store
        .operations(account)
        .unwrap_or_default()
        .iter()
        .filter(|op| op.state != nomailer_core::model::OperationState::Failed)
        .fold(crate::side_steps::Steps::NONE, |steps, op| {
            steps.union(crate::side_steps::Steps::written_by(&op.kind))
        });
    // An account added with sending turned off (card ux-62) is marked
    // until a message from it is sent.
    let sends = |ops: &[nomailer_core::model::Operation]| {
        ops.iter()
            .filter(|op| matches!(op.kind, nomailer_core::model::OperationKind::Send(_)))
            .count()
    };
    let sending_off = app.settings.get().sending_off.contains(&account.0);
    let sends_before = if sending_off {
        sends(&app.store.operations(account).unwrap_or_default())
    } else {
        0
    };
    // Calendars and address books being created (card ux-80): the UI reads
    // their state again after the run, also when it only waited.
    let creating = creating_kinds(&app.store.operations(account).unwrap_or_default());
    // Mail operations first, then calendar and contact ones (P3), which
    // share the operations table but run in their own loop.
    let report = match run_due(&mut backend, &app.store, &SystemClock, account).await {
        Ok(mail) => pim_ops::run_due(&mut backend, &app.store, &SystemClock, account)
            .await
            .map(|pim| RunReport {
                done: mail.done + pim.done,
                failed: mail.failed + pim.failed,
                deferred: mail.deferred + pim.deferred,
                rolled_back: mail.rolled_back + pim.rolled_back,
            }),
        Err(e) => Err(e),
    };
    // The sync below takes the sync lock; never both at once.
    drop(held);
    announce_creates(app, account, creating);
    // Invitations sent as mail wait for the calendar write (card ux-83).
    crate::held_invitations::release(app);
    if sends_before > 0 && sends(&app.store.operations(account).unwrap_or_default()) < sends_before
    {
        let _ = app
            .settings
            .update(|s| s.sending_off.retain(|id| *id != account.0));
    }
    match report {
        Ok(report) if report.done + report.failed + report.deferred + report.rolled_back > 0 => {
            logging::info(
                "queue",
                &format!(
                    "account {}: done={} failed={} deferred={} rolled_back={}",
                    account.0, report.done, report.failed, report.deferred, report.rolled_back
                ),
            );
            // The connection goes back to the pool before the sync takes it.
            drop(backend);
            if report.changed_server() {
                // Show the result in Drafts and Sent; a failed sync is
                // reported the next time the user syncs. Side steps run for
                // the kinds just written, or when due.
                crate::side_steps::request(account, written);
                let _ = mail::sync_checked(app, account, false).await;
            }
            logging::debug(
                "timing",
                &format!(
                    "account {}: queue run in {} ms",
                    account.0,
                    started.elapsed().as_millis()
                ),
            );
        }
        Ok(_) => {}
        Err(e) => {
            logging::error("queue", &format!("account {}: {e:?}", account.0));
            std::thread::sleep(Duration::from_secs(5));
        }
    }
}

/// The kinds of the calendars and address books waiting to be created.
fn creating_kinds(ops: &[nomailer_core::model::Operation]) -> nomailer_core::push::SyncKinds {
    let mut kinds = nomailer_core::push::SyncKinds::default();
    for op in ops {
        if let nomailer_core::model::OperationKind::CreateCollection { kind, .. } = op.kind {
            match kind {
                nomailer_core::backend::pim::PimKind::Calendar => kinds.calendar = true,
                nomailer_core::backend::pim::PimKind::Contacts => kinds.contacts = true,
            }
        }
    }
    kinds
}

/// Tells the windows to read the creates again (card ux-80).
fn announce_creates(app: &App, account: AccountId, kinds: nomailer_core::push::SyncKinds) {
    use tauri::Emitter;
    if let (Some(handle), Some(event)) = (app.handle.get(), crate::push::pim_event(account, kinds))
    {
        let _ = handle.emit(crate::push::PIM_CHANGED, event);
        crate::due::nudge();
    }
}
