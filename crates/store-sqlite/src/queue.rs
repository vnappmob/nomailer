//! Identities, drafts and the operation queue (mail MVP slice 2).
//!
//! Each function takes a connection or transaction from the store; methods
//! that change a draft and its operations together run in one transaction.

use nomailer_core::importance::Importance;
use nomailer_core::sensitivity::Sensitivity;
use std::collections::HashSet;

use nomailer_core::backend::mail::{EmailAddress, Keyword, RemoteEmailId};
use nomailer_core::backend::submit::{
    OutgoingReport, RemoteIdentity, RemoteIdentityId, WriteCheckpoint,
};
use nomailer_core::mime::{base64, base64_decode};
use nomailer_core::model::{
    AccountId, Draft, DraftContent, DraftId, DraftSource, DraftStatus, EmailId, Identity,
    IdentityId, NewDraft, Operation, OperationId, OperationKind, OperationState, PendingReport,
    QuotaStatus, QuotaUsage, Quote, ReceiptRequests,
};
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde_json::{Value, json};

use crate::{addresses_from_json, addresses_to_json, err};

const SAVE: &str = "save_draft";
pub(crate) const SEND: &str = "send";
const CANCEL_SCHEDULED: &str = "cancel_scheduled";
const DISCARD: &str = "discard_draft";
const SEND_REPORT: &str = "send_report";

pub(crate) const PENDING: &str = "pending";
const IN_FLIGHT: &str = "in_flight";
pub(crate) const FAILED: &str = "failed";

const EDITING: &str = "editing";
pub(crate) const SENDING: &str = "sending";

fn strings_to_json(list: &[String]) -> String {
    Value::from(list.to_vec()).to_string()
}

fn strings_from_json(json: &str) -> Vec<String> {
    serde_json::from_str::<Vec<String>>(json).unwrap_or_default()
}

pub fn replace_identities(
    conn: &mut Connection,
    account: AccountId,
    identities: &[RemoteIdentity],
) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(err)?;
    {
        let mut upsert = tx
            .prepare(
                "INSERT INTO identities (account_id, remote_id, position, name, email)
                 VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (account_id, remote_id) DO UPDATE SET
                    position = excluded.position, name = excluded.name, email = excluded.email
                 RETURNING id",
            )
            .map_err(err)?;
        let waiting = crate::signatures::waiting(&tx, account)?;
        for (position, i) in identities.iter().enumerate() {
            let position = i64::try_from(position).map_err(err)?;
            let local: i64 = upsert
                .query_row(params![account.0, i.id.0, position, i.name, i.email], |r| {
                    r.get(0)
                })
                .map_err(err)?;
            // A save that has not reached the server stays as the user left it.
            if !waiting.contains(&local) {
                crate::signatures::write(&tx, local, &i.text_signature, &i.html_signature)?;
            }
        }
        let keep: HashSet<&str> = identities.iter().map(|i| i.id.0.as_str()).collect();
        let mut existing = tx
            .prepare("SELECT id, remote_id FROM identities WHERE account_id = ?1")
            .map_err(err)?;
        let gone: Vec<i64> = existing
            .query_map([account.0], |r| {
                Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?))
            })
            .map_err(err)?
            .filter_map(Result::ok)
            .filter(|(_, remote)| !keep.contains(remote.as_str()))
            .map(|(id, _)| id)
            .collect();
        for id in gone {
            tx.execute("DELETE FROM identities WHERE id = ?1", [id])
                .map_err(err)?;
        }
    }
    // After a switch to a moved mailbox (card ux-41): signatures and drafts
    // go to the identity with the same address. Due at once.
    crate::moves::attach_held(&tx, account, 0)?;
    tx.commit().map_err(err)
}

