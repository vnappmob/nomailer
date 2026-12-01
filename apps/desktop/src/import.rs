//! PST import in the desktop shell (P2: PST import, D30).
//!
//! The shell opens the file, keeps its path (the UI sees a token, never a
//! path, as for attachments), and runs the core's import job on a thread of
//! its own: the PST reader is single-threaded (`Rc`), so the file is opened
//! and read on that thread only. Progress goes to the UI as the
//! `import-progress` event. Log lines carry counts and classes only; file
//! paths, folder names and message content are never logged.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use nomailer_core::backend::import::MailImport;
use nomailer_core::backend::pim::{PimBackend, PimKind};
use nomailer_core::import::{
    self, FolderKind as JobKind, ImportControl, ImportJob, ImportJobId, ImportProgress,
    ImportReport, ImportSource, ImportStore, JobState, NewImportJob, RunEnd, SourceFolder,
    SourceItem, SourceMessage, SourcePim,
};
use nomailer_core::model::{AccountId, MailboxId};
use nomailer_core::pim::import::{CollectionError, ensure_collection};
use nomailer_core::shell::{Clock, Store};
use nomailer_import_pst::bag::prop;
use nomailer_import_pst::pim::{is_appointment_class, is_contact_class};
use nomailer_import_pst::{
    FolderInfo, FolderKind, Format, Outcome, PimOutcome, PstFile, convert, convert_pim, fingerprint,
};
use serde::Serialize;
use tauri::{AppHandle, Emitter};

use crate::logging;
use crate::mail::{self, App, store_error};
use crate::platform::SystemClock;

pub const IMPORT_PROGRESS: &str = "import-progress";

/// Files the user picked, by token, and the job that is running.
#[derive(Default)]
pub struct Imports {
    pub(crate) previews: Mutex<HashMap<String, PathBuf>>,
    pub(crate) next_token: AtomicU64,
    running: Mutex<Option<(ImportJobId, Arc<AtomicBool>)>>,
}

