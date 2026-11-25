//! The shell's `Clock` and `Random`.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use nomailer_core::shell::{Clock, Random};

pub struct SystemClock;

impl Clock for SystemClock {
    fn now_unix_millis(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
    }

    async fn sleep(&self, duration: Duration) {
        tokio::time::sleep(duration).await;
    }
}

/// The operating system's random source.
pub struct OsRandom;

impl Random for OsRandom {
    fn fill_bytes(&self, buf: &mut [u8]) {
        // The OS source does not fail on supported platforms. If it ever
        // did, the bytes would stay zero and the Message-ID would repeat;
        // aborting instead is safer than sending a predictable id.
        if getrandom::fill(buf).is_err() {
            std::process::abort();
        }
    }
}
