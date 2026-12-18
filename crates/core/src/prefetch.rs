//! Background work on an account's mail after its sync: the header
//! backfill and the body prefetch in one order of work, the body cache with
//! its limit and eviction, and what the power and network conditions allow
//! (card ux-35, D49). See "Mail sync coverage" in the architecture document,
//! "Engine: body prefetch", "Body cache and eviction" and "Throttling".
//!
//! The core keeps no timer and no thread (invariant 3): the shell calls
//! [`Background::step`] in a loop, one call at a time per account and never
//! during a sync of the account, and paces it as [`pace`] and
//! [`wait_after`] say (card perf-07, D109, "Download speed").

use std::collections::{HashMap, HashSet};

use crate::backend::mail::{MailBackend, MailboxRole, RawFetch, RemoteEmailId, ServerBudget};
use crate::model::{AccountId, DownloadSpeed, EmailId, MailboxId};
use crate::pim::edit::{civil_from_days, days_from_civil};
use crate::shell::persistence::{
    BodyCandidate, BodyQuery, BodyWrite, Evicted, Eviction, StoreError,
};
use crate::shell::{BackgroundConditions, Store};
use crate::sync::{
    BackfillStep, PAGES_MAILBOXES, PagesStep, SyncError, backfill_order, backfill_pages,
    backfill_step, pending_emails,
};

/// A message larger than this, by the size the server reported, is not
/// prefetched; it is fetched when opened. A constant, not a setting (D49).
pub const MAX_PREFETCH_SIZE: u64 = 5 * 1024 * 1024;

/// At most this many octets, by the server's sizes, are fetched in one
/// call of [`MailBackend::fetch_raws`]. A message up to
/// [`MAX_PREFETCH_SIZE`] always fits.
pub const BATCH_BYTES: u64 = 8 * 1024 * 1024;

/// Bodies of mail received in the last this many days come before the
/// header backfill of the folders other than the open one and the Inbox.
pub const RECENT_DAYS: i64 = 7;

/// When the bodies take more than the limit, they are evicted down to this
/// share of it, so that eviction does not run for every new message.
pub const EVICT_TO_PERCENT: u64 = 90;

/// Mail only in these folders is not prefetched.
const SKIP_ROLES: [MailboxRole; 2] = [MailboxRole::Junk, MailboxRole::Trash];

/// Emails asked of the store per step; a batch takes the newest that fit.
const CANDIDATES: u32 = 300;

/// At most this many messages in one group, whatever their sizes: a step
/// holds the account's sync lock, and a backend that downloads one message
/// at a time makes a sync of new mail wait for at most this many downloads
/// per group.
pub const BATCH_COUNT: usize = 25;

/// Rounds of header pages one step lists where the backend lists pages at
/// once (card perf-08): each round's summaries are stored while the next
/// round's requests run, so a step holds the sync lock for about two
/// rounds of requests.
pub const HEADER_WAVES: u32 = 3;

/// At most this many messages in one group where a group is one request
/// ([`RawFetch::batched`]) and the pacing has no pause and no cap (Fast,
/// and recent mail): a step then holds the sync lock for a few requests at
/// once, not for many downloads (card perf-08).
pub const BATCHED_FAST_COUNT: usize = 100;

const MIB: u64 = 1024 * 1024;
const DAY: i64 = 86_400;

/// Requests at once at the Fast speed, and for recent mail, when the
/// backend allows that many (card perf-07, D109); background work always
/// leaves one of the backend's requests to the user ([`background_parallel`]).
pub const FAST_PARALLEL: u32 = 4;
/// The Standard speed (D109): the pause after a step, the requests at
/// once, and the most requests a minute, about half of the reference
/// server's default limit of 1,000 authenticated requests a minute.
pub const STANDARD_WAIT_MS: u64 = 250;
pub const STANDARD_PARALLEL: u32 = 2;
pub const STANDARD_PER_MINUTE: u32 = 450;
/// The Slow speed, the pacing of D49: one step a second.
pub const SLOW_WAIT_MS: u64 = 1_000;
/// On battery, Standard and Slow go at a quarter of their rates (D49).
const BATTERY_FACTOR: u32 = 4;
/// The pause after a step at the Fast speed on a server whose budget was
/// not measured (D109).
pub const UNMEASURED_FAST_WAIT_MS: u64 = 250;

/// Requests at once for background work: the speed's `wanted`, never more
/// than the backend allows less one, which is left for the user opening a
/// message and for the operation queue (D109), and at least one.
#[must_use]
pub fn background_parallel(fetch: RawFetch, wanted: u32) -> u32 {
    wanted.min(fetch.max_parallel.saturating_sub(1)).max(1)
}

/// How background work is paced while it runs (card perf-07, D109). The
/// shell sleeps [`Pacing::wait_after`] after each step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pacing {
    /// The least pause after a step, in milliseconds.
    pub wait_ms: u64,
    /// Requests at once, before the backend's own limit.
    pub parallel: u32,
    /// The most requests a minute, when capped.
    pub per_minute: Option<u32>,
    /// The battery slowed the chosen speed (Settings says "slower on
    /// battery").
    pub battery_slowed: bool,
}

