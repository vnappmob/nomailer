//! Card perf-12 (D111): folding `đ` in the search index of an older version.

#![allow(clippy::unwrap_used)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use nomailer_core::model::{AccountId, SearchFilters};
use nomailer_store_sqlite::SqliteStore;
use rusqlite::Connection;

/// Rows with `đ` as version 39 indexed them, one of them without a stored
/// body (the cache evicted it; only the index still has its text).
const ROWS: i64 = 120;

fn database(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nomailer-fold-{name}-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.db");
    let _ = std::fs::remove_file(&path);
    drop(SqliteStore::open(&path).unwrap());
    let conn = Connection::open(&path).unwrap();
    conn.execute_batch(
        "INSERT INTO accounts (id, name, session_url, username)
           VALUES (1, 'A', 'https://jmap.example.test', 'a@example.test');
         DROP TABLE search_refold;
         PRAGMA user_version = 39;",
    )
    .unwrap();
    for id in 1..=ROWS {
        conn.execute(
            "INSERT INTO emails (id, account_id, remote_id, subject, from_json, received_at,
                                 keywords, size)
             VALUES (?1, 1, 'r' || ?1, 'Đơn hàng', '[]', ?1, '', 1)",
            [id],
        )
        .unwrap();
        conn.execute(
            "INSERT INTO email_search (rowid, subject, addresses, preview, body)
             VALUES (?1, 'Đơn hàng', 'Đỗ An an@example.test', 'đặt cọc', 'điều khoản')",
            [id],
        )
        .unwrap();
    }
    path
}

fn hits(store: &SqliteStore, text: &str) -> usize {
    nomailer_core::search::local(store, AccountId(1), text, &SearchFilters::default())
        .unwrap()
        .len()
}

fn remove(path: &Path) {
    let _ = std::fs::remove_dir_all(path.parent().unwrap());
}

#[test]
fn an_older_index_is_folded_in_steps_and_searches_meanwhile() {
    let path = database("steps");
    let store = SqliteStore::open(&path).unwrap();
    let all = ROWS as usize;
    // Before any step: what matched before still does.
    for text in ["đơn", "đỗ", "đặt", "điều khoản", "an"] {
        assert_eq!(hits(&store, text), all, "{text}");
    }
    assert_eq!(hits(&store, "don"), 0);
    // A budget of nothing does one page and remembers where it stopped.
    assert!(store.refold_search_step(Duration::ZERO).unwrap());
    let part = hits(&store, "don");
    assert!(part > 0 && part < all, "{part}");
    assert_eq!(hits(&store, "đơn"), all);
    drop(store);

    // The next start goes on.
    let store = SqliteStore::open(&path).unwrap();
    assert_eq!(hits(&store, "don"), part);
    while store.refold_search_step(Duration::ZERO).unwrap() {}
    for text in ["don", "đơn", "do", "dat coc", "dieu khoan", "điều"] {
        assert_eq!(hits(&store, text), all, "{text}");
    }
    assert!(!store.refold_search_step(Duration::ZERO).unwrap());
    remove(&path);
}

#[test]
fn a_new_database_has_nothing_to_fold() {
    let dir = std::env::temp_dir().join(format!("nomailer-fold-new-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("store.db");
    let _ = std::fs::remove_file(&path);
    let store = SqliteStore::open(&path).unwrap();
    assert!(!store.refold_search_step(Duration::ZERO).unwrap());
    remove(&path);
}

/// Opt-in: `cargo test -p nomailer-store-sqlite --release -- --ignored
/// --nocapture perf_50k_refold`. Times the upgrade of the index of 50,000
/// synthetic messages with Vietnamese text (about 2 KB of body each) and the
/// searches made while a query is typed.
#[test]
#[ignore = "benchmark; run explicitly"]
fn perf_50k_refold() {
    const WORDS: &[&str] = &[
        "hợp", "đồng", "thuê", "nhà", "đà", "nẵng", "báo", "cáo", "cuộc", "họp", "được", "gửi",
        "đến", "anh", "chị", "vui", "lòng", "xem", "lại", "đơn", "hàng", "thanh", "toán", "dự",
        "án", "kế", "hoạch", "tuần", "này", "invoice", "meeting", "report", "budget",
    ];
    const MESSAGES: i64 = 50_000;
    let mut seed = 1_u64;
    let mut text = |n: usize| {
        (0..n)
            .map(|_| {
                seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                WORDS[(seed >> 33) as usize % WORDS.len()]
            })
            .collect::<Vec<_>>()
            .join(" ")
    };
    let path = database("perf");
    {
        let mut conn = Connection::open(&path).unwrap();
        let tx = conn.transaction().unwrap();
        tx.execute_batch("DELETE FROM emails; DELETE FROM email_search;")
            .unwrap();
        {
            let mut email = tx
                .prepare(
                    "INSERT INTO emails (id, account_id, remote_id, subject, from_json,
                                         received_at, keywords, size, preview)
                     VALUES (?1, 1, 'r' || ?1, ?2, '[]', ?1, '', 1, ?3)",
                )
                .unwrap();
            let mut index = tx
                .prepare(
                    "INSERT INTO email_search (rowid, subject, addresses, preview, body)
                     VALUES (?1, ?2, 'Đỗ An an@example.test', ?3, ?4)",
                )
                .unwrap();
            for id in 1..=MESSAGES {
                let (subject, preview, body) = (text(6), text(20), text(400));
                email
                    .execute(rusqlite::params![id, subject, preview])
                    .unwrap();
                index
                    .execute(rusqlite::params![id, subject, preview, body])
                    .unwrap();
            }
        }
        tx.commit().unwrap();
    }
    let size = |label: &str| {
        let conn = Connection::open(&path).unwrap();
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")
            .unwrap();
        println!(
            "PERF refold: database {label}: {:.1} MB",
            std::fs::metadata(&path).unwrap().len() as f64 / 1e6
        );
    };
    size("before");

    let started = Instant::now();
    let store = SqliteStore::open(&path).unwrap();
    println!(
        "PERF refold: open with the migration: {:.1} ms",
        started.elapsed().as_secs_f64() * 1000.0
    );
    let typed = |label: &str| {
        for query in ["h", "ho", "hop", "hop d", "hop dong", "đ", "đồng", "zz"] {
            let mut times: Vec<f64> = (0..5)
                .map(|_| {
                    let started = Instant::now();
                    hits(&store, query);
                    started.elapsed().as_secs_f64() * 1000.0
                })
                .collect();
            times.sort_by(f64::total_cmp);
            println!(
                "PERF refold: search {label} {query:?}: {:.1} ms ({} hits)",
                times[2],
                hits(&store, query)
            );
        }
    };
    typed("before");

    let started = Instant::now();
    let (mut steps, mut slowest) = (0, Duration::ZERO);
    loop {
        let step = Instant::now();
        let more = store.refold_search_step(Duration::from_millis(20)).unwrap();
        slowest = slowest.max(step.elapsed());
        steps += 1;
        if !more {
            break;
        }
    }
    println!(
        "PERF refold: {steps} steps, {:.1} s of work, slowest step {:.1} ms",
        started.elapsed().as_secs_f64(),
        slowest.as_secs_f64() * 1000.0
    );
    typed("after");
    drop(store);
    size("after");
    remove(&path);
}
