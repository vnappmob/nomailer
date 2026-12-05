//! Calendars and contacts (P3, D29).
//!
//! Schema version 6, described in the architecture document, "P3: calendar
//! and contacts core". Objects keep the server's JSON body and the local
//! patch apart; the store only merges them on confirmed writes.

use std::collections::HashMap;

use nomailer_core::backend::pim::{PimKind, RemoteCollection, RemoteCollectionId, RemoteObjectId};
use nomailer_core::model::{AccountId, OperationKind};
use nomailer_core::pim::refused::{
    RefusalReason, RefusedAction, RefusedChange, RefusedId, RefusedItem,
};
use nomailer_core::pim::reminders::{ReminderKey, ReminderState};
use nomailer_core::pim::store::{BlobPurpose, NewObject, PimBlob, ServerWrite};
use nomailer_core::pim::{
    Collection, CollectionId, LocalPatch, NEW_COLLECTION, ObjectId, ObjectIndex, PimStore,
    StoredObject, apply_patch, diff,
};
use nomailer_core::share::{self, Rights};
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};
use serde_json::{Map, Value, json};

use crate::{SqliteStore, err};

pub const MIGRATION: &str = r"
CREATE TABLE pim_states (
    account_id     INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind           TEXT NOT NULL,
    objects_state  TEXT,
    PRIMARY KEY (account_id, kind)
);
CREATE TABLE pim_collections (
    id          INTEGER PRIMARY KEY,
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind        TEXT NOT NULL,
    remote_id   TEXT NOT NULL,
    name        TEXT NOT NULL,
    color       TEXT,
    sort_order  INTEGER NOT NULL DEFAULT 0,
    is_default  INTEGER NOT NULL DEFAULT 0,
    is_visible  INTEGER NOT NULL DEFAULT 1,
    may_write   INTEGER NOT NULL DEFAULT 1,
    may_delete  INTEGER NOT NULL DEFAULT 1,
    UNIQUE (account_id, kind, remote_id)
);
CREATE TABLE pim_objects (
    id                  INTEGER PRIMARY KEY,
    account_id          INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    kind                TEXT NOT NULL,
    remote_id           TEXT,
    uid                 TEXT NOT NULL,
    server_json         TEXT,
    server_collections  TEXT,
    patch_json          TEXT NOT NULL DEFAULT '{}',
    patch_collections   TEXT,
    deleted             INTEGER NOT NULL DEFAULT 0,
    title               TEXT NOT NULL DEFAULT '',
    range_start         INTEGER,
    range_end           INTEGER,
    search_text         TEXT NOT NULL DEFAULT ''
);
CREATE UNIQUE INDEX pim_objects_by_remote ON pim_objects (account_id, kind, remote_id)
    WHERE remote_id IS NOT NULL;
CREATE INDEX pim_objects_by_uid ON pim_objects (account_id, kind, uid);
CREATE INDEX pim_objects_by_range ON pim_objects (account_id, kind, range_start);
CREATE TABLE pim_memberships (
    object_id      INTEGER NOT NULL REFERENCES pim_objects(id) ON DELETE CASCADE,
    collection_id  INTEGER NOT NULL REFERENCES pim_collections(id) ON DELETE CASCADE,
    PRIMARY KEY (object_id, collection_id)
);
";

/// Version 7: the colour a user chose for a calendar, until the server has it.
pub const MIGRATION_COLLECTION_COLOR: &str = r"
ALTER TABLE pim_collections ADD COLUMN pending_color TEXT;
CREATE TABLE pim_reminder_states (
    object_id      INTEGER NOT NULL REFERENCES pim_objects(id) ON DELETE CASCADE,
    recurrence_id  TEXT NOT NULL DEFAULT '',
    alert          TEXT NOT NULL,
    fire_at        INTEGER NOT NULL,
    dismissed      INTEGER NOT NULL DEFAULT 0,
    snooze_until   INTEGER,
    PRIMARY KEY (object_id, recurrence_id, alert)
);
";

/// Version 12: the addresses an event is found by (card p4-12).
pub const MIGRATION_PARTICIPANTS: &str = r"
CREATE TABLE pim_participants (
    object_id  INTEGER NOT NULL REFERENCES pim_objects(id) ON DELETE CASCADE,
    address    TEXT NOT NULL,
    PRIMARY KEY (address, object_id)
) WITHOUT ROWID;
CREATE TABLE email_correspondents (
    email_id  INTEGER NOT NULL REFERENCES emails(id) ON DELETE CASCADE,
    address   TEXT NOT NULL,
    PRIMARY KEY (address, email_id)
) WITHOUT ROWID;
INSERT OR IGNORE INTO email_correspondents (address, email_id)
SELECT lower(trim(json_extract(a.value, '$.email'))), e.id
  FROM emails e, json_each(e.from_json) a
 WHERE trim(coalesce(json_extract(a.value, '$.email'), '')) <> '';
INSERT OR IGNORE INTO email_correspondents (address, email_id)
SELECT lower(trim(json_extract(a.value, '$.email'))), e.id
  FROM emails e, json_each(e.to_json) a
 WHERE trim(coalesce(json_extract(a.value, '$.email'), '')) <> '';
";

/// Fills `pim_participants` for the events stored before version 12. Runs
/// inside the migration's transaction.
pub fn backfill_participants(conn: &Connection) -> Result<(), StoreError> {
    let events = select_objects(
        conn,
        "o.kind = ?",
        vec![PimKind::Calendar.as_str().to_owned().into()],
    )?;
    for e in events {
        let index = nomailer_core::pim::index(PimKind::Calendar, &e.effective());
        write_participants(conn, e.id.0, &index.participants)?;
    }
    Ok(())
}

/// Operation kinds in the `operations` table.
pub const SAVE_COLLECTION: &str = "save_collection";
pub const SAVE: &str = "save_object";
pub const DESTROY: &str = "destroy_object";
/// A calendar or address book the user created (card ux-80).
pub const CREATE_COLLECTION: &str = "create_collection";

const PENDING: &str = "pending";
const IN_FLIGHT: &str = "in_flight";

/// SQLite's default limit on bound parameters is far above this; chunks keep
/// statements small.
const CHUNK: usize = 400;

const OBJECT_COLUMNS: &str = "o.id, o.account_id, o.kind, o.remote_id, o.uid, o.server_json, \
     o.patch_json, o.patch_collections, o.deleted, \
     (SELECT group_concat(collection_id) FROM pim_memberships WHERE object_id = o.id)";

fn kind_of(r: &Row<'_>, index: usize) -> rusqlite::Result<PimKind> {
    let kind: String = r.get(index)?;
    PimKind::parse(&kind).ok_or_else(|| {
        rusqlite::Error::FromSqlConversionFailure(
            index,
            rusqlite::types::Type::Text,
            "unknown kind".into(),
        )
    })
}

fn object_map(json: Option<&str>) -> Option<Map<String, Value>> {
    json.and_then(|j| serde_json::from_str::<Value>(j).ok())
        .and_then(|v| v.as_object().cloned())
}

fn local_ids(json: Option<&str>) -> Option<Vec<CollectionId>> {
    let list: Vec<i64> = serde_json::from_str(json?).ok()?;
    Some(list.into_iter().map(CollectionId).collect())
}

fn ids_json(ids: &[CollectionId]) -> String {
    Value::Array(ids.iter().map(|c| json!(c.0)).collect()).to_string()
}