impl Pacing {
    /// The Fast speed, also the pace of recent mail at every speed.
    pub const FAST: Self = Self {
        wait_ms: 0,
        parallel: FAST_PARALLEL,
        per_minute: None,
        battery_slowed: false,
    };

    /// The pacing of a speed, on battery or not, against a server whose
    /// budget is `budget`. Where it was not measured, Standard keeps the
    /// pace of D49 (as Slow) and Fast pauses [`UNMEASURED_FAST_WAIT_MS`]
    /// with one request at a time (D109).
    #[must_use]
    pub fn of(speed: DownloadSpeed, on_battery: bool, budget: ServerBudget) -> Self {
        let slowed = |wait_ms: u64, parallel: u32, per_minute: Option<u32>| {
            if on_battery {
                Self {
                    wait_ms: wait_ms * u64::from(BATTERY_FACTOR),
                    parallel,
                    per_minute: per_minute.map(|m| m / BATTERY_FACTOR),
                    battery_slowed: true,
                }
            } else {
                Self {
                    wait_ms,
                    parallel,
                    per_minute,
                    battery_slowed: false,
                }
            }
        };
        match (speed, budget) {
            (DownloadSpeed::Fast, ServerBudget::Measured) => Self::FAST,
            (DownloadSpeed::Fast, ServerBudget::Unmeasured) => Self {
                wait_ms: UNMEASURED_FAST_WAIT_MS,
                parallel: 1,
                per_minute: None,
                battery_slowed: false,
            },
            (DownloadSpeed::Standard, ServerBudget::Measured) => slowed(
                STANDARD_WAIT_MS,
                STANDARD_PARALLEL,
                Some(STANDARD_PER_MINUTE),
            ),
            (DownloadSpeed::Standard | DownloadSpeed::Slow, _) => slowed(SLOW_WAIT_MS, 1, None),
        }
    }

    /// The pause, in milliseconds, after a step that made `requests`
    /// requests in `elapsed_ms`: at least [`Self::wait_ms`], and long
    /// enough that the step stays within [`Self::per_minute`].
    #[must_use]
    pub fn wait_after(&self, requests: u32, elapsed_ms: u64) -> u64 {
        let budget = self.per_minute.map_or(0, |m| {
            (u64::from(requests) * 60_000).div_ceil(u64::from(m.max(1)))
        });
        self.wait_ms.max(budget.saturating_sub(elapsed_ms))
    }
}

/// How fast background work may go under the current conditions and the
/// account's speed (D49, D109).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// Background work runs at this pacing.
    Run(Pacing),
    /// Background work waits, except the open folder's backfill when the
    /// user scrolled to its end.
    Paused(PauseReason),
}

/// Why background work is paused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PauseReason {
    LowPower,
    ConstrainedNetwork,
    ExpensiveNetwork,
}

/// What the conditions allow at `speed`. Unknown counts as "no". Low Power
/// Mode and a constrained or expensive network pause every speed; the
/// battery slows Standard and Slow but not Fast.
#[must_use]
pub fn pace(
    conditions: &impl BackgroundConditions,
    speed: DownloadSpeed,
    budget: ServerBudget,
) -> Pace {
    let yes = |v: Option<bool>| v == Some(true);
    if yes(conditions.low_power()) {
        Pace::Paused(PauseReason::LowPower)
    } else if yes(conditions.constrained_network()) {
        Pace::Paused(PauseReason::ConstrainedNetwork)
    } else if yes(conditions.expensive_network()) {
        Pace::Paused(PauseReason::ExpensiveNetwork)
    } else {
        Pace::Run(Pacing::of(speed, yes(conditions.on_battery()), budget))
    }
}

/// The pause, in milliseconds, the shell sleeps after `step` took
/// `elapsed_ms`: the pacing the core chose for that step (D109), none after
/// recent mail. `None` after a step that did no work (the shell then waits
/// for a wake-up or the conditions).
#[must_use]
pub fn wait_after(step: &Step, elapsed_ms: u64) -> Option<u64> {
    match *step {
        Step::Backfill {
            requests, pacing, ..
        }
        | Step::Bodies {
            requests, pacing, ..
        } => Some(pacing.wait_after(requests, elapsed_ms)),
        Step::Done | Step::Waiting | Step::Paused(_) => None,
    }
}

/// The pacing of recent mail (D109): no pause, as many requests as Fast.
const RECENT: Pacing = Pacing {
    wait_ms: 0,
    parallel: FAST_PARALLEL,
    per_minute: None,
    battery_slowed: false,
};

/// The start of the body window: the same time of day `months` calendar
/// months before `now` (Unix seconds, UTC; the day is clamped to the
/// month's last), or `None` for 0, which means all mail.
#[must_use]
pub fn window_start(now: i64, months: u32) -> Option<i64> {
    if months == 0 {
        return None;
    }
    let (y, m, d) = civil_from_days(now.div_euclid(DAY));
    let total = y * 12 + (m - 1) - i64::from(months);
    let (ny, nm) = (total.div_euclid(12), total.rem_euclid(12) + 1);
    let (fy, fm) = if nm == 12 { (ny + 1, 1) } else { (ny, nm + 1) };
    let last = days_from_civil(fy, fm, 1) - days_from_civil(ny, nm, 1);
    Some(days_from_civil(ny, nm, d.min(last)) * DAY + now.rem_euclid(DAY))
}

