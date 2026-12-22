//! Folder changes (card p4-19): rename, move, delete, mark read and empty.
//!
//! See the architecture document, "P4: folder and list housekeeping".

use nomailer_core::backend::mail::{
    EmailChange, Keyword, MailboxChange, RemoteEmailId, RemoteMailboxId,
};
use nomailer_core::model::{AccountId, OperationKind};
use nomailer_core::share;
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::err;

pub const CHANGE_MAILBOX: &str = "change_mailbox";

fn ids(list: &[RemoteMailboxId]) -> Vec<&str> {
    list.iter().map(|m| m.0.as_str()).collect()
}

/// The arguments of a folder change, as stored in `args_json`.
pub fn args(change: &MailboxChange) -> Value {
    match change {
        MailboxChange::Update {
            mailbox,
            name,
            parent,
        } => json!({
            "type": "update", "mailbox": mailbox.0, "name": name,
            "parent": parent.as_ref().map(|p| p.0.as_str()),
        }),
        MailboxChange::Destroy { mailboxes, emails } => {
            json!({ "type": "destroy", "mailboxes": ids(mailboxes), "emails": email_ids(emails) })
        }
        MailboxChange::MarkRead { mailbox, before } => {
            json!({ "type": "markRead", "mailbox": mailbox.0, "before": before })
        }
        MailboxChange::Empty {
            mailbox,
            before,
            children,
            emails,
        } => json!({
            "type": "empty", "mailbox": mailbox.0, "before": before, "children": ids(children),
            "emails": email_ids(emails),
        }),
        MailboxChange::Share {
            mailbox,
            principal,
            rights,
        } => json!({
            "type": "share", "mailbox": mailbox.0, "principal": principal,
            "rights": rights.as_ref().map(share::rights_to_json),
        }),
    }
}

fn email_ids(list: &[RemoteEmailId]) -> Vec<&str> {
    list.iter().map(|e| e.0.as_str()).collect()
}

/// The server copies a change removes (D74); absent in operations written
/// before card p6-03, which read as none.
fn email_list(v: Option<&Value>) -> Option<Vec<RemoteEmailId>> {
    match v {
        None | Some(Value::Null) => Some(Vec::new()),
        Some(v) => v
            .as_array()?
            .iter()
            .map(|e| e.as_str().map(|e| RemoteEmailId(e.to_owned())))
            .collect(),
    }
}

fn id_list(v: &Value) -> Option<Vec<RemoteMailboxId>> {
    v.as_array()?
        .iter()
        .map(|m| m.as_str().map(|m| RemoteMailboxId(m.to_owned())))
        .collect()
}

/// Reads the arguments written by [`args`].
pub fn parse(args: &Value) -> Option<OperationKind> {
    let mailbox = || {
        args.get("mailbox")
            .and_then(Value::as_str)
            .map(|m| RemoteMailboxId(m.to_owned()))
    };
    let change = match args.get("type")?.as_str()? {
        "update" => MailboxChange::Update {
            mailbox: mailbox()?,
            name: args.get("name")?.as_str()?.to_owned(),
            parent: match args.get("parent")? {
                Value::Null => None,
                p => Some(RemoteMailboxId(p.as_str()?.to_owned())),
            },
        },
        "destroy" => MailboxChange::Destroy {
            mailboxes: id_list(args.get("mailboxes")?)?,
            emails: email_list(args.get("emails"))?,
        },
        "markRead" => MailboxChange::MarkRead {
            mailbox: mailbox()?,
            before: args.get("before")?.as_i64()?,
        },
        "empty" => MailboxChange::Empty {
            mailbox: mailbox()?,
            before: args.get("before")?.as_i64()?,
            children: id_list(args.get("children")?)?,
            emails: email_list(args.get("emails"))?,
        },
        "share" => MailboxChange::Share {
            mailbox: mailbox()?,
            principal: args.get("principal")?.as_str()?.to_owned(),
            rights: args
                .get("rights")
                .filter(|r| !r.is_null())
                .map(share::rights_from_json),
        },
        _ => return None,
    };
    Some(OperationKind::ChangeMailbox { change })
}

