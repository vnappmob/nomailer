//! One pool of idle IMAP sessions per account, so that a sync, a body fetch
//! or a queue run does not open a new connection each time (card p5-06).
//! See "Connections and speed" under "P5: IMAP account (early, D33)" in the
//! architecture document. A JMAP account has no pool: its HTTP client keeps
//! its own connections.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use nomailer_backend_imap::{PoolLimits, SessionPool, SieveProbe, StreamConnector};
use nomailer_core::model::AccountId;
use serde::{Deserialize, Serialize};

use crate::connector::TcpConnector;

type Stream = <TcpConnector as StreamConnector>::Stream;

/// How long a ManageSieve probe stands before a sync dials port 4190 again
/// (card p5-08): an answer from the server, or a refused connection.
const SIEVE_PROBE_TTL_MS: i64 = 6 * 60 * 60 * 1000;

/// How long a probe that failed for a network reason other than a refused
/// connection stands, so a passing outage does not hide rules for hours.
const SIEVE_RETRY_TTL_MS: i64 = 30 * 60 * 1000;

/// One account's last ManageSieve probe, or the last read of a POP3
/// account's server filters and quota (card p6-02, D73), as kept in
/// `settings.json` so that a restart does not dial port 4190 again before
/// it is due (card p2-36). `at` is milliseconds since the Unix epoch, so
/// time asleep and between app runs counts.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct SieveCheck {
    pub at: i64,
    pub retry_soon: bool,
    pub offered: bool,
    pub extensions: Vec<String>,
    /// No definite answer yet: a connection that failed or was refused
    /// once (card p5-14, D82). A record without it, written before, is
    /// definite unless it was to be retried soon.
    pub pending: bool,
    /// Probes in a row whose connection failed or was refused; the second
    /// is a definite "no rules" (card p5-14, D82).
    pub failures: u32,
}

impl SieveCheck {
    fn ttl_ms(&self) -> i64 {
        if self.retry_soon {
            SIEVE_RETRY_TTL_MS
        } else {
            SIEVE_PROBE_TTL_MS
        }
    }

    /// Due again once its time has passed, or when the clock went back
    /// before it was made.
    fn due(&self, now_ms: i64) -> bool {
        now_ms < self.at || now_ms.saturating_sub(self.at) >= self.ttl_ms()
    }

    /// Whether the record is a definite answer: not a first failed
    /// connection, nor a passing failure written before card p5-14.
    fn definite(&self) -> bool {
        !self.pending && !self.retry_soon
    }

    fn probe(&self) -> SieveProbe {
        SieveProbe {
            offered: self.offered,
            extensions: self.extensions.clone(),
        }
    }
}

#[derive(Default)]
struct SieveState {
    checks: HashMap<AccountId, SieveCheck>,
    /// Accounts whose probe is under way, with the claim's token, so a
    /// second sync does not start another one. Dropping the account's
    /// sessions (a new password, moved settings, removal) removes the
    /// entry, so a probe claimed before records nothing.
    probing: HashMap<AccountId, u64>,
    /// The token of the last claim; every claim gets a new one.
    last_claim: u64,
    /// Accounts whose kept probe was looked for in this run.
    looked: HashSet<AccountId>,
    /// Accounts whose sessions were dropped in this run: what
    /// `settings.json` held from before is not restored.
    dropped: HashSet<AccountId>,
}

impl SieveState {
    fn due(&self, account: AccountId, now_ms: i64) -> bool {
        !self.probing.contains_key(&account)
            && self.checks.get(&account).is_none_or(|c| c.due(now_ms))
    }
}

/// The pools of every IMAP account, created on first use, and what each
/// account's ManageSieve server offered when last probed.
#[derive(Default)]
pub struct ImapPools {
    pools: Mutex<HashMap<AccountId, SessionPool<Stream>>>,
    sieve: Mutex<SieveState>,
}

impl ImapPools {
    /// A panic while the lock was held leaves only a map of pools behind,
    /// which is still consistent.
    fn lock(&self) -> MutexGuard<'_, HashMap<AccountId, SessionPool<Stream>>> {
        self.pools
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn sieve_lock(&self) -> MutexGuard<'_, SieveState> {
        self.sieve
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Whether the account's server keeps no rules, as the last probe
    /// found: `Some(true)` for a definite "no rules", `Some(false)` when it
    /// keeps them, `None` while there is no definite answer (card p5-14,
    /// D82).
    pub fn sieve_without_rules(&self, account: AccountId) -> Option<bool> {
        self.sieve_lock()
            .checks
            .get(&account)
            .filter(|c| c.definite())
            .map(|c| !c.probe().supports_rules())
    }