/// What one [`Background::step`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// One page of a folder's header backfill, as [`BackfillStep::More`],
    /// or several pages of up to [`PAGES_MAILBOXES`] folders where the
    /// backend lists pages at once (card perf-08): `mailbox` is the first,
    /// `also` the others, and `done` says one of them is now complete.
    Backfill {
        mailbox: MailboxId,
        also: [Option<MailboxId>; PAGES_MAILBOXES - 1],
        stored: usize,
        done: bool,
        /// Requests made, as the core counts them.
        requests: u32,
        /// Recent mail (D109).
        recent: bool,
        /// How the shell paces the next step (D109).
        pacing: Pacing,
    },
    /// Bodies were stored, or evicted to keep within the limit.
    Bodies {
        stored: usize,
        bytes: u64,
        evicted: usize,
        /// Requests made, as the core counts them.
        requests: u32,
        /// Recent mail (D109).
        recent: bool,
        /// How the shell paces the next step (D109).
        pacing: Pacing,
    },
    /// Nothing is left to do until the next sync.
    Done,
    /// The account has not finished its first sync.
    Waiting,
    /// The conditions pause background work, and the user is not waiting
    /// for a folder.
    Paused(PauseReason),
}

/// The background work of one account between steps. The shell keeps one
/// per account for the app run; nothing in it needs to survive a restart.
#[derive(Debug, Default)]
pub struct Background {
    /// Emails a fetch did not return (removed on the server since the last
    /// sync), or whose fetch alone failed: not asked for again until
    /// [`Self::synced`].
    gone: HashSet<EmailId>,
    /// The last batch failed: the next one is a single message, so one
    /// message the server cannot give does not hold up the rest.
    narrow: bool,
    /// The Inbox's first backfill page was tried this app run (D109).
    inbox_listed: bool,
    /// No body of recent Inbox mail is missing; looked at again after the
    /// next sync (D109).
    recent_done: bool,
}

/// Which bodies one call of [`Background::bodies`] asks for.
#[derive(Debug, Clone, Copy)]
struct BodyAsk {
    since: Option<i64>,
    mailbox: Option<MailboxId>,
    recent: bool,
    pacing: Pacing,
}

impl Background {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Called after a successful sync of the account: the emails a fetch
    /// did not return are either removed by now or may be asked for again,
    /// and new mail may have reached the Inbox.
    pub fn synced(&mut self) {
        self.gone.clear();
        self.recent_done = false;
    }

    /// Does one unit of the account's background work. First recent mail
    /// (D109): the Inbox's first backfill page when it has had none, then
    /// bodies of Inbox mail received in the last [`RECENT_DAYS`] days,
    /// newest first. Then the order of work of D49: the header backfill of
    /// `focus` (the folder the user has open) and the Inbox; bodies of mail
    /// received in the last [`RECENT_DAYS`] days, newest first; the header
    /// backfill of every other folder; bodies within the body window,
    /// newest first. Before bodies are fetched, the cache is kept within
    /// its limit. `now` is the time in Unix seconds.
    ///
    /// While `conditions` pause background work, only the backfill of
    /// `demanded` (the open folder, when the user scrolled to its end) runs;
    /// otherwise the step returns [`Step::Paused`] without a request. The
    /// account's download speed (from the store) sets how many requests a
    /// batch of bodies may run at once.
    ///
    /// # Errors
    ///
    /// [`SyncError::Unsupported`] when the backend cannot list ids or
    /// downloads its mail (POP3): there is no background work for it, and
    /// its bodies are never evicted. Otherwise the backend's or the store's
    /// failure; a network failure comes back with the kind `Network`.
    #[allow(clippy::too_many_arguments)]
    pub async fn step<B: MailBackend, S: Store>(
        &mut self,
        backend: &mut B,
        store: &S,
        account: AccountId,
        focus: Option<MailboxId>,
        demanded: Option<MailboxId>,
        conditions: &impl BackgroundConditions,
        now: i64,
    ) -> Result<Step, SyncError> {
        if !backend.capabilities().list_ids || backend.downloads_mail() {
            return Err(SyncError::Unsupported("listing ids"));
        }
        let stored = store.account(account)?.ok_or(SyncError::NotFound)?;
        if stored.mail_state.is_none() {
            return Ok(Step::Waiting);
        }
        let mailboxes = store.mailboxes(account)?;
        let order = backfill_order(&mailboxes, focus);
        let speed = store.body_policy(account)?.speed;
        let budget = backend.raw_fetch().budget;
        let pacing = match pace(conditions, speed, budget) {
            Pace::Paused(reason) => {
                return match demanded {
                    // The demanded folder's backfill while paused: the pace
                    // of D49.
                    Some(id) if order.contains(&id) => Ok(backfill(
                        backfill_step(backend, store, account, Some(id)).await?,
                        false,
                        Pacing::of(DownloadSpeed::Slow, false, budget),
                    )),
                    _ => Ok(Step::Paused(reason)),
                };
            }
            Pace::Run(pacing) => pacing,
        };
        // 1. Recent mail, at full speed whatever the speed (D109).
        let inbox = mailboxes
            .iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .map(|m| (m.id, m.backfill_cursor.is_none() && !m.backfill_done));
        if let Some((inbox, unlisted)) = inbox {
            if unlisted && !self.inbox_listed && order.contains(&inbox) {
                // Once per run: a folder the backfill skips (a view of
                // D81) keeps no cursor and must not hold the rest up.
                self.inbox_listed = true;
                return Ok(backfill(
                    backfill_step(backend, store, account, Some(inbox)).await?,
                    true,
                    RECENT,
                ));
            }
            if !self.recent_done {
                let ask = BodyAsk {
                    since: Some(now - RECENT_DAYS * DAY),
                    mailbox: Some(inbox),
                    recent: true,
                    pacing: RECENT,
                };
                if let Some(step) = self.bodies(backend, store, account, now, ask).await? {
                    return Ok(step);
                }
                self.recent_done = true;
            }
        }
        // 2. The open folder and the Inbox.
        let first = order
            .first()
            .and_then(|id| mailboxes.iter().find(|m| m.id == *id));
        if first.is_some_and(|m| Some(m.id) == focus || m.role == Some(MailboxRole::Inbox)) {
            return headers(backend, store, account, focus, pacing, true).await;
        }
        // 3. Bodies of the last days.
        let ask = BodyAsk {
            since: Some(now - RECENT_DAYS * DAY),
            mailbox: None,
            recent: false,
            pacing,
        };
        if let Some(step) = self.bodies(backend, store, account, now, ask).await? {
            return Ok(step);
        }
        // 4. Every other folder.
        if !order.is_empty() {
            return headers(backend, store, account, focus, pacing, false).await;
        }
        // 5. Bodies within the window.
        let ask = BodyAsk { since: None, ..ask };
        if let Some(step) = self.bodies(backend, store, account, now, ask).await? {
            return Ok(step);
        }
        Ok(Step::Done)
    }