pub fn identities(conn: &Connection, account: AccountId) -> Result<Vec<Identity>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT i.id, i.remote_id, i.name, i.email,
                    CASE WHEN l.server_html = COALESCE(s.html_signature, '')
                         THEN l.text_signature ELSE COALESCE(s.text_signature, '') END,
                    CASE WHEN l.server_html = COALESCE(s.html_signature, '')
                         THEN l.html_signature ELSE COALESCE(s.html_signature, '') END,
                    r.mode, r.text_signature, r.html_signature
             FROM identities i LEFT JOIN identity_signatures s ON s.identity_id = i.id
             LEFT JOIN identity_local_signatures l ON l.identity_id = i.id
             LEFT JOIN identity_reply_signatures r ON r.identity_id = i.id
             WHERE i.account_id = ?1 ORDER BY i.position, i.id",
        )
        .map_err(err)?;
    stmt.query_map([account.0], |r| {
        Ok(Identity {
            id: IdentityId(r.get(0)?),
            account,
            remote_id: RemoteIdentityId(r.get(1)?),
            name: r.get(2)?,
            email: r.get(3)?,
            text_signature: r.get(4)?,
            html_signature: r.get(5)?,
            reply_signature: crate::signatures::reply_from_row(r.get(6)?, r.get(7)?, r.get(8)?),
        })
    })
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub fn create_draft(conn: &Connection, draft: &NewDraft) -> Result<DraftId, StoreError> {
    let c = &draft.content;
    conn.execute(
        "INSERT INTO drafts (account_id, message_id, identity_id, to_json, cc_json, bcc_json,
                             subject, body_html, quote_html, quote_text, in_reply_to,
                             references_json, status, updated_at, source_remote_id,
                             source_keyword, on_behalf_name, on_behalf_email, receipts, importance,
                             plain_text, sensitivity)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17,
                 ?18, ?19, ?20, ?21, ?22)",
        params![
            draft.account.0,
            draft.message_id,
            c.identity.map(|i| i.0),
            addresses_to_json(&c.to),
            addresses_to_json(&c.cc),
            addresses_to_json(&c.bcc),
            c.subject,
            c.body_html,
            draft.quote.as_ref().map(|q| q.html.as_str()),
            draft.quote.as_ref().map(|q| q.text.as_str()),
            strings_to_json(&draft.in_reply_to),
            strings_to_json(&draft.references),
            EDITING,
            draft.now,
            draft.source.as_ref().map(|d| d.email.0.as_str()),
            draft.source.as_ref().map(|d| d.keyword.as_str()),
            c.on_behalf_of.as_ref().and_then(|a| a.name.as_deref()),
            c.on_behalf_of.as_ref().map(|a| a.email.as_str()),
            c.receipts.bits(),
            c.importance.bits(),
            c.plain_text,
            c.sensitivity.bits(),
        ],
    )
    .map_err(err)?;
    Ok(DraftId(conn.last_insert_rowid()))
}

const DRAFT_COLUMNS: &str = "id, account_id, message_id, identity_id, to_json, cc_json, bcc_json,
    subject, body_html, quote_html, quote_text, in_reply_to, references_json, remote_id,
    checkpoint, unconfirmed, status, updated_at, source_remote_id, source_keyword, send_at, held,
    on_behalf_name, on_behalf_email, receipts, importance, plain_text, sensitivity";

