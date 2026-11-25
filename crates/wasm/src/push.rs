//! Push in the web client (card p4-11): one task per account reads the
//! server's event stream with `fetch` and a streaming body reader, and runs
//! the incremental sync when it signals a change.
//!
//! The browser's `EventSource` cannot send an `Authorization` header, so the
//! stream is read from the body of an ordinary `fetch`. The portable parts
//! are the desktop's: the thin JMAP layer's `text/event-stream` and
//! `StateChange` parsers and the core's [`PushScheduler`] (coalescing,
//! catch-up sync on open, reconnect delays, the fallback sync). See "P4: push
//! in the web client" in the architecture document.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;

use nomailer_backend_jmap::push::{EventStream, MAIL_TYPES, StateChange};
use nomailer_core::push::{PushAction, PushScheduler};

/// The calendar and contact types whose changes also start a sync: the web
/// sync covers mail, calendars and contacts in one run. Both were checked
/// against the reference server's stream on 2026-11-22.
pub const PIM_TYPES: [&str; 2] = ["CalendarEvent", "ContactCard"];

/// Every type the web client asks the stream for.
#[must_use]
pub fn push_types() -> Vec<&'static str> {
    MAIL_TYPES.iter().chain(PIM_TYPES.iter()).copied().collect()
}

/// While the tab is hidden, a change starts a sync no sooner than this after
/// the last one; changes in between join it. Becoming visible syncs at once.
pub const HIDDEN_SYNC_MS: i64 = 60_000;

/// Longest single wait, so a lost wake-up costs at most this much.
pub const MAX_WAIT_MS: i64 = 30_000;

/// The events of one open stream, for one JMAP account id.
#[derive(Debug)]
pub struct StreamReader {
    parser: EventStream,
    account: String,
    types: Vec<&'static str>,
}

impl StreamReader {
    #[must_use]
    pub fn new(account: String) -> Self {
        Self {
            parser: EventStream::new(),
            account,
            types: push_types(),
        }
    }

    /// Consumes a chunk of the body, split anywhere, and says whether it
    /// completed a change the client syncs for. Pings, comments, other
    /// accounts and other types are not.
    pub fn feed(&mut self, bytes: &[u8]) -> bool {
        self.parser.feed(bytes).iter().any(|event| {
            StateChange::parse(event).is_some_and(|c| c.touches(&self.account, &self.types))
        })
    }
}

/// Why a stream could not be opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenError {
    /// The server offers no event stream, or the browser cannot read a
    /// response body as a stream: only the fallback sync runs.
    Unavailable,
    /// The server refused the sign-in, also after one renewal of a token:
    /// push stops until the user's own sync succeeds.
    Refused,
    /// Try again after the scheduler's delay.
    Failed,
}

/// What ended a wait.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wake {
    /// The stream delivered bytes.
    Data(Vec<u8>),
    /// The stream ended or failed.
    Ended,
    /// The time asked for passed, or something asked the task to look again
    /// (the page became visible, the user's sync succeeded, the account was
    /// removed).
    Timeout,
}

/// What the push loop needs from the page; tests supply their own.
pub trait Host {
    type Stream;
    fn now(&self) -> i64;
    /// A number in `[0, 1)` that spreads the reconnects of many clients.
    fn jitter(&self) -> f64;
    /// The account still exists and push still runs for it.
    fn running(&self) -> bool;
    fn visible(&self) -> bool;
    /// Whether the user's own sync succeeded since the last call, so a
    /// stopped push may try again.
    fn take_enable(&self) -> bool;
    /// Runs the incremental sync and tells the page.
    fn sync(&self) -> impl Future<Output = ()>;
    /// Opens the stream; returns it with the JMAP account id it reports.
    fn open(&self) -> impl Future<Output = Result<(Self::Stream, String), OpenError>>;
    /// Waits until `until`, for the stream's next bytes when there is one.
    fn wait(&self, stream: Option<&mut Self::Stream>, until: i64) -> impl Future<Output = Wake>;
    fn close(&self, stream: Self::Stream);
}

