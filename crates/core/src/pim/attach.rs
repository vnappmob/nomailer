//! Attachments on events (card p4-22): JSCalendar `Link` objects (RFC 8984
//! section 1.4.11) with a `blobId`, as JMAP for Calendars allows, kept in
//! the series' top-level `links`.
//!
//! A file added in the editor is kept in the store until the queue uploads
//! it; until then its link carries the placeholder blob id
//! `nomailer-local:<row id>`, which [`super::ops::save`] replaces before the
//! write reaches the server (invariant 2). See "Attachments on events" in
//! the architecture document.

use serde_json::{Map, Value, json};

/// The prefix of a placeholder blob id.
pub const LOCAL_PREFIX: &str = "nomailer-local:";

/// The largest file the editor attaches, in bytes, unless the server takes
/// less.
pub const MAX_ATTACHMENT_BYTES: u64 = 25 * 1024 * 1024;

/// An attachment as the editor and the reader list it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventAttachment {
    /// The key of the link in `links`.
    pub key: String,
    /// The file name (`title`), or "Attachment".
    pub name: String,
    pub content_type: String,
    pub size: Option<u64>,
    /// The server's blob id; `None` while the file waits for upload.
    pub blob_id: Option<String>,
    /// The store row of a file that waits for upload.
    pub local: Option<i64>,
}

/// A file added in the editor, already kept in the store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAttachment {
    pub local: i64,
    pub name: String,
    pub content_type: String,
    pub size: u64,
}

fn local_id(blob_id: &str) -> Option<i64> {
    blob_id.strip_prefix(LOCAL_PREFIX)?.parse().ok()
}

fn links(body: &Map<String, Value>) -> Map<String, Value> {
    body.get("links")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default()
}