fn draft_row(r: &Row<'_>) -> rusqlite::Result<Draft> {
    let quote_html: Option<String> = r.get(9)?;
    let quote_text: Option<String> = r.get(10)?;
    let status: String = r.get(16)?;
    Ok(Draft {
        id: DraftId(r.get(0)?),
        account: AccountId(r.get(1)?),
        message_id: r.get(2)?,
        content: DraftContent {
            importance: Importance::from_bits(r.get(25)?),
            sensitivity: Sensitivity::from_bits(r.get(27)?),
            plain_text: r.get::<_, i64>(26)? != 0,
            identity: r.get::<_, Option<i64>>(3)?.map(IdentityId),
            to: addresses_from_json(&r.get::<_, String>(4)?),
            cc: addresses_from_json(&r.get::<_, String>(5)?),
            bcc: addresses_from_json(&r.get::<_, String>(6)?),
            subject: r.get(7)?,
            body_html: r.get(8)?,
            receipts: ReceiptRequests::from_bits(r.get(24)?),
            on_behalf_of: r.get::<_, Option<String>>(23)?.map(|email| EmailAddress {
                name: r.get::<_, Option<String>>(22).ok().flatten(),
                email,
            }),
        },
        quote: match (quote_html, quote_text) {
            (Some(html), Some(text)) => Some(Quote { html, text }),
            _ => None,
        },
        in_reply_to: strings_from_json(&r.get::<_, String>(11)?),
        references: strings_from_json(&r.get::<_, String>(12)?),
        remote_id: r.get::<_, Option<String>>(13)?.map(RemoteEmailId),
        checkpoint: r.get::<_, Option<String>>(14)?.map(WriteCheckpoint),
        unconfirmed: r.get::<_, i64>(15)? != 0,
        status: if status == SENDING {
            DraftStatus::Sending
        } else {
            DraftStatus::Editing
        },
        updated_at: r.get(17)?,
        source: match (
            r.get::<_, Option<String>>(18)?,
            r.get::<_, Option<String>>(19)?,
        ) {
            (Some(email), Some(keyword)) => Some(DraftSource {
                email: RemoteEmailId(email),
                keyword: Keyword::new(&keyword),
            }),
            _ => None,
        },
        send_at: r.get(20)?,
        held: r.get(21)?,
    })
}

pub fn draft(conn: &Connection, draft: DraftId) -> Result<Option<Draft>, StoreError> {
    conn.query_row(
        &format!("SELECT {DRAFT_COLUMNS} FROM drafts WHERE id = ?1"),
        [draft.0],
        draft_row,
    )
    .optional()
    .map_err(err)
}

pub fn drafts(conn: &Connection, account: AccountId) -> Result<Vec<Draft>, StoreError> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {DRAFT_COLUMNS} FROM drafts WHERE account_id = ?1 ORDER BY id"
        ))
        .map_err(err)?;
    stmt.query_map([account.0], draft_row)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

pub fn draft_for_email(conn: &Connection, email: EmailId) -> Result<Option<DraftId>, StoreError> {
    conn.query_row(
        "SELECT d.id FROM emails e JOIN drafts d
            ON d.account_id = e.account_id AND d.message_id = e.message_id
         WHERE e.id = ?1",
        [email.0],
        |r| r.get(0),
    )
    .optional()
    .map(|id| id.map(DraftId))
    .map_err(err)
}

/// Updates an editable draft's content; false if it is gone or frozen.
fn update_content(
    conn: &Connection,
    draft: DraftId,
    content: &DraftContent,
    status: &str,
    now: i64,
) -> Result<bool, StoreError> {
    let changed = conn
        .execute(
            "UPDATE drafts SET identity_id = ?2, to_json = ?3, cc_json = ?4, bcc_json = ?5,
                subject = ?6, body_html = ?7, status = ?8, updated_at = ?9,
                on_behalf_name = ?11, on_behalf_email = ?12, receipts = ?13,
                importance = ?14, plain_text = ?15, sensitivity = ?16
             WHERE id = ?1 AND status = ?10",
            params![
                draft.0,
                content.identity.map(|i| i.0),
                addresses_to_json(&content.to),
                addresses_to_json(&content.cc),
                addresses_to_json(&content.bcc),
                content.subject,
                content.body_html,
                status,
                now,
                EDITING,
                content
                    .on_behalf_of
                    .as_ref()
                    .and_then(|a| a.name.as_deref()),
                content.on_behalf_of.as_ref().map(|a| a.email.as_str()),
                content.receipts.bits(),
                content.importance.bits(),
                content.plain_text,
                content.sensitivity.bits(),
            ],
        )
        .map_err(err)?;
    Ok(changed == 1)
}

fn draft_account(conn: &Connection, draft: DraftId) -> Result<i64, StoreError> {
    conn.query_row(
        "SELECT account_id FROM drafts WHERE id = ?1",
        [draft.0],
        |r| r.get(0),
    )
    .map_err(err)
}

