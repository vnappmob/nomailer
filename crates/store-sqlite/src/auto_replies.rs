//! Automatic reply settings and their queued change (card p2-08).
//!
//! See the architecture document, "P2: automatic replies". The table is
//! created when the store opens, outside the numbered migrations.

use nomailer_core::backend::vacation::AutoReplySettings;
use nomailer_core::model::{AccountId, AutoRepliesState, OperationKind};
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::err;

pub const SET: &str = "set_auto_replies";

const PENDING: &str = "pending";
const FAILED: &str = "failed";

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS auto_replies (
    account_id  INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    supported   INTEGER NOT NULL,
    enabled     INTEGER NOT NULL DEFAULT 0,
    from_ms     INTEGER,
    until_ms    INTEGER,
    subject     TEXT,
    text_body   TEXT,
    html_body   TEXT
);
";

/// The arguments of the operation, as stored in `args_json`.
pub fn settings_args(s: &AutoReplySettings) -> Value {
    json!({
        "enabled": s.enabled,
        "from": s.from,
        "until": s.until,
        "subject": s.subject,
        "text": s.text,
        "html": s.html,
    })
}

/// Reads the arguments written by [`settings_args`].
pub fn parse_operation(args: &Value) -> Option<OperationKind> {
    let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::to_owned);
    Some(OperationKind::SetAutoReplies(AutoReplySettings {
        enabled: args.get("enabled")?.as_bool()?,
        from: args.get("from").and_then(Value::as_i64),
        until: args.get("until").and_then(Value::as_i64),
        subject: text("subject"),
        text: text("text"),
        html: text("html"),
    }))
}

pub fn get(conn: &Connection, account: AccountId) -> Result<Option<AutoRepliesState>, StoreError> {
    conn.query_row(
        "SELECT supported, enabled, from_ms, until_ms, subject, text_body, html_body
         FROM auto_replies WHERE account_id = ?1",
        [account.0],
        |r| {
            Ok(AutoRepliesState {
                supported: r.get::<_, i64>(0)? != 0,
                settings: AutoReplySettings {
                    enabled: r.get::<_, i64>(1)? != 0,
                    from: r.get(2)?,
                    until: r.get(3)?,
                    subject: r.get(4)?,
                    text: r.get(5)?,
                    html: r.get(6)?,
                },
            })
        },
    )
    .optional()
    .map_err(err)
}

pub fn set_support(
    conn: &Connection,
    account: AccountId,
    supported: bool,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO auto_replies (account_id, supported) VALUES (?1, ?2)
         ON CONFLICT(account_id) DO UPDATE SET supported = excluded.supported",
        params![account.0, i64::from(supported)],
    )
    .map_err(err)?;
    Ok(())
}

fn write(conn: &Connection, account: AccountId, s: &AutoReplySettings) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO auto_replies
             (account_id, supported, enabled, from_ms, until_ms, subject, text_body, html_body)
         VALUES (?1, 1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(account_id) DO UPDATE SET
             enabled = excluded.enabled, from_ms = excluded.from_ms,
             until_ms = excluded.until_ms, subject = excluded.subject,
             text_body = excluded.text_body, html_body = excluded.html_body",
        params![
            account.0,
            i64::from(s.enabled),
            s.from,
            s.until,
            s.subject,
            s.text,
            s.html
        ],
    )
    .map_err(err)?;
    Ok(())
}

pub fn replace(
    conn: &Connection,
    account: AccountId,
    settings: &AutoReplySettings,
) -> Result<(), StoreError> {
    write(conn, account, settings)
}

pub fn queue(
    conn: &mut Connection,
    account: AccountId,
    settings: &AutoReplySettings,
    now: i64,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let exists: bool = tx
        .query_row("SELECT 1 FROM accounts WHERE id = ?1", [account.0], |_| {
            Ok(())
        })
        .optional()
        .map_err(err)?
        .is_some();
    if !exists {
        return Ok(false);
    }
    write(&tx, account, settings)?;
    // The last save wins; an attempt in flight finishes first because the
    // runner handles operations in order.
    tx.execute(
        "DELETE FROM operations WHERE account_id = ?1 AND kind = ?2 AND state IN (?3, ?4)",
        params![account.0, SET, PENDING, FAILED],
    )
    .map_err(err)?;
    tx.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            account.0,
            SET,
            settings_args(settings).to_string(),
            PENDING,
            now
        ],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}
