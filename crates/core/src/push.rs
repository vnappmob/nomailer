//! When to sync and when to reconnect, for a shell that holds a push stream.
//!
//! Push is only a signal that something changed on the server; the data
//! always arrives through the incremental sync. The shell reads the stream
//! (the core opens no connections, invariant 3), reports what happens to a
//! [`PushScheduler`], and asks it when to sync next. Times are milliseconds
//! since the Unix epoch, passed in by the shell, so the scheduler holds no
//! clock and no timers. See "P1: push over EventSource" in the architecture
//! document.

/// How long a change waits for further changes before the sync runs, so a
/// burst of events costs one sync.
pub const DEBOUNCE_MS: i64 = 500;

/// Interval of the incremental sync while push is unavailable.
pub const FALLBACK_SYNC_MS: i64 = 5 * 60 * 1000;

/// Reconnect delays, in order; the last one repeats.
const RECONNECT_MS: [i64; 7] = [2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 120_000];

/// A stream that stayed open this long resets the reconnect delays.
pub const HEALTHY_MS: i64 = 60_000;

/// A stream that delivered nothing, not even a ping, for this long is
/// treated as dead and reopened: four missed pings at the interval the
/// shell asks for ([`PING_SECONDS`]), so a connection lost while the
/// computer slept is noticed within minutes.
pub const SILENCE_MS: i64 = 4 * PING_SECONDS as i64 * 1000;

/// The ping interval the shell asks the server for, in seconds.
pub const PING_SECONDS: u32 = 30;

/// What a sync started by push brings up to date: mail, calendars,
/// contacts, the account's identities, automatic replies and rules
/// (card p2-35), or any mix of them.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct SyncKinds {
    pub mail: bool,
    pub calendar: bool,
    pub contacts: bool,
    pub identities: bool,
    pub auto_replies: bool,
    pub rules: bool,
}

impl SyncKinds {
    /// Everything: the catch-up and fallback syncs.
    pub const ALL: Self = Self {
        mail: true,
        calendar: true,
        contacts: true,
        identities: true,
        auto_replies: true,
        rules: true,
    };

    /// Mail alone, for example a change IMAP IDLE saw in the Inbox.
    pub const MAIL: Self = Self {
        mail: true,
        calendar: false,
        contacts: false,
        identities: false,
        auto_replies: false,
        rules: false,
    };

    #[must_use]
    pub fn is_empty(self) -> bool {
        self == Self::default()
    }

    #[must_use]
    pub fn union(self, other: Self) -> Self {
        Self {
            mail: self.mail || other.mail,
            calendar: self.calendar || other.calendar,
            contacts: self.contacts || other.contacts,
            identities: self.identities || other.identities,
            auto_replies: self.auto_replies || other.auto_replies,
            rules: self.rules || other.rules,
        }
    }
}

/// What the shell does next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PushAction {
    /// Run the incremental sync now, then report [`PushScheduler::synced`].
    Sync,
    /// Open the stream now, then report `opened` or `closed`.
    Connect,
    /// Close the stream: it has been silent too long. Report `closed`.
    Reconnect,
    /// Nothing is due before this time; wait until then or until the stream
    /// delivers something.
    WaitUntil(i64),
}

/// The scheduler of one account's push stream and syncs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PushScheduler {
    /// When the stream was opened, while it is open.
    open_since: Option<i64>,
    /// When the stream last delivered anything, while it is open.
    last_heard: i64,
    /// When the next sync is due, if one is.
    sync_due: Option<i64>,
    /// What the due sync covers when only state changes scheduled it;
    /// empty means everything (see [`Self::kinds`]).
    pending: SyncKinds,
    /// Every kind the stream named since the last sync, also when a
    /// catch-up or fallback sync was due anyway (see [`Self::signalled`]).
    signalled: SyncKinds,
    /// When the stream may be opened again, while it is closed.
    connect_at: Option<i64>,
    /// Failed or short-lived streams in a row.
    failures: usize,
    /// The server offers no push, or refused the credentials: never connect,
    /// sync every [`FALLBACK_SYNC_MS`].
    disabled: bool,
}

impl PushScheduler {
    /// A scheduler that connects at once.
    #[must_use]
    pub fn new(now: i64) -> Self {
        Self {
            open_since: None,
            last_heard: now,
            sync_due: None,
            pending: SyncKinds::default(),
            signalled: SyncKinds::default(),
            connect_at: Some(now),
            failures: 0,
            disabled: false,
        }
    }