/// Makes sure one save of `draft` is waiting, due at `now`.
pub(crate) fn enqueue_save(tx: &Connection, draft: DraftId, now: i64) -> Result<(), StoreError> {
    // One waiting save is enough: it reads the latest content when it runs.
    // A save in flight read older content, so another one is queued.
    let waiting = tx
        .execute(
            "UPDATE operations SET state = ?3, next_attempt_at = ?2
             WHERE draft_id = ?1 AND kind = ?4 AND state IN (?3, ?5)",
            params![draft.0, now, PENDING, SAVE, FAILED],
        )
        .map_err(err)?;
    if waiting == 0 {
        let account = draft_account(tx, draft)?;
        tx.execute(
            "INSERT INTO operations (account_id, kind, draft_id, state, next_attempt_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![account, SAVE, draft.0, PENDING, now],
        )
        .map_err(err)?;
    }
    Ok(())
}

pub fn save_draft(
    conn: &mut Connection,
    draft: DraftId,
    content: &DraftContent,
    now: i64,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    if !update_content(&tx, draft, content, EDITING, now)? {
        return Ok(false);
    }
    enqueue_save(&tx, draft, now)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

pub fn drop_draft_quote(conn: &Connection, draft: DraftId) -> Result<bool, StoreError> {
    let changed = conn
        .execute(
            "UPDATE drafts SET quote_html = NULL, quote_text = NULL
             WHERE id = ?1 AND status = ?2",
            params![draft.0, EDITING],
        )
        .map_err(err)?;
    Ok(changed > 0)
}

pub fn queue_send(
    conn: &mut Connection,
    draft: DraftId,
    content: &DraftContent,
    now: i64,
    send_at: Option<i64>,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    if !update_content(&tx, draft, content, SENDING, now)? {
        return Ok(false);
    }
    tx.execute(
        "UPDATE drafts SET send_at = ?2, held = NULL WHERE id = ?1",
        params![draft.0, send_at],
    )
    .map_err(err)?;
    // A save in flight finishes and records its copy; the send replaces it.
    tx.execute(
        "DELETE FROM operations WHERE draft_id = ?1 AND kind = ?2 AND state != ?3",
        params![draft.0, SAVE, IN_FLIGHT],
    )
    .map_err(err)?;
    let account = draft_account(&tx, draft)?;
    tx.execute(
        "INSERT INTO operations (account_id, kind, draft_id, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![account, SEND, draft.0, PENDING, now],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

pub fn reopen_draft(conn: &mut Connection, draft: DraftId) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let removed = tx
        .execute(
            "DELETE FROM operations WHERE draft_id = ?1 AND kind = ?2 AND state IN (?3, ?4)",
            params![draft.0, SEND, FAILED, PENDING],
        )
        .map_err(err)?;
    if removed == 0 {
        return Ok(false);
    }
    tx.execute(
        "UPDATE drafts SET status = ?2, send_at = NULL WHERE id = ?1",
        params![draft.0, EDITING],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

pub fn record_send_held(
    conn: &Connection,
    draft: DraftId,
    submission: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE drafts SET held = ?2 WHERE id = ?1",
        params![draft.0, submission],
    )
    .map_err(err)?;
    Ok(())
}

pub fn reopen_held(
    conn: &mut Connection,
    draft: DraftId,
    remote_id: &RemoteEmailId,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let changed = tx
        .execute(
            "UPDATE drafts SET status = ?2, send_at = NULL, held = NULL, remote_id = ?3,
                checkpoint = NULL, unconfirmed = 0
             WHERE id = ?1",
            params![draft.0, EDITING, remote_id.0],
        )
        .map_err(err)?;
    tx.execute(
        "DELETE FROM operations WHERE draft_id = ?1 AND kind = ?2",
        params![draft.0, CANCEL_SCHEDULED],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(changed == 1)
}

pub fn purge_released(conn: &Connection, before: i64) -> Result<usize, StoreError> {
    conn.execute(
        "DELETE FROM drafts WHERE held IS NOT NULL AND send_at < ?1",
        [before],
    )
    .map_err(err)
}

pub fn queue_cancel_scheduled(
    conn: &mut Connection,
    draft: DraftId,
    now: i64,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let held: bool = tx
        .query_row(
            "SELECT held IS NOT NULL FROM drafts WHERE id = ?1",
            [draft.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .unwrap_or(false);
    if !held {
        return Ok(false);
    }
    let queued: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE draft_id = ?1 AND kind = ?2)",
            params![draft.0, CANCEL_SCHEDULED],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !queued {
        let account = draft_account(&tx, draft)?;
        tx.execute(
            "INSERT INTO operations (account_id, kind, draft_id, state, next_attempt_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![account, CANCEL_SCHEDULED, draft.0, PENDING, now],
        )
        .map_err(err)?;
    }
    tx.commit().map_err(err)?;
    Ok(true)
}

pub fn quota(conn: &Connection, account: AccountId) -> Result<QuotaStatus, StoreError> {
    let row = conn.query_row(
        "SELECT used, hard_limit, soft_limit, warn_limit, unlimited FROM account_quota WHERE account_id = ?1",
        [account.0],
        |r| {
            let n = |i: usize| -> rusqlite::Result<Option<u64>> {
                Ok(r.get::<_, Option<i64>>(i)?
                    .and_then(|v| u64::try_from(v).ok()))
            };
            if r.get::<_, i64>(4)? != 0 {
                return Ok(QuotaStatus::Unlimited);
            }
            Ok(QuotaStatus::Limited(QuotaUsage {
                used: n(0)?.unwrap_or(0),
                hard_limit: n(1)?.unwrap_or(0),
                soft_limit: n(2)?,
                warn_limit: n(3)?,
            }))
        },
    )
    .optional()
    .map_err(err)?;
    Ok(row.unwrap_or(QuotaStatus::Unsupported))
}

pub fn set_quota(
    conn: &Connection,
    account: AccountId,
    quota: QuotaStatus,
) -> Result<(), StoreError> {
    let q = match quota {
        QuotaStatus::Limited(q) => q,
        QuotaStatus::Unlimited => {
            conn.execute(
                "INSERT INTO account_quota (account_id, used, hard_limit, soft_limit, warn_limit, unlimited)
                 VALUES (?1, 0, 0, NULL, NULL, 1)
                 ON CONFLICT(account_id) DO UPDATE SET used = 0, hard_limit = 0,
                    soft_limit = NULL, warn_limit = NULL, unlimited = 1",
                [account.0],
            )
            .map_err(err)?;
            return Ok(());
        }
        QuotaStatus::Unsupported => {
            conn.execute(
                "DELETE FROM account_quota WHERE account_id = ?1",
                [account.0],
            )
            .map_err(err)?;
            return Ok(());
        }
    };
    // SQLite integers are signed 64-bit; a limit beyond that is capped.
    let n = |v: u64| i64::try_from(v).unwrap_or(i64::MAX);
    conn.execute(
        "INSERT INTO account_quota (account_id, used, hard_limit, soft_limit, warn_limit, unlimited)
         VALUES (?1, ?2, ?3, ?4, ?5, 0)
         ON CONFLICT(account_id) DO UPDATE SET used = ?2, hard_limit = ?3,
            soft_limit = ?4, warn_limit = ?5, unlimited = 0",
        params![
            account.0,
            n(q.used),
            n(q.hard_limit),
            q.soft_limit.map(n),
            q.warn_limit.map(n)
        ],
    )
    .map_err(err)?;
    Ok(())
}

pub fn queue_discard(conn: &mut Connection, id: DraftId, now: i64) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(err)?;
    discard_in(&tx, id, now)?;
    tx.commit().map_err(err)
}

pub fn move_draft(
    conn: &mut Connection,
    old: DraftId,
    new: &NewDraft,
) -> Result<Option<DraftId>, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    match draft(&tx, old)? {
        Some(d) if d.status == DraftStatus::Editing => {}
        _ => return Ok(None),
    }
    let id = create_draft(&tx, new)?;
    tx.execute(
        "INSERT INTO draft_attachments (draft_id, name, content_type, size, data)
         SELECT ?1, name, content_type, size, data FROM draft_attachments
         WHERE draft_id = ?2 ORDER BY id",
        params![id.0, old.0],
    )
    .map_err(err)?;
    discard_in(&tx, old, new.now)?;
    enqueue_save(&tx, id, new.now)?;
    tx.commit().map_err(err)?;
    Ok(Some(id))
}

/// Deletes a draft and queues the removal of copies it may have on the
/// server, inside the caller's transaction.
fn discard_in(tx: &Connection, id: DraftId, now: i64) -> Result<(), StoreError> {
    let Some(d) = draft(tx, id)? else {
        return Ok(());
    };
    // An operation in flight may still create a copy: its attempt marked
    // the draft unconfirmed before it left, so the discard looks for it.
    let attempted: bool = tx
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE draft_id = ?1 AND attempts > 0)",
            [id.0],
            |r| r.get(0),
        )
        .map_err(err)?;
    let unconfirmed_since = if d.unconfirmed || attempted {
        d.checkpoint.as_ref().map(|c| c.0.clone())
    } else {
        None
    };
    tx.execute("DELETE FROM drafts WHERE id = ?1", [id.0])
        .map_err(err)?;
    // A first attempt still in flight has no checkpoint yet; the queue
    // queues the removal of what it creates once it ends.
    if d.remote_id.is_some() || unconfirmed_since.is_some() {
        insert_discard(
            tx,
            d.account,
            &d.message_id,
            d.remote_id.as_ref(),
            unconfirmed_since.as_deref(),
            now,
        )?;
    }
    Ok(())
}

pub fn insert_discard(
    conn: &Connection,
    account: AccountId,
    message_id: &str,
    remote_id: Option<&RemoteEmailId>,
    unconfirmed_since: Option<&str>,
    now: i64,
) -> Result<(), StoreError> {
    let args = json!({
        "messageId": message_id,
        "remoteId": remote_id.map(|r| r.0.as_str()),
        "unconfirmedSince": unconfirmed_since,
    });
    conn.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![account.0, DISCARD, args.to_string(), PENDING, now],
    )
    .map_err(err)?;
    Ok(())
}