impl Imports {
    fn running_job(&self) -> Option<ImportJobId> {
        self.running
            .lock()
            .ok()
            .and_then(|r| r.as_ref().map(|(j, _)| *j))
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFolderDto {
    key: String,
    parent: Option<String>,
    name: String,
    depth: u32,
    items: u32,
    /// Items of the folder's own kind that are imported: messages,
    /// appointments or contacts.
    mail_items: u32,
    /// `mail`, `calendar`, `contacts` or `other`.
    kind: &'static str,
    /// For `other`, the container class.
    other_kind: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewDto {
    token: String,
    name: String,
    size: u64,
    format: &'static str,
    folders: Vec<PreviewFolderDto>,
}

fn folder_dto(f: &FolderInfo) -> PreviewFolderDto {
    PreviewFolderDto {
        key: f.id.to_string(),
        parent: f.parent.map(|p| p.to_string()),
        name: f.name.clone(),
        depth: f.depth,
        items: f.items,
        mail_items: f.mail_items,
        kind: match &f.kind {
            FolderKind::Mail => "mail",
            FolderKind::Calendar => "calendar",
            FolderKind::Contacts => "contacts",
            FolderKind::Other(_) => "other",
        },
        other_kind: match &f.kind {
            FolderKind::Other(class) => Some(class.clone()),
            _ => None,
        },
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("Outlook data file")
        .to_owned()
}

fn open_error(e: &nomailer_import_pst::ReadError) -> String {
    logging::warn("import", &format!("cannot open a PST file: {e}"));
    "NoMailer cannot read this file. It may not be an Outlook data file (.pst), or it may be damaged. OST files cannot be imported.".into()
}

/// Lets the user pick a PST file and returns its folder tree. `None` when
/// the user cancels.
pub fn pick(imports: &Imports) -> Result<Option<PreviewDto>, String> {
    let Some(path) = rfd::FileDialog::new()
        .add_filter("Outlook data file", &["pst"])
        .pick_file()
    else {
        return Ok(None);
    };
    let pst = PstFile::open(&path).map_err(|e| open_error(&e))?;
    let folders = pst.folders().map_err(|e| open_error(&e))?;
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let token = format!("pst-{}", imports.next_token.fetch_add(1, Ordering::Relaxed));
    let preview = PreviewDto {
        token: token.clone(),
        name: file_name(&path),
        size,
        format: match pst.format() {
            Format::Unicode => "Unicode",
            Format::Ansi => "ANSI",
        },
        folders: folders.iter().map(folder_dto).collect(),
    };
    logging::info(
        "import",
        &format!(
            "previewed a PST file: {} bytes, {} folders, {} items",
            size,
            folders.len(),
            folders.iter().map(|f| u64::from(f.items)).sum::<u64>()
        ),
    );
    if let Ok(mut previews) = imports.previews.lock() {
        previews.insert(token, path);
    }
    Ok(Some(preview))
}

/// The names of what the import creates: a mail folder, a calendar and an
/// address book. A name is needed only for what the chosen folders hold.
pub struct Targets<'a> {
    pub mail: &'a str,
    pub calendar: &'a str,
    pub contacts: &'a str,
}

/// Creates the job for the picked file and starts it.
pub fn start(
    app: &Arc<App>,
    imports: &Arc<Imports>,
    handle: &AppHandle,
    token: &str,
    account: AccountId,
    selected: &[String],
    targets: &Targets<'_>,
) -> Result<i64, String> {
    let path = imports
        .previews
        .lock()
        .ok()
        .and_then(|p| p.get(token).cloned())
        .ok_or("Choose the file again.")?;
    if imports.running_job().is_some() {
        return Err("Another import is running.".into());
    }
    let pst = PstFile::open(&path).map_err(|e| open_error(&e))?;
    let folders = pst.folders().map_err(|e| open_error(&e))?;
    let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
    let print = fingerprint(&path).map_err(|_| "NoMailer cannot read this file any more.")?;
    let source: Vec<SourceFolder> = folders
        .iter()
        .map(|f| SourceFolder {
            key: f.id.to_string(),
            parent: f.parent.map(|p| p.to_string()),
            name: f.name.clone(),
            items: f.items,
            selected: !matches!(f.kind, FolderKind::Other(_))
                && selected.contains(&f.id.to_string()),
            kind: match f.kind {
                FolderKind::Calendar => JobKind::Events,
                FolderKind::Contacts => JobKind::Contacts,
                _ => JobKind::Mail,
            },
        })
        .collect();
    let job = import::create_job(
        &app.store,
        SystemClock.now_unix_millis(),
        &NewImportJob {
            account,
            locator: path.to_string_lossy().into_owned(),
            name: file_name(&path),
            size,
            fingerprint: format!("{print:016x}"),
            target: targets.mail.to_owned(),
            calendar_target: Some(targets.calendar.to_owned()),
            contacts_target: Some(targets.contacts.to_owned()),
        },
        &source,
    )
    .map_err(|e| match e {
        import::ImportError::Store(e) => store_error(&e),
        import::ImportError::Invalid(why) => why,
    })?;
    drop(pst);
    spawn(Arc::clone(app), Arc::clone(imports), handle.clone(), job)?;
    Ok(job.0)
}

/// Starts a paused or interrupted job again.
pub fn resume(
    app: &Arc<App>,
    imports: &Arc<Imports>,
    handle: &AppHandle,
    job: ImportJobId,
) -> Result<(), String> {
    let info = app
        .store
        .import_job(job)
        .map_err(|e| store_error(&e))?
        .ok_or("The import no longer exists.")?;
    if info.state == JobState::Done {
        return Err("This import is finished.".into());
    }
    spawn(Arc::clone(app), Arc::clone(imports), handle.clone(), job)
}

/// The messages of a job that imports one opened `.eml` file: a single
/// folder with a single item.
struct EmlSource {
    raw: Vec<u8>,
    fingerprint: String,
}

impl ImportSource for EmlSource {
    fn items(&mut self, _folder: &str) -> Result<Vec<String>, String> {
        Ok(vec!["0".into()])
    }

    fn read(&mut self, _item: &str) -> SourceItem {
        let (id, date) = nomailer_core::message::identity(&self.raw);
        SourceItem::Mail(SourceMessage {
            raw: self.raw.clone(),
            // A message without an id gets one that is the same every time
            // the file is read, so importing it twice is noticed.
            message_id: id
                .unwrap_or_else(|| format!("eml.{}@import.nomailer.invalid", self.fingerprint)),
            keywords: vec!["$seen".into()],
            received_at: date,
            left_out: Vec::new(),
        })
    }
}

/// Prefix of the locator of a job that imports a `.eml` file.
const EML_LOCATOR: &str = "eml:";

/// Imports an opened message file into an existing mailbox with the import
/// job (D42): a job of one message whose folder is the chosen mailbox, run
/// like any other so a lost answer is retried, a copy already there is
/// noticed and an unreachable server pauses the job instead of losing it.
/// Waits until the job ends and returns what happened.
pub fn import_eml(
    app: &Arc<App>,
    imports: &Arc<Imports>,
    handle: &AppHandle,
    path: &Path,
    raw: &[u8],
    mailbox: MailboxId,
) -> Result<EmlImportDto, String> {
    if imports.running_job().is_some() {
        return Err("Another import is running. Wait for it to finish, then try again.".into());
    }
    let target = app
        .store
        .mailbox(mailbox)
        .map_err(|e| store_error(&e))?
        .ok_or("That folder no longer exists.")?;
    // Only some servers can take a message file as it is (JMAP `Email/import`);
    // the others are told so before anything is created.
    let supported = tauri::async_runtime::handle()
        .block_on(async {
            mail::connect_account(app, target.account)
                .await
                .map(|b| b.import_supported())
        })
        .map_err(|e| e.message)?;
    if !supported {
        return Err(
            "This account's server cannot import a message file. Save a copy and add it to the folder with your other mail program, or use an account on a JMAP server."
                .into(),
        );
    }
    let folder = SourceFolder {
        key: "eml".into(),
        parent: None,
        name: target.name.clone(),
        items: 1,
        selected: true,
        kind: JobKind::Mail,
    };
    let job = import::create_job(
        &app.store,
        SystemClock.now_unix_millis(),
        &NewImportJob {
            account: target.account,
            locator: format!("{EML_LOCATOR}{}", path.to_string_lossy()),
            name: file_name(path),
            size: raw.len() as u64,
            fingerprint: crate::eml::fingerprint(raw),
            target: target.name.clone(),
            calendar_target: None,
            contacts_target: None,
        },
        &[folder],
    )
    .map_err(|e| match e {
        import::ImportError::Store(e) => store_error(&e),
        import::ImportError::Invalid(why) => why,
    })?;
    // The job's one folder is the mailbox the user chose, not a new one.
    let folders = app.store.import_folders(job).map_err(|e| store_error(&e))?;
    let first = folders.first().ok_or("The import has no folder.")?;
    app.store
        .set_import_folder_mailbox(first.id, &target.remote_id)
        .map_err(|e| store_error(&e))?;
    spawn(Arc::clone(app), Arc::clone(imports), handle.clone(), job)?;
    // The job runs on a thread of its own; one message takes a moment.
    let started = std::time::Instant::now();
    while imports.running_job() == Some(job) {
        if started.elapsed() > std::time::Duration::from_secs(120) {
            return Ok(EmlImportDto::paused(
                "The server is slow to answer. The import continues in the background; see Settings, Import.",
            ));
        }
        std::thread::sleep(std::time::Duration::from_millis(100));
    }
    let report = import::report(&app.store, job).map_err(|e| e.to_string())?;
    Ok(EmlImportDto::from_report(&report))
}

/// What importing an opened message did.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EmlImportDto {
    /// `imported`, `exists` (the folder already had it) or `paused`.
    outcome: &'static str,
    message: Option<String>,
}

impl EmlImportDto {
    fn paused(why: &str) -> Self {
        Self {
            outcome: "paused",
            message: Some(why.to_owned()),
        }
    }

    fn from_report(report: &ImportReport) -> Self {
        let counts = report.folders.first().map(|f| &f.counts);
        let failed = counts.map_or(0, |c| c.failed);
        let skipped = counts.map_or(0, |c| c.skipped);
        if report.job.state == JobState::Done && failed == 0 && skipped == 0 {
            return Self {
                outcome: "imported",
                message: None,
            };
        }
        if report.job.state == JobState::Done {
            let class = report
                .folders
                .first()
                .and_then(|f| {
                    f.classes
                        .iter()
                        .find(|c| c.0 == "failed" || c.0 == "skipped")
                })
                .map_or_else(String::new, |c| c.1.clone());
            return Self {
                outcome: "paused",
                message: Some(format!(
                    "The server did not accept this message{}.",
                    if class.is_empty() {
                        String::new()
                    } else {
                        format!(" ({class})")
                    }
                )),
            };
        }
        Self::paused(
            report
                .job
                .error
                .as_deref()
                .unwrap_or("The import was interrupted. See Settings, Import to resume it."),
        )
    }
}

/// Asks the running job to stop after the current batch.
pub fn stop(imports: &Imports, job: ImportJobId) {
    if let Ok(running) = imports.running.lock()
        && let Some((j, flag)) = running.as_ref()
        && *j == job
    {
        flag.store(true, Ordering::Relaxed);
    }
}

/// Removes a job that is not running. Mail already imported stays.
pub fn discard(app: &App, imports: &Imports, job: ImportJobId) -> Result<(), String> {
    if imports.running_job() == Some(job) {
        return Err("Stop the import first.".into());
    }
    app.store
        .delete_import_job(job)
        .map_err(|e| store_error(&e))
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobDto {
    id: i64,
    account_id: i64,
    /// `pst`, `eml`, `upload` or `copy` (card ux-61), so the page words
    /// the source.
    kind: &'static str,
    /// For a copy: the account the folder is copied from.
    source_account_id: Option<i64>,
    name: String,
    size: u64,
    target: String,
    state: &'static str,
    /// Running in this app run now. A `running` job that is not active was
    /// interrupted.
    active: bool,
    error: Option<String>,
    total: u32,
    done: u32,
    failed: u32,
    skipped: u32,
}

fn job_dto(report: &ImportReport, active: bool) -> JobDto {
    let job: &ImportJob = &report.job;
    let selected = report.folders.iter().filter(|f| f.selected);
    let (mut total, mut done, mut failed, mut skipped) = (0, 0, 0, 0);
    for f in selected {
        total += f.source_items;
        done += f.counts.done;
        failed += f.counts.failed;
        skipped += f.counts.skipped;
    }
    let copied_from = nomailer_core::copy::parse_locator(&job.locator).map(|(a, _)| a.0);
    let kind = if copied_from.is_some() {
        "copy"
    } else if job.locator.starts_with(EML_LOCATOR) {
        "eml"
    } else if job.locator.starts_with(crate::upload::LOCATOR) {
        "upload"
    } else {
        "pst"
    };
    JobDto {
        id: job.id.0,
        account_id: job.account.0,
        kind,
        source_account_id: copied_from,
        name: job.name.clone(),
        size: job.size,
        target: job.target.clone(),
        state: job.state.as_str(),
        active,
        error: job.error.clone(),
        total,
        done,
        failed,
        skipped,
    }
}

pub fn jobs(app: &App, imports: &Imports) -> Result<Vec<JobDto>, String> {
    let running = imports.running_job();
    let mut out = Vec::new();
    for job in app.store.import_jobs().map_err(|e| store_error(&e))? {
        let report = import::report(&app.store, job.id).map_err(|e| e.to_string())?;
        out.push(job_dto(&report, running == Some(job.id)));
    }
    Ok(out)
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClassDto {
    state: String,
    class: String,
    count: u32,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FolderReportDto {
    path: String,
    kind: &'static str,
    selected: bool,
    source_items: u32,
    imported: u32,
    skipped: u32,
    failed: u32,
    waiting: u32,
    server_total: Option<u32>,
    error: Option<String>,
    classes: Vec<ClassDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReportDto {
    job: JobDto,
    folders: Vec<FolderReportDto>,
}

pub fn report(app: &App, imports: &Imports, job: ImportJobId) -> Result<ReportDto, String> {
    let report = import::report(&app.store, job).map_err(|e| e.to_string())?;
    let active = imports.running_job() == Some(job);
    Ok(ReportDto {
        job: job_dto(&report, active),
        folders: report
            .folders
            .iter()
            .map(|f| FolderReportDto {
                path: f.path.clone(),
                kind: f.kind.as_str(),
                selected: f.selected,
                source_items: f.source_items,
                imported: f.counts.done,
                skipped: f.counts.skipped,
                failed: f.counts.failed,
                waiting: f.counts.pending + f.counts.in_flight,
                server_total: f.server_total,
                error: f.error.clone(),
                classes: f
                    .classes
                    .iter()
                    .map(|(state, class, count)| ClassDto {
                        state: state.clone(),
                        class: class.clone(),
                        count: *count,
                    })
                    .collect(),
            })
            .collect(),
    })
}

/// Reads items from the open file and converts them.
pub(crate) struct PstSource {
    pst: PstFile,
    /// Part of the Message-ID given to items that have none: the file's
    /// fingerprint.
    file: u64,
}

impl PstSource {
    pub(crate) fn new(pst: PstFile, file: u64) -> Self {
        Self { pst, file }
    }
}

impl ImportSource for PstSource {
    fn items(&mut self, folder: &str) -> Result<Vec<String>, String> {
        let id: u32 = folder
            .parse()
            .map_err(|_| "folder: invalid key".to_owned())?;
        self.pst
            .items(id)
            .map(|ids| ids.iter().map(u32::to_string).collect())
            .map_err(|e| e.0)
    }

    fn read(&mut self, item: &str) -> SourceItem {
        let Ok(id) = item.parse::<u32>() else {
            return SourceItem::Failed("message: invalid key".into());
        };
        let bag = match self.pst.message(id) {
            Ok(bag) => bag,
            Err(e) => return SourceItem::Failed(e.0),
        };
        let fallback = format!("pst.{:016x}.{id:08x}@import.nomailer.invalid", self.file);
        let class = bag.props.text(prop::MESSAGE_CLASS).unwrap_or("");
        if is_appointment_class(class) || is_contact_class(class) {
            return match convert_pim(&bag, &fallback) {
                PimOutcome::Event(i) => SourceItem::Event(pim_item(i)),
                PimOutcome::Contact(i) => SourceItem::Contact(pim_item(i)),
                PimOutcome::Skip(class) => SourceItem::Skip(class),
                PimOutcome::Failed(class) => SourceItem::Failed(class),
            };
        }
        match convert(&bag, &fallback) {
            Outcome::NotMail(class) => SourceItem::Skip(class),
            Outcome::Mail(c) => SourceItem::Mail(SourceMessage {
                raw: c.raw,
                message_id: c.message_id,
                keywords: c.keywords.iter().map(|k| (*k).to_owned()).collect(),
                received_at: c.received_at,
                left_out: c.left_out.iter().map(|k| (*k).to_owned()).collect(),
            }),
        }
    }
}

fn pim_item(item: nomailer_import_pst::PimItem) -> SourcePim {
    SourcePim {
        body: item.body,
        left_out: item.left_out.iter().map(|k| (*k).to_owned()).collect(),
    }
}

#[derive(Serialize, Clone)]
#[serde(rename_all = "camelCase")]
struct ProgressDto {
    job: i64,
    state: &'static str,
    active: bool,
    total: u32,
    done: u32,
    failed: u32,
    skipped: u32,
    folder: u32,
    folders: u32,
    folder_name: String,
    waiting: bool,
}

struct Control {
    stop: Arc<AtomicBool>,
    handle: AppHandle,
}

impl ImportControl for Control {
    fn stop_requested(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    fn progress(&self, p: &ImportProgress) {
        let _ = self.handle.emit(
            IMPORT_PROGRESS,
            ProgressDto {
                job: p.job.0,
                state: p.state.as_str(),
                active: true,
                total: p.total,
                done: p.done,
                failed: p.failed,
                skipped: p.skipped,
                folder: p.folder,
                folders: p.folders,
                folder_name: p.folder_name.clone(),
                waiting: p.waiting,
            },
        );
    }
}

pub(crate) fn spawn(
    app: Arc<App>,
    imports: Arc<Imports>,
    handle: AppHandle,
    job: ImportJobId,
) -> Result<(), String> {
    let stop = Arc::new(AtomicBool::new(false));
    {
        let mut running = imports
            .running
            .lock()
            .map_err(|_| "NoMailer hit an internal error; restart it.".to_owned())?;
        if running.is_some() {
            return Err("Another import is running.".into());
        }
        *running = Some((job, Arc::clone(&stop)));
    }
    let worker_imports = Arc::clone(&imports);
    let spawned = std::thread::Builder::new()
        .name("pst-import".into())
        .spawn(move || {
            let imports = worker_imports;
            let started = SystemClock.now_unix_millis();
            let end = work(&app, &handle, job, stop);
            if let Ok(mut running) = imports.running.lock() {
                *running = None;
            }
            let report = import::report(&app.store, job).ok();
            if let Some(report) = &report {
                let dto = job_dto(report, false);
                logging::info(
                    "import",
                    &format!(
                        "job {}: {} after {} s: done={} failed={} skipped={} of {}",
                        job.0,
                        match &end {
                            Ok(RunEnd::Done) => "done",
                            Ok(RunEnd::Stopped) => "stopped",
                            Ok(RunEnd::Paused(_)) | Err(_) => "paused",
                        },
                        (SystemClock.now_unix_millis() - started) / 1000,
                        dto.done,
                        dto.failed,
                        dto.skipped,
                        dto.total
                    ),
                );
                let _ = handle.emit(
                    IMPORT_PROGRESS,
                    ProgressDto {
                        job: job.0,
                        state: dto.state,
                        active: false,
                        total: dto.total,
                        done: dto.done,
                        failed: dto.failed,
                        skipped: dto.skipped,
                        folder: 0,
                        folders: 0,
                        folder_name: String::new(),
                        waiting: false,
                    },
                );
                // Show the new folders and their totals.
                let account = report.job.account;
                if tauri::async_runtime::handle()
                    .block_on(mail::sync(&app, account))
                    .is_ok()
                {
                    let _ = handle.emit(crate::push::MAIL_CHANGED, account.0);
                }
            }
        });
    if spawned.is_err() {
        if let Ok(mut running) = imports.running.lock() {
            *running = None;
        }
        return Err("NoMailer could not start the import; try again.".into());
    }
    Ok(())
}

/// Opens the file, checks it is the same one, and runs the job.
fn work(
    app: &App,
    handle: &AppHandle,
    job: ImportJobId,
    stop: Arc<AtomicBool>,
) -> Result<RunEnd, String> {
    let pause = |why: &str| {
        let _ = app.store.set_import_job_state(
            job,
            JobState::Paused,
            Some(why),
            SystemClock.now_unix_millis(),
        );
        Err(why.to_owned())
    };
    let info = match app.store.import_job(job) {
        Ok(Some(info)) => info,
        _ => return Err("The import no longer exists.".into()),
    };
    if let Some(file) = info.locator.strip_prefix(EML_LOCATOR) {
        return work_eml(app, handle, job, &info, Path::new(file), stop);
    }
    // A folder copied from another account (card ux-61, D66).
    if info.locator.starts_with(nomailer_core::copy::LOCATOR) {
        let control = Control {
            stop,
            handle: handle.clone(),
        };
        return crate::copy::work(app, &info, &control);
    }
    // Local mail uploaded to the server (card ux-41, slice 5).
    if let Some(mode) = info.locator.strip_prefix(crate::upload::LOCATOR) {
        let control = Control {
            stop,
            handle: handle.clone(),
        };
        return crate::upload::work(app, &info, mode, &control);
    }
    let path = PathBuf::from(&info.locator);
    let same = std::fs::metadata(&path).is_ok_and(|m| m.len() == info.size)
        && fingerprint(&path).is_ok_and(|f| format!("{f:016x}") == info.fingerprint);
    if !same {
        return pause(
            "The file is missing or has changed since the import started. Put it back where it was, then resume.",
        );
    }
    let pst = match PstFile::open(&path) {
        Ok(pst) => pst,
        Err(e) => return pause(&open_error(&e)),
    };
    let file = fingerprint(&path).unwrap_or(0);
    let mut source = PstSource::new(pst, file);
    let wants = |kind: JobKind| {
        app.store
            .import_folders(job)
            .is_ok_and(|f| f.iter().any(|f| f.selected && f.kind == kind))
    };
    let control = Control {
        stop,
        handle: handle.clone(),
    };
    tauri::async_runtime::handle().block_on(async {
        let mut backend = match mail::connect_account(app, info.account).await {
            Ok(b) => b,
            Err(e) => return pause(&e.message),
        };
        for (kind, folder_kind, name, have) in [
            (
                PimKind::Calendar,
                JobKind::Events,
                &info.calendar_target,
                info.calendar_collection,
            ),
            (
                PimKind::Contacts,
                JobKind::Contacts,
                &info.contacts_target,
                info.contacts_collection,
            ),
        ] {
            if have.is_some() || !wants(folder_kind) {
                continue;
            }
            let Some(name) = name else {
                return pause("The new calendar or address book has no name.");
            };
            if backend.pim_capabilities(kind).is_none() {
                return pause("This account cannot store calendars or contacts.");
            }
            match ensure_collection(&mut backend, &app.store, info.account, kind, name).await {
                Ok(id) => app
                    .store
                    .set_import_job_collection(job, kind, id)
                    .map_err(|e| store_error(&e))?,
                Err(e) => return pause(&collection_error(&e)),
            }
        }
        import::run(
            &mut backend,
            &app.store,
            &mut source,
            &SystemClock,
            &control,
            job,
        )
        .await
        .map_err(|e| store_error(&e))
    })
}

/// Runs a job that imports one `.eml` file.
fn work_eml(
    app: &App,
    handle: &AppHandle,
    job: ImportJobId,
    info: &ImportJob,
    path: &Path,
    stop: Arc<AtomicBool>,
) -> Result<RunEnd, String> {
    let pause = |why: &str| {
        let _ = app.store.set_import_job_state(
            job,
            JobState::Paused,
            Some(why),
            SystemClock.now_unix_millis(),
        );
        Err(why.to_owned())
    };
    let raw = match std::fs::read(path) {
        Ok(raw) if crate::eml::fingerprint(&raw) == info.fingerprint => raw,
        _ => {
            return pause(
                "The file is missing or has changed since the import started. Put it back where it was, then resume.",
            );
        }
    };
    let mut source = EmlSource {
        fingerprint: info.fingerprint.clone(),
        raw,
    };
    let control = Control {
        stop,
        handle: handle.clone(),
    };
    tauri::async_runtime::handle().block_on(async {
        let mut backend = match mail::connect_account(app, info.account).await {
            Ok(b) => b,
            Err(e) => return pause(&e.message),
        };
        import::run(
            &mut backend,
            &app.store,
            &mut source,
            &SystemClock,
            &control,
            job,
        )
        .await
        .map_err(|e| store_error(&e))
    })
}

/// User-facing text for a calendar or address book that could not be made.
pub(crate) fn collection_error(e: &CollectionError) -> String {
    match e {
        CollectionError::Backend(nomailer_core::backend::mail::MailError::Authentication) => {
            "The server refused the username or password. Check them, then resume the import."
                .into()
        }
        CollectionError::Backend(nomailer_core::backend::mail::MailError::Rejected(_)) => {
            "The server would not create the calendar or address book. Choose another name or ask the server's administrator."
                .into()
        }
        CollectionError::Backend(nomailer_core::backend::mail::MailError::Unsupported(_)) => {
            "This account cannot create calendars or address books.".into()
        }
        CollectionError::Backend(_) => {
            "The server could not be reached to create the calendar or address book. Try again."
                .into()
        }
        CollectionError::Store(e) => store_error(e),
        CollectionError::Missing => {
            "The server did not list the new calendar or address book. Try again.".into()
        }
    }
}
