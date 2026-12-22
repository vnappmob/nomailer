//! Mail sync engine: no push.
//!
//! See the architecture document, "Mail MVP slice 1", "Sync", and "Mail MVP
//! slice 3" for older pages; [`crate::pending`] for pending changes. The engine
//! branches on the backend's capabilities, never on its protocol
//! (invariant 5).

use std::collections::{HashMap, HashSet};
use std::fmt;

use crate::backend::mail::{
    ChangeTracking, ChangesOutcome, EmailChange, EmailSummary, MailBackend, MailError,
    MailboxChange, MailboxRole, PageAsk, PageCursor, PageRequest, RemoteEmailId, RemoteMailbox,
    RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use crate::model::{AccountId, EmailId, Mailbox, MailboxId, OperationKind, OperationState};
use crate::pending::{ServerFolders, ServerRead};
use crate::shell::Store;
use crate::shell::persistence::StoreError;

/// Number of newest emails stored per mailbox by an initial sync, and per
/// request for older ones.
pub const INITIAL_PAGE: u32 = 100;

/// Largest number of summaries requested in one call after a change.
const GET_BATCH: usize = 200;

/// Why a sync or body fetch failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SyncError {
    Backend(MailError),
    Store(StoreError),
    /// The account or email does not exist in the store.
    NotFound,
    /// The backend's capabilities are not handled yet.
    Unsupported(&'static str),
}

impl SyncError {
    /// The kind of failure, for the UI.
    #[must_use]
    pub fn kind(&self) -> crate::backend::mail::ErrorKind {
        match self {
            Self::Backend(e) => e.kind(),
            Self::Unsupported(_) => crate::backend::mail::ErrorKind::Server,
            Self::Store(_) | Self::NotFound => crate::backend::mail::ErrorKind::Other,
        }
    }
}

impl fmt::Display for SyncError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Backend(e) => e.fmt(f),
            Self::Store(e) => e.fmt(f),
            Self::NotFound => f.write_str("the account or message no longer exists"),
            Self::Unsupported(what) => write!(f, "not supported yet: {what}"),
        }
    }
}

impl std::error::Error for SyncError {}

impl From<MailError> for SyncError {
    fn from(e: MailError) -> Self {
        Self::Backend(e)
    }
}

impl From<StoreError> for SyncError {
    fn from(e: StoreError) -> Self {
        Self::Store(e)
    }
}

/// What a sync did.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct SyncReport {
    /// True when the emails were listed from scratch (no stored state, or the
    /// backend reported a reset).
    pub full: bool,
    /// Emails inserted or updated.
    pub stored: usize,
    /// Stored emails removed: rows the store held, not ids the backend
    /// listed as gone (D49).
    pub removed: usize,
    /// Ids the backend listed as gone that the store never held, for
    /// example UIDs of an IMAP `VANISHED (EARLIER)` range below what was
    /// listed. Logged at debug level only.
    pub unknown_removed: usize,
    /// Messages new in the Inbox at this sync, as the server listed them
    /// (with `Cc`, which the store does not keep), for rules that run on
    /// arrival (card p5-14, D82). Filled only by backends with per-mailbox
    /// state; empty when the Inbox was listed from scratch.
    pub arrived: Vec<EmailSummary>,
    /// The Inbox was listed from scratch at this sync (its first listing,
    /// or a reset such as a new IMAP `UIDVALIDITY`).
    pub inbox_listed: bool,
}

impl SyncReport {
    /// Counts a removal of `listed` ids of which `removed` were stored.
    fn count_removed(&mut self, listed: usize, removed: usize) {
        self.removed += removed;
        self.unknown_removed += listed.saturating_sub(removed);
    }
}

/// Brings the store up to date with the server for one account.
///
/// # Errors
///
/// Fails if the account is unknown, the backend's capabilities are not
/// handled yet, or the backend or store fails. A failed sync leaves the
/// stored state unchanged, so the next sync repeats the work.
pub async fn sync_account<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<SyncReport, SyncError> {
    let caps = backend.capabilities();
    if caps.sync_scope == SyncScopeKind::PerMailbox {
        return sync_per_mailbox(backend, store, account).await;
    }
    if caps.change_tracking != ChangeTracking::Exact {
        return Err(SyncError::Unsupported("inexact change tracking"));
    }
    let stored = store.account(account)?.ok_or(SyncError::NotFound)?;

    let started = ServerRead::begin(store)?;
    let again = store.hidden_emails(account, started.mark())?;
    let mailboxes = visible_mailboxes(refresh_mailboxes(backend, store, account).await?);
    let mut known: HashSet<RemoteMailboxId> = mailboxes.iter().map(|m| m.id.clone()).collect();

    if backend.downloads_mail() {
        let report =
            sync_downloaded(backend, store, account, stored.mail_state, &mut known).await?;
        store.forget_hidden_emails(account, started.mark())?;
        return Ok(report);
    }
    if let Some(since) = stored.mail_state {
        let since = SyncToken(since);
        match backend.changes(&SyncScope::Account, &since).await? {
            ChangesOutcome::Changes(changes) => {
                let mut ids = changes.created;
                ids.extend(changes.updated);
                let mut report = SyncReport::default();
                for chunk in ids.chunks(GET_BATCH) {
                    let asked = ServerRead::begin(store)?;
                    let summaries = backend.get_emails(chunk).await?;
                    report.stored += summaries.len();
                    store_summaries(backend, store, account, &mut known, &summaries, &asked)
                        .await?;
                }
                let listed: HashSet<&RemoteEmailId> = match &changes.removed {
                    Removed::Listed(gone) => ids.iter().chain(gone).collect(),
                    Removed::AllExcept(_) => ids.iter().collect(),
                };
                read_again(backend, store, account, &mut known, &again, &listed).await?;
                match changes.removed {
                    Removed::Listed(gone) => {
                        report.count_removed(gone.len(), store.remove_emails(account, &gone)?);
                    }
                    // Not reached: exact change tracking was checked above.
                    Removed::AllExcept(_) => {
                        return Err(SyncError::Unsupported("removals reported as a present set"));
                    }
                }
                store.set_mail_state(account, Some(&changes.new_state.0))?;
                backfill_threads(backend, store, account).await;
                store.forget_hidden_emails(account, started.mark())?;
                return Ok(report);
            }
            ChangesOutcome::Reset { .. } => {
                store.clear_emails(account)?;
                store.set_mail_state(account, None)?;
            }
        }
    }
    let report = initial_sync(backend, store, account, &mailboxes, &mut known).await?;
    store.forget_hidden_emails(account, started.mark())?;
    Ok(report)
}

