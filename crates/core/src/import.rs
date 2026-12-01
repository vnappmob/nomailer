//! Importing mail from a file into an account (P2: PST import, D30).
//!
//! The job is durable: its folders and items live in the store before
//! anything is sent, and an interrupted job resumes without duplicates. The
//! source of messages is supplied by the shell ([`ImportSource`]), so this
//! module knows nothing about PST files; the server side is the backend's
//! [`MailImport`]. See the architecture document, "P2: PST import".
//!
//! Nothing here logs or reports message content: items are identified by
//! the source's keys, failures by classes.

use std::collections::HashMap;
use std::future::Future;
use std::time::Duration;

use crate::backend::import::{ImportRequest, ImportResult, MailImport};
use crate::backend::mail::{
    Keyword, MailBackend, MailError, PageRequest, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
};
use serde_json::{Map, Value};

use crate::backend::pim::PimKind;
use crate::model::AccountId;
use crate::pim::import as pim_import;
use crate::pim::{CollectionId, PimStore};
use crate::shell::Clock;
use crate::shell::persistence::{Store, StoreError};

/// Messages sent in one `import_emails` call.
pub const BATCH_ITEMS: usize = 25;
/// Bytes of converted messages held in memory for one batch.
pub const BATCH_BYTES: usize = 32 * 1024 * 1024;
/// Seconds to wait before retry `n` (1-based); later retries use the last.
const BACKOFF_SECONDS: &[u64] = &[5, 15, 30, 60, 120];
/// Whole batches refused in a row before the job pauses: the server most
/// likely refuses every message, and the user should look.
const MAX_REFUSED_BATCHES: u32 = 3;

/// Local id of an import job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImportJobId(pub i64);

/// Local id of a folder of an import job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImportFolderId(pub i64);

/// Local id of an item of an import job.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ImportItemId(pub i64);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JobState {
    /// Running now, or interrupted by the app ending.
    Running,
    /// Stopped by the user or by an error the user must look at.
    Paused,
    Done,
}

impl JobState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Paused => "paused",
            Self::Done => "done",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "running" => Self::Running,
            "paused" => Self::Paused,
            "done" => Self::Done,
            _ => return None,
        })
    }
}

/// What a source folder holds, and so where its items go.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FolderKind {
    /// Messages, imported into a mailbox.
    #[default]
    Mail,
    /// Calendar items, imported into the job's new calendar.
    Events,
    /// Contacts, imported into the job's new address book.
    Contacts,
}

impl FolderKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Mail => "mail",
            Self::Events => "events",
            Self::Contacts => "contacts",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "mail" => Self::Mail,
            "events" => Self::Events,
            "contacts" => Self::Contacts,
            _ => return None,
        })
    }

    /// The calendar or contacts kind of a folder that is not mail.
    #[must_use]
    pub fn pim(self) -> Option<PimKind> {
        match self {
            Self::Mail => None,
            Self::Events => Some(PimKind::Calendar),
            Self::Contacts => Some(PimKind::Contacts),
        }
    }
}

/// What a new job needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewImportJob {
    pub account: AccountId,
    /// Where the shell finds the source again; opaque to the core.
    pub locator: String,
    /// The file name shown to the user.
    pub name: String,
    pub size: u64,
    /// The shell's fingerprint of the source, checked on resume.
    pub fingerprint: String,
    /// Name of the new top-level folder that receives the mail; may be
    /// empty when no mail folder is chosen.
    pub target: String,
    /// Name of the new calendar that receives calendar items; needed when
    /// a calendar folder is chosen.
    pub calendar_target: Option<String>,
    /// Name of the new address book that receives contacts; needed when a
    /// contacts folder is chosen.
    pub contacts_target: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportJob {
    pub id: ImportJobId,
    pub account: AccountId,
    pub locator: String,
    pub name: String,
    pub size: u64,
    pub fingerprint: String,
    pub target: String,
    pub calendar_target: Option<String>,
    pub contacts_target: Option<String>,
    /// The calendar and address book once the shell has made them.
    pub calendar_collection: Option<CollectionId>,
    pub contacts_collection: Option<CollectionId>,
    pub state: JobState,
    /// Why the job paused, when it paused by itself; user-facing text.
    pub error: Option<String>,
    pub created: i64,
    pub updated: i64,
}

/// A folder of the source, as the user chose it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFolder {
    /// The source's key for the folder.
    pub key: String,
    /// `None` for the top of the tree, which becomes the target folder.
    pub parent: Option<String>,
    pub name: String,
    /// Items in the source folder (all classes).
    pub items: u32,
    /// Whether the user chose to import its items.
    pub selected: bool,
    pub kind: FolderKind,
}

/// A folder of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFolder {
    pub id: ImportFolderId,
    pub key: String,
    pub parent: Option<ImportFolderId>,
    /// The mailbox name: the source name, made unique among siblings; the
    /// job's target name for the top folder.
    pub name: String,
    pub items: u32,
    pub selected: bool,
    pub kind: FolderKind,
    pub mailbox: Option<RemoteMailboxId>,
    /// Whether the folder's items have been written to the store.
    pub listed: bool,
    /// Why the folder's items could not be listed.
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ItemState {
    Pending,
    /// Sent; the outcome is not known yet.
    InFlight,
    Done,
    Failed,
    Skipped,
}

impl ItemState {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::InFlight => "in_flight",
            Self::Done => "done",
            Self::Failed => "failed",
            Self::Skipped => "skipped",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "pending" => Self::Pending,
            "in_flight" => Self::InFlight,
            "done" => Self::Done,
            "failed" => Self::Failed,
            "skipped" => Self::Skipped,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportItem {
    pub id: ImportItemId,
    pub key: String,
    pub state: ItemState,
    /// Set when the item is sent.
    pub message_id: Option<String>,
}

/// How an item ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ItemOutcome {
    /// Imported; with the classes of parts that were left out.
    Done(RemoteEmailId, Vec<String>),
    Failed(String),
    Skipped(String),
    /// A calendar item or contact stored and queued for the server.
    Stored(Vec<String>),
}

