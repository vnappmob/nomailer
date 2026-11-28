//! Background work on an account's mail after its sync: the header
//! backfill and the body prefetch in one order of work, the body cache with
//! its limit and eviction, and what the power and network conditions allow
//! (card ux-35, D49). See "Mail sync coverage" in the architecture document,
//! "Engine: body prefetch", "Body cache and eviction" and "Throttling".
//!
//! The core keeps no timer and no thread (invariant 3): the shell calls
//! [`Background::step`] in a loop, one call at a time per account and never
//! during a sync of the account, and paces it as [`pace`] says.

use std::collections::{HashMap, HashSet};

use crate::backend::mail::{MailBackend, MailboxRole, RemoteEmailId};
use crate::model::{AccountId, EmailId, MailboxId};
use crate::pim::edit::{civil_from_days, days_from_civil};
use crate::shell::persistence::{BodyCandidate, BodyQuery, Evicted, Eviction, StoreError};
use crate::shell::{BackgroundConditions, Store};
use crate::sync::{
    BackfillStep, SyncError, backfill_order, backfill_step, pending_emails, store_body,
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
const CANDIDATES: u32 = 200;

/// At most this many messages in one batch, whatever their sizes: a step
/// holds the account's sync lock, and JMAP downloads one blob at a time, so
/// a sync of new mail waits for at most this many downloads.
pub const BATCH_COUNT: usize = 25;

const MIB: u64 = 1024 * 1024;
const DAY: i64 = 86_400;

/// How fast background work may go under the current conditions (D49,
/// "Throttling").
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// The rates of the architecture document.
    Normal,
    /// On battery: a quarter of the normal rates.
    Slow,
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

/// What the conditions allow. Unknown counts as "no".
#[must_use]
pub fn pace(conditions: &impl BackgroundConditions) -> Pace {
    let yes = |v: Option<bool>| v == Some(true);
    if yes(conditions.low_power()) {
        Pace::Paused(PauseReason::LowPower)
    } else if yes(conditions.constrained_network()) {
        Pace::Paused(PauseReason::ConstrainedNetwork)
    } else if yes(conditions.expensive_network()) {
        Pace::Paused(PauseReason::ExpensiveNetwork)
    } else if yes(conditions.on_battery()) {
        Pace::Slow
    } else {
        Pace::Normal
    }
}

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
    /// One page of a folder's header backfill, as [`BackfillStep::More`].
    Backfill {
        mailbox: MailboxId,
        stored: usize,
        done: bool,
    },
    /// Bodies were stored, or evicted to keep within the limit.
    Bodies {
        stored: usize,
        bytes: u64,
        evicted: usize,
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
}

impl Background {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Called after a successful sync of the account: the emails a fetch
    /// did not return are either removed by now or may be asked for again.
    pub fn synced(&mut self) {
        self.gone.clear();
    }

    /// Does one unit of the account's background work, in the order of
    /// work of D49: the header backfill of `focus` (the folder the user has
    /// open) and the Inbox; bodies of mail received in the last
    /// [`RECENT_DAYS`] days, newest first; the header backfill of every
    /// other folder; bodies within the body window, newest first. Before
    /// bodies are fetched, the cache is kept within its limit. `now` is the
    /// time in Unix seconds.
    ///
    /// While `conditions` pause background work, only the backfill of
    /// `demanded` (the open folder, when the user scrolled to its end) runs;
    /// otherwise the step returns [`Step::Paused`] without a request.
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
        if let Pace::Paused(reason) = pace(conditions) {
            return match demanded {
                Some(id) if order.contains(&id) => Ok(backfill(
                    backfill_step(backend, store, account, Some(id)).await?,
                )),
                _ => Ok(Step::Paused(reason)),
            };
        }
        // 2. The open folder and the Inbox.
        let first = order
            .first()
            .and_then(|id| mailboxes.iter().find(|m| m.id == *id));
        if first.is_some_and(|m| Some(m.id) == focus || m.role == Some(MailboxRole::Inbox)) {
            return Ok(backfill(
                backfill_step(backend, store, account, focus).await?,
            ));
        }
        // 3. Bodies of the last days.
        if let Some(step) = self
            .bodies(backend, store, account, now, Some(now - RECENT_DAYS * DAY))
            .await?
        {
            return Ok(step);
        }
        // 4. Every other folder.
        if !order.is_empty() {
            return Ok(backfill(
                backfill_step(backend, store, account, focus).await?,
            ));
        }
        // 5. Bodies within the window.
        if let Some(step) = self.bodies(backend, store, account, now, None).await? {
            return Ok(step);
        }
        Ok(Step::Done)
    }

    /// Keeps the cache within its limit, then fetches one batch of bodies
    /// received at or after `since` (and within the window and after the
    /// cut). `None` when there was nothing to do.
    async fn bodies<B: MailBackend, S: Store>(
        &mut self,
        backend: &mut B,
        store: &S,
        account: AccountId,
        now: i64,
        since: Option<i64>,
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
        let since = [window, cut.map(|c| c + 1), since]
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
            })
        };
        let Some(newest) = candidates.first().copied() else {
            return Ok(idle(evicted));
        };
        let mut batch: Vec<BodyCandidate> = Vec::new();
        let mut bytes: u64 = 0;
        let most = if self.narrow { 1 } else { BATCH_COUNT };
        for c in &candidates {
            if !batch.is_empty()
                && (bytes.saturating_add(c.size) > BATCH_BYTES || batch.len() >= most)
            {
                break;
            }
            batch.push(*c);
            bytes = bytes.saturating_add(c.size);
        }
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
                    }));
                }
                return Ok(idle(evicted));
            }
        }
        // In the batch's order, newest first.
        let mut ids: Vec<RemoteEmailId> = Vec::with_capacity(batch.len());
        let mut wanted: HashMap<RemoteEmailId, EmailId> = HashMap::new();
        for c in &batch {
            match store.email_locator(c.email)? {
                Some(locator) => {
                    ids.push(locator.remote_id.clone());
                    wanted.insert(locator.remote_id, c.email);
                }
                None => {
                    self.gone.insert(c.email);
                }
            }
        }
        let max_bytes = BATCH_BYTES.max(bytes);
        let got = match backend.fetch_raws(&ids, max_bytes).await {
            Ok(got) => got,
            Err(e) => {
                // Retried one message at a time; a single message that
                // fails is left until the next sync.
                if batch.len() == 1 {
                    self.gone.insert(batch[0].email);
                    self.narrow = false;
                } else {
                    self.narrow = true;
                }
                return Err(e.into());
            }
        };
        self.narrow = false;
        let mut stored = 0;
        let mut received: u64 = 0;
        for (id, raw) in got {
            let Some(email) = wanted.remove(&id) else {
                continue;
            };
            store_body(store, email, &raw, now)?;
            stored += 1;
            received = received.saturating_add(raw.len() as u64);
        }
        // What did not come is gone from the server until a sync says so;
        // an implementation that stopped at `max_bytes` leaves the rest for
        // the next step.
        if received < max_bytes {
            self.gone.extend(wanted.into_values());
        }
        Ok(Some(Step::Bodies {
            stored,
            bytes: received,
            evicted,
        }))
    }
}

fn backfill(step: BackfillStep) -> Step {
    match step {
        BackfillStep::More {
            mailbox,
            stored,
            done,
        } => Step::Backfill {
            mailbox,
            stored,
            done,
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

    #[test]
    fn conditions_pause_or_slow_the_background() {
        let (t, f) = (Some(true), Some(false));
        assert_eq!(pace(&Given([None; 4])), Pace::Normal);
        assert_eq!(pace(&Given([f, f, f, f])), Pace::Normal);
        assert_eq!(
            pace(&Given([t, t, None, None])),
            Pace::Paused(PauseReason::LowPower)
        );
        assert_eq!(
            pace(&Given([f, t, t, None])),
            Pace::Paused(PauseReason::ConstrainedNetwork)
        );
        assert_eq!(
            pace(&Given([None, None, None, t])),
            Pace::Paused(PauseReason::ExpensiveNetwork)
        );
        assert_eq!(pace(&Given([None, t, f, f])), Pace::Slow);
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
