//! Changing an account's settings in place (card ux-41, D51): whether new
//! connection settings reach the mailbox the store already mirrors.
//!
//! See "Same mailbox or moved" under "Changing an account's settings" in the
//! architecture document. Everything here reads the store and the backend
//! only; nothing is written to either. The check branches on the backend's
//! capabilities, never on its protocol (invariant 5).

use crate::backend::mail::{MailBackend, MailboxRole};
use crate::model::{AccountId, MailboxId, SampleEmail};
use crate::shell::Store;
use crate::shell::persistence::StoreError;
use crate::sync::SyncError;

/// Most stored messages asked for on the new connection.
pub const SAMPLE_SIZE: usize = 24;

/// What the test of new settings decided.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Every stored server id is still valid: reconnect, download nothing.
    Same,
    /// The store's copy of the server's data would have to be rebuilt.
    Moved(Moved),
}

/// Why the mailbox counts as moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Moved {
    /// The server reported another fingerprint than after the last sync.
    Fingerprint,
    /// A sampled server id is not on the new server and there is no
    /// fingerprint to compare, or not one sampled id was found even though
    /// the fingerprints are equal.
    Missing,
    /// A sampled server id names a message with another `Message-ID` or
    /// size.
    Different,
    /// The store holds no message to compare and there is no fingerprint
    /// to compare either; rebuilding costs nothing.
    NothingStored,
}

/// Up to [`SAMPLE_SIZE`] stored messages of the account, the newest of the
/// Inbox, of the Sent folder and of the folder with the most messages, each
/// message once. With `downloads_mail` (POP3), only the Inbox: its other
/// folders hold mail that is on this computer only.
///
/// # Errors
///
/// Fails if the store does.
pub fn sample<S: Store>(
    store: &S,
    account: AccountId,
    downloads_mail: bool,
) -> Result<Vec<SampleEmail>, StoreError> {
    let mailboxes = store.mailboxes(account)?;
    let with_role = |role: MailboxRole| {
        mailboxes
            .iter()
            .find(|m| m.role == Some(role))
            .map(|m| m.id)
    };
    let mut folders: Vec<MailboxId> = Vec::new();
    folders.extend(with_role(MailboxRole::Inbox));
    if !downloads_mail {
        folders.extend(with_role(MailboxRole::Sent));
        let largest = mailboxes
            .iter()
            .filter(|m| !folders.contains(&m.id))
            .max_by_key(|m| (m.total.unwrap_or(0), std::cmp::Reverse(m.id)))
            .map(|m| m.id);
        folders.extend(largest);
    }
    if folders.is_empty() {
        return Ok(Vec::new());
    }
    let per_folder = u32::try_from(SAMPLE_SIZE / folders.len()).unwrap_or(8);
    let mut out: Vec<SampleEmail> = Vec::new();
    for folder in folders {
        for email in store.email_samples(folder, per_folder)? {
            if !out.iter().any(|s| s.id == email.id) {
                out.push(email);
            }
        }
    }
    Ok(out)
}

/// Decides whether `backend`, connected with the new settings, reaches the
/// mailbox the store mirrors for `account`. Reads only.
///
/// - When the stored and the new fingerprint are both known and differ,
///   the mailbox moved.
/// - When they are equal, it is the same mailbox unless a sampled id is
///   found with another `Message-ID` or size, or not one sampled id is found
///   at all (the fingerprint alone cannot tell another server that reports
///   the same one from an emptied mailbox). Some ids not found, with at
///   least one confirmed, were deleted on the server since the last sync
///   and are no evidence of a move. An account with nothing stored is
///   decided by the fingerprint alone.
/// - Without a fingerprint to compare (POP3, or none stored yet), the
///   sample decides: nothing stored, a missing id or a different message
///   means moved.
///
/// # Errors
///
/// Fails if the store or the backend does.
pub async fn check<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<Verdict, SyncError> {
    let stored = store
        .server_fingerprint(account)
        .map_err(SyncError::Store)?;
    let found = backend.fingerprint().await.map_err(SyncError::Backend)?;
    let same_fingerprint = match (&stored, &found) {
        (Some(stored), Some(found)) if stored != found => {
            return Ok(Verdict::Moved(Moved::Fingerprint));
        }
        (Some(_), Some(_)) => true,
        _ => false,
    };
    let sample = sample(store, account, backend.downloads_mail()).map_err(SyncError::Store)?;
    if sample.is_empty() {
        return Ok(if same_fingerprint {
            Verdict::Same
        } else {
            Verdict::Moved(Moved::NothingStored)
        });
    }
    let ids: Vec<_> = sample.iter().map(|s| s.id.clone()).collect();
    let on_server = backend.get_emails(&ids).await.map_err(SyncError::Backend)?;
    let mut found = 0;
    for stored in &sample {
        match on_server.iter().find(|e| e.id == stored.id) {
            None if same_fingerprint => {}
            None => return Ok(Verdict::Moved(Moved::Missing)),
            Some(e) if e.message_id != stored.message_id || e.size != stored.size => {
                return Ok(Verdict::Moved(Moved::Different));
            }
            Some(_) => found += 1,
        }
    }
    // A matching fingerprint is necessary, not sufficient: another server
    // can report the same one (a JMAP account id is short), and then every
    // sampled id is missing, as it is after a mailbox was emptied. Without
    // one confirmed message a rebuild is the safe outcome.
    Ok(if found == 0 {
        Verdict::Moved(Moved::Missing)
    } else {
        Verdict::Same
    })
}

/// Stores the fingerprint the backend reports, after a successful sync. A
/// backend without one leaves the stored value alone.
///
/// # Errors
///
/// Fails if the store or the backend does.
pub async fn remember_fingerprint<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<(), SyncError> {
    if let Some(found) = backend.fingerprint().await.map_err(SyncError::Backend)? {
        store
            .set_server_fingerprint(account, Some(&found))
            .map_err(SyncError::Store)?;
    }
    Ok(())
}
