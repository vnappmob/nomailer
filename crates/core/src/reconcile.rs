//! Reconciliation of complete folders with the server (card ux-34, D49).
//!
//! Once the header backfill has listed a folder to the end, the store
//! should hold the same server ids as the server at the folder's sync
//! state, plus and minus the user's queued changes. [`check`] compares the
//! counts after a sync; for a folder whose counts differ, [`repair_step`]
//! compares the whole id set, a page at a time, removes what the server no
//! longer has and fetches what the store lacks. Changes keep arriving
//! through the sync; this is a check on top, not a second change path. See
//! "Mail sync coverage" in the architecture document.
//!
//! The core keeps no timer and no thread (invariant 3): the shell calls
//! [`check`] after a sync and drives a [`Repair`] in the background,
//! holding it in memory between steps.

use std::collections::{HashMap, HashSet};

use crate::backend::mail::{
    MailBackend, MailError, PageCursor, RemoteEmailId, RemoteMailboxId, SyncScopeKind,
};
use crate::model::{AccountId, MailboxId, OperationState};
use crate::pending::ServerRead;
use crate::shell::Store;
use crate::sync::{BACKFILL_PAGE, SyncError, store_summaries};

/// What [`check`] remembers between syncs for each folder: the stored and
/// server counts it last found consistent. A folder whose counts have not
/// moved since is not counted again on the server. This covers counts that
/// differ for a known reason, for example IMAP messages marked `\Deleted`
/// but not expunged, which `STATUS` counts and the listing leaves out. The
/// shell keeps it for the app run; losing it costs one count per folder.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckMemo {
    consistent: HashMap<MailboxId, (u32, Option<u32>)>,
}

/// What [`check`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CheckReport {
    /// Complete folders whose stored count differs from the server's at the
    /// state the store was synced to: each needs a [`Repair`].
    pub differ: Vec<MailboxId>,
    /// Folders counted on the server.
    pub counted: usize,
    /// Folders whose server count was taken at another state than the
    /// store's (mail arrived since the sync); the next sync checks again.
    pub inconclusive: usize,
}

/// Compares the stored count of each complete folder of the account with
/// the server's, after a sync (D49).
///
/// The server's total from the last folder list (JMAP `totalEmails`, IMAP
/// `STATUS MESSAGES`) is compared first, at no cost. Only a folder where
/// it differs is counted on the server with [`MailBackend::count_ids`],
/// and that count is believed only when it was taken at the state the
/// store holds for the folder's scope; otherwise mail arrived after the
/// sync, and the next sync looks again. Nothing is checked while the
/// account has a change waiting in the queue, since such changes make the
/// stored count differ on purpose.
///
/// # Errors
///
/// Fails if the store fails, or the backend fails other than by not
/// knowing the folder or not counting at all (then nothing differs).
pub async fn check<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    memo: &mut CheckMemo,
) -> Result<CheckReport, SyncError> {
    let mut report = CheckReport::default();
    let caps = backend.capabilities().clone();
    if !caps.list_ids || backend.downloads_mail() {
        return Ok(report);
    }
    let Some(stored_account) = store.account(account)? else {
        return Err(SyncError::NotFound);
    };
    let suspects = suspects(store, account, memo)?;
    // A view's emails are counted where they are listed (D81).
    let views: HashSet<RemoteMailboxId> = if suspects.is_empty() {
        HashSet::new()
    } else {
        backend.views().await?.into_iter().collect()
    };
    for (mailbox, stored) in suspects {
        let Some(mailbox) = store.mailbox(mailbox)? else {
            continue;
        };
        if views.contains(&mailbox.remote_id) {
            continue;
        }
        let counted = match backend.count_ids(&mailbox.remote_id).await {
            Ok(counted) => counted,
            Err(MailError::Unsupported(_)) => return Ok(report),
            // Removed on the server since the folder list; the next sync
            // drops it.
            Err(MailError::NotFound) => continue,
            Err(e) => return Err(e.into()),
        };
        report.counted += 1;
        let synced_at = match caps.sync_scope {
            SyncScopeKind::Account => stored_account.mail_state.clone(),
            SyncScopeKind::PerMailbox => store.mailbox_sync_state(mailbox.id)?,
        };
        if let Some(state) = &counted.state
            && Some(&state.0) != synced_at.as_ref()
        {
            report.inconclusive += 1;
            continue;
        }
        if counted.count == stored {
            memo.consistent.insert(mailbox.id, (stored, mailbox.total));
        } else {
            report.differ.push(mailbox.id);
        }
    }
    Ok(report)
}

