//! A moved mailbox and local mail (card ux-41, D51, slices 3 to 5).
//!
//! See "Changing an account's settings" in the architecture document: the
//! rebuild transaction, held keyword changes, signatures held by address,
//! and the folders and messages that are only on this computer.

use std::collections::HashSet;

use nomailer_core::account_change::{HeldChange, NewConnection, OLD_SERVER_MAY_SEND, RebuildPlan};
use nomailer_core::backend::mail::RemoteEmailId;
use nomailer_core::model::{AccountId, EmailId, ON_COMPUTER, ON_COMPUTER_ROOT, SampleEmail};
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, params};

use crate::err;

/// The name of the parent folder of local mail.
pub const ON_COMPUTER_NAME: &str = "On this computer";

/// `LIKE` pattern of local server ids.
fn local_like() -> String {
    format!("{ON_COMPUTER}%")
}

pub fn samples_by_remote(
    conn: &Connection,
    account: AccountId,
    ids: &[RemoteEmailId],
) -> Result<Vec<SampleEmail>, StoreError> {
    let mut stmt = conn
        .prepare("SELECT message_id, size FROM emails WHERE account_id = ?1 AND remote_id = ?2")
        .map_err(err)?;
    let mut out = Vec::new();
    for id in ids {
        let row = stmt
            .query_row(params![account.0, id.0], |r| {
                Ok((r.get::<_, Option<String>>(0)?, r.get::<_, i64>(1)?))
            })
            .optional()
            .map_err(err)?;
        if let Some((message_id, size)) = row {
            out.push(SampleEmail {
                id: id.clone(),
                message_id,
                size: u64::try_from(size).unwrap_or(0),
            });
        }
    }
    Ok(out)
}

