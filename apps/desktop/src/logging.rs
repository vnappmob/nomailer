//! The shell's `Log`: a rotating text file in the data directory.
//!
//! Every line goes through the core's `Redactor` before it is written, and
//! lines read back for a problem report are redacted again with whatever
//! the redactor has learned since (see "P2: logs and problem reports").
//! Logging never fails the caller: a log that cannot be written is dropped.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock, RwLock};

use nomailer_core::model::Account;
use nomailer_core::redact::{Redactor, is_line_break};
use nomailer_core::shell::{Clock, Level, Log};

use crate::platform::SystemClock;

/// The current log file; older ones are `nomailer.log.1`, `.2`, …
const FILE_NAME: &str = "nomailer.log";
/// Size at which the current file is rotated.
const MAX_BYTES: u64 = 256 * 1024;
/// Files kept, the current one included, so the log never exceeds
/// `MAX_BYTES * KEEP_FILES` (plus one line).
const KEEP_FILES: usize = 3;
/// Longest line kept; the rest is cut so one error cannot fill the log.
const MAX_LINE_CHARS: usize = 400;

struct Inner {
    file: Option<File>,
    size: u64,
}

pub struct FileLog {
    dir: PathBuf,
    max_bytes: u64,
    keep: usize,
    inner: Mutex<Inner>,
    redactor: RwLock<Redactor>,
}

impl FileLog {
    pub fn open(dir: &Path) -> Self {
        Self::with_limits(dir, MAX_BYTES, KEEP_FILES)
    }

    pub fn with_limits(dir: &Path, max_bytes: u64, keep: usize) -> Self {
        let path = dir.join(FILE_NAME);
        let size = std::fs::metadata(&path).map_or(0, |m| m.len());
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .ok();
        Self {
            dir: dir.to_owned(),
            max_bytes,
            keep: keep.max(1),
            inner: Mutex::new(Inner { file, size }),
            redactor: RwLock::new(Redactor::new()),
        }
    }

    /// Teaches the redactor an account's user name and server, so they are
    /// removed from every line wherever they appear.
    pub fn learn_account(&self, account: &Account) {
        if let Ok(mut r) = self.redactor.write() {
            r.learn_address(&account.username);
            r.learn_url(&account.session_url);
            r.learn(&account.name);
            // An IMAP account's address also names the SMTP server and the
            // sending address.
            if let Ok(imap) = nomailer_backend_imap::AccountAddress::parse(&account.session_url) {
                r.learn(&imap.smtp.host);
                r.learn_address(&imap.address);
            }
            // So does a POP3 account's.
            if let Ok(pop) = nomailer_backend_pop3::Pop3Address::parse(&account.session_url) {
                r.learn(&pop.smtp.host);
                r.learn_address(&pop.address);
            }
            // A DAV account's homes name its servers and, in their paths,
            // the user, often percent-encoded (card p5-15).
            if let Some(dav) = nomailer_backend_dav::DavAddress::parse(&account.session_url) {
                r.learn_address(&dav.address);
                for home in dav.cal.iter().chain(dav.card.iter()) {
                    r.learn(home.hostname());
                    for segment in home.path().split('/').filter(|s| s.contains('%')) {
                        r.learn(segment);
                        r.learn(&nomailer_backend_dav::url::decoded(segment));
                    }
                }
                for name in [&dav.address, &account.username] {
                    r.learn(&nomailer_backend_dav::url::encode_component(name));
                }
            }
        }
    }

    /// Teaches the redactor a calendar subscription's address, a secret
    /// (card l-01, D59): the whole of it, and each part of its path and
    /// query, so a fragment quoted on its own is removed too.
    pub fn learn_subscription(&self, url: &str) {
        if let Ok(mut r) = self.redactor.write() {
            learn_secret_url(&mut r, url);
        }
    }

    /// Teaches the redactor what the user typed before an account exists.
    pub fn learn_login(&self, username: &str, server: &str) {
        if let Ok(mut r) = self.redactor.write() {
            r.learn_address(username);
            r.learn_url(server);
        }
    }

    /// A copy of the redactor, for the problem report.
    pub fn redactor(&self) -> Redactor {
        self.redactor.read().map(|r| r.clone()).unwrap_or_default()
    }

