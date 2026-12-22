//! Runs the core's background work on mail (cards ux-33 and ux-35, D49):
//! the header backfill and the body prefetch with the body cache's limit.
//!
//! One thread takes one step per account in turn through
//! [`nomailer_core::prefetch::Background::step`], under the same lock as a
//! sync, so a sync or a server search never interleaves with a step. The
//! core decides what to list or fetch and in which order, what the power
//! and network conditions allow, and how long to wait after each step at
//! the account's download speed (card perf-07, D109); this module keeps a
//! due time per account and sleeps until the earliest, waits while the
//! account cannot be reached or the conditions pause it, and tells the UI
//! how far each folder has come. See "Mail sync coverage" and "Download
//! speed" in the architecture document.
//!
//! The same thread checks complete folders against the server after each
//! sync of an account and repairs a folder whose counts differ, a page at a
//! time ([`nomailer_core::reconcile`], card ux-34).
//! Those checks and repairs wait while the conditions pause background
//! work, as the backfill does.

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use nomailer_core::backend::mail::{ErrorKind, MailBackend, ServerBudget};
use nomailer_core::model::{AccountId, MailboxId};
use nomailer_core::prefetch::{self, Background, Pace, Step};
use nomailer_core::reconcile::{self, CheckMemo, Repair, RepairStep};
use nomailer_core::shell::Store;
use nomailer_core::sync::SyncError;
use serde::Serialize;

use crate::backend::AccountBackend;
use crate::conditions::SystemConditions;
use crate::logging;
use crate::mail::{self, App};

/// After a step the thread lets go of the sync lock at least this long,
/// also when the core asks for no pause (Fast, recent mail), so that a
/// sync waiting for the lock gets it.
const LOCK_YIELD: Duration = Duration::from_millis(10);
/// While the conditions pause the background, how often they are read
/// again, so it resumes soon after they end.
const CONDITIONS_POLL: Duration = Duration::from_secs(30);
/// Longest wait while nothing is left to do, so a folder the server added
/// without a sync waking the thread is still filled.
const IDLE: Duration = Duration::from_secs(300);
/// Wait after the network or the server failed (HTTP 429 included): at
/// least a minute.
const NETWORK_PAUSE: Duration = Duration::from_secs(60);
/// Wait after any other failure.
const FAILURE_PAUSE: Duration = Duration::from_secs(300);
/// After a check or a repair fails other than by the network or the
/// sign-in, the folder's repair waits this long before a check may start
/// it again, doubled after each failure in a row up to
/// [`REPAIR_RETRY_MAX`] (card ux-39). The account is not paused: its
/// backfill and prefetch go on.
const REPAIR_RETRY: Duration = Duration::from_secs(300);
const REPAIR_RETRY_MAX: Duration = Duration::from_secs(3600);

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

