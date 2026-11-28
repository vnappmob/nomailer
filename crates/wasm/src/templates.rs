//! Templates and quick text for the web client (card ux-57, D62): the
//! functions of `nomailer_core::templates` for the page. The store is the
//! in-memory one; the server copy is read and written by the shell's sync
//! and queue like any other change.

use nomailer_core::compose::format_addresses;
use nomailer_core::export::export_file_name;
use nomailer_core::model::AccountId;
use nomailer_core::shell::Store;
use nomailer_core::templates::{self, Template, TemplateId, TemplateInput, TemplateKind};
use serde::{Deserialize, Serialize};
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

use crate::app::{self, app, queue_error, store_error};
use crate::shell::{BrowserClock, BrowserRandom};
use crate::{Answer, fail, id, json, parse};

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct TemplateDto {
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
struct TemplatesDto {
    templates: Vec<TemplateDto>,
    pending: Vec<i64>,
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TemplateInputDto {
    kind: String,
    name: String,
    subject: String,
    html: String,
    to: String,
    cc: String,
    bcc: String,
    trigger: Option<String>,
}

#[derive(Serialize)]
struct ImportedDto {
    imported: usize,
    skipped: usize,
}

#[wasm_bindgen(js_name = getTemplates)]
pub fn get_templates(account_id: f64) -> Answer {
    let view = templates::view(&app().store, AccountId(id(account_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(&TemplatesDto {
        templates: view.templates.into_iter().map(Into::into).collect(),
        pending: view.pending.into_iter().map(|i| i.0).collect(),
        error: view.error,
    })
}

#[wasm_bindgen(js_name = saveTemplate)]
pub fn save_template(account_id: f64, template_id: Option<f64>, input: &str) -> Answer {
    let input: TemplateInputDto = parse(input)?;
    let input = TemplateInput {
        kind: TemplateKind::parse(&input.kind).ok_or_else(|| fail("Unknown kind.".into()))?,
        name: input.name,
        subject: input.subject,
        html: input.html,
        to: input.to,
        cc: input.cc,
        bcc: input.bcc,
        trigger: input.trigger,
    };
    let app = app();
    let saved = templates::save(
        &app.store,
        &BrowserClock,
        &BrowserRandom,
        AccountId(id(account_id)),
        template_id.map(|t| TemplateId(id(t))),
        &input,
    )
    .map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app);
    json(&saved.0)
}

#[wasm_bindgen(js_name = deleteTemplate)]
pub fn delete_template(template_id: f64) -> Answer {
    let app = app();
    templates::delete(&app.store, &BrowserClock, TemplateId(id(template_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app);
    json(&())
}

#[wasm_bindgen(js_name = dismissTemplateFailure)]
pub fn dismiss_template_failure(account_id: f64) -> Answer {
    templates::dismiss_failure(&app().store, AccountId(id(account_id)))
        .map_err(|e| fail(queue_error(&e)))?;
    json(&())
}

/// The file of an item: `{ name, data }`.
#[wasm_bindgen(js_name = exportTemplate)]
pub fn export_template(template_id: f64) -> Result<JsValue, JsValue> {
    let app = app();
    let tid = TemplateId(id(template_id));
    let item = app
        .store
        .template(tid)
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(|| fail("This template no longer exists.".into()))?;
    let bytes = templates::export(&app.store, tid).map_err(|e| fail(queue_error(&e)))?;
    let out = js_sys::Object::new();
    let name = export_file_name(&item.name, "Template", "eml");
    let _ = js_sys::Reflect::set(&out, &"name".into(), &JsValue::from_str(&name));
    let _ = js_sys::Reflect::set(
        &out,
        &"data".into(),
        &js_sys::Uint8Array::from(bytes.as_slice()).into(),
    );
    Ok(out.into())
}

/// Makes items of one message file.
#[wasm_bindgen(js_name = importTemplate)]
pub fn import_template(account_id: f64, data: &[u8]) -> Answer {
    let app = app();
    let report = templates::import(
        &app.store,
        &BrowserClock,
        &BrowserRandom,
        AccountId(id(account_id)),
        &[data.to_vec()],
    )
    .map_err(|e| fail(queue_error(&e)))?;
    app::run_queue(&app);
    json(&ImportedDto {
        imported: report.imported,
        skipped: report.skipped,
    })
}
