//! Changing an account's settings in place (card ux-41, D51): whether new
//! connection settings reach the mailbox the store already mirrors.
//!
//! See "Same mailbox or moved" under "Changing an account's settings" in the
//! architecture document. Everything here reads the store and the backend
//! only; nothing is written to either. The check branches on the backend's
//! capabilities, never on its protocol (invariant 5).

use crate::backend::mail::{EmailChange, MailBackend, MailboxRole, RemoteEmailId, RemoteMailboxId};
use crate::backend::pim::PimKind;
use crate::model::{
    AccountId, DraftId, Mailbox, MailboxId, OperationId, OperationKind, OperationState,
    SampleEmail, on_computer,
};
use crate::pim::{ObjectId, PimStore};
use crate::shell::persistence::StoreError;
use crate::shell::{Clock, Store};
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
    // Local mail is only on this computer: no server can hold its ids.
    let mailboxes: Vec<Mailbox> = store
        .mailboxes(account)?
        .into_iter()
        .filter(|m| !m.local)
        .collect();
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

// ---- Rebuilding a moved mailbox (slice 3) ----

/// The text a change that was not made on the new server ends with; the
/// notice of refused changes shows it, and Retry is refused for it (the old
/// server ids could name another message on the new server).
pub const NOT_MADE: &str = "The mailbox moved to another server, so this change was not made.";

/// The text of a send whose outcome on the old server is unknown.
pub const MAY_HAVE_BEEN_SENT: &str =
    "May have been sent by the old server. Check Sent Items before sending it again.";

/// The text of a send the old server holds and that could not be cancelled
/// there.
pub const OLD_SERVER_MAY_SEND: &str = "The old server may still send this message at its time. \
     Send it again from here, or discard it.";

/// A keyword change held through a rebuild, applied by `Message-ID` once
/// the message is on the new server (D51, "Pending changes").
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HeldChange {
    /// The store's id; 0 for one not stored yet.
    pub id: i64,
    pub message_id: String,
    pub keyword: String,
    pub set: bool,
    /// Milliseconds since the Unix epoch.
    pub held_at: i64,
    /// The message never appeared on the new server; kept until the user
    /// dismisses it.
    pub dropped: bool,
}

/// What a rebuild keeps and rewrites, worked out from the queue by
/// [`sort_queue`] and applied by [`Store::rebuild_account`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RebuildPlan {
    /// Milliseconds since the Unix epoch.
    pub now: i64,
    /// The old backend downloads mail: its folders and messages are the
    /// only copy and become local folders under "On this computer".
    pub keep_downloaded: bool,
    /// Keyword changes held by `Message-ID`.
    pub held: Vec<HeldChange>,
    /// Operations removed without a trace: held keyword changes, signature
    /// saves (queued again when the identity with the same address is
    /// listed), saves of held new objects (queued again once placed),
    /// cancels of held sends, discards of old server copies, and changes to
    /// calendars and contacts that were on the old server.
    pub dropped: Vec<OperationId>,
    /// Operations that end as refused with the given text.
    pub refused: Vec<(OperationId, &'static str)>,
    /// Folders waiting to be created that are kept (by name, at the top).
    pub kept_folders: Vec<RemoteMailboxId>,
    /// New events and cards held for the new server, with their `notify`.
    pub held_objects: Vec<(ObjectId, bool)>,
    /// Drafts the old server still holds for a later send: back in the
    /// Outbox as a refused send with [`OLD_SERVER_MAY_SEND`].
    pub held_sends: Vec<DraftId>,
    /// The new connection settings, saved in the same transaction (D51,
    /// "Saving", step 2).
    pub connection: Option<NewConnection>,
}

/// Connection settings saved with a rebuild; see [`Store::change_connection`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewConnection {
    pub session_url: String,
    pub username: String,
    /// A new password waits in the secret store's staging item.
    pub pending_secret: bool,
}

/// The pending changes as the confirmation shows them (D51,
/// "Confirmation"): one line each, for the user only, never logged.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SortedQueue {
    /// Kept and sent to the new server.
    pub kept: Vec<String>,
    /// Held and made again once the message is on the new server.
    pub held: Vec<String>,
    /// Not made on the new server.
    pub not_made: Vec<String>,
    /// Sends the old server holds for a later time.
    pub held_sends: u32,
    /// Sends whose outcome on the old server is unknown.
    pub unconfirmed_sends: u32,
}

fn quoted(text: Option<&str>) -> String {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        Some(t) => format!(" '{t}'"),
        None => String::new(),
    }
}

