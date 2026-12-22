//! Changes to emails, listing marks and search (mail MVP slice 3).
//!
//! See the architecture document, "Mail MVP slice 3". Stored mailbox counts
//! are the server's from the last sync, adjusted here by local changes.

use std::borrow::Cow;
use std::time::{Duration, Instant};

use nomailer_core::backend::mail::{
    EmailChange, Keyword, RemoteEmailId, RemoteMailbox, RemoteMailboxId,
};
use nomailer_core::model::{
    AccountId, EmailId, EmailListItem, Mailbox, MailboxId, OperationKind, SearchFilters,
};
use nomailer_core::pending::StoredState;
use nomailer_core::search::fold;
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::{LIST_COLUMNS, err, keywords_from_text, keywords_to_text, list_item};

pub const CHANGE: &str = "change_email";
pub const CREATE_MAILBOX: &str = "create_mailbox";

const PENDING: &str = "pending";

/// The arguments of a change operation, as stored in `args_json`.
pub fn change_args(email: &RemoteEmailId, change: &EmailChange) -> Value {
    let change = match change {
        EmailChange::Keyword { keyword, set } => {
            json!({ "type": "keyword", "keyword": keyword.as_str(), "set": set })
        }
        EmailChange::Mailboxes {
            remove,
            add,
            replace,
        } => json!({
            "type": "mailboxes",
            "remove": remove.iter().map(|m| m.0.as_str()).collect::<Vec<_>>(),
            "add": add.0,
            "replace": replace,
        }),
        EmailChange::Destroy => json!({ "type": "destroy" }),
    };
    json!({ "email": email.0, "change": change })
}

/// Reads the arguments written by [`change_args`].
pub fn parse_change(args: &Value) -> Option<OperationKind> {
    let email = RemoteEmailId(args.get("email")?.as_str()?.to_owned());
    let c = args.get("change")?;
    let change = match c.get("type")?.as_str()? {
        "keyword" => EmailChange::Keyword {
            keyword: Keyword::new(c.get("keyword")?.as_str()?),
            set: c.get("set")?.as_bool()?,
        },
        "mailboxes" => EmailChange::Mailboxes {
            remove: c
                .get("remove")?
                .as_array()?
                .iter()
                .map(|m| m.as_str().map(|m| RemoteMailboxId(m.to_owned())))
                .collect::<Option<_>>()?,
            add: RemoteMailboxId(c.get("add")?.as_str()?.to_owned()),
            replace: c.get("replace")?.as_bool()?,
        },
        "destroy" => EmailChange::Destroy,
        _ => return None,
    };
    Some(OperationKind::ChangeEmail { email, change })
}

/// Adds `total` and `unread` to a mailbox's stored counts; unknown counts
/// stay unknown and counts never go below zero.
fn adjust(conn: &Connection, mailbox: i64, total: i64, unread: i64) -> Result<(), StoreError> {
    if total == 0 && unread == 0 {
        return Ok(());
    }
    conn.execute(
        "UPDATE mailboxes SET total = max(total + ?2, 0), unread = max(unread + ?3, 0)
         WHERE id = ?1",
        params![mailbox, total, unread],
    )
    .map_err(err)?;
    Ok(())
}