fn report_args(report: &PendingReport) -> Value {
    let r = &report.report;
    json!({
        "email": report.email.0,
        "messageId": r.message_id,
        "identity": r.identity.as_ref().map(|i| i.0.as_str()),
        "from": addresses_to_json(std::slice::from_ref(&r.from)),
        "to": addresses_to_json(&r.to),
        // The raw message may hold 8-bit header text of the original.
        "raw": base64(&r.raw),
        "checkpoint": report.checkpoint.as_ref().map(|c| c.0.as_str()),
        "unconfirmed": report.unconfirmed,
    })
}

fn parse_report(args: &Value) -> Option<PendingReport> {
    let text = |key: &str| args.get(key).and_then(Value::as_str);
    Some(PendingReport {
        email: RemoteEmailId(text("email")?.to_owned()),
        report: OutgoingReport {
            message_id: text("messageId")?.to_owned(),
            identity: text("identity").map(|i| RemoteIdentityId(i.to_owned())),
            from: addresses_from_json(text("from")?).into_iter().next()?,
            to: addresses_from_json(text("to")?),
            raw: base64_decode(text("raw")?)?,
        },
        checkpoint: text("checkpoint").map(|c| WriteCheckpoint(c.to_owned())),
        unconfirmed: args
            .get("unconfirmed")
            .and_then(Value::as_bool)
            .unwrap_or(false),
    })
}