    /// Keeps the cache within its limit, then fetches one batch of bodies
    /// received at or after `ask.since` (and within the window and after
    /// the cut), in `ask.mailbox` when set, in up to `ask.parallel` groups
    /// at once. `None` when there was nothing to do.
    #[allow(clippy::too_many_lines)]
    async fn bodies<B: MailBackend, S: Store>(
        &mut self,
        backend: &mut B,
        store: &S,
        account: AccountId,
        now: i64,
        ask: BodyAsk,
    ) -> Result<Option<Step>, SyncError> {
        let policy = store.body_policy(account)?;
        let limit = policy.cache_mb.saturating_mul(MIB);
        let target = limit / 100 * EVICT_TO_PERCENT;
        let window = window_start(now, policy.window_months);
        let keep = kept(store, account)?;
        let mut cut = policy.cut;
        let mut evicted = 0;
        let mut usage = store.body_usage(account)?;
        if usage > limit {
            let r = evict(store, account, target, window, None, &keep, &mut cut)?;
            evicted += r.count;
            usage = r.usage;
        }
        let since = [window, cut.map(|c| c + 1), ask.since]
            .into_iter()
            .flatten()
            .max();
        let asked = CANDIDATES.saturating_add(u32::try_from(self.gone.len()).unwrap_or(u32::MAX));
        let candidates: Vec<BodyCandidate> = store
            .emails_without_body(
                account,
                &BodyQuery {
                    received_since: since,
                    skip_roles: SKIP_ROLES.to_vec(),
                    max_size: MAX_PREFETCH_SIZE,
                    limit: asked,
                    mailbox: ask.mailbox,
                },
            )?
            .into_iter()
            // Mail without a time cannot be placed against the window or
            // the cut; it is fetched when opened.
            .filter(|c| c.received_at.is_some() && !self.gone.contains(&c.email))
            .collect();
        let idle = |evicted: usize| {
            (evicted > 0).then_some(Step::Bodies {
                stored: 0,
                bytes: 0,
                evicted,
                requests: 0,
                recent: ask.recent,
                pacing: ask.pacing,
            })
        };
        let Some(newest) = candidates.first().copied() else {
            return Ok(idle(evicted));
        };
        let how = backend.raw_fetch();
        let (groups_most, per_group) = if self.narrow {
            (1, 1)
        } else {
            let parallel = background_parallel(how, ask.pacing.parallel);
            let unpaced = ask.pacing.wait_ms == 0 && ask.pacing.per_minute.is_none();
            let per_group = if how.batched && unpaced {
                BATCHED_FAST_COUNT
            } else {
                BATCH_COUNT
            };
            (usize::try_from(parallel).unwrap_or(1), per_group)
        };
        let mut batch: Vec<BodyCandidate> = group(&candidates, groups_most, per_group)
            .into_iter()
            .flatten()
            .collect();
        let mut bytes: u64 = batch.iter().map(|c| c.size).fold(0, u64::saturating_add);
        if usage.saturating_add(bytes) > limit {
            // Room comes first from mail outside the window, then from
            // mail inside it that is older than the whole batch: the
            // prefetch never evicts a body newer than one it fetches.
            let older_than = batch
                .iter()
                .filter_map(|c| c.received_at)
                .min()
                .unwrap_or(i64::MIN);
            let r = evict(
                store,
                account,
                target.saturating_sub(bytes),
                window,
                Some(older_than),
                &keep,
                &mut cut,
            )?;
            evicted += r.count;
            usage = r.usage;
            while usage.saturating_add(bytes) > limit
                && let Some(last) = batch.pop()
            {
                bytes -= last.size;
            }
            if batch.is_empty() {
                // Nothing more fits: the window is in effect shorter, and
                // mail at or before the newest candidate is fetched when
                // opened.
                if let Some(at) = newest.received_at {
                    let at = cut.map_or(at, |c| c.max(at));
                    store.set_body_cut(account, Some(at))?;
                    return Ok(Some(Step::Bodies {
                        stored: 0,
                        bytes: 0,
                        evicted,
                        requests: 0,
                        recent: ask.recent,
                        pacing: ask.pacing,
                    }));
                }
                return Ok(idle(evicted));
            }
        }
        // In the batch's order, newest first; a shorter batch never needs
        // more groups than the whole one did.
        let groups = group(&batch, groups_most, per_group);
        let mut ids: Vec<Vec<RemoteEmailId>> = Vec::with_capacity(groups.len());
        let mut wanted: HashMap<RemoteEmailId, EmailId> = HashMap::new();
        let mut group_bytes: u64 = 0;
        for g in &groups {
            let mut list = Vec::with_capacity(g.len());
            for c in g {
                match store.email_locator(c.email)? {
                    Some(locator) => {
                        list.push(locator.remote_id.clone());
                        wanted.insert(locator.remote_id, c.email);
                    }
                    None => {
                        self.gone.insert(c.email);
                    }
                }
            }
            group_bytes = group_bytes.max(g.iter().map(|c| c.size).fold(0, u64::saturating_add));
            if !list.is_empty() {
                ids.push(list);
            }
        }
        if ids.is_empty() {
            return Ok(Some(Step::Bodies {
                stored: 0,
                bytes: 0,
                evicted,
                requests: 0,
                recent: ask.recent,
                pacing: ask.pacing,
            }));
        }
        let max_bytes = BATCH_BYTES.max(group_bytes);
        // The backend's own count, its fallbacks included.
        let answers = backend.fetch_raw_groups(&ids, max_bytes).await;
        let requests = answers.requests;
        let mut failure = None;
        let mut got: Vec<(EmailId, Vec<u8>)> = Vec::new();
        for (list, answer) in ids.iter().zip(answers.groups) {
            match answer {
                Ok(raws) => {
                    let mut received: u64 = 0;
                    let mut came: HashSet<&RemoteEmailId> = HashSet::new();
                    for (id, raw) in raws {
                        let Some(email) = wanted.get(&id).copied() else {
                            continue;
                        };
                        received = received.saturating_add(raw.len() as u64);
                        if let Some(asked) = list.iter().find(|a| **a == id) {
                            came.insert(asked);
                        }
                        got.push((email, raw));
                    }
                    // What did not come is gone from the server until a sync
                    // says so; an implementation that stopped at
                    // `max_bytes` leaves the rest for the next step.
                    if received < max_bytes {
                        self.gone.extend(
                            list.iter()
                                .filter(|id| !came.contains(id))
                                .filter_map(|id| wanted.get(id).copied()),
                        );
                    }
                }
                Err(e) => {
                    // Retried one message at a time; a single message that
                    // fails is left until the next sync.
                    if let [only] = list.as_slice() {
                        if let Some(email) = wanted.get(only) {
                            self.gone.insert(*email);
                        }
                    } else {
                        self.narrow = true;
                    }
                    failure.get_or_insert(e);
                }
            }
        }
        let received: u64 = got
            .iter()
            .map(|(_, raw)| raw.len() as u64)
            .fold(0, u64::saturating_add);
        let stored = self.store_bodies(store, &got, now)?;
        if let Some(e) = failure {
            return Err(e.into());
        }
        self.narrow = false;
        Ok(Some(Step::Bodies {
            stored,
            bytes: received,
            evicted,
            requests,
            recent: ask.recent,
            pacing: ask.pacing,
        }))
    }