/// The local id of an email and what the user's changes touch of it.
pub fn stored(
    conn: &Connection,
    account: AccountId,
    email: &RemoteEmailId,
) -> Result<Option<(i64, StoredState)>, StoreError> {
    let Some((id, keywords, received_at)): Option<(i64, String, Option<i64>)> = conn
        .query_row(
            "SELECT id, keywords, received_at FROM emails WHERE account_id = ?1 AND remote_id = ?2",
            params![account.0, email.0],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .optional()
        .map_err(err)?
    else {
        return Ok(None);
    };
    let mut stmt = conn
        .prepare(
            "SELECT b.remote_id FROM email_mailboxes m JOIN mailboxes b ON b.id = m.mailbox_id
             WHERE m.email_id = ?1",
        )
        .map_err(err)?;
    let mailboxes = stmt
        .query_map([id], |r| r.get::<_, String>(0).map(RemoteMailboxId))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    let state = StoredState {
        keywords: keywords_from_text(&keywords),
        mailboxes,
        received_at,
    };
    Ok(Some((id, state)))
}

pub fn apply(
    conn: &Connection,
    account: AccountId,
    email: &RemoteEmailId,
    change: &EmailChange,
) -> Result<bool, StoreError> {
    let Some((id, state)) = stored(conn, account, email)? else {
        return Ok(false);
    };
    let (mut keywords, before) = (state.keywords, state.mailboxes);
    let seen = Keyword::new(Keyword::SEEN);
    let was_unread = i64::from(!keywords.contains(&seen));
    let mut after = before.clone();
    let local = |remote: &RemoteMailboxId| -> Result<Option<i64>, StoreError> {
        conn.query_row(
            "SELECT id FROM mailboxes WHERE account_id = ?1 AND remote_id = ?2",
            params![account.0, remote.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)
    };
    if !change.apply(&mut keywords, &mut after) {
        for remote in &before {
            if let Some(mailbox) = local(remote)? {
                adjust(conn, mailbox, -1, -was_unread)?;
            }
        }
        conn.execute("DELETE FROM emails WHERE id = ?1", [id])
            .map_err(err)?;
        return Ok(true);
    }
    let now_unread = i64::from(!keywords.contains(&seen));
    for remote in before.difference(&after) {
        if let Some(mailbox) = local(remote)? {
            adjust(conn, mailbox, -1, -was_unread)?;
            conn.execute(
                "DELETE FROM email_mailboxes WHERE email_id = ?1 AND mailbox_id = ?2",
                params![id, mailbox],
            )
            .map_err(err)?;
        }
    }
    for remote in after.difference(&before) {
        if let Some(mailbox) = local(remote)? {
            adjust(conn, mailbox, 1, now_unread)?;
            conn.execute(
                "INSERT OR IGNORE INTO email_mailboxes (email_id, mailbox_id) VALUES (?1, ?2)",
                params![id, mailbox],
            )
            .map_err(err)?;
        }
    }
    for remote in before.intersection(&after) {
        if let Some(mailbox) = local(remote)? {
            adjust(conn, mailbox, 0, now_unread - was_unread)?;
        }
    }
    conn.execute(
        "UPDATE emails SET keywords = ?2 WHERE id = ?1",
        params![id, keywords_to_text(&keywords)],
    )
    .map_err(err)?;
    Ok(true)
}

pub fn queue(
    conn: &mut Connection,
    account: AccountId,
    email: &RemoteEmailId,
    change: &EmailChange,
    now: i64,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    if !apply(&tx, account, email, change)? {
        return Ok(false);
    }
    if let EmailChange::Keyword { keyword, .. } = change {
        let mut stmt = tx
            .prepare(
                "SELECT id, args_json FROM operations
                 WHERE account_id = ?1 AND kind = ?2 AND state = ?3",
            )
            .map_err(err)?;
        let waiting: Vec<(i64, Option<String>)> = stmt
            .query_map(params![account.0, CHANGE, PENDING], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        drop(stmt);
        for (op, args) in waiting {
            let same = args
                .as_deref()
                .and_then(|a| serde_json::from_str::<Value>(a).ok())
                .and_then(|a| parse_change(&a))
                .is_some_and(|kind| {
                    matches!(&kind, OperationKind::ChangeEmail {
                        email: e,
                        change: EmailChange::Keyword { keyword: k, .. },
                    } if e == email && k == keyword)
                });
            if same {
                tx.execute("DELETE FROM operations WHERE id = ?1", [op])
                    .map_err(err)?;
            }
        }
    }
    tx.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            account.0,
            CHANGE,
            change_args(email, change).to_string(),
            PENDING,
            now
        ],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

pub fn email_mailboxes(
    conn: &Connection,
    email: EmailId,
) -> Result<Vec<RemoteMailboxId>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT b.remote_id FROM email_mailboxes m JOIN mailboxes b ON b.id = m.mailbox_id
             WHERE m.email_id = ?1 ORDER BY b.remote_id",
        )
        .map_err(err)?;
    stmt.query_map([email.0], |r| r.get::<_, String>(0).map(RemoteMailboxId))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

/// Escapes `%`, `_` and the escape character itself for a `LIKE` pattern
/// that uses `\` as its escape character.
fn like_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        if matches!(c, '%' | '_' | '\\') {
            out.push('\\');
        }
        out.push(c);
    }
    out
}