/// Counts of a folder's items by state.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ItemCounts {
    pub pending: u32,
    pub in_flight: u32,
    pub done: u32,
    pub failed: u32,
    pub skipped: u32,
}

/// The store's part of import jobs.
pub trait ImportStore {
    /// Creates a job with its folders, in tree order (parents first).
    fn create_import_job(
        &self,
        job: &NewImportJob,
        folders: &[(SourceFolder, String)],
        now: i64,
    ) -> Result<ImportJobId, StoreError>;
    fn import_jobs(&self) -> Result<Vec<ImportJob>, StoreError>;
    fn import_job(&self, job: ImportJobId) -> Result<Option<ImportJob>, StoreError>;
    fn set_import_job_state(
        &self,
        job: ImportJobId,
        state: JobState,
        error: Option<&str>,
        now: i64,
    ) -> Result<(), StoreError>;
    /// Removes the job, its folders and items.
    fn delete_import_job(&self, job: ImportJobId) -> Result<(), StoreError>;
    /// Folders in tree order.
    fn import_folders(&self, job: ImportJobId) -> Result<Vec<ImportFolder>, StoreError>;
    /// Records the calendar or address book a job puts its items in.
    fn set_import_job_collection(
        &self,
        job: ImportJobId,
        kind: PimKind,
        collection: CollectionId,
    ) -> Result<(), StoreError>;
    fn set_import_folder_mailbox(
        &self,
        folder: ImportFolderId,
        mailbox: &RemoteMailboxId,
    ) -> Result<(), StoreError>;
    /// Records why a folder's items could not be listed.
    fn set_import_folder_error(
        &self,
        folder: ImportFolderId,
        class: &str,
    ) -> Result<(), StoreError>;
    /// Writes a folder's items as pending, in order, and marks it listed.
    fn add_import_items(&self, folder: ImportFolderId, keys: &[String]) -> Result<(), StoreError>;
    /// Items of a folder in one state, in order, at most `limit`.
    fn import_items(
        &self,
        folder: ImportFolderId,
        state: ItemState,
        limit: usize,
    ) -> Result<Vec<ImportItem>, StoreError>;
    /// Marks items as sent, with the Message-ID each was sent with.
    fn mark_import_in_flight(&self, items: &[(ImportItemId, String)]) -> Result<(), StoreError>;
    /// Puts items back to pending.
    fn reset_import_items(&self, items: &[ImportItemId]) -> Result<(), StoreError>;
    fn finish_import_item(
        &self,
        item: ImportItemId,
        outcome: &ItemOutcome,
    ) -> Result<(), StoreError>;
    fn import_counts(&self, folder: ImportFolderId) -> Result<ItemCounts, StoreError>;
    /// `(state, class, count)` of a folder's failed, skipped and left-out
    /// classes; left-out parts have the state `left out`.
    fn import_classes(
        &self,
        folder: ImportFolderId,
    ) -> Result<Vec<(String, String, u32)>, StoreError>;
}

/// An item read from the source.
#[derive(Debug, Clone, PartialEq)]
pub enum SourceItem {
    Mail(SourceMessage),
    /// A calendar item as JSCalendar, with its `uid`.
    Event(SourcePim),
    /// A contact as JSContact, with its `uid`.
    Contact(SourcePim),
    /// Not importable; the class.
    Skip(String),
    /// Could not be read or converted; the class.
    Failed(String),
}

/// A calendar item or contact read from the source.
#[derive(Debug, Clone, PartialEq)]
pub struct SourcePim {
    pub body: Map<String, Value>,
    /// Classes of parts that were left out or simplified.
    pub left_out: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceMessage {
    pub raw: Vec<u8>,
    /// Without angle brackets; the same every time the item is read.
    pub message_id: String,
    pub keywords: Vec<String>,
    pub received_at: Option<i64>,
    /// Classes of parts that were left out.
    pub left_out: Vec<String>,
}

/// Why a source could not make a batch readable (see
/// [`ImportSource::prepare`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SourceError {
    /// The source cannot be reached now; the job waits and tries again.
    Transient,
    /// The job pauses; user-facing text.
    Fatal(String),
}

/// Messages from a file or another account, supplied by the shell.
pub trait ImportSource {
    /// The keys of a folder's items, in order.
    ///
    /// # Errors
    ///
    /// The class of the failure.
    fn items(&mut self, folder: &str) -> Result<Vec<String>, String>;
    fn read(&mut self, item: &str) -> SourceItem;

    /// The `Message-ID` of an item when the source knows it without
    /// reading the item, so a duplicate is skipped without its content
    /// (D66). `None` means unknown, not absent.
    fn message_id(&mut self, _item: &str) -> Option<String> {
        None
    }

    /// Called with the keys of a batch before they are read: a source that
    /// reads from a server fetches what it does not hold here (D66).
    ///
    /// # Errors
    ///
    /// When the batch cannot be read now.
    fn prepare(&mut self, _items: &[String]) -> impl Future<Output = Result<(), SourceError>> {
        async { Ok(()) }
    }
}

/// How a job runs, beyond what the store holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunOptions {
    /// The server folder the job's top folder is found or created in;
    /// `None` for the top level (D66).
    pub top_parent: Option<RemoteMailboxId>,
    /// Skips a message whose `Message-ID` the target folder already holds
    /// (D66).
    pub skip_existing: bool,
}

/// Progress of a running job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportProgress {
    pub job: ImportJobId,
    pub state: JobState,
    /// Items in the selected folders.
    pub total: u32,
    pub done: u32,
    pub failed: u32,
    pub skipped: u32,
    /// 1-based number of the folder being imported among the selected ones.
    pub folder: u32,
    pub folders: u32,
    pub folder_name: String,
    /// The server is limiting or unavailable; the job waits and retries.
    pub waiting: bool,
}