/// Runs one account's push until the account is removed.
pub async fn run<H: Host>(host: &H) {
    let mut scheduler = PushScheduler::new(host.now());
    let mut stream: Option<(H::Stream, StreamReader)> = None;
    let mut last_sync: Option<i64> = None;
    // A change seen while the tab was hidden, held until this time.
    let mut held: Option<i64> = None;
    loop {
        if !host.running() {
            if let Some((s, _)) = stream.take() {
                host.close(s);
            }
            return;
        }
        let now = host.now();
        if host.take_enable() {
            scheduler.enable(now);
        }
        if held.is_some_and(|at| at <= now || host.visible()) {
            held = None;
            scheduler.changed(now);
        }
        match scheduler.next(now) {
            PushAction::Sync => {
                host.sync().await;
                let t = host.now();
                last_sync = Some(t);
                scheduler.synced(t);
            }
            PushAction::Connect => match host.open().await {
                Ok((s, account)) => {
                    stream = Some((s, StreamReader::new(account)));
                    scheduler.opened(host.now());
                }
                Err(OpenError::Unavailable | OpenError::Refused) => {
                    scheduler.disable(host.now());
                }
                Err(OpenError::Failed) => scheduler.closed(host.now(), host.jitter()),
            },
            PushAction::Reconnect => {
                if let Some((s, _)) = stream.take() {
                    host.close(s);
                }
                scheduler.closed(host.now(), host.jitter());
            }
            PushAction::WaitUntil(at) => {
                let at = held.map_or(at, |h| h.min(at)).min(now + MAX_WAIT_MS);
                match host.wait(stream.as_mut().map(|(s, _)| s), at).await {
                    Wake::Data(bytes) => {
                        let t = host.now();
                        scheduler.heard(t);
                        let changed = stream.as_mut().is_some_and(|(_, r)| r.feed(&bytes));
                        if changed {
                            match last_sync.map(|l| l + HIDDEN_SYNC_MS) {
                                Some(not_before) if !host.visible() && t < not_before => {
                                    held.get_or_insert(not_before);
                                }
                                _ => scheduler.changed(t),
                            }
                        }
                    }
                    Wake::Ended => {
                        if let Some((s, _)) = stream.take() {
                            host.close(s);
                        }
                        scheduler.closed(host.now(), host.jitter());
                    }
                    Wake::Timeout => {}
                }
            }
        }
    }
}

/// The page's push tasks: which accounts have one, and how to wake them.
#[derive(Default)]
pub struct Tasks {
    /// Per account: the task's generation, so a task left over from a
    /// removed account never runs for a new one.
    running: RefCell<HashMap<i64, u64>>,
    next_generation: Cell<u64>,
    /// Accounts whose user sync succeeded since their task last looked.
    enable: RefCell<std::collections::HashSet<i64>>,
    /// Per account, resolves the promise its waiting task races against;
    /// replaced by each wait, so the list never grows.
    #[cfg_attr(test, allow(dead_code))]
    wakers: RefCell<HashMap<i64, js_sys::Function>>,
    hidden: Cell<bool>,
}

impl Tasks {
    /// Registers a task for `account`; `None` when one runs already.
    pub fn start(&self, account: i64) -> Option<u64> {
        let mut running = self.running.borrow_mut();
        if running.contains_key(&account) {
            return None;
        }
        let generation = self.next_generation.get() + 1;
        self.next_generation.set(generation);
        running.insert(account, generation);
        Some(generation)
    }

    pub fn is_current(&self, account: i64, generation: u64) -> bool {
        self.running.borrow().get(&account) == Some(&generation)
    }

    pub fn stop(&self, account: i64) {
        self.running.borrow_mut().remove(&account);
        self.enable.borrow_mut().remove(&account);
        self.wake_all();
    }

    pub fn enable(&self, account: i64) {
        if self.running.borrow().contains_key(&account) {
            self.enable.borrow_mut().insert(account);
            self.wake_all();
        }
    }

    pub fn take_enable(&self, account: i64) -> bool {
        self.enable.borrow_mut().remove(&account)
    }

    pub fn set_visible(&self, visible: bool) {
        let was_hidden = self.hidden.replace(!visible);
        if was_hidden && visible {
            self.wake_all();
        }
    }

    pub fn visible(&self) -> bool {
        !self.hidden.get()
    }

    #[cfg_attr(test, allow(dead_code))]
    pub fn set_waker(&self, account: i64, resolve: js_sys::Function) {
        self.wakers.borrow_mut().insert(account, resolve);
    }

    fn wake_all(&self) {
        let wakers: Vec<_> = self.wakers.borrow_mut().drain().map(|(_, f)| f).collect();
        // Native unit tests have no JavaScript to call.
        #[cfg(not(test))]
        for resolve in wakers {
            let _ = resolve.call0(&wasm_bindgen::JsValue::NULL);
        }
        #[cfg(test)]
        drop(wakers);
    }
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use super::*;
    use crate::pim::testutil::block_on;

    const RECORDED: &[u8] = include_bytes!("../../backend-jmap/fixtures/eventsource.txt");

    fn state(account: &str, types: &[&str]) -> Vec<u8> {
        let inner: Vec<String> = types.iter().map(|t| format!("\"{t}\":\"s1\"")).collect();
        format!(
            "event: state\ndata: {{\"@type\":\"StateChange\",\"changed\":{{\"{account}\":{{{}}}}}}}\n\n",
            inner.join(",")
        )
        .into_bytes()
    }

