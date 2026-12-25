//! Files in and out for the web client (card p4-20; "P4: files in and out" in
//! the architecture document): raw messages for `.eml`, opening a message file
//! read-only, importing it into a folder, and the exports. The formats are the
//! core's (`nomailer_core::export`); the page hands bytes to the browser.

use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
use nomailer_core::backend::mail::Keyword;
use nomailer_core::export::{self, eml_file_name, export_file_name, mbox_entry};
use nomailer_core::message::{RenderOptions, identity, render, render_as};
use nomailer_core::model::{AccountId, EmailId, MailboxId};
use nomailer_core::pim::{CollectionId, ObjectId, PimStore};
use nomailer_core::shell::Store;
use wasm_bindgen::prelude::{JsValue, wasm_bindgen};

use crate::app::{self, app, store_error};
use crate::dto::MessageDto;
use crate::{Answer, fail, id, json};

fn object(pairs: &[(&str, JsValue)]) -> JsValue {
    let out = js_sys::Object::new();
    for (key, value) in pairs {
        let _ = js_sys::Reflect::set(&out, &JsValue::from_str(key), value);
    }
    out.into()
}

/// The raw message of a stored email with the file name to save it under:
/// `{ name, data }`.
#[wasm_bindgen(js_name = fetchRaw)]
pub async fn fetch_raw(email_id: f64) -> Result<JsValue, JsValue> {
    let raw = app::raw(&app(), EmailId(id(email_id)))
        .await
        .map_err(fail)?;
    let subject = render(&raw).subject.unwrap_or_default();
    Ok(object(&[
        ("name", JsValue::from_str(&eml_file_name(&subject))),
        ("data", js_sys::Uint8Array::from(raw.as_slice()).into()),
    ]))
}

/// Renders message bytes the page read from a file, as the reading pane shows
/// a message: remote content blocked unless the reader asked for this file's
/// images (`show_images`, not remembered; D52).
#[wasm_bindgen(js_name = renderRaw)]
pub fn render_raw(data: Vec<u8>, show_images: Option<bool>, text_links: Option<bool>) -> Answer {
    let show = show_images.unwrap_or(false);
    let message = render_as(
        &data,
        RenderOptions {
            allow_images: show,
            text_links: text_links.unwrap_or(false),
            ..RenderOptions::default()
        },
    );
    json(&MessageDto::shown(message, show, false))
}

/// The decoded content of an attachment of message bytes: `{ name,
/// contentType, data }`.
#[wasm_bindgen(js_name = rawAttachment)]
pub fn raw_attachment(data: Vec<u8>, index: u32) -> Result<JsValue, JsValue> {
    let (info, bytes) = nomailer_core::attachment::extract(&data, index as usize)
        .ok_or_else(|| fail("The attachment no longer exists.".into()))?;
    Ok(object(&[
        ("name", JsValue::from_str(&info.name)),
        ("contentType", JsValue::from_str(&info.content_type)),
        ("data", js_sys::Uint8Array::from(bytes.as_slice()).into()),
    ]))
}

/// Imports a message file into a folder with `Email/import`, then syncs the
/// account. Resolves to `imported` or `exists`. The web client has no import
/// job (D42): a lost answer is retried by the user, and the server's
/// `Message-ID` check keeps a second copy out.
#[wasm_bindgen(js_name = importMessage)]
pub async fn import_message(mailbox_id: f64, data: Vec<u8>) -> Answer {
    let app = app();
    let mailbox = app
        .store
        .mailbox(MailboxId(id(mailbox_id)))
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(|| fail("That folder no longer exists.".into()))?;
    let mut backend = app::connect(&app, mailbox.account).await.map_err(fail)?;
    if !backend.import_supported() {
        return Err(fail(
            "This account's server cannot import a message file.".into(),
        ));
    }
    let (_, date) = identity(&data);
    let results = backend
        .import_emails(vec![ImportRequest {
            raw: data,
            mailbox: mailbox.remote_id.clone(),
            keywords: vec![Keyword::new(Keyword::SEEN)],
            received_at: date,
        }])
        .await
        .map_err(|e| fail(app::mail_error(&e)))?;
    let outcome = match results.into_iter().next() {
        Some(ImportResult::Created(_)) => "imported",
        Some(ImportResult::Exists(_)) => "exists",
        Some(ImportResult::Refused(kind)) => {
            return Err(fail(format!(
                "The server did not accept this message ({kind})."
            )));
        }
        None => return Err(fail("The server did not answer.".into())),
    };
    // Show it; a failed sync only delays that.
    let _ = app::sync(&app, mailbox.account).await;
    json(&outcome)
}