pub fn queue_report(
    conn: &Connection,
    account: AccountId,
    report: &PendingReport,
    now: i64,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            account.0,
            SEND_REPORT,
            report_args(report).to_string(),
            PENDING,
            now
        ],
    )
    .map_err(err)?;
    Ok(())
}

pub fn set_report_checkpoint(
    conn: &Connection,
    op: OperationId,
    checkpoint: Option<&WriteCheckpoint>,
    unconfirmed: bool,
) -> Result<(), StoreError> {
    let args: Option<String> = conn
        .query_row(
            "SELECT args_json FROM operations WHERE id = ?1 AND kind = ?2",
            params![op.0, SEND_REPORT],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .flatten();
    let Some(mut report) = args
        .as_deref()
        .and_then(|a| serde_json::from_str::<Value>(a).ok())
        .and_then(|a| parse_report(&a))
    else {
        return Ok(());
    };
    report.checkpoint = checkpoint.cloned();
    report.unconfirmed = unconfirmed;
    conn.execute(
        "UPDATE operations SET args_json = ?2 WHERE id = ?1",
        params![op.0, report_args(&report).to_string()],
    )
    .map_err(err)?;
    Ok(())
}

pub fn set_draft_checkpoint(
    conn: &Connection,
    draft: DraftId,
    checkpoint: Option<&WriteCheckpoint>,
    unconfirmed: bool,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE drafts SET checkpoint = ?2, unconfirmed = ?3 WHERE id = ?1",
        params![
            draft.0,
            checkpoint.map(|c| c.0.as_str()),
            i64::from(unconfirmed)
        ],
    )
    .map_err(err)?;
    Ok(())
}