    /// Probes in a row whose connection failed or was refused, as recorded.
    pub fn sieve_failures(&self, account: AccountId) -> u32 {
        self.sieve_lock()
            .checks
            .get(&account)
            .map_or(0, |c| c.failures)
    }

    /// Whether the account has a pool: it is an IMAP account this run
    /// connected to.
    pub fn has_pool(&self, account: AccountId) -> bool {
        self.lock().contains_key(&account)
    }

    /// The account's last ManageSieve probe, however old.
    pub fn sieve(&self, account: AccountId) -> Option<SieveProbe> {
        self.sieve_lock()
            .checks
            .get(&account)
            .map(SieveCheck::probe)
    }

    /// Takes a probe kept from an earlier app run, read by `load` once per
    /// account and run, unless this run already knows one or dropped the
    /// account's sessions.
    pub fn restore_sieve(&self, account: AccountId, load: impl FnOnce() -> Option<SieveCheck>) {
        {
            let mut state = self.sieve_lock();
            if !state.looked.insert(account) || state.checks.contains_key(&account) {
                return;
            }
        }
        // Read without the lock: `load` reads the settings file's copy.
        let Some(check) = load() else {
            return;
        };
        let mut state = self.sieve_lock();
        if !state.dropped.contains(&account) && !state.checks.contains_key(&account) {
            state.checks.insert(account, check);
        }
    }

    /// Whether the account's ManageSieve server should be probed again: its
    /// last probe is old enough and none is under way.
    pub fn sieve_due(&self, account: AccountId, now_ms: i64) -> bool {
        self.sieve_lock().due(account, now_ms)
    }

    /// Claims a due probe for the caller: later calls see it as not due
    /// until [`Self::remember_sieve`] or [`Self::abandon_sieve`] with the
    /// returned token.
    pub fn claim_sieve(&self, account: AccountId, now_ms: i64) -> Option<u64> {
        let mut state = self.sieve_lock();
        if !state.due(account, now_ms) {
            return None;
        }
        state.last_claim += 1;
        let claim = state.last_claim;
        state.probing.insert(account, claim);
        Some(claim)
    }

    /// Gives a claimed probe up without an answer (no connection); the
    /// next sync tries again.
    pub fn abandon_sieve(&self, account: AccountId, claim: u64) {
        let mut state = self.sieve_lock();
        if state.probing.get(&account) == Some(&claim) {
            state.probing.remove(&account);
        }
    }

    /// Records a probe; `retry_soon` shortens how long it stands. `claim`
    /// is that of [`Self::claim_sieve`], or `None` for a read that was not
    /// claimed (a POP3 account's, made inside its sync). Returns the record
    /// to keep for later app runs, or `None` when the claim no longer holds
    /// (the account's sessions were dropped since), so the answer may be
    /// for settings that no longer apply.
    pub fn remember_sieve(
        &self,
        account: AccountId,
        probe: SieveProbe,
        retry_soon: bool,
        pending: bool,
        now_ms: i64,
        claim: Option<u64>,
    ) -> Option<SieveCheck> {
        let mut state = self.sieve_lock();
        if let Some(claim) = claim {
            if state.probing.get(&account) != Some(&claim) {
                return None;
            }
            state.probing.remove(&account);
        }
        let failures = if pending {
            state.checks.get(&account).map_or(0, |c| c.failures) + 1
        } else {
            0
        };
        let check = SieveCheck {
            at: now_ms,
            retry_soon,
            offered: probe.offered,
            extensions: probe.extensions,
            pending,
            failures,
        };
        state.checks.insert(account, check.clone());
        Some(check)
    }

    /// The account's pool; it shares its sessions with every other handle.
    pub fn of(&self, account: AccountId) -> SessionPool<Stream> {
        self.lock()
            .entry(account)
            .or_insert_with(|| SessionPool::new(PoolLimits::default()))
            .clone()
    }

    /// Logs out the sessions of a removed account.
    pub async fn remove(&self, account: AccountId) {
        {
            let mut state = self.sieve_lock();
            state.checks.remove(&account);
            state.probing.remove(&account);
            state.dropped.insert(account);
        }
        let pool = self.lock().remove(&account);
        if let Some(pool) = pool {
            pool.close_all().await;
        }
    }

