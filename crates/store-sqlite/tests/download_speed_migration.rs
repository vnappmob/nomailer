//! Card perf-07 (D109): the `accounts.download_speed` migration and the
//! writing of a batch of bodies.

#![allow(clippy::unwrap_used)]

use nomailer_core::model::{AccountId, DownloadSpeed};
use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;
use rusqlite::Connection;

fn version(path: &std::path::Path) -> i64 {
    Connection::open(path)
        .unwrap()
        .query_row("PRAGMA user_version", [], |r| r.get(0))
        .unwrap()
}

#[test]
fn a_store_at_the_previous_version_gains_the_speed_column_as_standard() {
    let dir = std::env::temp_dir().join(format!("nomailer-qa-speed-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.db");
    let _ = std::fs::remove_file(&path);
    drop(SqliteStore::open(&path).unwrap());
    let current = version(&path);
    // The column comes with schema version 39 (card perf-07, D109); version
    // 40 may run again.
    assert_eq!(current, 40);
    {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch(&format!(
            "INSERT INTO accounts (id, name, session_url, username)
               VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test');
             INSERT INTO accounts (id, name, session_url, username, parent_id)
               VALUES (2, 'Shared', 'https://jmap.example.test', 'a@example.test', 1);
             ALTER TABLE accounts DROP COLUMN download_speed;
             PRAGMA user_version = {};",
            38
        ))
        .unwrap();
    }
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(version(&path), current);
    assert_eq!(
        store.body_policy(AccountId(1)).unwrap().speed,
        DownloadSpeed::Standard
    );
    // A linked account follows its parent; the cut is not cleared.
    store.set_body_cut(AccountId(1), Some(5)).unwrap();
    store
        .set_download_speed(AccountId(2), DownloadSpeed::Fast)
        .unwrap();
    let p = store.body_policy(AccountId(1)).unwrap();
    assert_eq!((p.speed, p.cut), (DownloadSpeed::Fast, Some(5)));
    // Changing the window keeps the speed.
    store.set_body_policy(AccountId(1), 6, 100).unwrap();
    assert_eq!(
        store.body_policy(AccountId(1)).unwrap().speed,
        DownloadSpeed::Fast
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A batch with one email the store does not have fails whole: no body, no
/// search text and no size of the good one is left behind (card perf-07).
#[test]
fn a_failed_batch_leaves_nothing_behind() {
    use nomailer_core::model::EmailId;
    use nomailer_core::shell::persistence::BodyWrite;
    let dir = std::env::temp_dir().join(format!("nomailer-qa-batch-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.db");
    let _ = std::fs::remove_file(&path);
    drop(SqliteStore::open(&path).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO accounts (id, name, session_url, username)
               VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test');
             INSERT INTO emails (id, account_id, remote_id, from_json, keywords, size, received_at)
               VALUES (1, 1, 'e1', '[]', '', 10, 10);",
        )
        .unwrap();
    let store = SqliteStore::open(&path).unwrap();
    let bad = [
        BodyWrite {
            email: EmailId(1),
            raw: b"Subject: x\r\n\r\nhello",
            text: "hello",
        },
        BodyWrite {
            email: EmailId(999_999),
            raw: b"Subject: y\r\n\r\nbye",
            text: "bye",
        },
    ];
    let result = store.set_raw_bodies(&bad, 5);
    eprintln!(
        "batch with a missing email: {:?}",
        result.as_ref().err().map(ToString::to_string)
    );
    assert!(
        result.is_err(),
        "foreign keys must refuse the missing email"
    );
    assert!(
        store.raw_body(EmailId(1)).unwrap().is_none(),
        "the good body was kept"
    );
    assert_eq!(store.body_usage(AccountId(1)).unwrap(), 0);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A batch that fails whole is written again one body at a time by the
/// core, so the good bodies are kept and the one that cannot be stored is
/// reported (card perf-07, D109).
#[test]
fn the_good_bodies_of_a_failed_batch_are_kept() {
    use nomailer_core::model::EmailId;
    use nomailer_core::prefetch::{Stored, store_batch};
    let dir = std::env::temp_dir().join(format!("nomailer-batch-retry-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.db");
    let _ = std::fs::remove_file(&path);
    drop(SqliteStore::open(&path).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO accounts (id, name, session_url, username)
               VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test');
             INSERT INTO emails (id, account_id, remote_id, from_json, keywords, size, received_at)
               VALUES (1, 1, 'e1', '[]', '', 10, 10), (2, 1, 'e2', '[]', '', 10, 10);",
        )
        .unwrap();
    let store = SqliteStore::open(&path).unwrap();
    let got = vec![
        (EmailId(1), b"Subject: x\r\n\r\nhello".to_vec()),
        (EmailId(999_999), b"Subject: y\r\n\r\nbye".to_vec()),
        (EmailId(2), b"Subject: z\r\n\r\nagain".to_vec()),
    ];
    assert_eq!(
        store_batch(&store, &got, 5).unwrap(),
        Stored {
            count: 2,
            failed: vec![EmailId(999_999)],
        }
    );
    assert!(store.raw_body(EmailId(1)).unwrap().is_some());
    assert!(store.raw_body(EmailId(2)).unwrap().is_some());
    // A batch none of whose bodies can be stored fails.
    assert!(store_batch(&store, &got[1..2], 5).is_err());
    let _ = std::fs::remove_dir_all(&dir);
}
