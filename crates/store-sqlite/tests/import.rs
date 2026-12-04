//! Import jobs through the core on the SQLite store, with a scripted
//! server and source: folders and mailboxes, batches, refusals, lost
//! responses, stopping and resuming without duplicates (P2: PST import).

// Test helpers outside `#[test]` functions may panic on unexpected input.
#![allow(clippy::unwrap_used)]

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::future::Future;
use std::pin::pin;
use std::rc::Rc;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
use nomailer_core::backend::mail::{
    ChangeTracking, ChangesOutcome, EmailPage, EmailSummary, MailBackend, MailCapabilities,
    MailError, PageCursor, PageRequest, RemoteEmailId, RemoteMailbox, RemoteMailboxId, SyncScope,
    SyncScopeKind, SyncToken,
};
use nomailer_core::import::{
    self, FolderKind, ImportControl, ImportError, ImportJobId, ImportProgress, ImportSource,
    ImportStore, ItemState, JobState, NewImportJob, RunEnd, SourceFolder, SourceItem,
    SourceMessage,
};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::shell::{Clock, Store};
use nomailer_store_sqlite::SqliteStore;

fn now<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(output) => output,
        Poll::Pending => panic!("the scripted server never waits"),
    }
}

struct TestClock(Cell<i64>);

impl Clock for TestClock {
    fn now_unix_millis(&self) -> i64 {
        self.0.get()
    }

    async fn sleep(&self, duration: Duration) {
        self.0
            .set(self.0.get() + i64::try_from(duration.as_millis()).unwrap());
    }
}

const CAPS: MailCapabilities = MailCapabilities {
    mailboxes: true,
    email_in_several_mailboxes: true,
    sync_scope: SyncScopeKind::Account,
    change_tracking: ChangeTracking::Exact,
    custom_keywords: true,
    stable_mailbox_ids: true,
    server_preview: true,
    server_search: false,
    list_by_date: false,
    list_ids: false,
    server_threads: true,
};

/// What the next `import_emails` call does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Next {
    Normal,
    /// Imports the messages, then loses the response.
    LoseResponse,
    /// Fails before importing anything.
    NetworkDown,
    Authentication,
    /// Refuses the whole call.
    MethodError,
}

/// (id, mailbox, message id, keywords, received_at)
type Stored = (String, String, String, Vec<String>, Option<i64>);

#[derive(Default)]
struct Server {
    mailboxes: Vec<RemoteMailbox>,
    emails: Vec<Stored>,
    script: Vec<Next>,
    import_calls: usize,
    create_calls: usize,
    /// Message ids the server refuses.
    refuse: Vec<String>,
    /// Message ids the server already holds and reports as existing.
    exists: Vec<String>,
    /// `import_emails` calls, shared with the control.
    calls: Rc<Cell<usize>>,
    /// The first `create_mailbox` call creates the mailbox, then loses the
    /// response.
    lose_create_response: bool,
    /// Refuses a second mailbox of the same name under one parent, as a
    /// server may (`alreadyExists`).
    unique_mailbox_names: bool,
}

impl Server {
    fn in_mailbox(&self, name: &str) -> Vec<String> {
        let id = &self.mailboxes.iter().find(|m| m.name == name).unwrap().id.0;
        self.emails
            .iter()
            .filter(|e| &e.1 == id)
            .map(|e| e.2.clone())
            .collect()
    }
}

impl MailBackend for Server {
    fn capabilities(&self) -> &MailCapabilities {
        &CAPS
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(self.mailboxes.clone())
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        let all: Vec<EmailSummary> = self
            .emails
            .iter()
            .filter(|e| e.1 == mailbox.0)
            .map(|e| EmailSummary {
                importance: Default::default(),
                cc: Vec::new(),
                id: RemoteEmailId(e.0.clone()),
                mailboxes: vec![mailbox.clone()],
                message_id: Some(e.2.clone()),
                thread_id: None,
                references: Vec::new(),
                subject: None,
                from: Vec::new(),
                to: Vec::new(),
                received_at: None,
                keywords: Default::default(),
                size: 0,
                preview: None,
                has_attachment: false,
            })
            .collect();
        // Pages of 2, to exercise paging.
        let start: usize = page.after.as_ref().map_or(0, |c| c.0.parse().unwrap());
        let end = (start + 2).min(all.len());
        Ok(EmailPage {
            emails: all[start..end].to_vec(),
            next: (end < all.len()).then(|| PageCursor(end.to_string())),
            total: Some(u32::try_from(all.len()).unwrap()),
        })
    }

    async fn get_emails(&mut self, _ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn changes(
        &mut self,
        _scope: &SyncScope,
        _since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        Err(MailError::Unsupported("test"))
    }
}

/// The message id is the raw message in these tests.
fn message_id(raw: &[u8]) -> String {
    let text = String::from_utf8(raw.to_vec()).unwrap();
    // `id|variant`: messages that differ but share a Message-ID.
    text.split('|').next().unwrap().to_owned()
}

impl MailImport for Server {
    fn import_supported(&self) -> bool {
        true
    }

