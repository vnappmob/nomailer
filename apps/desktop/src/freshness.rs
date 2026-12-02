//! How current each account's copy is, so that opening an account syncs it
//! only when needed (card p2-34; "Sync triggers" in the architecture
//! document). An account is current while its push stream (JMAP
//! EventSource or IMAP IDLE) is open, or for [`FRESH_FOR`] after a
//! successful sync. Kept in process memory only: after a restart every
//! account counts as not synced, and the push threads sync each account
//! when they start anyway.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use nomailer_core::model::AccountId;

/// How long a successful sync keeps an account without a push stream
/// current when the user opens it.
pub const FRESH_FOR: Duration = Duration::from_secs(60);

/// How long a successful sync keeps an account with an open push stream
/// current. The stream reports changes, but a dead one is noticed only after
/// a silence (or after sleep), and IMAP IDLE watches the Inbox alone; its
/// other folders are polled at this interval anyway.
pub const STREAM_FRESH_FOR: Duration = Duration::from_secs(5 * 60);

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct Fresh {
    synced: Option<Instant>,
    /// When the push stream opened, while it is open.
    open_since: Option<Instant>,
}

static ACCOUNTS: Mutex<Option<HashMap<AccountId, Fresh>>> = Mutex::new(None);

fn lock() -> std::sync::MutexGuard<'static, Option<HashMap<AccountId, Fresh>>> {
    // A panic while the lock was held leaves only timestamps behind.
    ACCOUNTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

fn update(id: AccountId, change: impl FnOnce(&mut Fresh)) {
    change(
        lock()
            .get_or_insert_with(HashMap::new)
            .entry(id)
            .or_default(),
    );
}

fn read(id: AccountId) -> Fresh {
    lock()
        .as_ref()
        .and_then(|m| m.get(&id).copied())
        .unwrap_or_default()
}

/// A sync of the account succeeded.
pub fn synced(id: AccountId) {
    update(id, |f| f.synced = Some(Instant::now()));
}

/// The account's push stream opened or closed.
pub fn stream(id: AccountId, open: bool) {
    update(id, |f| {
        f.open_since = if open {
            f.open_since.or_else(|| Some(Instant::now()))
        } else {
            None
        };
    });
}

/// The account was removed or its connection settings changed: whatever
/// was known no longer holds (SQLite may give a new account the same id).
pub fn forget(id: AccountId) {
    if let Some(map) = lock().as_mut() {
        map.remove(&id);
    }
}

/// Whether opening the account should sync it now.
pub fn sync_due(id: AccountId) -> bool {
    due(read(id), Instant::now())
}

fn due(f: Fresh, now: Instant) -> bool {
    let Some(synced) = f.synced else {
        return true;
    };
    let age = now.saturating_duration_since(synced);
    if age < FRESH_FOR {
        return false;
    }
    // An open stream covers the time since a sync made after it opened:
    // a failed catch-up sync leaves the account due.
    let covered = f.open_since.is_some_and(|since| synced >= since) && age < STREAM_FRESH_FOR;
    !covered
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn never_synced_is_due() {
        assert!(due(Fresh::default(), Instant::now()));
    }

    #[test]
    fn a_recent_sync_is_current_until_it_ages() {
        let at = Instant::now();
        let f = Fresh {
            synced: Some(at),
            open_since: None,
        };
        assert!(!due(f, at + Duration::from_secs(59)));
        assert!(due(f, at + FRESH_FOR));
    }

    #[test]
    fn an_open_stream_covers_a_sync_made_after_it_opened_for_a_while() {
        let opened = Instant::now();
        let f = Fresh {
            synced: Some(opened + Duration::from_secs(1)),
            open_since: Some(opened),
        };
        assert!(!due(f, opened + Duration::from_secs(120)));
        assert!(due(f, opened + Duration::from_secs(1) + STREAM_FRESH_FOR));
    }

    #[test]
    fn an_open_stream_whose_catch_up_failed_is_due() {
        let synced = Instant::now();
        let f = Fresh {
            synced: Some(synced),
            open_since: Some(synced + Duration::from_secs(5)),
        };
        assert!(due(f, synced + Duration::from_secs(90)));
    }

    #[test]
    fn an_open_stream_without_a_sync_is_due() {
        let f = Fresh {
            synced: None,
            open_since: Some(Instant::now()),
        };
        assert!(due(f, Instant::now()));
    }

    #[test]
    fn a_forgotten_account_is_due() {
        let id = AccountId(-7);
        synced(id);
        assert!(!sync_due(id));
        forget(id);
        assert!(sync_due(id));
    }
}