    #[test]
    fn the_recorded_stream_in_chunks_of_any_size() {
        let whole = StreamReader::new("c".into()).feed(RECORDED);
        assert!(whole);
        for size in 1..RECORDED.len() {
            let mut reader = StreamReader::new("c".into());
            let mut changed = false;
            for chunk in RECORDED.chunks(size) {
                changed |= reader.feed(chunk);
            }
            assert!(changed, "chunks of {size} bytes");
        }
        // Another account's changes never count.
        assert!(!StreamReader::new("d".into()).feed(RECORDED));
    }

    #[test]
    fn calendar_and_contact_changes_count_other_types_do_not() {
        let mut r = StreamReader::new("a1".into());
        assert!(r.feed(&state("a1", &["CalendarEvent"])));
        assert!(r.feed(&state("a1", &["ContactCard"])));
        assert!(!r.feed(&state("a1", &["EmailDelivery", "Thread"])));
        assert!(!r.feed(b"event: ping\ndata: {\"@type\":\"Ping\",\"interval\":30}\n\n"));
        assert!(!r.feed(b": a comment\n\n"));
    }

    #[test]
    fn an_event_split_across_chunks_counts_once_it_is_complete() {
        let bytes = state("a1", &["Email"]);
        let (head, tail) = bytes.split_at(bytes.len() - 1);
        let mut r = StreamReader::new("a1".into());
        assert!(!r.feed(head));
        assert!(r.feed(tail));
    }

    #[test]
    fn the_types_asked_for() {
        assert_eq!(
            push_types(),
            ["Email", "Mailbox", "CalendarEvent", "ContactCard"]
        );
    }

    /// A scripted page: the clock moves only when the script says so.
    #[derive(Default)]
    struct Script {
        now: Cell<i64>,
        visible: Cell<bool>,
        opens: RefCell<VecDeque<Result<(), OpenError>>>,
        /// What each wait on an open stream returns, with the time it takes.
        reads: RefCell<VecDeque<(i64, Wake)>>,
        enable_at: Cell<Option<i64>>,
        log: RefCell<Vec<String>>,
        end_at: Cell<i64>,
    }

    impl Script {
        fn new() -> Self {
            let s = Self::default();
            s.visible.set(true);
            s.end_at.set(i64::MAX);
            s
        }
        fn note(&self, what: String) {
            self.log
                .borrow_mut()
                .push(format!("{} {what}", self.now.get()));
        }
        fn log(&self) -> Vec<String> {
            self.log.borrow().clone()
        }
    }

    impl Host for Script {
        type Stream = ();
        fn now(&self) -> i64 {
            self.now.get()
        }
        fn jitter(&self) -> f64 {
            0.0
        }
        fn running(&self) -> bool {
            self.now.get() < self.end_at.get()
        }
        fn visible(&self) -> bool {
            self.visible.get()
        }
        fn take_enable(&self) -> bool {
            match self.enable_at.get() {
                Some(at) if at <= self.now.get() => {
                    self.enable_at.set(None);
                    true
                }
                _ => false,
            }
        }
        async fn sync(&self) {
            self.note("sync".into());
            self.now.set(self.now.get() + 100);
        }
        async fn open(&self) -> Result<((), String), OpenError> {
            let next = self.opens.borrow_mut().pop_front().unwrap_or(Ok(()));
            self.note(format!("open {next:?}"));
            next.map(|()| ((), "a1".into()))
        }
        async fn wait(&self, stream: Option<&mut ()>, until: i64) -> Wake {
            let until = until.min(self.end_at.get());
            if stream.is_some() {
                let next = self.reads.borrow_mut().pop_front();
                if let Some((after, wake)) = next {
                    if self.now.get() + after <= until {
                        self.now.set(self.now.get() + after);
                        return wake;
                    }
                    self.reads
                        .borrow_mut()
                        .push_front((after - (until - self.now.get()), wake));
                }
            }
            self.now.set(until.max(self.now.get()));
            Wake::Timeout
        }
        fn close(&self, _stream: ()) {
            self.note("close".into());
        }
    }

    fn change() -> Wake {
        Wake::Data(state("a1", &["Email"]))
    }

    #[test]
    fn opens_syncs_at_once_and_coalesces_a_burst() {
        let s = Script::new();
        s.reads.borrow_mut().extend([
            (1_000, change()),
            (100, change()),
            (100, Wake::Data(b"event: ping\ndata: {}\n\n".to_vec())),
        ]);
        s.end_at.set(5_000);
        block_on(run(&s));
        // Catch-up sync on open, then one sync for the burst, 500 ms after
        // the first change.
        assert_eq!(
            s.log(),
            ["0 open Ok(())", "0 sync", "1600 sync", "5000 close"]
        );
    }