/// The rebuild of D51 in one transaction; see `Store::rebuild_account`.
#[allow(clippy::too_many_lines)]
pub fn rebuild(
    conn: &mut Connection,
    account: AccountId,
    plan: &RebuildPlan,
) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let a = account.0;
    let like = local_like();

    // Signatures by address, so they can be attached to the identity with
    // the same address once the new server's identities are listed.
    {
        let mut select = tx
            .prepare(
                "SELECT i.id, lower(i.email), s.text_signature, s.html_signature,
                        l.text_signature, l.html_signature, l.server_html,
                        r.mode, r.text_signature, r.html_signature
                 FROM identities i
                 LEFT JOIN identity_signatures s ON s.identity_id = i.id
                 LEFT JOIN identity_local_signatures l ON l.identity_id = i.id
                 LEFT JOIN identity_reply_signatures r ON r.identity_id = i.id
                 WHERE i.account_id = ?1 ORDER BY i.position DESC, i.id DESC",
            )
            .map_err(err)?;
        let mut insert = tx
            .prepare(
                "INSERT OR REPLACE INTO held_signatures
                    (account_id, email, text_signature, html_signature, local_text, local_html,
                     local_server_html, reply_mode, reply_text, reply_html)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            )
            .map_err(err)?;
        let rows = select
            .query_map([a], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    [
                        r.get::<_, Option<String>>(2)?,
                        r.get::<_, Option<String>>(3)?,
                        r.get::<_, Option<String>>(4)?,
                        r.get::<_, Option<String>>(5)?,
                        r.get::<_, Option<String>>(6)?,
                        r.get::<_, Option<String>>(7)?,
                        r.get::<_, Option<String>>(8)?,
                        r.get::<_, Option<String>>(9)?,
                    ],
                ))
            })
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        // Lowest position last, so it wins for an address used twice.
        for (_, email, v) in rows {
            insert
                .execute(params![
                    a, email, v[0], v[1], v[2], v[3], v[4], v[5], v[6], v[7]
                ])
                .map_err(err)?;
        }
    }

    // Drafts keep their identity's address and forget their server copy.
    tx.execute(
        "UPDATE drafts SET identity_email =
            (SELECT lower(i.email) FROM identities i WHERE i.id = drafts.identity_id)
         WHERE account_id = ?1 AND identity_id IS NOT NULL",
        [a],
    )
    .map_err(err)?;
    tx.execute(
        "UPDATE drafts SET remote_id = NULL, checkpoint = NULL, unconfirmed = 0
         WHERE account_id = ?1",
        [a],
    )
    .map_err(err)?;
    for draft in &plan.held_sends {
        tx.execute(
            "UPDATE drafts SET held = NULL, status = ?2 WHERE id = ?1 AND account_id = ?3",
            params![draft.0, crate::queue::SENDING, a],
        )
        .map_err(err)?;
        tx.execute(
            "INSERT INTO operations
                (account_id, kind, draft_id, state, attempts, next_attempt_at, last_error)
             VALUES (?1, ?2, ?3, ?4, 1, ?5, ?6)",
            params![
                a,
                crate::queue::SEND,
                draft.0,
                crate::queue::FAILED,
                plan.now,
                OLD_SERVER_MAY_SEND
            ],
        )
        .map_err(err)?;
    }
    tx.execute("DELETE FROM identities WHERE account_id = ?1", [a])
        .map_err(err)?;

    for h in &plan.held {
        tx.execute(
            "INSERT INTO held_changes (account_id, message_id, keyword, value, held_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![a, h.message_id, h.keyword, i64::from(h.set), h.held_at],
        )
        .map_err(err)?;
    }
    for op in &plan.dropped {
        tx.execute(
            "DELETE FROM operations WHERE id = ?1 AND account_id = ?2",
            params![op.0, a],
        )
        .map_err(err)?;
    }
    for (op, text) in &plan.refused {
        tx.execute(
            "UPDATE operations SET state = ?3, last_error = ?4 WHERE id = ?1 AND account_id = ?2",
            params![op.0, a, crate::queue::FAILED, text],
        )
        .map_err(err)?;
    }

    let kept: HashSet<&str> = plan.kept_folders.iter().map(|m| m.0.as_str()).collect();
    let is_kept = |remote: &str| kept.contains(remote);

    // Mail the old backend downloaded is the only copy: its folders become
    // local folders under "On this computer", without their roles.
    let has_mail: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM emails WHERE account_id = ?1 AND remote_id NOT LIKE ?2)",
            params![a, like],
            |r| r.get(0),
        )
        .map_err(err)?;
    if plan.keep_downloaded && has_mail {
        convert_downloaded(&tx, a, &kept)?;
    }

    // The store's copy of the server's data goes.
    let gone: Vec<i64> = {
        let mut stmt = tx
            .prepare("SELECT id, remote_id FROM mailboxes WHERE account_id = ?1 AND local = 0")
            .map_err(err)?;
        stmt.query_map([a], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(err)?
            .filter_map(Result::ok)
            .filter(|(_, r)| !is_kept(r))
            .map(|(id, _)| id)
            .collect()
    };
    for id in gone {
        tx.execute("DELETE FROM mailboxes WHERE id = ?1", [id])
            .map_err(err)?;
    }
    tx.execute(
        "DELETE FROM emails WHERE account_id = ?1 AND remote_id NOT LIKE ?2",
        params![a, like],
    )
    .map_err(err)?;
    for sql in [
        "DELETE FROM account_quota WHERE account_id = ?1",
        "DELETE FROM directories WHERE account_id = ?1",
        "DELETE FROM principals WHERE account_id = ?1",
    ] {
        tx.execute(sql, [a]).map_err(err)?;
    }

    // Calendars and contacts: new objects never on the old server are held
    // for a collection of the new server with the same name.
    for (object, notify) in &plan.held_objects {
        tx.execute(
            "UPDATE pim_objects SET
                held_collection = coalesce(
                    (SELECT c.name FROM pim_memberships m
                     JOIN pim_collections c ON c.id = m.collection_id
                     WHERE m.object_id = ?1 ORDER BY c.id LIMIT 1), ''),
                held_notify = ?2, patch_collections = NULL
             WHERE id = ?1 AND account_id = ?3 AND remote_id IS NULL",
            params![object.0, i64::from(*notify), a],
        )
        .map_err(err)?;
    }
    for sql in [
        "DELETE FROM pim_objects WHERE account_id = ?1 AND held_collection IS NULL",
        "DELETE FROM pim_collections WHERE account_id = ?1",
        "DELETE FROM pim_states WHERE account_id = ?1",
        // Bytes downloaded from the old server; files waiting for upload
        // belong to held objects.
        "DELETE FROM pim_blobs WHERE account_id = ?1 AND blob_id IS NOT NULL",
        // Linked accounts and everything stored for them.
        "DELETE FROM accounts WHERE parent_id = ?1",
        "UPDATE accounts SET mail_state = NULL, server_fingerprint = NULL, body_cut = NULL
         WHERE id = ?1",
        // An import resumed later finds or creates its folders by name.
        "UPDATE import_folders SET mailbox = NULL
         WHERE job_id IN (SELECT id FROM import_jobs WHERE account_id = ?1)",
        "UPDATE import_jobs SET calendar_collection = NULL, contacts_collection = NULL
         WHERE account_id = ?1",
    ] {
        tx.execute(sql, [a]).map_err(err)?;
    }
    if let Some(c) = &plan.connection {
        tx.execute(
            "UPDATE accounts SET session_url = ?2, username = ?3, pending_secret = ?4
             WHERE id = ?1",
            params![a, c.session_url, c.username, i64::from(c.pending_secret)],
        )
        .map_err(err)?;
    }
    recount_local(&tx, account)?;
    tx.commit().map_err(err)
}

