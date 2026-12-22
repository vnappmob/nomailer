//! Performance check on a 50,000-message mailbox (P1 exit criterion; the
//! targets are in docs/01-vision-and-scope.md).
//! Opt-in: `cargo test -p nomailer-store-sqlite --release -- --ignored --nocapture perf_50k`.
//! Synthetic data only; the databases live in a temporary directory.
//!
//! Two mailboxes are built: 50,000 messages spread over five folders (60% in
//! the Inbox), and 50,000 messages in a single folder, the worst case for a
//! folder's list. Each step measures what the store and the core do for one
//! user action, with the page sizes the UI asks for (`PAGE` in
//! `ui/src/App.svelte`, `LOCAL_LIMIT` in the core's search). The time the
//! webview needs to paint is measured separately, in the UI's end-to-end
//! tests (`ui/e2e/large-folder.spec.ts`).
//!
//! With `NOMAILER_PERF_KEEP=<dir>` the spread mailbox is kept as
//! `<dir>/nomailer.sqlite3`, a data directory for the desktop app
//! (`NOMAILER_DATA_DIR`), to measure the app itself on it.
//!
//! In a release build the test fails when a step misses its budget, so the
//! targets are guarded each time the benchmark is run. The budgets are the
//! targets less a margin for the bridge and the webview.

#![allow(clippy::unwrap_used)]

use std::collections::{BTreeSet, HashMap};
use std::path::Path;
use std::time::{Duration, Instant};