    fn path(&self, n: usize) -> PathBuf {
        if n == 0 {
            self.dir.join(FILE_NAME)
        } else {
            self.dir.join(format!("{FILE_NAME}.{n}"))
        }
    }

    fn rotate(&self, inner: &mut Inner) {
        inner.file = None;
        // Dropping the oldest and shifting the rest; failures leave the
        // older file in place, which only means a longer log.
        let _ = std::fs::remove_file(self.path(self.keep - 1));
        for n in (0..self.keep - 1).rev() {
            let _ = std::fs::rename(self.path(n), self.path(n + 1));
        }
        inner.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.path(0))
            .ok();
        inner.size = 0;
    }

    fn write_line(&self, line: &str) {
        let Ok(mut inner) = self.inner.lock() else {
            return;
        };
        if inner.size >= self.max_bytes {
            self.rotate(&mut inner);
        }
        let bytes = line.len() as u64 + 1;
        if let Some(file) = inner.file.as_mut()
            && writeln!(file, "{line}").is_ok()
        {
            inner.size += bytes;
        }
    }

    /// The last `count` lines, oldest first, redacted again.
    pub fn recent_lines(&self, count: usize) -> Vec<String> {
        let redactor = self.redactor();
        let mut lines: Vec<String> = Vec::new();
        for n in (0..self.keep).rev() {
            if let Ok(text) = std::fs::read_to_string(self.path(n)) {
                lines.extend(text.lines().map(|l| redactor.redact(l)));
            }
        }
        let skip = lines.len().saturating_sub(count);
        lines.split_off(skip)
    }
}

impl Log for FileLog {
    fn log(&self, level: Level, target: &str, message: &str) {
        let redacted = self.redactor().redact(message);
        // Line breaks would let one message pose as several lines, and
        // bidirectional controls would let it read differently.
        let flat: String = redacted
            .chars()
            .map(|c| if is_line_break(c) { ' ' } else { c })
            .take(MAX_LINE_CHARS)
            .collect();
        let target: String = target.chars().filter(char::is_ascii_alphanumeric).collect();
        let stamp = iso_utc(SystemClock.now_unix_millis());
        self.write_line(&format!("{stamp} {} {target} {flat}", level.label()));
    }
}

pub use nomailer_core::report::iso_utc;

/// Most characters of a UI error line the shell looks at; the log cuts the
/// redacted line at `MAX_LINE_CHARS` afterwards, so this only bounds the
/// work a page can ask for (card p2-41).
const MAX_UI_INPUT_CHARS: usize = 2_000;

/// Writes one line a page reported about an uncaught error, at `Error`
/// level with target `ui`. The page's text is untrusted: it is cut, then
/// redacted and flattened like every other line.
pub fn write_ui_error(log: &FileLog, line: &str) {
    let line: String = line.chars().take(MAX_UI_INPUT_CHARS).collect();
    log.log(Level::Error, "ui", &line);
}

/// Lines a page may write through `log_ui_error` in one minute, all windows
/// together (sec-05 P4). The page limits itself to 20 lines a minute per
/// window, but the command must not depend on the page: one that is
/// compromised could otherwise roll the whole log with its own lines.
const UI_ERRORS_PER_MINUTE: u32 = 60;

/// A token bucket: `capacity` tokens, refilled evenly over `per_ms`.
struct TokenBucket {
    capacity: u32,
    per_ms: i64,
    /// Tokens held, in thousandths of a token.
    milli_tokens: i64,
    last_ms: Option<i64>,
}

impl TokenBucket {
    fn new(capacity: u32, per_ms: i64) -> Self {
        Self {
            capacity,
            per_ms,
            milli_tokens: i64::from(capacity) * 1000,
            last_ms: None,
        }
    }

    /// Takes one token if there is one. A clock that went backwards adds
    /// nothing.
    fn allow(&mut self, now_ms: i64) -> bool {
        let full = i64::from(self.capacity) * 1000;
        if let Some(last) = self.last_ms {
            // Saturating, and capped at one full refill: a wild clock must
            // neither overflow nor refill more than the capacity.
            let elapsed = now_ms.saturating_sub(last).clamp(0, self.per_ms);
            self.milli_tokens = (self.milli_tokens
                + elapsed * i64::from(self.capacity) * 1000 / self.per_ms)
                .min(full);
        }
        // Keep the latest time seen, so a clock that goes back and returns
        // does not refill the bucket.
        self.last_ms = Some(self.last_ms.map_or(now_ms, |l| l.max(now_ms)));
        if self.milli_tokens >= 1000 {
            self.milli_tokens -= 1000;
            true
        } else {
            false
        }
    }
}