    async fn create_mailbox(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailboxId, MailError> {
        self.create_calls += 1;
        if self.unique_mailbox_names
            && self
                .mailboxes
                .iter()
                .any(|m| m.name == name && m.parent.as_ref() == parent)
        {
            return Err(MailError::Rejected("alreadyExists".into()));
        }
        let id = RemoteMailboxId(format!("mb{}", self.mailboxes.len() + 1));
        self.mailboxes.push(RemoteMailbox {
            access: None,
            id: id.clone(),
            name: name.to_owned(),
            parent: parent.cloned(),
            role: None,
            can_hold_emails: true,
            total_emails: None,
            unread_emails: None,
        });
        if self.lose_create_response && self.create_calls == 1 {
            return Err(MailError::Network("connection reset".into()));
        }
        Ok(id)
    }

    async fn import_emails(
        &mut self,
        emails: Vec<ImportRequest>,
    ) -> Result<Vec<ImportResult>, MailError> {
        self.import_calls += 1;
        self.calls.set(self.calls.get() + 1);
        let next = if self.script.is_empty() {
            Next::Normal
        } else {
            self.script.remove(0)
        };
        match next {
            Next::NetworkDown => return Err(MailError::Network("down".into())),
            Next::Authentication => return Err(MailError::Authentication),
            Next::MethodError => {
                return Err(MailError::Protocol(
                    "Email/import failed: invalidArguments".into(),
                ));
            }
            Next::Normal | Next::LoseResponse => {}
        }
        let mut results = Vec::new();
        for e in emails {
            let mid = message_id(&e.raw);
            if self.refuse.contains(&mid) {
                results.push(ImportResult::Refused("invalidEmail".into()));
                continue;
            }
            if self.exists.contains(&mid) {
                results.push(ImportResult::Exists(RemoteEmailId(format!("old-{mid}"))));
                continue;
            }
            let id = format!("e{}", self.emails.len() + 1);
            self.emails.push((
                id.clone(),
                e.mailbox.0.clone(),
                mid,
                e.keywords.iter().map(|k| k.as_str().to_owned()).collect(),
                e.received_at,
            ));
            results.push(ImportResult::Created(RemoteEmailId(id)));
        }
        if next == Next::LoseResponse {
            return Err(MailError::Network("connection reset".into()));
        }
        Ok(results)
    }
}

/// A source with folders of items; item keys are `<folder>/<n>`.
struct Source {
    items: HashMap<String, Vec<String>>,
    reads: usize,
}

impl ImportSource for Source {
    fn items(&mut self, folder: &str) -> Result<Vec<String>, String> {
        self.items
            .get(folder)
            .cloned()
            .ok_or_else(|| "folder: unreadable".to_owned())
    }

    fn read(&mut self, item: &str) -> SourceItem {
        self.reads += 1;
        if item.ends_with("contact") {
            return SourceItem::Skip("IPM.Contact".into());
        }
        if item.starts_with("cal/") || item.starts_with("con/") {
            return pim_item(item);
        }
        if item.ends_with("broken") {
            return SourceItem::Failed("message: Missing Sub-Node Tree on message".into());
        }
        // Two different messages with one Message-ID.
        let (raw, id) = if item.ends_with("dupA") || item.ends_with("dupB") {
            let variant = &item[item.len() - 4..];
            (
                format!("same@example.test|{variant}"),
                "same@example.test".to_owned(),
            )
        } else {
            (
                format!("{item}@example.test"),
                format!("{item}@example.test"),
            )
        };
        SourceItem::Mail(SourceMessage {
            raw: raw.into_bytes(),
            message_id: id,
            keywords: vec!["$seen".into()],
            received_at: Some(1_700_000_000),
            left_out: if item.ends_with("embedded") {
                vec!["attachment inside an embedded message".into()]
            } else {
                Vec::new()
            },
        })
    }
}

struct Control {
    /// Stop once this many progress reports have been seen.
    stop_after: Option<usize>,
    /// Stop once the server has seen this many import calls.
    stop_after_calls: Option<(Rc<Cell<usize>>, usize)>,
    reports: RefCell<Vec<ImportProgress>>,
}

impl ImportControl for Control {
    fn stop_requested(&self) -> bool {
        self.stop_after
            .is_some_and(|n| self.reports.borrow().len() >= n)
            || self
                .stop_after_calls
                .as_ref()
                .is_some_and(|(calls, n)| calls.get() >= *n)
    }