use nomailer_core::backend::mail::{
    ChangeTracking, ChangesOutcome, EmailAddress, EmailChange, EmailPage, EmailSummary, IdPage,
    Keyword, MailBackend, MailCapabilities, MailError, MailboxRole, PageCursor, PageRequest,
    RemoteEmailId, RemoteMailbox, RemoteMailboxId, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::model::{AccountId, MailboxId, NewAccount, SearchFilters};
use nomailer_core::pending::ServerRead;
use nomailer_core::shell::Clock;
use nomailer_core::shell::Store;
use nomailer_core::sync::{BackfillStep, backfill_step};
use nomailer_core::{category, message, mute, search};
use nomailer_store_sqlite::SqliteStore;

const TOTAL: usize = 50_000;
/// Rows the UI asks for when it opens a folder or scrolls to the end of the list.
const PAGE: u32 = 200;

/// Store budgets in a release build (targets in docs/01-vision-and-scope.md).
/// Launch to a visible list: under 1 s in all; the store's part.
const LAUNCH_BUDGET: Duration = Duration::from_millis(250);
/// Switching folders: under 100 ms in all; the store's part.
const SWITCH_BUDGET: Duration = Duration::from_millis(60);
/// First local search result: under 300 ms in all; the store's part.
const SEARCH_BUDGET: Duration = Duration::from_millis(150);
/// No stated target; kept below one switch so that the list never stalls.
const SCROLL_BUDGET: Duration = Duration::from_millis(60);
/// No stated target; opening a message should feel as quick as a switch.
const OPEN_BUDGET: Duration = Duration::from_millis(60);
/// No stated target; a pushed change must not hold up the list.
const SYNC_BUDGET: Duration = Duration::from_millis(100);

/// No stated target; filtering the list by a category is a search.
const CATEGORY_BUDGET: Duration = SEARCH_BUDGET;

/// One page of the header backfill (D49): the lacking-ids query, 500
/// summaries stored and threaded locally. No stated target; set from the
/// first run (2026-11-23: 100 pages in 26.4 s, slowest 588 ms) with room.
/// It runs in the background but holds the sync lock for its length, so a
/// sync waits at most this long.
const BACKFILL_PAGE_BUDGET: Duration = Duration::from_millis(1000);

/// One step of the body prefetch (card p2-38, D49): the store's and the
/// core's work around one batch of downloads, the network excluded. No
/// stated target; small next to the network so that the prefetch does not
/// keep a processor busy. Checked on the 95th percentile of the steps. Set
/// from the first run after the card (2026-12-05: median 16 ms, p95 27 ms,
/// mostly storing and indexing the 25 bodies; 0.1.19 took 191 ms a step
/// after 15,000 bodies and grew with the cache).
const PREFETCH_STEP_BUDGET: Duration = Duration::from_millis(100);
/// The prefetch's candidate query and cache usage, each on its own
/// (2026-12-05: at most 5 ms and 2 ms with every body held).
const PREFETCH_QUERY_BUDGET: Duration = Duration::from_millis(20);
/// A prefetch step that evicts half the cache: rare (after a smaller limit,
/// or once every tenth of the limit fetched), and it holds the store
/// (2026-12-05: 250 ms for 462 MB).
const PREFETCH_EVICT_BUDGET: Duration = Duration::from_millis(1000);

/// The migration to schema 34 on the prefetched mailbox (card p2-38); it
/// runs before the first window shows.
const MIGRATION_BUDGET: Duration = Duration::from_secs(5);

/// A fixed clock for the queue; nothing here sleeps.
struct FixedClock;

impl Clock for FixedClock {
    fn now_unix_millis(&self) -> i64 {
        1_800_000_000_000
    }
    async fn sleep(&self, _: Duration) {}
}

struct Report {
    misses: Vec<String>,
}

impl Report {
    fn timed<T>(&mut self, label: &str, budget: Option<Duration>, f: impl FnOnce() -> T) -> T {
        let start = Instant::now();
        let out = f();
        let took = start.elapsed();
        let ms = took.as_secs_f64() * 1000.0;
        match budget {
            Some(b) => {
                println!("PERF {label}: {ms:.1} ms (budget {} ms)", b.as_millis());
                if took > b {
                    self.misses.push(format!("{label}: {ms:.1} ms"));
                }
            }
            None => println!("PERF {label}: {ms:.1} ms"),
        }
        out
    }
}

const WORDS: [&str; 7] = [
    "invoice", "meeting", "report", "lunch", "update", "review", "plan",
];

/// Synthetic summaries: three messages per conversation, two thirds read.
/// `folder` places message `i` in one of `names`.
fn emails(names: &[&str], folder: impl Fn(usize) -> usize) -> Vec<EmailSummary> {
    (0..TOTAL)
        .map(|i| {
            let mut keywords = BTreeSet::new();
            if i % 3 != 0 {
                keywords.insert(Keyword::new(Keyword::SEEN));
            }
            // Some flagged, for sorting by flag (card p4-19).
            if i % 11 == 0 {
                keywords.insert(Keyword::new(Keyword::FLAGGED));
            }
            // Categories (card p4-23): a common one and a rare one.
            if i % 13 == 0 {
                keywords.insert(category::keyword_for("Project").unwrap());
            }
            if i % 997 == 0 {
                keywords.insert(category::keyword_for("Board").unwrap());
            }
            // Muted conversations (card p4-22): one in fifty.
            if (i / 3) % 50 == 0 {
                keywords.insert(Keyword::new(mute::MUTED));
            }
            let rare = if i == 31_337 { " zyxwvuq" } else { "" };
            EmailSummary {
                importance: Default::default(),
                cc: Vec::new(),
                id: RemoteEmailId(format!("e{i}")),
                mailboxes: [RemoteMailboxId(names[folder(i)].into())]
                    .into_iter()
                    .collect(),
                message_id: Some(format!("m{i}@example.test")),
                thread_id: Some(format!("t{}", i / 3)),
                references: Vec::new(),
                subject: Some(format!(
                    "{} {} number {i}{rare}",
                    WORDS[i % 7],
                    WORDS[(i / 7) % 7]
                )),
                from: vec![EmailAddress {
                    name: Some(format!("Sender {}", i % 400)),
                    email: format!("sender{}@example.test", i % 400),
                }],
                to: Vec::new(),
                received_at: Some(1_700_000_000 + i as i64 * 60),
                keywords,
                size: 2000 + (i as u64 % 977) * 37,
                preview: Some(format!(
                    "Hello, this is the preview of message {i}. {}",
                    WORDS[i % 5]
                )),
                has_attachment: false,
            }
        })
        .collect()
}

/// A synthetic HTML message of about 60 KB, the size of a newsletter.
fn raw_message(i: usize) -> Vec<u8> {
    let mut body = String::new();
    for n in 0..400 {
        body.push_str(&format!(
            "<p style=\"color:#333\">Paragraph {n} of message {i}: the {} is on the \
             <a href=\"https://example.test/{n}\">usual page</a>.</p>\r\n",
            WORDS[n % 7]
        ));
    }
    format!(
        "From: Sender <sender@example.test>\r\nTo: alice@example.test\r\n\
         Subject: Message {i}\r\nDate: Tue, 14 Nov 2023 12:00:00 +0000\r\n\
         Message-ID: <m{i}@example.test>\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/html; charset=utf-8\r\n\r\n<html><body>{body}</body></html>\r\n"
    )
    .into_bytes()
}

/// Creates the account and its folders and stores `emails` in batches of
/// 500, as the initial sync does.
fn build(path: &Path, names: &[&str], emails: &[EmailSummary], r: &mut Report) -> AccountId {
    let store = SqliteStore::open(path).unwrap();
    let account = add_account(&store, names, emails, r);
    // Bodies of the newest 2,000 messages, as a mailbox in use would hold.
    for i in TOTAL - 2000..TOTAL {
        let id = store
            .email_by_remote(account, &RemoteEmailId(format!("e{i}")))
            .unwrap()
            .unwrap();
        let raw = raw_message(i);
        store.set_raw_body(id, &raw, 0).unwrap();
        store
            .set_body_text(id, &message::search_text(&raw))
            .unwrap();
    }
    store.recount_mailboxes(account).unwrap();
    println!(
        "PERF db size: {} MB",
        std::fs::metadata(path).unwrap().len() / 1_000_000
    );
    account
}

/// Creates an account with the folders `names` and stores `emails` in
/// batches of 500.
fn add_account(
    store: &SqliteStore,
    names: &[&str],
    emails: &[EmailSummary],
    r: &mut Report,
) -> AccountId {
    let account = store
        .create_account(&NewAccount {
            name: "alice@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    let boxes: Vec<RemoteMailbox> = names
        .iter()
        .map(|n| RemoteMailbox {
            access: None,
            id: RemoteMailboxId((*n).into()),
            name: (*n).into(),
            parent: None,
            // Roles as a server gives them, so that muted conversations can
            // be filed from the Inbox into the Archive.
            role: match *n {
                "inbox" => Some(MailboxRole::Inbox),
                "archive" => Some(MailboxRole::Archive),
                "junk" => Some(MailboxRole::Junk),
                _ => None,
            },
            can_hold_emails: true,
            total_emails: None,
            unread_emails: None,
        })
        .collect();
    store.replace_mailboxes(account, &boxes).unwrap();
    r.timed(
        &format!("load {} emails (batches of 500)", emails.len()),
        None,
        || {
            for chunk in emails.chunks(500) {
                store.upsert_emails(account, chunk).unwrap();
            }
        },
    );
    account
}

/// The unified views of card ux-38 (D50) over the spread mailbox and two
/// more accounts of 25,000 messages each with the same folders: the first
/// page and a deep page of each view, as messages, and All Inboxes as
/// conversations. 100,000 messages in all, 60,000 of them in Inboxes.
fn unified_views(store: &SqliteStore, first: AccountId, names: &[&str], r: &mut Report) {
    use nomailer_core::model::{ListSort, SortKey, UnifiedView};
    use nomailer_core::unified::conversations_in_all_inboxes;
    let half: Vec<EmailSummary> = emails(names, |i| if i % 10 < 6 { 0 } else { 1 + i % 4 })
        .into_iter()
        .take(TOTAL / 2)
        .collect();
    let accounts = [
        first,
        add_account(store, names, &half, r),
        add_account(store, names, &half, r),
    ];
    for view in [
        UnifiedView::AllInboxes,
        UnifiedView::Unread,
        UnifiedView::Flagged,
    ] {
        for offset in [0, 5_000] {
            let rows = r.timed(
                &format!("{view:?} over 3 accounts, 200 messages at offset {offset}"),
                Some(if offset == 0 {
                    SWITCH_BUDGET
                } else {
                    SCROLL_BUDGET
                }),
                || {
                    store
                        .emails_in_view(view, &accounts, ListSort::default(), offset, PAGE)
                        .unwrap()
                },
            );
            assert_eq!(rows.len(), PAGE as usize);
        }
    }
    let rows = r.timed(
        "AllInboxes over 3 accounts by sender, 200 messages",
        Some(SWITCH_BUDGET),
        || {
            let sort = ListSort {
                key: SortKey::From,
                descending: false,
                ..ListSort::default()
            };
            store
                .emails_in_view(UnifiedView::AllInboxes, &accounts, sort, 0, PAGE)
                .unwrap()
        },
    );
    assert_eq!(rows.len(), PAGE as usize);
    let rows = r.timed(
        "Unread over 3 accounts by subject, 200 messages",
        Some(SWITCH_BUDGET),
        || {
            let sort = ListSort {
                key: SortKey::Subject,
                descending: false,
                ..ListSort::default()
            };
            store
                .emails_in_view(UnifiedView::Unread, &accounts, sort, 0, PAGE)
                .unwrap()
        },
    );
    assert_eq!(rows.len(), PAGE as usize);
    for offset in [0, 2_000] {
        let rows = r.timed(
            &format!("AllInboxes over 3 accounts, 200 conversations at offset {offset}"),
            Some(if offset == 0 {
                SWITCH_BUDGET
            } else {
                SCROLL_BUDGET
            }),
            || {
                conversations_in_all_inboxes(
                    store,
                    &accounts,
                    nomailer_core::model::ListSort::default(),
                    offset,
                    PAGE,
                )
                .unwrap()
            },
        );
        assert_eq!(rows.len(), PAGE as usize);
    }
}

fn folder(store: &SqliteStore, account: AccountId, remote: &str) -> MailboxId {
    store
        .mailboxes(account)
        .unwrap()
        .iter()
        .find(|m| m.remote_id.0 == remote)
        .unwrap()
        .id
}

/// What the app does at launch before the list shows: open the database,
/// read the folders, read the first page of the Inbox as conversations.
fn launch(path: &Path, account: AccountId, r: &mut Report) -> SqliteStore {
    r.timed(
        "launch: open, folders, inbox conversations (200)",
        Some(LAUNCH_BUDGET),
        || {
            let store = SqliteStore::open(path).unwrap();
            let inbox = folder(&store, account, "inbox");
            let rows = store.conversations_in_mailbox(inbox, 0, PAGE).unwrap();
            assert_eq!(rows.len(), PAGE as usize);
            store
        },
    )
}

/// Scrolling to the end of the loaded rows asks for the next page; after
/// each sync the UI reads again as many rows as it shows (`refresh`).
fn scroll(store: &SqliteStore, inbox: MailboxId, r: &mut Report) {
    let mut worst = Duration::ZERO;
    let mut shown = 0;
    let start = Instant::now();
    while shown < 2000 {
        let page = Instant::now();
        let rows = store.conversations_in_mailbox(inbox, shown, PAGE).unwrap();
        worst = worst.max(page.elapsed());
        shown += u32::try_from(rows.len()).unwrap();
    }
    let ms = |d: Duration| d.as_secs_f64() * 1000.0;
    println!(
        "PERF scroll: 10 pages of 200 conversations: {:.1} ms in all, slowest page {:.1} ms (budget {} ms)",
        ms(start.elapsed()),
        ms(worst),
        SCROLL_BUDGET.as_millis()
    );
    if worst > SCROLL_BUDGET {
        r.misses.push(format!("scroll page: {:.1} ms", ms(worst)));
    }
    r.timed(
        "refresh with 2000 conversations shown",
        Some(SWITCH_BUDGET * 2),
        || store.conversations_in_mailbox(inbox, 0, 2000).unwrap(),
    );
    r.timed(
        "page of 200 messages at offset 29800 (oldest)",
        Some(SCROLL_BUDGET),
        || {
            store
                .emails_in_mailbox(
                    inbox,
                    nomailer_core::model::ListSort::default(),
                    29_800,
                    PAGE,
                )
                .unwrap()
        },
    );
    sorted_pages(store, inbox, r);
    read_filtered(store, inbox, r);
}

/// The read-state filter of card ux-20: the first page of a folder with
/// the filter on (a folder switch), in every order, and a page at the end
/// of the matching rows, which makes the walk read the whole folder. The
/// target is 100 ms.
fn read_filtered(store: &SqliteStore, inbox: MailboxId, r: &mut Report) {
    use nomailer_core::model::{ListSort, ReadFilter, SortKey};
    let budget = Duration::from_millis(100);
    for read in [ReadFilter::Unread, ReadFilter::Read] {
        for key in [
            SortKey::Date,
            SortKey::From,
            SortKey::Subject,
            SortKey::Size,
            SortKey::Flagged,
        ] {
            let sort = ListSort {
                key,
                descending: true,
                read,
                held: &[],
            };
            let rows = r.timed(
                &format!("filtered {read:?} first page of 200 messages by {key:?}"),
                Some(budget),
                || store.emails_in_mailbox(inbox, sort, 0, PAGE).unwrap(),
            );
            assert_eq!(rows.len(), PAGE as usize);
        }
        let sort = ListSort {
            read,
            ..ListSort::default()
        };
        // About a third of the folder is unread, two thirds read: this page
        // starts near the last matching row.
        let deep = if read == ReadFilter::Unread {
            9_000
        } else {
            19_000
        };
        r.timed(
            &format!("filtered {read:?} page of 200 messages near the end of the matches"),
            Some(budget),
            || store.emails_in_mailbox(inbox, sort, deep, PAGE).unwrap(),
        );
        let rows = r.timed(
            &format!("filtered {read:?} first page of 200 conversations"),
            Some(budget),
            || store.conversations_by_read(inbox, read, 0, PAGE).unwrap(),
        );
        println!(
            "PERF filtered {read:?} conversations on the first page: {}",
            rows.len()
        );
        if read == ReadFilter::Unread {
            assert!(!rows.is_empty());
        }
        r.timed(
            &format!("filtered {read:?} 2000 conversations (a refresh)"),
            Some(budget * 2),
            || store.conversations_by_read(inbox, read, 0, 2000).unwrap(),
        );
    }
}

/// The message list in every order of card p4-19: the first page and a deep
/// page, both directions, each within the scrolling budget.
fn sorted_pages(store: &SqliteStore, inbox: MailboxId, r: &mut Report) {
    use nomailer_core::model::{ListSort, SortKey};
    for key in [
        SortKey::Date,
        SortKey::From,
        SortKey::Subject,
        SortKey::Size,
        SortKey::Flagged,
    ] {
        for descending in [true, false] {
            let sort = ListSort {
                key,
                descending,
                ..ListSort::default()
            };
            for offset in [0, 10_000] {
                let label = format!(
                    "page of 200 messages by {key:?}, descending {descending}, at offset {offset}"
                );
                let rows = r.timed(&label, Some(SCROLL_BUDGET), || {
                    store.emails_in_mailbox(inbox, sort, offset, PAGE).unwrap()
                });
                assert_eq!(rows.len(), PAGE as usize);
            }
            // Conversations in the same order (card ux-19, D69).
            for offset in [0, 2_000] {
                let label = format!(
                    "page of 200 conversations by {key:?}, descending {descending}, at offset {offset}"
                );
                let rows = r.timed(&label, Some(SCROLL_BUDGET), || {
                    store
                        .conversations_sorted(inbox, sort, offset, PAGE)
                        .unwrap()
                });
                assert_eq!(rows.len(), PAGE as usize);
            }
        }
    }
}

/// A backend that answers the header backfill from memory, in pages of
/// 500 ids, without server threads, so every page is threaded locally.
struct Listing {
    caps: MailCapabilities,
    boxes: Vec<RemoteMailbox>,
    order: Vec<RemoteEmailId>,
    by_id: HashMap<RemoteEmailId, EmailSummary>,
}

impl MailBackend for Listing {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }
    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(self.boxes.clone())
    }
    async fn list_emails(
        &mut self,
        _: &RemoteMailboxId,
        _: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        Err(MailError::Unsupported("not used"))
    }
    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Ok(ids
            .iter()
            .filter_map(|id| self.by_id.get(id).cloned())
            .collect())
    }
    async fn fetch_raw(&mut self, _: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(MailError::NotFound)
    }
    async fn current_state(&mut self, _: &SyncScope) -> Result<SyncToken, MailError> {
        Ok(SyncToken("s1".into()))
    }
    async fn changes(&mut self, _: &SyncScope, _: &SyncToken) -> Result<ChangesOutcome, MailError> {
        Err(MailError::Unsupported("not used"))
    }
    async fn list_ids(
        &mut self,
        _: &RemoteMailboxId,
        cursor: Option<&PageCursor>,
        limit: u32,
    ) -> Result<IdPage, MailError> {
        let start: usize = cursor.map_or(0, |c| c.0.parse().unwrap());
        let end = (start + limit as usize).min(self.order.len());
        Ok(IdPage {
            ids: self.order[start..end].to_vec(),
            next: (end < self.order.len()).then(|| PageCursor(end.to_string())),
            total: None,
        })
    }
}

