//! One pool of idle IMAP sessions per account, so that a sync, a body fetch
//! or a queue run does not open a new connection each time (card p5-06).
//! See "Connections and speed" under "P5: IMAP account (early, D33)" in the
//! architecture document. A JMAP account has no pool: its HTTP client keeps
//! its own connections.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use nomailer_backend_imap::{PoolLimits, SessionPool, SieveProbe, StreamConnector};
use nomailer_core::model::AccountId;

use crate::connector::TcpConnector;

type Stream = <TcpConnector as StreamConnector>::Stream;

/// How long a ManageSieve probe stands before a sync dials port 4190 again
/// (card p5-08): an answer from the server, or a refused connection.
const SIEVE_PROBE_TTL: Duration = Duration::from_secs(6 * 60 * 60);

/// How long a probe that failed for a network reason other than a refused
/// connection stands, so a passing outage does not hide rules for hours.
const SIEVE_RETRY_TTL: Duration = Duration::from_secs(30 * 60);

/// The pools of every IMAP account, created on first use, and what each
/// account's ManageSieve server offered when last probed.
#[derive(Default)]
pub struct ImapPools {
    pools: Mutex<HashMap<AccountId, SessionPool<Stream>>>,
    sieve: Mutex<HashMap<AccountId, (SieveProbe, Instant, Duration)>>,
}

impl ImapPools {
    /// A panic while the lock was held leaves only a map of pools behind,
    /// which is still consistent.
    fn lock(&self) -> MutexGuard<'_, HashMap<AccountId, SessionPool<Stream>>> {
        self.pools
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn sieve_lock(&self) -> MutexGuard<'_, HashMap<AccountId, (SieveProbe, Instant, Duration)>> {
        self.sieve
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// The account's last ManageSieve probe in this run, however old.
    pub fn sieve(&self, account: AccountId) -> Option<SieveProbe> {
        self.sieve_lock().get(&account).map(|(p, _, _)| p.clone())
    }

    /// Whether the account's ManageSieve server should be probed again.
    pub fn sieve_due(&self, account: AccountId, now: Instant) -> bool {
        self.sieve_lock()
            .get(&account)
            .is_none_or(|(_, at, ttl)| now.saturating_duration_since(*at) >= *ttl)
    }

    /// Records a probe; `retry_soon` shortens how long it stands.
    pub fn remember_sieve(&self, account: AccountId, probe: SieveProbe, retry_soon: bool) {
        let ttl = if retry_soon {
            SIEVE_RETRY_TTL
        } else {
            SIEVE_PROBE_TTL
        };
        self.sieve_lock()
            .insert(account, (probe, Instant::now(), ttl));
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
        self.sieve_lock().remove(&account);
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