    /// Stores a batch with [`store_batch`]; a body that could not be
    /// stored is left until the next sync.
    fn store_bodies<S: Store>(
        &mut self,
        store: &S,
        got: &[(EmailId, Vec<u8>)],
        now: i64,
    ) -> Result<usize, StoreError> {
        let stored = store_batch(store, got, now)?;
        self.gone.extend(stored.failed);
        Ok(stored.count)
    }
}

/// Splits `candidates`, newest first, into at most `most` groups of at most
/// `per_group` messages and [`BATCH_BYTES`] by the server's sizes (a single
/// message always fits), stopping at the first that does not fit.
fn group(candidates: &[BodyCandidate], most: usize, per_group: usize) -> Vec<Vec<BodyCandidate>> {
    let mut groups: Vec<Vec<BodyCandidate>> = Vec::new();
    let mut bytes: u64 = 0;
    for c in candidates {
        let fits = groups
            .last()
            .is_some_and(|g| g.len() < per_group && bytes.saturating_add(c.size) <= BATCH_BYTES);
        if fits {
            bytes = bytes.saturating_add(c.size);
            if let Some(g) = groups.last_mut() {
                g.push(*c);
            }
        } else if groups.len() < most {
            groups.push(vec![*c]);
            bytes = c.size;
        } else {
            break;
        }
    }
    groups
}