pub fn record_draft_saved(
    conn: &Connection,
    draft: DraftId,
    remote_id: &RemoteEmailId,
    checkpoint: &WriteCheckpoint,
) -> Result<bool, StoreError> {
    let changed = conn
        .execute(
            "UPDATE drafts SET remote_id = ?2, checkpoint = ?3, unconfirmed = 0 WHERE id = ?1",
            params![draft.0, remote_id.0, checkpoint.0],
        )
        .map_err(err)?;
    Ok(changed == 1)
}

const OPERATION_COLUMNS: &str =
    "id, account_id, kind, draft_id, args_json, state, attempts, next_attempt_at, last_error";

fn operation_row(r: &Row<'_>) -> rusqlite::Result<Operation> {
    let kind: String = r.get(2)?;
    let draft: Option<i64> = r.get(3)?;
    let args: Option<String> = r.get(4)?;
    let state: String = r.get(5)?;
    let invalid = || {
        rusqlite::Error::FromSqlConversionFailure(
            2,
            rusqlite::types::Type::Text,
            "unknown operation".into(),
        )
    };
    let kind = match (kind.as_str(), draft) {
        (SAVE, Some(d)) => OperationKind::SaveDraft(DraftId(d)),
        (SEND, Some(d)) => OperationKind::Send(DraftId(d)),
        (CANCEL_SCHEDULED, Some(d)) => OperationKind::CancelScheduled(DraftId(d)),
        (crate::changes::CHANGE, _) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| crate::changes::parse_change(&a))
            .ok_or_else(invalid)?,
        (crate::folders::CHANGE_MAILBOX, _) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| crate::folders::parse(&a))
            .ok_or_else(invalid)?,
        (crate::changes::CREATE_MAILBOX, _) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| crate::changes::parse_create_mailbox(&a))
            .ok_or_else(invalid)?,
        (crate::auto_replies::SET, _) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| crate::auto_replies::parse_operation(&a))
            .ok_or_else(invalid)?,
        (crate::signatures::SET, _) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| crate::signatures::parse_operation(&a))
            .ok_or_else(invalid)?,
        (crate::templates::SAVE | crate::templates::DELETE, _) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| crate::templates::parse_operation(&kind, &a))
            .ok_or_else(invalid)?,
        (crate::rules::SET, _) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| crate::rules::parse_operation(&a))
            .ok_or_else(invalid)?,
        (
            crate::pim::SAVE
            | crate::pim::SAVE_COLLECTION
            | crate::pim::CREATE_COLLECTION
            | crate::pim::DESTROY,
            _,
        ) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| crate::pim::parse_operation(&kind, &a))
            .ok_or_else(invalid)?,
        (SEND_REPORT, _) => args
            .as_deref()
            .and_then(|a| serde_json::from_str::<Value>(a).ok())
            .and_then(|a| parse_report(&a))
            .map(|r| OperationKind::SendReport(Box::new(r)))
            .ok_or_else(invalid)?,
        (DISCARD, _) => {
            let args: Value = args
                .as_deref()
                .and_then(|a| serde_json::from_str(a).ok())
                .ok_or_else(invalid)?;
            let text = |key: &str| args.get(key).and_then(Value::as_str).map(str::to_owned);
            OperationKind::DiscardDraft {
                message_id: text("messageId").ok_or_else(invalid)?,
                remote_id: text("remoteId").map(RemoteEmailId),
                unconfirmed_since: text("unconfirmedSince").map(WriteCheckpoint),
            }
        }
        _ => return Err(invalid()),
    };
    Ok(Operation {
        id: OperationId(r.get(0)?),
        account: AccountId(r.get(1)?),
        kind,
        state: match state.as_str() {
            IN_FLIGHT => OperationState::InFlight,
            FAILED => OperationState::Failed,
            _ => OperationState::Pending,
        },
        attempts: u32::try_from(r.get::<_, i64>(6)?).unwrap_or(u32::MAX),
        next_attempt_at: r.get(7)?,
        last_error: r.get(8)?,
    })
}