/// The shell's side of a running job.
pub trait ImportControl {
    /// Checked between batches and while waiting.
    fn stop_requested(&self) -> bool;
    fn progress(&self, progress: &ImportProgress);
}

/// How a run ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunEnd {
    Done,
    /// The user asked to stop.
    Stopped,
    /// The job needs the user; the text says why.
    Paused(String),
}

/// Why a command failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportError {
    Store(StoreError),
    /// User-facing text.
    Invalid(String),
}

impl From<StoreError> for ImportError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

impl std::fmt::Display for ImportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Store(e) => e.fmt(f),
            Self::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for ImportError {}

/// Makes names unique among siblings: `Name`, `Name (2)`, `Name (3)`. The
/// comparison ignores case, as servers may.
fn unique_names(folders: &[SourceFolder], target: &str) -> Vec<String> {
    let mut taken: HashMap<(Option<String>, String), u32> = HashMap::new();
    folders
        .iter()
        .map(|f| {
            let base = match &f.parent {
                None => target.to_owned(),
                Some(_) => {
                    let name = f.name.trim();
                    if name.is_empty() {
                        "Untitled".to_owned()
                    } else {
                        name.to_owned()
                    }
                }
            };
            let mut n = 1;
            loop {
                let candidate = if n == 1 {
                    base.clone()
                } else {
                    format!("{base} ({n})")
                };
                let key = (f.parent.clone(), candidate.to_lowercase());
                if let std::collections::hash_map::Entry::Vacant(e) = taken.entry(key) {
                    e.insert(1);
                    break candidate;
                }
                n += 1;
            }
        })
        .collect()
}

/// Starts a new job. Only one unfinished job may exist at a time.
///
/// # Errors
///
/// Fails if another job is unfinished, the target name is empty, the tree
/// has no top folder or nothing is selected, or the store fails.
pub fn create_job<S: ImportStore>(
    store: &S,
    now: i64,
    job: &NewImportJob,
    folders: &[SourceFolder],
) -> Result<ImportJobId, ImportError> {
    if store
        .import_jobs()?
        .iter()
        .any(|j| j.state != JobState::Done)
    {
        return Err(ImportError::Invalid(
            "Another import is not finished. Resume or discard it first.".into(),
        ));
    }
    let target = job.target.trim();
    let picked = |kind: FolderKind| folders.iter().any(|f| f.selected && f.kind == kind);
    fn name(n: &Option<String>) -> Option<&str> {
        n.as_deref().map(str::trim).filter(|n| !n.is_empty())
    }
    if picked(FolderKind::Mail) && target.is_empty() {
        return Err(ImportError::Invalid(
            "Enter a name for the new folder.".into(),
        ));
    }
    if picked(FolderKind::Events) && name(&job.calendar_target).is_none() {
        return Err(ImportError::Invalid(
            "Enter a name for the new calendar.".into(),
        ));
    }
    if picked(FolderKind::Contacts) && name(&job.contacts_target).is_none() {
        return Err(ImportError::Invalid(
            "Enter a name for the new address book.".into(),
        ));
    }
    if folders.first().is_none_or(|f| f.parent.is_some()) {
        return Err(ImportError::Invalid(
            "The file has no folders to import.".into(),
        ));
    }
    if !folders.iter().any(|f| f.selected) {
        return Err(ImportError::Invalid("Choose at least one folder.".into()));
    }
    let names = unique_names(folders, target);
    let pairs: Vec<(SourceFolder, String)> = folders.iter().cloned().zip(names).collect();
    let job = NewImportJob {
        target: target.to_owned(),
        calendar_target: name(&job.calendar_target).map(str::to_owned),
        contacts_target: name(&job.contacts_target).map(str::to_owned),
        ..job.clone()
    };
    Ok(store.create_import_job(&job, &pairs, now)?)
}

fn backoff(attempt: u32) -> Duration {
    let index = usize::try_from(attempt.saturating_sub(1)).unwrap_or(usize::MAX);
    Duration::from_secs(
        BACKOFF_SECONDS
            .get(index)
            .or(BACKOFF_SECONDS.last())
            .copied()
            .unwrap_or(120),
    )
}

/// Waits `duration` in steps of one second; returns false when stop was
/// requested.
async fn wait<C: Clock, K: ImportControl>(clock: &C, control: &K, duration: Duration) -> bool {
    let mut left = duration;
    while !left.is_zero() {
        if control.stop_requested() {
            return false;
        }
        let step = left.min(Duration::from_secs(1));
        clock.sleep(step).await;
        left -= step;
    }
    !control.stop_requested()
}

/// User-facing text for a failure that pauses the job.
#[must_use]
pub fn describe(e: &MailError) -> String {
    match e {
        MailError::Authentication => {
            "The server refused the username or password. Check them, then resume the import."
                .into()
        }
        MailError::Unsupported(_) => "This account cannot import mail.".into(),
        MailError::Rejected(kind) => format!("The server refused the import ({kind})."),
        MailError::Protocol(_) | MailError::InvalidReference(_) => {
            "The server gave an answer NoMailer cannot use. Save a problem report and send it to the maintainers.".into()
        }
        _ => format!("The server could not be used: {e}."),
    }
}

/// A short class for a whole-batch failure; never quotes server text.
fn batch_class(e: &MailError) -> String {
    match e {
        MailError::Protocol(detail) => {
            // `Email/import failed: <type>` from the JMAP layer; anything
            // else may hold server text and is not reported.
            let kind = detail
                .rsplit_once("failed: ")
                .map(|(_, k)| k)
                .filter(|k| {
                    !k.is_empty() && k.len() <= 40 && k.chars().all(|c| c.is_ascii_alphanumeric())
                })
                .unwrap_or("protocol");
            format!("server error: {kind}")
        }
        MailError::Rejected(kind) => format!("refused: {kind}"),
        MailError::NotFound => "mailbox not found".into(),
        _ => "server error".into(),
    }
}

