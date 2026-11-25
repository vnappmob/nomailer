//! Muted conversations (card p4-22, D46).
//!
//! A conversation is muted when its messages carry the keyword `$muted`
//! (RFC 9979). Muting and unmuting queue the keyword on every stored
//! message of the conversation; after each mail sync, [`apply`] files new
//! messages of a muted conversation out of the Inbox: each gets `$muted`
//! and `$seen` and moves to the Archive folder, or is only marked read
//! when the account has none. Everything goes through the operation queue
//! (invariant 2). See "Mute a conversation" in the architecture document.

use std::collections::BTreeSet;

use crate::backend::mail::{Keyword, MailboxRole, RemoteMailboxId};
use crate::model::{AccountId, EmailId};
use crate::queue::{self, QueueError};
use crate::shell::{Clock, Store};

/// The keyword of a muted conversation (RFC 9979).
pub const MUTED: &str = "$muted";

fn muted(keywords: &BTreeSet<Keyword>) -> bool {
    keywords.contains(&Keyword::new(MUTED))
}

/// Mutes (`on`) or unmutes the conversation of `email`: queues `$muted` on
/// every stored message of the conversation that lacks it, or its removal
/// from every message that has it. Returns how many messages changed.
///
/// # Errors
///
/// Fails if the email does not exist or the store fails.
pub fn set<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    on: bool,
) -> Result<usize, QueueError> {
    if store.email(email)?.is_none() {
        return Err(QueueError::NotFound);
    }
    let mut changed = 0;
    for item in store.conversation_of(email)? {
        if muted(&item.keywords) != on {
            queue::set_keyword(store, clock, item.id, MUTED, on)?;
            changed += 1;
        }
    }
    Ok(changed)
}

/// Whether the conversation of `email` is muted: one of its stored
/// messages carries `$muted`.
///
/// # Errors
///
/// Fails if the store fails.
pub fn is_muted<S: Store>(store: &S, email: EmailId) -> Result<bool, QueueError> {
    Ok(store
        .conversation_of(email)?
        .iter()
        .any(|i| muted(&i.keywords)))
}

/// What [`apply`] did.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Applied {
    /// Messages moved to Archive.
    pub archived: usize,
    /// Messages only marked read (no Archive folder).
    pub marked_read: usize,
}

/// Files the new Inbox messages of the account's muted conversations: a
/// message in the Inbox without `$muted` whose conversation has a message
/// with it gets `$muted` and `$seen` and moves to Archive (only `$seen`
/// and `$muted` without an Archive folder). A message that already carries
/// `$muted` is left where it is, so one the user moved back stays.
///
/// # Errors
///
/// Fails if the store fails; a message that cannot be changed is skipped.
pub fn apply<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<Applied, QueueError> {
    let mut applied = Applied::default();
    let mailboxes = store.mailboxes(account)?;
    let Some(inbox) = mailboxes
        .iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
    else {
        return Ok(applied);
    };
    let archive = mailboxes
        .iter()
        .find(|m| m.role == Some(MailboxRole::Archive))
        .map(|m| m.id);
    let marked: Vec<_> = store
        .emails_with_keyword_prefix(account, MUTED)?
        .into_iter()
        .filter(|i| muted(&i.keywords))
        .collect();
    let mut seen: BTreeSet<EmailId> = BTreeSet::new();
    for anchor in marked {
        if seen.contains(&anchor.id) {
            continue;
        }
        let conversation = store.conversation_of(anchor.id)?;
        seen.extend(conversation.iter().map(|i| i.id));
        // Muting marked every message stored then, so a message without the
        // keyword that is older than the newest marked one is not new mail:
        // the header backfill stored it later (D49), and it stays where the
        // user left it.
        let marked_until = conversation
            .iter()
            .filter(|i| muted(&i.keywords))
            .filter_map(|i| i.received_at)
            .max();
        for item in conversation {
            if muted(&item.keywords) {
                continue;
            }
            if let (Some(at), Some(until)) = (item.received_at, marked_until)
                && at <= until
            {
                continue;
            }
            let places: Vec<RemoteMailboxId> = store.email_mailboxes(item.id)?;
            if !places.contains(&inbox.remote_id) {
                continue;
            }
            let step = || -> Result<bool, QueueError> {
                queue::set_keyword(store, clock, item.id, MUTED, true)?;
                if item.is_unread() {
                    queue::set_keyword(store, clock, item.id, Keyword::SEEN, true)?;
                }
                if let Some(to) = archive {
                    queue::move_email(store, clock, item.id, Some(inbox.id), to)?;
                    return Ok(true);
                }
                Ok(false)
            };
            match step() {
                Ok(true) => applied.archived += 1,
                Ok(false) => applied.marked_read += 1,
                Err(QueueError::Store(e)) => return Err(QueueError::Store(e)),
                Err(_) => {}
            }
        }
    }
    Ok(applied)
}
