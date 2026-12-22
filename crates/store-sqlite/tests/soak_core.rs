//! Memory soak of the core and the SQLite store (card perf-11).
//! Opt-in: `cargo test -p nomailer-store-sqlite -- --ignored --nocapture soak_core`.
//! Synthetic data only; the database lives in a temporary directory and no
//! network is used.
//!
//! One loop of `ITERATIONS` rounds drives the core as the app does: an
//! incremental sync with new, changed and removed messages, three message
//! bodies fetched, stored and rendered, two queued flag changes run against
//! a scripted backend, a local search, a folder list and a conversation
//! list. Every `SAMPLE_EVERY` rounds the process's physical footprint (the
//! kernel's `phys_footprint`, as Activity Monitor shows it) and the
//! allocator's bytes in use are sampled. After a warm-up the footprint must
//! level off: see `docs/08-performance.md`, "Memory under repeated use".
//! macOS only (the samplers read Mach counters); elsewhere the test says so
//! and passes.

#![allow(clippy::unwrap_used, unsafe_code)]

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::future::Future;
use std::path::Path;
use std::pin::pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_core::backend::SieveScripts;
use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailAddress, EmailChange, EmailPage, EmailSummary,
    Keyword, MailBackend, MailCapabilities, MailChanges, MailError, MailboxRole, PageRequest,
    RemoteEmailId, RemoteMailbox, RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, RemoteIdentity, RemoteIdentityId,
    WriteCheckpoint, WriteOutcome,
};
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::model::{ListSort, NewAccount, SearchFilters};
use nomailer_core::shell::{Clock, Store};
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_core::{message, queue, search};
use nomailer_store_sqlite::SqliteStore;

/// Rounds of the loop and how often the memory is sampled.
const ITERATIONS: usize = 2000;
const SAMPLE_EVERY: usize = 100;

// ---- the pass rule (the same numbers as docs/08-performance.md) -----------

/// Samples before this index are warm-up: caches fill, the allocator grows
/// to its working size.
const WARM_UP_SAMPLES: usize = 6;
/// The slope of the footprint over the samples after the warm-up, in MiB per
/// 1,000 rounds, must stay under this.
const MAX_SLOPE_MIB_PER_1000: f64 = 0.5;
/// The last sample may exceed the first one after the warm-up by at most
/// this many percent.
const MAX_GROWTH_PERCENT: f64 = 5.0;

// ---- samplers ----------------------------------------------------------------

#[cfg(target_os = "macos")]
mod mac {
    use std::ffi::c_void;

    #[repr(C)]
    #[derive(Default)]
    struct RusageInfoV4 {
        uuid: [u8; 16],
        user_time: u64,
        system_time: u64,
        pkg_idle_wkups: u64,
        interrupt_wkups: u64,
        pageins: u64,
        wired_size: u64,
        resident_size: u64,
        phys_footprint: u64,
        // The rest of `rusage_info_v4`, which this code never reads.
        rest: [u64; 24],
    }

    #[repr(C)]
    #[derive(Default)]
    struct MallocStatistics {
        blocks_in_use: u32,
        size_in_use: usize,
        max_size_in_use: usize,
        size_allocated: usize,
    }

    unsafe extern "C" {
        fn proc_pid_rusage(pid: i32, flavor: i32, buffer: *mut c_void) -> i32;
        fn malloc_zone_statistics(zone: *mut c_void, stats: *mut MallocStatistics);
    }

    /// `phys_footprint` of this process, in bytes.
    pub fn footprint() -> u64 {
        let mut info = RusageInfoV4::default();
        // SAFETY: `info` is at least as large as `rusage_info_v4` (the fields
        // above and `rest` cover its 29 words of 8 bytes plus the uuid) and
        // lives for the call; flavor 4 is RUSAGE_INFO_V4.
        let ok = unsafe {
            proc_pid_rusage(
                i32::try_from(std::process::id()).unwrap(),
                4,
                (&raw mut info).cast(),
            )
        };
        assert_eq!(ok, 0, "proc_pid_rusage failed");
        info.phys_footprint
    }

