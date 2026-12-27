//! Whether the page of a window still answers.
//!
//! A page has one thread, and a file can keep it busy for good, whatever the page itself counts
//! (`ui/office/drawLimit.ts`). Only the shell can end it then. While a window is open, a thread of
//! its own asks its page for an answer once a second. The page needs no timer for that, since those
//! are slowed down in a window that is not seen.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::time::Duration;

use tauri::WebviewWindow;

/// Between an answer and the next question.
const EVERY: Duration = Duration::from_secs(1);
/// How long a page may take to answer.
const LONGEST: Duration = Duration::from_secs(5);
/// How often is looked while an answer is awaited.
const LOOK: Duration = Duration::from_millis(250);

/// How long a question has waited, as far as the page is to blame.
///
/// Looks are counted, not the time on the clock: the computer may have slept between two of them,
/// or had no time for this process. A look counts only when the main thread had its turn since the
/// last one, because questions and answers pass through it.
#[derive(Debug, Default)]
struct Patience {
    looks: u32,
}

impl Patience {
    /// One more look without an answer. Whether the page has had its time.
    fn over(&mut self, main_turned: bool, held: bool) -> bool {
        if main_turned && !held {
            self.looks += 1;
        }
        LOOK * self.looks >= LONGEST
    }
}

/// Counts the turns of the main thread.
#[derive(Default)]
struct Turns {
    taken: Arc<AtomicU64>,
    asked: Arc<AtomicBool>,
}

impl Turns {
    /// Whether the main thread had a turn since the last call, and asks for the next.
    fn turned(&self, window: &WebviewWindow) -> bool {
        let turned = self.taken.swap(0, Ordering::Relaxed) > 0;
        // One at a time: they would pile up behind a menu or a dialog that holds the thread.
        if !self.asked.swap(true, Ordering::Relaxed) {
            let (taken, asked) = (Arc::clone(&self.taken), Arc::clone(&self.asked));
            let _ = window.run_on_main_thread(move || {
                taken.fetch_add(1, Ordering::Relaxed);
                asked.store(false, Ordering::Relaxed);
            });
        }
        turned
    }
}

/// Asks the page. What comes back does not matter, only that something does; when the page goes
/// away the question goes with it, and `tell` with the question.
fn ask(window: &WebviewWindow) -> Option<Receiver<()>> {
    let (tell, answer): (Sender<()>, _) = mpsc::channel();
    let asked = window.eval_with_callback("0", move |_| {
        let _ = tell.send(());
    });
    asked.ok().map(|()| answer)
}

/// Watches the page of a window until the window has gone or the page no longer answers; then
/// calls `stuck`, once. `open`: the window is still the file's. `held`: something else keeps the
/// window, such as a dialog the user has open for it, and its page is not ended meanwhile.
pub fn watch(
    window: WebviewWindow,
    open: impl Fn() -> bool + Send + 'static,
    held: impl Fn() -> bool + Send + 'static,
    stuck: impl FnOnce() + Send + 'static,
) {
    let work = move || {
        let turns = Turns::default();
        while open() {
            let Some(answer) = ask(&window) else {
                return;
            };
            let mut patience = Patience::default();
            turns.turned(&window);
            loop {
                match answer.recv_timeout(LOOK) {
                    Ok(()) | Err(RecvTimeoutError::Disconnected) => break,
                    Err(RecvTimeoutError::Timeout) => {}
                }
                if !open() {
                    return;
                }
                if patience.over(turns.turned(&window), held()) {
                    // Drops the window's handle before the window is replaced.
                    drop(window);
                    return stuck();
                }
            }
            std::thread::sleep(EVERY);
        }
    };
    let thread = std::thread::Builder::new().name("office-watch".into());
    if let Err(e) = thread.spawn(work) {
        crate::logging::warn("office", &format!("a window is not watched: {e}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn looks_until_over(patience: &mut Patience, most: u32) -> Option<u32> {
        (1..=most).find(|_| patience.over(true, false))
    }

    #[test]
    fn a_page_that_does_not_answer_is_ended_after_its_time() {
        let looks = looks_until_over(&mut Patience::default(), 1000);
        assert_eq!(looks.map(|n| LOOK * n), Some(LONGEST));
        // With the time to the question, a window is without an answer for about 6 seconds.
        assert!(EVERY + LONGEST <= Duration::from_secs(6));
    }

    #[test]
    fn time_the_page_is_not_to_blame_for_does_not_count() {
        let mut patience = Patience::default();
        // The main thread is held: an answer could not have arrived.
        assert!((0..1000).all(|_| !patience.over(false, false)));
        // A dialog of the window is open.
        assert!((0..1000).all(|_| !patience.over(true, true)));
        // Both leave the page its whole time.
        let looks = looks_until_over(&mut patience, 1000);
        assert_eq!(looks.map(|n| LOOK * n), Some(LONGEST));
    }
}
