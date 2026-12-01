//! Importing calendars and contacts from `.ics`, `.vcf` and CSV files in
//! the desktop shell (P3: importing calendars and contacts).
//!
//! The shell opens the file, keeps its path (the UI sees a token, never a
//! path), and the core reads it ([`nomailer_core::pim::import`]). The items
//! are stored and queued through the operation queue; only the new calendar
//! or address book is made directly on the server. Log lines carry counts
//! only; file names and what a file holds are never logged.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering;

use nomailer_core::backend::pim::PimKind;
use nomailer_core::model::AccountId;
use nomailer_core::pim::import::{
    self as read, ContactField, CsvMapping, CsvTable, MAX_FILE, Read, add_objects,
    ensure_collection,
};
use nomailer_core::pim::{CollectionId, PimStore, contact, event};
use serde::{Deserialize, Serialize};

use crate::import::{Imports, collection_error};
use crate::logging;
use crate::mail::{self, App, store_error};
use crate::platform::SystemClock;

/// The rows shown in a preview.
const SAMPLE: usize = 5;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FileDto {
    token: String,
    name: String,
    size: u64,
    /// `ics`, `vcf` or `csv`.
    format: &'static str,
    /// `calendar` or `contacts`: what the file holds.
    kind: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SampleDto {
    title: String,
    detail: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SkippedDto {
    class: String,
    count: u32,
}

#[derive(Serialize, Deserialize, Clone)]
#[serde(rename_all = "camelCase")]
pub struct MappingDto {
    /// The field's id, see [`ContactField::id`].
    pub field: String,
    /// The column that fills it, or none.
    pub column: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CsvDto {
    header: Vec<String>,
    rows: u32,
    mapping: Vec<MappingDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PreviewDto {
    /// Events or cards that will be imported.
    count: u32,
    skipped: Vec<SkippedDto>,
    /// Records that cannot be read, or hold no name or start.
    unreadable: u32,
    sample: Vec<SampleDto>,
    csv: Option<CsvDto>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RunDto {
    /// Stored and queued for the server.
    created: u32,
    /// Already in the destination; left alone.
    existing: u32,
    failed: u32,
    skipped: u32,
    unreadable: u32,
}

fn format_of(path: &Path) -> Option<&'static str> {
    match path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase()
        .as_str()
    {
        "ics" | "ical" | "ifb" => Some("ics"),
        "vcf" | "vcard" => Some("vcf"),
        "csv" => Some("csv"),
        _ => None,
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("file")
        .to_owned()
}

/// Lets the user pick a file of the kind (`calendar` or `contacts`).
/// `None` when the user cancels.
pub fn pick(imports: &Imports, kind: &str) -> Result<Option<FileDto>, String> {
    let dialog = rfd::FileDialog::new();
    let dialog = match kind {
        "calendar" => dialog.add_filter("iCalendar file", &["ics"]),
        "contacts" => dialog
            .add_filter("vCard or CSV file", &["vcf", "csv"])
            .add_filter("vCard file", &["vcf"])
            .add_filter("CSV file (Outlook export)", &["csv"]),
        _ => return Err("Choose calendar or contacts.".into()),
    };
    let Some(path) = dialog.pick_file() else {
        return Ok(None);
    };
    let format = format_of(&path).ok_or("Choose a .ics, .vcf or .csv file.")?;
    let size = std::fs::metadata(&path)
        .map_err(|_| "NoMailer cannot read this file.")?
        .len();
    if size > MAX_FILE {
        return Err("This file is too large to be a calendar or an address book.".into());
    }
    let token = format!("pim-{}", imports.next_token.fetch_add(1, Ordering::Relaxed));
    let dto = FileDto {
        token: token.clone(),
        name: file_name(&path),
        size,
        format,
        kind: if format == "ics" {
            "calendar"
        } else {
            "contacts"
        },
    };
    if let Ok(mut previews) = imports.previews.lock() {
        previews.insert(token, path);
    }
    Ok(Some(dto))
}

fn path_of(imports: &Imports, token: &str) -> Result<PathBuf, String> {
    imports
        .previews
        .lock()
        .ok()
        .and_then(|p| p.get(token).cloned())
        .ok_or_else(|| "Choose the file again.".to_owned())
}

/// What a file holds, ready to apply.
struct Parsed {
    kind: PimKind,
    read: Read,
    table: Option<CsvTable>,
    mapping: Option<CsvMapping>,
}

fn mapping_from(dto: &[MappingDto]) -> CsvMapping {
    CsvMapping(
        dto.iter()
            .filter_map(|m| {
                Some((
                    ContactField::from_id(&m.field)?,
                    usize::try_from(m.column?).ok()?,
                ))
            })
            .collect(),
    )
}

fn parse(
    path: &Path,
    encoding: Option<&str>,
    mapping: Option<&[MappingDto]>,
) -> Result<Parsed, String> {
    let format = format_of(path).ok_or("Choose a .ics, .vcf or .csv file.")?;
    let bytes = std::fs::read(path).map_err(|_| "NoMailer cannot read this file any more.")?;
    if bytes.len() as u64 > MAX_FILE {
        return Err("This file is too large to be a calendar or an address book.".into());
    }
    Ok(match format {
        "ics" => Parsed {
            kind: PimKind::Calendar,
            read: read::read_ics(&bytes),
            table: None,
            mapping: None,
        },
        "vcf" => Parsed {
            kind: PimKind::Contacts,
            read: read::read_vcf(&bytes),
            table: None,
            mapping: None,
        },
        _ => {
            let table = read::read_csv(&read::decode_text(&bytes, encoding));
            let mapping =
                mapping.map_or_else(|| read::suggest_mapping(&table.header), mapping_from);
            Parsed {
                kind: PimKind::Contacts,
                read: read::read_csv_contacts(&table, &mapping),
                table: Some(table),
                mapping: Some(mapping),
            }
        }
    })
}

fn sample(kind: PimKind, objects: &[serde_json::Map<String, serde_json::Value>]) -> Vec<SampleDto> {
    objects
        .iter()
        .take(SAMPLE)
        .map(|body| match kind {
            PimKind::Calendar => {
                let v = event::view(body);
                SampleDto {
                    title: if v.title.is_empty() {
                        "(No title)".into()
                    } else {
                        v.title
                    },
                    detail: v
                        .start
                        .map(|s| s.replace('T', " ").trim_end_matches(":00").to_owned())
                        .unwrap_or_default(),
                }
            }
            PimKind::Contacts => {
                let v = contact::view(body);
                SampleDto {
                    title: v.display_name,
                    detail: v
                        .emails
                        .first()
                        .map(|e| e.address.clone())
                        .unwrap_or_default(),
                }
            }
        })
        .collect()
}

/// Reads the file and says what an import would do. For a CSV file,
/// `mapping` overrides the one the header suggests and `encoding` the text
/// encoding.
pub fn preview(
    imports: &Imports,
    token: &str,
    encoding: Option<&str>,
    mapping: Option<&[MappingDto]>,
) -> Result<PreviewDto, String> {
    let path = path_of(imports, token)?;
    let parsed = parse(&path, encoding, mapping)?;
    logging::info(
        "import",
        &format!(
            "previewed a calendar or contacts file: {} items, {} skipped, {} unreadable",
            parsed.read.objects.len(),
            parsed.read.skipped.values().sum::<u32>(),
            parsed.read.unreadable
        ),
    );
    let csv = match (&parsed.table, &parsed.mapping) {
        (Some(table), Some(mapping)) => Some(CsvDto {
            header: table.header.clone(),
            rows: u32::try_from(table.rows.len()).unwrap_or(u32::MAX),
            mapping: ContactField::ALL
                .iter()
                .map(|f| MappingDto {
                    field: f.id().to_owned(),
                    column: mapping.0.get(f).and_then(|i| u32::try_from(*i).ok()),
                })
                .collect(),
        }),
        _ => None,
    };
    Ok(PreviewDto {
        count: u32::try_from(parsed.read.objects.len()).unwrap_or(u32::MAX),
        skipped: parsed
            .read
            .skipped
            .iter()
            .map(|(class, count)| SkippedDto {
                class: class.clone(),
                count: *count,
            })
            .collect::<Vec<_>>(),
        unreadable: parsed.read.unreadable,
        sample: sample(parsed.kind, &parsed.read.objects),
        csv,
    })
}

/// Imports the file into an existing calendar or address book
/// (`collection`), or into a new one named `new_name`.
#[allow(clippy::too_many_arguments)]
pub async fn run(
    app: &Arc<App>,
    imports: &Imports,
    token: &str,
    account: AccountId,
    collection: Option<i64>,
    new_name: Option<&str>,
    encoding: Option<&str>,
    mapping: Option<&[MappingDto]>,
) -> Result<RunDto, String> {
    let path = path_of(imports, token)?;
    let parsed = parse(&path, encoding, mapping)?;
    if parsed.read.objects.is_empty() {
        return Err("The file holds nothing that can be imported.".into());
    }
    let kind = parsed.kind;
    let target = match (
        collection,
        new_name.map(str::trim).filter(|n| !n.is_empty()),
    ) {
        (Some(id), _) => {
            let c = app
                .store
                .collection(CollectionId(id))
                .map_err(|e| store_error(&e))?
                .filter(|c| c.account == account && c.kind == kind)
                .ok_or("The calendar or address book no longer exists.")?;
            if !c.may_write {
                return Err(
                    "This calendar or address book cannot be changed. Choose another.".into(),
                );
            }
            c.id
        }
        (None, Some(name)) => {
            let mut backend = mail::connect_account(app, account)
                .await
                .map_err(|e| e.message)?;
            ensure_collection(&mut backend, &app.store, account, kind, name)
                .await
                .map_err(|e| collection_error(&e))?
        }
        (None, None) => {
            return Err(match kind {
                PimKind::Calendar => "Choose a calendar or enter a name for a new one.",
                PimKind::Contacts => "Choose an address book or enter a name for a new one.",
            }
            .into());
        }
    };
    let skipped: u32 = parsed.read.skipped.values().sum();
    let unreadable = parsed.read.unreadable;
    let added = add_objects(
        &app.store,
        &SystemClock,
        account,
        kind,
        target,
        parsed.read.objects,
    )
    .map_err(|e| match e {
        nomailer_core::pim::ops::PimError::Store(e) => store_error(&e),
        nomailer_core::pim::ops::PimError::ReadOnly => {
            "This calendar or address book cannot be changed. Choose another.".to_owned()
        }
        other => format!("The import stopped: {other}."),
    })?;
    app.wake_queue();
    logging::info(
        "import",
        &format!(
            "file import: created={} existing={} failed={} skipped={} unreadable={}",
            added.created, added.existing, added.failed, skipped, unreadable
        ),
    );
    Ok(RunDto {
        created: added.created,
        existing: added.existing,
        failed: added.failed,
        skipped,
        unreadable,
    })
}