/// After identities were listed: attaches held signatures to the identity
/// with the same address (queueing a save when the server's differs), and
/// drafts to their identity again. Runs in `replace_identities`'s
/// transaction.
pub fn attach_held(tx: &Connection, account: AccountId, now: i64) -> Result<(), StoreError> {
    let a = account.0;
    type Held = (String, [Option<String>; 8]);
    let held: Vec<Held> = {
        let mut stmt = tx
            .prepare(
                "SELECT email, text_signature, html_signature, local_text, local_html,
                        local_server_html, reply_mode, reply_text, reply_html
                 FROM held_signatures WHERE account_id = ?1",
            )
            .map_err(err)?;
        stmt.query_map([a], |r| {
            Ok((
                r.get(0)?,
                [
                    r.get(1)?,
                    r.get(2)?,
                    r.get(3)?,
                    r.get(4)?,
                    r.get(5)?,
                    r.get(6)?,
                    r.get(7)?,
                    r.get(8)?,
                ],
            ))
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?
    };
    for (email, v) in held {
        let identity: Option<(i64, Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT i.id, s.text_signature, s.html_signature FROM identities i
                 LEFT JOIN identity_signatures s ON s.identity_id = i.id
                 WHERE i.account_id = ?1 AND lower(i.email) = ?2
                 ORDER BY i.position, i.id LIMIT 1",
                params![a, email],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((id, server_text, server_html)) = identity else {
            continue;
        };
        let text = v[0].clone().unwrap_or_default();
        let html = v[1].clone().unwrap_or_default();
        let differs = (!text.is_empty() || !html.is_empty())
            && (server_text.unwrap_or_default() != text || server_html.unwrap_or_default() != html);
        if differs {
            crate::signatures::write(tx, id, &text, &html)?;
            tx.execute(
                "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    a,
                    crate::signatures::SET,
                    crate::signatures::args(nomailer_core::model::IdentityId(id), &text, &html)
                        .to_string(),
                    crate::queue::PENDING,
                    now
                ],
            )
            .map_err(err)?;
        }
        if let (Some(lt), Some(lh), Some(ls)) = (&v[2], &v[3], &v[4]) {
            tx.execute(
                "INSERT OR REPLACE INTO identity_local_signatures
                    (identity_id, text_signature, html_signature, server_html)
                 VALUES (?1, ?2, ?3, ?4)",
                params![id, lt, lh, ls],
            )
            .map_err(err)?;
        }
        if let Some(mode) = &v[5] {
            tx.execute(
                "INSERT OR REPLACE INTO identity_reply_signatures
                    (identity_id, mode, text_signature, html_signature)
                 VALUES (?1, ?2, ?3, ?4)",
                params![
                    id,
                    mode,
                    v[6].clone().unwrap_or_default(),
                    v[7].clone().unwrap_or_default()
                ],
            )
            .map_err(err)?;
        }
        tx.execute(
            "DELETE FROM held_signatures WHERE account_id = ?1 AND email = ?2",
            params![a, email],
        )
        .map_err(err)?;
    }
    tx.execute(
        "UPDATE drafts SET
            identity_id = (SELECT i.id FROM identities i
                           WHERE i.account_id = drafts.account_id
                             AND lower(i.email) = drafts.identity_email
                           ORDER BY i.position, i.id LIMIT 1),
            identity_email = NULL
         WHERE account_id = ?1 AND identity_id IS NULL AND identity_email IS NOT NULL
           AND EXISTS (SELECT 1 FROM identities i WHERE i.account_id = drafts.account_id
                         AND lower(i.email) = drafts.identity_email)",
        [a],
    )
    .map_err(err)?;
    Ok(())
}

pub fn held_changes(conn: &Connection, account: AccountId) -> Result<Vec<HeldChange>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, message_id, keyword, value, held_at, dropped FROM held_changes
             WHERE account_id = ?1 ORDER BY id",
        )
        .map_err(err)?;
    stmt.query_map([account.0], |r| {
        Ok(HeldChange {
            id: r.get(0)?,
            message_id: r.get(1)?,
            keyword: r.get(2)?,
            set: r.get::<_, i64>(3)? != 0,
            held_at: r.get(4)?,
            dropped: r.get::<_, i64>(5)? != 0,
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub fn set_held(conn: &Connection, ids: &[i64], remove: bool) -> Result<(), StoreError> {
    let sql = if remove {
        "DELETE FROM held_changes WHERE id = ?1"
    } else {
        "UPDATE held_changes SET dropped = 1 WHERE id = ?1"
    };
    let mut stmt = conn.prepare(sql).map_err(err)?;
    for id in ids {
        stmt.execute([id]).map_err(err)?;
    }
    Ok(())
}

pub fn emails_by_message_id(
    conn: &Connection,
    account: AccountId,
    message_id: &str,
) -> Result<Vec<EmailId>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id FROM emails WHERE account_id = ?1 AND message_id = ?2
             AND remote_id NOT LIKE ?3 ORDER BY id",
        )
        .map_err(err)?;
    stmt.query_map(params![account.0, message_id, local_like()], |r| {
        r.get(0).map(EmailId)
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub fn local_mail_usage(conn: &Connection, account: AccountId) -> Result<(u32, u64), StoreError> {
    let (count, size): (i64, i64) = conn
        .query_row(
            "SELECT count(*), coalesce(sum(coalesce(b.size, length(b.raw), e.size)), 0)
             FROM emails e LEFT JOIN bodies b ON b.email_id = e.id
             WHERE e.account_id = ?1 AND e.remote_id LIKE ?2",
            params![account.0, local_like()],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .map_err(err)?;
    Ok((
        u32::try_from(count).unwrap_or(u32::MAX),
        u64::try_from(size).unwrap_or(0),
    ))
}

pub fn local_duplicates(conn: &Connection, account: AccountId) -> Result<Vec<EmailId>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT l.id FROM emails l
             WHERE l.account_id = ?1 AND l.remote_id LIKE ?2 AND l.message_id IS NOT NULL
               AND EXISTS (SELECT 1 FROM emails s
                           WHERE s.account_id = l.account_id AND s.message_id = l.message_id
                             AND s.size = l.size AND s.remote_id NOT LIKE ?2)
             ORDER BY l.id",
        )
        .map_err(err)?;
    stmt.query_map(params![account.0, local_like()], |r| r.get(0).map(EmailId))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

pub fn delete_local_emails(
    conn: &mut Connection,
    account: AccountId,
    ids: &[EmailId],
) -> Result<usize, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let mut deleted = 0;
    {
        let mut stmt = tx
            .prepare("DELETE FROM emails WHERE id = ?1 AND account_id = ?2 AND remote_id LIKE ?3")
            .map_err(err)?;
        for id in ids {
            deleted += stmt
                .execute(params![id.0, account.0, local_like()])
                .map_err(err)?;
        }
    }
    recount_local(&tx, account)?;
    tx.commit().map_err(err)?;
    Ok(deleted)
}

/// Counts the messages of the account's local folders; the server's
/// counts of its other folders stay as the server reported them.
pub fn recount_local(conn: &Connection, account: AccountId) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE mailboxes SET
            total = (SELECT count(*) FROM email_mailboxes em WHERE em.mailbox_id = mailboxes.id),
            unread = (SELECT count(*) FROM email_mailboxes em
                      JOIN emails e ON e.id = em.email_id
                      WHERE em.mailbox_id = mailboxes.id
                        AND instr(' ' || e.keywords || ' ', ' $seen ') = 0)
         WHERE account_id = ?1 AND local = 1",
        [account.0],
    )
    .map_err(err)?;
    Ok(())
}

pub fn has_local_copy(
    conn: &Connection,
    account: AccountId,
    message_id: &str,
    size: u64,
) -> Result<bool, StoreError> {
    conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM emails WHERE account_id = ?1 AND message_id = ?2
                        AND size = ?3 AND remote_id LIKE ?4)",
        params![
            account.0,
            message_id,
            i64::try_from(size).unwrap_or(i64::MAX),
            local_like()
        ],
        |r| r.get(0),
    )
    .map_err(err)
}

pub fn restart_downloads(
    conn: &mut Connection,
    account: AccountId,
    state: Option<&str>,
    connection: Option<&NewConnection>,
) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let a = account.0;
    convert_downloaded(&tx, a, &HashSet::new())?;
    // Their effect is in the store; their ids name the old server's mail.
    tx.execute(
        "DELETE FROM operations WHERE account_id = ?1 AND kind IN (?2, ?3)",
        params![a, crate::changes::CHANGE, crate::folders::CHANGE_MAILBOX],
    )
    .map_err(err)?;
    tx.execute(
        "UPDATE accounts SET mail_state = ?2, server_fingerprint = NULL WHERE id = ?1",
        params![a, state],
    )
    .map_err(err)?;
    if let Some(c) = connection {
        tx.execute(
            "UPDATE accounts SET session_url = ?2, username = ?3, pending_secret = ?4
             WHERE id = ?1",
            params![a, c.session_url, c.username, i64::from(c.pending_secret)],
        )
        .map_err(err)?;
    }
    recount_local(&tx, account)?;
    tx.commit().map_err(err)
}

