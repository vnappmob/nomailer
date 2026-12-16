//! The body cache (card ux-35, D49): which emails lack a body, the body
//! window and limit of each account, and eviction. See "Body cache and
//! eviction" in the architecture document.

use nomailer_core::importance::Importance;
use nomailer_core::model::{AccountId, DownloadSpeed, EmailId};
use nomailer_core::shell::persistence::{
    BodyCandidate, BodyPolicy, BodyQuery, BodyWrite, Evicted, Eviction, StoreError,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::{err, role_to_str};

/// The account whose body settings apply: a linked account's parent.
fn root(conn: &Connection, account: AccountId) -> Result<i64, StoreError> {
    Ok(conn
        .query_row(
            "SELECT coalesce(parent_id, id) FROM accounts WHERE id = ?1",
            [account.0],
            |r| r.get(0),
        )
        .optional()
        .map_err(err)?
        .unwrap_or(account.0))
}

/// The accounts that share a body cache: the root and its linked accounts.
const GROUP: &str = "SELECT id FROM accounts WHERE id = ?1 OR parent_id = ?1";

pub(crate) fn set_raw_body(
    conn: &Connection,
    email: EmailId,
    raw: &[u8],
    fetched_at: i64,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO bodies (email_id, raw, size, fetched_at, opened_at)
         VALUES (?1, ?2, length(?2), ?3, NULL)
         ON CONFLICT (email_id) DO UPDATE SET raw = excluded.raw, size = excluded.size,
                                              fetched_at = excluded.fetched_at,
                                              opened_at = NULL",
        params![email.0, raw, fetched_at],
    )
    .map_err(err)?;
    // The stored message is the authority on its own header fields, so a
    // row listed without importance (an email stored before schema 28)
    // gets it as soon as its body is held (card ux-21, D67).
    conn.execute(
        "UPDATE emails SET importance = ?2 WHERE id = ?1 AND importance <> ?2",
        params![email.0, Importance::of(raw).bits()],
    )
    .map_err(err)?;
    Ok(())
}