/// Calls `f` until it succeeds, waiting with backoff on transient errors.
/// `Ok(None)` when stop was requested while waiting.
macro_rules! retrying {
    ($clock:expr, $control:expr, $call:expr) => {{
        let mut attempt = 0u32;
        loop {
            match $call.await {
                Err(e) if e.is_transient() => {
                    attempt += 1;
                    if !wait($clock, $control, backoff(attempt)).await {
                        break Ok(None);
                    }
                }
                Err(e) => break Err(e),
                Ok(v) => break Ok(Some(v)),
            }
        }
    }};
}

struct Totals {
    total: u32,
    done: u32,
    failed: u32,
    skipped: u32,
}

/// Runs a job until it is done, stopped or needs the user. The job's state
/// in the store is updated accordingly.
///
/// # Errors
///
/// Fails only if the store fails.
pub async fn run<B, S, Src, C, K>(
    backend: &mut B,
    store: &S,
    source: &mut Src,
    clock: &C,
    control: &K,
    job: ImportJobId,
) -> Result<RunEnd, StoreError>
where
    B: MailBackend + MailImport,
    S: Store + ImportStore + PimStore,
    Src: ImportSource,
    C: Clock,
    K: ImportControl,
{
    run_with(
        backend,
        store,
        source,
        clock,
        control,
        job,
        &RunOptions::default(),
    )
    .await
}

/// [`run`] with options: a parent for the top folder and the skipping of
/// messages the target already holds (D66).
///
/// # Errors
///
/// Fails only if the store fails.
pub async fn run_with<B, S, Src, C, K>(
    backend: &mut B,
    store: &S,
    source: &mut Src,
    clock: &C,
    control: &K,
    job: ImportJobId,
    options: &RunOptions,
) -> Result<RunEnd, StoreError>
where
    B: MailBackend + MailImport,
    S: Store + ImportStore + PimStore,
    Src: ImportSource,
    C: Clock,
    K: ImportControl,
{
    store.set_import_job_state(job, JobState::Running, None, clock.now_unix_millis())?;
    let end = run_inner(backend, store, source, clock, control, job, options).await?;
    let (state, error) = match &end {
        RunEnd::Done => (JobState::Done, None),
        RunEnd::Stopped => (JobState::Paused, None),
        RunEnd::Paused(why) => (JobState::Paused, Some(why.as_str())),
    };
    store.set_import_job_state(job, state, error, clock.now_unix_millis())?;
    Ok(end)
}