/// Turns every folder of the account that is not local (except the
/// placeholders in `kept`) into a local folder under "On this computer",
/// with its role kept as `local_role`, and every message into local mail.
fn convert_downloaded(tx: &Connection, a: i64, kept: &HashSet<&str>) -> Result<(), StoreError> {
    let like = local_like();
    let is_kept = |remote: &str| kept.contains(remote);
    tx.execute(
        "INSERT INTO mailboxes (account_id, remote_id, name, local, list_complete, backfill_done)
             VALUES (?1, ?2, ?3, 1, 1, 1)
             ON CONFLICT (account_id, remote_id) DO NOTHING",
        params![a, ON_COMPUTER_ROOT, ON_COMPUTER_NAME],
    )
    .map_err(err)?;
    let folders: Vec<(i64, String, Option<String>)> = {
        let mut stmt = tx
            .prepare(
                "SELECT id, remote_id, parent_remote_id FROM mailboxes
                     WHERE account_id = ?1 AND local = 0",
            )
            .map_err(err)?;
        stmt.query_map([a], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?
    };
    let converted: Vec<&(i64, String, Option<String>)> =
        folders.iter().filter(|(_, r, _)| !is_kept(r)).collect();
    for (id, _, parent) in &converted {
        let parent = parent
            .as_deref()
            .and_then(|p| converted.iter().find(|(_, r, _)| r == p))
            .map_or_else(
                || ON_COMPUTER_ROOT.to_owned(),
                |(pid, _, _)| format!("{ON_COMPUTER}{pid}"),
            );
        tx.execute(
            "UPDATE mailboxes SET remote_id = ?2, parent_remote_id = ?3, local = 1,
                        local_role = role, role = NULL, sync_state = NULL, access = NULL,
                        list_complete = 1, backfill_done = 1, backfill_cursor = NULL
                 WHERE id = ?1",
            params![id, format!("{ON_COMPUTER}{id}"), parent],
        )
        .map_err(err)?;
    }
    tx.execute(
        "UPDATE emails SET remote_id = ?2 || id WHERE account_id = ?1 AND remote_id NOT LIKE ?3",
        params![a, ON_COMPUTER, like],
    )
    .map_err(err)?;
    Ok(())
}