pub fn search(
    conn: &Connection,
    account: AccountId,
    query: Option<&str>,
    filters: &SearchFilters,
    limit: u32,
) -> Result<Vec<EmailListItem>, StoreError> {
    use rusqlite::types::Value;

    let mut args: Vec<Value> = vec![Value::Integer(account.0)];
    let mut clauses = vec!["e.account_id = ?1".to_owned()];
    fn arg(value: Value, args: &mut Vec<Value>) -> usize {
        args.push(value);
        args.len()
    }
    let from = match query {
        Some(q) => {
            let n = arg(Value::Text(q.to_owned()), &mut args);
            clauses.push(format!("email_search MATCH ?{n}"));
            "email_search s JOIN emails e ON e.id = s.rowid"
        }
        None => "emails e",
    };
    if let Some(mailbox) = filters.mailbox {
        let n = arg(Value::Integer(mailbox.0), &mut args);
        clauses.push(format!(
            "EXISTS (SELECT 1 FROM email_mailboxes m WHERE m.email_id = e.id AND m.mailbox_id = ?{n})"
        ));
    }
    // Each part of a text filter must match (card p4-19).
    for (value, column) in [
        (&filters.from, "e.from_json"),
        (&filters.to, "e.to_json"),
        (&filters.subject, "e.subject"),
    ] {
        for part in value
            .as_deref()
            .map(nomailer_core::search::filter_parts)
            .unwrap_or_default()
        {
            let n = arg(Value::Text(format!("%{}%", like_escape(&part))), &mut args);
            clauses.push(format!("{column} LIKE ?{n} ESCAPE '\\'"));
        }
    }
    if filters.flagged {
        clauses.push("instr(' ' || e.keywords || ' ', ' $flagged ') > 0".to_owned());
    }
    if filters.has_attachment {
        clauses.push("e.has_attachment = 1".to_owned());
    }
    if filters.unread {
        let unread = "instr(' ' || e.keywords || ' ', ' $seen ') = 0";
        clauses.push(if filters.held.is_empty() {
            unread.to_owned()
        } else {
            format!(
                "({unread} OR {})",
                crate::held_condition("e", &filters.held)
            )
        });
    }
    if let Some(after) = filters.after {
        let n = arg(Value::Integer(after), &mut args);
        clauses.push(format!("e.received_at >= ?{n}"));
    }
    if let Some(before) = filters.before {
        let n = arg(Value::Integer(before), &mut args);
        clauses.push(format!("e.received_at < ?{n}"));
    }
    if let Some(keyword) = &filters.keyword {
        let n = arg(Value::Text(format!(" {} ", keyword.as_str())), &mut args);
        clauses.push(format!("instr(' ' || e.keywords || ' ', ?{n}) > 0"));
    }
    if let Some(ids) = &filters.within {
        // Local ids are integers, so listing them is safe.
        let list: Vec<String> = ids.iter().map(|i| i.0.to_string()).collect();
        clauses.push(format!("e.id IN ({})", list.join(",")));
    }
    let n = arg(Value::Integer(i64::from(limit)), &mut args);
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {LIST_COLUMNS} FROM {from} WHERE {}
             ORDER BY e.received_at DESC, e.id DESC LIMIT ?{n}",
            clauses.join(" AND ")
        ))
        .map_err(err)?;
    stmt.query_map(rusqlite::params_from_iter(args), list_item)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