async fn run_inner<B, S, Src, C, K>(
    backend: &mut B,
    store: &S,
    source: &mut Src,
    clock: &C,
    control: &K,
    job: ImportJobId,
    options: &RunOptions,
) -> Result<RunEnd, StoreError>
where
    B: MailBackend + MailImport,
    S: Store + ImportStore + PimStore,
    Src: ImportSource,
    C: Clock,
    K: ImportControl,
{
    let folders = store.import_folders(job)?;
    let mail_selected = folders
        .iter()
        .any(|f| f.selected && f.kind == FolderKind::Mail);
    if mail_selected && !backend.import_supported() {
        return Ok(RunEnd::Paused(describe(&MailError::Unsupported("import"))));
    }
    if let Some(end) = ensure_mailboxes(
        backend,
        store,
        clock,
        control,
        &folders,
        options.top_parent.as_ref(),
    )
    .await?
    {
        return Ok(end);
    }
    let folders = store.import_folders(job)?;
    let selected: Vec<&ImportFolder> = folders.iter().filter(|f| f.selected).collect();
    let mut totals = Totals {
        total: selected.iter().map(|f| f.items).sum(),
        done: 0,
        failed: 0,
        skipped: 0,
    };
    for f in &selected {
        let c = store.import_counts(f.id)?;
        totals.done += c.done;
        totals.failed += c.failed;
        totals.skipped += c.skipped;
    }
    let count = u32::try_from(selected.len()).unwrap_or(u32::MAX);
    // Whole calls refused in a row, across folders.
    let mut refused_batches = 0u32;
    for (index, folder) in selected.iter().enumerate() {
        let report = |totals: &Totals| {
            control.progress(&ImportProgress {
                job,
                state: JobState::Running,
                total: totals.total,
                done: totals.done,
                failed: totals.failed,
                skipped: totals.skipped,
                folder: u32::try_from(index + 1).unwrap_or(u32::MAX),
                folders: count,
                folder_name: folder.name.clone(),
                waiting: false,
            });
        };
        report(&totals);
        if folder.error.is_some() {
            continue;
        }
        if let Some(kind) = folder.kind.pim() {
            if let Some(end) = run_pim_folder(
                store,
                clock,
                control,
                source,
                job,
                folder,
                kind,
                &mut totals,
                &report,
            )? {
                return Ok(end);
            }
            continue;
        }
        let Some(mailbox) = folder.mailbox.clone() else {
            // `ensure_mailboxes` gives every selected folder a mailbox.
            return Ok(RunEnd::Paused(describe(&MailError::NotFound)));
        };
        if !folder.listed {
            match source.items(&folder.key) {
                Ok(keys) => {
                    // The preview counted the table; the list is what is
                    // imported, so the total follows it.
                    let listed = u32::try_from(keys.len()).unwrap_or(u32::MAX);
                    totals.total = totals.total - folder.items.min(totals.total) + listed;
                    store.add_import_items(folder.id, &keys)?;
                }
                Err(class) => {
                    // The folder cannot be read; the report shows why.
                    store.set_import_folder_error(folder.id, &class)?;
                    totals.total -= folder.items.min(totals.total);
                    continue;
                }
            }
        }
        if let Some(end) = reconcile(
            backend,
            store,
            clock,
            control,
            folder.id,
            &mailbox,
            &mut totals,
        )
        .await?
        {
            return Ok(end);
        }
        // Copies of each Message-ID in the target folder that no item of
        // this job explains (D66).
        let mut existing: Option<HashMap<String, u32>> = None;
        if options.skip_existing {
            match target_copies(backend, store, clock, control, folder.id, &mailbox).await? {
                Ok(copies) => existing = Some(copies),
                Err(end) => return Ok(end),
            }
        }
        let mut transient = 0u32;
        let mut source_waits = 0u32;
        loop {
            if control.stop_requested() {
                return Ok(RunEnd::Stopped);
            }
            let mut pending = store.import_items(folder.id, ItemState::Pending, BATCH_ITEMS)?;
            if pending.is_empty() {
                break;
            }
            if let Some(copies) = existing.as_mut() {
                let mut left = Vec::with_capacity(pending.len());
                for item in pending {
                    let known = source.message_id(&item.key);
                    if let Some(id) = known.filter(|id| take_copy(copies, id)) {
                        skip_duplicate(store, &item, &id)?;
                        totals.skipped += 1;
                    } else {
                        left.push(item);
                    }
                }
                pending = left;
                if pending.is_empty() {
                    report(&totals);
                    continue;
                }
            }
            let mut batch: Vec<(ImportItem, SourceMessage)> = Vec::new();
            let mut bytes = 0usize;
            let mut source_down = false;
            for item in pending {
                if !batch.is_empty() && bytes >= BATCH_BYTES {
                    break;
                }
                // One item at a time, so a source that fetches holds at
                // most one message beyond the batch (D66).
                match source.prepare(std::slice::from_ref(&item.key)).await {
                    Ok(()) => source_waits = 0,
                    Err(SourceError::Transient) => {
                        source_down = true;
                        break;
                    }
                    Err(SourceError::Fatal(why)) => return Ok(RunEnd::Paused(why)),
                }
                match source.read(&item.key) {
                    SourceItem::Mail(m)
                        if existing
                            .as_mut()
                            .is_some_and(|copies| take_copy(copies, &m.message_id)) =>
                    {
                        skip_duplicate(store, &item, &m.message_id)?;
                        totals.skipped += 1;
                    }
                    SourceItem::Mail(m) => {
                        bytes += m.raw.len();
                        batch.push((item, m));
                    }
                    SourceItem::Skip(class) => {
                        store.finish_import_item(item.id, &ItemOutcome::Skipped(class))?;
                        totals.skipped += 1;
                    }
                    SourceItem::Failed(class) => {
                        store.finish_import_item(item.id, &ItemOutcome::Failed(class))?;
                        totals.failed += 1;
                    }
                    SourceItem::Event(_) | SourceItem::Contact(_) => {
                        // A calendar item or contact among the mail of a
                        // mail folder is not mail.
                        store.finish_import_item(
                            item.id,
                            &ItemOutcome::Skipped("not mail".into()),
                        )?;
                        totals.skipped += 1;
                    }
                }
            }
            if source_down {
                // The items read so far stay pending and are read again.
                source_waits += 1;
                control.progress(&ImportProgress {
                    job,
                    state: JobState::Running,
                    total: totals.total,
                    done: totals.done,
                    failed: totals.failed,
                    skipped: totals.skipped,
                    folder: u32::try_from(index + 1).unwrap_or(u32::MAX),
                    folders: count,
                    folder_name: folder.name.clone(),
                    waiting: true,
                });
                if !wait(clock, control, backoff(source_waits)).await {
                    return Ok(RunEnd::Stopped);
                }
                continue;
            }
            if batch.is_empty() {
                report(&totals);
                continue;
            }
            let marks: Vec<(ImportItemId, String)> = batch
                .iter()
                .map(|(i, m)| (i.id, m.message_id.clone()))
                .collect();
            store.mark_import_in_flight(&marks)?;
            let requests: Vec<ImportRequest> = batch
                .iter()
                .map(|(_, m)| ImportRequest {
                    raw: m.raw.clone(),
                    mailbox: mailbox.clone(),
                    keywords: m.keywords.iter().map(|k| Keyword::new(k)).collect(),
                    received_at: m.received_at,
                })
                .collect();
            match backend.import_emails(requests).await {
                Ok(results) => {
                    refused_batches = 0;
                    transient = 0;
                    let short = results.len() < batch.len();
                    for ((item, message), result) in batch.iter().zip(results) {
                        let outcome = match result {
                            ImportResult::Created(id) | ImportResult::Exists(id) => {
                                totals.done += 1;
                                ItemOutcome::Done(id, message.left_out.clone())
                            }
                            ImportResult::Refused(kind) => {
                                totals.failed += 1;
                                ItemOutcome::Failed(format!("refused: {kind}"))
                            }
                        };
                        store.finish_import_item(item.id, &outcome)?;
                    }
                    if short {
                        // Items without an answer are still in flight.
                        if let Some(end) = reconcile(
                            backend,
                            store,
                            clock,
                            control,
                            folder.id,
                            &mailbox,
                            &mut totals,
                        )
                        .await?
                        {
                            return Ok(end);
                        }
                    }
                }
                Err(e) if e.is_transient() => {
                    // Unknown outcome: wait, then find out what arrived.
                    transient += 1;
                    control.progress(&ImportProgress {
                        job,
                        state: JobState::Running,
                        total: totals.total,
                        done: totals.done,
                        failed: totals.failed,
                        skipped: totals.skipped,
                        folder: u32::try_from(index + 1).unwrap_or(u32::MAX),
                        folders: count,
                        folder_name: folder.name.clone(),
                        waiting: true,
                    });
                    if !wait(clock, control, backoff(transient)).await {
                        return Ok(RunEnd::Stopped);
                    }
                    if let Some(end) = reconcile(
                        backend,
                        store,
                        clock,
                        control,
                        folder.id,
                        &mailbox,
                        &mut totals,
                    )
                    .await?
                    {
                        return Ok(end);
                    }
                }
                Err(MailError::Authentication) => {
                    return Ok(RunEnd::Paused(describe(&MailError::Authentication)));
                }
                Err(e) => {
                    // The server refused the whole call. The messages were
                    // not created; record them as failed and go on, unless
                    // every batch is refused.
                    if let Some(end) = reconcile(
                        backend,
                        store,
                        clock,
                        control,
                        folder.id,
                        &mailbox,
                        &mut totals,
                    )
                    .await?
                    {
                        return Ok(end);
                    }
                    let class = batch_class(&e);
                    for item in store.import_items(folder.id, ItemState::Pending, batch.len())? {
                        if !marks.iter().any(|(id, _)| *id == item.id) {
                            continue;
                        }
                        store.finish_import_item(item.id, &ItemOutcome::Failed(class.clone()))?;
                        totals.failed += 1;
                    }
                    refused_batches += 1;
                    if refused_batches >= MAX_REFUSED_BATCHES {
                        return Ok(RunEnd::Paused(describe(&e)));
                    }
                }
            }
            report(&totals);
        }
    }
    control.progress(&ImportProgress {
        job,
        state: JobState::Done,
        total: totals.total,
        done: totals.done,
        failed: totals.failed,
        skipped: totals.skipped,
        folder: count,
        folders: count,
        folder_name: String::new(),
        waiting: false,
    });
    Ok(RunEnd::Done)
}