/// Reads the folder list from the server and stores it with the user's
/// changes applied (card ux-129), its counts included (card ux-76): the
/// emails with a change in the queue are read as well, since what a change
/// does to the server's counts depends on how the server holds the email.
/// Best effort: when they cannot be read, the stored counts stay. Returns
/// every folder of the server's list.
pub(crate) async fn refresh_mailboxes<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<Vec<RemoteMailbox>, SyncError> {
    let asked = ServerRead::begin(store)?;
    let all = backend.list_mailboxes().await?;
    store_mailboxes(
        backend,
        store,
        account,
        &visible_mailboxes(all.clone()),
        &asked,
    )
    .await?;
    Ok(all)
}

/// The rest of [`refresh_mailboxes`], for a list asked for at `asked`.
async fn store_mailboxes<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    mailboxes: &[RemoteMailbox],
    asked: &ServerRead<'_, S>,
) -> Result<(), StoreError> {
    let mut read = HashSet::new();
    let mut states = Vec::new();
    // A downloading backend (POP3) holds no state of its own: its counts
    // are counted from the store.
    if !backend.downloads_mail() {
        let ids = queued_emails(store, account)?;
        for chunk in ids.chunks(GET_BATCH) {
            let Ok(found) = backend.get_emails(chunk).await else {
                break;
            };
            read.extend(chunk.iter().cloned());
            states.extend(found.into_iter().filter(|e| !is_template(e)));
        }
    }
    store.store_server_mailboxes(
        account,
        &ServerFolders {
            mailboxes,
            asked: &read,
            states: &states,
        },
        asked.mark(),
    )
}

/// The emails on the server with a change waiting in the queue or in
/// flight, oldest change first: those the store holds, and those a pending
/// permanent delete, of the email or of all mail in a folder, already
/// removed, which the server still counts.
fn queued_emails<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Vec<RemoteEmailId>, StoreError> {
    let mut destroyed = HashSet::new();
    let mut emptied = false;
    let mut seen = HashSet::new();
    let mut ids = Vec::new();
    for op in store.operations(account)? {
        if op.state == OperationState::Failed {
            continue;
        }
        emptied |= matches!(
            op.kind,
            OperationKind::ChangeMailbox {
                change: MailboxChange::Empty { .. } | MailboxChange::Destroy { .. }
            }
        );
        if let OperationKind::ChangeEmail { email, change } = op.kind
            && !crate::model::on_computer(&email.0)
        {
            if change == EmailChange::Destroy {
                destroyed.insert(email.clone());
            }
            if seen.insert(email.clone()) {
                ids.push(email);
            }
        }
    }
    let mut wanted = Vec::with_capacity(ids.len());
    for id in ids {
        if emptied || destroyed.contains(&id) || store.email_by_remote(account, &id)?.is_some() {
            wanted.push(id);
        }
    }
    Ok(wanted)
}

/// Reads the emails of `ids` once more that this sync did not read for
/// another reason (`listed`): an earlier answer about them was stored with a
/// change of the user over it, and may have been the newer of the two. The
/// server's own state is the last word.
async fn read_again<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    known: &mut HashSet<RemoteMailboxId>,
    ids: &[RemoteEmailId],
    listed: &HashSet<&RemoteEmailId>,
) -> Result<(), SyncError> {
    let wanted: Vec<_> = ids
        .iter()
        .filter(|id| !listed.contains(id))
        .cloned()
        .collect();
    for chunk in wanted.chunks(GET_BATCH) {
        match read_one_batch(backend, store, account, known, chunk).await {
            // An id of another server or protocol fails the whole request;
            // one by one, only that id is passed over.
            Err(SyncError::Backend(MailError::InvalidReference(_))) => {
                for id in chunk {
                    let one = std::slice::from_ref(id);
                    match read_one_batch(backend, store, account, known, one).await {
                        Ok(()) | Err(SyncError::Backend(MailError::InvalidReference(_))) => {}
                        Err(e) => return Err(e),
                    }
                }
            }
            read => read?,
        }
    }
    Ok(())
}

/// Reads emails and stores them; one the server no longer has under its id
/// is removed, unless a change of it is on its way.
async fn read_one_batch<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    known: &mut HashSet<RemoteMailboxId>,
    ids: &[RemoteEmailId],
) -> Result<(), SyncError> {
    let asked = ServerRead::begin(store)?;
    let summaries = backend.get_emails(ids).await?;
    store_summaries(backend, store, account, known, &summaries, &asked).await?;
    let changing = store.emails_with_changes(account, asked.mark())?;
    let gone: Vec<RemoteEmailId> = ids
        .iter()
        .filter(|id| !summaries.iter().any(|s| s.id == **id))
        .cloned()
        .collect();
    store.read_emails_again(account, &gone, asked.mark())?;
    let gone: Vec<RemoteEmailId> = gone
        .into_iter()
        .filter(|id| !changing.contains(id))
        .collect();
    store.remove_emails(account, &gone)?;
    Ok(())
}