fn object_row(r: &Row<'_>) -> rusqlite::Result<StoredObject> {
    let server: Option<String> = r.get(5)?;
    let patch: String = r.get(6)?;
    let patch_collections: Option<String> = r.get(7)?;
    let members: Option<String> = r.get(9)?;
    let mut collections: Vec<CollectionId> = members
        .unwrap_or_default()
        .split(',')
        .filter_map(|s| s.parse().ok())
        .map(CollectionId)
        .collect();
    collections.sort();
    Ok(StoredObject {
        id: ObjectId(r.get(0)?),
        account: AccountId(r.get(1)?),
        kind: kind_of(r, 2)?,
        remote_id: r.get::<_, Option<String>>(3)?.map(RemoteObjectId),
        uid: r.get(4)?,
        server: object_map(server.as_deref()),
        patch: LocalPatch {
            properties: object_map(Some(&patch)).unwrap_or_default(),
            collections: local_ids(patch_collections.as_deref()),
        },
        deleted: r.get::<_, i64>(8)? != 0,
        collections,
    })
}

fn collection_row(r: &Row<'_>) -> rusqlite::Result<Collection> {
    Ok(Collection {
        id: CollectionId(r.get(0)?),
        account: AccountId(r.get(1)?),
        kind: kind_of(r, 2)?,
        remote_id: RemoteCollectionId(r.get(3)?),
        name: r.get(4)?,
        color: r.get(5)?,
        pending_color: r.get(11)?,
        sort_order: r.get(6)?,
        is_default: r.get::<_, i64>(7)? != 0,
        is_visible: r.get::<_, i64>(8)? != 0,
        may_write: r.get::<_, i64>(9)? != 0,
        may_delete: r.get::<_, i64>(10)? != 0,
        may_share: r.get::<_, i64>(12)? != 0,
        share_with: r
            .get::<_, Option<String>>(13)?
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .as_ref()
            .and_then(share::share_with_from_json),
        pending_shares: r
            .get::<_, Option<String>>(14)?
            .as_deref()
            .map(share::pending_from_text)
            .unwrap_or_default(),
    })
}

const COLLECTION_COLUMNS: &str = "id, account_id, kind, remote_id, name, color, sort_order, \
     is_default, is_visible, may_write, may_delete, pending_color, may_share, share_with, \
     pending_shares";

fn placeholders(n: usize) -> String {
    vec!["?"; n].join(", ")
}

fn select_objects(
    conn: &Connection,
    filter: &str,
    values: Vec<rusqlite::types::Value>,
) -> Result<Vec<StoredObject>, StoreError> {
    let mut stmt = conn
        .prepare(&format!(
            "SELECT {OBJECT_COLUMNS} FROM pim_objects o WHERE {filter}"
        ))
        .map_err(err)?;
    stmt.query_map(params_from_iter(values), object_row)
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
}

fn one_object(conn: &Connection, id: ObjectId) -> Result<Option<StoredObject>, StoreError> {
    Ok(select_objects(conn, "o.id = ?", vec![id.0.into()])?
        .into_iter()
        .next())
}

/// Local ids of the account's collections of a kind, by server id.
fn collection_ids(
    conn: &Connection,
    account: AccountId,
    kind: PimKind,
) -> Result<HashMap<String, i64>, StoreError> {
    let mut stmt = conn
        .prepare("SELECT remote_id, id FROM pim_collections WHERE account_id = ?1 AND kind = ?2")
        .map_err(err)?;
    stmt.query_map(params![account.0, kind.as_str()], |r| {
        Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))
    })
    .map_err(err)?
    .collect::<rusqlite::Result<_>>()
    .map_err(err)
}

fn set_memberships(conn: &Connection, object: i64, collections: &[i64]) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM pim_memberships WHERE object_id = ?1",
        params![object],
    )
    .map_err(err)?;
    for c in collections {
        conn.execute(
            "INSERT OR IGNORE INTO pim_memberships (object_id, collection_id) VALUES (?1, ?2)",
            params![object, c],
        )
        .map_err(err)?;
    }
    Ok(())
}

/// Memberships from a JSON array of server collection ids.
fn server_memberships(
    conn: &Connection,
    object: i64,
    account: AccountId,
    kind: PimKind,
    server_collections: Option<&str>,
) -> Result<(), StoreError> {
    let remote: Vec<String> = server_collections
        .and_then(|j| serde_json::from_str(j).ok())
        .unwrap_or_default();
    let known = collection_ids(conn, account, kind)?;
    let local: Vec<i64> = remote
        .iter()
        .filter_map(|r| known.get(r).copied())
        .collect();
    set_memberships(conn, object, &local)
}

fn write_participants(
    conn: &Connection,
    object: i64,
    participants: &[String],
) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM pim_participants WHERE object_id = ?1",
        [object],
    )
    .map_err(err)?;
    let mut insert = conn
        .prepare("INSERT OR IGNORE INTO pim_participants (address, object_id) VALUES (?1, ?2)")
        .map_err(err)?;
    for a in participants {
        insert.execute(params![a, object]).map_err(err)?;
    }
    Ok(())
}

fn write_index(conn: &Connection, object: i64, index: &ObjectIndex) -> Result<(), StoreError> {
    write_participants(conn, object, &index.participants)?;
    conn.execute(
        "UPDATE pim_objects SET title = ?2, range_start = ?3, range_end = ?4, search_text = ?5
         WHERE id = ?1",
        params![
            object,
            index.title,
            index.range_start,
            index.range_end,
            index.search_text
        ],
    )
    .map_err(err)?;
    Ok(())
}

/// Drops the object's queued saves that are not being sent right now.
fn drop_waiting_saves(conn: &Connection, object: i64) -> Result<(), StoreError> {
    conn.execute(
        "DELETE FROM operations WHERE kind = ?1 AND state != ?2
         AND json_extract(args_json, '$.object') = ?3",
        params![SAVE, IN_FLIGHT, object],
    )
    .map_err(err)?;
    Ok(())
}

fn enqueue_save(
    conn: &Connection,
    account: i64,
    object: i64,
    notify: bool,
    now: i64,
) -> Result<(), StoreError> {
    if notify {
        // A save already waiting takes the mark; it sends every edit.
        conn.execute(
            "UPDATE operations SET args_json = json_set(args_json, '$.notify', json('true'))
             WHERE kind = ?1 AND state = ?2 AND json_extract(args_json, '$.object') = ?3",
            params![SAVE, PENDING, object],
        )
        .map_err(err)?;
    }
    let waiting: bool = conn
        .query_row(
            "SELECT EXISTS (SELECT 1 FROM operations WHERE kind = ?1 AND state = ?2
             AND json_extract(args_json, '$.object') = ?3)",
            params![SAVE, PENDING, object],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !waiting {
        conn.execute(
            "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                account,
                SAVE,
                json!({ "object": object, "notify": notify }).to_string(),
                PENDING,
                now
            ],
        )
        .map_err(err)?;
    }
    Ok(())
}

