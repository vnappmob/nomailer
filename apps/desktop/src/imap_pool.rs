//! One pool of idle IMAP sessions per account, so that a sync, a body fetch
//! or a queue run does not open a new connection each time (card p5-06).
//! See "Connections and speed" under "P5: IMAP account (early, D33)" in the
//! architecture document. A JMAP account has no pool: its HTTP client keeps
//! its own connections.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use nomailer_backend_imap::{PoolLimits, SessionPool, StreamConnector};
use nomailer_core::model::AccountId;

use crate::connector::TcpConnector;

type Stream = <TcpConnector as StreamConnector>::Stream;

/// The pools of every IMAP account, created on first use.
#[derive(Default)]
pub struct ImapPools(Mutex<HashMap<AccountId, SessionPool<Stream>>>);

impl ImapPools {
    /// A panic while the lock was held leaves only a map of pools behind,
    /// which is still consistent.
    fn lock(&self) -> MutexGuard<'_, HashMap<AccountId, SessionPool<Stream>>> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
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
