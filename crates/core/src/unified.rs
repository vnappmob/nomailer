//! Unified views across accounts (card ux-38, D50).
//!
//! The message rows of a view come from [`Store::emails_in_view`]. The
//! conversation rows of All Inboxes are merged here from each Inbox's own
//! conversation page: conversation ids are per account, so a conversation
//! never spans accounts, and each Inbox's grouping stays the store's.

use std::cmp::Ordering;

use crate::backend::mail::MailboxRole;
use crate::model::{AccountId, Conversation, ListSort, SortKey, ViewConversation};
use crate::shell::Store;
use crate::shell::persistence::StoreError;

/// A page of All Inboxes over `accounts` as conversations, in the order of
/// `sort` (card ux-19, D69): the conversations of every folder with the
/// Inbox role in those accounts, merged by the same key the stores order
/// each Inbox by, ties broken by the row's date (an undated email is older
/// than any dated one), then local id.
///
/// `sort.read` limits the conversations by read state, as in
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
    sort: ListSort<'_>,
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
            for conversation in store.conversations_sorted(mailbox.id, sort, 0, end)? {
                rows.push(ViewConversation {
                    account,
                    conversation,
                });
            }
        }
    }
    rows.sort_by(|a, b| order(sort, &a.conversation, &b.conversation));
    Ok(rows
        .into_iter()
        .skip(offset as usize)
        .take(limit as usize)
        .collect())
}

/// The order of two conversation rows under `sort`, with the keys the
/// stores keep for the row's email (schema version 13 in SQLite): the first
/// sender's name, or address when it has none, and the base subject, both
/// in ASCII lower case; the size; whether it is flagged.
fn order(sort: ListSort<'_>, a: &Conversation, b: &Conversation) -> Ordering {
    let (x, y) = (&a.latest, &b.latest);
    let primary = match sort.key {
        SortKey::Date => Ordering::Equal,
        SortKey::From => sort_from(x).cmp(&sort_from(y)),
        SortKey::Subject => sort_subject(x).cmp(&sort_subject(y)),
        SortKey::Size => a.size.cmp(&b.size),
        SortKey::Flagged => x.is_flagged().cmp(&y.is_flagged()),
    };
    // `Option` orders `None` first, as SQLite orders NULL.
    let order = primary.then_with(|| (x.received_at, x.id).cmp(&(y.received_at, y.id)));
    if sort.descending {
        order.reverse()
    } else {
        order
    }
}

fn sort_from(item: &crate::model::EmailListItem) -> String {
    item.from
        .first()
        .map(|a| {
            a.name
                .as_deref()
                .filter(|n| !n.is_empty())
                .unwrap_or(&a.email)
                .to_ascii_lowercase()
        })
        .unwrap_or_default()
}

fn sort_subject(item: &crate::model::EmailListItem) -> String {
    item.subject
        .as_deref()
        .map(|s| crate::thread::base_subject(s).0.to_ascii_lowercase())
        .unwrap_or_default()
}