/// Imports the items of a calendar or contacts folder into the job's new
/// calendar or address book. Each item is stored and queued in the PIM
/// operation queue (invariant 2), so nothing here waits for the server; an
/// item whose `uid` is already in the collection (a resumed job, a lost
/// answer) counts as imported without being added again.
#[allow(clippy::too_many_arguments)]
fn run_pim_folder<S, C, K, Src>(
    store: &S,
    clock: &C,
    control: &K,
    source: &mut Src,
    job: ImportJobId,
    folder: &ImportFolder,
    kind: PimKind,
    totals: &mut Totals,
    report: &impl Fn(&Totals),
) -> Result<Option<RunEnd>, StoreError>
where
    S: Store + ImportStore + PimStore,
    C: Clock,
    K: ImportControl,
    Src: ImportSource,
{
    let Some(info) = store.import_job(job)? else {
        return Ok(Some(RunEnd::Paused("The import no longer exists.".into())));
    };
    let collection = match kind {
        PimKind::Calendar => info.calendar_collection,
        PimKind::Contacts => info.contacts_collection,
    };
    let Some(collection) = collection else {
        return Ok(Some(RunEnd::Paused(
            "The new calendar or address book is missing. Resume the import.".into(),
        )));
    };
    if !folder.listed {
        match source.items(&folder.key) {
            Ok(keys) => {
                let listed = u32::try_from(keys.len()).unwrap_or(u32::MAX);
                totals.total = totals.total - folder.items.min(totals.total) + listed;
                store.add_import_items(folder.id, &keys)?;
            }
            Err(class) => {
                store.set_import_folder_error(folder.id, &class)?;
                totals.total -= folder.items.min(totals.total);
                return Ok(None);
            }
        }
    }
    loop {
        if control.stop_requested() {
            return Ok(Some(RunEnd::Stopped));
        }
        let pending = store.import_items(folder.id, ItemState::Pending, BATCH_ITEMS)?;
        if pending.is_empty() {
            return Ok(None);
        }
        for item in pending {
            let body = match (source.read(&item.key), kind) {
                (SourceItem::Event(item), PimKind::Calendar)
                | (SourceItem::Contact(item), PimKind::Contacts) => Ok(item),
                (SourceItem::Skip(class), _) => Err(ItemOutcome::Skipped(class)),
                (SourceItem::Failed(class), _) => Err(ItemOutcome::Failed(class)),
                // Mail, or the other of calendar item and contact: not what
                // this folder takes.
                _ => Err(ItemOutcome::Skipped("not for this folder".into())),
            };
            let outcome = match body {
                Ok(item) => {
                    match pim_import::add_object(
                        store,
                        clock,
                        info.account,
                        kind,
                        collection,
                        item.body,
                    ) {
                        Ok(pim_import::Outcome::Created | pim_import::Outcome::Existing) => {
                            ItemOutcome::Stored(item.left_out)
                        }
                        Ok(pim_import::Outcome::Failed) => ItemOutcome::Failed("unusable".into()),
                        Err(crate::pim::ops::PimError::Store(e)) => return Err(e),
                        Err(e) => {
                            return Ok(Some(RunEnd::Paused(format!(
                                "The new calendar or address book cannot be used: {e}."
                            ))));
                        }
                    }
                }
                Err(outcome) => outcome,
            };
            match &outcome {
                ItemOutcome::Stored(_) => totals.done += 1,
                ItemOutcome::Failed(_) => totals.failed += 1,
                ItemOutcome::Skipped(_) => totals.skipped += 1,
                ItemOutcome::Done(..) => {}
            }
            store.finish_import_item(item.id, &outcome)?;
        }
        report(totals);
    }
}