    #[test]
    fn a_closed_stream_reopens_after_the_delays_and_syncs_again() {
        let s = Script::new();
        s.reads.borrow_mut().push_back((10_000, Wake::Ended));
        s.opens
            .borrow_mut()
            .extend([Ok(()), Ok(()), Err(OpenError::Failed)]);
        s.end_at.set(20_000);
        block_on(run(&s));
        assert_eq!(
            s.log(),
            [
                "0 open Ok(())",
                "0 sync",
                "10100 close",
                "12100 open Ok(())",
                "12100 sync",
                "20000 close"
            ]
        );
    }

    #[test]
    fn a_refused_sign_in_stops_push_until_the_users_sync_succeeds() {
        let s = Script::new();
        s.opens
            .borrow_mut()
            .extend([Err(OpenError::Refused), Ok(())]);
        s.enable_at.set(Some(60_000));
        s.end_at.set(61_000);
        block_on(run(&s));
        assert_eq!(
            s.log(),
            [
                "0 open Err(Refused)",
                "60000 open Ok(())",
                "60000 sync",
                "61000 close"
            ]
        );
    }

    #[test]
    fn without_a_stream_the_fallback_syncs_every_five_minutes() {
        let s = Script::new();
        s.opens.borrow_mut().push_back(Err(OpenError::Unavailable));
        s.end_at.set(11 * 60_000);
        block_on(run(&s));
        assert_eq!(
            s.log(),
            ["0 open Err(Unavailable)", "300000 sync", "600100 sync"]
        );
    }

    #[test]
    fn while_hidden_changes_wait_for_a_minute_after_the_last_sync() {
        let s = Script::new();
        s.visible.set(false);
        s.reads
            .borrow_mut()
            .extend([(5_000, change()), (5_000, change()), (120_000, change())]);
        s.end_at.set(131_000);
        block_on(run(&s));
        // Open and catch-up at 0 (the sync ends at 100); the changes at
        // 5,100 and 10,100 are held until a minute after it, 60,100, then
        // wait the usual 500 ms. The change at 130,200 comes more than a
        // minute after the sync that ended at 60,700, so it is not held.
        assert_eq!(
            s.log(),
            [
                "0 open Ok(())",
                "0 sync",
                "60600 sync",
                "130700 sync",
                "131000 close"
            ]
        );
    }

    #[test]
    fn becoming_visible_runs_a_held_sync_at_once() {
        let s = Script::new();
        s.visible.set(false);
        s.reads.borrow_mut().push_back((5_000, change()));
        s.end_at.set(20_000);
        // The page becomes visible at 8,000: the waits are capped, so make
        // the script flip visibility when the clock passes it.
        struct Flip<'a>(&'a Script);
        impl Host for Flip<'_> {
            type Stream = ();
            fn now(&self) -> i64 {
                self.0.now()
            }
            fn jitter(&self) -> f64 {
                0.0
            }
            fn running(&self) -> bool {
                self.0.running()
            }
            fn visible(&self) -> bool {
                self.0.now() >= 8_000
            }
            fn take_enable(&self) -> bool {
                false
            }
            async fn sync(&self) {
                self.0.sync().await;
            }
            async fn open(&self) -> Result<((), String), OpenError> {
                self.0.open().await
            }
            async fn wait(&self, stream: Option<&mut ()>, until: i64) -> Wake {
                let until = if self.0.now() < 8_000 {
                    until.min(8_000)
                } else {
                    until
                };
                self.0.wait(stream, until).await
            }
            fn close(&self, s: ()) {
                self.0.close(s);
            }
        }
        block_on(run(&Flip(&s)));
        assert_eq!(
            s.log(),
            ["0 open Ok(())", "0 sync", "8500 sync", "20000 close"]
        );
    }

    #[test]
    fn tasks_run_once_per_account_and_a_new_generation_after_a_stop() {
        let t = Tasks::default();
        let g = t.start(1).unwrap();
        assert!(t.start(1).is_none());
        assert!(t.is_current(1, g));
        t.enable(1);
        assert!(t.take_enable(1));
        assert!(!t.take_enable(1));
        t.stop(1);
        assert!(!t.is_current(1, g));
        // Enabling an account without a task does nothing.
        t.enable(1);
        assert!(!t.take_enable(1));
        let g2 = t.start(1).unwrap();
        assert_ne!(g, g2);
        assert!(t.visible());
        t.set_visible(false);
        assert!(!t.visible());
    }
}