/// Sync for a backend that only downloads mail (POP3): the store holds the
/// only copy, so new messages are stored with their raw bodies, nothing is
/// ever removed because the server no longer lists it, and the backend may
/// delete its copies once the bodies are stored. No stored state means
/// "nothing seen yet", so the first sync downloads everything. See "P6: POP3
/// account (early, D34)" in the architecture document.
async fn sync_downloaded<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    state: Option<String>,
    known: &mut HashSet<RemoteMailboxId>,
) -> Result<SyncReport, SyncError> {
    let first = state.is_none();
    let since = match state {
        Some(state) => SyncToken(state),
        None => backend.current_state(&SyncScope::Account).await?,
    };
    let changes = match backend.changes(&SyncScope::Account, &since).await? {
        ChangesOutcome::Changes(changes) => changes,
        // The store holds the only copy of the mail, so it is never cleared.
        ChangesOutcome::Reset { .. } => {
            return Err(SyncError::Unsupported("a reset of downloaded mail"));
        }
    };
    let mut report = SyncReport {
        full: first,
        ..SyncReport::default()
    };
    // The account's rules that run on this computer, read once per sync.
    let rules = match store.local_rules(account)? {
        Some(text) => crate::rules::local::DownloadRules::new(
            &text,
            &store.mailboxes(account)?,
            &crate::rules_sync::rule_folder_separator(store, account)?,
        ),
        None => None,
    };
    // A message whose body is already stored (an earlier sync was cut short)
    // is not stored again, which would reset flags set since.
    let mut wanted = Vec::new();
    for id in &changes.created {
        let stored = match store.email_by_remote(account, id)? {
            Some(email) => store.raw_body(email)?.is_some(),
            None => false,
        };
        if !stored {
            wanted.push(id.clone());
        }
    }
    for chunk in wanted.chunks(DOWNLOAD_BATCH) {
        let asked = ServerRead::begin(store)?;
        let mut summaries = backend.get_emails(chunk).await?;
        // After a move to another server, everything there is downloaded
        // again; a message this computer already holds as local mail, by
        // `Message-ID` and size, is only recorded as seen (card ux-41, D51).
        let mut fresh = Vec::with_capacity(summaries.len());
        for summary in summaries.drain(..) {
            let known = match &summary.message_id {
                Some(id) => store.has_local_copy(account, id, summary.size)?,
                None => false,
            };
            if !known {
                fresh.push(summary);
            }
        }
        // Each message is fetched whole before it is stored, so the local
        // rules (card p6-02, D73) can place it and it never shows in the
        // Inbox first; memory holds one message at a time.
        for mut summary in fresh {
            let raw = match backend.fetch_raw(&summary.id).await {
                Ok(raw) => raw,
                // Gone from the server since it was listed: there is
                // nothing to keep (and a summary an earlier, interrupted
                // sync stored goes too).
                Err(MailError::NotFound) => {
                    store.remove_emails(account, std::slice::from_ref(&summary.id))?;
                    continue;
                }
                Err(e) => return Err(e.into()),
            };
            // The summary comes from the header alone; the paperclip of
            // the list needs the whole message (card ux-18).
            let attached = crate::attachment::has_attachment(&raw);
            summary.has_attachment = attached;
            if let Some(rules) = &rules {
                rules.apply(&mut summary, attached);
            }
            store_summaries(
                backend,
                store,
                account,
                known,
                std::slice::from_ref(&summary),
                &asked,
            )
            .await?;
            let Some(email) = store.email_by_remote(account, &summary.id)? else {
                continue;
            };
            // The sync has no clock; a downloading account's bodies are
            // never evicted (D49), so the time only records when the
            // message arrived.
            store_body(store, email, &raw, summary.received_at.unwrap_or(0))?;
            // An earlier, interrupted sync may have stored the summary
            // with the header's guess.
            store.set_has_attachment(email, summary.has_attachment)?;
            report.stored += 1;
        }
    }
    backend.release_downloaded(&changes.created).await?;
    store.set_mail_state(account, Some(&changes.new_state.0))?;
    store.recount_mailboxes(account)?;
    Ok(report)
}

/// Messages summarised and downloaded per round; a body is held in memory
/// one at a time, so this only bounds the summaries.
const DOWNLOAD_BATCH: usize = 50;

/// Value of the account's own sync token once every mailbox of a backend
/// with per-mailbox state has been synced; the tokens themselves are kept
/// on the mailboxes.
pub const PER_MAILBOX_STATE: &str = "per-mailbox";

/// The same for a backend whose folder list has views (Gmail labels, D81):
/// the store holds each email once, from the mailboxes that are not views.
/// A sync that finds the account stored under the other value clears its
/// server mail and lists it again, since the stored server ids belong to the
/// other model.
pub const PER_MAILBOX_VIEWS_STATE: &str = "per-mailbox:views";

/// Sync for backends that keep one state per mailbox (IMAP). Each mailbox
/// is listed or asked for its changes on its own, and its token is stored
/// as soon as it is done, so a failure part way keeps the work done so far.
/// See the architecture document, "P5: IMAP account (early, D33)".
async fn sync_per_mailbox<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<SyncReport, SyncError> {
    let stored = store.account(account)?.ok_or(SyncError::NotFound)?;
    let started = ServerRead::begin(store)?;
    let mailboxes = visible_mailboxes(backend.list_mailboxes().await?);
    let views: HashSet<RemoteMailboxId> = backend.views().await?.into_iter().collect();
    let model = if views.is_empty() {
        PER_MAILBOX_STATE
    } else {
        PER_MAILBOX_VIEWS_STATE
    };
    let mut report = SyncReport::default();
    // Stored under the other model (an account added before D81, or All
    // Mail hidden or shown since): its server ids name copies the backend
    // no longer lists. Local mail, drafts and the queue stay.
    if stored.mail_state.as_deref().is_some_and(|s| s != model) {
        store.clear_emails(account)?;
        store.set_mail_state(account, None)?;
        report.full = true;
    }
    // After the clear, which drops the ids of the other model.
    let again = store.hidden_emails(account, started.mark())?;
    store_mailboxes(backend, store, account, &mailboxes, &started).await?;
    let mut known: HashSet<RemoteMailboxId> = mailboxes.iter().map(|m| m.id.clone()).collect();
    let mut read: HashSet<RemoteEmailId> = HashSet::new();
    for mailbox in mailboxes
        .iter()
        .filter(|m| m.can_hold_emails && !views.contains(&m.id))
    {
        let Some(local) = local_mailbox(store, account, &mailbox.id)? else {
            continue;
        };
        let inbox = mailbox.role == Some(MailboxRole::Inbox);
        let one = sync_mailbox(
            backend,
            store,
            account,
            local,
            &mailbox.id,
            &mut known,
            &mut read,
        );
        match one.await {
            Ok(one) => {
                report.full |= one.full;
                report.stored += one.stored;
                report.removed += one.removed;
                report.unknown_removed += one.unknown_removed;
                if inbox {
                    report.inbox_listed = one.full;
                    report.arrived = one.arrived;
                }
            }
            // Removed on the server since it was listed; the next sync drops it.
            Err(SyncError::Backend(MailError::NotFound)) => {}
            Err(e) => return Err(e),
        }
    }
    let listed = read.iter().collect();
    read_again(backend, store, account, &mut known, &again, &listed).await?;
    mirror_views(store, account, &views)?;
    store.set_mail_state(account, Some(model))?;
    store.forget_hidden_emails(account, started.mark())?;
    Ok(report)
}