/// The attachments of an event body: the links with a `blobId`, by key.
/// Links to web pages are kept by edits but not listed.
#[must_use]
pub fn list(body: &Map<String, Value>) -> Vec<EventAttachment> {
    let mut out: Vec<EventAttachment> = links(body)
        .into_iter()
        .filter_map(|(key, link)| {
            let link = link.as_object()?;
            let blob = link.get("blobId")?.as_str()?;
            let local = local_id(blob);
            Some(EventAttachment {
                name: link
                    .get("title")
                    .and_then(Value::as_str)
                    .map(str::trim)
                    .filter(|t| !t.is_empty())
                    .unwrap_or("Attachment")
                    .to_owned(),
                content_type: link
                    .get("contentType")
                    .and_then(Value::as_str)
                    .unwrap_or("application/octet-stream")
                    .to_owned(),
                size: link.get("size").and_then(Value::as_u64),
                blob_id: local.is_none().then(|| blob.to_owned()),
                local,
                key,
            })
        })
        .collect();
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

/// `body` with its attachments changed: the listed attachments whose key
/// is not in `keep` are removed, `added` are appended with placeholder blob
/// ids, and links that are not attachments stay.
#[must_use]
pub fn apply(
    body: &Map<String, Value>,
    keep: &[String],
    added: &[NewAttachment],
) -> Map<String, Value> {
    let mut map = links(body);
    for a in list(body) {
        if !keep.contains(&a.key) {
            map.remove(&a.key);
        }
    }
    let mut n = 0;
    for a in added {
        let key = loop {
            n += 1;
            let key = format!("att{n}");
            if !map.contains_key(&key) {
                break key;
            }
        };
        map.insert(
            key,
            json!({
                "@type": "Link",
                "rel": "enclosure",
                "blobId": format!("{LOCAL_PREFIX}{}", a.local),
                "contentType": a.content_type,
                "size": a.size,
                "title": a.name,
            }),
        );
    }
    let mut out = body.clone();
    if map.is_empty() {
        out.remove("links");
    } else {
        out.insert("links".into(), Value::Object(map));
    }
    out
}

/// The store rows of the files that `properties` (a patch or a body) still
/// waits to upload.
#[must_use]
pub fn placeholders(properties: &Map<String, Value>) -> Vec<i64> {
    let mut out: Vec<i64> = links(properties)
        .values()
        .filter_map(|l| local_id(l.get("blobId")?.as_str()?))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Replaces the placeholder of row `local` with the server's blob id, or
/// drops its link when `blob_id` is `None` (the file is gone).
pub fn resolve(properties: &mut Map<String, Value>, local: i64, blob_id: Option<&str>) {
    let Some(Value::Object(map)) = properties.get_mut("links") else {
        return;
    };
    let placeholder = format!("{LOCAL_PREFIX}{local}");
    let keys: Vec<String> = map
        .iter()
        .filter(|(_, l)| l.get("blobId").and_then(Value::as_str) == Some(placeholder.as_str()))
        .map(|(k, _)| k.clone())
        .collect();
    for key in keys {
        match blob_id {
            Some(id) => {
                if let Some(Value::Object(link)) = map.get_mut(&key) {
                    link.insert("blobId".into(), Value::String(id.to_owned()));
                }
            }
            None => {
                map.remove(&key);
            }
        }
    }
}

/// A file the editor sends with its fields.
#[derive(Clone, PartialEq, Eq)]
pub struct NewFile {
    pub name: String,
    /// Empty to guess from the name.
    pub content_type: String,
    pub data: Vec<u8>,
}

/// The editor's attachments: the keys of the attachments kept, and the new
/// files.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct FilesInput {
    pub keep: Vec<String>,
    pub add: Vec<NewFile>,
}

/// The attachments to write: the kept keys and the stored new files.
pub type StoredFiles = (Vec<String>, Vec<NewAttachment>);

/// Checks the new files against `limit` and keeps them in the store for
/// the queue to upload. Nothing is stored when a file is refused.
///
/// # Errors
///
/// A message for the user when a file is empty or too large, or the
/// store's failure.
pub fn store_files<S: super::PimStore>(
    store: &S,
    account: crate::model::AccountId,
    limit: u64,
    input: FilesInput,
    now: i64,
) -> Result<StoredFiles, String> {
    use crate::attachment::{guess_content_type, safe_file_name};
    let mut input = input;
    for f in &mut input.add {
        if let Some((name, data)) = crate::picture::as_named(&f.name, &f.data) {
            f.name = name;
            f.data = data;
            f.content_type = String::new();
        }
    }
    for f in &input.add {
        let name = safe_file_name(&f.name);
        if f.data.is_empty() {
            return Err(format!("{name} is empty."));
        }
        if f.data.len() as u64 > limit {
            return Err(format!(
                "{name} is too large to attach. The limit is {}.",
                crate::queue::size_text(usize::try_from(limit).unwrap_or(usize::MAX))
            ));
        }
    }
    let mut added = Vec::new();
    for f in input.add {
        let name = safe_file_name(&f.name);
        let content_type = if f.content_type.trim().is_empty() {
            guess_content_type(&name).to_owned()
        } else {
            f.content_type
        };
        let stored = store.add_pim_blob(
            account,
            super::store::BlobPurpose::Attachment,
            None,
            &content_type,
            &f.data,
            now,
        );
        let local = match stored {
            Ok(id) => id,
            Err(e) => {
                drop_files(store, &(Vec::new(), added));
                return Err(e.to_string());
            }
        };
        added.push(NewAttachment {
            local,
            name,
            content_type,
            size: f.data.len() as u64,
        });
    }
    Ok((input.keep, added))
}

/// Removes the stored files of an edit that was refused.
pub fn drop_files<S: super::PimStore>(store: &S, files: &StoredFiles) {
    for a in &files.1 {
        let _ = store.remove_pim_blob(a.local);
    }
}

/// `body` with the stored files applied, or unchanged without them.
#[must_use]
pub fn with_files(body: Map<String, Value>, files: Option<&StoredFiles>) -> Map<String, Value> {
    match files {
        Some((keep, added)) => apply(&body, keep, added),
        None => body,
    }
}

/// The bytes of an attachment the store holds: a file waiting for upload,
/// or one uploaded or downloaded before.
///
/// # Errors
///
/// Fails if the store fails.
pub fn stored_data<S: super::PimStore>(
    store: &S,
    account: crate::model::AccountId,
    attachment: &EventAttachment,
) -> Result<Option<Vec<u8>>, crate::shell::persistence::StoreError> {
    if let Some(local) = attachment.local {
        return Ok(store.pim_blob(local)?.map(|b| b.data));
    }
    match &attachment.blob_id {
        Some(id) => Ok(store.pim_blob_by_remote(account, id)?.map(|b| b.data)),
        None => Ok(None),
    }
}

/// Downloads an attachment on the user's action and keeps it in the store
/// for the next time.
///
/// # Errors
///
/// The backend's or the store's failure; [`MailError::NotFound`] for an
/// attachment that waits for upload and whose file is gone.
pub async fn download<B: crate::backend::pim::PimBackend, S: super::PimStore>(
    backend: &mut B,
    store: &S,
    account: crate::model::AccountId,
    attachment: &EventAttachment,
    now: i64,
) -> Result<Vec<u8>, crate::backend::mail::MailError> {
    use crate::backend::mail::MailError;
    let store_err = |e: crate::shell::persistence::StoreError| MailError::Protocol(e.to_string());
    if let Some(data) = stored_data(store, account, attachment).map_err(store_err)? {
        return Ok(data);
    }
    let Some(blob_id) = &attachment.blob_id else {
        return Err(MailError::NotFound);
    };
    let data = backend
        .download_blob(
            crate::backend::pim::PimKind::Calendar,
            blob_id,
            &attachment.content_type,
        )
        .await?;
    store
        .add_pim_blob(
            account,
            super::store::BlobPurpose::Attachment,
            Some(blob_id),
            &attachment.content_type,
            &data,
            now,
        )
        .map_err(store_err)?;
    Ok(data)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap_or_default()
    }

    #[test]
    fn lists_blob_links_and_keeps_web_links() {
        let body = map(json!({"links": {
            "web": {"@type": "Link", "href": "https://example.test/agenda"},
            "a1": {"@type": "Link", "blobId": "B1", "title": "agenda.pdf",
                   "contentType": "application/pdf", "size": 10, "rel": "enclosure"},
            "a2": {"@type": "Link", "blobId": "nomailer-local:7"}
        }}));
        let listed = list(&body);
        assert_eq!(listed.len(), 2);
        assert_eq!(listed[0].name, "agenda.pdf");
        assert_eq!(listed[0].blob_id.as_deref(), Some("B1"));
        assert_eq!(listed[0].size, Some(10));
        assert_eq!(listed[1].local, Some(7));
        assert_eq!(listed[1].blob_id, None);
        assert_eq!(listed[1].name, "Attachment");

        let edited = apply(
            &body,
            &["a2".into()],
            &[NewAttachment {
                local: 9,
                name: "Biên bản.docx".into(),
                content_type: "application/msword".into(),
                size: 3,
            }],
        );
        let links = edited["links"].as_object().unwrap();
        assert!(links.contains_key("web"), "web links stay");
        assert!(!links.contains_key("a1"), "a removed attachment goes");
        assert_eq!(links["att1"]["blobId"], "nomailer-local:9");
        assert_eq!(links["att1"]["title"], "Biên bản.docx");
        assert_eq!(links["att1"]["rel"], "enclosure");
        assert_eq!(placeholders(&edited), [7, 9]);

        let mut patch = edited.clone();
        resolve(&mut patch, 9, Some("SERVER"));
        resolve(&mut patch, 7, None);
        assert_eq!(patch["links"]["att1"]["blobId"], "SERVER");
        assert!(!patch["links"].as_object().unwrap().contains_key("a2"));
        assert!(placeholders(&patch).is_empty());

        let none = apply(&map(json!({"links": {"a1": {"blobId": "B"}}})), &[], &[]);
        assert!(!none.contains_key("links"));
    }
}