/// The complete folders of the account whose stored count differs from the
/// server's total of the last folder list, and that [`check`] has not
/// found consistent at these counts before, nor a repair ended at (card
/// ux-39), with their stored counts.
/// Reads the store only (and forgets repaired counts that agree again, see
/// [`remember_counts`]), so the shell can skip connecting when there are
/// none. Empty while the account has a change waiting in the queue.
///
/// # Errors
///
/// Fails if the store fails.
pub fn suspects<S: Store>(
    store: &S,
    account: AccountId,
    memo: &mut CheckMemo,
) -> Result<Vec<(MailboxId, u32)>, SyncError> {
    if queue_busy(store, account)? {
        return Ok(Vec::new());
    }
    let counts: HashMap<MailboxId, u32> =
        store.mailbox_stored_counts(account)?.into_iter().collect();
    let repaired: HashMap<MailboxId, (u32, Option<u32>)> = store
        .repaired_counts(account)?
        .into_iter()
        .map(|(id, stored, total)| (id, (stored, total)))
        .collect();
    let mailboxes = store.mailboxes(account)?;
    // Counts a repair ended at are forgotten once they agree again, so the
    // same pair reached later by another fault is not taken as known.
    for m in &mailboxes {
        let stored = counts.get(&m.id).copied().unwrap_or(0);
        if repaired.contains_key(&m.id) && m.total == Some(stored) {
            store.set_repaired_counts(m.id, None)?;
        }
    }
    memo.consistent
        .retain(|id, _| mailboxes.iter().any(|m| m.id == *id && m.backfill_done));
    Ok(mailboxes
        .iter()
        .filter(|m| m.backfill_done && !m.local && !m.remote_id.0.starts_with("local:"))
        .filter_map(|m| {
            let stored = counts.get(&m.id).copied().unwrap_or(0);
            let known = m.total == Some(stored)
                || memo.consistent.get(&m.id) == Some(&(stored, m.total))
                || repaired.get(&m.id) == Some(&(stored, m.total));
            (!known).then_some((m.id, stored))
        })
        .collect())
}

/// Whether the account has a change in the queue that is not failed.
fn queue_busy<S: Store>(store: &S, account: AccountId) -> Result<bool, SyncError> {
    Ok(store
        .operations(account)?
        .iter()
        .any(|op| op.state != OperationState::Failed))
}

/// A full id-set comparison of one folder in progress (D49): every id the
/// server lists for it, page by page from the newest, against the ids the
/// store held when the repair started. The shell keeps it in memory; a
/// repair cut short by a restart is not resumed, and the next check finds
/// the difference again.
#[derive(Debug, Clone)]
pub struct Repair {
    account: AccountId,
    mailbox: MailboxId,
    remote: RemoteMailboxId,
    cursor: Option<PageCursor>,
    listed: HashSet<RemoteEmailId>,
    /// The stored ids when the repair started. Only these can be found
    /// missing on the server: an email stored since came from a sync,
    /// which is newer than any page.
    before: HashSet<RemoteEmailId>,
    fetched: usize,
}

impl Repair {
    /// Starts a repair of `mailbox`.
    ///
    /// # Errors
    ///
    /// Fails if the mailbox is unknown or the store fails.
    pub fn start<S: Store>(store: &S, mailbox: MailboxId) -> Result<Self, SyncError> {
        let row = store.mailbox(mailbox)?.ok_or(SyncError::NotFound)?;
        Ok(Self {
            account: row.account,
            mailbox,
            remote: row.remote_id,
            cursor: None,
            listed: HashSet::new(),
            before: store.remote_ids_in_mailbox(mailbox)?.into_iter().collect(),
            fetched: 0,
        })
    }

    /// The folder being repaired.
    #[must_use]
    pub fn mailbox(&self) -> MailboxId {
        self.mailbox
    }

    /// The account of the folder.
    #[must_use]
    pub fn account(&self) -> AccountId {
        self.account
    }
}

/// What a finished repair changed. Counts only, for the log: never ids or
/// subjects.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RepairReport {
    /// Server ids the store lacked, now stored.
    pub fetched: usize,
    /// Stored emails the server no longer has in the folder, removed (an
    /// email still in another folder keeps its other memberships).
    pub removed: usize,
    /// Stored emails the listing did not return that the server still has
    /// in the folder when asked for them by id (a listing that skipped
    /// them); kept.
    pub kept: usize,
}

