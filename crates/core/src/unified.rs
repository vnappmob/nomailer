//! Unified views across accounts (card ux-38, D50).
//!
//! The message rows of a view come from [`Store::emails_in_view`]. The
//! conversation rows of All Inboxes are merged here from each Inbox's own
//! conversation page: conversation ids are per account, so a conversation
//! never spans accounts, and each Inbox's grouping stays the store's.

use std::cmp::Reverse;

use crate::backend::mail::MailboxRole;
use crate::model::{AccountId, ReadFilter, ViewConversation};
use crate::shell::Store;
use crate::shell::persistence::StoreError;

/// A page of All Inboxes over `accounts` as conversations, newest first:
/// the conversations of every folder with the Inbox role in those
/// accounts, merged by the date of each one's newest email (an undated
/// email is older than any dated one), ties broken by local id.
///
/// `read` limits the conversations by read state, as in
/// [`Store::conversations_by_read`].
///
/// Each Inbox is read up to the page's end, so the cost follows the page
/// and the number of accounts, not the size of the folders.
///
/// # Errors
///
/// Fails when the store cannot be read.
pub fn conversations_in_all_inboxes<S: Store>(
    store: &S,
    accounts: &[AccountId],
    read: ReadFilter,
    offset: u32,
    limit: u32,
) -> Result<Vec<ViewConversation>, StoreError> {
    let end = offset.saturating_add(limit);
    let mut rows = Vec::new();
    for &account in accounts {
        for mailbox in store.mailboxes(account)? {
            if mailbox.role != Some(MailboxRole::Inbox) {
                continue;
            }
            for conversation in store.conversations_by_read(mailbox.id, read, 0, end)? {
                rows.push(ViewConversation {
                    account,
                    conversation,
                });
            }
        }
    }
    rows.sort_by_key(|r| {
        let latest = &r.conversation.latest;
        Reverse((latest.received_at.is_some(), latest.received_at, latest.id))
    });
    Ok(rows
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect())
}