/// Stores a batch of bodies with their search text in one transaction
/// (card perf-07, D109), instead of three autocommits per body.
pub(crate) fn set_raw_bodies(
    conn: &mut Connection,
    bodies: &[BodyWrite<'_>],
    fetched_at: i64,
) -> Result<(), StoreError> {
    let tx = conn.transaction().map_err(err)?;
    for b in bodies {
        set_raw_body(&tx, b.email, b.raw, fetched_at)?;
        crate::changes::set_body_text(&tx, b.email, b.text)?;
    }
    tx.commit().map_err(err)
}

pub(crate) fn set_body_opened(
    conn: &Connection,
    email: EmailId,
    at: i64,
) -> Result<(), StoreError> {
    conn.execute(
        "UPDATE bodies SET opened_at = ?2 WHERE email_id = ?1",
        params![email.0, at],
    )
    .map_err(err)?;
    Ok(())
}

/// The prefetch's candidate query (card p2-38): it walks the partial index
/// of emails without a body (schema 34) newest first, so the emails that
/// already have theirs are never read. With a time, the walk starts at the
/// newest email and stops at that time instead of reading the older ones.
pub(crate) fn without_body_query(since: bool, mailbox: bool) -> String {
    let since = if since {
        "AND e.received_at >= ?2"
    } else {
        "AND ?2 IS NULL"
    };
    // One folder only (the recent mail of the Inbox, card perf-07).
    let mailbox = if mailbox {
        "AND EXISTS (SELECT 1 FROM email_mailboxes f WHERE f.email_id = e.id AND f.mailbox_id = ?6)"
    } else {
        "AND ?6 IS NULL"
    };
    format!(
        "SELECT e.id, e.size, e.received_at FROM emails e INDEXED BY emails_without_body
         WHERE e.account_id = ?1 AND e.body_size IS NULL
           {since}
           {mailbox}
           AND e.size <= ?3
           AND EXISTS (SELECT 1 FROM email_mailboxes m JOIN mailboxes x ON x.id = m.mailbox_id
                       WHERE m.email_id = e.id
                         AND (x.role IS NULL
                              OR x.role NOT IN (SELECT value FROM json_each(?4))))
         ORDER BY e.received_at DESC, e.id DESC
         LIMIT ?5"
    )
}

pub(crate) fn emails_without_body(
    conn: &Connection,
    account: AccountId,
    query: &BodyQuery,
) -> Result<Vec<BodyCandidate>, StoreError> {
    let skip: Vec<&str> = query.skip_roles.iter().map(|r| role_to_str(*r)).collect();
    let skip = serde_json::to_string(&skip).map_err(err)?;
    let max = i64::try_from(query.max_size).unwrap_or(i64::MAX);
    let mut stmt = conn
        .prepare_cached(&without_body_query(
            query.received_since.is_some(),
            query.mailbox.is_some(),
        ))
        .map_err(err)?;
    stmt.query_map(
        params![
            account.0,
            query.received_since,
            max,
            skip,
            query.limit,
            query.mailbox.map(|m| m.0)
        ],
        |r| {
            Ok(BodyCandidate {
                email: EmailId(r.get(0)?),
                size: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                received_at: r.get(2)?,
            })
        },
    )
    .map_err(err)?
    .collect::<Result<_, _>>()
    .map_err(err)
}

pub(crate) fn body_policy(conn: &Connection, account: AccountId) -> Result<BodyPolicy, StoreError> {
    let root = root(conn, account)?;
    Ok(conn
        .query_row(
            "SELECT body_window_months, body_cache_mb, body_cut, download_speed
             FROM accounts WHERE id = ?1",
            [root],
            |r| {
                Ok(BodyPolicy {
                    window_months: u32::try_from(r.get::<_, i64>(0)?).unwrap_or(0),
                    cache_mb: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                    cut: r.get(2)?,
                    speed: DownloadSpeed::parse(&r.get::<_, String>(3)?).unwrap_or_default(),
                })
            },
        )
        .optional()
        .map_err(err)?
        .unwrap_or_default())
}

pub(crate) fn set_body_policy(
    conn: &Connection,
    account: AccountId,
    window_months: u32,
    cache_mb: u64,
) -> Result<(), StoreError> {
    let root = root(conn, account)?;
    conn.execute(
        "UPDATE accounts SET body_window_months = ?2, body_cache_mb = ?3, body_cut = NULL
         WHERE id = ?1",
        params![
            root,
            window_months,
            i64::try_from(cache_mb).unwrap_or(i64::MAX)
        ],
    )
    .map_err(err)?;
    Ok(())
}

pub(crate) fn set_download_speed(
    conn: &Connection,
    account: AccountId,
    speed: DownloadSpeed,
) -> Result<(), StoreError> {
    let root = root(conn, account)?;
    conn.execute(
        "UPDATE accounts SET download_speed = ?2 WHERE id = ?1",
        params![root, speed.as_str()],
    )
    .map_err(err)?;
    Ok(())
}

pub(crate) fn set_body_cut(
    conn: &Connection,
    account: AccountId,
    cut: Option<i64>,
) -> Result<(), StoreError> {
    let root = root(conn, account)?;
    conn.execute(
        "UPDATE accounts SET body_cut = ?2 WHERE id = ?1",
        params![root, cut],
    )
    .map_err(err)?;
    Ok(())
}

/// The cache usage of a group: the body sizes copied onto the emails
/// (schema 34), read from their partial index without touching a body.
pub(crate) const USAGE_QUERY: &str = "SELECT coalesce(sum(e.body_size), 0)
     FROM emails e INDEXED BY emails_body_sizes
     WHERE e.account_id IN (SELECT id FROM accounts WHERE id = ?1 OR parent_id = ?1)
       AND e.body_size IS NOT NULL AND e.remote_id NOT LIKE 'computer:%'";

fn usage_of(conn: &Connection, root: i64) -> Result<u64, StoreError> {
    let sum: i64 = conn
        .prepare_cached(USAGE_QUERY)
        .map_err(err)?
        .query_row([root], |r| r.get(0))
        .map_err(err)?;
    Ok(u64::try_from(sum).unwrap_or(0))
}

pub(crate) fn body_usage(conn: &Connection, account: AccountId) -> Result<u64, StoreError> {
    usage_of(conn, root(conn, account)?)
}

/// The octets of body text in the search index of the account's group.
pub(crate) fn search_text_usage(conn: &Connection, account: AccountId) -> Result<u64, StoreError> {
    let sum: i64 = conn
        .query_row(
            &format!(
                "SELECT coalesce(sum(length(s.body)), 0)
                 FROM email_search s JOIN emails e ON e.id = s.rowid
                 WHERE e.account_id IN ({GROUP})"
            ),
            [root(conn, account)?],
            |r| r.get(0),
        )
        .map_err(err)?;
    Ok(u64::try_from(sum).unwrap_or(0))
}

/// A body the eviction may remove: the email, the body's size, when the
/// email was received, and whether that is inside the window.
type Evictable = (i64, u64, Option<i64>, bool);

/// Bodies the eviction may remove, in its order: first outside the window,
/// least recently opened first; then inside it, oldest received first.
fn evictable(
    conn: &Connection,
    root: i64,
    eviction: &Eviction,
) -> Result<Vec<Evictable>, StoreError> {
    // Bodies of emails in a Drafts folder are never evicted, nor local mail,
    // which is the only copy (card ux-41, D51).
    let common = format!(
        "FROM bodies b JOIN emails e ON e.id = b.email_id
         WHERE e.account_id IN ({GROUP}) AND e.remote_id NOT LIKE 'computer:%'
           AND NOT EXISTS (SELECT 1 FROM email_mailboxes m JOIN mailboxes x ON x.id = m.mailbox_id
                           WHERE m.email_id = b.email_id AND x.role = 'drafts')"
    );
    let outside = format!(
        "SELECT b.email_id, e.body_size, e.received_at {common}
           AND (e.received_at IS NULL OR (?2 IS NOT NULL AND e.received_at < ?2))
         ORDER BY coalesce(b.opened_at, b.fetched_at, 0), e.received_at, b.email_id"
    );
    // Inside the window only the emails are read (their body sizes are
    // copied onto them, schema 34), so the bodies that stay are not walked.
    let inside = format!(
        "SELECT e.id, e.body_size, e.received_at
         FROM emails e
         WHERE e.account_id IN ({GROUP}) AND e.body_size IS NOT NULL
           AND e.remote_id NOT LIKE 'computer:%'
           AND NOT EXISTS (SELECT 1 FROM email_mailboxes m JOIN mailboxes x ON x.id = m.mailbox_id
                           WHERE m.email_id = e.id AND x.role = 'drafts')
           AND e.received_at IS NOT NULL
           AND (?2 IS NULL OR e.received_at >= ?2)
           AND (?3 IS NULL OR e.received_at < ?3)
         ORDER BY e.received_at, e.id"
    );
    let mut out = Vec::new();
    for (sql, in_window) in [(outside, false), (inside, true)] {
        let mut stmt = conn.prepare(&sql).map_err(err)?;
        let mapped = |r: &rusqlite::Row<'_>| {
            Ok((
                r.get::<_, i64>(0)?,
                u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                r.get::<_, Option<i64>>(2)?,
                in_window,
            ))
        };
        // Each query names only the parameters it uses.
        let rows = if in_window {
            stmt.query_map(
                params![root, eviction.window_start, eviction.in_window_before],
                mapped,
            )
        } else {
            stmt.query_map(params![root, eviction.window_start], mapped)
        }
        .map_err(err)?;
        for row in rows {
            let row = row.map_err(err)?;
            if !eviction.keep.contains(&EmailId(row.0)) {
                out.push(row);
            }
        }
    }
    Ok(out)
}

pub(crate) fn evict_bodies(
    conn: &mut Connection,
    account: AccountId,
    eviction: &Eviction,
) -> Result<Evicted, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let root = root(&tx, account)?;
    let mut usage = usage_of(&tx, root)?;
    let mut done = Evicted {
        usage,
        ..Evicted::default()
    };
    if usage <= eviction.target {
        return Ok(done);
    }
    let candidates = evictable(&tx, root, eviction)?;
    {
        let mut delete = tx
            .prepare("DELETE FROM bodies WHERE email_id = ?1")
            .map_err(err)?;
        for (email, size, received_at, in_window) in candidates {
            if usage <= eviction.target {
                break;
            }
            delete.execute([email]).map_err(err)?;
            usage = usage.saturating_sub(size);
            done.count += 1;
            done.freed = done.freed.saturating_add(size);
            if in_window {
                done.newest_in_window = done.newest_in_window.max(received_at);
            }
        }
    }
    tx.commit().map_err(err)?;
    done.usage = usage;
    Ok(done)
}