    fn progress(&self, progress: &ImportProgress) {
        self.reports.borrow_mut().push(progress.clone());
    }
}

fn control() -> Control {
    Control {
        stop_after: None,
        stop_after_calls: None,
        reports: RefCell::new(Vec::new()),
    }
}

fn store() -> (SqliteStore, AccountId) {
    let store = SqliteStore::open_in_memory().unwrap();
    let account = store
        .create_account(&NewAccount {
            name: "Test".into(),
            session_url: "https://mail.example.test/.well-known/jmap".into(),
            username: "user@example.test".into(),
        })
        .unwrap();
    (store, account)
}

fn folder(key: &str, parent: Option<&str>, name: &str, items: u32, selected: bool) -> SourceFolder {
    SourceFolder {
        key: key.into(),
        parent: parent.map(Into::into),
        name: name.into(),
        items,
        selected,
        kind: FolderKind::Mail,
    }
}

/// Top (empty, selected), Inbox with 30 items (one contact, one broken),
/// Inbox/Sub with 3, Calendar not selected.
fn source() -> (Source, Vec<SourceFolder>) {
    let mut items = HashMap::new();
    items.insert("top".to_owned(), Vec::new());
    let mut inbox: Vec<String> = (1..=28).map(|n| format!("inbox/{n}")).collect();
    inbox.insert(3, "inbox/contact".into());
    inbox.insert(10, "inbox/broken".into());
    items.insert("inbox".to_owned(), inbox);
    items.insert(
        "sub".to_owned(),
        vec!["sub/1".into(), "sub/2".into(), "sub/embedded".into()],
    );
    items.insert("cal".to_owned(), vec!["cal/1".into()]);
    let folders = vec![
        folder("top", None, "Top of Outlook data file", 0, true),
        folder("inbox", Some("top"), "Inbox", 30, true),
        folder("sub", Some("inbox"), "Sub", 3, true),
        folder("cal", Some("top"), "Calendar", 1, false),
    ];
    (Source { items, reads: 0 }, folders)
}

fn new_job(store: &SqliteStore, account: AccountId, folders: &[SourceFolder]) -> ImportJobId {
    import::create_job(
        store,
        1,
        &NewImportJob {
            account,
            locator: "/tmp/test.pst".into(),
            name: "test.pst".into(),
            size: 1234,
            fingerprint: "abc".into(),
            target: "Imported from test".into(),
            calendar_target: None,
            contacts_target: None,
        },
        folders,
    )
    .unwrap()
}

#[test]
fn a_job_imports_selected_folders_into_new_mailboxes() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server::default();
    let clock = TestClock(Cell::new(0));
    let control = control();
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control,
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    assert_eq!(
        store.import_job(job).unwrap().unwrap().state,
        JobState::Done
    );

    // Target, Inbox and Sub are created with the hierarchy; Calendar is not.
    let names: Vec<(&str, Option<&str>)> = server
        .mailboxes
        .iter()
        .map(|m| (m.name.as_str(), m.parent.as_ref().map(|p| p.0.as_str())))
        .collect();
    assert_eq!(
        names,
        vec![
            ("Imported from test", None),
            ("Inbox", Some("mb1")),
            ("Sub", Some("mb2"))
        ]
    );
    assert_eq!(server.in_mailbox("Inbox").len(), 28);
    assert_eq!(server.in_mailbox("Sub").len(), 3);
    assert!(server.in_mailbox("Imported from test").is_empty());
    assert!(
        server
            .emails
            .iter()
            .all(|e| e.3 == vec!["$seen"] && e.4 == Some(1_700_000_000))
    );
    // 28 messages in batches of 25, and one batch for Sub.
    assert_eq!(server.import_calls, 3);

    let report = import::report(&store, job).unwrap();
    let rows: Vec<(&str, u32, u32, u32, u32)> = report
        .folders
        .iter()
        .map(|f| {
            (
                f.path.as_str(),
                f.source_items,
                f.counts.done,
                f.counts.skipped,
                f.counts.failed,
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![
            ("Imported from test", 0, 0, 0, 0),
            ("Imported from test/Inbox", 30, 28, 1, 1),
            ("Imported from test/Inbox/Sub", 3, 3, 0, 0),
            ("Imported from test/Calendar", 1, 0, 0, 0),
        ]
    );
    assert_eq!(
        report.folders[1].classes,
        vec![
            (
                "failed".to_owned(),
                "message: Missing Sub-Node Tree on message".to_owned(),
                1
            ),
            ("skipped".to_owned(), "IPM.Contact".to_owned(), 1),
        ]
    );
    assert_eq!(
        report.folders[2].classes,
        vec![(
            "left out".to_owned(),
            "attachment inside an embedded message".to_owned(),
            1
        )]
    );

    let last = control.reports.borrow().last().cloned().unwrap();
    assert_eq!(
        (last.state, last.total, last.done, last.failed, last.skipped),
        (JobState::Done, 33, 31, 1, 1)
    );
}

#[test]
fn a_lost_response_is_settled_without_duplicates() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server {
        script: vec![Next::LoseResponse, Next::NetworkDown],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    let mut inbox = server.in_mailbox("Inbox");
    assert_eq!(inbox.len(), 28, "each message exactly once");
    inbox.sort();
    inbox.dedup();
    assert_eq!(inbox.len(), 28);
    // The wait before checking the server was 5 s, then 15 s.
    assert!(clock.0.get() >= 20_000);
}

#[test]
fn a_stopped_job_resumes_where_it_stopped() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server::default();
    let clock = TestClock(Cell::new(0));
    // Reports: start of the top folder, start of Inbox, after its first
    // batch; then stop.
    let stopping = Control {
        stop_after: Some(3),
        ..control()
    };
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &stopping,
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Stopped);
    assert_eq!(
        store.import_job(job).unwrap().unwrap().state,
        JobState::Paused
    );
    let first = server.emails.len();
    assert!(first > 0 && first < 31);

    let reads_before = src.reads;
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    assert_eq!(server.in_mailbox("Inbox").len(), 28);
    assert_eq!(server.in_mailbox("Sub").len(), 3);
    // Mailboxes were not created again, and done items were not read again.
    assert_eq!(server.create_calls, 3);
    assert_eq!(src.reads - reads_before, 33 - 25);
}

#[test]
fn items_left_in_flight_by_a_crash_are_checked_against_the_server() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server {
        script: vec![Next::LoseResponse],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    // Stop while waiting after the lost response: the first batch stays in
    // flight, as after a crash.
    let stopping = Control {
        stop_after_calls: Some((Rc::clone(&server.calls), 1)),
        ..control()
    };
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &stopping,
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Stopped);
    let folder = store.import_folders(job).unwrap()[1].id;
    assert_eq!(
        store
            .import_items(folder, ItemState::InFlight, 100)
            .unwrap()
            .len(),
        23,
        "25 read, one skipped, one failed"
    );
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    assert_eq!(server.in_mailbox("Inbox").len(), 28);
}