/// Gives every folder that is selected, or has a selected folder below
/// it, a mailbox: an existing child of the parent mailbox with the same
/// name, or a new one.
async fn ensure_mailboxes<B, S, C, K>(
    backend: &mut B,
    store: &S,
    clock: &C,
    control: &K,
    folders: &[ImportFolder],
    top_parent: Option<&RemoteMailboxId>,
) -> Result<Option<RunEnd>, StoreError>
where
    B: MailBackend + MailImport,
    S: ImportStore,
    C: Clock,
    K: ImportControl,
{
    let needed: Vec<bool> = folders
        .iter()
        .map(|f| f.kind == FolderKind::Mail && (f.selected || has_selected_below(folders, f.id)))
        .collect();
    if folders
        .iter()
        .zip(&needed)
        .all(|(f, n)| !n || f.mailbox.is_some())
    {
        return Ok(None);
    }
    let mut existing: Vec<RemoteMailbox> = match retrying!(clock, control, backend.list_mailboxes())
    {
        Ok(Some(list)) => list,
        Ok(None) => return Ok(Some(RunEnd::Stopped)),
        Err(e) => return Ok(Some(RunEnd::Paused(describe(&e)))),
    };
    let mut remote: HashMap<ImportFolderId, RemoteMailboxId> = folders
        .iter()
        .filter_map(|f| f.mailbox.clone().map(|m| (f.id, m)))
        .collect();
    for (folder, needed) in folders.iter().zip(needed) {
        if !needed || folder.mailbox.is_some() {
            continue;
        }
        let parent = match folder.parent {
            None => top_parent.cloned(),
            Some(p) => match remote.get(&p) {
                Some(m) => Some(m.clone()),
                // Parents come first and are needed whenever a child is.
                None => return Ok(Some(RunEnd::Paused(describe(&MailError::NotFound)))),
            },
        };
        let found = existing
            .iter()
            .find(|m| m.parent == parent && m.name.eq_ignore_ascii_case(&folder.name))
            .map(|m| m.id.clone());
        let id = match found {
            Some(id) => id,
            None => match create_mailbox(
                backend,
                clock,
                control,
                &folder.name,
                parent.as_ref(),
                &mut existing,
            )
            .await
            {
                Ok(Some(id)) => {
                    existing.push(RemoteMailbox {
                        access: None,
                        id: id.clone(),
                        name: folder.name.clone(),
                        parent: parent.clone(),
                        role: None,
                        can_hold_emails: true,
                        total_emails: None,
                        unread_emails: None,
                    });
                    id
                }
                Ok(None) => return Ok(Some(RunEnd::Stopped)),
                Err(e) => return Ok(Some(RunEnd::Paused(describe(&e)))),
            },
        };
        store.set_import_folder_mailbox(folder.id, &id)?;
        remote.insert(folder.id, id);
    }
    Ok(None)
}

/// Creates a mailbox. When the answer is lost the mailbox may exist, so
/// before each retry the mailboxes are listed again and one with the same
/// parent and name is used instead of creating a second.
async fn create_mailbox<B, C, K>(
    backend: &mut B,
    clock: &C,
    control: &K,
    name: &str,
    parent: Option<&RemoteMailboxId>,
    existing: &mut Vec<RemoteMailbox>,
) -> Result<Option<RemoteMailboxId>, MailError>
where
    B: MailBackend + MailImport,
    C: Clock,
    K: ImportControl,
{
    let mut attempt = 0u32;
    loop {
        match backend.create_mailbox(name, parent).await {
            Ok(id) => return Ok(Some(id)),
            Err(e) if e.is_transient() => {
                attempt += 1;
                if !wait(clock, control, backoff(attempt)).await {
                    return Ok(None);
                }
                if let Ok(list) = backend.list_mailboxes().await {
                    *existing = list;
                    if let Some(m) = existing
                        .iter()
                        .find(|m| m.parent.as_ref() == parent && m.name.eq_ignore_ascii_case(name))
                    {
                        return Ok(Some(m.id.clone()));
                    }
                }
            }
            Err(e) => return Err(e),
        }
    }
}

fn has_selected_below(folders: &[ImportFolder], id: ImportFolderId) -> bool {
    folders
        .iter()
        .filter(|f| f.parent == Some(id))
        .any(|f| (f.kind == FolderKind::Mail && f.selected) || has_selected_below(folders, f.id))
}

/// The class of an item skipped because the target folder already holds
/// its `Message-ID` (D66).
pub const DUPLICATE: &str = "already in the folder";

/// Records an item as skipped because the target holds its `Message-ID`,
/// keeping the id so a resumed run counts the copy it matched.
fn skip_duplicate<S: ImportStore>(
    store: &S,
    item: &ImportItem,
    id: &str,
) -> Result<(), StoreError> {
    store.mark_import_in_flight(&[(item.id, id.to_owned())])?;
    store.finish_import_item(item.id, &ItemOutcome::Skipped(DUPLICATE.into()))
}

/// Uses up one copy of `id`; false when none is left.
fn take_copy(copies: &mut HashMap<String, u32>, id: &str) -> bool {
    match copies.get_mut(id) {
        Some(n) if *n > 0 => {
            *n -= 1;
            true
        }
        _ => false,
    }
}

/// Counts the copies of each `Message-ID` in the target folder, less one
/// for each item of the job's folder already done, which explains it.
async fn target_copies<B, S, C, K>(
    backend: &mut B,
    store: &S,
    clock: &C,
    control: &K,
    folder: ImportFolderId,
    mailbox: &RemoteMailboxId,
) -> Result<Result<HashMap<String, u32>, RunEnd>, StoreError>
where
    B: MailBackend,
    S: ImportStore,
    C: Clock,
    K: ImportControl,
{
    let mut copies: HashMap<String, u32> = HashMap::new();
    let mut page = PageRequest {
        limit: 500,
        after: None,
    };
    loop {
        let listed = match retrying!(clock, control, backend.list_emails(mailbox, &page)) {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(Err(RunEnd::Stopped)),
            Err(e) => return Ok(Err(RunEnd::Paused(describe(&e)))),
        };
        for email in listed.emails {
            if let Some(id) = email.message_id {
                *copies.entry(id).or_default() += 1;
            }
        }
        match listed.next {
            Some(next) => page.after = Some(next),
            None => break,
        }
    }
    // Items done, and items skipped as duplicates (the only skipped items
    // with a Message-ID), each explain one copy.
    for state in [ItemState::Done, ItemState::Skipped] {
        for item in store.import_items(folder, state, usize::MAX)? {
            if let Some(id) = &item.message_id {
                take_copy(&mut copies, id);
            }
        }
    }
    Ok(Ok(copies))
}