/// The running backfill: the folder the user has open, whether the user
/// scrolled to its end, and the way to wake the thread.
struct Backfill {
    focus: Mutex<Focus>,
    wake: Mutex<Sender<Wake>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Focus {
    open: Option<MailboxId>,
    /// The user reached the end of the open folder while it is incomplete:
    /// its backfill runs even while the conditions pause the background.
    demanded: bool,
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

/// Why an account's background work waits after a failure, for Settings
/// (card ux-36): the network, or anything else the server answered with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waiting {
    Network,
    Server,
}

/// The accounts paused after a failure, with when the pause ends. Written by
/// the thread, read by [`offline_mail`].
static PAUSES: Mutex<Option<HashMap<AccountId, (Waiting, Instant)>>> = Mutex::new(None);

fn publish_pause(id: AccountId, why: Option<(Waiting, Instant)>) {
    if let Ok(mut pauses) = PAUSES.lock() {
        let map = pauses.get_or_insert_with(HashMap::new);
        match why {
            Some(w) => map.insert(id, w),
            None => map.remove(&id),
        };
    }
}

fn pause_of(id: AccountId, now: Instant) -> Option<Waiting> {
    PAUSES
        .lock()
        .ok()?
        .as_ref()?
        .get(&id)
        .filter(|(_, until)| *until > now)
        .map(|(w, _)| *w)
}

/// Starts the thread. Called once at start-up.
pub fn start(app: Arc<App>) {
    let (wake, woken) = mpsc::channel();
    if BACKFILL
        .set(Backfill {
            focus: Mutex::new(Focus::default()),
            wake: Mutex::new(wake),
        })
        .is_err()
    {
        return;
    }
    crate::conditions::start();
    std::thread::spawn(move || run(&app, &woken));
}

/// Longest one step of [`refold_search`] holds the database.
const REFOLD_STEP: Duration = Duration::from_millis(20);

/// Folds `đ` in the search index rows of an older version, once, in the
/// background (card perf-12, D111). Each step is short and the pause after it
/// lets the UI's reads through; a failure is logged and the rest is folded at
/// the next start.
pub fn refold_search(app: Arc<App>) {
    std::thread::spawn(move || {
        loop {
            match app.store.refold_search_step(REFOLD_STEP) {
                Ok(true) => std::thread::sleep(REFOLD_STEP),
                Ok(false) => return,
                Err(e) => {
                    logging::warn("search", &format!("updating the search index failed: {e}"));
                    return;
                }
            }
        }
    });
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

/// The folder the user has open, which the backfill takes first (D49);
/// `at_end` when the user scrolled to the end of it, so that its backfill
/// runs even while the conditions pause the background.
pub fn focus(mailbox: Option<MailboxId>, at_end: bool) {
    if let Some(b) = BACKFILL.get() {
        if let Ok(mut focus) = b.focus.lock() {
            let next = Focus {
                open: mailbox,
                demanded: mailbox.is_some()
                    && (at_end || (focus.demanded && focus.open == mailbox)),
            };
            if *focus == next {
                return;
            }
            *focus = next;
        }
        send(Wake::Focus);
    }
}

/// The body window or the storage limit changed (card ux-36): a longer
/// window or a larger limit starts the prefetch again, so every account is
/// looked at again. A pause stays, as for a folder opened.
pub fn policy_changed() {
    send(Wake::Focus);
}

fn focused() -> Focus {
    BACKFILL
        .get()
        .and_then(|b| b.focus.lock().ok().map(|f| *f))
        .unwrap_or_default()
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
    /// Folders whose repair failed: the failures in a row, and the time
    /// before which a check does not start the repair again.
    repair_retry: HashMap<(AccountId, MailboxId), (u32, Instant)>,
    /// The core's background state, per account.
    work: HashMap<AccountId, Background>,
    /// Waiting for the conditions to allow background work.
    held: HashSet<AccountId>,
    /// When each account working in the background may take its next
    /// step, as the core's pace says (D109).
    due: HashMap<AccountId, Instant>,
}

impl Idle {
    fn woken(&mut self, why: Wake) {
        match why {
            Wake::Synced(id) => {
                self.settled.remove(&id);
                self.paused.remove(&id);
                publish_pause(id, None);
                self.check_due.insert(id);
                if let Some(work) = self.work.get_mut(&id) {
                    work.synced();
                }
            }
            // The open folder may be one still to fill.
            Wake::Focus => self.settled.clear(),
        }
    }

    fn is_paused(&self, id: AccountId, now: Instant) -> bool {
        self.paused.get(&id).is_some_and(|until| *until > now)
    }

    /// Queues the repair of the folders a check found differing, except
    /// one already queued or running, or waiting after a failure.
    fn queue_repairs(&mut self, id: AccountId, differ: Vec<MailboxId>, now: Instant) {
        let queue = self.repairs.entry(id).or_default();
        for mailbox in differ {
            let running = self
                .repairing
                .get(&id)
                .is_some_and(|r| r.mailbox() == mailbox);
            let waiting = self
                .repair_retry
                .get(&(id, mailbox))
                .is_some_and(|(_, until)| *until > now);
            if !running && !waiting && !queue.contains(&mailbox) {
                queue.push_back(mailbox);
            }
        }
    }

    /// Whether every one of `mailboxes` waits after a failed repair, so a
    /// check now could start none of them.
    fn all_waiting(&self, id: AccountId, mailboxes: &[MailboxId], now: Instant) -> bool {
        mailboxes.iter().all(|m| {
            self.repair_retry
                .get(&(id, *m))
                .is_some_and(|(_, until)| *until > now)
        })
    }

    /// A check (`mailbox` `None`) or a repair failed (card ux-39). A
    /// failure of the network or the sign-in is returned, so the account
    /// pauses as after a failed backfill page: its backfill would fail the
    /// same way. Any other failure (a refused request, the store) holds
    /// back only this folder's repair, for [`REPAIR_RETRY`] doubled after
    /// each failure in a row, and the account's other work goes on.
    fn reconcile_failed(
        &mut self,
        id: AccountId,
        mailbox: Option<MailboxId>,
        failure: Failure,
        now: Instant,
    ) -> Result<(), Failure> {
        let message = match failure {
            Failure::Other { kind, message }
                if kind != ErrorKind::Network && kind != ErrorKind::Auth =>
            {
                message
            }
            failure => return Err(failure),
        };
        let Some(mailbox) = mailbox else {
            // The next sync checks again.
            logging::warn(
                "reconcile",
                &format!("account {}: check failed: {message}", id.0),
            );
            return Ok(());
        };
        let entry = self.repair_retry.entry((id, mailbox)).or_insert((0, now));
        entry.0 = entry.0.saturating_add(1);
        let wait = REPAIR_RETRY
            .saturating_mul(1 << entry.0.saturating_sub(1).min(8))
            .min(REPAIR_RETRY_MAX);
        entry.1 = now + wait;
        logging::warn(
            "reconcile",
            &format!(
                "account {}: repair of mailbox {} failed, retried after {} s: {message}",
                id.0,
                mailbox.0,
                wait.as_secs()
            ),
        );
        Ok(())
    }

    /// The account has a check or a repair to do.
    fn has_reconcile_work(&self, id: AccountId) -> bool {
        self.check_due.contains(&id)
            || self.repairing.contains_key(&id)
            || self.repairs.get(&id).is_some_and(|q| !q.is_empty())
    }
}

/// The pace of an account's background work now: the conditions, read at
/// every step, its download speed and its server's budget, as the
/// connected backend declares it (D109; unmeasured before it connects).
/// The step itself says how to pace the next one; this decides whether the
/// conditions pause the account and how its checks are paced.
fn account_pace(app: &App, id: AccountId, backend: Option<&AccountBackend>) -> Pace {
    let speed = app
        .store
        .body_policy(id)
        .map(|p| p.speed)
        .unwrap_or_default();
    let budget = backend.map(|b| b.raw_fetch().budget).unwrap_or_default();
    prefetch::pace(&SystemConditions, speed, budget)
}

fn run(app: &App, woken: &Receiver<Wake>) {
    let mut idle = Idle::default();
    let mut backends: HashMap<AccountId, AccountBackend> = HashMap::new();
    loop {
        let now = Instant::now();
        // Accounts without mail have nothing to fill (D59).
        let accounts = mail::mail_accounts(app.store.accounts().unwrap_or_default());
        idle.held.clear();
        for account in accounts {
            let id = account.id;
            // Only accounts whose last sync found a backend that lists ids
            // (POP3 downloads everything), so no other account is connected
            // here.
            if !mail::backfills(app, id)
                || idle.unsupported.contains(&id)
                || idle.is_paused(id, now)
            {
                idle.due.remove(&id);
                continue;
            }
            // Its pause after the last step has not passed yet.
            if idle.due.get(&id).is_some_and(|due| *due > now) {
                continue;
            }
            // Read before every step; the core decides what they mean.
            let pace = account_pace(app, id, backends.get(&id));
            let reconciling = idle.has_reconcile_work(id) && !matches!(pace, Pace::Paused(_));
            if !reconciling && idle.settled.contains(&id) {
                idle.due.remove(&id);
                continue;
            }
            let started = Instant::now();
            let result = if reconciling {
                tauri::async_runtime::handle()
                    .block_on(reconcile_step(app, id, &mut idle, &mut backends))
                    .map(|()| None)
            } else {
                let work = idle.work.entry(id).or_default();
                tauri::async_runtime::handle()
                    .block_on(step(app, id, work, pace, &mut backends))
                    .map(Some)
            };
            let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
            let mut next = |ms: u64| {
                let wait = Duration::from_millis(ms).max(LOCK_YIELD);
                idle.due.insert(id, Instant::now() + wait);
            };
            match result {
                Ok(None) => {
                    // A check or a repair page: at most a few requests.
                    if let Pace::Run(p) = pace {
                        next(p.wait_after(2, elapsed));
                    }
                    // A settled account keeps no connection once its
                    // checks and repairs are done.
                    if idle.settled.contains(&id) && !idle.has_reconcile_work(id) {
                        backends.remove(&id);
                    }
                }
                Ok(Some(step)) => {
                    if let Some(ms) = prefetch::wait_after(&step, elapsed) {
                        next(ms);
                    }
                    match step {
                        Step::Backfill { mailbox, also, .. } => {
                            announce(app, id, mailbox);
                            for other in also.into_iter().flatten() {
                                announce(app, id, other);
                            }
                        }
                        Step::Bodies { .. } => {}
                        Step::Done | Step::Waiting => {
                            idle.settled.insert(id);
                            idle.due.remove(&id);
                            backends.remove(&id);
                        }
                        Step::Paused(_) => {
                            // No connection is kept while the conditions last.
                            idle.held.insert(id);
                            idle.due.remove(&id);
                            backends.remove(&id);
                        }
                    }
                }
                Err(Failure::Unsupported) => {
                    idle.unsupported.insert(id);
                    idle.due.remove(&id);
                    backends.remove(&id);
                }
                Err(Failure::Other { kind, message }) => {
                    idle.due.remove(&id);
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
                    let why = if kind == ErrorKind::Network {
                        Waiting::Network
                    } else {
                        Waiting::Server
                    };
                    publish_pause(id, Some((why, now + pause)));
                }
            }
        }
        // Accounts with work go again at their due time; otherwise until
        // the first pause ends, the conditions are read again, or the idle
        // wait.
        let working = !idle.due.is_empty();
        let limit = if working {
            idle.due
                .values()
                .map(|due| due.saturating_duration_since(Instant::now()))
                .min()
                .unwrap_or(IDLE)
        } else if idle.held.is_empty() {
            IDLE
        } else {
            CONDITIONS_POLL
        };
        let wait = idle
            .paused
            .values()
            .filter_map(|until| until.checked_duration_since(Instant::now()))
            .min()
            .map_or(limit, |d| d.min(limit));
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
            Err(RecvTimeoutError::Timeout) if !working => idle.settled.clear(),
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
    let now = Instant::now();
    if idle.check_due.remove(&id) {
        let memo = idle.memos.entry(id).or_default();
        let suspects: Vec<MailboxId> = match reconcile::suspects(&app.store, id, memo) {
            Ok(s) => s.into_iter().map(|(m, _)| m).collect(),
            Err(e) => return idle.reconcile_failed(id, None, failure(&e), now),
        };
        // Most checks end here: every count matches the folder list, or
        // the folders that differ wait after a failed repair.
        if idle.all_waiting(id, &suspects, now) {
            return Ok(());
        }
        let backend = backend_for(app, id, backends).await?;
        let memo = idle.memos.entry(id).or_default();
        let report = match reconcile::check(backend, &app.store, id, memo).await {
            Ok(report) => report,
            Err(e) => return idle.reconcile_failed(id, None, failure(&e), now),
        };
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
        idle.queue_repairs(id, report.differ, now);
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
                Err(e) => return idle.reconcile_failed(id, Some(mailbox), failure(&e), now),
            }
        }
    };
    let mut repair = repair;
    let backend = backend_for(app, id, backends).await?;
    // A failed step drops the repair; a check after a later sync finds the
    // difference again once the folder's retry time has passed.
    let step = match reconcile::repair_step(backend, &app.store, &mut repair).await {
        Ok(step) => step,
        Err(e) => {
            return idle.reconcile_failed(id, Some(repair.mailbox()), failure(&e), now);
        }
    };
    match step {
        RepairStep::More => {
            idle.repairing.insert(id, repair);
        }
        RepairStep::Done(r) => {
            idle.repair_retry.remove(&(id, repair.mailbox()));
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
async fn step(
    app: &App,
    id: AccountId,
    work: &mut Background,
    pace: Pace,
    backends: &mut HashMap<AccountId, AccountBackend>,
) -> Result<Step, Failure> {
    let focus = focused();
    let demanded = focus.open.filter(|_| focus.demanded);
    // Paused with no folder the user waits for: no connection at all, so a
    // pause costs no request (the core would answer `Paused` anyway).
    if let (Pace::Paused(reason), None) = (pace, demanded) {
        return Ok(Step::Paused(reason));
    }
    let _guard = app.sync_lock.lock().map_err(|_| Failure::Other {
        kind: ErrorKind::Other,
        message: "an earlier sync failed unexpectedly".into(),
    })?;
    // A connection is kept between steps, so a JMAP page costs no session
    // request and an IMAP listing is searched once; it is dropped after a
    // failure, while the conditions pause the account, or when it is done.
    let backend = backend_for(app, id, backends).await?;
    let started = Instant::now();
    let step = work
        .step(
            backend,
            &app.store,
            id,
            focus.open,
            demanded,
            &SystemConditions,
            crate::platform::unix_seconds(),
        )
        .await;
    match step {
        Ok(step) => {
            if let Step::Backfill { done: true, .. } = step {
                // A folder is complete: held changes may find their message
                // or be dropped (card ux-41).
                crate::account_settings::apply_held(app, id);
            }
            match step {
                Step::Backfill {
                    mailbox,
                    stored,
                    done,
                    ..
                } => logging::debug(
                    "timing",
                    &format!(
                        "account {}: backfill page of mailbox {} in {} ms (stored={stored} done={done})",
                        id.0,
                        mailbox.0,
                        started.elapsed().as_millis()
                    ),
                ),
                Step::Bodies {
                    stored,
                    bytes,
                    evicted,
                    ..
                } => logging::debug(
                    "timing",
                    &format!(
                        "account {}: prefetched {stored} bodies ({bytes} octets) in {} ms, evicted {evicted}",
                        id.0,
                        started.elapsed().as_millis()
                    ),
                ),
                Step::Paused(reason) => logging::debug(
                    "backfill",
                    &format!("account {}: paused by the conditions ({reason:?})", id.0),
                ),
                Step::Done | Step::Waiting => {}
            }
            Ok(step)
        }
        Err(e) => Err(failure(&e)),
    }
}

/// Runs the account's background work until nothing is left, for the
/// opt-in tests: the same steps as the thread, `pace` apart, without the
/// conditions. Returns the bodies stored and evicted.
#[cfg(test)]
pub async fn run_to_done(
    app: &App,
    id: AccountId,
    pace: Duration,
) -> Result<(usize, usize), String> {
    let mut backend = mail::connect_account(app, id)
        .await
        .map_err(|e| e.message)?;
    let mut work = Background::new();
    let (mut bodies, mut evicted) = (0, 0);
    loop {
        match work
            .step(
                &mut backend,
                &app.store,
                id,
                None,
                None,
                &nomailer_core::shell::UnknownConditions,
                crate::platform::unix_seconds(),
            )
            .await
            .map_err(|e| format!("{e}"))?
        {
            Step::Bodies {
                stored, evicted: e, ..
            } => {
                bodies += stored;
                evicted += e;
            }
            Step::Backfill { .. } => {}
            Step::Done | Step::Waiting | Step::Paused(_) => return Ok((bodies, evicted)),
        }
        tokio::time::sleep(pace).await;
    }
}

/// What [`run_paced`] measured: each step's time from the start and the
/// requests the core counted for it, and the totals.
#[cfg(test)]
#[derive(Debug, Default)]
pub struct PacedRun {
    /// (time since the start, requests) of every step that worked.
    pub steps: Vec<(Duration, u32)>,
    pub bodies: usize,
    pub pages: usize,
    /// When the last step of recent mail ended (D109).
    pub recent_until: Option<Duration>,
    /// Network or server failures, each followed by the thread's pause.
    pub failures: u32,
    pub elapsed: Duration,
    /// Time inside header backfill steps, inside body steps, and asleep
    /// between steps (card perf-08).
    pub in_backfill: Duration,
    pub in_bodies: Duration,
    pub asleep: Duration,
    /// Octets of the bodies stored.
    pub body_bytes: u64,
    /// When the last header backfill page ended.
    pub headers_until: Option<Duration>,
}

/// Runs the account's background work to the end as the thread paces it
/// at the account's download speed (card perf-07, D109), for the opt-in
/// tests: the core's pause after each step, at least [`LOCK_YIELD`], and
/// [`NETWORK_PAUSE`] after a failure (at most three). The conditions count
/// as unknown, so the battery slows nothing.
#[cfg(test)]
pub async fn run_paced(app: &App, id: AccountId) -> Result<PacedRun, String> {
    use nomailer_core::shell::UnknownConditions;
    let mut backend = mail::connect_account(app, id)
        .await
        .map_err(|e| e.message)?;
    let mut work = Background::new();
    let mut run = PacedRun::default();
    let start = Instant::now();
    loop {
        let started = Instant::now();
        let step = match work
            .step(
                &mut backend,
                &app.store,
                id,
                None,
                None,
                &UnknownConditions,
                crate::platform::unix_seconds(),
            )
            .await
        {
            Ok(step) => step,
            Err(e) if run.failures < 3 && e.kind() != ErrorKind::Auth => {
                run.failures += 1;
                println!("step failed ({:?}), waiting as the thread does", e.kind());
                tokio::time::sleep(NETWORK_PAUSE).await;
                backend = mail::connect_account(app, id)
                    .await
                    .map_err(|e| e.message)?;
                continue;
            }
            Err(e) => return Err(format!("{e}")),
        };
        let took = started.elapsed();
        let elapsed = u64::try_from(took.as_millis()).unwrap_or(u64::MAX);
        match step {
            Step::Backfill {
                requests, recent, ..
            } => {
                run.pages += 1;
                run.in_backfill += took;
                run.headers_until = Some(start.elapsed());
                run.steps.push((start.elapsed(), requests));
                if recent {
                    run.recent_until = Some(start.elapsed());
                }
            }
            Step::Bodies {
                stored,
                bytes,
                requests,
                recent,
                ..
            } => {
                run.bodies += stored;
                run.body_bytes += bytes;
                run.in_bodies += took;
                run.steps.push((start.elapsed(), requests));
                if recent {
                    run.recent_until = Some(start.elapsed());
                }
            }
            Step::Done | Step::Waiting | Step::Paused(_) => break,
        }
        let ms = prefetch::wait_after(&step, elapsed).unwrap_or(0);
        let slept = Instant::now();
        tokio::time::sleep(Duration::from_millis(ms).max(LOCK_YIELD)).await;
        run.asleep += slept.elapsed();
    }
    run.elapsed = start.elapsed();
    // The thread drops an account's backend when its work is done; so
    // does a measured run, so that memory read after it compares.
    drop(backend);
    Ok(run)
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

/// An account's "Offline mail" as Settings and the status bar show it (card
/// ux-36, D49). Sizes in bytes.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct OfflineMailDto {
    /// `offline`: the account fills its lists and downloads contents in the
    /// background; `downloads`: it keeps its mail on this computer in full
    /// (POP3), so there is nothing to set.
    pub kind: &'static str,
    /// Months of mail whose contents are downloaded ahead; 0 for all.
    pub window_months: u32,
    /// The storage limit in MiB; `None` for no limit.
    pub cache_mb: Option<u64>,
    pub body_bytes: u64,
    /// The body text kept for search, apart from the limit.
    pub search_bytes: u64,
    /// Messages stored, never more than the server's total for a folder.
    pub stored: u64,
    /// The server's total over the folders that report one.
    pub total: u64,
    pub complete: bool,
    /// `complete`, `downloading`, `waiting` (not synced yet),
    /// `waiting-network`, `slow-down`, `low-power` or `metered`.
    pub state: &'static str,
    /// The server can search message contents (capability, not protocol).
    pub server_search: bool,
    /// The battery slows the chosen speed (never Fast, D109).
    pub slow: bool,
    /// The download speed: `fast`, `standard` or `slow` (card perf-07).
    pub speed: &'static str,
    /// Mail received before this time (Unix seconds) is not downloaded ahead
    /// because the storage limit was reached.
    pub cut_at: Option<i64>,
}

/// The storage limit that stands for "No limit" (about 95 TB).
pub const NO_LIMIT_MB: u64 = 100_000_000;

/// How `state` is chosen, apart from the store: the list is complete, or
/// the account has synced, then the failure that paused it, then the
/// conditions. The conditions and a failure matter only while the list is
/// incomplete; whether body work alone is paused is not reported.
fn offline_state(
    complete: bool,
    synced: bool,
    waiting: Option<Waiting>,
    pace: Pace,
) -> (&'static str, bool) {
    let slow = matches!(pace, Pace::Run(p) if p.battery_slowed);
    let state = if complete {
        "complete"
    } else if !synced {
        "waiting"
    } else if waiting == Some(Waiting::Network) {
        "waiting-network"
    } else if waiting == Some(Waiting::Server) {
        "slow-down"
    } else {
        match pace {
            Pace::Paused(prefetch::PauseReason::LowPower) => "low-power",
            Pace::Paused(_) => "metered",
            _ => "downloading",
        }
    };
    (state, slow)
}

/// What Settings and the status bar say about an account's offline mail.
///
/// The two byte counts are sums over every stored body and every indexed
/// text of the account, which read the whole tables, so they are taken only
/// when `detail` is set (Settings, opened on demand); otherwise they are 0.
/// The status bar and the search hint call this every second during
/// background work and use the cheap fields only.
pub fn offline_mail(app: &App, account: AccountId, detail: bool) -> Result<OfflineMailDto, String> {
    use nomailer_backend_pop3::Pop3Address;
    let store = &app.store;
    let e = |e: nomailer_core::shell::persistence::StoreError| mail::store_error(&e);
    let row = store
        .account(account)
        .map_err(e)?
        .ok_or_else(|| "The account no longer exists.".to_string())?;
    let policy = store.body_policy(account).map_err(e)?;
    let (body_bytes, search_bytes) = if detail {
        (
            store.body_usage(account).map_err(e)?,
            store.search_text_usage(account).map_err(e)?,
        )
    } else {
        (0, 0)
    };
    let downloads = Pop3Address::is_pop3(&row.session_url);
    let counts: HashMap<MailboxId, u32> = store
        .mailbox_stored_counts(account)
        .map_err(e)?
        .into_iter()
        .collect();
    let (mut stored, mut total) = (0u64, 0u64);
    let mut complete = true;
    for m in store.mailboxes(account).map_err(e)? {
        let Some(t) = m.total else { continue };
        stored += u64::from(counts.get(&m.id).copied().unwrap_or(0).min(t));
        total += u64::from(t);
        complete &= m.backfill_done || t == 0;
    }
    let synced = row.mail_state.is_some() && mail::backfills(app, account);
    let (state, slow) = offline_state(
        complete && synced,
        synced,
        pause_of(account, Instant::now()),
        // Only whether the battery slows the speed is read here, which
        // does not depend on the server's budget.
        prefetch::pace(&SystemConditions, policy.speed, ServerBudget::default()),
    );
    Ok(OfflineMailDto {
        kind: if downloads { "downloads" } else { "offline" },
        window_months: policy.window_months,
        cache_mb: (policy.cache_mb < NO_LIMIT_MB).then_some(policy.cache_mb),
        body_bytes,
        search_bytes,
        stored,
        total,
        complete: state == "complete",
        state,
        slow,
        speed: policy.speed.as_str(),
        cut_at: policy.cut,
        server_search: app
            .settings
            .get()
            .server_search_accounts
            .contains(&account.0),
    })
}

/// Tells the UI how far a folder has come, after each backfill page.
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
    use nomailer_core::model::DownloadSpeed;
    use nomailer_core::prefetch::Pacing;

    fn refused() -> Failure {
        Failure::Other {
            kind: ErrorKind::Server,
            message: "requestTooLarge".into(),
        }
    }

    /// What Settings says (card ux-36): a complete list wins, then a
    /// missing first sync, a failure, and the conditions.
    #[test]
    fn the_offline_state_follows_the_list_then_the_failure_then_the_conditions() {
        use prefetch::PauseReason::{ExpensiveNetwork, LowPower};
        let state = |c, s, w, p| offline_state(c, s, w, p).0;
        let normal = Pace::Run(Pacing::of(
            DownloadSpeed::Standard,
            false,
            ServerBudget::Measured,
        ));
        assert_eq!(state(true, true, None, normal), "complete");
        assert_eq!(
            state(true, true, Some(Waiting::Network), Pace::Paused(LowPower)),
            "complete"
        );
        assert_eq!(state(false, false, None, normal), "waiting");
        assert_eq!(state(false, true, None, normal), "downloading");
        assert_eq!(
            state(false, true, Some(Waiting::Network), normal),
            "waiting-network"
        );
        assert_eq!(
            state(false, true, Some(Waiting::Server), Pace::Paused(LowPower)),
            "slow-down"
        );
        assert_eq!(
            state(false, true, None, Pace::Paused(LowPower)),
            "low-power"
        );
        assert_eq!(
            state(false, true, None, Pace::Paused(ExpensiveNetwork)),
            "metered"
        );
        // On battery: slower at Standard and Slow, never at Fast (D109).
        for (speed, slow) in [
            (DownloadSpeed::Standard, true),
            (DownloadSpeed::Slow, true),
            (DownloadSpeed::Fast, false),
        ] {
            assert_eq!(
                offline_state(
                    false,
                    true,
                    None,
                    Pace::Run(Pacing::of(speed, true, ServerBudget::Measured))
                ),
                ("downloading", slow)
            );
        }
    }

    /// A repair page the server refuses holds back that folder's repair
    /// only (card ux-39): the account is not paused, so its backfill goes
    /// on, and the next checks queue the repair again only after a retry
    /// time that doubles with each failure in a row. A network failure
    /// still pauses the account, as a backfill page would.
    #[test]
    fn a_failed_repair_waits_without_pausing_the_account() {
        let (a, m, other) = (AccountId(1), MailboxId(7), MailboxId(8));
        let now = Instant::now();
        let mut idle = Idle::default();

        assert!(idle.reconcile_failed(a, Some(m), refused(), now).is_ok());
        assert!(!idle.is_paused(a, now));
        assert!(idle.all_waiting(a, &[m], now));
        assert!(!idle.all_waiting(a, &[m, other], now));
        idle.queue_repairs(a, vec![m], now);
        assert!(!idle.has_reconcile_work(a));
        idle.queue_repairs(a, vec![m], now + REPAIR_RETRY);
        assert!(idle.has_reconcile_work(a));

        // It fails again: twice as long.
        idle.repairs.clear();
        let later = now + REPAIR_RETRY;
        assert!(idle.reconcile_failed(a, Some(m), refused(), later).is_ok());
        idle.queue_repairs(a, vec![m], later + REPAIR_RETRY);
        assert!(!idle.has_reconcile_work(a));
        idle.queue_repairs(a, vec![m], later + REPAIR_RETRY * 2);
        assert!(idle.has_reconcile_work(a));
        // Never longer than the cap.
        for _ in 0..20 {
            assert!(idle.reconcile_failed(a, Some(m), refused(), later).is_ok());
        }
        assert!(!idle.all_waiting(a, &[m], later + REPAIR_RETRY_MAX));

        // A failed check waits for the next sync only.
        assert!(idle.reconcile_failed(a, None, refused(), now).is_ok());
        assert!(!idle.is_paused(a, now));

        // The network and the sign-in pause the account as before.
        for kind in [ErrorKind::Network, ErrorKind::Auth] {
            let failure = Failure::Other {
                kind,
                message: String::new(),
            };
            assert!(idle.reconcile_failed(a, Some(other), failure, now).is_err());
        }
        assert!(!idle.repair_retry.contains_key(&(a, other)));
    }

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