#[test]
fn refusals_fail_items_and_existing_copies_count_as_done() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server {
        refuse: vec!["inbox/2@example.test".into()],
        exists: vec!["inbox/3@example.test".into()],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    let report = import::report(&store, job).unwrap();
    assert_eq!(report.folders[1].counts.done, 27);
    assert_eq!(report.folders[1].counts.failed, 2);
    assert!(report.folders[1].classes.contains(&(
        "failed".into(),
        "refused: invalidEmail".into(),
        1
    )));
}

#[test]
fn a_refused_password_pauses_the_job() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server {
        script: vec![Next::Authentication],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    let RunEnd::Paused(why) = end else {
        panic!("not paused")
    };
    assert!(why.contains("password"));
    let stored = store.import_job(job).unwrap().unwrap();
    assert_eq!(stored.state, JobState::Paused);
    assert_eq!(stored.error.as_deref(), Some(why.as_str()));
    // Resuming with a working password finishes without duplicates.
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    assert_eq!(server.in_mailbox("Inbox").len(), 28);
}

#[test]
fn repeated_refusals_of_whole_calls_pause_the_job() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server {
        script: vec![Next::MethodError; 3],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert!(matches!(end, RunEnd::Paused(_)));
    let report = import::report(&store, job).unwrap();
    assert!(report.folders.iter().any(|f| f.classes.contains(&(
        "failed".into(),
        "server error: invalidArguments".into(),
        28
    ))));
}

#[test]
fn an_existing_mailbox_with_the_same_name_is_reused() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server::default();
    server.mailboxes.push(RemoteMailbox {
        access: None,
        id: RemoteMailboxId("old".into()),
        name: "Imported from test".into(),
        parent: None,
        role: None,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
    });
    let clock = TestClock(Cell::new(0));
    now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(server.create_calls, 2);
    assert_eq!(
        server.mailboxes[1].parent,
        Some(RemoteMailboxId("old".into()))
    );
}

#[test]
fn only_one_unfinished_job_at_a_time() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let second = import::create_job(
        &store,
        2,
        &NewImportJob {
            account,
            locator: "x".into(),
            name: "x.pst".into(),
            size: 1,
            fingerprint: "x".into(),
            target: "X".into(),
            calendar_target: None,
            contacts_target: None,
        },
        &folders,
    );
    assert!(matches!(second, Err(ImportError::Invalid(_))));
    let mut server = Server::default();
    let clock = TestClock(Cell::new(0));
    now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    // Finished jobs do not block a new one; discarding removes everything.
    let next = new_job(&store, account, &folders);
    store.delete_import_job(job).unwrap();
    assert_eq!(store.import_jobs().unwrap().len(), 1);
    assert_eq!(store.import_jobs().unwrap()[0].id, next);
}

#[test]
fn an_unreadable_folder_is_reported_and_skipped() {
    let (store, account) = store();
    let (mut src, folders) = source();
    src.items.remove("sub");
    let job = new_job(&store, account, &folders);
    let mut server = Server::default();
    let clock = TestClock(Cell::new(0));
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    let report = import::report(&store, job).unwrap();
    assert_eq!(
        report.folders[2].error.as_deref(),
        Some("folder: unreadable")
    );
    assert_eq!(server.in_mailbox("Inbox").len(), 28);
}

#[test]
fn deleting_the_account_deletes_its_jobs() {
    let (store, account) = store();
    let (_, folders) = source();
    new_job(&store, account, &folders);
    store.delete_account(account).unwrap();
    assert!(store.import_jobs().unwrap().is_empty());
}