/// What [`store_batch`] stored.
#[derive(Debug, PartialEq, Eq)]
pub struct Stored {
    pub count: usize,
    /// Emails whose body could not be stored on its own.
    pub failed: Vec<EmailId>,
}

/// Stores a batch of bodies with their search text in one store call (one
/// transaction where the store can, D109). When the batch fails, each body
/// is written on its own, so one that cannot be stored (its email removed
/// meanwhile) does not lose the rest. Fails only when none could be stored,
/// with the batch's error.
///
/// # Errors
///
/// The store's failure when no body of the batch could be stored.
pub fn store_batch<S: Store>(
    store: &S,
    got: &[(EmailId, Vec<u8>)],
    now: i64,
) -> Result<Stored, StoreError> {
    let mut stored = Stored {
        count: 0,
        failed: Vec::new(),
    };
    if got.is_empty() {
        return Ok(stored);
    }
    let texts: Vec<String> = got
        .iter()
        .map(|(_, raw)| crate::message::search_text(raw))
        .collect();
    let writes: Vec<BodyWrite<'_>> = got
        .iter()
        .zip(&texts)
        .map(|((email, raw), text)| BodyWrite {
            email: *email,
            raw,
            text,
        })
        .collect();
    let Err(batch) = store.set_raw_bodies(&writes, now) else {
        stored.count = writes.len();
        return Ok(stored);
    };
    for write in &writes {
        if store
            .set_raw_bodies(std::slice::from_ref(write), now)
            .is_ok()
        {
            stored.count += 1;
        } else {
            stored.failed.push(write.email);
        }
    }
    if stored.count == 0 {
        return Err(batch);
    }
    Ok(stored)
}

/// One step of the header backfill at `pacing`: where the backend lists
/// pages at once and the pacing allows more than one request at once, as
/// many pages as requests ([`backfill_pages`], card perf-08), of the first
/// folder only with `first_only`; otherwise one page ([`backfill_step`]).
async fn headers<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    focus: Option<MailboxId>,
    pacing: Pacing,
    first_only: bool,
) -> Result<Step, SyncError> {
    let parallel = background_parallel(backend.raw_fetch(), pacing.parallel);
    if !backend.lists_pages_at_once() || parallel < 2 {
        return Ok(backfill(
            backfill_step(backend, store, account, focus).await?,
            false,
            pacing,
        ));
    }
    Ok(
        match backfill_pages(
            backend,
            store,
            account,
            focus,
            parallel,
            HEADER_WAVES,
            first_only,
        )
        .await?
        {
            PagesStep::More {
                mailboxes,
                stored,
                requests,
            } => {
                let Some((mailbox, _)) = mailboxes.first().copied() else {
                    return Ok(Step::Done);
                };
                let mut also = [None; PAGES_MAILBOXES - 1];
                for (slot, (id, _)) in also.iter_mut().zip(mailboxes.iter().skip(1)) {
                    *slot = Some(*id);
                }
                Step::Backfill {
                    mailbox,
                    also,
                    stored,
                    done: mailboxes.iter().any(|(_, done)| *done),
                    requests,
                    recent: false,
                    pacing,
                }
            }
            PagesStep::Done => Step::Done,
            PagesStep::Waiting => Step::Waiting,
        },
    )
}

fn backfill(step: BackfillStep, recent: bool, pacing: Pacing) -> Step {
    match step {
        BackfillStep::More {
            mailbox,
            stored,
            done,
        } => Step::Backfill {
            mailbox,
            also: [None; PAGES_MAILBOXES - 1],
            stored,
            done,
            // The listing, and the get of the summaries the store lacked.
            requests: 1 + u32::from(stored > 0),
            recent,
            pacing,
        },
        BackfillStep::Done => Step::Done,
        BackfillStep::Waiting => Step::Waiting,
    }
}

/// Evicts and moves the cut past every body evicted inside the window, so
/// those are not prefetched again.
fn evict<S: Store>(
    store: &S,
    account: AccountId,
    target: u64,
    window_start: Option<i64>,
    in_window_before: Option<i64>,
    keep: &[EmailId],
    cut: &mut Option<i64>,
) -> Result<Evicted, StoreError> {
    let r = store.evict_bodies(
        account,
        &Eviction {
            target,
            window_start,
            in_window_before,
            keep,
        },
    )?;
    if let Some(at) = r.newest_in_window {
        let at = cut.map_or(at, |c| c.max(at));
        store.set_body_cut(account, Some(at))?;
        *cut = Some(at);
    }
    Ok(r)
}