/// Gives the views (D81) the listing state of the other mailboxes: listed
/// to the end and filled when every one of those is.
fn mirror_views<S: Store>(
    store: &S,
    account: AccountId,
    views: &HashSet<RemoteMailboxId>,
) -> Result<(), StoreError> {
    if views.is_empty() {
        return Ok(());
    }
    let mailboxes = store.mailboxes(account)?;
    let sources = mailboxes
        .iter()
        .filter(|m| !m.local && !m.remote_id.0.starts_with("local:"))
        .filter(|m| !views.contains(&m.remote_id));
    let (mut listed, mut filled) = (true, true);
    for m in sources {
        listed &= m.list_complete;
        filled &= m.backfill_done;
    }
    for m in mailboxes.iter().filter(|m| views.contains(&m.remote_id)) {
        if m.list_complete != listed {
            store.set_mailbox_listing(m.id, None, listed)?;
        }
        if m.backfill_done != filled || m.backfill_cursor.is_some() {
            store.set_mailbox_backfill(m.id, None, filled)?;
        }
    }
    Ok(())
}

/// Brings one mailbox up to date from its own token. The emails whose
/// summaries were read are added to `read`.
async fn sync_mailbox<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    local: MailboxId,
    remote: &RemoteMailboxId,
    known: &mut HashSet<RemoteMailboxId>,
    read: &mut HashSet<RemoteEmailId>,
) -> Result<SyncReport, SyncError> {
    let scope = SyncScope::Mailbox(remote.clone());
    let started = ServerRead::begin(store)?;
    let outcome = match store.mailbox_sync_state(local)? {
        Some(since) => match backend.changes(&scope, &SyncToken(since)).await {
            Ok(outcome) => Some(outcome),
            // A token this backend did not issue, for example after an
            // upgrade changed its format: list the mailbox again.
            Err(MailError::InvalidReference(_)) => None,
            Err(e) => return Err(e.into()),
        },
        None => None,
    };
    let mut report = SyncReport::default();
    let changes = match outcome {
        Some(ChangesOutcome::Changes(changes)) => changes,
        Some(ChangesOutcome::Reset { .. }) | None => {
            // Every stored server id of the mailbox may now name another
            // email, so they are dropped and the mailbox listed again.
            let stale = store.remote_ids_in_mailbox(local)?;
            report.count_removed(stale.len(), store.remove_emails(account, &stale)?);
            store.set_mailbox_listing(local, None, false)?;
            store.set_mailbox_backfill(local, None, false)?;
            let state = backend.current_state(&scope).await?;
            let listing = backend
                .list_emails(
                    remote,
                    &PageRequest {
                        limit: INITIAL_PAGE,
                        after: None,
                    },
                )
                .await?;
            report.full = true;
            report.stored = listing.emails.len();
            store_summaries(backend, store, account, known, &listing.emails, &started).await?;
            read.extend(listing.emails.iter().map(|e| e.id.clone()));
            let oldest = listing.emails.iter().filter_map(|e| e.received_at).min();
            store.set_mailbox_listing(local, oldest, listing.next.is_none())?;
            store.set_mailbox_backfill(local, None, listing.next.is_none())?;
            store.set_mailbox_sync_state(local, Some(&state.0))?;
            return Ok(report);
        }
    };
    let stored: HashSet<RemoteEmailId> = store.remote_ids_in_mailbox(local)?.into_iter().collect();
    // With a scan, "updated" is every email present, or the newest of them,
    // so only the stored ones are fetched again; the header backfill fetches
    // the others (D49). Precise tracking
    // lists real changes: an updated email the store does not hold may be
    // one that lost `\Deleted` after it was removed here, so it is fetched.
    let windowed = backend.capabilities().change_tracking == ChangeTracking::Scan;
    let mut wanted: Vec<RemoteEmailId> = changes.created.clone();
    let mut seen: HashSet<&RemoteEmailId> = changes.created.iter().collect();
    for id in &changes.updated {
        if (!windowed || stored.contains(id)) && seen.insert(id) {
            wanted.push(id.clone());
        }
    }
    let created: HashSet<&RemoteEmailId> = changes.created.iter().collect();
    for chunk in wanted.chunks(GET_BATCH) {
        let asked = ServerRead::begin(store)?;
        let summaries = backend.get_emails(chunk).await?;
        report.stored += summaries.len();
        store_summaries(backend, store, account, known, &summaries, &asked).await?;
        read.extend(chunk.iter().cloned());
        // Kept for rules that run on arrival (D82); the caller uses them
        // for the Inbox only, and they are few: new mail since the last
        // sync.
        report.arrived.extend(
            summaries
                .into_iter()
                .filter(|s| created.contains(&s.id) && s.mailboxes.contains(remote)),
        );
    }
    let gone: Vec<RemoteEmailId> = match changes.removed {
        Removed::Listed(gone) => gone,
        Removed::AllExcept(present) => {
            let mut keep: HashSet<RemoteEmailId> = present.into_iter().collect();
            keep.extend(changes.created);
            // An email moved here by a change still in the queue, or sent
            // since this mailbox was asked for, keeps the server id of its
            // old mailbox until a sync reads the new one.
            let changing = store.emails_with_changes(account, started.mark())?;
            // One already moved may be listed here under its new id as well,
            // or it was deleted elsewhere, and this folder may not change
            // again: each sync asks for the old id until its change is
            // settled, and removes it then if it is gone.
            let spared: Vec<RemoteEmailId> = changing
                .iter()
                .filter(|id| stored.contains(id) && !keep.contains(id))
                .cloned()
                .collect();
            store.read_emails_again(account, &spared, started.mark())?;
            keep.extend(changing);
            stored.into_iter().filter(|id| !keep.contains(id)).collect()
        }
    };
    report.count_removed(gone.len(), store.remove_emails(account, &gone)?);
    store.set_mailbox_sync_state(local, Some(&changes.new_state.0))?;
    Ok(report)
}