/// The vCard file of an account's contacts: `{ name, count, text }` with the
/// text in a separate property for the page to download.
#[wasm_bindgen(js_name = exportContacts)]
pub fn export_contacts(
    account_id: f64,
    address_book_id: Option<f64>,
    contact_ids: Option<Vec<f64>>,
) -> Result<JsValue, JsValue> {
    let app = app();
    let book = address_book_id.map(|b| CollectionId(id(b)));
    let only: Option<Vec<ObjectId>> =
        contact_ids.map(|ids| ids.into_iter().map(|i| ObjectId(id(i))).collect());
    let (text, count) =
        export::contacts_file(&app.store, AccountId(id(account_id)), book, only.as_deref())
            .map_err(|e| fail(store_error(&e)))?;
    if count == 0 {
        return Err(fail("There are no contacts to export.".into()));
    }
    let title = book
        .and_then(|b| app.store.collection(b).ok().flatten())
        .map(|c| c.name)
        .unwrap_or_default();
    let name = if only.is_some() {
        "Contacts.vcf".to_owned()
    } else {
        export_file_name(&title, "Contacts", "vcf")
    };
    Ok(object(&[
        ("name", JsValue::from_str(&name)),
        (
            "count",
            JsValue::from_f64(f64::from(u32::try_from(count).unwrap_or(u32::MAX))),
        ),
        ("text", JsValue::from_str(&text)),
    ]))
}

/// The iCalendar file of an account's events: `{ name, count, data }`.
#[wasm_bindgen(js_name = exportCalendar)]
pub fn export_calendar(account_id: f64, calendar_id: Option<f64>) -> Result<JsValue, JsValue> {
    let app = app();
    let calendar = calendar_id.map(|c| CollectionId(id(c)));
    let (bytes, count) = export::calendar_file(&app.store, AccountId(id(account_id)), calendar)
        .map_err(|e| fail(store_error(&e)))?;
    if count == 0 {
        return Err(fail("There are no events to export.".into()));
    }
    let title = calendar
        .and_then(|c| app.store.collection(c).ok().flatten())
        .map(|c| c.name)
        .unwrap_or_default();
    Ok(object(&[
        (
            "name",
            JsValue::from_str(&export_file_name(&title, "Calendar", "ics")),
        ),
        (
            "count",
            JsValue::from_f64(f64::from(u32::try_from(count).unwrap_or(u32::MAX))),
        ),
        ("data", js_sys::Uint8Array::from(bytes.as_slice()).into()),
    ]))
}

/// One message of a folder as an mbox entry, for the page to append to the
/// file it builds. `null` when the message cannot be read now (deleted on the
/// server, or the server cannot be reached).
#[wasm_bindgen(js_name = mboxEntry)]
pub async fn mbox_entry_of(email_id: f64, sender: String, received_at: f64) -> JsValue {
    match app::raw(&app(), EmailId(id(email_id))).await {
        Ok(raw) => {
            let entry = mbox_entry(&raw, &sender, id(received_at));
            js_sys::Uint8Array::from(entry.as_slice()).into()
        }
        Err(_) => JsValue::NULL,
    }
}

/// The file name for a folder exported as `.mbox`, and the folder's total as
/// the last sync found it (0 when unknown): `{ name, total }`.
#[wasm_bindgen(js_name = mboxInfo)]
pub fn mbox_info(mailbox_id: f64) -> Result<JsValue, JsValue> {
    let mailbox = app()
        .store
        .mailbox(MailboxId(id(mailbox_id)))
        .map_err(|e| fail(store_error(&e)))?
        .ok_or_else(|| fail("That folder no longer exists.".into()))?;
    Ok(object(&[
        (
            "name",
            JsValue::from_str(&export_file_name(&mailbox.name, "Mail", "mbox")),
        ),
        (
            "total",
            JsValue::from_f64(f64::from(mailbox.total.unwrap_or(0))),
        ),
    ]))
}
