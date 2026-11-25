//! Time supplied by the shell.

use std::future::Future;
use std::time::Duration;

/// Wall-clock time and timers.
pub trait Clock {
    /// Milliseconds since the Unix epoch, UTC.
    fn now_unix_millis(&self) -> i64;

    /// Resolves after at least `duration` has passed.
    fn sleep(&self, duration: Duration) -> impl Future<Output = ()>;
}
