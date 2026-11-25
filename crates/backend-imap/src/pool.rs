//! Idle IMAP sessions of one account, kept for the next operation so that
//! it does not pay for TCP, TLS and `LOGIN` again (card p5-06). See
//! "Connections and speed" under "P5: IMAP account (early, D33)" in the
//! architecture document.
//!
//! The pool only holds sessions; [`crate::ImapAccount`] takes one when it
//! connects and gives it back when it is dropped, if the session is still
//! healthy. Time is passed in, so the limits are tested without waiting.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::io::{AsyncRead, AsyncWrite};

use crate::ImapMailBackend;

/// How many sessions wait, and for how long.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PoolLimits {
    /// Most idle sessions kept; a session given back beyond this is closed.
    pub max_idle: usize,
    /// A session idle for longer is logged out instead of being used.
    pub idle_close: Duration,
    /// A session idle for longer is checked with `NOOP` before use.
    pub check_after: Duration,
}

impl Default for PoolLimits {
    fn default() -> Self {
        Self {
            max_idle: 2,
            idle_close: Duration::from_secs(5 * 60),
            check_after: Duration::from_secs(30),
        }
    }
}

struct Idle<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    session: ImapMailBackend<S>,
    since: Instant,
}

/// A session taken from the pool.
pub(crate) struct Taken<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    pub session: ImapMailBackend<S>,
    /// It waited long enough that it must be checked before use.
    pub check: bool,
}

/// Idle sessions of one account. Cloning shares the pool.
pub struct SessionPool<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    idle: Arc<Mutex<Vec<Idle<S>>>>,
    limits: PoolLimits,
}

impl<S> Clone for SessionPool<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    fn clone(&self) -> Self {
        Self {
            idle: Arc::clone(&self.idle),
            limits: self.limits,
        }
    }
}

impl<S> fmt::Debug for SessionPool<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SessionPool")
            .field("idle", &self.idle_count())
            .field("limits", &self.limits)
            .finish()
    }
}

impl<S> SessionPool<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    #[must_use]
    pub fn new(limits: PoolLimits) -> Self {
        Self {
            idle: Arc::new(Mutex::new(Vec::new())),
            limits,
        }
    }

    /// A panic while the lock was held leaves only a list of sessions
    /// behind, which is still consistent.
    fn lock(&self) -> MutexGuard<'_, Vec<Idle<S>>> {
        self.idle
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Sessions waiting now.
    #[must_use]
    pub fn idle_count(&self) -> usize {
        self.lock().len()
    }

    /// Takes the most recently returned session that is not expired, and
    /// removes the expired ones, which the caller logs out.
    pub(crate) fn take(&self, now: Instant) -> (Option<Taken<S>>, Vec<ImapMailBackend<S>>) {
        let expired = self.expired(now);
        let taken = self.lock().pop().map(|idle| Taken {
            check: now.saturating_duration_since(idle.since) > self.limits.check_after,
            session: idle.session,
        });
        (taken, expired)
    }

    /// Gives a session back. Returns it when the pool is full, so the
    /// caller closes it.
    pub(crate) fn put(
        &self,
        session: ImapMailBackend<S>,
        now: Instant,
    ) -> Option<ImapMailBackend<S>> {
        let mut idle = self.lock();
        if idle.len() >= self.limits.max_idle {
            return Some(session);
        }
        idle.push(Idle {
            session,
            since: now,
        });
        None
    }

    /// Removes the sessions idle for longer than the limit.
    fn expired(&self, now: Instant) -> Vec<ImapMailBackend<S>> {
        let mut idle = self.lock();
        let limit = self.limits.idle_close;
        let (old, fresh): (Vec<_>, Vec<_>) = idle
            .drain(..)
            .partition(|i| now.saturating_duration_since(i.since) > limit);
        *idle = fresh;
        old.into_iter().map(|i| i.session).collect()
    }

    /// Logs out the sessions idle for longer than the limit. Returns how
    /// many were closed.
    pub async fn close_idle(&self, now: Instant) -> usize {
        let expired = self.expired(now);
        let closed = expired.len();
        for session in expired {
            session.logout().await;
        }
        closed
    }

    /// Logs out every idle session, for example when the account is
    /// removed.
    pub async fn close_all(&self) {
        let all: Vec<_> = self.lock().drain(..).map(|i| i.session).collect();
        for session in all {
            session.logout().await;
        }
    }
}
