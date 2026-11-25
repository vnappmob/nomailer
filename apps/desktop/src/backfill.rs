//! Runs the core's header backfill in the background (card ux-33, D49).
//!
//! One thread takes one page per account in turn through
//! [`nomailer_core::sync::backfill_step`], under the same lock as a sync,
//! so a sync, a server search or Load older never interleaves with a page.
//! The core decides what to list; this module only paces it, waits while
//! the account cannot be reached, and tells the UI how far each folder has
//! come. See "Mail sync coverage" in the architecture document.
//!
//! The same thread checks complete folders against the server after each
//! sync of an account and repairs a folder whose counts differ, a page at a
//! time ([`nomailer_core::reconcile`], card ux-34).
//!
//! The pause on Low Power Mode and metered networks, and the slower pace on
//! battery, come with the body prefetch (a later slice); until then the
//! backfill runs whatever the conditions.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use nomailer_core::backend::mail::ErrorKind;
use nomailer_core::model::{AccountId, MailboxId};
use nomailer_core::reconcile::{self, CheckMemo, Repair, RepairStep};
use nomailer_core::shell::Store;
use nomailer_core::sync::{BackfillStep, SyncError, backfill_step};
use serde::Serialize;

use crate::backend::AccountBackend;
use crate::logging;
use crate::mail::{self, App};

/// Time between two rounds of pages. A page is at most two JMAP requests
/// (the ids, then the summaries the store lacks), so one round a second
/// keeps each account at most at 120 background requests a minute.
const PAGE_INTERVAL: Duration = Duration::from_secs(1);
/// Longest wait while nothing is left to do, so a folder the server added
/// without a sync waking the thread is still filled.
const IDLE: Duration = Duration::from_secs(300);
/// Wait after the network or the server failed (HTTP 429 included): at
/// least a minute.
const NETWORK_PAUSE: Duration = Duration::from_secs(60);
/// Wait after any other failure.
const FAILURE_PAUSE: Duration = Duration::from_secs(300);

/// What the UI is told after each page: the folder's stored and server
/// counts, as the store holds them now.
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CoverageDto {
    pub account_id: i64,
    pub mailbox_id: i64,
    pub stored: u32,
    pub total: Option<u32>,
    pub done: bool,
}

/// The running backfill: the folder the user has open and the way to wake
/// the thread.
struct Backfill {
    focus: Mutex<Option<MailboxId>>,
    wake: Mutex<Sender<Wake>>,
}

/// Why the thread was woken.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wake {
    /// A sync of the account succeeded: the server can be reached, so a
    /// pause of the account ends, and its complete folders are checked.
    Synced(AccountId),
    /// The user opened another folder, which goes first. A pause stays:
    /// only a successful sync ends one (D49).
    Focus,
}

static BACKFILL: OnceLock<Backfill> = OnceLock::new();

/// Starts the thread. Called once at start-up.
pub fn start(app: Arc<App>) {
    let (wake, woken) = mpsc::channel();
    if BACKFILL
        .set(Backfill {
            focus: Mutex::new(None),
            wake: Mutex::new(wake),
        })
        .is_err()
    {
        return;
    }
    std::thread::spawn(move || run(&app, &woken));
}

/// Wakes the thread after a successful sync of `account`. Does nothing
/// before [`start`] (tests).
pub fn synced(account: AccountId) {
    send(Wake::Synced(account));
}

fn send(why: Wake) {
    if let Some(b) = BACKFILL.get()
        && let Ok(wake) = b.wake.lock()
    {
        // The thread only stops with the app.
        let _ = wake.send(why);
    }
}

/// The folder the user has open, which the backfill takes first (D49).
pub fn focus(mailbox: Option<MailboxId>) {
    if let Some(b) = BACKFILL.get() {
        if let Ok(mut focus) = b.focus.lock() {
            if *focus == mailbox {
                return;
            }
            *focus = mailbox;
        }
        send(Wake::Focus);
    }
}