    /// Logs out the sessions that waited longer than the pool's limit.
    /// Returns how many were closed.
    pub async fn close_idle(&self) -> usize {
        let pools: Vec<_> = self.lock().values().cloned().collect();
        let now = Instant::now();
        let mut closed = 0;
        for pool in pools {
            closed += pool.close_idle(now).await;
        }
        closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR: i64 = 60 * 60 * 1000;
    const T0: i64 = 1_800_000_000_000;

    fn offered() -> SieveProbe {
        SieveProbe {
            offered: true,
            extensions: vec!["fileinto".into(), "imap4flags".into()],
        }
    }

    fn kept(check: SieveCheck) -> impl FnOnce() -> Option<SieveCheck> {
        move || Some(check)
    }

    #[test]
    fn a_probe_stands_across_a_restart() {
        let first_run = ImapPools::default();
        let kept_probe = first_run
            .remember_sieve(AccountId(3), offered(), false, false, T0, None)
            .unwrap();
        let next_run = ImapPools::default();
        next_run.restore_sieve(AccountId(3), kept(kept_probe));
        assert!(!next_run.sieve_due(AccountId(3), T0 + HOUR));
        assert_eq!(next_run.sieve(AccountId(3)), Some(offered()));
        assert!(next_run.sieve_due(AccountId(3), T0 + 6 * HOUR));
    }

    #[test]
    fn a_failed_probe_kept_from_an_earlier_run_is_tried_again_sooner() {
        let first_run = ImapPools::default();
        let kept_probe = first_run
            .remember_sieve(AccountId(3), SieveProbe::default(), true, false, T0, None)
            .unwrap();
        let next_run = ImapPools::default();
        next_run.restore_sieve(AccountId(3), kept(kept_probe));
        assert!(!next_run.sieve_due(AccountId(3), T0 + HOUR / 4));
        assert!(next_run.sieve_due(AccountId(3), T0 + HOUR / 2));
    }

    #[test]
    fn the_kept_probe_is_looked_for_once_per_run() {
        let pools = ImapPools::default();
        let mut reads = 0;
        pools.restore_sieve(AccountId(1), || {
            reads += 1;
            None
        });
        pools.restore_sieve(AccountId(1), || {
            reads += 1;
            None
        });
        assert_eq!(reads, 1);
    }

    #[test]
    fn a_clock_set_back_makes_the_probe_due() {
        let pools = ImapPools::default();
        pools.remember_sieve(AccountId(1), offered(), false, false, T0, None);
        assert!(pools.sieve_due(AccountId(1), T0 - HOUR));
    }

    #[test]
    fn a_claimed_probe_is_not_started_twice() {
        let pools = ImapPools::default();
        let one = pools.claim_sieve(AccountId(1), T0).unwrap();
        assert_eq!(pools.claim_sieve(AccountId(1), T0), None);
        assert!(!pools.sieve_due(AccountId(1), T0));
        // Another account is not held up.
        let two = pools.claim_sieve(AccountId(2), T0).unwrap();
        pools.remember_sieve(AccountId(1), offered(), false, false, T0, Some(one));
        assert!(!pools.sieve_due(AccountId(1), T0 + HOUR));
        pools.abandon_sieve(AccountId(2), two);
        assert!(pools.sieve_due(AccountId(2), T0));
    }

    #[test]
    fn a_kept_probe_is_not_restored_after_the_sessions_were_dropped() {
        let pools = ImapPools::default();
        let kept_probe = pools
            .remember_sieve(AccountId(1), offered(), false, false, T0, None)
            .unwrap();
        tauri::async_runtime::block_on(pools.remove(AccountId(1)));
        pools.restore_sieve(AccountId(1), kept(kept_probe));
        assert!(pools.sieve_due(AccountId(1), T0 + HOUR));
        assert_eq!(pools.sieve(AccountId(1)), None);
    }

    /// QA, card p2-36: a probe that ends after the account was removed or
    /// moved records nothing, and does not hold the next probe back.
    #[test]
    fn a_probe_claimed_before_the_sessions_were_dropped_is_not_recorded() {
        let pools = ImapPools::default();
        let stale = pools.claim_sieve(AccountId(1), T0).unwrap();
        tauri::async_runtime::block_on(pools.remove(AccountId(1)));
        let fresh = pools.claim_sieve(AccountId(1), T0).unwrap();
        assert_eq!(
            pools.remember_sieve(AccountId(1), offered(), false, false, T0, Some(stale)),
            None
        );
        pools.abandon_sieve(AccountId(1), stale);
        assert!(!pools.sieve_due(AccountId(1), T0), "the fresh claim stands");
        pools.remember_sieve(
            AccountId(1),
            SieveProbe::default(),
            false,
            false,
            T0,
            Some(fresh),
        );
        assert_eq!(pools.sieve(AccountId(1)), Some(SieveProbe::default()));
    }

    #[test]
    fn an_old_claim_does_not_give_up_a_newer_one() {
        let pools = ImapPools::default();
        let one = pools.claim_sieve(AccountId(1), T0).unwrap();
        pools.remember_sieve(AccountId(1), offered(), true, false, T0, Some(one));
        let two = pools.claim_sieve(AccountId(1), T0 + HOUR).unwrap();
        pools.abandon_sieve(AccountId(1), one);
        assert!(!pools.sieve_due(AccountId(1), T0 + HOUR));
        pools.abandon_sieve(AccountId(1), two);
        assert!(pools.sieve_due(AccountId(1), T0 + HOUR));
    }

    #[test]
    fn a_kept_probe_does_not_replace_one_of_this_run() {
        let pools = ImapPools::default();
        pools.remember_sieve(
            AccountId(1),
            SieveProbe::default(),
            false,
            false,
            T0 + HOUR,
            None,
        );
        pools.restore_sieve(
            AccountId(1),
            kept(SieveCheck {
                at: T0,
                offered: true,
                ..SieveCheck::default()
            }),
        );
        assert_eq!(pools.sieve(AccountId(1)), Some(SieveProbe::default()));
    }

    /// Whether rules run on this computer (card p5-14, D82) needs a
    /// definite answer: a network failure before any answer is none.
    #[test]
    fn only_a_definite_no_means_rules_on_this_computer() {
        let pools = ImapPools::default();
        assert_eq!(pools.sieve_without_rules(AccountId(1)), None);
        pools.remember_sieve(AccountId(1), SieveProbe::default(), true, true, T0, None);
        assert_eq!(pools.sieve_without_rules(AccountId(1)), None);
        pools.remember_sieve(AccountId(1), SieveProbe::default(), false, false, T0, None);
        assert_eq!(pools.sieve_without_rules(AccountId(1)), Some(true));
        pools.remember_sieve(AccountId(1), offered(), false, false, T0, None);
        assert_eq!(pools.sieve_without_rules(AccountId(1)), Some(false));
        // Offered without the extensions rules need is a definite no too.
        let thin = SieveProbe {
            offered: true,
            extensions: vec!["fileinto".into()],
        };
        pools.remember_sieve(AccountId(1), thin, false, false, T0, None);
        assert_eq!(pools.sieve_without_rules(AccountId(1)), Some(true));
    }

    /// A record kept before card p5-14 has no `pending` and is definite.
    #[test]
    fn an_older_record_is_definite() {
        let old: SieveCheck =
            serde_json::from_str(r#"{"at":1,"retry_soon":false,"offered":false,"extensions":[]}"#)
                .unwrap();
        assert!(!old.pending);
        let pools = ImapPools::default();
        pools.restore_sieve(AccountId(2), kept(old));
        assert_eq!(pools.sieve_without_rules(AccountId(2)), Some(true));
        // One to be retried soon was a passing failure: no answer.
        let passing: SieveCheck =
            serde_json::from_str(r#"{"at":1,"retry_soon":true,"offered":false,"extensions":[]}"#)
                .unwrap();
        pools.restore_sieve(AccountId(3), kept(passing));
        assert_eq!(pools.sieve_without_rules(AccountId(3)), None);
    }

    /// Failed connections in a row are counted; a definite answer resets them.
    #[test]
    fn failed_probes_are_counted() {
        let pools = ImapPools::default();
        pools.remember_sieve(AccountId(1), offered(), true, true, T0, None);
        assert_eq!(pools.sieve_failures(AccountId(1)), 1);
        assert_eq!(pools.sieve_without_rules(AccountId(1)), None);
        pools.remember_sieve(AccountId(1), offered(), true, true, T0, None);
        assert_eq!(pools.sieve_failures(AccountId(1)), 2);
        pools.remember_sieve(AccountId(1), SieveProbe::default(), false, false, T0, None);
        assert_eq!(pools.sieve_failures(AccountId(1)), 0);
        assert_eq!(pools.sieve_without_rules(AccountId(1)), Some(true));
    }
}
