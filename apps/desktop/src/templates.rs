//! Templates and quick text in the desktop shell (card ux-57, D62): the
//! commands over `nomailer_core::templates`. The core does the work; this
//! module reads the store, asks where files go and wakes the queue.

use std::sync::Arc;

use nomailer_core::compose::format_addresses;
use nomailer_core::model::AccountId;
use nomailer_core::shell::Store;
use nomailer_core::templates::{self, Template, TemplateId, TemplateInput, TemplateKind};
use serde::{Deserialize, Serialize};
use tauri::State;

use crate::commands::blocking;
use crate::mail::{App, queue_error, store_error};
use crate::platform::{OsRandom, SystemClock};

type AppState<'a> = State<'a, Arc<App>>;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateDto {
    id: i64,
    account_id: i64,
    kind: &'static str,
    name: String,
    subject: String,
    html: String,
    to: String,
    cc: String,
    bcc: String,
    trigger: Option<String>,
    updated: i64,
}

impl From<Template> for TemplateDto {
    fn from(t: Template) -> Self {
        Self {
            id: t.id.0,
            account_id: t.account.0,
            kind: t.kind.as_str(),
            name: t.name,
            subject: t.subject,
            html: t.html,
            to: format_addresses(&t.to),
            cc: format_addresses(&t.cc),
            bcc: format_addresses(&t.bcc),
            trigger: t.trigger,
            updated: t.updated,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplatesDto {
    templates: Vec<TemplateDto>,
    /// Items whose save is waiting for the server.
    pending: Vec<i64>,
    /// Why the last save was refused.
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TemplateInputDto {
    kind: String,
    name: String,
    subject: String,
    html: String,
    to: String,
    cc: String,
    bcc: String,
    trigger: Option<String>,
}

impl TemplateInputDto {
    fn into_core(self) -> Result<TemplateInput, String> {
        Ok(TemplateInput {
            kind: TemplateKind::parse(&self.kind).ok_or("Unknown kind of template.")?,
            name: self.name,
            subject: self.subject,
            html: self.html,
            to: self.to,
            cc: self.cc,
            bcc: self.bcc,
            trigger: self.trigger,
        })
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportedTemplatesDto {
    imported: usize,
    skipped: usize,
}

#[tauri::command]
pub fn get_templates(app: AppState<'_>, account_id: i64) -> Result<TemplatesDto, String> {
    let view = templates::view(&app.store, AccountId(account_id)).map_err(|e| queue_error(&e))?;
    Ok(TemplatesDto {
        templates: view.templates.into_iter().map(Into::into).collect(),
        pending: view.pending.into_iter().map(|i| i.0).collect(),
        error: view.error,
    })
}

#[tauri::command]
pub fn save_template(
    app: AppState<'_>,
    account_id: i64,
    template_id: Option<i64>,
    input: TemplateInputDto,
) -> Result<i64, String> {
    let input = input.into_core()?;
    let id = templates::save(
        &app.store,
        &SystemClock,
        &OsRandom,
        AccountId(account_id),
        template_id.map(TemplateId),
        &input,
    )
    .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(id.0)
}

#[tauri::command]
pub fn delete_template(app: AppState<'_>, template_id: i64) -> Result<(), String> {
    templates::delete(&app.store, &SystemClock, TemplateId(template_id))
        .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

#[tauri::command]
pub fn dismiss_template_failure(app: AppState<'_>, account_id: i64) -> Result<(), String> {
    templates::dismiss_failure(&app.store, AccountId(account_id)).map_err(|e| queue_error(&e))
}

/// Saves an item as an `.eml` file where the user chooses. `None` when the
/// user cancels; otherwise the name written.
#[tauri::command]
pub async fn export_template(
    app: AppState<'_>,
    template_id: i64,
) -> Result<Option<String>, String> {
    let app = Arc::clone(&app);
    blocking(move || {
        let id = TemplateId(template_id);
        let item = app
            .store
            .template(id)
            .map_err(|e| store_error(&e))?
            .ok_or("This template no longer exists.")?;
        let raw = templates::export(&app.store, id).map_err(|e| queue_error(&e))?;
        let stem = nomailer_core::export::export_file_name(&item.name, "Template", "eml");
        let Some(path) = rfd::FileDialog::new()
            .set_file_name(&stem)
            .add_filter("Message", &["eml"])
            .save_file()
        else {
            return Ok(None);
        };
        std::fs::write(&path, &raw).map_err(|e| format!("Cannot save the file: {e}"))?;
        crate::logging::info("templates", "exported one item");
        Ok(Some(
            path.file_name()
                .and_then(|n| n.to_str())
                .map_or(stem, nomailer_core::attachment::safe_file_name),
        ))
    })
    .await
}

/// Lets the user pick `.eml` files and makes items of them. `None` when the
/// user cancels.
#[tauri::command]
pub async fn import_templates(
    app: AppState<'_>,
    account_id: i64,
) -> Result<Option<ImportedTemplatesDto>, String> {
    let app = Arc::clone(&app);
    let result = blocking(move || {
        let Some(paths) = rfd::FileDialog::new()
            .add_filter("Message", &["eml"])
            .pick_files()
        else {
            return Ok(None);
        };
        let mut files = Vec::new();
        for path in paths {
            let size = std::fs::metadata(&path)
                .map_err(|e| format!("Cannot read the file: {e}"))?
                .len();
            // A template is text; a file beyond this is not one.
            if size > 4 * 1024 * 1024 {
                continue;
            }
            files.push(std::fs::read(&path).map_err(|e| format!("Cannot read the file: {e}"))?);
        }
        let report = templates::import(
            &app.store,
            &SystemClock,
            &OsRandom,
            AccountId(account_id),
            &files,
        )
        .map_err(|e| queue_error(&e))?;
        app.wake_queue();
        crate::logging::info("templates", &format!("imported {}", report.imported));
        Ok(Some(ImportedTemplatesDto {
            imported: report.imported,
            skipped: report.skipped
                + (files.len().saturating_sub(report.imported + report.skipped)),
        }))
    })
    .await?;
    Ok(result)
}