    /// The stream is open. Changes made while it was closed were not
    /// signalled, so a sync is due at once.
    pub fn opened(&mut self, now: i64) {
        self.open_since = Some(now);
        self.last_heard = now;
        self.connect_at = None;
        self.sync_due = Some(now);
        self.pending = SyncKinds::ALL;
        // Nothing was signalled while the stream was closed, so the
        // catch-up counts as naming everything (card p2-35).
        self.signalled = SyncKinds::ALL;
    }

    /// The stream delivered something (an event, a ping, a comment).
    pub fn heard(&mut self, now: i64) {
        self.last_heard = now;
    }

    /// The server reported a change the account cares about, without
    /// saying what changed: the sync covers everything.
    pub fn changed(&mut self, now: i64) {
        self.changed_kinds(now, SyncKinds::ALL);
    }

    /// The server reported changes to `kinds`. Changes within
    /// [`DEBOUNCE_MS`] join one sync that covers every kind seen. Nothing
    /// is scheduled for an empty set, which only counts as hearing from
    /// the stream.
    pub fn changed_kinds(&mut self, now: i64, kinds: SyncKinds) {
        self.heard(now);
        if kinds.is_empty() {
            return;
        }
        self.signalled = self.signalled.union(kinds);
        // A sync already due for another reason (a fallback) covers
        // everything; joining it must not narrow it.
        if self.sync_due.is_none() || !self.pending.is_empty() {
            self.pending = self.pending.union(kinds);
        }
        let due = now + DEBOUNCE_MS;
        self.sync_due = Some(self.sync_due.map_or(due, |d| d.min(due)));
    }

    /// What the due sync must bring up to date: the kinds that state
    /// changes named, or everything for a catch-up or fallback sync.
    #[must_use]
    pub fn kinds(&self) -> SyncKinds {
        if self.pending.is_empty() {
            SyncKinds::ALL
        } else {
            self.pending
        }
    }

    /// The kinds the stream itself named for the due sync. Unlike
    /// [`Self::kinds`], a catch-up or fallback sync adds nothing here, so
    /// the shell can tell a change the server reported from a sync that
    /// only checks (card p2-35).
    #[must_use]
    pub fn signalled(&self) -> SyncKinds {
        self.signalled
    }

    /// The stream ended or could not be opened. `jitter` in `[0, 1)`, from
    /// the shell's randomness, spreads reconnects of many clients.
    pub fn closed(&mut self, now: i64, jitter: f64) {
        if self
            .open_since
            .take()
            .is_some_and(|since| now - since >= HEALTHY_MS)
        {
            self.failures = 0;
        }
        let base = RECONNECT_MS[self.failures.min(RECONNECT_MS.len() - 1)];
        self.failures += 1;
        // At most a quarter more; the product is far below `i64::MAX`.
        #[allow(clippy::cast_possible_truncation, clippy::cast_precision_loss)]
        let extra = (base as f64 * 0.25 * jitter.clamp(0.0, 1.0)) as i64;
        self.connect_at = Some(now + base + extra);
        // Without a stream, changes are seen only by the fallback sync.
        if self.sync_due.is_none() {
            self.sync_due = Some(now + FALLBACK_SYNC_MS);
        }
    }

    /// Push cannot be used for this account until [`Self::enable`]: the
    /// server offers none, or refused the credentials.
    pub fn disable(&mut self, now: i64) {
        self.open_since = None;
        self.connect_at = None;
        self.disabled = true;
        if self.sync_due.is_none() {
            self.sync_due = Some(now + FALLBACK_SYNC_MS);
        }
    }

    /// Tries push again at once, for example after the user's own sync
    /// succeeded with the stored credentials.
    pub fn enable(&mut self, now: i64) {
        if self.disabled {
            self.disabled = false;
            self.failures = 0;
            self.connect_at = Some(now);
        }
    }

    /// A sync finished, successfully or not; the next one is due when the
    /// server signals a change, or after the fallback interval without a
    /// stream.
    pub fn synced(&mut self, now: i64) {
        self.pending = SyncKinds::default();
        self.signalled = SyncKinds::default();
        self.sync_due = if self.open_since.is_some() {
            None
        } else {
            Some(now + FALLBACK_SYNC_MS)
        };
    }

    #[must_use]
    pub fn is_open(&self) -> bool {
        self.open_since.is_some()
    }