/// A backend that serves message bodies from memory for the body
/// prefetch: each body is a synthetic message padded to the size the
/// summary gave, built from one template so that the benchmark measures
/// the store and the core, not the backend.
struct Bodies {
    caps: MailCapabilities,
    template: Vec<u8>,
    sizes: HashMap<RemoteEmailId, usize>,
}

impl MailBackend for Bodies {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }
    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Err(MailError::Unsupported("not used"))
    }
    async fn list_emails(
        &mut self,
        _: &RemoteMailboxId,
        _: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        Err(MailError::Unsupported("not used"))
    }
    async fn get_emails(&mut self, _: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Err(MailError::Unsupported("not used"))
    }
    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        let size = *self.sizes.get(id).ok_or(MailError::NotFound)?;
        Ok(self.template[..size.min(self.template.len())].to_vec())
    }
    async fn current_state(&mut self, _: &SyncScope) -> Result<SyncToken, MailError> {
        Ok(SyncToken("s1".into()))
    }
    async fn changes(&mut self, _: &SyncScope, _: &SyncToken) -> Result<ChangesOutcome, MailError> {
        Err(MailError::Unsupported("not used"))
    }
    async fn list_ids(
        &mut self,
        _: &RemoteMailboxId,
        _: Option<&PageCursor>,
        _: u32,
    ) -> Result<IdPage, MailError> {
        Err(MailError::Unsupported("not used"))
    }
}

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
        list_ids: true,
    }
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