fn focused() -> Option<MailboxId> {
    BACKFILL
        .get()
        .and_then(|b| b.focus.lock().ok().and_then(|f| *f))
}

/// Why an account is left alone for now, and the checks and repairs it
/// has waiting.
#[derive(Default)]
struct Idle {
    /// Its backend cannot list ids; constant for the app run.
    unsupported: HashSet<AccountId>,
    /// Every folder is complete, or the account has not synced yet; looked
    /// at again when the thread is woken.
    settled: HashSet<AccountId>,
    /// Not before this time, after a failure. Only a successful sync of
    /// the account ends it early (D49).
    paused: HashMap<AccountId, Instant>,
    /// Synced since its folders were last checked.
    check_due: HashSet<AccountId>,
    /// What the checks found consistent, per account.
    memos: HashMap<AccountId, CheckMemo>,
    /// Folders whose counts differ, waiting for a repair.
    repairs: HashMap<AccountId, VecDeque<MailboxId>>,
    /// The repair in progress, per account.
    repairing: HashMap<AccountId, Repair>,
}

impl Idle {
    fn woken(&mut self, why: Wake) {
        match why {
            Wake::Synced(id) => {
                self.settled.remove(&id);
                self.paused.remove(&id);
                self.check_due.insert(id);
            }
            // The open folder may be one still to fill.
            Wake::Focus => self.settled.clear(),
        }
    }

    fn is_paused(&self, id: AccountId, now: Instant) -> bool {
        self.paused.get(&id).is_some_and(|until| *until > now)
    }

    /// The account has a check or a repair to do.
    fn has_reconcile_work(&self, id: AccountId) -> bool {
        self.check_due.contains(&id)
            || self.repairing.contains_key(&id)
            || self.repairs.get(&id).is_some_and(|q| !q.is_empty())
    }
}

fn run(app: &App, woken: &Receiver<Wake>) {
    let mut idle = Idle::default();
    let mut backends: HashMap<AccountId, AccountBackend> = HashMap::new();
    loop {
        let now = Instant::now();
        let accounts = app.store.accounts().unwrap_or_default();
        let mut worked = false;
        for account in accounts {
            let id = account.id;
            // Only accounts whose last sync found a backend that lists ids
            // (POP3 downloads everything), so no other account is connected
            // here.
            if !mail::backfills(app, id)
                || idle.unsupported.contains(&id)
                || idle.is_paused(id, now)
            {
                continue;
            }
            let reconciling = idle.has_reconcile_work(id);
            if !reconciling && idle.settled.contains(&id) {
                continue;
            }
            let result = if reconciling {
                tauri::async_runtime::handle()
                    .block_on(reconcile_step(app, id, &mut idle, &mut backends))
                    .map(|()| None)
            } else {
                tauri::async_runtime::handle()
                    .block_on(page(app, id, &mut backends))
                    .map(Some)
            };
            match result {
                Ok(None) => {
                    worked = true;
                    // A settled account keeps no connection once its
                    // checks and repairs are done.
                    if idle.settled.contains(&id) && !idle.has_reconcile_work(id) {
                        backends.remove(&id);
                    }
                }
                Ok(Some(BackfillStep::More { mailbox, .. })) => {
                    worked = true;
                    announce(app, id, mailbox);
                }
                Ok(Some(BackfillStep::Done | BackfillStep::Waiting)) => {
                    idle.settled.insert(id);
                    backends.remove(&id);
                }
                Err(Failure::Unsupported) => {
                    idle.unsupported.insert(id);
                    backends.remove(&id);
                }
                Err(Failure::Other { kind, message }) => {
                    backends.remove(&id);
                    let pause = if kind == ErrorKind::Network {
                        NETWORK_PAUSE
                    } else {
                        FAILURE_PAUSE
                    };
                    logging::warn(
                        "backfill",
                        &format!(
                            "account {}: paused for {} s: {message}",
                            id.0,
                            pause.as_secs()
                        ),
                    );
                    idle.paused.insert(id, now + pause);
                }
            }
        }
        let wait = if worked {
            PAGE_INTERVAL
        } else {
            // Until the first pause ends, or the idle wait.
            idle.paused
                .values()
                .filter_map(|until| until.checked_duration_since(Instant::now()))
                .min()
                .map_or(IDLE, |d| d.min(IDLE))
        };
        match woken.recv_timeout(wait) {
            Ok(why) => {
                idle.woken(why);
                // Several wakes may have queued up.
                while let Ok(why) = woken.try_recv() {
                    idle.woken(why);
                }
            }
            // A folder the server added without a sync waking the thread
            // is still filled; a pause ends by its time.
            Err(RecvTimeoutError::Timeout) if !worked => idle.settled.clear(),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }
    }
}