/// Lists the newest emails of every mailbox. The state is taken first, so
/// changes made during the listing are picked up by the next sync.
async fn initial_sync<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    mailboxes: &[RemoteMailbox],
    known: &mut HashSet<RemoteMailboxId>,
) -> Result<SyncReport, SyncError> {
    let state = backend.current_state(&SyncScope::Account).await?;
    let page = PageRequest {
        limit: INITIAL_PAGE,
        after: None,
    };
    let mut report = SyncReport {
        full: true,
        ..SyncReport::default()
    };
    for mailbox in mailboxes.iter().filter(|m| m.can_hold_emails) {
        let asked = ServerRead::begin(store)?;
        let listing = backend.list_emails(&mailbox.id, &page).await?;
        report.stored += listing.emails.len();
        store_summaries(backend, store, account, known, &listing.emails, &asked).await?;
        if let Some(local) = local_mailbox(store, account, &mailbox.id)? {
            let oldest = listing.emails.iter().filter_map(|e| e.received_at).min();
            store.set_mailbox_listing(local, oldest, listing.next.is_none())?;
            // A mailbox that fit in the first page needs no backfill (D49).
            store.set_mailbox_backfill(local, None, listing.next.is_none())?;
        }
    }
    store.set_mail_state(account, Some(&state.0))?;
    backfill_threads(backend, store, account).await;
    Ok(report)
}

/// Most emails whose conversation id is fetched by one sync.
const BACKFILL_LIMIT: u32 = 1000;

/// Fetches summaries again for stored emails that have no conversation id,
/// which are the ones stored before schema version 5, so that they join
/// their conversations. Best effort: a failure leaves the emails as they
/// are and the next sync tries again. An email the server no longer has is
/// asked for again until the next sync removes it.
async fn backfill_threads<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) {
    if !backend.capabilities().server_threads {
        return;
    }
    let Ok(missing) = store.emails_without_thread(account, BACKFILL_LIMIT) else {
        return;
    };
    for chunk in missing.chunks(GET_BATCH) {
        let Ok(asked) = ServerRead::begin(store) else {
            return;
        };
        let Ok(summaries) = backend.get_emails(chunk).await else {
            return;
        };
        let stored = store.store_server_emails(account, &summaries, asked.mark());
        if stored.is_err() {
            return;
        }
    }
}

fn local_mailbox<S: Store>(
    store: &S,
    account: AccountId,
    remote: &RemoteMailboxId,
) -> Result<Option<MailboxId>, StoreError> {
    Ok(store
        .mailboxes(account)?
        .into_iter()
        .find(|m| &m.remote_id == remote)
        .map(|m| m.id))
}

/// Stores the next older page of a mailbox: up to [`INITIAL_PAGE`] emails
/// received at or before the oldest one listed so far. Returns the number
/// stored and whether the mailbox is now listed to the end.
///
/// # Errors
///
/// Fails if the mailbox is unknown, the backend cannot list by date, or the
/// backend or store fails.
pub async fn load_older<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    mailbox: MailboxId,
) -> Result<(usize, bool), SyncError> {
    if !backend.capabilities().list_by_date {
        return Err(SyncError::Unsupported("listing older messages"));
    }
    let stored = store.mailbox(mailbox)?.ok_or(SyncError::NotFound)?;
    if stored.list_complete {
        return Ok((0, true));
    }
    let account = stored.account;
    let asked = ServerRead::begin(store)?;
    let emails = backend
        .list_before(&stored.remote_id, stored.list_before, INITIAL_PAGE)
        .await?;
    let mut known: HashSet<RemoteMailboxId> = store
        .mailboxes(account)?
        .into_iter()
        .map(|m| m.remote_id)
        .collect();
    store_summaries(backend, store, account, &mut known, &emails, &asked).await?;
    let oldest = emails
        .iter()
        .filter_map(|e| e.received_at)
        .min()
        .or(stored.list_before);
    // The page starts at the oldest time already listed, so it repeats the
    // emails of that second; it is the end when nothing older came back.
    let complete = u32::try_from(emails.len()).unwrap_or(u32::MAX) < INITIAL_PAGE
        || (oldest == stored.list_before && stored.list_before.is_some());
    store.set_mailbox_listing(mailbox, oldest, complete)?;
    Ok((emails.len(), complete))
}

/// Ids asked for per header backfill page (D49); a backend may answer with
/// fewer.
pub const BACKFILL_PAGE: u32 = 500;

/// What one [`backfill_step`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BackfillStep {
    /// One page of `mailbox` was listed; `stored` summaries the store lacked
    /// were stored, and `done` says the mailbox is now listed to the end.
    /// Other mailboxes may remain: call again.
    More {
        mailbox: MailboxId,
        stored: usize,
        done: bool,
    },
    /// Every mailbox of the account is listed to the end.
    Done,
    /// The account has not finished its first sync; there is nothing to
    /// continue from yet.
    Waiting,
}

