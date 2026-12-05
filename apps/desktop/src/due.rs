//! Waiting until something is due (card p2-37): the threads that bring
//! snoozed mail back and announce reminders read the store once, learn the
//! next time anything comes due, and sleep until then instead of reading
//! the store on a short timer.
//!
//! A thread is woken early by [`nudge`] when something it reads may have
//! changed: a local change (every one goes through the operation queue,
//! whose wake-up nudges too), a sync that stored data, or a reminder
//! dismissed or snoozed. The wait is measured on the system's monotonic
//! clock, which stops while the computer sleeps, so it is cut into slices
//! of at most [`SLICE_MS`]: after each slice the wall clock is read again
//! (no store read), which catches a computer waking from sleep and a clock
//! set forward or back within a slice. The store is read again at least
//! every [`RESCAN_MS`], for what no nudge reports (a reminder window that
//! moves on with time).

use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender};
use std::sync::{Mutex, PoisonError};
use std::time::Duration;

/// Longest wait without reading the wall clock again.
pub const SLICE_MS: i64 = 60_000;
/// Longest time between two reads of the store.
pub const RESCAN_MS: i64 = 3_600_000;

/// What a waiting thread does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Next {
    /// Read the store: something is due, or the last read is too old.
    Scan,
    /// Wait this long, unless nudged.
    Wait(Duration),
}

/// Decides, from the wall clock alone, whether the store must be read now.
/// `due` is the next time anything comes due (milliseconds), as of the
/// read made at `scanned_at`.
#[must_use]
pub fn next(due: Option<i64>, scanned_at: i64, now: i64) -> Next {
    let rescan_at = scanned_at.saturating_add(RESCAN_MS);
    // A clock set back by more than a slice reads the store again too.
    if due.is_some_and(|d| d <= now) || now >= rescan_at || now < scanned_at - SLICE_MS {
        return Next::Scan;
    }
    let until = due.map_or(rescan_at, |d| d.min(rescan_at));
    let ms = (until - now).clamp(0, SLICE_MS);
    Next::Wait(Duration::from_millis(u64::try_from(ms).unwrap_or(0)))
}

/// The senders of the waiting threads.
static WAITERS: Mutex<Vec<Sender<()>>> = Mutex::new(Vec::new());

/// A new waiting thread's receiver.
pub fn register() -> Receiver<()> {
    let (tx, rx) = std::sync::mpsc::channel();
    WAITERS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .push(tx);
    rx
}

/// Tells every waiting thread to read the store again.
pub fn nudge() {
    let mut waiters = WAITERS.lock().unwrap_or_else(PoisonError::into_inner);
    waiters.retain(|tx| tx.send(()).is_ok());
}

/// Waits for `wait` or a nudge; several nudges count as one. `Some(true)`
/// when nudged, `Some(false)` when the time ran out, `None` when no sender
/// is left.
pub fn wait(rx: &Receiver<()>, wait: Duration) -> Option<bool> {
    match rx.recv_timeout(wait) {
        Ok(()) => {
            while rx.try_recv().is_ok() {}
            Some(true)
        }
        Err(RecvTimeoutError::Timeout) => Some(false),
        Err(RecvTimeoutError::Disconnected) => None,
    }
}

/// Runs `scan` whenever [`next`] says so and waits otherwise. `scan`
/// returns the next due time in milliseconds; `now` reads the wall clock.
pub fn run(rx: &Receiver<()>, now: impl Fn() -> i64, mut scan: impl FnMut() -> Option<i64>) {
    let mut scanned_at = now();
    let mut due = scan();
    loop {
        let t = now();
        match next(due, scanned_at, t) {
            Next::Scan => {
                scanned_at = t;
                due = scan();
            }
            Next::Wait(d) => match wait(rx, d) {
                Some(true) => {
                    scanned_at = now();
                    due = scan();
                }
                Some(false) => {}
                None => return,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_800_000_000_000;

    #[test]
    fn nothing_due_waits_a_slice_without_reading_the_store() {
        assert_eq!(
            next(None, T, T),
            Next::Wait(Duration::from_millis(SLICE_MS as u64))
        );
        assert_eq!(
            next(Some(T + 3 * SLICE_MS), T, T + 10),
            Next::Wait(Duration::from_millis(SLICE_MS as u64))
        );
    }

    #[test]
    fn a_near_due_time_is_waited_for_exactly() {
        assert_eq!(
            next(Some(T + 1_500), T, T + 500),
            Next::Wait(Duration::from_millis(1_000))
        );
    }

    #[test]
    fn a_due_time_reached_reads_the_store() {
        assert_eq!(next(Some(T), T - 10, T), Next::Scan);
        // Woken from sleep long after the time.
        assert_eq!(next(Some(T + 1_000), T, T + 9_000_000), Next::Scan);
    }

    #[test]
    fn the_store_is_read_again_within_the_rescan_interval() {
        assert_eq!(next(None, T, T + RESCAN_MS), Next::Scan);
        assert_eq!(
            next(None, T, T + RESCAN_MS - 2_000),
            Next::Wait(Duration::from_millis(2_000))
        );
    }

    #[test]
    fn a_clock_set_back_reads_the_store() {
        assert_eq!(next(Some(T + 5_000), T, T - 2 * SLICE_MS), Next::Scan);
    }

    #[test]
    fn idle_reads_the_store_at_most_once_an_hour() {
        // Simulated hours of idle: the store is read only at the rescans.
        let mut scans = 0;
        let mut scanned_at = T;
        let mut now = T;
        let mut wakes = 0;
        while now < T + 3 * RESCAN_MS {
            match next(None, scanned_at, now) {
                Next::Scan => {
                    scans += 1;
                    scanned_at = now;
                }
                Next::Wait(d) => {
                    wakes += 1;
                    now += i64::try_from(d.as_millis()).unwrap();
                }
            }
        }
        // At one and two hours; the third falls on the end of the run.
        assert_eq!(scans, 2);
        // One wall-clock read a minute.
        assert_eq!(wakes, 3 * 60);
    }

    #[test]
    fn a_nudge_wakes_the_wait_and_several_count_once() {
        let (tx, rx) = std::sync::mpsc::channel();
        tx.send(()).unwrap();
        tx.send(()).unwrap();
        assert_eq!(wait(&rx, Duration::from_secs(5)), Some(true));
        assert_eq!(wait(&rx, Duration::from_millis(1)), Some(false));
        drop(tx);
        assert_eq!(wait(&rx, Duration::from_millis(1)), None);
    }
}