/// The account's backend, kept between pages, connected on first use.
async fn backend_for<'a>(
    app: &App,
    id: AccountId,
    backends: &'a mut HashMap<AccountId, AccountBackend>,
) -> Result<&'a mut AccountBackend, Failure> {
    Ok(match backends.entry(id) {
        std::collections::hash_map::Entry::Occupied(entry) => entry.into_mut(),
        std::collections::hash_map::Entry::Vacant(entry) => {
            let backend = mail::connect_account(app, id)
                .await
                .map_err(|e| Failure::Other {
                    kind: e.kind,
                    message: e.message,
                })?;
            entry.insert(backend)
        }
    })
}

fn failure(e: &SyncError) -> Failure {
    match e {
        SyncError::Unsupported(_) => Failure::Unsupported,
        e => Failure::Other {
            kind: e.kind(),
            message: format!("{e}"),
        },
    }
}

/// One unit of reconciliation (card ux-34): the check of the account's
/// complete folders after a sync, or one page of a folder's repair. Counts
/// only reach the log, never ids or subjects.
// Held across awaits for the reason given at `page`.
#[allow(clippy::await_holding_lock)]
async fn reconcile_step(
    app: &App,
    id: AccountId,
    idle: &mut Idle,
    backends: &mut HashMap<AccountId, AccountBackend>,
) -> Result<(), Failure> {
    let _guard = app.sync_lock.lock().map_err(|_| Failure::Other {
        kind: ErrorKind::Other,
        message: "an earlier sync failed unexpectedly".into(),
    })?;
    if idle.check_due.remove(&id) {
        let memo = idle.memos.entry(id).or_default();
        // Most checks end here: every count matches the folder list.
        if reconcile::suspects(&app.store, id, memo)
            .map_err(|e| failure(&e))?
            .is_empty()
        {
            return Ok(());
        }
        let backend = backend_for(app, id, backends).await?;
        let report = reconcile::check(backend, &app.store, id, memo)
            .await
            .map_err(|e| failure(&e))?;
        logging::debug(
            "reconcile",
            &format!(
                "account {}: counted {} folders, {} differ, {} inconclusive",
                id.0,
                report.counted,
                report.differ.len(),
                report.inconclusive
            ),
        );
        let queue = idle.repairs.entry(id).or_default();
        for mailbox in report.differ {
            let running = idle
                .repairing
                .get(&id)
                .is_some_and(|r| r.mailbox() == mailbox);
            if !running && !queue.contains(&mailbox) {
                queue.push_back(mailbox);
            }
        }
        return Ok(());
    }
    let repair = match idle.repairing.remove(&id) {
        Some(repair) => repair,
        None => {
            let Some(mailbox) = idle.repairs.get_mut(&id).and_then(VecDeque::pop_front) else {
                return Ok(());
            };
            match Repair::start(&app.store, mailbox) {
                Ok(repair) => repair,
                // The folder went away since the check.
                Err(SyncError::NotFound) => return Ok(()),
                Err(e) => return Err(failure(&e)),
            }
        }
    };
    let mut repair = repair;
    let backend = backend_for(app, id, backends).await?;
    match reconcile::repair_step(backend, &app.store, &mut repair)
        .await
        .map_err(|e| failure(&e))?
    {
        RepairStep::More => {
            idle.repairing.insert(id, repair);
        }
        RepairStep::Done(r) => {
            logging::info(
                "reconcile",
                &format!(
                    "account {}: mailbox {} repaired: fetched={} removed={} kept={}",
                    id.0,
                    repair.mailbox().0,
                    r.fetched,
                    r.removed,
                    r.kept
                ),
            );
            announce(app, id, repair.mailbox());
        }
    }
    Ok(())
}