    /// Bytes the allocator holds in use across all zones.
    pub fn heap_in_use() -> u64 {
        let mut stats = MallocStatistics::default();
        // SAFETY: a null zone asks for the sum over all zones; `stats` is a
        // valid `malloc_statistics_t`.
        unsafe { malloc_zone_statistics(std::ptr::null_mut(), &raw mut stats) };
        stats.size_in_use as u64
    }
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Least-squares slope of `values` against their index, per index step.
fn slope(values: &[f64]) -> f64 {
    let n = values.len() as f64;
    let mean_x = (n - 1.0) / 2.0;
    let mean_y = values.iter().sum::<f64>() / n;
    let num: f64 = values
        .iter()
        .enumerate()
        .map(|(i, y)| (i as f64 - mean_x) * (y - mean_y))
        .sum();
    let den: f64 = (0..values.len()).map(|i| (i as f64 - mean_x).powi(2)).sum();
    num / den
}

// ---- the scripted backend ------------------------------------------------------

fn now<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the scripted backend never waits"),
    }
}

struct FixedClock;

impl Clock for FixedClock {
    fn now_unix_millis(&self) -> i64 {
        1_800_000_000_000
    }
    async fn sleep(&self, _: Duration) {}
}

fn mailbox(id: &str, role: Option<MailboxRole>) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: id.into(),
        parent: None,
        role,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
    }
}

const WORDS: [&str; 7] = [
    "invoice", "meeting", "report", "lunch", "update", "review", "plan",
];

fn email(n: usize, seen: bool, flagged: bool) -> EmailSummary {
    let mut keywords = BTreeSet::new();
    if seen {
        keywords.insert(Keyword::new(Keyword::SEEN));
    }
    if flagged {
        keywords.insert(Keyword::new(Keyword::FLAGGED));
    }
    let boxes = ["inbox", "projects", "archive"];
    EmailSummary {
        importance: Default::default(),
        cc: Vec::new(),
        id: RemoteEmailId(format!("e{n}")),
        mailboxes: vec![RemoteMailboxId(boxes[n % 3].into())],
        message_id: Some(format!("m{n}@example.test")),
        thread_id: None,
        references: if n >= 3 && n.is_multiple_of(4) {
            vec![format!("m{}@example.test", n - 3)]
        } else {
            Vec::new()
        },
        subject: Some(format!("{} {n}", WORDS[n % 7])),
        from: vec![EmailAddress {
            name: Some(format!("Sender {}", n % 40)),
            email: format!("sender{}@example.test", n % 40),
        }],
        to: vec![EmailAddress {
            name: None,
            email: "alice@example.test".into(),
        }],
        received_at: Some(1_700_000_000 + i64::try_from(n).unwrap() * 60),
        keywords,
        size: 20_000,
        preview: Some(format!("The {} is on the usual page", WORDS[n % 7])),
        has_attachment: false,
    }
}

/// An HTML message of about 20 KB with a picture and a table, different for
/// each `n`.
fn raw(n: usize) -> Vec<u8> {
    let mut body = String::new();
    for p in 0..60 {
        body.push_str(&format!(
            "<p style=\"color:#333\">Paragraph {p} of message {n}: the {} is on the \
             <a href=\"https://example.test/{p}\">usual page</a>.</p>\r\n",
            WORDS[(n + p) % 7]
        ));
    }
    format!(
        "From: Sender <sender{}@example.test>\r\nTo: alice@example.test\r\n\
         Subject: {} {n}\r\nDate: Tue, 14 Nov 2023 12:00:00 +0000\r\n\
         Message-ID: <m{n}@example.test>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n\
         <html><head><style>p {{ margin: 0 }}</style></head><body>{body}\
         <img src=\"https://images.example.test/{n}.png\" alt=\"remote\">\
         <table><tr><td>cell {n}</td></tr></table></body></html>\r\n",
        n % 40,
        WORDS[n % 7]
    )
    .into_bytes()
}

/// A server in memory: the messages, and the change set for the next sync.
struct Server {
    caps: MailCapabilities,
    emails: HashMap<RemoteEmailId, EmailSummary>,
    next_change: VecDeque<Changes>,
    state: usize,
}

