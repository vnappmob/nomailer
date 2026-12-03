//! Import jobs, their folders and items (card p2-15).
//!
//! See the architecture document, "P2: PST import". The tables are created
//! when the store opens, outside the numbered migrations, as for rules.

use std::collections::{BTreeMap, HashMap};

use nomailer_core::backend::mail::RemoteMailboxId;
use nomailer_core::backend::pim::PimKind;
use nomailer_core::import::{
    FolderKind, ImportFolder, ImportFolderId, ImportItem, ImportItemId, ImportJob, ImportJobId,
    ImportStore, ItemCounts, ItemOutcome, ItemState, JobState, NewImportJob, SourceFolder,
};
use nomailer_core::model::AccountId;
use nomailer_core::pim::CollectionId;
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{OptionalExtension, Row, params};

use crate::{SqliteStore, err};

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS import_jobs (
    id          INTEGER PRIMARY KEY,
    account_id  INTEGER NOT NULL REFERENCES accounts(id) ON DELETE CASCADE,
    locator     TEXT NOT NULL,
    name        TEXT NOT NULL,
    size        INTEGER NOT NULL,
    fingerprint TEXT NOT NULL,
    target      TEXT NOT NULL,
    state       TEXT NOT NULL,
    error       TEXT,
    created     INTEGER NOT NULL,
    updated     INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS import_folders (
    id          INTEGER PRIMARY KEY,
    job_id      INTEGER NOT NULL REFERENCES import_jobs(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    source_key  TEXT NOT NULL,
    parent_id   INTEGER REFERENCES import_folders(id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    items       INTEGER NOT NULL,
    selected    INTEGER NOT NULL,
    mailbox     TEXT,
    listed      INTEGER NOT NULL DEFAULT 0,
    error       TEXT
);
CREATE TABLE IF NOT EXISTS import_items (
    id          INTEGER PRIMARY KEY,
    folder_id   INTEGER NOT NULL REFERENCES import_folders(id) ON DELETE CASCADE,
    position    INTEGER NOT NULL,
    source_key  TEXT NOT NULL,
    state       TEXT NOT NULL,
    message_id  TEXT,
    remote_id   TEXT,
    class       TEXT,
    left_out    TEXT
);
-- An index for each foreign key, so deleting a job or an account does not
-- scan these tables once per deleted row.
CREATE INDEX IF NOT EXISTS import_jobs_by_account ON import_jobs (account_id);
CREATE INDEX IF NOT EXISTS import_folders_by_job ON import_folders (job_id);
CREATE INDEX IF NOT EXISTS import_folders_by_parent ON import_folders (parent_id);
CREATE INDEX IF NOT EXISTS import_items_by_state ON import_items(folder_id, state, position);
";

/// Columns added after the first version of the tables (calendar items and
/// contacts in a PST import). The tables are created outside the numbered
/// migrations, so a column is added here when it is missing.
const ADDED_COLUMNS: &[(&str, &str, &str)] = &[
    ("import_jobs", "calendar_target", "TEXT"),
    ("import_jobs", "contacts_target", "TEXT"),
    ("import_jobs", "calendar_collection", "INTEGER"),
    ("import_jobs", "contacts_collection", "INTEGER"),
    ("import_folders", "kind", "TEXT NOT NULL DEFAULT 'mail'"),
];

/// Adds the columns of [`ADDED_COLUMNS`] that the tables lack.
pub fn upgrade(conn: &rusqlite::Connection) -> Result<(), StoreError> {
    for (table, column, ddl) in ADDED_COLUMNS {
        let present: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info(?1) WHERE name = ?2",
                params![table, column],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !present {
            conn.execute(
                &format!("ALTER TABLE {table} ADD COLUMN {column} {ddl}"),
                [],
            )
            .map_err(err)?;
        }
    }
    Ok(())
}

fn job_row(row: &Row<'_>) -> rusqlite::Result<ImportJob> {
    let state: String = row.get(7)?;
    Ok(ImportJob {
        id: ImportJobId(row.get(0)?),
        account: AccountId(row.get(1)?),
        locator: row.get(2)?,
        name: row.get(3)?,
        size: u64::try_from(row.get::<_, i64>(4)?).unwrap_or(0),
        fingerprint: row.get(5)?,
        target: row.get(6)?,
        state: JobState::parse(&state).unwrap_or(JobState::Paused),
        error: row.get(8)?,
        created: row.get(9)?,
        updated: row.get(10)?,
        calendar_target: row.get(11)?,
        contacts_target: row.get(12)?,
        calendar_collection: row.get::<_, Option<i64>>(13)?.map(CollectionId),
        contacts_collection: row.get::<_, Option<i64>>(14)?.map(CollectionId),
    })
}

const JOB_COLUMNS: &str =
    "id, account_id, locator, name, size, fingerprint, target, state, error, created, updated,
     calendar_target, contacts_target, calendar_collection, contacts_collection";

impl ImportStore for SqliteStore {
    fn create_import_job(
        &self,
        job: &NewImportJob,
        folders: &[(SourceFolder, String)],
        now: i64,
    ) -> Result<ImportJobId, StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        tx.execute(
            "INSERT INTO import_jobs (account_id, locator, name, size, fingerprint, target, state,
                                      created, updated, calendar_target, contacts_target)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, 'running', ?7, ?7, ?8, ?9)",
            params![
                job.account.0,
                job.locator,
                job.name,
                i64::try_from(job.size).unwrap_or(i64::MAX),
                job.fingerprint,
                job.target,
                now,
                job.calendar_target,
                job.contacts_target
            ],
        )
        .map_err(err)?;
        let id = tx.last_insert_rowid();
        let mut ids: HashMap<&str, i64> = HashMap::new();
        for (position, (folder, name)) in folders.iter().enumerate() {
            let parent = match &folder.parent {
                None => None,
                Some(key) => Some(*ids.get(key.as_str()).ok_or_else(|| {
                    StoreError("an import folder comes before its parent".into())
                })?),
            };
            tx.execute(
                "INSERT INTO import_folders (job_id, position, source_key, parent_id, name, items,
                                             selected, kind)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    id,
                    i64::try_from(position).unwrap_or(i64::MAX),
                    folder.key,
                    parent,
                    name,
                    folder.items,
                    folder.selected,
                    folder.kind.as_str()
                ],
            )
            .map_err(err)?;
            ids.insert(&folder.key, tx.last_insert_rowid());
        }
        tx.commit().map_err(err)?;
        Ok(ImportJobId(id))
    }

    fn import_jobs(&self) -> Result<Vec<ImportJob>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(&format!(
                "SELECT {JOB_COLUMNS} FROM import_jobs ORDER BY id"
            ))
            .map_err(err)?;
        stmt.query_map([], job_row)
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)
    }

    fn import_job(&self, job: ImportJobId) -> Result<Option<ImportJob>, StoreError> {
        let conn = self.conn()?;
        conn.query_row(
            &format!("SELECT {JOB_COLUMNS} FROM import_jobs WHERE id = ?1"),
            [job.0],
            job_row,
        )
        .optional()
        .map_err(err)
    }

    fn set_import_job_state(
        &self,
        job: ImportJobId,
        state: JobState,
        error: Option<&str>,
        now: i64,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE import_jobs SET state = ?2, error = ?3, updated = ?4 WHERE id = ?1",
                params![job.0, state.as_str(), error, now],
            )
            .map_err(err)?;
        Ok(())
    }

    fn delete_import_job(&self, job: ImportJobId) -> Result<(), StoreError> {
        self.conn()?
            .execute("DELETE FROM import_jobs WHERE id = ?1", [job.0])
            .map_err(err)?;
        Ok(())
    }

    fn import_folders(&self, job: ImportJobId) -> Result<Vec<ImportFolder>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, source_key, parent_id, name, items, selected, mailbox, listed, error, kind
                 FROM import_folders WHERE job_id = ?1 ORDER BY position",
            )
            .map_err(err)?;
        stmt.query_map([job.0], |row| {
            Ok(ImportFolder {
                id: ImportFolderId(row.get(0)?),
                key: row.get(1)?,
                parent: row.get::<_, Option<i64>>(2)?.map(ImportFolderId),
                name: row.get(3)?,
                items: row.get(4)?,
                selected: row.get(5)?,
                mailbox: row.get::<_, Option<String>>(6)?.map(RemoteMailboxId),
                listed: row.get(7)?,
                error: row.get(8)?,
                kind: FolderKind::parse(&row.get::<_, String>(9)?).unwrap_or_default(),
            })
        })
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    fn set_import_job_collection(
        &self,
        job: ImportJobId,
        kind: PimKind,
        collection: CollectionId,
    ) -> Result<(), StoreError> {
        let column = match kind {
            PimKind::Calendar => "calendar_collection",
            PimKind::Contacts => "contacts_collection",
        };
        self.conn()?
            .execute(
                &format!("UPDATE import_jobs SET {column} = ?2 WHERE id = ?1"),
                params![job.0, collection.0],
            )
            .map_err(err)?;
        Ok(())
    }

    fn set_import_folder_mailbox(
        &self,
        folder: ImportFolderId,
        mailbox: &RemoteMailboxId,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE import_folders SET mailbox = ?2 WHERE id = ?1",
                params![folder.0, mailbox.0],
            )
            .map_err(err)?;
        Ok(())
    }

    fn set_import_folder_error(
        &self,
        folder: ImportFolderId,
        class: &str,
    ) -> Result<(), StoreError> {
        self.conn()?
            .execute(
                "UPDATE import_folders SET error = ?2, listed = 1 WHERE id = ?1",
                params![folder.0, class],
            )
            .map_err(err)?;
        Ok(())
    }

    fn add_import_items(&self, folder: ImportFolderId, keys: &[String]) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT INTO import_items (folder_id, position, source_key, state)
                     VALUES (?1, ?2, ?3, 'pending')",
                )
                .map_err(err)?;
            for (position, key) in keys.iter().enumerate() {
                stmt.execute(params![
                    folder.0,
                    i64::try_from(position).unwrap_or(i64::MAX),
                    key
                ])
                .map_err(err)?;
            }
        }
        tx.execute(
            "UPDATE import_folders SET listed = 1 WHERE id = ?1",
            [folder.0],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn import_items(
        &self,
        folder: ImportFolderId,
        state: ItemState,
        limit: usize,
    ) -> Result<Vec<ImportItem>, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare(
                "SELECT id, source_key, state, message_id FROM import_items
                 WHERE folder_id = ?1 AND state = ?2 ORDER BY position LIMIT ?3",
            )
            .map_err(err)?;
        stmt.query_map(
            params![
                folder.0,
                state.as_str(),
                i64::try_from(limit).unwrap_or(i64::MAX)
            ],
            |row| {
                let state: String = row.get(2)?;
                Ok(ImportItem {
                    id: ImportItemId(row.get(0)?),
                    key: row.get(1)?,
                    state: ItemState::parse(&state).unwrap_or(ItemState::Pending),
                    message_id: row.get(3)?,
                })
            },
        )
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)
    }

    fn mark_import_in_flight(&self, items: &[(ImportItemId, String)]) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        for (item, message_id) in items {
            tx.execute(
                "UPDATE import_items SET state = 'in_flight', message_id = ?2 WHERE id = ?1",
                params![item.0, message_id],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn reset_import_items(&self, items: &[ImportItemId]) -> Result<(), StoreError> {
        let mut conn = self.conn()?;
        let tx = conn.transaction().map_err(err)?;
        for item in items {
            tx.execute(
                "UPDATE import_items SET state = 'pending' WHERE id = ?1",
                [item.0],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)?;
        Ok(())
    }

    fn finish_import_item(
        &self,
        item: ImportItemId,
        outcome: &ItemOutcome,
    ) -> Result<(), StoreError> {
        let (state, remote, class, left_out) = match outcome {
            ItemOutcome::Done(id, left_out) => (
                ItemState::Done,
                Some(id.0.as_str()),
                None,
                (!left_out.is_empty()).then(|| left_out.join("\n")),
            ),
            ItemOutcome::Stored(left_out) => (
                ItemState::Done,
                None,
                None,
                (!left_out.is_empty()).then(|| left_out.join("\n")),
            ),
            ItemOutcome::Failed(class) => (ItemState::Failed, None, Some(class.as_str()), None),
            ItemOutcome::Skipped(class) => (ItemState::Skipped, None, Some(class.as_str()), None),
        };
        self.conn()?
            .execute(
                "UPDATE import_items SET state = ?2, remote_id = ?3, class = ?4, left_out = ?5
                 WHERE id = ?1",
                params![item.0, state.as_str(), remote, class, left_out],
            )
            .map_err(err)?;
        Ok(())
    }

    fn import_counts(&self, folder: ImportFolderId) -> Result<ItemCounts, StoreError> {
        let conn = self.conn()?;
        let mut stmt = conn
            .prepare("SELECT state, COUNT(*) FROM import_items WHERE folder_id = ?1 GROUP BY state")
            .map_err(err)?;
        let rows = stmt
            .query_map([folder.0], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, u32>(1)?))
            })
            .map_err(err)?;
        let mut counts = ItemCounts::default();
        for row in rows {
            let (state, n) = row.map_err(err)?;
            match ItemState::parse(&state) {
                Some(ItemState::Pending) => counts.pending = n,
                Some(ItemState::InFlight) => counts.in_flight = n,
                Some(ItemState::Done) => counts.done = n,
                Some(ItemState::Failed) => counts.failed = n,
                Some(ItemState::Skipped) => counts.skipped = n,
                None => {}
            }
        }
        Ok(counts)
    }

    fn import_classes(
        &self,
        folder: ImportFolderId,
    ) -> Result<Vec<(String, String, u32)>, StoreError> {
        let conn = self.conn()?;
        let mut out: BTreeMap<(String, String), u32> = BTreeMap::new();
        let mut stmt = conn
            .prepare(
                "SELECT state, class, COUNT(*) FROM import_items
                 WHERE folder_id = ?1 AND class IS NOT NULL GROUP BY state, class",
            )
            .map_err(err)?;
        for row in stmt
            .query_map([folder.0], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, u32>(2)?,
                ))
            })
            .map_err(err)?
        {
            let (state, class, n) = row.map_err(err)?;
            *out.entry((state, class)).or_default() += n;
        }
        let mut stmt = conn
            .prepare(
                "SELECT left_out FROM import_items WHERE folder_id = ?1 AND left_out IS NOT NULL",
            )
            .map_err(err)?;
        for row in stmt
            .query_map([folder.0], |row| row.get::<_, String>(0))
            .map_err(err)?
        {
            for class in row.map_err(err)?.split('\n') {
                *out.entry(("left out".into(), class.to_owned()))
                    .or_default() += 1;
            }
        }
        Ok(out.into_iter().map(|((s, c), n)| (s, c, n)).collect())
    }
}