/// Settles items whose outcome is unknown: as many as there are copies of
/// their Message-ID in the mailbox are done, the rest go back to pending.
async fn reconcile<B, S, C, K>(
    backend: &mut B,
    store: &S,
    clock: &C,
    control: &K,
    folder: ImportFolderId,
    mailbox: &RemoteMailboxId,
    totals: &mut Totals,
) -> Result<Option<RunEnd>, StoreError>
where
    B: MailBackend,
    S: ImportStore,
    C: Clock,
    K: ImportControl,
{
    let in_flight = store.import_items(folder, ItemState::InFlight, usize::MAX)?;
    if in_flight.is_empty() {
        return Ok(None);
    }
    let mut on_server: HashMap<String, Vec<RemoteEmailId>> = HashMap::new();
    let mut page = PageRequest {
        limit: 500,
        after: None,
    };
    loop {
        let listed = match retrying!(clock, control, backend.list_emails(mailbox, &page)) {
            Ok(Some(p)) => p,
            Ok(None) => return Ok(Some(RunEnd::Stopped)),
            Err(MailError::Authentication) => {
                return Ok(Some(RunEnd::Paused(describe(&MailError::Authentication))));
            }
            Err(e) => return Ok(Some(RunEnd::Paused(describe(&e)))),
        };
        for email in listed.emails {
            if let Some(id) = email.message_id {
                on_server.entry(id).or_default().push(email.id);
            }
        }
        match listed.next {
            Some(next) => page.after = Some(next),
            None => break,
        }
    }
    // Copies that explain items already done, or that items skipped as
    // duplicates matched (D66), are not evidence for items still in
    // flight: two messages of the file may share a Message-ID.
    for state in [ItemState::Done, ItemState::Skipped] {
        for item in store.import_items(folder, state, usize::MAX)? {
            if let Some(copies) = item.message_id.as_ref().and_then(|m| on_server.get_mut(m)) {
                copies.pop();
            }
        }
    }
    let mut back = Vec::new();
    for item in in_flight {
        let found = item
            .message_id
            .as_ref()
            .and_then(|m| on_server.get_mut(m))
            .and_then(Vec::pop);
        match found {
            Some(id) => {
                store.finish_import_item(item.id, &ItemOutcome::Done(id, Vec::new()))?;
                totals.done += 1;
            }
            None => back.push(item.id),
        }
    }
    store.reset_import_items(&back)?;
    Ok(None)
}

/// One folder of a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderReport {
    /// Names from the target folder down, joined by `/`.
    pub path: String,
    pub selected: bool,
    pub kind: FolderKind,
    /// Items in the source folder, from the preview.
    pub source_items: u32,
    pub counts: ItemCounts,
    /// The server's total for the mailbox at the last sync.
    pub server_total: Option<u32>,
    /// `(state, class, count)`.
    pub classes: Vec<(String, String, u32)>,
    /// Why the folder could not be read.
    pub error: Option<String>,
}

/// The per-folder report of a job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReport {
    pub job: ImportJob,
    pub folders: Vec<FolderReport>,
}

/// Builds the report from the store. Server totals are as of the last sync
/// of the account.
///
/// # Errors
///
/// Fails if the job does not exist or the store fails.
pub fn report<S: Store + ImportStore>(
    store: &S,
    job: ImportJobId,
) -> Result<ImportReport, ImportError> {
    let info = store
        .import_job(job)?
        .ok_or_else(|| ImportError::Invalid("The import no longer exists.".into()))?;
    let mailboxes = store.mailboxes(info.account)?;
    let folders = store.import_folders(job)?;
    let mut paths: HashMap<ImportFolderId, String> = HashMap::new();
    let mut out = Vec::new();
    for f in &folders {
        let path = match f.parent.and_then(|p| paths.get(&p)) {
            Some(parent) => format!("{parent}/{}", f.name),
            None => f.name.clone(),
        };
        paths.insert(f.id, path.clone());
        let server_total = f.mailbox.as_ref().and_then(|m| {
            mailboxes
                .iter()
                .find(|b| &b.remote_id == m)
                .and_then(|b| b.total)
        });
        out.push(FolderReport {
            path,
            selected: f.selected,
            kind: f.kind,
            source_items: f.items,
            counts: store.import_counts(f.id)?,
            server_total,
            classes: store.import_classes(f.id)?,
            error: f.error.clone(),
        });
    }
    Ok(ImportReport {
        job: info,
        folders: out,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(key: &str, parent: Option<&str>, name: &str) -> SourceFolder {
        SourceFolder {
            key: key.into(),
            parent: parent.map(Into::into),
            name: name.into(),
            items: 0,
            selected: true,
            kind: FolderKind::Mail,
        }
    }

    #[test]
    fn sibling_names_are_made_unique() {
        let folders = vec![
            folder("1", None, "Top of Outlook data file"),
            folder("2", Some("1"), "Inbox"),
            folder("3", Some("1"), "inbox"),
            folder("4", Some("1"), "Inbox (2)"),
            folder("5", Some("2"), "Inbox"),
            folder("6", Some("1"), "  "),
        ];
        assert_eq!(
            unique_names(&folders, "Imported"),
            vec![
                "Imported",
                "Inbox",
                "inbox (2)",
                "Inbox (2) (2)",
                "Inbox",
                "Untitled"
            ]
        );
    }

    #[test]
    fn backoff_grows_and_stays() {
        assert_eq!(backoff(1), Duration::from_secs(5));
        assert_eq!(backoff(5), Duration::from_secs(120));
        assert_eq!(backoff(50), Duration::from_secs(120));
    }

    #[test]
    fn batch_classes_never_quote_server_text() {
        assert_eq!(
            batch_class(&MailError::Protocol(
                "Email/import failed: invalidArguments".into()
            )),
            "server error: invalidArguments"
        );
        assert_eq!(
            batch_class(&MailError::Protocol("bad <alice@example.test>".into())),
            "server error: protocol"
        );
    }
}