/// The body prefetch (card p2-38, D49) over the spread mailbox with a Junk
/// folder (a tenth of the mail, never prefetched) in place of the fifth
/// folder, every folder's headers already listed and the newest 2,000
/// bodies held: the
/// core's background steps run to the end against a backend that answers
/// from memory, so each step's time is the store's and the core's work
/// that a step adds to the network's. The store's candidate query and the
/// cache usage are also timed alone, before the prefetch and at its end.
fn prefetch(dir: &Path, r: &mut Report) {
    use nomailer_core::prefetch::{Background, Step};
    use nomailer_core::shell::UnknownConditions;
    use nomailer_core::shell::persistence::BodyQuery;

    let names = ["inbox", "sent", "archive", "work", "junk"];
    let folder_of = |i: usize| if i % 10 < 6 { 0 } else { 1 + i % 4 };
    let summaries = emails(&names, folder_of);
    let wanted = (0..TOTAL - 2000).filter(|i| folder_of(*i) != 4).count();
    // `NOMAILER_PERF_PREFETCH_STEPS=<n>` stops after n steps, to compare
    // builds on the same part of the work.
    let most: Option<usize> = std::env::var("NOMAILER_PERF_PREFETCH_STEPS")
        .ok()
        .map(|v| v.parse().unwrap());
    let path = dir.join("prefetch.sqlite");
    let account = build(&path, &names, &summaries, r);
    let store = SqliteStore::open(&path).unwrap();
    for m in store.mailboxes(account).unwrap() {
        store.set_mailbox_backfill(m.id, None, true).unwrap();
    }
    store.set_mail_state(account, Some("s1")).unwrap();
    let mut backend = Bodies {
        caps: caps(),
        template: {
            let mut t = raw_message(0);
            t.resize(64 * 1024, b' ');
            t
        },
        sizes: summaries
            .iter()
            .map(|e| (e.id.clone(), usize::try_from(e.size).unwrap()))
            .collect(),
    };
    // A day after the newest message: every message is inside the default
    // window of three months, the newest 7 days count as recent.
    let now = summaries[TOTAL - 1].received_at.unwrap() + 86_400;
    let query = BodyQuery {
        received_since: None,
        skip_roles: vec![MailboxRole::Junk, MailboxRole::Trash],
        max_size: nomailer_core::prefetch::MAX_PREFETCH_SIZE,
        limit: 200,
        mailbox: None,
    };
    let queries = |r: &mut Report, when: &str| {
        let found = r.timed(
            &format!("prefetch candidates (200), {when}"),
            Some(PREFETCH_QUERY_BUDGET),
            || store.emails_without_body(account, &query).unwrap(),
        );
        r.timed(
            &format!("prefetch cache usage, {when}"),
            Some(PREFETCH_QUERY_BUDGET),
            || store.body_usage(account).unwrap(),
        );
        found.len()
    };
    queries(r, "2,000 bodies held");
    let mut background = Background::new();
    let mut times: Vec<Duration> = Vec::new();
    let mut stored_total = 0;
    let started = Instant::now();
    loop {
        let step = Instant::now();
        let out = ready(background.step(
            &mut backend,
            &store,
            account,
            None,
            None,
            &UnknownConditions,
            now,
        ))
        .unwrap();
        times.push(step.elapsed());
        match out {
            Step::Bodies { stored, .. } => stored_total += stored,
            Step::Done => break,
            other => panic!("unexpected step {other:?}"),
        }
        if times.len().is_multiple_of(250) {
            let recent = &times[times.len() - 250..];
            println!(
                "PERF   after {} steps ({stored_total} bodies): last 250 steps {:.1} ms on average",
                times.len(),
                ms(recent.iter().sum::<Duration>() / 250)
            );
        }
        if most.is_some_and(|n| times.len() >= n) {
            break;
        }
    }
    let total = started.elapsed();
    let steps = times.len();
    let mut sorted = times.clone();
    sorted.sort();
    let pick = |q: f64| sorted[((steps - 1) as f64 * q) as usize];
    let first: Duration = times[..steps.min(20)].iter().sum::<Duration>() / steps.min(20) as u32;
    let last: Duration = times[steps.saturating_sub(21)..steps - 1]
        .iter()
        .sum::<Duration>()
        / 20;
    println!(
        "PERF prefetch: {stored_total} bodies in {steps} steps, {:.1} s in all; \
         per step median {:.1} ms, p95 {:.1} ms, slowest {:.1} ms; first 20 {:.1} ms, last 20 {:.1} ms \
         (budget {} ms)",
        total.as_secs_f64(),
        ms(pick(0.5)),
        ms(pick(0.95)),
        ms(pick(1.0)),
        ms(first),
        ms(last),
        PREFETCH_STEP_BUDGET.as_millis()
    );
    if pick(0.95) > PREFETCH_STEP_BUDGET {
        r.misses
            .push(format!("prefetch step p95: {:.1} ms", ms(pick(0.95))));
    }
    if most.is_some() {
        queries(r, &format!("after {steps} steps"));
        return;
    }
    assert_eq!(queries(r, "every body held"), 0);
    // Every message fits the default limit; Junk is left out.
    assert_eq!(stored_total, wanted);
    drop(store);
    migration(&path, r);
    let store = SqliteStore::open(&path).unwrap();
    // A smaller limit (Settings): the next step evicts down to 90 % of it,
    // outside the window first and then the oldest inside it.
    let usage = store.body_usage(account).unwrap();
    let limit_mb = usage / (1024 * 1024) / 2;
    store.set_body_policy(account, 3, limit_mb).unwrap();
    let out = r.timed(
        &format!(
            "prefetch step evicting {} MB down to 90 % of {limit_mb} MB",
            usage / (1024 * 1024)
        ),
        Some(PREFETCH_EVICT_BUDGET),
        || {
            ready(background.step(
                &mut backend,
                &store,
                account,
                None,
                None,
                &UnknownConditions,
                now,
            ))
            .unwrap()
        },
    );
    assert!(
        matches!(out, Step::Bodies { evicted, .. } if evicted > 0),
        "{out:?}"
    );
    assert!(store.body_usage(account).unwrap() <= limit_mb * 1024 * 1024);
    println!(
        "PERF prefetch db size: {} MB",
        std::fs::metadata(&path).unwrap().len() / 1_000_000
    );
}

