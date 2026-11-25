//! Runs the core's operation queue in the background.
//!
//! One thread waits until the next operation is due, or until a command
//! wakes it, and then runs the due operations account by account. The core
//! decides what to do and when to retry; this module only supplies the
//! connection and the waiting.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Duration;

use nomailer_core::model::AccountId;
use nomailer_core::pim::ops as pim_ops;
use nomailer_core::queue::{RunReport, postpone_due, run_due};
use nomailer_core::shell::{Clock, Store};

use crate::logging;
use crate::mail::{self, App, ConnectError};
use crate::platform::SystemClock;

/// Longest sleep between checks, so a clock change cannot stall the queue.
const MAX_IDLE: Duration = Duration::from_secs(60);

/// Starts the runner. Operations left in flight by a crash are retried.
pub fn start(app: Arc<App>, wake: Receiver<()>) {
    // Best effort: if this fails, the store is unusable and every command
    // reports it.
    let _ = app.store.reset_in_flight();
    std::thread::spawn(move || {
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
}

async fn run_account(app: &App, account: AccountId) {
    let started = std::time::Instant::now();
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
            return;
        }
    };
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
                // reported the next time the user syncs.
                let _ = mail::sync(app, account).await;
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
