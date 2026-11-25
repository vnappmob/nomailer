//! Storage for local threading (card p5-07): the parent chain of each email
//! and its base subject. See "Local threading" in the architecture
//! document.

use std::collections::BTreeMap;

use nomailer_core::model::{AccountId, EmailId};
use nomailer_core::shell::persistence::{StoreError, ThreadingLookup, ThreadingRow};
use nomailer_core::thread::base_subject;
use rusqlite::{Connection, params, params_from_iter};

use crate::err;

/// Host parameters per query, well below SQLite's limit.
const CHUNK: usize = 400;

/// The stored base subject: `None` when it is empty, so that such emails
/// never match by subject.
pub(crate) fn subject_base(subject: Option<&str>) -> Option<String> {
    subject.map(|s| base_subject(s).0).filter(|b| !b.is_empty())
}

pub(crate) fn store_references(
    tx: &Connection,
    email: i64,
    references: &[String],
) -> Result<(), StoreError> {
    tx.execute("DELETE FROM email_references WHERE email_id = ?1", [email])
        .map_err(err)?;
    let mut insert = tx
        .prepare_cached(
            "INSERT INTO email_references (email_id, position, ref_id) VALUES (?1, ?2, ?3)",
        )
        .map_err(err)?;
    for (position, id) in references.iter().enumerate() {
        insert
            .execute(params![email, i64::try_from(position).map_err(err)?, id])
            .map_err(err)?;
    }
    Ok(())
}

/// Migration 11: the base subject of every stored email.
pub(crate) fn fill_subject_bases(tx: &Connection) -> Result<(), StoreError> {
    let rows: Vec<(i64, Option<String>)> = {
        let mut stmt = tx
            .prepare("SELECT id, subject FROM emails WHERE subject IS NOT NULL")
            .map_err(err)?;
        stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?
    };
    let mut update = tx
        .prepare("UPDATE emails SET subject_base = ?2 WHERE id = ?1")
        .map_err(err)?;
    for (id, subject) in rows {
        if let Some(base) = subject_base(subject.as_deref()) {
            update.execute(params![id, base]).map_err(err)?;
        }
    }
    Ok(())
}

pub(crate) fn rows(
    conn: &Connection,
    account: AccountId,
    lookup: &ThreadingLookup,
) -> Result<Vec<ThreadingRow>, StoreError> {
    let mut ids: Vec<i64> = Vec::new();
    let mut collect = |sql: &str, values: Vec<rusqlite::types::Value>| -> Result<(), StoreError> {
        let mut stmt = conn.prepare(sql).map_err(err)?;
        let found = stmt
            .query_map(params_from_iter(values), |r| r.get::<_, i64>(0))
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        ids.extend(found);
        Ok(())
    };
    use rusqlite::types::Value;
    if lookup.unthreaded > 0 {
        collect(
            "SELECT id FROM emails WHERE account_id = ?1 AND thread_id IS NULL
             ORDER BY received_at DESC, id DESC LIMIT ?2",
            vec![
                Value::from(account.0),
                Value::from(i64::from(lookup.unthreaded)),
            ],
        )?;
    }
    for chunk in lookup.ids.chunks(CHUNK) {
        let marks = placeholders(chunk.len(), 2);
        let mut values = vec![Value::from(account.0)];
        values.extend(chunk.iter().map(|s| Value::from(s.clone())));
        collect(
            &format!(
                "SELECT id FROM emails WHERE account_id = ?1 AND message_id IN ({marks})
                 UNION
                 SELECT e.id FROM email_references r JOIN emails e ON e.id = r.email_id
                  WHERE e.account_id = ?1 AND r.ref_id IN ({marks})"
            ),
            values,
        )?;
    }
    for chunk in lookup.thread_ids.chunks(CHUNK) {
        let marks = placeholders(chunk.len(), 2);
        let mut values = vec![Value::from(account.0)];
        values.extend(chunk.iter().map(|s| Value::from(s.clone())));
        collect(
            &format!("SELECT id FROM emails WHERE account_id = ?1 AND thread_id IN ({marks})"),
            values,
        )?;
    }
    for window in &lookup.subjects {
        collect(
            "SELECT id FROM emails
              WHERE account_id = ?1 AND subject_base = ?2 AND received_at BETWEEN ?3 AND ?4",
            vec![
                Value::from(account.0),
                Value::from(window.base.clone()),
                Value::from(window.from),
                Value::from(window.to),
            ],
        )?;
    }
    ids.sort_unstable();
    ids.dedup();

    let mut out: BTreeMap<i64, ThreadingRow> = BTreeMap::new();
    for chunk in ids.chunks(CHUNK) {
        let marks = placeholders(chunk.len(), 1);
        let mut stmt = conn
            .prepare(&format!(
                "SELECT id, message_id, subject, received_at, thread_id FROM emails
                  WHERE id IN ({marks})"
            ))
            .map_err(err)?;
        let found = stmt
            .query_map(params_from_iter(chunk.iter()), |r| {
                Ok(ThreadingRow {
                    email: EmailId(r.get(0)?),
                    message_id: r.get(1)?,
                    references: Vec::new(),
                    subject: r.get(2)?,
                    received_at: r.get(3)?,
                    thread_id: r.get(4)?,
                })
            })
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        for row in found {
            out.insert(row.email.0, row);
        }
        let mut refs = conn
            .prepare(&format!(
                "SELECT email_id, ref_id FROM email_references
                  WHERE email_id IN ({marks}) ORDER BY email_id, position"
            ))
            .map_err(err)?;
        let pairs = refs
            .query_map(params_from_iter(chunk.iter()), |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        for (email, id) in pairs {
            if let Some(row) = out.get_mut(&email) {
                row.references.push(id);
            }
        }
    }
    Ok(out.into_values().collect())
}

pub(crate) fn set_thread_ids(
    tx: &Connection,
    account: AccountId,
    threads: &[(EmailId, String)],
) -> Result<(), StoreError> {
    let mut update = tx
        .prepare("UPDATE emails SET thread_id = ?3 WHERE id = ?1 AND account_id = ?2")
        .map_err(err)?;
    for (email, thread) in threads {
        update
            .execute(params![email.0, account.0, thread])
            .map_err(err)?;
    }
    Ok(())
}

/// `?n, ?n+1, …` for `count` parameters starting at `first`.
fn placeholders(count: usize, first: usize) -> String {
    (first..first + count)
        .map(|n| format!("?{n}"))
        .collect::<Vec<_>>()
        .join(", ")
}