/// Does one unit of the header backfill of an account (card ux-33, D49):
/// one page of ids of the first incomplete mailbox in
/// [`backfill_order`], the summaries the store lacks, and the mailbox's
/// new place, so that the account's every folder ends up complete. The
/// shell calls it in a loop, one call at a time per account and never
/// during a sync of the account, and paces it; the core keeps no timer
/// (invariant 3).
///
/// Summaries stored here are old mail: nothing here raises a
/// notification, runs a rule or files a muted conversation, and the shell
/// looks for new mail around syncs only. See "Mail sync coverage" in the
/// architecture document.
///
/// # Errors
///
/// [`SyncError::Unsupported`] when the backend cannot list ids (its
/// capability is constant, so the shell need not ask again for this
/// backend); otherwise the backend's or the store's failure, after which
/// the mailbox's place is unchanged and the next call repeats the page.
/// A network failure comes back as a backend error whose kind is
/// `Network`, for the shell to wait on.
pub async fn backfill_step<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    focus: Option<MailboxId>,
) -> Result<BackfillStep, SyncError> {
    if !backend.capabilities().list_ids || backend.downloads_mail() {
        return Err(SyncError::Unsupported("listing ids"));
    }
    let stored = store.account(account)?.ok_or(SyncError::NotFound)?;
    if stored.mail_state.is_none() {
        return Ok(BackfillStep::Waiting);
    }
    let mailboxes = store.mailboxes(account)?;
    // Views are filled through the mailboxes that hold their emails (D81).
    let views: HashSet<RemoteMailboxId> = backend.views().await?.into_iter().collect();
    let Some(target) = backfill_order(&mailboxes, focus).into_iter().find(|id| {
        mailboxes
            .iter()
            .any(|m| m.id == *id && !views.contains(&m.remote_id))
    }) else {
        mirror_views(store, account, &views)?;
        return Ok(BackfillStep::Done);
    };
    let Some(mailbox) = mailboxes.iter().find(|m| m.id == target) else {
        return Ok(BackfillStep::Done);
    };
    let cursor = mailbox.backfill_cursor.clone().map(PageCursor);
    let page = match backend
        .list_ids(&mailbox.remote_id, cursor.as_ref(), BACKFILL_PAGE)
        .await
    {
        Ok(page) => page,
        // A cursor the backend cannot continue (written by another version,
        // or stale): start again at the newest; stored ids are skipped.
        Err(MailError::InvalidReference(_)) if cursor.is_some() => {
            store.set_mailbox_backfill(target, None, false)?;
            return Ok(BackfillStep::More {
                mailbox: target,
                stored: 0,
                done: false,
            });
        }
        Err(e) => return Err(e.into()),
    };
    let missing = store.missing_remote_ids(account, &page.ids)?;
    let mut stored = 0;
    if !missing.is_empty() {
        // A message removed since it was listed is left out by the get.
        let asked = ServerRead::begin(store)?;
        let summaries = backend.get_emails(&missing).await?;
        stored = summaries.len();
        let mut known: HashSet<RemoteMailboxId> =
            mailboxes.iter().map(|m| m.remote_id.clone()).collect();
        store_summaries(backend, store, account, &mut known, &summaries, &asked).await?;
    }
    // Written after the summaries: a crash between the two repeats the
    // page, and storing by server id makes the repeat harmless.
    let done = page.next.is_none();
    store.set_mailbox_backfill(target, page.next.as_ref().map(|c| c.0.as_str()), done)?;
    if done {
        mirror_views(store, account, &views)?;
    }
    Ok(BackfillStep::More {
        mailbox: target,
        stored,
        done,
    })
}

/// Most mailboxes one call of [`backfill_pages`] lists.
pub const PAGES_MAILBOXES: usize = 4;

/// What [`backfill_pages`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PagesStep {
    /// Pages of these mailboxes were listed, in [`backfill_order`], each
    /// with whether it is now listed to the end; `stored` summaries the
    /// store lacked were stored, with `requests` requests.
    More {
        mailboxes: Vec<(MailboxId, bool)>,
        stored: usize,
        requests: u32,
    },
    /// As [`BackfillStep::Done`].
    Done,
    /// As [`BackfillStep::Waiting`].
    Waiting,
}