/// Sorts the account's pending changes for a switch to a moved mailbox
/// (D51, "Pending changes"): kept, held by `Message-ID`, or not made.
/// Reads only. `keep_downloaded` is whether the old backend downloads mail.
///
/// # Errors
///
/// Fails if the store does.
#[allow(clippy::too_many_lines)]
pub fn sort_queue<S: Store + PimStore>(
    store: &S,
    account: AccountId,
    keep_downloaded: bool,
    now: i64,
) -> Result<(RebuildPlan, SortedQueue), StoreError> {
    let mut plan = RebuildPlan {
        now,
        keep_downloaded,
        ..RebuildPlan::default()
    };
    let mut lines = SortedQueue::default();
    let folders = store.mailboxes(account)?;
    let trash = folders
        .iter()
        .find(|m| m.role == Some(MailboxRole::Trash))
        .map(|m| m.remote_id.clone());
    let folder_name = |id: &RemoteMailboxId| {
        folders
            .iter()
            .find(|m| &m.remote_id == id)
            .map(|m| m.name.clone())
    };
    let identities = store.identities(account)?;
    let operations = store.operations(account)?;
    let changed_emails: Vec<RemoteEmailId> = operations
        .iter()
        .filter_map(|o| match &o.kind {
            OperationKind::ChangeEmail { email, .. } => Some(email.clone()),
            _ => None,
        })
        .collect();
    let samples = store.samples_by_remote(account, &changed_emails)?;
    let subjects = store.emails_by_remote(account, &changed_emails)?;
    let subject_of = |id: &RemoteEmailId| {
        let local = store.email_by_remote(account, id).ok().flatten()?;
        subjects
            .iter()
            .find(|e| e.id == local)
            .and_then(|e| e.subject.clone())
    };
    let draft_subject = |d: DraftId| {
        store
            .draft(d)
            .ok()
            .flatten()
            .map(|d| d.content.subject)
            .unwrap_or_default()
    };
    for op in &operations {
        if op.state == OperationState::Failed {
            // Already refused. One that names the old server's mail or
            // folders must never be retried against the new server.
            match &op.kind {
                OperationKind::ChangeEmail { email, .. } if !on_computer(&email.0) => {
                    plan.refused.push((op.id, NOT_MADE));
                }
                OperationKind::ChangeMailbox { change }
                    if !change.mailboxes().iter().all(|m| on_computer(&m.0)) =>
                {
                    plan.refused.push((op.id, NOT_MADE));
                }
                OperationKind::CreateMailbox { .. }
                | OperationKind::SaveTemplate(_)
                | OperationKind::DeleteTemplate { .. }
                | OperationKind::DiscardDraft { .. }
                | OperationKind::CancelScheduled(_)
                | OperationKind::SaveObject { .. }
                | OperationKind::SaveCollection(_)
                | OperationKind::CreateCollection { .. }
                | OperationKind::DestroyObject { .. } => plan.dropped.push(op.id),
                _ => {}
            }
            continue;
        }
        match &op.kind {
            OperationKind::SaveDraft(d) => {
                lines
                    .kept
                    .push(format!("Save draft{}", quoted(Some(&draft_subject(*d)))));
            }
            OperationKind::Send(d) => {
                let unconfirmed = store.draft(*d)?.is_some_and(|d| d.unconfirmed);
                if unconfirmed {
                    plan.refused.push((op.id, MAY_HAVE_BEEN_SENT));
                    lines.unconfirmed_sends += 1;
                } else {
                    lines
                        .kept
                        .push(format!("Send{}", quoted(Some(&draft_subject(*d)))));
                }
            }
            // The held send is handled with its draft below.
            OperationKind::CancelScheduled(_) | OperationKind::DiscardDraft { .. } => {
                plan.dropped.push(op.id);
            }
            // The old backend downloads mail: its changes were made in the
            // store, which keeps the mail as local folders; there is nothing
            // to make on a server.
            OperationKind::ChangeEmail { .. } | OperationKind::ChangeMailbox { .. }
                if keep_downloaded =>
            {
                plan.dropped.push(op.id);
            }
            OperationKind::ChangeEmail { email, change } => {
                let action = crate::queue::action(change, trash.as_ref());
                let subject = subject_of(email);
                if on_computer(&email.0) {
                    lines
                        .kept
                        .push(format!("{action}{}", quoted(subject.as_deref())));
                    continue;
                }
                let message_id = samples
                    .iter()
                    .find(|s| &s.id == email)
                    .and_then(|s| s.message_id.clone());
                match (change, message_id) {
                    (EmailChange::Keyword { keyword, set }, Some(message_id)) => {
                        plan.held.push(HeldChange {
                            id: 0,
                            message_id,
                            keyword: keyword.as_str().to_owned(),
                            set: *set,
                            held_at: now,
                            dropped: false,
                        });
                        plan.dropped.push(op.id);
                        lines
                            .held
                            .push(format!("{action}{}", quoted(subject.as_deref())));
                    }
                    (EmailChange::Mailboxes { add, .. }, _) if Some(add) != trash.as_ref() => {
                        plan.refused.push((op.id, NOT_MADE));
                        let to = folder_name(add)
                            .map(|n| format!(" to {n}"))
                            .unwrap_or_default();
                        lines
                            .not_made
                            .push(format!("{action}{}{to}", quoted(subject.as_deref())));
                    }
                    _ => {
                        plan.refused.push((op.id, NOT_MADE));
                        lines
                            .not_made
                            .push(format!("{action}{}", quoted(subject.as_deref())));
                    }
                }
            }
            OperationKind::ChangeMailbox { change } => {
                let names: Vec<String> = change
                    .mailboxes()
                    .iter()
                    .filter_map(|m| folder_name(m))
                    .collect();
                let line = format!("Change folder{}", quoted(names.first().map(String::as_str)));
                if change.mailboxes().iter().all(|m| on_computer(&m.0)) {
                    lines.kept.push(line);
                } else {
                    plan.refused.push((op.id, NOT_MADE));
                    lines.not_made.push(line);
                }
            }
            OperationKind::CreateMailbox { temp, name, parent } => {
                let line = format!("Create folder{}", quoted(Some(name)));
                // A folder under a server folder of the old server has no
                // place on the new one.
                let parent_kept = parent
                    .as_ref()
                    .is_none_or(|p| plan.kept_folders.contains(p));
                if parent_kept {
                    plan.kept_folders.push(temp.clone());
                    lines.kept.push(line);
                } else {
                    // The notice of refused changes lists email and folder
                    // changes only; a creation is dropped with its
                    // placeholder and named in the confirmation.
                    plan.dropped.push(op.id);
                    lines.not_made.push(line);
                }
            }
            // Every template is saved again on the new server by `rebuild`;
            // a removal concerns the old server's copy.
            OperationKind::SaveTemplate(_) | OperationKind::DeleteTemplate { .. } => {
                plan.dropped.push(op.id);
            }
            OperationKind::SetAutoReplies(_) => lines.kept.push("Automatic replies".into()),
            OperationKind::SetRules { .. } => lines.kept.push("Rules".into()),
            OperationKind::SetSignature { identity, .. } => {
                // Saved again on the identity with the same address when
                // the held signature differs from the new server's.
                plan.dropped.push(op.id);
                let address = identities
                    .iter()
                    .find(|i| i.id == *identity)
                    .map(|i| i.email.clone());
                lines.kept.push(format!(
                    "Signature{}",
                    address.map(|a| format!(" for {a}")).unwrap_or_default()
                ));
            }
            OperationKind::SendReport(_) => lines.kept.push("Read receipt".into()),
            OperationKind::SaveObject { object, notify } => {
                plan.dropped.push(op.id);
                let stored = store.object(*object)?;
                let title = stored.as_ref().and_then(object_title);
                let kind = stored.as_ref().map_or(PimKind::Calendar, |o| o.kind);
                let noun = match kind {
                    PimKind::Calendar => "event",
                    PimKind::Contacts => "contact",
                };
                match stored {
                    Some(o) if o.remote_id.is_none() && !o.deleted => {
                        if !plan.held_objects.iter().any(|(id, _)| id == object) {
                            plan.held_objects.push((*object, *notify));
                        }
                        lines
                            .kept
                            .push(format!("New {noun}{}", quoted(title.as_deref())));
                    }
                    _ => lines
                        .not_made
                        .push(format!("Change {noun}{}", quoted(title.as_deref()))),
                }
            }
            OperationKind::SaveCollection(_) => {
                plan.dropped.push(op.id);
                lines.not_made.push("Calendar colour".into());
            }
            OperationKind::CreateCollection { kind, name, .. } => {
                plan.dropped.push(op.id);
                let noun = match kind {
                    PimKind::Calendar => "New calendar",
                    PimKind::Contacts => "New address book",
                };
                lines
                    .not_made
                    .push(format!("{noun}{}", quoted(Some(name.as_str()))));
            }
            OperationKind::DestroyObject { kind, .. } => {
                plan.dropped.push(op.id);
                lines.not_made.push(
                    match kind {
                        PimKind::Calendar => "Delete event",
                        PimKind::Contacts => "Delete contact",
                    }
                    .into(),
                );
            }
        }
    }
    if !store.templates(account)?.is_empty() {
        lines
            .kept
            .push("Templates and quick text, saved again on the new server".into());
    }
    let now_seconds = now.div_euclid(1000);
    for draft in store.drafts(account)? {
        // One released already was sent; the queue forgets it by itself.
        if draft.held.is_some() && draft.send_at.is_none_or(|t| t > now_seconds) {
            plan.held_sends.push(draft.id);
            lines.held_sends += 1;
        }
    }
    Ok((plan, lines))
}