static UI_ERROR_BUCKET: Mutex<Option<TokenBucket>> = Mutex::new(None);

/// `write_ui_error` behind the process-wide limit. Returns whether the line
/// was written; a line over the limit is dropped without a trace.
pub fn write_ui_error_limited(log: &FileLog, line: &str) -> bool {
    let now = SystemClock.now_unix_millis();
    let allowed = UI_ERROR_BUCKET
        .lock()
        .map(|mut bucket| {
            bucket
                .get_or_insert_with(|| TokenBucket::new(UI_ERRORS_PER_MINUTE, 60_000))
                .allow(now)
        })
        // A poisoned lock must not turn the limit off.
        .unwrap_or(false);
    if allowed {
        write_ui_error(log, line);
    }
    allowed
}

/// Targets of libraries that log raw protocol traffic. `async-imap` 0.12.0
/// records every command (the `LOGIN` password included) and every response
/// (message content included) at `trace`. They are capped at `warn` whatever
/// level is configured (invariant 8).
const RAW_TRAFFIC_TARGETS: [&str; 2] = ["async_imap", "imap_proto"];

/// The most verbose level `target` may log at, given the configured level.
fn level_cap(target: &str, configured: log::LevelFilter) -> log::LevelFilter {
    let raw = RAW_TRAFFIC_TARGETS.iter().any(|t| {
        target == *t
            || target
                .strip_prefix(t)
                .is_some_and(|rest| rest.starts_with("::"))
    });
    if raw {
        configured.min(log::LevelFilter::Warn)
    } else {
        configured
    }
}

type Sink = Box<dyn Fn(Level, &str, &str) + Send + Sync>;

/// Receives records from libraries that use the `log` facade and writes the
/// allowed ones to the shell's log. The per-target cap lives here, not in
/// the global maximum level, so no configuration can lift it.
pub struct LogBridge {
    configured: log::LevelFilter,
    sink: Sink,
}

impl LogBridge {
    pub fn new(
        configured: log::LevelFilter,
        sink: impl Fn(Level, &str, &str) + Send + Sync + 'static,
    ) -> Self {
        Self {
            configured,
            sink: Box::new(sink),
        }
    }
}

impl log::Log for LogBridge {
    fn enabled(&self, metadata: &log::Metadata) -> bool {
        metadata.level() <= level_cap(metadata.target(), self.configured)
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let level = match record.level() {
            log::Level::Error => Level::Error,
            log::Level::Warn => Level::Warn,
            _ => Level::Info,
        };
        (self.sink)(level, record.target(), &record.args().to_string());
    }

    fn flush(&self) {}
}

/// Level for library logs from `NOMAILER_LOG` (`error`, `warn`, `info`,
/// `debug`, `trace`, `off`); `warn` when unset or not understood.
fn configured_level() -> log::LevelFilter {
    std::env::var("NOMAILER_LOG")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(log::LevelFilter::Warn)
}

static LOG: OnceLock<FileLog> = OnceLock::new();

/// Starts the process-wide log in `dir` and routes panics into it.
pub fn init(dir: &Path) {
    if LOG.set(FileLog::open(dir)).is_err() {
        return;
    }
    let configured = configured_level();
    // Fails only when another logger is already installed; then ours is not
    // used and nothing reaches this log.
    if log::set_logger(Box::leak(Box::new(LogBridge::new(configured, log)))).is_ok() {
        log::set_max_level(configured);
    }
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        // The payload can hold any text; the log redacts it.
        let message = match info.payload().downcast_ref::<&str>() {
            Some(s) => (*s).to_owned(),
            None => info
                .payload()
                .downcast_ref::<String>()
                .cloned()
                .unwrap_or_default(),
        };
        let place = info
            .location()
            .map_or_else(String::new, |l| format!(" at {}:{}", l.file(), l.line()));
        log(Level::Error, "panic", &format!("{message}{place}"));
        previous(info);
    }));
}