/// [`backfill_step`] for a backend that [`MailBackend::lists_pages_at_once`]
/// (card perf-08): `waves` rounds of up to `pages` pages each, given to the
/// incomplete mailboxes in [`backfill_order`] (at most [`PAGES_MAILBOXES`]
/// a round, only the first with `first_only`), each as many as it still
/// seems to need by its server total and stored count. A round's
/// summaries are stored in one store call while the next round's requests
/// are in flight, then its mailboxes' new places. A mailbox whose listing
/// failed keeps its place and is not asked again in this call; the call
/// fails only when nothing was listed.
///
/// # Errors
///
/// As [`backfill_step`].
pub async fn backfill_pages<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    focus: Option<MailboxId>,
    pages: u32,
    waves: u32,
    first_only: bool,
) -> Result<PagesStep, SyncError> {
    if !backend.capabilities().list_ids || backend.downloads_mail() {
        return Err(SyncError::Unsupported("listing ids"));
    }
    let stored = store.account(account)?.ok_or(SyncError::NotFound)?;
    if stored.mail_state.is_none() {
        return Ok(PagesStep::Waiting);
    }
    let mailboxes = store.mailboxes(account)?;
    let views: HashSet<RemoteMailboxId> = backend.views().await?.into_iter().collect();
    let order: Vec<&Mailbox> = backfill_order(&mailboxes, focus)
        .into_iter()
        .filter_map(|id| mailboxes.iter().find(|m| m.id == id))
        .filter(|m| !views.contains(&m.remote_id))
        .collect();
    if order.is_empty() {
        mirror_views(store, account, &views)?;
        return Ok(PagesStep::Done);
    }
    let counts: HashMap<MailboxId, u32> =
        store.mailbox_stored_counts(account)?.into_iter().collect();
    let threads = backend.capabilities().server_threads;
    let mut known: HashSet<RemoteMailboxId> =
        mailboxes.iter().map(|m| m.remote_id.clone()).collect();
    // Where each mailbox stands in this call: its cursor, whether it is
    // done or failed, and the ids listed so far.
    let mut state: HashMap<MailboxId, Place> = order
        .iter()
        .map(|m| {
            (
                m.id,
                Place {
                    cursor: m.backfill_cursor.clone(),
                    done: false,
                    failed: false,
                    listed: counts.get(&m.id).copied().unwrap_or(0),
                },
            )
        })
        .collect();
    let mut touched: Vec<(MailboxId, bool)> = Vec::new();
    let mut seen: HashSet<RemoteEmailId> = HashSet::new();
    let mut requests: u32 = 0;
    let mut stored_count = 0;
    let mut failure: Option<MailError> = None;
    let mut pending: Option<Wave<'_, S>> = None;
    for _ in 0..waves.max(1) {
        let targets = plan(&order, &state, pages.max(1), first_only);
        if targets.is_empty() {
            break;
        }
        let asks: Vec<PageAsk> = targets.iter().map(|(_, a)| a.clone()).collect();
        let asked = ServerRead::begin(store)?;
        let fetch = backend.list_pages(&asks, BACKFILL_PAGE);
        // The previous round is stored while this one's requests run,
        // unless storing it needs a request of its own.
        let listed = match pending.take() {
            Some(wave) => {
                let (listed, written) = crate::join::join2(fetch, async {
                    write_wave(store, account, &known, threads, &wave).map(|ok| (ok, wave))
                })
                .await;
                let (ok, wave) = written?;
                if !ok {
                    store_summaries(
                        backend,
                        store,
                        account,
                        &mut known,
                        &wave.summaries,
                        &wave.asked,
                    )
                    .await?;
                    finish_wave(store, &wave)?;
                }
                stored_count += wave.summaries.len();
                listed
            }
            None => fetch.await,
        };
        requests = requests.saturating_add(listed.requests);
        let mut wave = Wave {
            asked,
            summaries: Vec::new(),
            places: Vec::new(),
        };
        for ((target, ask), result) in targets.iter().zip(listed.mailboxes) {
            let place = state.entry(*target).or_default();
            let got = match result {
                Ok(got) => got,
                // As in `backfill_step`: start again at the newest.
                Err(MailError::InvalidReference(_)) if ask.cursor.is_some() => {
                    place.cursor = None;
                    place.failed = true;
                    wave.places.push((*target, None, false));
                    continue;
                }
                Err(e) => {
                    place.failed = true;
                    failure.get_or_insert(e);
                    continue;
                }
            };
            let Some(last) = got.last() else {
                place.failed = true;
                continue;
            };
            let next = last.page.next.clone().map(|c| c.0);
            for page in &got {
                place.listed = place
                    .listed
                    .saturating_add(u32::try_from(page.page.ids.len()).unwrap_or(u32::MAX));
                let missing: HashSet<RemoteEmailId> = store
                    .missing_remote_ids(account, &page.page.ids)?
                    .into_iter()
                    .filter(|id| !seen.contains(id))
                    .collect();
                if missing.is_empty() {
                    continue;
                }
                match &page.summaries {
                    Some(sums) => wave
                        .summaries
                        .extend(sums.iter().filter(|e| missing.contains(&e.id)).cloned()),
                    None => {
                        let ids: Vec<RemoteEmailId> = page
                            .page
                            .ids
                            .iter()
                            .filter(|id| missing.contains(*id))
                            .cloned()
                            .collect();
                        requests = requests.saturating_add(1);
                        wave.summaries.extend(backend.get_emails(&ids).await?);
                    }
                }
                seen.extend(missing);
            }
            place.done = next.is_none();
            place.cursor.clone_from(&next);
            wave.places.push((*target, next, place.done));
        }
        for (id, _, done) in &wave.places {
            match touched.iter_mut().find(|(t, _)| t == id) {
                Some(t) => t.1 |= *done,
                None => touched.push((*id, *done)),
            }
        }
        pending = Some(wave);
    }
    if let Some(wave) = pending {
        if !write_wave(store, account, &known, threads, &wave)? {
            store_summaries(
                backend,
                store,
                account,
                &mut known,
                &wave.summaries,
                &wave.asked,
            )
            .await?;
            finish_wave(store, &wave)?;
        }
        stored_count += wave.summaries.len();
    }
    if touched.is_empty() {
        return Err(failure
            .unwrap_or_else(|| MailError::Protocol("no page was listed".into()))
            .into());
    }
    if touched.iter().any(|(_, done)| *done) {
        mirror_views(store, account, &views)?;
    }
    Ok(PagesStep::More {
        mailboxes: touched,
        stored: stored_count,
        requests,
    })
}

/// Where a mailbox stands during [`backfill_pages`].
#[derive(Debug, Default)]
struct Place {
    cursor: Option<String>,
    done: bool,
    failed: bool,
    /// Ids stored or listed so far, to guess the pages still needed.
    listed: u32,
}

/// One round of [`backfill_pages`]: the summaries the store lacked, then
/// each mailbox's new place.
struct Wave<'a, S: Store> {
    /// Begun before the round's first request.
    asked: ServerRead<'a, S>,
    summaries: Vec<EmailSummary>,
    places: Vec<(MailboxId, Option<String>, bool)>,
}

/// The pages of the next round: in `order`, the mailboxes not done and not
/// failed, each as many pages as it seems to need, `pages` in all.
fn plan(
    order: &[&Mailbox],
    state: &HashMap<MailboxId, Place>,
    pages: u32,
    first_only: bool,
) -> Vec<(MailboxId, PageAsk)> {
    let mut left = pages;
    let mut targets = Vec::new();
    for m in order {
        let Some(place) = state.get(&m.id) else {
            continue;
        };
        if place.done || place.failed {
            if first_only {
                break;
            }
            continue;
        }
        if left == 0 || targets.len() == PAGES_MAILBOXES {
            break;
        }
        let needed = m.total.map_or(1, |total| {
            total
                .saturating_sub(place.listed)
                .div_ceil(BACKFILL_PAGE)
                .max(1)
        });
        let n = needed.min(left);
        left -= n;
        targets.push((
            m.id,
            PageAsk {
                mailbox: m.remote_id.clone(),
                cursor: place.cursor.clone().map(PageCursor),
                pages: n,
            },
        ));
        if first_only {
            break;
        }
    }
    targets
}

/// Stores a round of [`backfill_pages`] without a request: `false`, with
/// nothing written, when its summaries name a mailbox not in `known` or
/// hold templates, which [`store_summaries`] must sort out.
fn write_wave<S: Store>(
    store: &S,
    account: AccountId,
    known: &HashSet<RemoteMailboxId>,
    server_threads: bool,
    wave: &Wave<'_, S>,
) -> Result<bool, SyncError> {
    let plain = wave
        .summaries
        .iter()
        .all(|e| !is_template(e) && e.mailboxes.iter().all(|m| known.contains(m)));
    if !plain {
        return Ok(false);
    }
    if !wave.summaries.is_empty() {
        store.store_server_emails(account, &wave.summaries, wave.asked.mark())?;
        if !server_threads {
            crate::thread::thread_pending(store, account)?;
        }
    }
    finish_wave(store, wave)?;
    Ok(true)
}