/// What one [`repair_step`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairStep {
    /// A page was compared; call again.
    More,
    /// The folder is compared to the end and repaired.
    Done(RepairReport),
}

/// Compares one page of a folder's ids with the store (D49): ids the store
/// lacks are fetched as in the backfill. After the last page, stored ids
/// that no page listed are asked for by id before anything is removed, so
/// that an id a listing skipped (for example when mail of the same second
/// changes between two JMAP pages) is kept; what the server no longer has
/// in the folder is removed from it. Ids with a change waiting in the queue
/// are left alone. Like a backfill page, a step runs with no sync of the
/// account in between.
///
/// # Errors
///
/// Fails if the backend or the store fails; the repair can be stepped
/// again, or dropped.
pub async fn repair_step<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    repair: &mut Repair,
) -> Result<RepairStep, SyncError> {
    let account = repair.account;
    // A view lists nothing of its own (D81); [`check`] never asks for one.
    if backend.views().await?.contains(&repair.remote) {
        return Ok(RepairStep::Done(RepairReport::default()));
    }
    let asked = ServerRead::begin(store)?;
    let page = match backend
        .list_ids(&repair.remote, repair.cursor.as_ref(), BACKFILL_PAGE)
        .await
    {
        Ok(page) => page,
        // The folder was reset under the listing (IMAP UIDVALIDITY): the
        // ids listed so far name other emails now. Start again.
        Err(MailError::InvalidReference(_)) if repair.cursor.is_some() => {
            repair.cursor = None;
            repair.listed.clear();
            return Ok(RepairStep::More);
        }
        Err(e) => return Err(e.into()),
    };
    let mut known: HashSet<RemoteMailboxId> = store
        .mailboxes(account)?
        .into_iter()
        .map(|m| m.remote_id)
        .collect();
    let missing = store.missing_remote_ids(account, &page.ids)?;
    if !missing.is_empty() {
        let summaries = backend.get_emails(&missing).await?;
        repair.fetched += summaries.len();
        store_summaries(backend, store, account, &mut known, &summaries, &asked).await?;
    }
    repair.listed.extend(page.ids);
    repair.cursor = page.next;
    if repair.cursor.is_some() {
        return Ok(RepairStep::More);
    }

    let now: HashSet<RemoteEmailId> = store
        .remote_ids_in_mailbox(repair.mailbox)?
        .into_iter()
        .collect();
    let pending: HashSet<RemoteEmailId> = store
        .emails_with_changes(account, asked.mark())?
        .into_iter()
        .collect();
    let unlisted: Vec<RemoteEmailId> = repair
        .before
        .iter()
        .filter(|id| !repair.listed.contains(*id) && now.contains(*id) && !pending.contains(*id))
        .cloned()
        .collect();
    let mut report = RepairReport {
        fetched: repair.fetched,
        ..RepairReport::default()
    };
    if !unlisted.is_empty() {
        let found = backend.get_emails(&unlisted).await?;
        let found_ids: HashSet<&RemoteEmailId> = found.iter().map(|e| &e.id).collect();
        report.kept = found
            .iter()
            .filter(|e| e.mailboxes.contains(&repair.remote))
            .count();
        // An email the server still has, in other folders only: its
        // summary moves it out of this one.
        report.removed = found.len() - report.kept;
        store_summaries(backend, store, account, &mut known, &found, &asked).await?;
        let gone: Vec<RemoteEmailId> = unlisted
            .into_iter()
            .filter(|id| !found_ids.contains(id))
            .collect();
        report.removed += store.remove_emails(account, &gone)?;
    }
    remember_counts(store, account, repair.mailbox)?;
    Ok(RepairStep::Done(report))
}

/// Records the counts a finished repair leaves when they still differ, so
/// that [`suspects`] does not start the same repair after every sync (card
/// ux-39): something the repair cannot see makes them differ, for example
/// a message the server counts but neither lists nor returns. It is tried
/// again once the stored count or the server's total changes. Counts that
/// agree are forgotten.
fn remember_counts<S: Store>(
    store: &S,
    account: AccountId,
    mailbox: MailboxId,
) -> Result<(), SyncError> {
    let stored = store
        .mailbox_stored_counts(account)?
        .into_iter()
        .find(|(m, _)| *m == mailbox)
        .map_or(0, |(_, n)| n);
    let total = store.mailbox(mailbox)?.and_then(|m| m.total);
    let counts = (total != Some(stored)).then_some((stored, total));
    store.set_repaired_counts(mailbox, counts)?;
    Ok(())
}