/// Reads the arguments of a queued calendar or contacts operation.
pub fn parse_operation(kind: &str, args: &Value) -> Option<OperationKind> {
    if kind == CREATE_COLLECTION {
        return Some(OperationKind::CreateCollection {
            collection: CollectionId(args.get("collection")?.as_i64()?),
            kind: PimKind::parse(args.get("kind")?.as_str()?)?,
            name: args.get("name")?.as_str()?.to_owned(),
            color: args.get("color").and_then(Value::as_str).map(str::to_owned),
            key: args.get("key")?.as_str()?.to_owned(),
        });
    }
    if kind == SAVE_COLLECTION {
        return Some(OperationKind::SaveCollection(CollectionId(
            args.get("collection")?.as_i64()?,
        )));
    }
    let object = ObjectId(args.get("object")?.as_i64()?);
    // Operations queued before scheduling existed have no `notify`.
    let notify = args.get("notify").and_then(Value::as_bool).unwrap_or(false);
    match kind {
        SAVE => Some(OperationKind::SaveObject { object, notify }),
        DESTROY => Some(OperationKind::DestroyObject {
            object,
            kind: PimKind::parse(args.get("kind")?.as_str()?)?,
            remote: RemoteObjectId(args.get("remote")?.as_str()?.to_owned()),
            notify,
        }),
        _ => None,
    }
}

fn delete_row(conn: &Connection, object: i64) -> Result<(), StoreError> {
    drop_waiting_saves(conn, object)?;
    conn.execute("DELETE FROM pim_objects WHERE id = ?1", params![object])
        .map_err(err)?;
    Ok(())
}

fn blob_row(r: &Row<'_>) -> rusqlite::Result<PimBlob> {
    Ok(PimBlob {
        id: r.get(0)?,
        account: AccountId(r.get(1)?),
        blob_id: r.get(2)?,
        purpose: BlobPurpose::parse(&r.get::<_, String>(3)?),
        content_type: r.get(4)?,
        data: r.get(5)?,
    })
}

const BLOB_COLUMNS: &str = "id, account_id, blob_id, purpose, content_type, data";