/// Records the mailboxes' new places, after the round's summaries were
/// stored, as in [`backfill_step`].
fn finish_wave<S: Store>(store: &S, wave: &Wave<'_, S>) -> Result<(), SyncError> {
    for (id, cursor, done) in &wave.places {
        store.set_mailbox_backfill(*id, cursor.as_deref(), *done)?;
    }
    Ok(())
}

/// The account's mailboxes whose header backfill is not done, in the order
/// the backfill takes them (D49): `focus` (the folder the user has open)
/// first, then the Inbox, Sent, Drafts, Archive, the user's folders in
/// tree order, Junk and Deleted Items. Folders created here and not yet on
/// the server are left out.
#[must_use]
pub fn backfill_order(mailboxes: &[Mailbox], focus: Option<MailboxId>) -> Vec<MailboxId> {
    let rank = |m: &Mailbox| match m.role {
        Some(MailboxRole::Inbox) => 0,
        Some(MailboxRole::Sent) => 1,
        Some(MailboxRole::Drafts) => 2,
        Some(MailboxRole::Archive) => 3,
        None | Some(MailboxRole::Snoozed) => 4,
        Some(MailboxRole::Junk) => 5,
        Some(MailboxRole::Trash) => 6,
    };
    // The names from the top of the tree down, compared without case.
    let path = |m: &Mailbox| {
        let mut names = vec![m.name.to_lowercase()];
        let mut parent = m.parent.clone();
        let mut depth = 0;
        while let Some(id) = parent {
            let Some(up) = mailboxes.iter().find(|p| p.remote_id == id) else {
                break;
            };
            names.push(up.name.to_lowercase());
            parent = up.parent.clone();
            depth += 1;
            // A loop in a server's answer must not hang the backfill.
            if depth > mailboxes.len() {
                break;
            }
        }
        names.reverse();
        names
    };
    let mut open: Vec<&Mailbox> = mailboxes
        .iter()
        .filter(|m| !m.backfill_done && !m.remote_id.0.starts_with("local:"))
        .collect();
    open.sort_by_cached_key(|m| (Some(m.id) != focus, rank(m), path(m), m.id));
    open.into_iter().map(|m| m.id).collect()
}

/// Stores summaries the server answered to `asked`, with the user's changes
/// applied. If one names a mailbox created on the server after the
/// mailbox list was fetched, the list is fetched again first; otherwise the
/// membership would be dropped and, once the state moves past the change,
/// the email would stay out of every mailbox (invariant 6).
pub(crate) async fn store_summaries<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    known: &mut HashSet<RemoteMailboxId>,
    summaries: &[EmailSummary],
    asked: &ServerRead<'_, S>,
) -> Result<(), SyncError> {
    let mut hidden: HashSet<RemoteMailboxId> = HashSet::new();
    if summaries
        .iter()
        .filter(|e| !is_template(e))
        .flat_map(|e| &e.mailboxes)
        .any(|m| !known.contains(m))
    {
        let all = refresh_mailboxes(backend, store, account).await?;
        hidden = all
            .iter()
            .filter(|m| crate::templates::is_folder(m))
            .map(|m| m.id.clone())
            .collect();
        *known = visible_mailboxes(all).into_iter().map(|m| m.id).collect();
        known.extend(hidden.iter().cloned());
    }
    let shown: Vec<EmailSummary>;
    let summaries = if summaries.iter().any(|e| {
        is_template(e)
            || (!e.mailboxes.is_empty() && e.mailboxes.iter().all(|m| hidden.contains(m)))
    }) {
        shown = summaries
            .iter()
            .filter(|e| {
                !is_template(e)
                    && (e.mailboxes.is_empty() || !e.mailboxes.iter().all(|m| hidden.contains(m)))
            })
            .cloned()
            .collect();
        &shown[..]
    } else {
        summaries
    };
    store.store_server_emails(account, summaries, asked.mark())?;
    if !backend.capabilities().server_threads {
        crate::thread::thread_pending(store, account)?;
    }
    Ok(())
}

/// Templates and quick text (card ux-57) are mail on the server but not mail
/// for the user: they are read by `templates::sync` alone.
fn is_template(email: &EmailSummary) -> bool {
    email
        .keywords
        .iter()
        .any(|k| k.as_str() == crate::templates::KEYWORD)
}

/// The mailboxes the user sees: without the folder that holds templates
/// and quick text.
pub(crate) fn visible_mailboxes(all: Vec<RemoteMailbox>) -> Vec<RemoteMailbox> {
    all.into_iter()
        .filter(|m| !crate::templates::is_folder(m))
        .collect()
}

/// Returns an email's raw message, from the store or, on first open, from
/// the server; a fetched message is stored as fetched at `now` (Unix
/// seconds), with its search text.
///
/// # Errors
///
/// Fails if the email is unknown, or the backend or store fails.
pub async fn raw_message<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    email: EmailId,
    now: i64,
) -> Result<Vec<u8>, SyncError> {
    if let Some(raw) = store.raw_body(email)? {
        return Ok(raw);
    }
    let locator = store.email_locator(email)?.ok_or(SyncError::NotFound)?;
    let raw = backend.fetch_raw(&locator.remote_id).await?;
    store_body(store, email, &raw, now)?;
    Ok(raw)
}

/// Stores a fetched raw message with its search text.
pub(crate) fn store_body<S: Store>(
    store: &S,
    email: EmailId,
    raw: &[u8],
    now: i64,
) -> Result<(), StoreError> {
    store.set_raw_body(email, raw, now)?;
    store.set_body_text(email, &crate::message::search_text(raw))
}

/// Reads the account's mailbox quota and stores it (card p4-15): the shell
/// calls this after a sync. A server without quota support removes the
/// stored one, one that sets no limit stores that (D77); a failed read keeps what is stored, since a quota is advice and a
/// sync that just succeeded is the better report on the connection.
///
/// # Errors
///
/// Fails if the store fails.
pub async fn refresh_quota<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<(), StoreError> {
    if let Ok(quota) = backend.quota().await {
        store.set_quota(account, quota)?;
    }
    Ok(())
}