fn local(
    conn: &Connection,
    account: AccountId,
    remote: &RemoteMailboxId,
) -> Result<Option<i64>, StoreError> {
    conn.query_row(
        "SELECT id FROM mailboxes WHERE account_id = ?1 AND remote_id = ?2",
        params![account.0, remote.0],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

/// Removes a folder with the emails that are only in it.
fn destroy(conn: &Connection, mailbox: i64) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM emails WHERE id IN (SELECT email_id FROM email_mailboxes WHERE mailbox_id = ?1)
           AND NOT EXISTS (SELECT 1 FROM email_mailboxes o
                           WHERE o.email_id = emails.id AND o.mailbox_id <> ?1)",
        [mailbox],
    )
    .map_err(err)?;
    conn.execute("DELETE FROM mailboxes WHERE id = ?1", [mailbox])
        .map_err(err)?;
    Ok(())
}

/// Sets a folder's counts from the emails stored in it.
fn count_stored(conn: &Connection, mailbox: i64) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE mailboxes SET
            total = (SELECT count(*) FROM email_mailboxes WHERE mailbox_id = ?1),
            unread = (SELECT count(*) FROM email_mailboxes m JOIN emails e ON e.id = m.email_id
                      WHERE m.mailbox_id = ?1
                        AND instr(' ' || e.keywords || ' ', ' $seen ') = 0)
         WHERE id = ?1",
        [mailbox],
    )
    .map_err(err)?;
    Ok(())
}