/// The migration to schema 34 (card p2-38) on the prefetched mailbox: on a
/// copy, the copy of the body sizes, its indexes and triggers are removed
/// and the statements of schema 34 run again, which fills the copy from
/// every body. They run on their own rather than through `open` with the
/// version set back to 33, which would also run every later migration
/// again and fail on the columns those add.
/// The two ways to read a body's size are then timed alone on the copy:
/// `bodies.size` sits after the raw message in each row, `length(raw)` is
/// in the row's header. The page cache is warm (the bodies were just
/// written), so a first launch after the update may take longer.
fn migration(path: &Path, r: &mut Report) {
    let copy = path.with_extension("v33.sqlite");
    {
        let conn = rusqlite::Connection::open(path).unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")
            .unwrap();
    }
    std::fs::copy(path, &copy).unwrap();
    {
        let conn = rusqlite::Connection::open(&copy).unwrap();
        conn.execute_batch(
            "DROP TRIGGER bodies_size_on_insert;
             DROP TRIGGER bodies_size_on_update;
             DROP TRIGGER bodies_size_on_delete;
             DROP INDEX emails_without_body;
             DROP INDEX emails_body_sizes;
             ALTER TABLE emails DROP COLUMN body_size;",
        )
        .unwrap();
        let (bodies, bytes): (i64, i64) = conn
            .query_row("SELECT count(*), sum(length(raw)) FROM bodies", [], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .unwrap();
        println!(
            "PERF schema 33 copy: {bodies} bodies, {} MB of bodies, {} MB database",
            bytes / 1_000_000,
            std::fs::metadata(&copy).unwrap().len() / 1_000_000
        );
    }
    {
        let conn = rusqlite::Connection::open(&copy).unwrap();
        // Timed first, before anything else reads the bodies of the copy.
        r.timed(
            "schema 33 to 34: the migration's statements",
            Some(MIGRATION_BUDGET),
            || conn.execute_batch(SCHEMA_34).unwrap(),
        );
        let by_length: i64 = r.timed("sum of length(raw) over every body", None, || {
            conn.query_row("SELECT sum(length(raw)) FROM bodies", [], |row| row.get(0))
                .unwrap()
        });
        let by_size: i64 = r.timed("sum of bodies.size over every body", None, || {
            conn.query_row("SELECT sum(size) FROM bodies", [], |row| row.get(0))
                .unwrap()
        });
        assert_eq!(by_length, by_size);
    }
    std::fs::remove_file(&copy).ok();
}

/// The statements of schema 34, as applied by `SqliteStore::open` (an
/// applied migration never changes, so this copy stays true).
const SCHEMA_34: &str = "
ALTER TABLE emails ADD COLUMN body_size INTEGER;
UPDATE emails
   SET body_size = (SELECT length(b.raw) FROM bodies b WHERE b.email_id = emails.id)
 WHERE id IN (SELECT email_id FROM bodies);
CREATE INDEX emails_without_body ON emails (account_id, received_at DESC, id DESC)
    WHERE body_size IS NULL;
CREATE INDEX emails_body_sizes ON emails (account_id, body_size, remote_id)
    WHERE body_size IS NOT NULL;
CREATE TRIGGER bodies_size_on_insert AFTER INSERT ON bodies
BEGIN
    UPDATE emails SET body_size = coalesce(NEW.size, length(NEW.raw)) WHERE id = NEW.email_id;
END;
CREATE TRIGGER bodies_size_on_update AFTER UPDATE OF raw, size ON bodies
BEGIN
    UPDATE emails SET body_size = coalesce(NEW.size, length(NEW.raw)) WHERE id = NEW.email_id;
END;
CREATE TRIGGER bodies_size_on_delete AFTER DELETE ON bodies
BEGIN
    UPDATE emails SET body_size = NULL WHERE id = OLD.email_id;
END;
";

/// Drives a future that never waits, as the in-memory backend's do.
fn ready<F: std::future::Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
    {
        std::task::Poll::Ready(out) => out,
        std::task::Poll::Pending => panic!("the in-memory backend never waits"),
    }
}