/// Most addresses one lookup binds.
const MAX_LOOKUP_ADDRESSES: usize = 50;

/// Replaces the addresses an email is found by (its senders and recipients,
/// lower case).
pub fn index_correspondents(
    conn: &Connection,
    id: i64,
    lists: &[&[nomailer_core::backend::mail::EmailAddress]],
) -> Result<(), StoreError> {
    conn.execute("DELETE FROM email_correspondents WHERE email_id = ?1", [id])
        .map_err(err)?;
    let mut insert = conn
        .prepare("INSERT OR IGNORE INTO email_correspondents (address, email_id) VALUES (?1, ?2)")
        .map_err(err)?;
    for a in lists.iter().flat_map(|l| l.iter()) {
        let address = a.email.trim().to_lowercase();
        if !address.is_empty() {
            insert.execute(params![address, id]).map_err(err)?;
        }
    }
    Ok(())
}

/// Emails sent from or to any of `addresses`, newest first.
pub fn with_addresses(
    conn: &Connection,
    account: AccountId,
    addresses: &[String],
    limit: u32,
) -> Result<Vec<EmailListItem>, StoreError> {
    if addresses.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let list: Vec<&String> = addresses.iter().take(MAX_LOOKUP_ADDRESSES).collect();
    let marks = vec!["?"; list.len()].join(",");
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {LIST_COLUMNS} FROM emails e
             WHERE e.account_id = ?1
               AND e.id IN (SELECT email_id FROM email_correspondents WHERE address IN ({marks}))
             ORDER BY e.received_at DESC, e.id DESC LIMIT ?{}",
            list.len() + 2
        ))
        .map_err(err)?;
    let mut args: Vec<rusqlite::types::Value> = vec![account.0.into()];
    args.extend(list.iter().map(|a| a.to_lowercase().into()));
    args.push(i64::from(limit).into());
    stmt.query_map(rusqlite::params_from_iter(args), list_item)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

/// Emails with a keyword that starts with `prefix`, newest first.
/// The keyword prefixes with a partial index (migration of card p2-37).
/// They contain no quote, so they can be written as SQL literals.
pub(crate) const INDEXED_PREFIXES: [&str; 3] = [
    nomailer_core::snooze::UNTIL_PREFIX,
    nomailer_core::followup::REMIND_PREFIX,
    nomailer_core::mute::MUTED,
];

/// The query of [`with_keyword_prefix`]; `?1` is the account, `?2` the
/// prefix after a space.
pub(crate) fn keyword_prefix_query(prefix: &str) -> String {
    let term = if INDEXED_PREFIXES.contains(&prefix) {
        format!("instr(' ' || e.keywords, ' {prefix}') > 0 AND ?2 IS NOT NULL")
    } else {
        "instr(' ' || e.keywords, ?2) > 0".to_owned()
    };
    format!(
        "SELECT {LIST_COLUMNS} FROM emails e
         WHERE e.account_id = ?1 AND {term}
         ORDER BY e.received_at DESC, e.id DESC"
    )
}

