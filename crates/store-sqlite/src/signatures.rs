//! Identity signatures and their queued change (card p2-02).
//!
//! See the architecture document, "P2: signatures". The table is created
//! when the store opens, outside the numbered migrations.

use std::collections::HashSet;

use nomailer_core::model::{AccountId, IdentityId, LocalSignature, OperationKind, ReplySignature};
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::err;

pub const SET: &str = "set_signature";

const PENDING: &str = "pending";
const IN_FLIGHT: &str = "in_flight";
const FAILED: &str = "failed";

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS identity_signatures (
    identity_id     INTEGER PRIMARY KEY REFERENCES identities(id) ON DELETE CASCADE,
    text_signature  TEXT NOT NULL,
    html_signature  TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS identity_local_signatures (
    identity_id     INTEGER PRIMARY KEY REFERENCES identities(id) ON DELETE CASCADE,
    text_signature  TEXT NOT NULL,
    html_signature  TEXT NOT NULL,
    server_html     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS identity_reply_signatures (
    identity_id     INTEGER PRIMARY KEY REFERENCES identities(id) ON DELETE CASCADE,
    mode            TEXT NOT NULL,
    text_signature  TEXT NOT NULL,
    html_signature  TEXT NOT NULL
);
";

const SAME: &str = "same";
const NONE: &str = "none";
const OWN: &str = "own";

/// The reply choice from the columns of `identity_reply_signatures`; `None`
/// when there is no row (`mode` null from the join) or the mode is unknown.
pub fn reply_from_row(
    mode: Option<String>,
    text: Option<String>,
    html: Option<String>,
) -> Option<ReplySignature> {
    match mode.as_deref()? {
        SAME => Some(ReplySignature::SameAsNew),
        NONE => Some(ReplySignature::NoSignature),
        OWN => Some(ReplySignature::Own {
            text: text.unwrap_or_default(),
            html: html.unwrap_or_default(),
        }),
        _ => None,
    }
}

/// Stores or removes the local copy of a signature with pictures (card
/// p2-sig-01). Returns false if the identity does not exist.
pub fn set_local(
    conn: &Connection,
    identity: IdentityId,
    local: Option<&LocalSignature>,
) -> Result<bool, StoreError> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT id FROM identities WHERE id = ?1",
            [identity.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    if exists.is_none() {
        return Ok(false);
    }
    match local {
        None => conn.execute(
            "DELETE FROM identity_local_signatures WHERE identity_id = ?1",
            [identity.0],
        ),
        Some(l) => conn.execute(
            "INSERT INTO identity_local_signatures
                 (identity_id, text_signature, html_signature, server_html)
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(identity_id) DO UPDATE SET
                 text_signature = excluded.text_signature,
                 html_signature = excluded.html_signature,
                 server_html = excluded.server_html",
            params![identity.0, l.text, l.html, l.server_html],
        ),
    }
    .map_err(err)?;
    Ok(true)
}

/// Stores the reply choice (card p2-sig-01). Returns false if the identity
/// does not exist.
pub fn set_reply(
    conn: &Connection,
    identity: IdentityId,
    reply: &ReplySignature,
) -> Result<bool, StoreError> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT id FROM identities WHERE id = ?1",
            [identity.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    if exists.is_none() {
        return Ok(false);
    }
    let (mode, text, html) = match reply {
        ReplySignature::SameAsNew => (SAME, "", ""),
        ReplySignature::NoSignature => (NONE, "", ""),
        ReplySignature::Own { text, html } => (OWN, text.as_str(), html.as_str()),
    };
    conn.execute(
        "INSERT INTO identity_reply_signatures (identity_id, mode, text_signature, html_signature)
         VALUES (?1, ?2, ?3, ?4)
         ON CONFLICT(identity_id) DO UPDATE SET
             mode = excluded.mode, text_signature = excluded.text_signature,
             html_signature = excluded.html_signature",
        params![identity.0, mode, text, html],
    )
    .map_err(err)?;
    Ok(true)
}

/// The arguments of the operation, as stored in `args_json`.
pub fn args(identity: IdentityId, text: &str, html: &str) -> Value {
    json!({ "identity": identity.0, "text": text, "html": html })
}

/// Reads the arguments written by [`args`].
pub fn parse_operation(args: &Value) -> Option<OperationKind> {
    Some(OperationKind::SetSignature {
        identity: IdentityId(args.get("identity")?.as_i64()?),
        text: args.get("text")?.as_str()?.to_owned(),
        html: args.get("html")?.as_str()?.to_owned(),
    })
}

pub fn write(conn: &Connection, identity: i64, text: &str, html: &str) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO identity_signatures (identity_id, text_signature, html_signature)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(identity_id) DO UPDATE SET
             text_signature = excluded.text_signature, html_signature = excluded.html_signature",
        params![identity, text, html],
    )
    .map_err(err)?;
    Ok(())
}

/// Local ids of the account's identities with a save that is waiting or
/// being sent.
pub fn waiting(conn: &Connection, account: AccountId) -> Result<HashSet<i64>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT args_json FROM operations
             WHERE account_id = ?1 AND kind = ?2 AND state IN (?3, ?4)",
        )
        .map_err(err)?;
    let rows = stmt
        .query_map(params![account.0, SET, PENDING, IN_FLIGHT], |r| {
            r.get::<_, Option<String>>(0)
        })
        .map_err(err)?;
    let mut ids = HashSet::new();
    for row in rows {
        if let Some(id) = row
            .map_err(err)?
            .and_then(|a| serde_json::from_str::<Value>(&a).ok())
            .and_then(|a| a.get("identity").and_then(Value::as_i64))
        {
            ids.insert(id);
        }
    }
    Ok(ids)
}

pub fn queue(
    conn: &mut Connection,
    identity: IdentityId,
    text: &str,
    html: &str,
    now: i64,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let account: Option<i64> = tx
        .query_row(
            "SELECT account_id FROM identities WHERE id = ?1",
            [identity.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    let Some(account) = account else {
        return Ok(false);
    };
    write(&tx, identity.0, text, html)?;
    // The last save of an identity wins; an attempt in flight finishes
    // first because the runner handles operations in order.
    let stale: Vec<i64> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, args_json FROM operations
                 WHERE account_id = ?1 AND kind = ?2 AND state IN (?3, ?4)",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map(params![account, SET, PENDING, FAILED], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?))
            })
            .map_err(err)?;
        let mut ids = Vec::new();
        for row in rows {
            let (id, args) = row.map_err(err)?;
            let same = args
                .and_then(|a| serde_json::from_str::<Value>(&a).ok())
                .and_then(|a| a.get("identity").and_then(Value::as_i64))
                == Some(identity.0);
            if same {
                ids.push(id);
            }
        }
        ids
    };
    for id in stale {
        tx.execute("DELETE FROM operations WHERE id = ?1", [id])
            .map_err(err)?;
    }
    tx.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            account,
            SET,
            args(identity, text, html).to_string(),
            PENDING,
            now
        ],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}