impl MailBackend for Server {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }
    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(vec![
            mailbox("inbox", Some(MailboxRole::Inbox)),
            mailbox("projects", None),
            mailbox("archive", Some(MailboxRole::Archive)),
        ])
    }
    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        let mut emails: Vec<_> = self
            .emails
            .values()
            .filter(|e| e.mailboxes.contains(mailbox))
            .cloned()
            .collect();
        emails.sort_by_key(|e| std::cmp::Reverse(e.received_at));
        emails.truncate(page.limit as usize);
        Ok(EmailPage {
            emails,
            next: None,
            total: None,
        })
    }
    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Ok(ids
            .iter()
            .filter_map(|id| self.emails.get(id).cloned())
            .collect())
    }
    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        let n: usize = id.0.trim_start_matches('e').parse().unwrap();
        Ok(raw(n))
    }
    async fn current_state(&mut self, _: &SyncScope) -> Result<SyncToken, MailError> {
        Ok(SyncToken(format!("s{}", self.state)))
    }
    async fn changes(&mut self, _: &SyncScope, _: &SyncToken) -> Result<ChangesOutcome, MailError> {
        Ok(ChangesOutcome::Changes(
            self.next_change
                .pop_front()
                .ok_or(MailError::Protocol("no scripted changes".into()))?,
        ))
    }
}

impl MailChanges for Server {
    async fn change_email(
        &mut self,
        id: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        if let (Some(e), EmailChange::Keyword { keyword, set }) = (self.emails.get_mut(id), change)
        {
            if *set {
                e.keywords.insert(keyword.clone());
            } else {
                e.keywords.remove(keyword);
            }
        }
        Ok(())
    }
}

impl MailSubmission for Server {
    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        Ok(vec![RemoteIdentity {
            id: RemoteIdentityId("i1".into()),
            name: None,
            email: "alice@example.test".into(),
            text_signature: String::new(),
            html_signature: String::new(),
        }])
    }
    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        Ok(WriteCheckpoint("c".into()))
    }
    async fn save_draft(
        &mut self,
        _: &OutgoingMessage,
        _: &Folders,
        _: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        Err(MailError::Unsupported("soak"))
    }
    async fn send(
        &mut self,
        _: &OutgoingMessage,
        _: &Folders,
        _: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        Err(MailError::Unsupported("soak"))
    }
    async fn discard_draft(&mut self, _: &str, _: Earlier<'_>) -> Result<(), MailError> {
        Ok(())
    }
}

impl AutoReplies for Server {
    fn auto_replies_supported(&self) -> bool {
        false
    }
    async fn get_auto_replies(&mut self) -> Result<AutoReplySettings, MailError> {
        Err(MailError::Unsupported("soak"))
    }
    async fn set_auto_replies(&mut self, _: &AutoReplySettings) -> Result<(), MailError> {
        Err(MailError::Unsupported("soak"))
    }
}

impl SieveScripts for Server {}

fn caps() -> MailCapabilities {
    MailCapabilities {
        mailboxes: true,
        email_in_several_mailboxes: true,
        sync_scope: SyncScopeKind::Account,
        change_tracking: ChangeTracking::Exact,
        custom_keywords: true,
        stable_mailbox_ids: true,
        server_preview: true,
        server_threads: false,
        server_search: false,
        list_by_date: false,
        list_ids: false,
    }
}

// ---- the loop ------------------------------------------------------------------

struct Sample {
    round: usize,
    footprint: f64,
    heap: f64,
}

