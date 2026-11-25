//! The conformance suite shared with the in-memory store.

#![allow(clippy::unwrap_used)]

use nomailer_store_sqlite::SqliteStore;

nomailer_store_tests::conformance!(SqliteStore::open_in_memory().unwrap());