fn object_title(o: &crate::pim::StoredObject) -> Option<String> {
    let body = o.effective();
    for key in ["title", "fullName"] {
        match body.get(key) {
            Some(serde_json::Value::String(s)) if !s.trim().is_empty() => return Some(s.clone()),
            Some(serde_json::Value::Object(name)) => {
                if let Some(serde_json::Value::String(s)) = name.get("full") {
                    return Some(s.clone());
                }
            }
            _ => {}
        }
    }
    None
}

/// Rebuilds the account for a moved mailbox (D51, "The rebuild"): the
/// store transaction, then the read receipts kept in the queue forget
/// their checkpoint on the old server. The next sync sees a fresh account.
///
/// # Errors
///
/// Fails if the store does; a failure of the transaction changes nothing.
pub fn rebuild<S: Store>(
    store: &S,
    account: AccountId,
    plan: &RebuildPlan,
) -> Result<(), StoreError> {
    store.rebuild_account(account, plan)?;
    // Templates and quick text (card ux-57) are kept on the server: their
    // copies there are the old server's, so each is filed again on the new
    // one, and the next sync, which removes items the server does not list
    // unless a save waits, keeps them.
    for template in store.templates(account)? {
        store.queue_template(
            &crate::templates::Template {
                remote_id: None,
                ..template
            },
            plan.now,
        )?;
    }
    for op in store.operations(account)? {
        if matches!(op.kind, OperationKind::SendReport(_)) {
            store.set_report_checkpoint(op.id, None, false)?;
        }
    }
    Ok(())
}