pub fn with_keyword_prefix(
    conn: &Connection,
    account: AccountId,
    prefix: &str,
) -> Result<Vec<EmailListItem>, StoreError> {
    if prefix.is_empty() {
        return Ok(Vec::new());
    }
    // Keywords are stored space-separated, so a keyword starts after a
    // space. A prefix with a partial index of its own is written as the
    // literal of the index's expression, so SQLite uses that index (card
    // p2-37); the parameter is still bound for the other prefixes.
    let mut stmt = conn.prepare(&keyword_prefix_query(prefix)).map_err(err)?;
    stmt.query_map(params![account.0, format!(" {prefix}")], list_item)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

pub fn by_remote(
    conn: &Connection,
    account: AccountId,
    ids: &[RemoteEmailId],
) -> Result<Vec<EmailListItem>, StoreError> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {LIST_COLUMNS} FROM emails e WHERE e.account_id = ?1 AND e.remote_id = ?2"
        ))
        .map_err(err)?;
    let mut list = Vec::new();
    for id in ids {
        if let Some(item) = stmt
            .query_row(params![account.0, id.0], list_item)
            .optional()
            .map_err(err)?
        {
            list.push(item);
        }
    }
    Ok(list)
}

/// Searchable text of a list of addresses: names and addresses.
pub fn address_text(json: &[&str]) -> String {
    json.iter()
        .flat_map(|j| crate::addresses_from_json(j))
        .map(|a| match a.name {
            Some(name) => format!("{name} {}", a.email),
            None => a.email,
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Writes an email's summary fields to the search index, keeping its body.
pub fn index_summary(
    conn: &Connection,
    id: i64,
    subject: Option<&str>,
    addresses: &str,
    preview: Option<&str>,
) -> Result<(), StoreError> {
    let subject = fold(subject.unwrap_or(""));
    let addresses = fold(addresses);
    let preview = fold(preview.unwrap_or(""));
    let changed = conn
        .execute(
            "UPDATE email_search SET subject = ?2, addresses = ?3, preview = ?4 WHERE rowid = ?1",
            params![id, subject, addresses, preview],
        )
        .map_err(err)?;
    if changed == 0 {
        conn.execute(
            "INSERT INTO email_search (rowid, subject, addresses, preview, body)
             VALUES (?1, ?2, ?3, ?4, '')",
            params![id, subject, addresses, preview],
        )
        .map_err(err)?;
    }
    Ok(())
}

pub fn set_body_text(conn: &Connection, email: EmailId, text: &str) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE email_search SET body = ?2 WHERE rowid = ?1",
        params![email.0, fold(text)],
    )
    .map_err(err)?;
    Ok(())
}

/// Rows read between two looks at the clock in [`refold_step`].
const REFOLD_ROWS: i64 = 25;

/// Folds some of the index rows written before schema version 40 (card
/// perf-12, D111), in one transaction: rows in order until `budget` is spent,
/// at least one page of them. The text comes from the index itself, so bodies
/// that are no longer cached keep theirs. `true` while rows are left.
pub fn refold_step(conn: &mut Connection, budget: Duration) -> Result<bool, StoreError> {
    let started = Instant::now();
    let tx = conn.transaction().map_err(err)?;
    let Some((mut after, upto)) = tx
        .query_row("SELECT after, upto FROM search_refold", [], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })
        .optional()
        .map_err(err)?
    else {
        return Ok(false);
    };
    let mut more = true;
    {
        let mut read = tx
            .prepare(
                "SELECT rowid, subject, addresses, preview, body FROM email_search
                 WHERE rowid > ?1 AND rowid <= ?2 ORDER BY rowid LIMIT ?3",
            )
            .map_err(err)?;
        let mut write = tx
            .prepare(
                "UPDATE email_search SET subject = ?2, addresses = ?3, preview = ?4, body = ?5
                 WHERE rowid = ?1",
            )
            .map_err(err)?;
        loop {
            let rows: Vec<(i64, [String; 4])> = read
                .query_map(params![after, upto, REFOLD_ROWS], |r| {
                    Ok((r.get(0)?, [r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?]))
                })
                .map_err(err)?
                .collect::<Result<_, _>>()
                .map_err(err)?;
            let Some(last) = rows.last().map(|r| r.0) else {
                more = false;
                break;
            };
            for (id, columns) in &rows {
                let folded = columns.each_ref().map(|c| fold(c));
                // Rewriting an FTS5 row indexes it again, so rows without
                // `đ` are left alone.
                if folded.iter().any(|c| matches!(c, Cow::Owned(_))) {
                    let [subject, addresses, preview, body] = &folded;
                    write
                        .execute(params![id, subject, addresses, preview, body])
                        .map_err(err)?;
                }
            }
            after = last;
            if started.elapsed() >= budget {
                break;
            }
        }
    }
    if more {
        tx.execute("UPDATE search_refold SET after = ?1", [after])
            .map_err(err)?;
    } else {
        tx.execute("DELETE FROM search_refold", []).map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(more)
}

/// Indexes the bodies stored before schema version 3, a page at a time so
/// that memory stays bounded. Runs inside the migration's transaction.
pub fn index_stored_bodies(conn: &Connection) -> Result<(), StoreError> {
    const PAGE: i64 = 50;
    let mut stmt = conn
        .prepare("SELECT email_id, raw FROM bodies WHERE email_id > ?1 ORDER BY email_id LIMIT ?2")
        .map_err(err)?;
    let mut after = 0_i64;
    loop {
        let rows: Vec<(i64, Vec<u8>)> = stmt
            .query_map(params![after, PAGE], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        let Some(last) = rows.last().map(|r| r.0) else {
            return Ok(());
        };
        for (id, raw) in rows {
            set_body_text(
                conn,
                EmailId(id),
                &nomailer_core::message::search_text(&raw),
            )?;
        }
        after = last;
    }
}

/// Fills the importance of the emails whose message is stored, for schema 28
/// (card ux-21, D67): a page at a time, reading only the header block of each
/// stored message. Runs inside the migration's transaction.
pub fn backfill_importance(conn: &Connection) -> Result<(), StoreError> {
    const PAGE: i64 = 200;
    let mut stmt = conn
        .prepare(
            "SELECT email_id, substr(raw, 1, 65536) FROM bodies
             WHERE email_id > ?1 ORDER BY email_id LIMIT ?2",
        )
        .map_err(err)?;
    let mut set = conn
        .prepare("UPDATE emails SET importance = ?2 WHERE id = ?1")
        .map_err(err)?;
    let mut after = 0_i64;
    loop {
        let rows: Vec<(i64, Vec<u8>)> = stmt
            .query_map(params![after, PAGE], |r| Ok((r.get(0)?, r.get(1)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        let Some(last) = rows.last().map(|r| r.0) else {
            return Ok(());
        };
        for (id, head) in rows {
            let importance = nomailer_core::importance::Importance::of(&head);
            if importance != nomailer_core::importance::Importance::Normal {
                set.execute(params![id, importance.bits()]).map_err(err)?;
            }
        }
        after = last;
    }
}

/// Remote ids of folders that exist only locally, until the server creates
/// them, start with this.
pub const PLACEHOLDER: &str = "local:";

/// The arguments of a folder creation, as stored in `args_json`.
fn create_mailbox_args(temp: &str, name: &str, parent: Option<&str>) -> Value {
    json!({ "temp": temp, "name": name, "parent": parent })
}

/// Reads the arguments written by [`create_mailbox_args`].
pub fn parse_create_mailbox(args: &Value) -> Option<OperationKind> {
    Some(OperationKind::CreateMailbox {
        temp: RemoteMailboxId(args.get("temp")?.as_str()?.to_owned()),
        name: args.get("name")?.as_str()?.to_owned(),
        parent: match args.get("parent")? {
            Value::Null => None,
            p => Some(RemoteMailboxId(p.as_str()?.to_owned())),
        },
    })
}

pub fn queue_create_mailbox(
    conn: &mut Connection,
    account: AccountId,
    name: &str,
    parent: Option<MailboxId>,
    now: i64,
) -> Result<Option<Mailbox>, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let parent_remote: Option<String> = match parent {
        Some(p) => match tx
            .query_row(
                "SELECT remote_id FROM mailboxes WHERE id = ?1 AND account_id = ?2",
                params![p.0, account.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
        {
            Some(remote) => Some(remote),
            None => return Ok(None),
        },
        None => None,
    };
    let account_exists: bool = tx
        .query_row("SELECT 1 FROM accounts WHERE id = ?1", [account.0], |_| {
            Ok(())
        })
        .optional()
        .map_err(err)?
        .is_some();
    if !account_exists {
        return Ok(None);
    }
    tx.execute(
        "INSERT INTO mailboxes (account_id, remote_id, name, parent_remote_id, total, unread)
         VALUES (?1, ?2, ?3, ?4, 0, 0)",
        params![
            account.0,
            format!("{PLACEHOLDER}pending"),
            name,
            parent_remote
        ],
    )
    .map_err(err)?;
    let id = tx.last_insert_rowid();
    let temp = format!("{PLACEHOLDER}{id}");
    tx.execute(
        "UPDATE mailboxes SET remote_id = ?2 WHERE id = ?1",
        params![id, temp],
    )
    .map_err(err)?;
    tx.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            account.0,
            CREATE_MAILBOX,
            create_mailbox_args(&temp, name, parent_remote.as_deref()).to_string(),
            crate::queue::PENDING,
            now
        ],
    )
    .map_err(err)?;
    let mailbox = tx
        .query_row(
            &format!(
                "SELECT {} FROM mailboxes WHERE id = ?1",
                crate::MAILBOX_COLUMNS
            ),
            [id],
            crate::mailbox_row,
        )
        .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(Some(mailbox))
}

pub fn complete_mailbox_creation(
    conn: &mut Connection,
    account: AccountId,
    temp: &RemoteMailboxId,
    created: &RemoteMailbox,
) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let local: Option<i64> = tx
        .query_row(
            "SELECT id FROM mailboxes WHERE account_id = ?1 AND remote_id = ?2",
            params![account.0, temp.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?;
    if let Some(local) = local {
        let synced: Option<i64> = tx
            .query_row(
                "SELECT id FROM mailboxes WHERE account_id = ?1 AND remote_id = ?2",
                params![account.0, created.id.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        match synced {
            // A sync listed the folder first: its row stays; the
            // placeholder's emails move to it.
            Some(real) => {
                tx.execute(
                    "UPDATE OR IGNORE email_mailboxes SET mailbox_id = ?2 WHERE mailbox_id = ?1",
                    params![local, real],
                )
                .map_err(err)?;
                tx.execute("DELETE FROM mailboxes WHERE id = ?1", [local])
                    .map_err(err)?;
            }
            None => {
                tx.execute(
                    "UPDATE mailboxes SET remote_id = ?2 WHERE id = ?1",
                    params![local, created.id.0],
                )
                .map_err(err)?;
            }
        }
    }
    tx.execute(
        "UPDATE mailboxes SET parent_remote_id = ?3 WHERE account_id = ?1 AND parent_remote_id = ?2",
        params![account.0, temp.0, created.id.0],
    )
    .map_err(err)?;
    // Waiting operations name the folder by its remote id inside JSON text.
    let from = Value::from(temp.0.clone()).to_string();
    let to = Value::from(created.id.0.clone()).to_string();
    tx.execute(
        "UPDATE operations SET args_json = replace(args_json, ?2, ?3)
         WHERE account_id = ?1 AND args_json IS NOT NULL",
        params![account.0, from, to],
    )
    .map_err(err)?;
    tx.commit().map_err(err)
}

pub fn discard_placeholder_mailbox(
    conn: &Connection,
    account: AccountId,
    temp: &RemoteMailboxId,
) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM mailboxes WHERE account_id = ?1
         AND (remote_id = ?2 OR parent_remote_id = ?2)",
        params![account.0, temp.0],
    )
    .map_err(err)?;
    Ok(())
}