pub fn due_operations(conn: &Connection, now: i64) -> Result<Vec<Operation>, StoreError> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {OPERATION_COLUMNS} FROM operations
             WHERE state = ?1 AND next_attempt_at <= ?2 ORDER BY id"
        ))
        .map_err(err)?;
    stmt.query_map(params![PENDING, now], operation_row)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

pub fn next_due(conn: &Connection) -> Result<Option<i64>, StoreError> {
    conn.query_row(
        "SELECT MIN(next_attempt_at) FROM operations WHERE state = ?1",
        [PENDING],
        |r| r.get(0),
    )
    .map_err(err)
}

pub fn operations(conn: &Connection, account: AccountId) -> Result<Vec<Operation>, StoreError> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {OPERATION_COLUMNS} FROM operations WHERE account_id = ?1 ORDER BY id"
        ))
        .map_err(err)?;
    stmt.query_map([account.0], operation_row)
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
}

pub fn operation(conn: &Connection, op: OperationId) -> Result<Option<Operation>, StoreError> {
    conn.query_row(
        &format!("SELECT {OPERATION_COLUMNS} FROM operations WHERE id = ?1"),
        [op.0],
        operation_row,
    )
    .optional()
    .map_err(err)
}

pub fn begin_attempt(conn: &Connection, op: OperationId) -> Result<bool, StoreError> {
    let changed = conn
        .execute(
            "UPDATE operations SET state = ?2, attempts = attempts + 1
             WHERE id = ?1 AND state = ?3",
            params![op.0, IN_FLIGHT, PENDING],
        )
        .map_err(err)?;
    Ok(changed == 1)
}

pub fn finish_operation(conn: &Connection, op: OperationId) -> Result<(), StoreError> {
    conn.execute("DELETE FROM operations WHERE id = ?1", [op.0])
        .map_err(err)?;
    Ok(())
}

pub fn defer_operation(
    conn: &Connection,
    op: OperationId,
    next_attempt_at: i64,
    error: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE operations SET state = ?2, next_attempt_at = ?3, last_error = ?4 WHERE id = ?1",
        params![op.0, PENDING, next_attempt_at, error],
    )
    .map_err(err)?;
    Ok(())
}

pub fn fail_operation(conn: &Connection, op: OperationId, error: &str) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE operations SET state = ?2, last_error = ?3 WHERE id = ?1",
        params![op.0, FAILED, error],
    )
    .map_err(err)?;
    Ok(())
}

pub fn retry_draft_operations(
    conn: &Connection,
    draft: DraftId,
    now: i64,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE operations SET state = ?2, next_attempt_at = ?3
         WHERE draft_id = ?1 AND state IN (?2, ?4)",
        params![draft.0, PENDING, now, FAILED],
    )
    .map_err(err)?;
    Ok(())
}

pub fn wake_operations(conn: &Connection, account: AccountId, now: i64) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE operations SET next_attempt_at = ?3
         WHERE account_id = ?1 AND state = ?2 AND next_attempt_at > ?3",
        params![account.0, PENDING, now],
    )
    .map_err(err)?;
    Ok(())
}

pub fn reset_in_flight(conn: &Connection) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE operations SET state = ?1 WHERE state = ?2",
        params![PENDING, IN_FLIGHT],
    )
    .map_err(err)?;
    Ok(())
}