    /// What to do at `now`. A due sync goes first, so the store is current
    /// before the stream is opened again.
    #[must_use]
    pub fn next(&self, now: i64) -> PushAction {
        if self.sync_due.is_some_and(|due| due <= now) {
            return PushAction::Sync;
        }
        let mut wake = self.sync_due;
        if self.open_since.is_some() {
            let dead = self.last_heard + SILENCE_MS;
            if dead <= now {
                return PushAction::Reconnect;
            }
            wake = Some(wake.map_or(dead, |w| w.min(dead)));
        } else if let Some(at) = self.connect_at {
            if at <= now {
                return PushAction::Connect;
            }
            wake = Some(wake.map_or(at, |w| w.min(at)));
        }
        PushAction::WaitUntil(wake.unwrap_or(now + FALLBACK_SYNC_MS))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    const T: i64 = 1_795_165_200_000;

    #[test]
    fn opening_syncs_at_once_then_waits_for_changes() {
        let mut s = PushScheduler::new(T);
        assert_eq!(s.next(T), PushAction::Connect);
        s.opened(T);
        assert!(s.is_open());
        assert_eq!(s.next(T), PushAction::Sync);
        s.synced(T + 300);
        // Nothing is due until the stream would count as dead.
        assert_eq!(s.next(T + 300), PushAction::WaitUntil(T + SILENCE_MS));
    }

    #[test]
    fn a_state_change_schedules_one_sync_for_a_burst() {
        let mut s = PushScheduler::new(T);
        s.opened(T);
        s.synced(T);
        s.changed(T + 1_000);
        assert_eq!(
            s.next(T + 1_000),
            PushAction::WaitUntil(T + 1_000 + DEBOUNCE_MS)
        );
        s.changed(T + 1_200);
        // The second change joins the sync already due.
        assert_eq!(s.next(T + 1_200), PushAction::WaitUntil(T + 1_500));
        assert_eq!(s.next(T + 1_500), PushAction::Sync);
        s.synced(T + 1_800);
        assert_eq!(
            s.next(T + 1_800),
            PushAction::WaitUntil(T + 1_200 + SILENCE_MS)
        );
    }

    #[test]
    fn named_kinds_are_kept_apart_from_catch_up_syncs() {
        let mut s = PushScheduler::new(T);
        s.opened(T);
        // The catch-up after opening names everything: what changed while
        // the stream was closed was never signalled.
        assert_eq!(s.kinds(), SyncKinds::ALL);
        assert_eq!(s.signalled(), SyncKinds::ALL);
        s.synced(T + 50);
        // A fallback sync without a stream names nothing.
        s.closed(T + 60, 0.0);
        assert!(s.signalled().is_empty());
        s.opened(T + 70);
        s.synced(T + 80);
        let rules = SyncKinds {
            rules: true,
            ..SyncKinds::default()
        };
        s.closed(T + 90, 0.0);
        s.changed_kinds(T + 100, rules);
        // Joining the due fallback keeps it whole, and the rules named.
        assert_eq!(s.kinds(), SyncKinds::ALL);
        assert_eq!(s.signalled(), rules);
        s.synced(T + 200);
        assert!(s.signalled().is_empty());
        s.opened(T + 210);
        s.synced(T + 220);
        s.changed_kinds(T + 300, SyncKinds::MAIL);
        s.changed_kinds(T + 400, rules);
        assert_eq!(s.kinds(), SyncKinds::MAIL.union(rules));
        assert_eq!(s.signalled(), SyncKinds::MAIL.union(rules));
    }

    #[test]
    fn pings_keep_the_stream_alive_and_silence_reopens_it() {
        let mut s = PushScheduler::new(T);
        s.opened(T);
        s.synced(T);
        s.heard(T + 60_000);
        assert_eq!(
            s.next(T + SILENCE_MS),
            PushAction::WaitUntil(T + 60_000 + SILENCE_MS)
        );
        assert_eq!(s.next(T + 60_000 + SILENCE_MS), PushAction::Reconnect);
    }

    #[test]
    fn reconnect_backs_off_and_resets_after_a_healthy_stream() {
        let mut s = PushScheduler::new(T);
        let mut now = T;
        let mut delays = Vec::new();
        for _ in 0..9 {
            // The fallback sync falls due between attempts now and then.
            if s.next(now) == PushAction::Sync {
                s.synced(now);
            }
            assert_eq!(s.next(now), PushAction::Connect);
            s.closed(now, 0.0);
            let at = s.connect_at.unwrap();
            delays.push(at - now);
            now = at;
        }
        assert_eq!(
            delays,
            [
                2_000, 4_000, 8_000, 16_000, 32_000, 64_000, 120_000, 120_000, 120_000
            ]
        );
        // A short-lived stream does not reset the delays.
        s.opened(now);
        s.synced(now);
        s.closed(now + 10_000, 0.0);
        assert_eq!(s.next(now + 10_000), PushAction::WaitUntil(now + 130_000));
        // A stream that stayed open a minute does.
        let now = now + 130_000;
        s.opened(now);
        s.synced(now);
        s.closed(now + HEALTHY_MS, 0.0);
        assert_eq!(
            s.next(now + HEALTHY_MS),
            PushAction::WaitUntil(now + HEALTHY_MS + 2_000)
        );
    }

    #[test]
    fn jitter_adds_at_most_a_quarter() {
        let mut s = PushScheduler::new(T);
        s.closed(T, 0.999);
        assert_eq!(s.next(T), PushAction::WaitUntil(T + 2_499));
        let mut s = PushScheduler::new(T);
        s.closed(T, 7.0);
        assert_eq!(s.next(T), PushAction::WaitUntil(T + 2_500));
    }

    #[test]
    fn without_a_stream_the_fallback_sync_runs_periodically() {
        let mut s = PushScheduler::new(T);
        s.disable(T);
        assert_eq!(s.next(T), PushAction::WaitUntil(T + FALLBACK_SYNC_MS));
        let later = T + FALLBACK_SYNC_MS;
        assert_eq!(s.next(later), PushAction::Sync);
        s.synced(later);
        assert_eq!(
            s.next(later),
            PushAction::WaitUntil(later + FALLBACK_SYNC_MS)
        );
        // Enabling push connects at once.
        s.enable(later + 1);
        assert_eq!(s.next(later + 1), PushAction::Connect);
    }

    #[test]
    fn a_closed_stream_also_falls_back_to_periodic_sync() {
        let mut s = PushScheduler::new(T);
        s.opened(T);
        s.synced(T);
        s.closed(T + 1_000, 0.0);
        // Reconnect comes first, but the fallback sync is scheduled.
        assert_eq!(s.next(T + 1_000), PushAction::WaitUntil(T + 3_000));
        assert_eq!(s.sync_due, Some(T + 1_000 + FALLBACK_SYNC_MS));
    }

    #[test]
    fn a_due_sync_runs_before_reconnecting() {
        let mut s = PushScheduler::new(T);
        s.opened(T);
        s.changed(T);
        s.closed(T + 10, 0.0);
        assert_eq!(s.next(T + 3_000), PushAction::Sync);
        s.synced(T + 3_000);
        assert_eq!(s.next(T + 3_000), PushAction::Connect);
    }

    const CALENDAR: SyncKinds = SyncKinds {
        mail: false,
        calendar: true,
        contacts: false,
        identities: false,
        auto_replies: false,
        rules: false,
    };
    const CONTACTS: SyncKinds = SyncKinds {
        mail: false,
        calendar: false,
        contacts: true,
        identities: false,
        auto_replies: false,
        rules: false,
    };

    #[test]
    fn a_sync_covers_the_kinds_that_changed_within_the_window() {
        let mut s = PushScheduler::new(T);
        s.opened(T);
        assert_eq!(s.kinds(), SyncKinds::ALL);
        s.synced(T);
        s.changed_kinds(T + 1_000, CALENDAR);
        s.changed_kinds(T + 1_200, CONTACTS);
        assert_eq!(s.next(T + 1_400), PushAction::WaitUntil(T + 1_500));
        assert_eq!(s.next(T + 1_500), PushAction::Sync);
        assert_eq!(s.kinds(), CALENDAR.union(CONTACTS));
        s.synced(T + 1_600);
        // The next change starts afresh.
        s.changed_kinds(T + 2_000, CONTACTS);
        assert_eq!(s.kinds(), CONTACTS);
        // A change that does not say what changed covers everything.
        s.changed(T + 2_100);
        assert_eq!(s.kinds(), SyncKinds::ALL);
    }

    #[test]
    fn an_empty_change_only_counts_as_hearing_from_the_stream() {
        let mut s = PushScheduler::new(T);
        s.opened(T);
        s.synced(T);
        s.changed_kinds(T + 60_000, SyncKinds::default());
        assert_eq!(
            s.next(T + 60_000),
            PushAction::WaitUntil(T + 60_000 + SILENCE_MS)
        );
    }

    #[test]
    fn a_change_joining_a_fallback_sync_does_not_narrow_it() {
        let mut s = PushScheduler::new(T);
        s.opened(T);
        s.synced(T);
        s.closed(T + 1_000, 0.0);
        // Reopened; the catch-up sync covers everything.
        s.opened(T + 3_000);
        s.changed_kinds(T + 3_100, CALENDAR);
        assert_eq!(s.next(T + 3_100), PushAction::Sync);
        assert_eq!(s.kinds(), SyncKinds::ALL);
        s.synced(T + 3_200);
        // A fallback sync is due while closed; a change joins it.
        s.closed(T + 4_000, 0.0);
        s.changed_kinds(T + 4_100, CONTACTS);
        assert_eq!(s.kinds(), SyncKinds::ALL);
        assert_eq!(s.next(T + 4_600), PushAction::Sync);
    }
}
