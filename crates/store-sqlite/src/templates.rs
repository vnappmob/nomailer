//! Templates and quick text (card ux-57, D62) and their queued writes.
//!
//! See the architecture document, "Message templates and quick text". The
//! table is created when the store opens, outside the numbered migrations,
//! like the signature tables.

use nomailer_core::backend::mail::{EmailAddress, RemoteEmailId};
use nomailer_core::compose::{format_addresses, parse_addresses};
use nomailer_core::model::{AccountId, OperationKind};
use nomailer_core::shell::persistence::StoreError;
use nomailer_core::templates::{Template, TemplateId, TemplateKind};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::err;

pub const SAVE: &str = "save_template";
pub const DELETE: &str = "delete_template";

const PENDING: &str = "pending";
const FAILED: &str = "failed";

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS templates (
    id          INTEGER PRIMARY KEY AUTOINCREMENT,
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    uid         TEXT NOT NULL,
    kind        TEXT NOT NULL,
    name        TEXT NOT NULL,
    subject     TEXT NOT NULL,
    html        TEXT NOT NULL,
    to_list     TEXT NOT NULL,
    cc_list     TEXT NOT NULL,
    bcc_list    TEXT NOT NULL,
    trigger     TEXT,
    remote_id   TEXT,
    updated     INTEGER NOT NULL,
    UNIQUE (account_id, uid)
);
";

const COLUMNS: &str = "id, account_id, uid, kind, name, subject, html, to_list, cc_list, \
                       bcc_list, trigger, remote_id, updated";

fn addresses(text: &str) -> Vec<EmailAddress> {
    parse_addresses(text).unwrap_or_default()
}

fn row(r: &Row<'_>) -> rusqlite::Result<Template> {
    let kind: String = r.get(3)?;
    Ok(Template {
        id: TemplateId(r.get(0)?),
        account: AccountId(r.get(1)?),
        uid: r.get(2)?,
        kind: TemplateKind::parse(&kind).unwrap_or(TemplateKind::Template),
        name: r.get(4)?,
        subject: r.get(5)?,
        html: r.get(6)?,
        to: addresses(&r.get::<_, String>(7)?),
        cc: addresses(&r.get::<_, String>(8)?),
        bcc: addresses(&r.get::<_, String>(9)?),
        trigger: r.get(10)?,
        remote_id: r.get::<_, Option<String>>(11)?.map(RemoteEmailId),
        updated: r.get(12)?,
    })
}

pub fn list(conn: &Connection, account: AccountId) -> Result<Vec<Template>, StoreError> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {COLUMNS} FROM templates WHERE account_id = ?1
             ORDER BY kind DESC, name COLLATE NOCASE, id"
        ))
        .map_err(err)?;
    stmt.query_map([account.0], row)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

pub fn get(conn: &Connection, id: TemplateId) -> Result<Option<Template>, StoreError> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM templates WHERE id = ?1"),
        [id.0],
        row,
    )
    .optional()
    .map_err(err)
}

pub fn by_uid(
    conn: &Connection,
    account: AccountId,
    uid: &str,
) -> Result<Option<Template>, StoreError> {
    conn.query_row(
        &format!("SELECT {COLUMNS} FROM templates WHERE account_id = ?1 AND uid = ?2"),
        params![account.0, uid],
        row,
    )
    .optional()
    .map_err(err)
}

/// Inserts or replaces by `uid`; returns the row's id.
pub fn upsert(conn: &Connection, item: &Template) -> Result<TemplateId, StoreError> {
    conn.execute(
        "INSERT INTO templates (account_id, uid, kind, name, subject, html, to_list, cc_list,
                                bcc_list, trigger, remote_id, updated)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
         ON CONFLICT(account_id, uid) DO UPDATE SET
             kind = excluded.kind, name = excluded.name, subject = excluded.subject,
             html = excluded.html, to_list = excluded.to_list, cc_list = excluded.cc_list,
             bcc_list = excluded.bcc_list, trigger = excluded.trigger,
             remote_id = excluded.remote_id, updated = excluded.updated",
        params![
            item.account.0,
            item.uid,
            item.kind.as_str(),
            item.name,
            item.subject,
            item.html,
            format_addresses(&item.to),
            format_addresses(&item.cc),
            format_addresses(&item.bcc),
            item.trigger,
            item.remote_id.as_ref().map(|r| r.0.as_str()),
            item.updated,
        ],
    )
    .map_err(err)?;
    let id: i64 = conn
        .query_row(
            "SELECT id FROM templates WHERE account_id = ?1 AND uid = ?2",
            params![item.account.0, item.uid],
            |r| r.get(0),
        )
        .map_err(err)?;
    Ok(TemplateId(id))
}

pub fn remove(conn: &Connection, id: TemplateId) -> Result<(), StoreError> {
    conn.execute("DELETE FROM templates WHERE id = ?1", [id.0])
        .map_err(err)?;
    Ok(())
}

pub fn set_remote(
    conn: &Connection,
    id: TemplateId,
    remote: Option<&RemoteEmailId>,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE templates SET remote_id = ?2 WHERE id = ?1",
        params![id.0, remote.map(|r| r.0.as_str())],
    )
    .map_err(err)?;
    Ok(())
}

/// Reads the arguments of a queued operation.
pub fn parse_operation(kind: &str, args: &Value) -> Option<OperationKind> {
    match kind {
        SAVE => Some(OperationKind::SaveTemplate(TemplateId(
            args.get("template")?.as_i64()?,
        ))),
        DELETE => Some(OperationKind::DeleteTemplate {
            remote: RemoteEmailId(args.get("remote")?.as_str()?.to_owned()),
        }),
        _ => None,
    }
}

/// Drops the waiting or failed saves of one item.
fn drop_saves(conn: &Connection, account: i64, id: TemplateId) -> Result<(), StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, args_json FROM operations
             WHERE account_id = ?1 AND kind = ?2 AND state IN (?3, ?4)",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map(params![account, SAVE, PENDING, FAILED], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
        })
        .map_err(err)?;
    let mut stale = Vec::new();
    for row in rows {
        let (op, args) = row.map_err(err)?;
        let same = args
            .and_then(|a| serde_json::from_str::<Value>(&a).ok())
            .and_then(|a| a.get("template").and_then(Value::as_i64))
            == Some(id.0);
        if same {
            stale.push(op);
        }
    }
    drop(stmt);
    for op in stale {
        conn.execute("DELETE FROM operations WHERE id = ?1", [op])
            .map_err(err)?;
    }
    Ok(())
}

fn push(
    conn: &Connection,
    account: i64,
    kind: &str,
    args: &Value,
    now: i64,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![account, kind, args.to_string(), PENDING, now],
    )
    .map_err(err)?;
    Ok(())
}

pub fn queue(conn: &mut Connection, item: &Template, now: i64) -> Result<TemplateId, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let id = upsert(&tx, item)?;
    drop_saves(&tx, item.account.0, id)?;
    push(&tx, item.account.0, SAVE, &json!({ "template": id.0 }), now)?;
    tx.commit().map_err(err)?;
    Ok(id)
}

pub fn queue_delete(conn: &mut Connection, id: TemplateId, now: i64) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let Some(item) = get(&tx, id)? else {
        return Ok(());
    };
    drop_saves(&tx, item.account.0, id)?;
    remove(&tx, id)?;
    if let Some(remote) = &item.remote_id {
        push(
            &tx,
            item.account.0,
            DELETE,
            &json!({ "remote": remote.0 }),
            now,
        )?;
    }
    tx.commit().map_err(err)?;
    Ok(())
}