/// The emails with a queued change, in the account and every account
/// linked to the same parent, whose bodies are never evicted.
fn kept<S: Store>(store: &S, account: AccountId) -> Result<Vec<EmailId>, StoreError> {
    let root = store
        .account(account)?
        .and_then(|a| a.parent)
        .unwrap_or(account);
    let mut keep = Vec::new();
    for a in store.accounts()? {
        if a.id != root && a.parent != Some(root) {
            continue;
        }
        for remote in pending_emails(store, a.id)? {
            if let Some(email) = store.email_by_remote(a.id, &remote)? {
                keep.push(email);
            }
        }
    }
    Ok(keep)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Given([Option<bool>; 4]);

    impl BackgroundConditions for Given {
        fn low_power(&self) -> Option<bool> {
            self.0[0]
        }
        fn on_battery(&self) -> Option<bool> {
            self.0[1]
        }
        fn constrained_network(&self) -> Option<bool> {
            self.0[2]
        }
        fn expensive_network(&self) -> Option<bool> {
            self.0[3]
        }
    }

    use ServerBudget::{Measured, Unmeasured};

    #[test]
    fn conditions_pause_or_slow_the_background() {
        use DownloadSpeed::{Fast, Slow, Standard};
        let (t, f) = (Some(true), Some(false));
        let run = |speed| Pace::Run(Pacing::of(speed, false, Measured));
        assert_eq!(pace(&Given([None; 4]), Standard, Measured), run(Standard));
        assert_eq!(pace(&Given([f, f, f, f]), Slow, Measured), run(Slow));
        for speed in [Fast, Standard, Slow] {
            for budget in [Measured, Unmeasured] {
                assert_eq!(
                    pace(&Given([t, t, None, None]), speed, budget),
                    Pace::Paused(PauseReason::LowPower)
                );
                assert_eq!(
                    pace(&Given([f, t, t, None]), speed, budget),
                    Pace::Paused(PauseReason::ConstrainedNetwork)
                );
                assert_eq!(
                    pace(&Given([None, None, None, t]), speed, budget),
                    Pace::Paused(PauseReason::ExpensiveNetwork)
                );
            }
        }
        // The battery slows Standard and Slow by four, never Fast.
        let battery = Given([None, t, f, f]);
        assert_eq!(pace(&battery, Fast, Measured), Pace::Run(Pacing::FAST));
        let Pace::Run(standard) = pace(&battery, Standard, Measured) else {
            panic!("standard runs on battery");
        };
        assert_eq!(
            (
                standard.wait_ms,
                standard.per_minute,
                standard.battery_slowed
            ),
            (STANDARD_WAIT_MS * 4, Some(STANDARD_PER_MINUTE / 4), true)
        );
        let Pace::Run(slow) = pace(&battery, Slow, Measured) else {
            panic!("slow runs on battery");
        };
        assert_eq!((slow.wait_ms, slow.parallel), (4_000, 1));
    }

    /// The three speeds of D109, and Slow as D49 paced the background.
    #[test]
    fn each_speed_has_its_pacing() {
        let fast = Pacing::of(DownloadSpeed::Fast, false, Measured);
        assert_eq!((fast.wait_ms, fast.parallel, fast.per_minute), (0, 4, None));
        let standard = Pacing::of(DownloadSpeed::Standard, false, Measured);
        assert_eq!(
            (standard.wait_ms, standard.parallel, standard.per_minute),
            (250, 2, Some(450))
        );
        let slow = Pacing::of(DownloadSpeed::Slow, false, Measured);
        assert_eq!(
            (slow.wait_ms, slow.parallel, slow.per_minute),
            (1_000, 1, None)
        );
        assert!(!fast.battery_slowed && !standard.battery_slowed && !slow.battery_slowed);
    }

    /// A server whose budget was not measured: Standard keeps D49's pace
    /// (a step a second, four on battery), Fast pauses 250 ms, one request
    /// at a time and never slowed by the battery (D109).
    #[test]
    fn an_unmeasured_server_keeps_the_pace_of_d49() {
        for on_battery in [false, true] {
            assert_eq!(
                Pacing::of(DownloadSpeed::Standard, on_battery, Unmeasured),
                Pacing::of(DownloadSpeed::Slow, on_battery, Measured)
            );
        }
        let standard = Pacing::of(DownloadSpeed::Standard, true, Unmeasured);
        assert_eq!((standard.wait_ms, standard.parallel), (4_000, 1));
        for on_battery in [false, true] {
            let fast = Pacing::of(DownloadSpeed::Fast, on_battery, Unmeasured);
            assert_eq!(
                (
                    fast.wait_ms,
                    fast.parallel,
                    fast.per_minute,
                    fast.battery_slowed
                ),
                (UNMEASURED_FAST_WAIT_MS, 1, None, false)
            );
        }
    }

    /// Background work leaves one of the backend's requests to the user,
    /// and always runs at least one (D109).
    #[test]
    fn background_work_leaves_a_request_free() {
        let fetch = |max_parallel| RawFetch {
            batched: true,
            max_parallel,
            budget: Measured,
        };
        assert_eq!(background_parallel(fetch(4), FAST_PARALLEL), 3);
        assert_eq!(background_parallel(fetch(8), FAST_PARALLEL), 4);
        assert_eq!(background_parallel(fetch(4), STANDARD_PARALLEL), 2);
        assert_eq!(background_parallel(fetch(2), STANDARD_PARALLEL), 1);
        assert_eq!(background_parallel(fetch(1), FAST_PARALLEL), 1);
        assert_eq!(background_parallel(fetch(0), FAST_PARALLEL), 1);
    }

    /// The pause keeps the requests within the cap, and is never shorter
    /// than the speed's own.
    #[test]
    fn the_wait_keeps_within_the_requests_a_minute() {
        let standard = Pacing::of(DownloadSpeed::Standard, false, Measured);
        // Two requests in 100 ms: 450 a minute allow one every 134 ms.
        assert_eq!(standard.wait_after(2, 100), 250);
        // Ten requests in 200 ms need 1,334 ms in all.
        assert_eq!(standard.wait_after(10, 200), 1_134);
        // A slow step needs no more than the least pause.
        assert_eq!(standard.wait_after(10, 5_000), 250);
        assert_eq!(Pacing::FAST.wait_after(100, 0), 0);
        assert_eq!(
            Pacing::of(DownloadSpeed::Slow, true, Measured).wait_after(26, 0),
            4_000
        );
    }

    /// A step carries the pacing of the next one; a step without work
    /// leaves the wait to the shell.
    #[test]
    fn the_step_says_how_long_to_wait() {
        let slow = Pacing::of(DownloadSpeed::Slow, true, Measured);
        let bodies = |pacing| Step::Bodies {
            stored: 25,
            bytes: 1,
            evicted: 0,
            requests: 1,
            recent: false,
            pacing,
        };
        assert_eq!(wait_after(&bodies(RECENT), 0), Some(0));
        assert_eq!(wait_after(&bodies(slow), 0), Some(4_000));
        assert_eq!(wait_after(&Step::Done, 0), None);
        let page = Step::Backfill {
            mailbox: MailboxId(1),
            also: [None; PAGES_MAILBOXES - 1],
            stored: 0,
            done: false,
            requests: 1,
            recent: false,
            pacing: Pacing::of(DownloadSpeed::Slow, false, Unmeasured),
        };
        assert_eq!(wait_after(&page, 0), Some(1_000));
    }

    fn candidate(id: i64, size: u64) -> BodyCandidate {
        BodyCandidate {
            email: EmailId(id),
            size,
            received_at: Some(id),
        }
    }

    /// Groups follow the count, the bytes and the number allowed, in the
    /// order given.
    #[test]
    fn a_batch_is_split_into_groups() {
        let many: Vec<BodyCandidate> = (0..120).map(|i| candidate(i, 1_000)).collect();
        let groups = group(&many, 4, BATCH_COUNT);
        assert_eq!(groups.len(), 4);
        assert!(groups.iter().all(|g| g.len() == BATCH_COUNT));
        assert_eq!(groups[1][0].email, EmailId(25));
        assert_eq!(group(&many, 1, BATCH_COUNT).concat().len(), BATCH_COUNT);
        // Bytes: 3 MiB messages, two to a group of 8 MiB.
        let big: Vec<BodyCandidate> = (0..9).map(|i| candidate(i, 3 * MIB)).collect();
        let groups = group(&big, 4, BATCH_COUNT);
        assert_eq!(
            groups.iter().map(Vec::len).collect::<Vec<_>>(),
            [2, 2, 2, 2]
        );
        // A single message over the group's bytes still goes alone.
        let huge = [candidate(1, 9 * MIB), candidate(2, 1)];
        assert_eq!(group(&huge, 1, BATCH_COUNT), [vec![huge[0]]]);
        assert_eq!(group(&many, 1, 1), [vec![many[0]]]);
    }

    #[test]
    fn the_window_counts_calendar_months() {
        // 2026-11-28T10:00:00Z.
        let now = days_from_civil(2026, 11, 28) * DAY + 10 * 3600;
        assert_eq!(window_start(now, 0), None);
        assert_eq!(
            window_start(now, 3),
            Some(days_from_civil(2026, 8, 28) * DAY + 10 * 3600)
        );
        assert_eq!(
            window_start(now, 12),
            Some(days_from_civil(2025, 11, 28) * DAY + 10 * 3600)
        );
        // 31 May less three months is the last of February.
        let may = days_from_civil(2027, 5, 31) * DAY;
        assert_eq!(
            window_start(may, 3),
            Some(days_from_civil(2027, 2, 28) * DAY)
        );
        // Across the turn of the year.
        let jan = days_from_civil(2027, 1, 15) * DAY;
        assert_eq!(
            window_start(jan, 1),
            Some(days_from_civil(2026, 12, 15) * DAY)
        );
    }
}