pub fn apply(
    conn: &Connection,
    account: AccountId,
    change: &MailboxChange,
) -> Result<(), StoreError> {
    match change {
        MailboxChange::Update {
            mailbox,
            name,
            parent,
        } => {
            conn.execute(
                "UPDATE mailboxes SET name = ?3, parent_remote_id = ?4
                 WHERE account_id = ?1 AND remote_id = ?2",
                params![account.0, mailbox.0, name, parent.as_ref().map(|p| &p.0)],
            )
            .map_err(err)?;
        }
        MailboxChange::Destroy { mailboxes, .. } => {
            for remote in mailboxes {
                if let Some(id) = local(conn, account, remote)? {
                    destroy(conn, id)?;
                }
            }
        }
        MailboxChange::MarkRead { mailbox, before } => {
            let Some(id) = local(conn, account, mailbox)? else {
                return Ok(());
            };
            let unread: Vec<String> = {
                let mut stmt = conn
                    .prepare(
                        "SELECT e.remote_id FROM email_mailboxes m JOIN emails e ON e.id = m.email_id
                         WHERE m.mailbox_id = ?1
                           AND (e.received_at IS NULL OR e.received_at < ?2)
                           AND instr(' ' || e.keywords || ' ', ' $seen ') = 0",
                    )
                    .map_err(err)?;
                stmt.query_map(params![id, before], |r| r.get(0))
                    .map_err(err)?
                    .collect::<Result<_, _>>()
                    .map_err(err)?
            };
            let seen = EmailChange::Keyword {
                keyword: Keyword::new(Keyword::SEEN),
                set: true,
            };
            for remote in unread {
                crate::changes::apply(
                    conn,
                    account,
                    &nomailer_core::backend::mail::RemoteEmailId(remote),
                    &seen,
                )?;
            }
            conn.execute(
                "UPDATE mailboxes SET unread = (
                    SELECT count(*) FROM email_mailboxes m JOIN emails e ON e.id = m.email_id
                    WHERE m.mailbox_id = ?1 AND instr(' ' || e.keywords || ' ', ' $seen ') = 0)
                 WHERE id = ?1",
                [id],
            )
            .map_err(err)?;
        }
        MailboxChange::Empty {
            mailbox,
            before,
            children,
            ..
        } => {
            if let Some(id) = local(conn, account, mailbox)? {
                // Emails in other folders too only leave this one; their
                // other folders' counts do not change.
                conn.execute(
                    "DELETE FROM emails WHERE id IN (
                        SELECT m.email_id FROM email_mailboxes m JOIN emails e ON e.id = m.email_id
                        WHERE m.mailbox_id = ?1 AND (e.received_at IS NULL OR e.received_at < ?2))
                       AND NOT EXISTS (SELECT 1 FROM email_mailboxes o
                                       WHERE o.email_id = emails.id AND o.mailbox_id <> ?1)",
                    params![id, before],
                )
                .map_err(err)?;
                conn.execute(
                    "DELETE FROM email_mailboxes WHERE mailbox_id = ?1 AND email_id IN (
                        SELECT id FROM emails WHERE received_at IS NULL OR received_at < ?2)",
                    params![id, before],
                )
                .map_err(err)?;
                count_stored(conn, id)?;
            }
            for remote in children {
                if let Some(child) = local(conn, account, remote)? {
                    destroy(conn, child)?;
                }
            }
        }
        MailboxChange::Share {
            mailbox,
            principal,
            rights,
        } => {
            let stored: Option<Option<String>> = conn
                .query_row(
                    "SELECT access FROM mailboxes WHERE account_id = ?1 AND remote_id = ?2",
                    params![account.0, mailbox.0],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            let Some(stored) = stored else {
                return Ok(());
            };
            let mut access = stored
                .as_deref()
                .and_then(share::access_from_text)
                .unwrap_or_else(share::MailboxAccess::full);
            share::apply_share(&mut access, principal, rights.as_ref());
            conn.execute(
                "UPDATE mailboxes SET access = ?3 WHERE account_id = ?1 AND remote_id = ?2",
                params![account.0, mailbox.0, share::access_to_text(&access)],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

pub fn queue(
    conn: &mut Connection,
    account: AccountId,
    change: &MailboxChange,
    local_rules: Option<&str>,
    now: i64,
) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(err)?;
    apply(&tx, account, change)?;
    // Local rules that follow a renamed or moved folder (card p6-03, D74).
    if let Some(text) = local_rules {
        crate::rules::set_local(&tx, account, text)?;
    }
    let replaces = |waiting: &MailboxChange| match (waiting, change) {
        (MailboxChange::Update { mailbox: a, .. }, MailboxChange::Update { mailbox: b, .. })
        | (
            MailboxChange::MarkRead { mailbox: a, .. },
            MailboxChange::MarkRead { mailbox: b, .. },
        ) => a == b,
        (
            MailboxChange::Share {
                mailbox: a,
                principal: p,
                ..
            },
            MailboxChange::Share {
                mailbox: b,
                principal: q,
                ..
            },
        ) => a == b && p == q,
        _ => false,
    };
    let waiting: Vec<(i64, Option<String>)> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, args_json FROM operations
                 WHERE account_id = ?1 AND kind = ?2 AND state = ?3",
            )
            .map_err(err)?;
        stmt.query_map(
            params![account.0, CHANGE_MAILBOX, crate::queue::PENDING],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?
    };
    let newest: Option<i64> = tx
        .query_row(
            "SELECT max(id) FROM operations WHERE account_id = ?1",
            [account.0],
            |r| r.get(0),
        )
        .map_err(err)?;
    for (op, a) in waiting {
        // Something queued since may have taken mail out of the folder that
        // only the earlier mark covers.
        if matches!(change, MailboxChange::MarkRead { .. }) && Some(op) != newest {
            continue;
        }
        let same = a
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| parse(&a))
            .is_some_and(
                |k| matches!(&k, OperationKind::ChangeMailbox { change } if replaces(change)),
            );
        if same {
            tx.execute("DELETE FROM operations WHERE id = ?1", [op])
                .map_err(err)?;
        }
    }
    tx.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            account.0,
            CHANGE_MAILBOX,
            args(change).to_string(),
            crate::queue::PENDING,
            now
        ],
    )
    .map_err(err)?;
    tx.commit().map_err(err)
}