/// The header backfill of a 50,000-message Inbox into an empty store (D49):
/// pages of 500, each with the lacking-ids query and local threading.
fn backfill(dir: &Path, r: &mut Report) {
    let names = ["inbox"];
    let mut summaries = emails(&names, |_| 0);
    // Conversations threaded by the core: no server thread ids, a reply
    // refers to the first message of its conversation.
    for (i, e) in summaries.iter_mut().enumerate() {
        e.thread_id = None;
        if i % 3 != 0 {
            e.references = vec![format!("m{}@example.test", i - i % 3)];
        }
    }
    let boxes = vec![RemoteMailbox {
        access: None,
        id: RemoteMailboxId("inbox".into()),
        name: "Inbox".into(),
        parent: None,
        role: Some(MailboxRole::Inbox),
        can_hold_emails: true,
        total_emails: Some(50_000),
        unread_emails: None,
    }];
    let mut backend = Listing {
        caps: MailCapabilities {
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
            list_ids: true,
        },
        boxes: boxes.clone(),
        order: summaries.iter().rev().map(|e| e.id.clone()).collect(),
        by_id: summaries.into_iter().map(|e| (e.id.clone(), e)).collect(),
    };
    let path = dir.join("backfill.sqlite");
    let store = SqliteStore::open(&path).unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "alice@example.test".into(),
            session_url: "http://127.0.0.1:18080/.well-known/jmap".into(),
            username: "alice@example.test".into(),
        })
        .unwrap();
    store.replace_mailboxes(account, &boxes).unwrap();
    store.set_mail_state(account, Some("s1")).unwrap();
    let mut slowest = Duration::ZERO;
    let mut pages = 0;
    let started = Instant::now();
    loop {
        let page = Instant::now();
        let step = ready(backfill_step(&mut backend, &store, account, None)).unwrap();
        slowest = slowest.max(page.elapsed());
        match step {
            BackfillStep::More { .. } => pages += 1,
            BackfillStep::Done => break,
            BackfillStep::Waiting => panic!("the account has synced"),
        }
    }
    let total = started.elapsed();
    let slow_ms = slowest.as_secs_f64() * 1000.0;
    println!(
        "PERF backfill: 50000 summaries in {pages} pages: {:.1} s in all, slowest page {slow_ms:.1} ms (budget {} ms)",
        total.as_secs_f64(),
        BACKFILL_PAGE_BUDGET.as_millis()
    );
    if slowest > BACKFILL_PAGE_BUDGET {
        r.misses.push(format!("backfill page: {slow_ms:.1} ms"));
    }
    let inbox = folder(&store, account, "inbox");
    let stored = store.mailbox_stored_counts(account).unwrap();
    assert_eq!(stored, [(inbox, 50_000)]);
    assert!(store.mailbox(inbox).unwrap().unwrap().backfill_done);
    // Threaded locally: three messages per conversation.
    let all = r.timed("backfilled inbox, all conversations", None, || {
        store.conversations_in_mailbox(inbox, 0, 50_000).unwrap()
    });
    assert_eq!(all.len(), TOTAL.div_ceil(3));
    println!(
        "PERF backfill db size: {} MB",
        std::fs::metadata(&path).unwrap().len() / 1_000_000
    );
}

