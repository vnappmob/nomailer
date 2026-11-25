//! Files attached to drafts (P1, attachments).

use nomailer_core::model::{AttachmentId, DraftAttachment, DraftId};
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, params};

use crate::err;
use crate::queue::enqueue_save;

/// True when the draft exists and can still be edited.
fn editable(conn: &Connection, draft: DraftId) -> Result<bool, StoreError> {
    conn.query_row(
        "SELECT 1 FROM drafts WHERE id = ?1 AND status = 'editing'",
        [draft.0],
        |_| Ok(()),
    )
    .optional()
    .map(|r| r.is_some())
    .map_err(err)
}

pub fn add(
    conn: &mut Connection,
    draft: DraftId,
    name: &str,
    content_type: &str,
    data: &[u8],
    now: i64,
) -> Result<Option<AttachmentId>, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    if !editable(&tx, draft)? {
        return Ok(None);
    }
    let size = i64::try_from(data.len()).map_err(err)?;
    tx.execute(
        "INSERT INTO draft_attachments (draft_id, name, content_type, size, data)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![draft.0, name, content_type, size, data],
    )
    .map_err(err)?;
    let id = tx.last_insert_rowid();
    enqueue_save(&tx, draft, now)?;
    tx.commit().map_err(err)?;
    Ok(Some(AttachmentId(id)))
}

pub fn remove(
    conn: &mut Connection,
    draft: DraftId,
    attachment: AttachmentId,
    now: i64,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    if !editable(&tx, draft)? {
        return Ok(false);
    }
    tx.execute(
        "DELETE FROM draft_attachments WHERE id = ?1 AND draft_id = ?2",
        params![attachment.0, draft.0],
    )
    .map_err(err)?;
    enqueue_save(&tx, draft, now)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

pub fn list(conn: &Connection, draft: DraftId) -> Result<Vec<DraftAttachment>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, content_type, size FROM draft_attachments
             WHERE draft_id = ?1 ORDER BY id",
        )
        .map_err(err)?;
    stmt.query_map([draft.0], |r| {
        Ok(DraftAttachment {
            id: AttachmentId(r.get(0)?),
            name: r.get(1)?,
            content_type: r.get(2)?,
            size: usize::try_from(r.get::<_, i64>(3)?).unwrap_or(0),
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub fn data(conn: &Connection, attachment: AttachmentId) -> Result<Option<Vec<u8>>, StoreError> {
    conn.query_row(
        "SELECT data FROM draft_attachments WHERE id = ?1",
        [attachment.0],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}
