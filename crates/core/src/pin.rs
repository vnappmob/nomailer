//! Pinned mail (card ux-56, D61).
//!
//! A pinned message carries the keyword `pin:top` and is listed before the
//! other messages of every folder it is in, in the folder's own order (the
//! stores' list queries do this). No IMAP or JMAP keyword for pinning is
//! registered (checked 2026-11-28), so, as with categories and follow-up
//! dates (D43), the keyword is nomailer's own, outside the `$` namespace
//! that registered keywords use. It syncs over JMAP and IMAP like any
//! keyword; other clients ignore it. A conversation is pinned while any of
//! its messages in the folder is. Every change goes through the queue
//! (invariant 2).

use std::collections::BTreeSet;

use crate::backend::mail::Keyword;
use crate::model::{EmailId, MailboxId};
use crate::queue::{self, QueueError};
use crate::shell::{Clock, Store};

/// The keyword of a pinned message.
pub const PINNED: &str = "pin:top";

/// Whether keywords mark a message pinned.
#[must_use]
pub fn is_pinned(keywords: &BTreeSet<Keyword>) -> bool {
    keywords.contains(&Keyword::new(PINNED))
}

/// Pins (`on`) or unpins one email. Returns whether anything changed.
///
/// # Errors
///
/// Fails if the email does not exist or the store fails.
pub fn set<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    on: bool,
) -> Result<bool, QueueError> {
    let item = store.email(email)?.ok_or(QueueError::NotFound)?;
    if is_pinned(&item.keywords) == on {
        return Ok(false);
    }
    queue::set_keyword(store, clock, email, PINNED, on)?;
    Ok(true)
}

/// Pins or unpins the conversation of `email` in `mailbox`. Pinning marks
/// the newest of its emails in the folder, which is enough to list the
/// conversation first; unpinning removes the mark from every one of its
/// emails in the folder. Returns how many emails changed.
///
/// # Errors
///
/// Fails if the email or folder does not exist, no email of the
/// conversation is in the folder, or the store fails.
pub fn set_conversation<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    mailbox: MailboxId,
    on: bool,
) -> Result<usize, QueueError> {
    let ids = queue::conversation_in(store, email, mailbox)?;
    if on {
        // `conversation_in` is oldest first.
        if ids.iter().any(|id| {
            store
                .email(*id)
                .ok()
                .flatten()
                .is_some_and(|i| is_pinned(&i.keywords))
        }) {
            return Ok(0);
        }
        let newest = *ids.last().ok_or(QueueError::NotFound)?;
        return Ok(usize::from(set(store, clock, newest, true)?));
    }
    let mut changed = 0;
    for id in ids {
        changed += usize::from(set(store, clock, id, false)?);
    }
    Ok(changed)
}