/// What [`apply_held_changes`] did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeldReport {
    /// Changes made, through the queue.
    pub applied: usize,
    /// Changes dropped: every folder of the new server is complete and the
    /// message is not there.
    pub dropped: usize,
    /// Changes still waiting for their message.
    pub waiting: usize,
}

/// Whether the store holds every server folder of the account to the end
/// (D49 backfill), so a message not found is not on the server.
///
/// # Errors
///
/// Fails if the store does.
pub fn folders_complete<S: Store>(store: &S, account: AccountId) -> Result<bool, StoreError> {
    let Some(stored) = store.account(account)? else {
        return Ok(false);
    };
    if stored.mail_state.is_none() {
        return Ok(false);
    }
    let server: Vec<Mailbox> = store
        .mailboxes(account)?
        .into_iter()
        .filter(|m| !m.local && !m.remote_id.0.starts_with("local:"))
        .collect();
    Ok(!server.is_empty() && server.iter().all(|m| m.backfill_done))
}

/// Makes the held keyword changes whose message the new server now holds,
/// through the queue, and drops those whose message never appeared once
/// every folder is complete (decided under "Slices 3 to 5 as built": the
/// message is looked for in every folder of the account, not only the one
/// that held it on the old server).
///
/// # Errors
///
/// Fails if the store does.
pub fn apply_held_changes<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<HeldReport, StoreError> {
    let held: Vec<HeldChange> = store
        .held_changes(account)?
        .into_iter()
        .filter(|h| !h.dropped)
        .collect();
    let mut report = HeldReport::default();
    if held.is_empty() {
        return Ok(report);
    }
    let complete = folders_complete(store, account)?;
    let mut done = Vec::new();
    let mut dropped = Vec::new();
    for h in &held {
        let emails = store.emails_by_message_id(account, &h.message_id)?;
        if emails.is_empty() {
            if complete {
                dropped.push(h.id);
            } else {
                report.waiting += 1;
            }
            continue;
        }
        for email in emails {
            match crate::queue::set_keyword(store, clock, email, &h.keyword, h.set) {
                Ok(()) | Err(crate::queue::QueueError::NotFound) => {}
                Err(crate::queue::QueueError::Store(e)) => return Err(e),
                // Refused by the folder's rights: the change cannot be made.
                Err(_) => {}
            }
        }
        done.push(h.id);
    }
    report.applied = done.len();
    report.dropped = dropped.len();
    store.remove_held_changes(&done)?;
    store.drop_held_changes(&dropped)?;
    Ok(report)
}