impl PimStore for SqliteStore {
    fn add_pim_blob(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
        blob_id: Option<&str>,
        content_type: &str,
        data: &[u8],
        now: i64,
    ) -> Result<i64, StoreError> {
        let conn = self.conn()?;
        if let Some(remote) = blob_id {
            conn.execute(
                "DELETE FROM pim_blobs WHERE account_id = ?1 AND blob_id = ?2",
                params![account.0, remote],
            )
            .map_err(err)?;
        }
        conn.execute(
            "INSERT INTO pim_blobs (account_id, blob_id, purpose, content_type, data, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                account.0,
                blob_id,
                purpose.as_str(),
                content_type,
                data,
                now
            ],
        )
        .map_err(err)?;
        Ok(conn.last_insert_rowid())
    }

    fn pim_blob(&self, id: i64) -> Result<Option<PimBlob>, StoreError> {
        self.conn()?
            .query_row(
                &format!("SELECT {BLOB_COLUMNS} FROM pim_blobs WHERE id = ?1"),
                params![id],
                blob_row,
            )
            .optional()
            .map_err(err)
    }

    fn pim_blob_by_remote(
        &self,
        account: AccountId,
        blob_id: &str,
    ) -> Result<Option<PimBlob>, StoreError> {
        self.conn()?
            .query_row(
                &format!(
                    "SELECT {BLOB_COLUMNS} FROM pim_blobs WHERE account_id = ?1 AND blob_id = ?2"
                ),
                params![account.0, blob_id],
                blob_row,
            )
            .optional()
            .map_err(err)
    }

    fn set_pim_blob_remote(&self, id: i64, blob_id: &str) -> Result<(), StoreError> {
        let conn = self.conn()?;
        let account: Option<i64> = conn
            .query_row(
                "SELECT account_id FROM pim_blobs WHERE id = ?1",
                params![id],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let Some(account) = account else {
            return Ok(());
        };
        conn.execute(
            "DELETE FROM pim_blobs WHERE account_id = ?1 AND blob_id = ?2 AND id <> ?3",
            params![account, blob_id, id],
        )
        .map_err(err)?;
        conn.execute(
            "UPDATE pim_blobs SET blob_id = ?2 WHERE id = ?1",
            params![id, blob_id],
        )
        .map_err(err)?;
        Ok(())
    }

    fn pim_blob_remote_ids(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
    ) -> Result<Vec<String>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT blob_id FROM pim_blobs
                 WHERE account_id = ?1 AND purpose = ?2 AND blob_id IS NOT NULL
                 ORDER BY blob_id",
            )
            .map_err(err)?;
        stmt.query_map(params![account.0, purpose.as_str()], |r| r.get(0))
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    fn remove_pim_blobs(
        &self,
        account: AccountId,
        purpose: BlobPurpose,
        blob_ids: &[String],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        for id in blob_ids {
            tx.execute(
                "DELETE FROM pim_blobs WHERE account_id = ?1 AND purpose = ?2 AND blob_id = ?3",
                params![account.0, purpose.as_str(), id],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    fn remove_pim_blob(&self, id: i64) -> Result<(), StoreError> {
        self.conn()?
            .execute("DELETE FROM pim_blobs WHERE id = ?1", params![id])
            .map_err(err)?;
        Ok(())
    }

    fn pim_object_state(
        &self,
        account: AccountId,
        kind: PimKind,
    ) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn()?
            .query_row(
                "SELECT objects_state FROM pim_states WHERE account_id = ?1 AND kind = ?2",
                params![account.0, kind.as_str()],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()
            .map_err(err)?
            .flatten())
    }

    fn set_pim_object_state(
        &self,
        account: AccountId,
        kind: PimKind,
        state: Option<&str>,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "INSERT INTO pim_states (account_id, kind, objects_state) VALUES (?1, ?2, ?3)
                 ON CONFLICT (account_id, kind) DO UPDATE SET objects_state = excluded.objects_state",
                params![account.0, kind.as_str(), state],
            )
            .map_err(err)?;
        Ok(())
    }

    fn replace_collections(
        &self,
        account: AccountId,
        kind: PimKind,
        collections: &[RemoteCollection],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        for c in collections {
            tx.execute(
                "INSERT INTO pim_collections (account_id, kind, remote_id, name, color, sort_order,
                     is_default, is_visible, may_write, may_delete, may_share, share_with)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT (account_id, kind, remote_id) DO UPDATE SET
                     name = excluded.name, color = excluded.color,
                     sort_order = excluded.sort_order, is_default = excluded.is_default,
                     is_visible = excluded.is_visible, may_write = excluded.may_write,
                     may_delete = excluded.may_delete, may_share = excluded.may_share,
                     share_with = excluded.share_with",
                params![
                    account.0,
                    kind.as_str(),
                    c.id.0,
                    c.name,
                    c.color,
                    c.sort_order,
                    c.is_default,
                    c.is_visible,
                    c.may_write,
                    c.may_delete,
                    c.may_share,
                    c.share_with
                        .as_ref()
                        .map(|w| share::share_with_to_json(w).to_string())
                ],
            )
            .map_err(err)?;
        }
        let keep: Vec<rusqlite::types::Value> =
            collections.iter().map(|c| c.id.0.clone().into()).collect();
        let mut values: Vec<rusqlite::types::Value> =
            vec![account.0.into(), kind.as_str().to_owned().into()];
        values.extend(keep.iter().cloned());
        let filter = if keep.is_empty() {
            String::new()
        } else {
            format!(" AND remote_id NOT IN ({})", placeholders(keep.len()))
        };
        // Placeholders of collections being created stay (card ux-80).
        tx.execute(
            &format!(
                "DELETE FROM pim_collections WHERE account_id = ? AND kind = ?
                 AND substr(remote_id, 1, {}) != '{NEW_COLLECTION}'{filter}",
                NEW_COLLECTION.len()
            ),
            params_from_iter(values),
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn collections(
        &self,
        account: AccountId,
        kind: PimKind,
    ) -> Result<Vec<Collection>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {COLLECTION_COLUMNS}
                     FROM pim_collections WHERE account_id = ?1 AND kind = ?2
                     ORDER BY sort_order, name, id"
            ))
            .map_err(err)?;
        stmt.query_map(params![account.0, kind.as_str()], collection_row)
            .map_err(err)?
            .collect::<rusqlite::Result<_>>()
            .map_err(err)
    }

    fn collection(&self, id: CollectionId) -> Result<Option<Collection>, StoreError> {
        self.conn()?
            .query_row(
                &format!("SELECT {COLLECTION_COLUMNS} FROM pim_collections WHERE id = ?1"),
                params![id.0],
                collection_row,
            )
            .optional()
            .map_err(err)
    }

    fn add_new_collection(
        &self,
        account: AccountId,
        kind: PimKind,
        name: &str,
        color: Option<&str>,
        key: &str,
        now: i64,
    ) -> Result<CollectionId, StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        tx.execute(
            "INSERT INTO pim_collections (account_id, kind, remote_id, name, pending_color,
                 sort_order, is_default, is_visible, may_write, may_delete, may_share)
             VALUES (?1, ?2, ?3, ?4, ?5,
                 (SELECT COALESCE(MAX(sort_order) + 1, 0) FROM pim_collections
                  WHERE account_id = ?1 AND kind = ?2),
                 0, 1, 1, 0, 0)",
            params![
                account.0,
                kind.as_str(),
                format!("{NEW_COLLECTION}{key}"),
                name,
                color
            ],
        )
        .map_err(err)?;
        let id = tx.last_insert_rowid();
        tx.execute(
            "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                account.0,
                CREATE_COLLECTION,
                json!({
                    "collection": id,
                    "kind": kind.as_str(),
                    "name": name,
                    "color": color,
                    "key": key,
                })
                .to_string(),
                PENDING,
                now
            ],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(CollectionId(id))
    }

    fn confirm_new_collection(
        &self,
        id: CollectionId,
        remote: &RemoteCollectionId,
    ) -> Result<CollectionId, StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let (account, kind, remote_id, pending): (i64, String, String, Option<String>) = tx
            .query_row(
                "SELECT account_id, kind, remote_id, pending_color FROM pim_collections
                 WHERE id = ?1",
                params![id.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .map_err(err)?;
        if !remote_id.starts_with(NEW_COLLECTION) {
            return Ok(id);
        }
        let synced: Option<i64> = tx
            .query_row(
                "SELECT id FROM pim_collections
                 WHERE account_id = ?1 AND kind = ?2 AND remote_id = ?3",
                params![account, kind, remote.0],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        let holder = if let Some(synced) = synced {
            tx.execute(
                "INSERT OR IGNORE INTO pim_memberships (object_id, collection_id)
                 SELECT object_id, ?2 FROM pim_memberships WHERE collection_id = ?1",
                params![id.0, synced],
            )
            .map_err(err)?;
            tx.execute("DELETE FROM pim_collections WHERE id = ?1", params![id.0])
                .map_err(err)?;
            if pending.is_some() {
                tx.execute(
                    "UPDATE pim_collections SET pending_color = ?2 WHERE id = ?1",
                    params![synced, pending],
                )
                .map_err(err)?;
            }
            synced
        } else {
            tx.execute(
                "UPDATE pim_collections SET remote_id = ?2 WHERE id = ?1",
                params![id.0, remote.0],
            )
            .map_err(err)?;
            id.0
        };
        tx.commit().map_err(err)?;
        Ok(CollectionId(holder))
    }

    fn remove_new_collection(&self, id: CollectionId) -> Result<(), StoreError> {
        let conn = self.conn()?;
        conn.execute(
            &format!(
                "DELETE FROM pim_collections WHERE id = ?1
                 AND substr(remote_id, 1, {}) = '{NEW_COLLECTION}'",
                NEW_COLLECTION.len()
            ),
            params![id.0],
        )
        .map_err(err)?;
        Ok(())
    }

    fn set_collection_color(
        &self,
        id: CollectionId,
        color: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let account: i64 = tx
            .query_row(
                "SELECT account_id FROM pim_collections WHERE id = ?1",
                params![id.0],
                |r| r.get(0),
            )
            .map_err(err)?;
        tx.execute(
            "UPDATE pim_collections SET pending_color = ?2 WHERE id = ?1",
            params![id.0, color],
        )
        .map_err(err)?;
        let waiting: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM operations WHERE kind = ?1 AND state = ?2
                 AND json_extract(args_json, '$.collection') = ?3)",
                params![SAVE_COLLECTION, PENDING, id.0],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !waiting {
            tx.execute(
                "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    account,
                    SAVE_COLLECTION,
                    json!({ "collection": id.0 }).to_string(),
                    PENDING,
                    now
                ],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn reminder_states(
        &self,
        account: AccountId,
    ) -> Result<HashMap<ReminderKey, ReminderState>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT s.object_id, s.recurrence_id, s.alert, s.fire_at, s.dismissed, s.snooze_until
                 FROM pim_reminder_states s JOIN pim_objects o ON o.id = s.object_id
                 WHERE o.account_id = ?1",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map(params![account.0], |r| {
                Ok((
                    ReminderKey {
                        object: ObjectId(r.get(0)?),
                        recurrence_id: r.get(1)?,
                        alert: r.get(2)?,
                    },
                    ReminderState {
                        fire_at: r.get(3)?,
                        dismissed: r.get::<_, i64>(4)? != 0,
                        snooze_until: r.get(5)?,
                    },
                ))
            })
            .map_err(err)?;
        rows.collect::<rusqlite::Result<_>>().map_err(err)
    }

    fn set_reminder_state(
        &self,
        key: &ReminderKey,
        state: &ReminderState,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "INSERT INTO pim_reminder_states
                     (object_id, recurrence_id, alert, fire_at, dismissed, snooze_until)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)
                 ON CONFLICT (object_id, recurrence_id, alert) DO UPDATE SET
                     fire_at = excluded.fire_at, dismissed = excluded.dismissed,
                     snooze_until = excluded.snooze_until",
                params![
                    key.object.0,
                    key.recurrence_id,
                    key.alert,
                    state.fire_at,
                    state.dismissed,
                    state.snooze_until
                ],
            )
            .map_err(err)?;
        Ok(())
    }

    fn confirm_collection_color(&self, id: CollectionId, sent: &str) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        tx.execute(
            "UPDATE pim_collections SET color = ?2,
                 pending_color = CASE WHEN pending_color = ?2 THEN NULL ELSE pending_color END
             WHERE id = ?1",
            params![id.0, sent],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn queue_collection_share(
        &self,
        id: CollectionId,
        principal: &str,
        rights: Option<&Rights>,
        now: i64,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let (account, pending): (i64, Option<String>) = tx
            .query_row(
                "SELECT account_id, pending_shares FROM pim_collections WHERE id = ?1",
                params![id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        let mut pending = pending
            .as_deref()
            .map(share::pending_from_text)
            .unwrap_or_default();
        pending.insert(principal.to_owned(), rights.cloned());
        tx.execute(
            "UPDATE pim_collections SET pending_shares = ?2 WHERE id = ?1",
            params![id.0, share::pending_to_text(&pending)],
        )
        .map_err(err)?;
        let waiting: bool = tx
            .query_row(
                "SELECT EXISTS (SELECT 1 FROM operations WHERE kind = ?1 AND state = ?2
                 AND json_extract(args_json, '$.collection') = ?3)",
                params![SAVE_COLLECTION, PENDING, id.0],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !waiting {
            tx.execute(
                "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
                 VALUES (?1, ?2, ?3, ?4, ?5)",
                params![
                    account,
                    SAVE_COLLECTION,
                    json!({ "collection": id.0 }).to_string(),
                    PENDING,
                    now
                ],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    fn confirm_collection_share(
        &self,
        id: CollectionId,
        principal: &str,
        sent: Option<&Rights>,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let row: Option<(Option<String>, Option<String>)> = tx
            .query_row(
                "SELECT share_with, pending_shares FROM pim_collections WHERE id = ?1",
                params![id.0],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((shares, pending)) = row else {
            return Ok(());
        };
        let mut shares = shares
            .and_then(|t| serde_json::from_str::<Value>(&t).ok())
            .as_ref()
            .and_then(share::share_with_from_json)
            .unwrap_or_default();
        match sent {
            Some(r) => {
                shares.insert(principal.to_owned(), r.clone());
            }
            None => {
                shares.remove(principal);
            }
        }
        let mut pending = pending
            .as_deref()
            .map(share::pending_from_text)
            .unwrap_or_default();
        if pending.get(principal).map(Option::as_ref) == Some(sent) {
            pending.remove(principal);
        }
        tx.execute(
            "UPDATE pim_collections SET share_with = ?2, pending_shares = ?3 WHERE id = ?1",
            params![
                id.0,
                share::share_with_to_json(&shares).to_string(),
                (!pending.is_empty()).then(|| share::pending_to_text(&pending))
            ],
        )
        .map_err(err)?;
        tx.commit().map_err(err)
    }

    fn discard_collection_shares(&self, id: CollectionId) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE pim_collections SET pending_shares = NULL WHERE id = ?1",
                params![id.0],
            )
            .map_err(err)?;
        Ok(())
    }

    fn discard_collection_color(&self, id: CollectionId) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE pim_collections SET pending_color = NULL WHERE id = ?1",
                params![id.0],
            )
            .map_err(err)?;
        Ok(())
    }

    fn objects_for_sync(
        &self,
        account: AccountId,
        kind: PimKind,
        remote_ids: &[RemoteObjectId],
        uids: &[String],
    ) -> Result<Vec<StoredObject>, StoreError> {
        let conn = self.conn()?;
        let mut out = Vec::new();
        let base = || -> Vec<rusqlite::types::Value> {
            vec![account.0.into(), kind.as_str().to_owned().into()]
        };
        for chunk in remote_ids.chunks(CHUNK) {
            let mut values = base();
            values.extend(chunk.iter().map(|r| r.0.clone().into()));
            out.extend(select_objects(
                &conn,
                &format!(
                    "o.account_id = ? AND o.kind = ? AND o.remote_id IN ({})",
                    placeholders(chunk.len())
                ),
                values,
            )?);
        }
        for chunk in uids.chunks(CHUNK) {
            let mut values = base();
            values.extend(chunk.iter().map(|u| u.clone().into()));
            out.extend(select_objects(
                &conn,
                &format!(
                    "o.account_id = ? AND o.kind = ? AND o.remote_id IS NULL AND o.uid IN ({})",
                    placeholders(chunk.len())
                ),
                values,
            )?);
        }
        Ok(out)
    }

    fn write_server_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        writes: &[ServerWrite],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let known = collection_ids(&tx, account, kind)?;
        for w in writes {
            let server_collections =
                Value::Array(w.collections.iter().map(|c| json!(c.0)).collect()).to_string();
            let body = Value::Object(w.body.clone()).to_string();
            let existing: Option<i64> = match w.local {
                Some(id) => Some(id.0),
                None => tx
                    .query_row(
                        "SELECT id FROM pim_objects
                         WHERE account_id = ?1 AND kind = ?2 AND remote_id = ?3",
                        params![account.0, kind.as_str(), w.remote_id.0],
                        |r| r.get(0),
                    )
                    .optional()
                    .map_err(err)?,
            };
            let id = match existing {
                Some(id) => {
                    tx.execute(
                        "UPDATE pim_objects SET remote_id = ?2, uid = ?3, server_json = ?4,
                             server_collections = ?5
                         WHERE id = ?1",
                        params![id, w.remote_id.0, w.uid, body, server_collections],
                    )
                    .map_err(err)?;
                    id
                }
                None => {
                    tx.execute(
                        "INSERT INTO pim_objects (account_id, kind, remote_id, uid, server_json,
                             server_collections)
                         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                        params![
                            account.0,
                            kind.as_str(),
                            w.remote_id.0,
                            w.uid,
                            body,
                            server_collections
                        ],
                    )
                    .map_err(err)?;
                    tx.last_insert_rowid()
                }
            };
            write_index(&tx, id, &w.index)?;
            // Memberships follow the server unless the user changed them.
            let patched: bool = tx
                .query_row(
                    "SELECT patch_collections IS NOT NULL FROM pim_objects WHERE id = ?1",
                    params![id],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if !patched {
                let local: Vec<i64> = w
                    .collections
                    .iter()
                    .filter_map(|c| known.get(&c.0).copied())
                    .collect();
                set_memberships(&tx, id, &local)?;
            }
        }
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn remove_server_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        ids: &[RemoteObjectId],
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        for remote in ids {
            let id: Option<i64> = tx
                .query_row(
                    "SELECT id FROM pim_objects WHERE account_id = ?1 AND kind = ?2 AND remote_id = ?3",
                    params![account.0, kind.as_str(), remote.0],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            if let Some(id) = id {
                delete_row(&tx, id)?;
            }
        }
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn remote_object_ids(
        &self,
        account: AccountId,
        kind: PimKind,
    ) -> Result<Vec<RemoteObjectId>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT remote_id FROM pim_objects
                 WHERE account_id = ?1 AND kind = ?2 AND remote_id IS NOT NULL",
            )
            .map_err(err)?;
        stmt.query_map(params![account.0, kind.as_str()], |r| {
            Ok(RemoteObjectId(r.get(0)?))
        })
        .map_err(err)?
        .collect::<rusqlite::Result<_>>()
        .map_err(err)
    }

    fn object(&self, id: ObjectId) -> Result<Option<StoredObject>, StoreError> {
        one_object(&*self.conn()?, id)
    }

    fn objects(
        &self,
        account: AccountId,
        kind: PimKind,
        collection: Option<CollectionId>,
    ) -> Result<Vec<StoredObject>, StoreError> {
        let conn = self.conn()?;
        let mut values: Vec<rusqlite::types::Value> =
            vec![account.0.into(), kind.as_str().to_owned().into()];
        let mut filter = "o.account_id = ? AND o.kind = ? AND o.deleted = 0".to_owned();
        if let Some(c) = collection {
            filter.push_str(
                " AND EXISTS (SELECT 1 FROM pim_memberships m
                  WHERE m.object_id = o.id AND m.collection_id = ?)",
            );
            values.push(c.0.into());
        }
        filter.push_str(" ORDER BY o.title COLLATE NOCASE, o.id");
        select_objects(&conn, &filter, values)
    }

    fn events_in_range(
        &self,
        account: AccountId,
        from: i64,
        until: i64,
    ) -> Result<Vec<StoredObject>, StoreError> {
        select_objects(
            &*self.conn()?,
            "o.account_id = ? AND o.kind = ? AND o.deleted = 0
             AND (o.range_start IS NULL OR o.range_start < ?)
             AND (o.range_end IS NULL OR o.range_end > ?)
             ORDER BY o.range_start, o.id",
            vec![
                account.0.into(),
                PimKind::Calendar.as_str().to_owned().into(),
                until.into(),
                from.into(),
            ],
        )
    }

    fn events_with_participants(
        &self,
        account: AccountId,
        addresses: &[String],
        from: i64,
        limit: u32,
    ) -> Result<Vec<StoredObject>, StoreError> {
        const MAX_ADDRESSES: usize = 50;
        if addresses.is_empty() || limit == 0 {
            return Ok(Vec::new());
        }
        let list: Vec<&String> = addresses.iter().take(MAX_ADDRESSES).collect();
        let marks = vec!["?"; list.len()].join(",");
        let mut values: Vec<rusqlite::types::Value> = vec![
            account.0.into(),
            PimKind::Calendar.as_str().to_owned().into(),
            from.into(),
        ];
        values.extend(list.iter().map(|a| a.to_lowercase().into()));
        values.push(i64::from(limit).into());
        select_objects(
            &*self.conn()?,
            &format!(
                "o.account_id = ? AND o.kind = ? AND o.deleted = 0
                 AND (o.range_end IS NULL OR o.range_end > ?)
                 AND o.id IN (SELECT object_id FROM pim_participants WHERE address IN ({marks}))
                 ORDER BY o.range_start, o.id LIMIT ?"
            ),
            values,
        )
    }

    fn search_contacts(
        &self,
        account: AccountId,
        words: &[String],
        limit: u32,
    ) -> Result<Vec<StoredObject>, StoreError> {
        let mut values: Vec<rusqlite::types::Value> = vec![
            account.0.into(),
            PimKind::Contacts.as_str().to_owned().into(),
        ];
        let mut filter = "o.account_id = ? AND o.kind = ? AND o.deleted = 0".to_owned();
        for w in words {
            filter.push_str(" AND o.search_text LIKE ? ESCAPE '\\'");
            let escaped = w
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            values.push(format!("%{escaped}%").into());
        }
        filter.push_str(" ORDER BY o.title COLLATE NOCASE, o.id LIMIT ?");
        values.push(i64::from(limit).into());
        select_objects(&*self.conn()?, &filter, values)
    }

    fn objects_by_uid(
        &self,
        account: AccountId,
        kind: PimKind,
        uids: &[String],
    ) -> Result<Vec<StoredObject>, StoreError> {
        let conn = self.conn()?;
        let mut out = Vec::new();
        for chunk in uids.chunks(CHUNK) {
            let mut values: Vec<rusqlite::types::Value> =
                vec![account.0.into(), kind.as_str().to_owned().into()];
            values.extend(chunk.iter().map(|u| u.clone().into()));
            out.extend(select_objects(
                &conn,
                &format!(
                    "o.account_id = ? AND o.kind = ? AND o.deleted = 0 AND o.uid IN ({})
                     ORDER BY o.title COLLATE NOCASE, o.id",
                    placeholders(chunk.len())
                ),
                values,
            )?);
        }
        Ok(out)
    }

    fn create_object(&self, object: &NewObject, now: i64) -> Result<ObjectId, StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        tx.execute(
            "INSERT INTO pim_objects (account_id, kind, uid, patch_json, patch_collections)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                object.account.0,
                object.kind.as_str(),
                object.uid,
                Value::Object(object.body.clone()).to_string(),
                ids_json(&object.collections)
            ],
        )
        .map_err(err)?;
        let id = tx.last_insert_rowid();
        write_index(&tx, id, &object.index)?;
        let collections: Vec<i64> = object.collections.iter().map(|c| c.0).collect();
        set_memberships(&tx, id, &collections)?;
        enqueue_save(&tx, object.account.0, id, object.notify, now)?;
        tx.commit().map_err(err)?;
        Ok(ObjectId(id))
    }

    fn update_object(
        &self,
        id: ObjectId,
        patch: &LocalPatch,
        index: &ObjectIndex,
        notify: bool,
        now: i64,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let account: i64 = tx
            .query_row(
                "SELECT account_id FROM pim_objects WHERE id = ?1",
                params![id.0],
                |r| r.get(0),
            )
            .map_err(err)?;
        tx.execute(
            "UPDATE pim_objects SET patch_json = ?2, patch_collections = ?3 WHERE id = ?1",
            params![
                id.0,
                Value::Object(patch.properties.clone()).to_string(),
                patch.collections.as_deref().map(ids_json)
            ],
        )
        .map_err(err)?;
        write_index(&tx, id.0, index)?;
        if let Some(collections) = &patch.collections {
            let local: Vec<i64> = collections.iter().map(|c| c.0).collect();
            set_memberships(&tx, id.0, &local)?;
        }
        enqueue_save(&tx, account, id.0, notify, now)?;
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn delete_object(&self, id: ObjectId, notify: bool, now: i64) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let Some(object) = one_object(&tx, id)? else {
            return Ok(());
        };
        match &object.remote_id {
            None => delete_row(&tx, id.0)?,
            Some(remote) => {
                tx.execute(
                    "UPDATE pim_objects SET deleted = 1 WHERE id = ?1",
                    params![id.0],
                )
                .map_err(err)?;
                drop_waiting_saves(&tx, id.0)?;
                tx.execute(
                    "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        object.account.0,
                        DESTROY,
                        json!({
                            "object": id.0,
                            "kind": object.kind.as_str(),
                            "remote": remote.0,
                            "notify": notify,
                        })
                        .to_string(),
                        PENDING,
                        now
                    ],
                )
                .map_err(err)?;
            }
        }
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn confirm_object_write(
        &self,
        id: ObjectId,
        remote_id: Option<&RemoteObjectId>,
        sent: &LocalPatch,
    ) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let Some(object) = one_object(&tx, id)? else {
            return Ok(());
        };
        let server = apply_patch(object.server.as_ref(), &sent.properties);
        // What the user sees must not change: the patch becomes the
        // difference between the new server body and the body as edited
        // so far. Comparing keys one by one would lose an edit that went
        // back to the old server value while the save was in flight.
        let patch = diff(&server, &object.effective());
        if let Some(remote) = remote_id {
            tx.execute(
                "UPDATE pim_objects SET remote_id = ?2 WHERE id = ?1",
                params![id.0, remote.0],
            )
            .map_err(err)?;
        }
        tx.execute(
            "UPDATE pim_objects SET server_json = ?2, patch_json = ?3 WHERE id = ?1",
            params![
                id.0,
                Value::Object(server).to_string(),
                Value::Object(patch).to_string()
            ],
        )
        .map_err(err)?;
        if let Some(sent_collections) = &sent.collections
            && object.patch.collections.as_ref() == Some(sent_collections)
        {
            let known = collection_ids(&tx, object.account, object.kind)?;
            let by_local: HashMap<i64, &String> = known.iter().map(|(r, l)| (*l, r)).collect();
            let remote: Vec<Value> = sent_collections
                .iter()
                .filter_map(|c| by_local.get(&c.0).map(|r| json!(r)))
                .collect();
            tx.execute(
                "UPDATE pim_objects SET patch_collections = NULL, server_collections = ?2
                 WHERE id = ?1",
                params![id.0, Value::Array(remote).to_string()],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn discard_local_changes(&self, id: ObjectId, index: &ObjectIndex) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let row: Option<(bool, Option<String>, i64, String)> = tx
            .query_row(
                "SELECT server_json IS NOT NULL, server_collections, account_id, kind
                 FROM pim_objects WHERE id = ?1",
                params![id.0],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .optional()
            .map_err(err)?;
        match row {
            None => {}
            Some((false, ..)) => delete_row(&tx, id.0)?,
            Some((true, server_collections, account, kind)) => {
                tx.execute(
                    "UPDATE pim_objects SET patch_json = '{}', patch_collections = NULL,
                         deleted = 0
                     WHERE id = ?1",
                    params![id.0],
                )
                .map_err(err)?;
                write_index(&tx, id.0, index)?;
                let kind =
                    PimKind::parse(&kind).ok_or_else(|| StoreError("unknown kind".into()))?;
                server_memberships(
                    &tx,
                    id.0,
                    AccountId(account),
                    kind,
                    server_collections.as_deref(),
                )?;
            }
        }
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn remove_object(&self, id: ObjectId) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        delete_row(&tx, id.0)?;
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn add_refused_change(&self, change: &RefusedChange) -> Result<RefusedId, StoreError> {
        let conn = self.conn()?;
        conn.execute(
            "INSERT INTO pim_refused (account_id, at, item, action, object_id, collection_id,
                                      uid, title, start, organizer, reason)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
            params![
                change.account.0,
                change.at,
                change.item.as_str(),
                change.action.as_str(),
                change.object.map(|o| o.0),
                change.collection.map(|c| c.0),
                change.uid,
                change.title,
                change.start,
                change.organizer,
                change.reason.as_str(),
            ],
        )
        .map_err(err)?;
        Ok(RefusedId(conn.last_insert_rowid()))
    }

    fn refused_changes(&self, account: AccountId) -> Result<Vec<RefusedChange>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, at, item, action, object_id, collection_id, uid, title, start,
                        organizer, reason
                 FROM pim_refused WHERE account_id = ?1 ORDER BY id DESC",
            )
            .map_err(err)?;
        let rows = stmt
            .query_map(params![account.0], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, String>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, Option<String>>(9)?,
                    r.get::<_, String>(10)?,
                ))
            })
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        Ok(rows
            .into_iter()
            .filter_map(
                |(
                    id,
                    at,
                    item,
                    action,
                    object,
                    collection,
                    uid,
                    title,
                    start,
                    organizer,
                    reason,
                )| {
                    // A row written by a later version with a kind this one
                    // does not know is left out.
                    Some(RefusedChange {
                        id: RefusedId(id),
                        account,
                        at,
                        item: RefusedItem::parse(&item)?,
                        action: RefusedAction::parse(&action)?,
                        object: object.map(ObjectId),
                        collection: collection.map(CollectionId),
                        uid,
                        title,
                        start,
                        organizer,
                        reason: RefusalReason::parse(&reason),
                    })
                },
            )
            .collect())
    }

    fn remove_refused_change(&self, account: AccountId, id: RefusedId) -> Result<bool, StoreError> {
        let conn = self.conn()?;
        let n = conn
            .execute(
                "DELETE FROM pim_refused WHERE id = ?1 AND account_id = ?2",
                params![id.0, account.0],
            )
            .map_err(err)?;
        Ok(n > 0)
    }

    fn rehome_held_objects(
        &self,
        account: AccountId,
        kind: PimKind,
        now: i64,
    ) -> Result<usize, StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        let held: Vec<(i64, String, bool)> = {
            let mut stmt = tx
                .prepare(
                    "SELECT id, held_collection, held_notify FROM pim_objects
                     WHERE account_id = ?1 AND kind = ?2 AND held_collection IS NOT NULL
                     ORDER BY id",
                )
                .map_err(err)?;
            stmt.query_map(params![account.0, kind.as_str()], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get::<_, i64>(2)? != 0))
            })
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?
        };
        let mut placed = 0;
        for (object, name, notify) in held {
            let collection: Option<i64> = tx
                .query_row(
                    "SELECT id FROM pim_collections WHERE account_id = ?1 AND kind = ?2
                     ORDER BY lower(name) = lower(?3) DESC, is_default DESC, sort_order, id
                     LIMIT 1",
                    params![account.0, kind.as_str(), name],
                    |r| r.get(0),
                )
                .optional()
                .map_err(err)?;
            let Some(collection) = collection else {
                continue;
            };
            tx.execute(
                "UPDATE pim_objects SET held_collection = NULL, held_notify = 0,
                        patch_collections = ?2
                 WHERE id = ?1",
                params![object, ids_json(&[CollectionId(collection)])],
            )
            .map_err(err)?;
            set_memberships(&tx, object, &[collection])?;
            enqueue_save(&tx, account.0, object, notify, now)?;
            placed += 1;
        }
        tx.commit().map_err(err)?;
        Ok(placed)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use nomailer_core::model::{NewAccount, OperationState};
    use nomailer_core::pim::index;
    use nomailer_core::shell::Store;

    fn store() -> (SqliteStore, AccountId) {
        let s = SqliteStore::open_in_memory().unwrap();
        let a = s
            .create_account(&NewAccount {
                name: "a".into(),
                session_url: "u".into(),
                username: "alice@example.test".into(),
            })
            .unwrap();
        (s, a)
    }

    fn collection(id: &str, may_write: bool) -> RemoteCollection {
        RemoteCollection {
            may_share: false,
            share_with: None,
            id: RemoteCollectionId(id.into()),
            name: format!("Calendar {id}"),
            color: None,
            sort_order: 0,
            is_default: id == "b",
            is_visible: true,
            may_write,
            may_delete: may_write,
        }
    }

    fn map(v: Value) -> Map<String, Value> {
        v.as_object().cloned().unwrap()
    }

    fn event(title: &str, start: &str) -> Map<String, Value> {
        map(
            json!({"@type": "Event", "uid": format!("uid-{title}"), "title": title,
                   "start": start, "timeZone": "Etc/UTC", "duration": "PT1H"}),
        )
    }

    fn write(remote: &str, body: Map<String, Value>, local: Option<ObjectId>) -> ServerWrite {
        ServerWrite {
            local,
            remote_id: RemoteObjectId(remote.into()),
            uid: body["uid"].as_str().unwrap().to_owned(),
            index: index(PimKind::Calendar, &body),
            body,
            collections: vec![RemoteCollectionId("b".into())],
        }
    }

    #[test]
    fn collections_are_replaced() {
        let (s, a) = store();
        s.replace_collections(
            a,
            PimKind::Calendar,
            &[collection("b", true), collection("c", false)],
        )
        .unwrap();
        s.replace_collections(a, PimKind::Contacts, &[collection("b", true)])
            .unwrap();
        assert_eq!(s.collections(a, PimKind::Calendar).unwrap().len(), 2);
        s.replace_collections(a, PimKind::Calendar, &[collection("c", false)])
            .unwrap();
        let left = s.collections(a, PimKind::Calendar).unwrap();
        assert_eq!(left.len(), 1);
        assert!(!left[0].may_write);
        assert_eq!(s.collections(a, PimKind::Contacts).unwrap().len(), 1);
        assert_eq!(s.pim_object_state(a, PimKind::Calendar).unwrap(), None);
        s.set_pim_object_state(a, PimKind::Calendar, Some("s1"))
            .unwrap();
        s.set_pim_object_state(a, PimKind::Calendar, Some("s2"))
            .unwrap();
        assert_eq!(
            s.pim_object_state(a, PimKind::Calendar).unwrap().as_deref(),
            Some("s2")
        );
    }

    #[test]
    fn server_objects_keep_the_local_patch() {
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        let body = event("One", "2027-03-01T09:00:00");
        s.write_server_objects(a, PimKind::Calendar, &[write("x", body.clone(), None)])
            .unwrap();
        let stored = s.objects(a, PimKind::Calendar, None).unwrap();
        assert_eq!(stored.len(), 1);
        let id = stored[0].id;
        assert_eq!(stored[0].collections.len(), 1);
        // A local edit, then the server sends a newer body.
        let patch = LocalPatch {
            properties: map(json!({"title": "Local"})),
            collections: None,
        };
        s.update_object(id, &patch, &ObjectIndex::default(), false, 0)
            .unwrap();
        s.update_object(id, &patch, &ObjectIndex::default(), true, 0)
            .unwrap();
        let ops = s.operations(a).unwrap();
        assert_eq!(ops.len(), 1, "saves are coalesced");
        assert_eq!(
            ops[0].kind,
            OperationKind::SaveObject {
                object: id,
                notify: true
            },
            "a later edit that notifies marks the waiting save"
        );
        let mut newer = body.clone();
        newer.insert("description".into(), json!("server"));
        s.write_server_objects(a, PimKind::Calendar, &[write("x", newer, Some(id))])
            .unwrap();
        let o = s.object(id).unwrap().unwrap();
        assert_eq!(o.effective()["title"], "Local");
        assert_eq!(o.effective()["description"], "server");
        // The write is confirmed.
        s.confirm_object_write(id, None, &patch).unwrap();
        let o = s.object(id).unwrap().unwrap();
        assert!(o.patch.is_empty());
        assert_eq!(o.server.unwrap()["title"], "Local");
    }

    #[test]
    fn created_objects_link_by_uid_and_confirm() {
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        let cal = s.collections(a, PimKind::Calendar).unwrap()[0].id;
        let body = event("New", "2027-03-02T09:00:00");
        let id = s
            .create_object(
                &NewObject {
                    account: a,
                    kind: PimKind::Calendar,
                    uid: "uid-New".into(),
                    index: index(PimKind::Calendar, &body),
                    body: body.clone(),
                    collections: vec![cal],
                    notify: false,
                },
                0,
            )
            .unwrap();
        let o = s.object(id).unwrap().unwrap();
        assert!(o.server.is_none() && o.remote_id.is_none());
        assert_eq!(o.patch.collections, Some(vec![cal]));
        // Found again by uid during sync.
        let found = s
            .objects_for_sync(a, PimKind::Calendar, &[], &["uid-New".into()])
            .unwrap();
        assert_eq!(found[0].id, id);
        s.confirm_object_write(
            id,
            Some(&RemoteObjectId("r1".into())),
            &LocalPatch {
                properties: body,
                collections: Some(vec![cal]),
            },
        )
        .unwrap();
        let o = s.object(id).unwrap().unwrap();
        assert_eq!(o.remote_id, Some(RemoteObjectId("r1".into())));
        assert!(o.patch.is_empty());
        assert_eq!(s.remote_object_ids(a, PimKind::Calendar).unwrap().len(), 1);
        // Memberships survive a later server write.
        let w = write("r1", o.server.clone().unwrap(), None);
        s.write_server_objects(a, PimKind::Calendar, &[w]).unwrap();
        assert_eq!(s.objects(a, PimKind::Calendar, Some(cal)).unwrap().len(), 1);
    }

    #[test]
    fn delete_and_roll_back() {
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        let body = event("Gone", "2027-03-03T09:00:00");
        s.write_server_objects(a, PimKind::Calendar, &[write("x", body.clone(), None)])
            .unwrap();
        let id = s.objects(a, PimKind::Calendar, None).unwrap()[0].id;
        s.delete_object(id, false, 0).unwrap();
        assert!(s.objects(a, PimKind::Calendar, None).unwrap().is_empty());
        let ops = s.operations(a).unwrap();
        assert_eq!(
            ops[0].kind,
            OperationKind::DestroyObject {
                object: id,
                kind: PimKind::Calendar,
                remote: RemoteObjectId("x".into()),
                notify: false,
            }
        );
        assert_eq!(ops[0].state, OperationState::Pending);
        s.discard_local_changes(id, &index(PimKind::Calendar, &body))
            .unwrap();
        let back = s.objects(a, PimKind::Calendar, None).unwrap();
        assert_eq!(back.len(), 1);
        assert_eq!(back[0].collections.len(), 1);
        s.remove_object(id).unwrap();
        assert!(s.object(id).unwrap().is_none());
        // A local object the server never had is just removed.
        let cal = s.collections(a, PimKind::Calendar).unwrap()[0].id;
        let local = s
            .create_object(
                &NewObject {
                    account: a,
                    kind: PimKind::Calendar,
                    uid: "u".into(),
                    index: ObjectIndex::default(),
                    body,
                    collections: vec![cal],
                    notify: false,
                },
                0,
            )
            .unwrap();
        s.delete_object(local, false, 0).unwrap();
        assert!(s.object(local).unwrap().is_none());
        assert!(s.operations(a).unwrap().iter().all(
            |o| !matches!(o.kind, OperationKind::SaveObject { object, .. } if object == local)
        ));
    }

    #[test]
    fn range_and_search_queries() {
        let (s, a) = store();
        s.replace_collections(a, PimKind::Calendar, &[collection("b", true)])
            .unwrap();
        s.write_server_objects(
            a,
            PimKind::Calendar,
            &[
                write("1", event("March", "2027-03-03T09:00:00"), None),
                write("2", event("April", "2027-04-03T09:00:00"), None),
            ],
        )
        .unwrap();
        let march = 1_803_859_200; // 2027-03-01T00:00:00Z
        let april = 1_806_537_600; // 2027-04-01T00:00:00Z
        let found = s.events_in_range(a, march, april).unwrap();
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].effective()["title"], "March");
        s.replace_collections(a, PimKind::Contacts, &[collection("b", true)])
            .unwrap();
        let card = map(json!({"uid": "c1", "name": {"full": "Carol 100% Example"},
                              "emails": {"e": {"address": "carol@example.test"}}}));
        s.write_server_objects(
            a,
            PimKind::Contacts,
            &[ServerWrite {
                local: None,
                remote_id: RemoteObjectId("c".into()),
                uid: "c1".into(),
                index: index(PimKind::Contacts, &card),
                body: card,
                collections: vec![RemoteCollectionId("b".into())],
            }],
        )
        .unwrap();
        let words = |w: &[&str]| w.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            s.search_contacts(a, &words(&["car", "example.test"]), 10)
                .unwrap()
                .len(),
            1
        );
        assert_eq!(
            s.search_contacts(a, &words(&["100%"]), 10).unwrap().len(),
            1
        );
        assert!(
            s.search_contacts(a, &words(&["1_0"]), 10)
                .unwrap()
                .is_empty()
        );
        assert!(
            s.search_contacts(a, &words(&["bob"]), 10)
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            s.objects_by_uid(a, PimKind::Contacts, &["c1".into()])
                .unwrap()
                .len(),
            1
        );
        s.remove_server_objects(a, PimKind::Contacts, &[RemoteObjectId("c".into())])
            .unwrap();
        assert!(s.objects(a, PimKind::Contacts, None).unwrap().is_empty());
    }
}