fn run(dir: &Path) -> Vec<Sample> {
    let store = SqliteStore::open(&dir.join("soak.sqlite3")).unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "alice@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    let mut server = Server {
        caps: caps(),
        emails: (0..600)
            .map(|n| (RemoteEmailId(format!("e{n}")), email(n, n % 3 != 0, false)))
            .collect(),
        next_change: VecDeque::new(),
        state: 1,
    };
    now(sync_account(&mut server, &store, account)).unwrap();
    let clock = FixedClock;
    let mut next_id = 600;
    let mut samples = Vec::new();
    for round in 0..=ITERATIONS {
        if round % SAMPLE_EVERY == 0 {
            #[cfg(target_os = "macos")]
            samples.push(Sample {
                round,
                footprint: mib(mac::footprint()),
                heap: mib(mac::heap_in_use()),
            });
            println!(
                "SOAK core round {round}: footprint {:.1} MiB, heap in use {:.1} MiB",
                samples.last().map_or(0.0, |s| s.footprint),
                samples.last().map_or(0.0, |s| s.heap)
            );
        }
        if round == ITERATIONS {
            break;
        }
        // New, changed and removed messages, then a sync.
        let created: Vec<_> = (0..5).map(|k| next_id + k).collect();
        next_id += 5;
        let mut updated = Vec::new();
        let mut removed = Vec::new();
        for n in &created {
            server
                .emails
                .insert(RemoteEmailId(format!("e{n}")), email(*n, false, false));
        }
        for k in 0..5 {
            let n = (round * 7 + k * 13) % next_id;
            // (messages already removed are skipped below)
            let id = RemoteEmailId(format!("e{n}"));
            if let Some(e) = server.emails.get_mut(&id) {
                if e.keywords.contains(&Keyword::new(Keyword::SEEN)) {
                    e.keywords.remove(&Keyword::new(Keyword::SEEN));
                } else {
                    e.keywords.insert(Keyword::new(Keyword::SEEN));
                }
                updated.push(id);
            }
        }
        // The oldest five go, so the mailbox stays at 600 messages and
        // growth of the data is not mistaken for growth of the process.
        for k in 0..5 {
            let n = round * 5 + k;
            let id = RemoteEmailId(format!("e{n}"));
            if server.emails.remove(&id).is_some() {
                removed.push(id);
            }
        }
        server.state += 1;
        server.next_change.push_back(Changes {
            created: created
                .iter()
                .map(|n| RemoteEmailId(format!("e{n}")))
                .collect(),
            updated,
            removed: Removed::Listed(removed),
            new_state: SyncToken(format!("s{}", server.state)),
        });
        now(sync_account(&mut server, &store, account)).unwrap();

        let mailboxes = store.mailboxes(account).unwrap();
        let inbox = mailboxes
            .iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .unwrap();
        // Lists the UI asks for.
        for m in &mailboxes {
            let rows = store.conversations_in_mailbox(m.id, 0, 100).unwrap();
            assert!(!rows.is_empty());
        }
        let rows = store
            .emails_in_mailbox(inbox.id, ListSort::default(), 0, 50)
            .unwrap();
        // Open three bodies: fetch, store, render.
        for row in rows.iter().skip(round % 20).take(3) {
            let bytes = now(raw_message(&mut server, &store, row.id, 0)).unwrap();
            let rendered = message::render_with(&bytes, false);
            assert!(rendered.html.is_some());
        }
        // Two queued changes, run against the server.
        for row in rows.iter().skip(round % 10).take(2) {
            queue::set_keyword(&store, &clock, row.id, Keyword::FLAGGED, round % 2 == 0).unwrap();
        }
        now(queue::run_due(&mut server, &store, &clock, account)).unwrap();
        // Local search.
        let word = WORDS[round % 7];
        let found = search::local(&store, account, word, &SearchFilters::default()).unwrap();
        assert!(!found.is_empty());
    }
    samples
}

#[test]
#[ignore = "memory soak; opt-in, see docs/08-performance.md"]
fn soak_core() {
    if !cfg!(target_os = "macos") {
        println!("SOAK core: skipped (macOS only)");
        return;
    }
    let dir = std::env::temp_dir().join(format!("nomailer-soak-core-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let samples = run(&dir);
    let _ = std::fs::remove_dir_all(&dir);

    let footprints: Vec<f64> = samples.iter().map(|s| s.footprint).collect();
    let heaps: Vec<f64> = samples.iter().map(|s| s.heap).collect();
    let after = &footprints[WARM_UP_SAMPLES..];
    let per_1000 = |v: &[f64]| slope(v) * 1000.0 / SAMPLE_EVERY as f64;
    let growth = (footprints.last().unwrap() / after[0] - 1.0) * 100.0;
    println!(
        "SOAK core: start {:.1} MiB; after warm-up (round {}) {:.1}; end (round {}) {:.1}; \
         slope after warm-up {:.2} MiB per 1000 rounds; growth {:.1} %",
        footprints[0],
        samples[WARM_UP_SAMPLES].round,
        after[0],
        samples.last().unwrap().round,
        footprints.last().unwrap(),
        per_1000(after),
        growth
    );
    println!(
        "SOAK core heap in use: start {:.1} MiB; after warm-up {:.1}; end {:.1}; slope {:.2} MiB per 1000 rounds",
        heaps[0],
        heaps[WARM_UP_SAMPLES],
        heaps.last().unwrap(),
        per_1000(&heaps[WARM_UP_SAMPLES..])
    );
    assert!(
        per_1000(after) <= MAX_SLOPE_MIB_PER_1000,
        "the footprint keeps growing: {:.2} MiB per 1000 rounds (limit {MAX_SLOPE_MIB_PER_1000})",
        per_1000(after)
    );
    assert!(
        growth <= MAX_GROWTH_PERCENT,
        "the footprint grew {growth:.1} % after the warm-up (limit {MAX_GROWTH_PERCENT} %)"
    );
}