/// Two messages of one folder share a Message-ID (a duplicate in the file).
/// The first is imported; the response to the second is lost with nothing
/// created. The copy of the first must not stand in for the second.
#[test]
fn a_copy_of_an_earlier_message_does_not_settle_a_lost_one_with_the_same_message_id() {
    let (store, account) = store();
    let mut items = HashMap::new();
    items.insert("top".to_owned(), Vec::new());
    let mut keys: Vec<String> = (1..=24).map(|n| format!("d/{n}")).collect();
    keys.push("d/dupA".into());
    keys.push("d/dupB".into());
    items.insert("d".to_owned(), keys);
    let mut src = Source { items, reads: 0 };
    let folders = vec![
        folder("top", None, "Top", 0, true),
        folder("d", Some("top"), "D", 26, true),
    ];
    let job = new_job(&store, account, &folders);
    // The first call (25 messages) works; the second finds the network down
    // before importing anything.
    let mut server = Server {
        script: vec![Next::Normal, Next::NetworkDown],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    assert_eq!(
        server.in_mailbox("D").len(),
        26,
        "both messages must be on the server"
    );
}

/// The response to creating the target folder is lost. The job must find
/// the folder it just created, not create it again or stop.
#[test]
fn a_lost_response_to_creating_a_folder_is_settled() {
    let (store, account) = store();
    let (mut src, folders) = source();
    let job = new_job(&store, account, &folders);
    let mut server = Server {
        lose_create_response: true,
        unique_mailbox_names: true,
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let end = now(import::run(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    let tops = server
        .mailboxes
        .iter()
        .filter(|m| m.name == "Imported from test")
        .count();
    assert_eq!(tops, 1);
    assert_eq!(server.in_mailbox("Inbox").len(), 28);
}

// ---- calendar items and contacts (P3: import from Outlook) -------------------

use nomailer_core::backend::pim::{
    ObjectChangesOutcome, ObjectPage, PimBackend, PimCapabilities, PimKind, RemoteCollection,
    RemoteCollectionId, RemoteObject, RemoteObjectId,
};
use nomailer_core::import::SourcePim;
use nomailer_core::pim::PimStore;
use nomailer_core::pim::import::ensure_collection;
use serde_json::{Map, Value, json};

fn pim_item(item: &str) -> SourceItem {
    if item.ends_with("bad") {
        return SourceItem::Failed("convert: no start".into());
    }
    if item.ends_with("skip") {
        return SourceItem::Skip("IPM.DistList".into());
    }
    // `cal/dup` has the uid of `cal/1`.
    let n = if item.ends_with("dup") {
        "1"
    } else {
        &item[4..]
    };
    let mut body = Map::new();
    let left_out = if item.starts_with("cal/") {
        body.insert("@type".into(), json!("Event"));
        body.insert("title".into(), json!("Meeting"));
        body.insert("start".into(), json!("2027-11-26T14:00:00"));
        body.insert("timeZone".into(), json!("UTC"));
        body.insert("uid".into(), json!(format!("cal-{n}@example.test")));
        vec!["recurrence".to_owned()]
    } else {
        body.insert("name".into(), json!({"full": "Jane Doe"}));
        body.insert("uid".into(), json!(format!("con-{n}@example.test")));
        Vec::new()
    };
    let item = SourcePim { body, left_out };
    if item_is_event(&item) {
        SourceItem::Event(item)
    } else {
        SourceItem::Contact(item)
    }
}

fn item_is_event(item: &SourcePim) -> bool {
    item.body.contains_key("start")
}

/// A server that only knows its collections.
#[derive(Default)]
struct PimServer {
    collections: Vec<(PimKind, RemoteCollection)>,
}

impl PimBackend for PimServer {
    fn pim_capabilities(&self, _kind: PimKind) -> Option<PimCapabilities> {
        Some(PimCapabilities {
            object_in_several_collections: true,
            find_by_uid: true,
            server_scheduling: false,
            imip_scheduling: false,
            server_replies: false,
            blobs: false,
        })
    }

    async fn list_collections(
        &mut self,
        kind: PimKind,
    ) -> Result<Vec<RemoteCollection>, MailError> {
        Ok(self
            .collections
            .iter()
            .filter(|(k, _)| *k == kind)
            .map(|(_, c)| c.clone())
            .collect())
    }

    async fn create_collection(
        &mut self,
        kind: PimKind,
        name: &str,
    ) -> Result<RemoteCollectionId, MailError> {
        let id = RemoteCollectionId(format!("c{}", self.collections.len() + 1));
        self.collections.push((
            kind,
            RemoteCollection {
                may_share: false,
                share_with: None,
                id: id.clone(),
                name: name.into(),
                color: None,
                sort_order: 0,
                is_default: false,
                is_visible: true,
                may_write: true,
                may_delete: true,
            },
        ));
        Ok(id)
    }

    async fn object_state(&mut self, _: PimKind) -> Result<SyncToken, MailError> {
        Err(MailError::Unsupported("test"))
    }
    async fn list_objects(
        &mut self,
        _: PimKind,
        _: Option<&PageCursor>,
        _: u32,
    ) -> Result<ObjectPage, MailError> {
        Err(MailError::Unsupported("test"))
    }
    async fn get_objects(
        &mut self,
        _: PimKind,
        _: &[RemoteObjectId],
    ) -> Result<Vec<RemoteObject>, MailError> {
        Err(MailError::Unsupported("test"))
    }
    async fn object_changes(
        &mut self,
        _: PimKind,
        _: &SyncToken,
    ) -> Result<ObjectChangesOutcome, MailError> {
        Err(MailError::Unsupported("test"))
    }
    async fn find_object(
        &mut self,
        _: PimKind,
        _: &str,
    ) -> Result<Option<RemoteObjectId>, MailError> {
        Err(MailError::Unsupported("test"))
    }
    async fn create_object(
        &mut self,
        _: PimKind,
        _: &[RemoteCollectionId],
        _: &Map<String, Value>,
        _: bool,
    ) -> Result<RemoteObjectId, MailError> {
        Err(MailError::Unsupported("test"))
    }
    async fn update_object(
        &mut self,
        _: PimKind,
        _: &RemoteObjectId,
        _: Option<&[RemoteCollectionId]>,
        _: &Map<String, Value>,
        _: bool,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("test"))
    }
    async fn set_collection_color(
        &mut self,
        _: PimKind,
        _: &RemoteCollectionId,
        _: &str,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("test"))
    }
    async fn destroy_object(
        &mut self,
        _: PimKind,
        _: &RemoteObjectId,
        _: bool,
    ) -> Result<(), MailError> {
        Err(MailError::Unsupported("test"))
    }
}

fn pim_folders() -> (Source, Vec<SourceFolder>) {
    let mut items = HashMap::new();
    items.insert("top".to_owned(), Vec::new());
    items.insert(
        "cal".to_owned(),
        ["cal/1", "cal/2", "cal/dup", "cal/bad"]
            .map(String::from)
            .to_vec(),
    );
    items.insert(
        "con".to_owned(),
        ["con/1", "con/skip"].map(String::from).to_vec(),
    );
    let mut cal = folder("cal", Some("top"), "Calendar", 4, true);
    cal.kind = FolderKind::Events;
    let mut con = folder("con", Some("top"), "Contacts", 2, true);
    con.kind = FolderKind::Contacts;
    (
        Source { items, reads: 0 },
        vec![folder("top", None, "Top", 0, false), cal, con],
    )
}

#[test]
fn calendar_items_and_contacts_go_through_the_pim_queue_into_new_collections() {
    let (store, account) = store();
    let (mut src, folders) = pim_folders();
    let job = import::create_job(
        &store,
        1,
        &NewImportJob {
            account,
            locator: "/tmp/test.pst".into(),
            name: "test.pst".into(),
            size: 1,
            fingerprint: "a".into(),
            target: String::new(),
            calendar_target: Some("Imported calendar".into()),
            contacts_target: Some("Imported contacts".into()),
        },
        &folders,
    )
    .unwrap();

    // Without the new collections the job waits for the shell to make them.
    let mut mail = Server::default();
    let clock = TestClock(Cell::new(0));
    let end = now(import::run(
        &mut mail,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert!(matches!(end, RunEnd::Paused(_)), "{end:?}");

    let mut pim = PimServer::default();
    for kind in [PimKind::Calendar, PimKind::Contacts] {
        let name = if kind == PimKind::Calendar {
            "Imported calendar"
        } else {
            "Imported contacts"
        };
        let id = now(ensure_collection(&mut pim, &store, account, kind, name)).unwrap();
        store.set_import_job_collection(job, kind, id).unwrap();
        // A second call finds the first one's collection.
        assert_eq!(
            now(ensure_collection(
                &mut pim,
                &store,
                account,
                kind,
                &name.to_uppercase()
            ))
            .unwrap(),
            id
        );
    }
    assert_eq!(pim.collections.len(), 2);

    let end = now(import::run(
        &mut mail,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    assert!(mail.mailboxes.is_empty(), "no mail folder is made");

    let job_row = store.import_job(job).unwrap().unwrap();
    let calendar = job_row.calendar_collection.unwrap();
    let contacts = job_row.contacts_collection.unwrap();
    let events = store
        .objects(account, PimKind::Calendar, Some(calendar))
        .unwrap();
    let cards = store
        .objects(account, PimKind::Contacts, Some(contacts))
        .unwrap();
    // cal/dup carries the uid of cal/1: one event, counted as imported.
    assert_eq!(events.len(), 2);
    assert_eq!(cards.len(), 1);

    let report = import::report(&store, job).unwrap();
    let by_name = |n: &str| report.folders.iter().find(|f| f.path.ends_with(n)).unwrap();
    let cal = by_name("Calendar");
    assert_eq!(
        (cal.counts.done, cal.counts.failed, cal.counts.skipped),
        (3, 1, 0)
    );
    assert!(
        cal.classes
            .iter()
            .any(|(s, c, n)| s == "left out" && c == "recurrence" && *n == 3)
    );
    let con = by_name("Contacts");
    assert_eq!((con.counts.done, con.counts.skipped), (1, 1));
}

#[test]
fn a_folder_kind_needs_its_target_name() {
    let (store, account) = store();
    let (_, folders) = pim_folders();
    let new = |calendar: Option<&str>, contacts: Option<&str>| {
        import::create_job(
            &store,
            1,
            &NewImportJob {
                account,
                locator: "x".into(),
                name: "x.pst".into(),
                size: 1,
                fingerprint: "x".into(),
                target: String::new(),
                calendar_target: calendar.map(Into::into),
                contacts_target: contacts.map(Into::into),
            },
            &folders,
        )
    };
    assert!(matches!(new(None, Some("C")), Err(ImportError::Invalid(_))));
    assert!(matches!(
        new(Some("A"), Some("  ")),
        Err(ImportError::Invalid(_))
    ));
    assert!(new(Some("A"), Some("C")).is_ok());
}

// ---- copying a folder to another account (card ux-61, D66) -----------------

/// The source of a copy: item keys are `<folder>/<name>`; the Message-ID is
/// known without reading, as from a stored summary.
struct CopySrc {
    items: HashMap<String, Vec<String>>,
    known_ids: bool,
    prepared: Vec<Vec<String>>,
    reads: Vec<String>,
    /// What the next `prepare` calls answer; then `Ok`.
    prepare_script: Vec<Result<(), import::SourceError>>,
}

fn copy_id(item: &str) -> String {
    if item.ends_with("dupA") || item.ends_with("dupB") {
        "same@example.test".into()
    } else {
        format!("{item}@example.test")
    }
}

impl ImportSource for CopySrc {
    fn items(&mut self, folder: &str) -> Result<Vec<String>, String> {
        self.items
            .get(folder)
            .cloned()
            .ok_or_else(|| "unknown folder".to_owned())
    }

    fn read(&mut self, item: &str) -> SourceItem {
        self.reads.push(item.to_owned());
        let id = copy_id(item);
        let variant = &item[item.len().saturating_sub(4)..];
        SourceItem::Mail(SourceMessage {
            raw: format!("{id}|{variant}").into_bytes(),
            message_id: id,
            keywords: vec!["$seen".into(), "$flagged".into()],
            received_at: Some(1_700_000_000),
            left_out: Vec::new(),
        })
    }

    fn message_id(&mut self, item: &str) -> Option<String> {
        self.known_ids.then(|| copy_id(item))
    }

    fn prepare(
        &mut self,
        items: &[String],
    ) -> impl Future<Output = Result<(), import::SourceError>> {
        self.prepared.push(items.to_vec());
        let answer = if self.prepare_script.is_empty() {
            Ok(())
        } else {
            self.prepare_script.remove(0)
        };
        async move { answer }
    }
}

fn copy_src(items: &[(&str, &[&str])]) -> CopySrc {
    CopySrc {
        items: items
            .iter()
            .map(|(f, keys)| {
                (
                    (*f).to_owned(),
                    keys.iter().map(|k| format!("{f}/{k}")).collect(),
                )
            })
            .collect(),
        known_ids: true,
        prepared: Vec::new(),
        reads: Vec::new(),
        prepare_script: Vec::new(),
    }
}

fn mailbox(id: &str, name: &str, parent: Option<&str>) -> RemoteMailbox {
    RemoteMailbox {
        access: None,
        id: RemoteMailboxId(id.into()),
        name: name.into(),
        parent: parent.map(|p| RemoteMailboxId(p.into())),
        role: None,
        can_hold_emails: true,
        total_emails: None,
        unread_emails: None,
    }
}

fn copy_job(store: &SqliteStore, account: AccountId, folders: &[SourceFolder]) -> ImportJobId {
    import::create_job(
        store,
        1,
        &NewImportJob {
            account,
            locator: "copy:2:t1".into(),
            name: "Projects".into(),
            size: 0,
            fingerprint: "copy".into(),
            target: folders[0].name.clone(),
            calendar_target: None,
            contacts_target: None,
        },
        folders,
    )
    .unwrap()
}

fn copy_options() -> import::RunOptions {
    import::RunOptions {
        top_parent: Some(RemoteMailboxId("t1".into())),
        skip_existing: true,
    }
}

#[test]
fn a_copy_goes_under_the_chosen_folder_reuses_one_of_the_same_name_and_skips_duplicates() {
    let (store, account) = store();
    let folders = vec![
        folder("p", None, "Projects", 3, true),
        folder("s", Some("p"), "Sub", 1, true),
    ];
    let job = copy_job(&store, account, &folders);
    let mut src = copy_src(&[("p", &["a", "b", "c"]), ("s", &["d"])]);
    let mut server = Server {
        mailboxes: vec![
            mailbox("t1", "Target", None),
            mailbox("p1", "projects", Some("t1")),
            mailbox("x1", "Projects", None),
        ],
        emails: vec![(
            "e0".into(),
            "p1".into(),
            "p/a@example.test".into(),
            Vec::new(),
            None,
        )],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let control = control();
    let end = now(import::run_with(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control,
        job,
        &copy_options(),
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    // "projects" under the chosen folder receives the copy (not the
    // top-level "Projects"); "Sub" is created under it.
    assert_eq!(server.create_calls, 1);
    let sub = server.mailboxes.iter().find(|m| m.name == "Sub").unwrap();
    assert_eq!(sub.parent, Some(RemoteMailboxId("p1".into())));
    assert_eq!(
        server.in_mailbox("projects"),
        vec!["p/a@example.test", "p/b@example.test", "p/c@example.test"]
    );
    assert_eq!(server.in_mailbox("Sub"), vec!["s/d@example.test"]);
    assert!(server.in_mailbox("Projects").is_empty());
    // The duplicate was neither fetched nor read.
    assert_eq!(
        src.prepared,
        vec![
            vec!["p/b".to_owned()],
            vec!["p/c".to_owned()],
            vec!["s/d".to_owned()]
        ]
    );
    assert!(!src.reads.contains(&"p/a".to_owned()));
    let report = import::report(&store, job).unwrap();
    let top = &report.folders[0];
    assert_eq!((top.counts.done, top.counts.skipped), (2, 1));
    assert_eq!(
        top.classes,
        vec![("skipped".to_owned(), import::DUPLICATE.to_owned(), 1)]
    );
}

#[test]
fn a_copy_skips_a_duplicate_found_only_by_reading_and_uses_up_one_copy_each() {
    let (store, account) = store();
    let folders = vec![folder("p", None, "Projects", 3, true)];
    let job = copy_job(&store, account, &folders);
    let mut src = copy_src(&[("p", &["dupA", "dupB", "c"])]);
    src.known_ids = false;
    let mut server = Server {
        mailboxes: vec![
            mailbox("t1", "Target", None),
            mailbox("p1", "Projects", Some("t1")),
        ],
        emails: vec![(
            "e0".into(),
            "p1".into(),
            "same@example.test".into(),
            Vec::new(),
            None,
        )],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let end = now(import::run_with(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
        &copy_options(),
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    // One copy was there: dupA matches it, dupB is copied.
    assert_eq!(
        server.in_mailbox("Projects"),
        vec!["same@example.test", "same@example.test", "p/c@example.test"]
    );
    assert_eq!(src.reads.len(), 3);
    // Only the system flags the source gave are sent.
    assert!(
        server
            .emails
            .iter()
            .skip(1)
            .all(|e| e.3 == vec!["$seen", "$flagged"])
    );
}

#[test]
fn a_resumed_copy_copies_nothing_twice_even_with_a_repeated_message_id() {
    let (store, account) = store();
    let mut keys: Vec<String> = (1..=24).map(|n| n.to_string()).collect();
    keys.push("dupA".into());
    keys.push("dupB".into());
    keys.push("27".into());
    let refs: Vec<&str> = keys.iter().map(String::as_str).collect();
    let folders = vec![folder("p", None, "Projects", 27, true)];
    let job = copy_job(&store, account, &folders);
    let mut src = copy_src(&[("p", &refs)]);
    let mut server = Server {
        mailboxes: vec![mailbox("t1", "Target", None)],
        ..Server::default()
    };
    let calls = Rc::clone(&server.calls);
    let clock = TestClock(Cell::new(0));
    let stopping = Control {
        stop_after: None,
        stop_after_calls: Some((calls, 1)),
        reports: RefCell::new(Vec::new()),
    };
    let end = now(import::run_with(
        &mut server,
        &store,
        &mut src,
        &clock,
        &stopping,
        job,
        &copy_options(),
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Stopped);
    assert_eq!(server.in_mailbox("Projects").len(), 25);
    // Resume: the first 25 are done, among them dupA; dupB is copied too.
    let end = now(import::run_with(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
        &copy_options(),
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    let copied = server.in_mailbox("Projects");
    assert_eq!(copied.len(), 27);
    assert_eq!(
        copied.iter().filter(|m| *m == "same@example.test").count(),
        2
    );
    assert_eq!(server.create_calls, 1);
}

#[test]
fn a_copy_waits_while_the_source_cannot_be_reached_and_pauses_when_it_refuses() {
    let (store, account) = store();
    let folders = vec![folder("p", None, "Projects", 2, true)];
    let job = copy_job(&store, account, &folders);
    let mut src = copy_src(&[("p", &["a", "b"])]);
    src.prepare_script = vec![
        Err(import::SourceError::Transient),
        Err(import::SourceError::Transient),
    ];
    let mut server = Server {
        mailboxes: vec![mailbox("t1", "Target", None)],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    let control = control();
    let end = now(import::run_with(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control,
        job,
        &copy_options(),
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    assert_eq!(server.in_mailbox("Projects").len(), 2);
    // Two waits of 5 and 15 seconds.
    assert_eq!(clock.0.get(), 20_000);
    assert!(control.reports.borrow().iter().any(|p| p.waiting));

    let folders = vec![folder("q", None, "Other", 1, true)];
    store.delete_import_job(job).unwrap();
    let job = copy_job(&store, account, &folders);
    let mut src = copy_src(&[("q", &["a"])]);
    src.prepare_script = vec![Err(import::SourceError::Fatal(
        "The source refused the sign-in.".into(),
    ))];
    let end = now(import::run_with(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control,
        job,
        &copy_options(),
    ))
    .unwrap();
    assert_eq!(
        end,
        RunEnd::Paused("The source refused the sign-in.".into())
    );
    let info = store.import_job(job).unwrap().unwrap();
    assert_eq!(info.state, JobState::Paused);
    assert_eq!(
        info.error.as_deref(),
        Some("The source refused the sign-in.")
    );
}

#[test]
fn a_resumed_copy_counts_the_copy_a_skipped_duplicate_matched() {
    // Source A, A, c; the target holds one A. The first A is skipped, the
    // second must be copied, also when the job stops in between.
    let (store, account) = store();
    let folders = vec![folder("p", None, "Projects", 3, true)];
    let job = copy_job(&store, account, &folders);
    let mut src = copy_src(&[("p", &["dupA", "dupB", "c"])]);
    let mut server = Server {
        mailboxes: vec![
            mailbox("t1", "Target", None),
            mailbox("p1", "Projects", Some("t1")),
        ],
        emails: vec![(
            "e0".into(),
            "p1".into(),
            "same@example.test".into(),
            Vec::new(),
            None,
        )],
        ..Server::default()
    };
    let clock = TestClock(Cell::new(0));
    // Skip the first A by hand, as a run stopped right after it would.
    let first = store.import_folders(job).unwrap()[0].id;
    let keys: Vec<String> = src.items["p"].clone();
    store.add_import_items(first, &keys).unwrap();
    let item = store
        .import_items(first, ItemState::Pending, 1)
        .unwrap()
        .remove(0);
    store
        .mark_import_in_flight(&[(item.id, "same@example.test".into())])
        .unwrap();
    store
        .finish_import_item(
            item.id,
            &import::ItemOutcome::Skipped(import::DUPLICATE.into()),
        )
        .unwrap();
    let end = now(import::run_with(
        &mut server,
        &store,
        &mut src,
        &clock,
        &control(),
        job,
        &copy_options(),
    ))
    .unwrap();
    assert_eq!(end, RunEnd::Done);
    let copied = server.in_mailbox("Projects");
    assert_eq!(
        copied.iter().filter(|m| *m == "same@example.test").count(),
        2
    );
    assert_eq!(copied.len(), 3);
    let report = import::report(&store, job).unwrap();
    assert_eq!(
        (
            report.folders[0].counts.done,
            report.folders[0].counts.skipped
        ),
        (2, 1)
    );
}