#[test]
#[ignore = "benchmark; run explicitly"]
fn perf_50k() {
    let dir = std::env::temp_dir().join(format!("nomailer-perf-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = Report { misses: Vec::new() };

    println!("PERF == 50,000 messages over five folders, 30,000 in the Inbox ==");
    let names = ["inbox", "sent", "archive", "work", "list"];
    let path = dir.join("spread.sqlite");
    let summaries = emails(&names, |i| if i % 10 < 6 { 0 } else { 1 + i % 4 });
    let account = build(&path, &names, &summaries, &mut r);

    let store = launch(&path, account, &mut r);
    let inbox = folder(&store, account, "inbox");
    let archive = folder(&store, account, "archive");

    r.timed(
        "folder switch, archive, 200 conversations",
        Some(SWITCH_BUDGET),
        || store.conversations_in_mailbox(archive, 0, PAGE).unwrap(),
    );
    r.timed(
        "folder switch, inbox, 200 conversations",
        Some(SWITCH_BUDGET),
        || store.conversations_in_mailbox(inbox, 0, PAGE).unwrap(),
    );
    r.timed(
        "folder switch, archive, 200 messages",
        Some(SWITCH_BUDGET),
        || {
            store
                .emails_in_mailbox(archive, nomailer_core::model::ListSort::default(), 0, PAGE)
                .unwrap()
        },
    );
    r.timed(
        "folder switch, inbox, 200 messages",
        Some(SWITCH_BUDGET),
        || {
            store
                .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, PAGE)
                .unwrap()
        },
    );
    scroll(&store, inbox, &mut r);

    let none = SearchFilters::default();
    for (label, text) in [
        ("common word \"invoice\"", "invoice"),
        ("rare word", "zyxwvuq"),
        ("prefix \"numb\"", "numb"),
        ("word in bodies only \"paragraph\"", "paragraph"),
        ("two words \"meeting review\"", "meeting review"),
    ] {
        let hits = r.timed(
            &format!("search {label} (limit 200)"),
            Some(SEARCH_BUDGET),
            || search::local(&store, account, text, &none).unwrap(),
        );
        println!("PERF   hits: {}", hits.len());
    }
    let unread = SearchFilters {
        unread: true,
        ..SearchFilters::default()
    };
    let hits = r.timed(
        "search \"report\" among unread",
        Some(SEARCH_BUDGET),
        || search::local(&store, account, "report", &unread).unwrap(),
    );
    println!("PERF   hits: {}", hits.len());

    // Filtering the list by a category (card p4-23): a keyword filter with
    // no search text, alone and with a word.
    for (label, name, text) in [
        ("category \"Project\" (1 in 13)", "Project", ""),
        ("category \"Board\" (1 in 997)", "Board", ""),
        (
            "category \"Project\" with \"invoice\"",
            "Project",
            "invoice",
        ),
    ] {
        let filters = SearchFilters {
            keyword: Some(category::keyword_for(name).unwrap()),
            ..SearchFilters::default()
        };
        let hits = r.timed(
            &format!("filter by {label} (limit 200)"),
            Some(CATEGORY_BUDGET),
            || search::local(&store, account, text, &filters).unwrap(),
        );
        println!("PERF   hits: {}", hits.len());
    }

    // Opening a message: the conversation of the selected row, then the
    // newest message's body, sanitized in the core.
    let newest = store
        .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 1)
        .unwrap()[0]
        .id;
    let html = r.timed(
        "open message: conversation, body, render (60 KB HTML)",
        Some(OPEN_BUDGET),
        || {
            let thread = store.conversation_of(newest).unwrap();
            assert!(!thread.is_empty());
            let raw = store.raw_body(newest).unwrap().unwrap();
            message::render(&raw).html
        },
    );
    assert!(html.is_some());

    // 500 flag changes queued, as a burst of user actions would leave them.
    let remote: Vec<RemoteEmailId> = (0..500)
        .map(|i| RemoteEmailId(format!("e{}", i * 7)))
        .collect();
    r.timed("queue 500 flag changes (500 transactions)", None, || {
        for id in &remote {
            let change = EmailChange::Keyword {
                keyword: Keyword::new(Keyword::FLAGGED),
                set: true,
            };
            store.queue_email_change(account, id, &change, 1).unwrap();
        }
    });

    // An incremental sync that brings one new message and one changed flag,
    // with the 500 changes above still pending: what `sync::sync_account`
    // asks of the store besides the network.
    let mut fresh = summaries[TOTAL - 1].clone();
    fresh.id = RemoteEmailId("new-1".into());
    fresh.message_id = Some("new-1@example.test".into());
    fresh.received_at = Some(1_800_000_000);
    let mut changed = summaries[TOTAL - 2].clone();
    changed.keywords.insert(Keyword::new(Keyword::FLAGGED));
    let raw = raw_message(TOTAL);
    r.timed(
        "sync of a change: 1 new, 1 changed, 500 pending, recount",
        Some(SYNC_BUDGET),
        || {
            let asked = ServerRead::begin(&store).unwrap();
            store
                .store_server_emails(account, &[fresh.clone(), changed.clone()], asked.mark())
                .unwrap();
            drop(asked);
            let id = store.email_by_remote(account, &fresh.id).unwrap().unwrap();
            store.set_raw_body(id, &raw, 0).unwrap();
            store
                .set_body_text(id, &message::search_text(&raw))
                .unwrap();
            store.set_mail_state(account, Some("s2")).unwrap();
            store.recount_mailboxes(account).unwrap();
        },
    );
    // After every mail sync the shell files new messages of muted
    // conversations (card p4-22): a scan of the muted ones, with one new
    // message in a muted conversation to move.
    let mut joined = summaries[0].clone();
    joined.id = RemoteEmailId("new-2".into());
    joined.message_id = Some("new-2@example.test".into());
    joined.keywords.remove(&Keyword::new(mute::MUTED));
    store.upsert_emails(account, &[joined]).unwrap();
    let applied = r.timed(
        "muted conversations after a sync (1 in 50 muted, 1 new message)",
        Some(SYNC_BUDGET),
        || mute::apply(&store, &FixedClock, account).unwrap(),
    );
    println!(
        "PERF   archived {}, marked read {}",
        applied.archived, applied.marked_read
    );
    r.timed("folders after the sync", Some(SWITCH_BUDGET), || {
        store.mailboxes(account).unwrap()
    });
    drop(store);
    if let Some(keep) = std::env::var_os("NOMAILER_PERF_KEEP") {
        std::fs::create_dir_all(&keep).unwrap();
        std::fs::copy(&path, Path::new(&keep).join("nomailer.sqlite3")).unwrap();
    }

    println!("PERF == unified views over three accounts ==");
    let store = SqliteStore::open(&path).unwrap();
    unified_views(&store, account, &names, &mut r);
    drop(store);

    println!("PERF == 50,000 messages in one folder ==");
    let names = ["inbox", "archive"];
    let path = dir.join("single.sqlite");
    let summaries = emails(&names, |_| 0);
    let account = build(&path, &names, &summaries, &mut r);
    let store = launch(&path, account, &mut r);
    let inbox = folder(&store, account, "inbox");
    let archive = folder(&store, account, "archive");
    r.timed("folder switch, empty archive", Some(SWITCH_BUDGET), || {
        store.conversations_in_mailbox(archive, 0, PAGE).unwrap()
    });
    r.timed(
        "folder switch, inbox, 200 conversations",
        Some(SWITCH_BUDGET),
        || store.conversations_in_mailbox(inbox, 0, PAGE).unwrap(),
    );
    r.timed(
        "folder switch, inbox, 200 messages",
        Some(SWITCH_BUDGET),
        || {
            store
                .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, PAGE)
                .unwrap()
        },
    );
    scroll(&store, inbox, &mut r);
    // After every sync the UI reads again as many rows as it shows, so a
    // user who scrolled to the end has all of them read in the background.
    r.timed("background refresh, all 50000 messages shown", None, || {
        store
            .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 50_000)
            .unwrap()
    });
    let all = r.timed("background refresh, all conversations shown", None, || {
        store.conversations_in_mailbox(inbox, 0, 50_000).unwrap()
    });
    assert_eq!(all.len(), TOTAL.div_ceil(3));
    drop(store);

    println!("PERF == header backfill of 50,000 messages into an empty store ==");
    backfill(&dir, &mut r);

    std::fs::remove_dir_all(&dir).ok();
    if cfg!(debug_assertions) {
        println!("PERF debug build: budgets not checked");
    } else {
        assert!(r.misses.is_empty(), "over budget: {:?}", r.misses);
    }
}

/// The body prefetch on its own (card p2-38), so that it can be run
/// without the rest: `cargo test -p nomailer-store-sqlite --release --
/// --ignored --nocapture perf_50k_prefetch`. The filter `perf_50k` runs it
/// with the rest.
#[test]
#[ignore = "benchmark; run explicitly"]
fn perf_50k_prefetch() {
    let dir = std::env::temp_dir().join(format!("nomailer-perf-prefetch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut r = Report { misses: Vec::new() };
    println!("PERF == body prefetch of 48,000 messages ==");
    prefetch(&dir, &mut r);
    std::fs::remove_dir_all(&dir).ok();
    if cfg!(debug_assertions) {
        println!("PERF debug build: budgets not checked");
    } else {
        assert!(r.misses.is_empty(), "over budget: {:?}", r.misses);
    }
}