pub fn get() -> Option<&'static FileLog> {
    LOG.get()
}

/// Writes a line to the process-wide log, if it is running.
pub fn log(level: Level, target: &str, message: &str) {
    if let Some(l) = LOG.get() {
        l.log(level, target, message);
    }
}

/// Detail such as timings, written only when `NOMAILER_LOG` is `debug` or
/// more verbose. The core's levels stop at `info`, so the line is marked as
/// that.
pub fn debug(target: &str, message: &str) {
    if log::max_level() >= log::LevelFilter::Debug {
        log(Level::Info, target, message);
    }
}

pub fn info(target: &str, message: &str) {
    log(Level::Info, target, message);
}

pub fn warn(target: &str, message: &str) {
    log(Level::Warn, target, message);
}

pub fn error(target: &str, message: &str) {
    log(Level::Error, target, message);
}

pub fn learn_account(account: &Account) {
    if let Some(l) = LOG.get() {
        l.learn_account(account);
    }
}

pub fn learn_login(username: &str, server: &str) {
    if let Some(l) = LOG.get() {
        l.learn_login(username, server);
    }
}

/// See [`FileLog::learn_subscription`].
pub fn learn_subscription(url: &str) {
    if let Some(l) = LOG.get() {
        l.learn_subscription(url);
    }
}

/// Teaches `redactor` a secret address: whole, without its scheme, its
/// host, its path and query together and apart, and each part of them that
/// looks like a token (with a digit, or long). Plain words such as
/// `calendar` or `basic.ics` are not learned on their own, so log lines that
/// merely contain them keep their meaning.
pub fn learn_secret_url(redactor: &mut Redactor, url: &str) {
    let url = url.trim();
    redactor.learn(url);
    redactor.learn_url(url);
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    redactor.learn(rest);
    let tail = rest.find(['/', '?', '#']).map_or("", |i| &rest[i..]);
    redactor.learn(tail);
    let (path, query) = tail.split_once('?').unwrap_or((tail, ""));
    redactor.learn(path);
    redactor.learn(query);
    for part in tail.split(['/', '?', '&', '=', '#', ';']) {
        if looks_like_token(part) {
            redactor.learn(part);
        }
    }
}