enum Failure {
    Unsupported,
    Other { kind: ErrorKind, message: String },
}

// The guard is held across awaits on purpose, as in `mail::sync`: this
// future is driven by `block_on` on the backfill thread, never on the
// async executor.
#[allow(clippy::await_holding_lock)]
async fn page(
    app: &App,
    id: AccountId,
    backends: &mut HashMap<AccountId, AccountBackend>,
) -> Result<BackfillStep, Failure> {
    let _guard = app.sync_lock.lock().map_err(|_| Failure::Other {
        kind: ErrorKind::Other,
        message: "an earlier sync failed unexpectedly".into(),
    })?;
    // A connection is kept between pages, so a JMAP page costs no session
    // request and an IMAP listing is searched once; it is dropped after a
    // failure or when the account is done.
    let backend = backend_for(app, id, backends).await?;
    let started = Instant::now();
    let step = backfill_step(backend, &app.store, id, focused()).await;
    match step {
        Ok(step) => {
            if let BackfillStep::More {
                mailbox,
                stored,
                done,
            } = step
            {
                logging::debug(
                    "timing",
                    &format!(
                        "account {}: backfill page of mailbox {} in {} ms (stored={stored} done={done})",
                        id.0,
                        mailbox.0,
                        started.elapsed().as_millis()
                    ),
                );
            }
            Ok(step)
        }
        Err(e) => Err(failure(&e)),
    }
}

/// The coverage of one folder, from the store.
pub fn coverage(app: &App, account: AccountId, mailbox: MailboxId) -> Option<CoverageDto> {
    let stored = app
        .store
        .mailbox_stored_counts(account)
        .ok()?
        .into_iter()
        .find(|(m, _)| *m == mailbox)
        .map_or(0, |(_, n)| n);
    let row = app.store.mailbox(mailbox).ok()??;
    Some(CoverageDto {
        account_id: account.0,
        mailbox_id: mailbox.0,
        stored,
        total: row.total,
        done: row.backfill_done,
    })
}

/// Tells the UI how far a folder has come. A round takes at least
/// [`PAGE_INTERVAL`], so this runs at most once a second per account.
fn announce(app: &App, account: AccountId, mailbox: MailboxId) {
    use tauri::Emitter;
    let (Some(handle), Some(dto)) = (app.handle.get(), coverage(app, account, mailbox)) else {
        return;
    };
    let _ = handle.emit("mail-coverage", dto);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Only a successful sync ends a pause (D49): opening a folder during a
    /// pause after HTTP 429 or a server error must not retry at once.
    #[test]
    fn only_a_successful_sync_ends_a_pause() {
        let (a, b) = (AccountId(1), AccountId(2));
        let now = Instant::now();
        let mut idle = Idle::default();
        idle.paused.insert(a, now + NETWORK_PAUSE);
        idle.paused.insert(b, now + NETWORK_PAUSE);
        idle.settled.insert(b);

        idle.woken(Wake::Focus);
        assert!(idle.is_paused(a, now) && idle.is_paused(b, now));
        // The open folder may still be incomplete.
        assert!(idle.settled.is_empty());
        assert!(!idle.has_reconcile_work(a));

        idle.settled.insert(b);
        idle.woken(Wake::Synced(a));
        assert!(!idle.is_paused(a, now));
        assert!(idle.is_paused(b, now), "another account's pause stays");
        assert!(idle.settled.contains(&b));
        // The synced account's complete folders are checked next.
        assert!(idle.has_reconcile_work(a) && !idle.has_reconcile_work(b));
    }
}