fn looks_like_token(part: &str) -> bool {
    let len = part.chars().count();
    len >= 16 || (len >= 6 && part.chars().any(|c| c.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dir(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("nomailer-log-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    #[test]
    fn ui_errors_are_logged_redacted_and_cut() {
        let d = dir("ui-error");
        let log = FileLog::open(&d);
        write_ui_error(
            &log,
            "error: TypeError: bad at https://mail.example.test/a?x=1 for bob@example.test",
        );
        write_ui_error(&log, &format!("error: {}", "y".repeat(50_000)));
        let lines = log.recent_lines(10);
        assert_eq!(lines.len(), 2);
        assert!(
            lines[0].contains(" ERROR ui error: TypeError: bad at"),
            "{}",
            lines[0]
        );
        for needle in ["bob", "example", "https", "x=1"] {
            assert!(!lines[0].contains(needle), "{needle} in {}", lines[0]);
        }
        // Timestamp, level and target are added after the cut message.
        assert!(lines[1].len() < 460, "{}", lines[1].len());
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn the_token_bucket_allows_a_burst_then_refills() {
        // sec-05 P4.
        let mut b = TokenBucket::new(60, 60_000);
        let t0 = 1_000_000;
        assert!((0..60).all(|_| b.allow(t0)));
        assert!(!b.allow(t0));
        assert!(!b.allow(t0 + 500));
        // One token a second.
        assert!(b.allow(t0 + 1_000));
        assert!(!b.allow(t0 + 1_000));
        // Never more than the capacity after a long pause.
        let later = t0 + 3_600_000;
        assert!((0..60).all(|_| b.allow(later)));
        assert!(!b.allow(later));
        // A clock that goes back adds nothing.
        assert!(!b.allow(later - 10_000));
    }

    #[test]
    fn qa_a_clock_that_goes_back_and_returns_adds_nothing() {
        let mut b = TokenBucket::new(60, 60_000);
        let t0 = 5_000_000;
        assert!((0..60).all(|_| b.allow(t0)));
        assert!(!b.allow(t0 - 10_000));
        // Back at t0: no time has passed since the bucket was emptied.
        assert!(!b.allow(t0));
        // A jump far ahead must not overflow.
        assert!(b.allow(i64::MAX / 2));
    }

    #[test]
    fn the_command_path_drops_lines_over_the_limit() {
        let d = dir("ui-limit");
        let log = FileLog::open(&d);
        let written = (0..200)
            .filter(|n| write_ui_error_limited(&log, &format!("error: n{n}")))
            .count();
        // The bucket is process-wide and other tests may have used it, so
        // check the bound, not an exact count.
        assert!(written <= 61, "{written}");
        assert!(log.recent_lines(500).len() <= 61);
        let _ = std::fs::remove_dir_all(&d);
    }

    #[test]
    fn formats_utc_timestamps() {
        assert_eq!(iso_utc(0), "1970-01-01T00:00:00.000Z");
        assert_eq!(iso_utc(1_700_000_000_123), "2023-11-14T22:13:20.123Z");
        assert_eq!(iso_utc(951_782_400_000), "2000-02-29T00:00:00.000Z");
    }

    #[test]
    fn lines_are_redacted_flattened_and_capped() {
        let d = dir("redact");
        let log = FileLog::open(&d);
        log.learn_login("alice@example.test", "https://mail.example.test/jmap");
        log.log(
            Level::Warn,
            "sync",
            "failed for alice@example.test at mail.example.test\nsecond line password=hunter2",
        );
        log.log(Level::Info, "sync", &"x".repeat(5000));
        let lines = log.recent_lines(10);
        assert_eq!(lines.len(), 2);
        for needle in ["alice", "example", "hunter2", "mail."] {
            assert!(!lines[0].contains(needle), "{needle}: {}", lines[0]);
        }
        assert!(lines[0].contains("WARN sync failed for"));
        assert!(lines[1].chars().count() < 450);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_dav_account_is_redacted_also_percent_encoded() {
        let d = dir("dav");
        let log = FileLog::open(&d);
        let dav = nomailer_backend_dav::DavAddress {
            cal: nomailer_backend_dav::url::Url::parse(
                "https://dav.example.test/dav/cal/alice%40example.test/",
            )
            .ok(),
            card: None,
            address: "alice@example.test".into(),
            via: nomailer_backend_dav::Via::Srv,
            scheduling: nomailer_backend_dav::Scheduling::Unknown,
            create_cal: None,
            create_card: None,
        };
        log.learn_account(&Account {
            id: nomailer_core::model::AccountId(1),
            name: "Calendars and contacts".into(),
            session_url: dav.session_url(),
            username: "alice@example.test".into(),
            mail_state: None,
            parent: None,
            remote_account: None,
            owner_email: None,
            colour: None,
            paired_with: None,
            paired_secret: false,
            in_pane: true,
        });
        log.log(
            Level::Warn,
            "sync",
            "PROPFIND /dav/cal/alice%40example.test/ at dav.example.test refused",
        );
        let line = &log.recent_lines(1)[0];
        for needle in ["alice", "example", "dav.example"] {
            assert!(!line.contains(needle), "{needle}: {line}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn a_pop3_account_teaches_its_smtp_server_and_sending_address() {
        // An IMAP account's SMTP server and sending address are learned at
        // start; a POP3 account's must be too (sec-02).
        let d = dir("pop3");
        let log = FileLog::open(&d);
        log.learn_account(&Account {
            id: nomailer_core::model::AccountId(1),
            name: "Shop".into(),
            session_url: "pop3s://pop.example.test:995/?smtp=submissions://smtphost:465\
                          &address=pop-sender%40example.test&leave=forever"
                .into(),
            username: "u12345".into(),
            mail_state: None,
            parent: None,
            remote_account: None,
            owner_email: None,
            colour: None,
            paired_with: None,
            paired_secret: false,
            in_pane: true,
        });
        log.log(
            Level::Warn,
            "send",
            "smtphost answered 550: sender pop-sender not allowed",
        );
        let line = &log.recent_lines(1)[0];
        for needle in ["smtphost", "pop-sender"] {
            assert!(!line.contains(needle), "{needle}: {line}");
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn unicode_line_breaks_and_bidi_controls_cannot_forge_lines() {
        // `char::is_control` misses U+2028, U+2029 and the bidirectional
        // controls, which can show one line as two or reorder it (sec-02).
        let d = dir("forge");
        let log = FileLog::open(&d);
        write_ui_error(
            &log,
            "error: x\u{2028}2026-01-01T00:00:00.000Z INFO sync ok\u{2029}\u{202e}kO\u{2066}",
        );
        let line = &log.recent_lines(1)[0];
        for c in ['\u{2028}', '\u{2029}', '\u{202e}', '\u{2066}'] {
            assert!(!line.contains(c), "{:?} in {line:?}", c);
        }
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn the_file_is_rotated_and_old_files_are_dropped() {
        let d = dir("rotate");
        let log = FileLog::with_limits(&d, 200, 3);
        for i in 0..60 {
            log.log(Level::Info, "queue", &format!("line number {i:03}"));
        }
        let names: Vec<String> = std::fs::read_dir(&d)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names.len(), 3, "{names:?}");
        for n in 0..3 {
            let size = std::fs::metadata(log.path(n)).unwrap().len();
            // A file is rotated once it reaches the limit, so it can pass it
            // by at most one line.
            assert!(size < 200 + 80, "file {n} has {size} bytes");
        }
        let lines = log.recent_lines(1000);
        assert!(lines.last().unwrap().ends_with("line number 059"));
        assert!(!lines.iter().any(|l| l.ends_with("line number 000")));
        // Oldest first, no gaps inside what is kept.
        let numbers: Vec<u32> = lines
            .iter()
            .map(|l| l.rsplit(' ').next().unwrap().parse().unwrap())
            .collect();
        assert!(numbers.windows(2).all(|w| w[1] == w[0] + 1), "{numbers:?}");
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn an_existing_file_is_continued() {
        let d = dir("reopen");
        FileLog::open(&d).log(Level::Info, "app", "first run");
        let log = FileLog::open(&d);
        log.log(Level::Info, "app", "second run");
        assert_eq!(log.recent_lines(10).len(), 2);
        std::fs::remove_dir_all(&d).unwrap();
    }

    #[test]
    fn raw_traffic_targets_never_log_below_warn() {
        use log::{Level as L, LevelFilter as F, Log as _, Record};
        use std::sync::{Arc, Mutex};

        for configured in [F::Off, F::Error, F::Warn, F::Info, F::Debug, F::Trace] {
            let seen: Arc<Mutex<Vec<(String, log::Level)>>> = Arc::default();
            let sink = Arc::clone(&seen);
            let bridge = LogBridge::new(configured, move |level, target, _| {
                if let Ok(mut v) = sink.lock() {
                    v.push((
                        target.to_owned(),
                        match level {
                            Level::Error => L::Error,
                            Level::Warn => L::Warn,
                            Level::Info => L::Info,
                        },
                    ));
                }
            });
            for target in [
                "async_imap",
                "async_imap::imap_stream",
                "async_imap::client",
                "imap_proto",
                "imap_proto::parser::rfc3501",
            ] {
                for level in [L::Error, L::Warn, L::Info, L::Debug, L::Trace] {
                    let meta = log::Metadata::builder().level(level).target(target).build();
                    let allowed = level <= L::Warn && level <= configured;
                    assert_eq!(
                        bridge.enabled(&meta),
                        allowed,
                        "{target} {level} {configured}"
                    );
                    bridge.log(
                        &Record::builder()
                            .metadata(meta)
                            .args(format_args!("LOGIN \"user\" \"secret\""))
                            .build(),
                    );
                }
            }
            for (_, level) in seen.lock().unwrap().iter() {
                assert!(*level <= L::Warn, "{configured}");
            }
        }
    }

    #[test]
    fn other_targets_follow_the_configured_level() {
        use log::{LevelFilter as F, Log as _};
        let bridge = LogBridge::new(F::Info, |_, _, _| {});
        let at = |level, target: &str| {
            bridge.enabled(&log::Metadata::builder().level(level).target(target).build())
        };
        assert!(at(log::Level::Info, "nomailer_desktop::sync"));
        assert!(!at(log::Level::Debug, "nomailer_desktop::sync"));
        // A look-alike prefix is not a raw-traffic target.
        assert!(at(log::Level::Info, "async_imap_extras"));
    }
}
