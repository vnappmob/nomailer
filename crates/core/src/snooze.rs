//! Snoozed mail (card ux-56, D61).
//!
//! A snoozed message is moved to the account's Snoozed folder and carries a
//! keyword with the time it comes back, `snooze:until:YYYYMMDDtHHMMz` (UTC,
//! to the minute, the format of the follow-up reminder of D43). Both live
//! on the server, so every device and every other client sees the message
//! out of the Inbox, and every nomailer device knows when it is due. When
//! the time has come, whichever nomailer client runs first wakes it
//! ([`wake`]): the keyword is removed, the message is marked unread and
//! moved back to the Inbox. Everything goes through the operation queue
//! (invariant 2). See "Snooze and pin" in the architecture document.
//!
//! The Snoozed folder is the folder with the role `snoozed`, or else the
//! top-level folder named "Snoozed" (compared without regard to case); it
//! is created through the queue when a message is first snoozed.

use std::collections::BTreeSet;

use crate::backend::mail::{Keyword, MailboxRole};
use crate::model::{AccountId, EmailId, EmailListItem, Mailbox, MailboxId};
use crate::queue::{self, QueueError};
use crate::shell::persistence::StoreError;
use crate::shell::{Clock, Store};

/// Prefix of the keyword that holds the time a snoozed message comes back.
pub const UNTIL_PREFIX: &str = "snooze:until:";

/// The name of the Snoozed folder the client creates.
pub const FOLDER_NAME: &str = "Snoozed";

/// The keyword of a snooze until `at` (seconds since the Unix epoch, UTC),
/// to the minute.
#[must_use]
pub fn until_keyword(at: i64) -> Keyword {
    Keyword::new(&format!(
        "{UNTIL_PREFIX}{}",
        crate::followup::compact_time(at)
    ))
}

/// The time of a snooze keyword, in seconds since the Unix epoch.
#[must_use]
pub fn until_time(keyword: &Keyword) -> Option<i64> {
    crate::followup::parse_compact_time(keyword.as_str().strip_prefix(UNTIL_PREFIX)?)
}

/// When the message comes back, read from its keywords; the earliest when
/// there are several (two devices snoozed it at once).
#[must_use]
pub fn until(keywords: &BTreeSet<Keyword>) -> Option<i64> {
    keywords.iter().filter_map(until_time).min()
}

/// The account's Snoozed folder: the one with the role `snoozed`, else a
/// top-level folder named "Snoozed" (also a placeholder not created on the
/// server yet).
///
/// # Errors
///
/// Fails if the store fails.
pub fn folder<S: Store>(store: &S, account: AccountId) -> Result<Option<Mailbox>, StoreError> {
    let mailboxes = store.mailboxes(account)?;
    if let Some(m) = mailboxes
        .iter()
        .find(|m| m.role == Some(MailboxRole::Snoozed))
    {
        return Ok(Some(m.clone()));
    }
    Ok(mailboxes
        .into_iter()
        .find(|m| m.parent.is_none() && m.name.to_lowercase() == FOLDER_NAME.to_lowercase()))
}

/// The Snoozed folder, created through the queue when the account has none.
fn folder_or_create<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<Mailbox, QueueError> {
    if let Some(m) = folder(store, account)? {
        return Ok(m);
    }
    if store.account(account)?.is_some_and(|a| a.is_linked()) {
        return Err(QueueError::Invalid(
            "Mail in another person's mailbox cannot be snoozed.".into(),
        ));
    }
    queue::create_mailbox(store, clock, account, FOLDER_NAME, None)
}

/// Queues the keyword changes that leave exactly `until` (or no snooze
/// keyword when `None`) on the email.
fn set_until<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    keywords: &BTreeSet<Keyword>,
    until: Option<i64>,
) -> Result<(), QueueError> {
    let new = until.map(until_keyword);
    for k in keywords
        .iter()
        .filter(|k| k.as_str().starts_with(UNTIL_PREFIX) && Some(*k) != new.as_ref())
    {
        queue::set_keyword(store, clock, email, k.as_str(), false)?;
    }
    if let Some(new) = new
        && !keywords.contains(&new)
    {
        queue::set_keyword(store, clock, email, new.as_str(), true)?;
    }
    Ok(())
}

/// Snoozes `email` until `at` (seconds since the Unix epoch): the snooze
/// keyword is set first, then the email moves from `from` to the Snoozed
/// folder (from every folder it is in without `from`, as a move from
/// search results does). An email already in the Snoozed folder only gets
/// its new time.
///
/// # Errors
///
/// Fails if the email or folder does not exist, `at` is not after `now`,
/// the account is another person's, or the store fails.
pub fn snooze<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    from: Option<MailboxId>,
    at: i64,
) -> Result<(), QueueError> {
    if at * 1000 <= clock.now_unix_millis() {
        return Err(QueueError::Invalid(
            "Choose a time in the future to snooze until.".into(),
        ));
    }
    let item = store.email(email)?.ok_or(QueueError::NotFound)?;
    let account = store
        .email_locator(email)?
        .ok_or(QueueError::NotFound)?
        .account;
    let target = folder_or_create(store, clock, account)?;
    set_until(store, clock, email, &item.keywords, Some(at))?;
    let places = store.email_mailboxes(email)?;
    if places == [target.remote_id.clone()] {
        return Ok(());
    }
    let from = from.filter(|f| *f != target.id);
    queue::move_email(store, clock, email, from, target.id)
}

/// Snoozes every email of the conversation of `email` that is in `from`,
/// as [`snooze`] does for one. Returns how many were snoozed.
///
/// # Errors
///
/// As [`snooze`]; also if no email of the conversation is in `from`.
pub fn snooze_conversation<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    from: MailboxId,
    at: i64,
) -> Result<usize, QueueError> {
    let ids = queue::conversation_in(store, email, from)?;
    for id in &ids {
        snooze(store, clock, *id, Some(from), at)?;
    }
    Ok(ids.len())
}

/// Brings `email` back now: the snooze keyword is removed and, when the
/// email is in the Snoozed folder, it moves to the Inbox. `unread` also
/// marks it unread, as a snooze that ran out does. An email that is not
/// snoozed and not in the Snoozed folder is left alone.
fn bring_back<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    unread: bool,
) -> Result<bool, QueueError> {
    let item = store.email(email)?.ok_or(QueueError::NotFound)?;
    let account = store
        .email_locator(email)?
        .ok_or(QueueError::NotFound)?
        .account;
    let snoozed_folder = folder(store, account)?;
    let places = store.email_mailboxes(email)?;
    let in_folder = snoozed_folder
        .as_ref()
        .is_some_and(|f| places.contains(&f.remote_id));
    if until(&item.keywords).is_none() && !in_folder {
        return Ok(false);
    }
    set_until(store, clock, email, &item.keywords, None)?;
    // A message the user moved out of Snoozed by hand was brought back by
    // that move; only its keyword is left to remove.
    let Some(snoozed_folder) = snoozed_folder.filter(|_| in_folder) else {
        return Ok(true);
    };
    if unread && !item.is_unread() {
        queue::set_keyword(store, clock, email, Keyword::SEEN, false)?;
    }
    let inbox = store
        .mailboxes(account)?
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox));
    if let Some(inbox) = inbox {
        queue::move_email(store, clock, email, Some(snoozed_folder.id), inbox.id)?;
    }
    Ok(true)
}

/// Unsnoozes `email` now (the user's choice): it returns to the Inbox as it
/// is, read or unread. Returns whether anything changed.
///
/// # Errors
///
/// Fails if the email does not exist or the store fails.
pub fn unsnooze<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
) -> Result<bool, QueueError> {
    bring_back(store, clock, email, false)
}

/// A snoozed message that [`wake`] brought back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Woken {
    pub account: AccountId,
    pub email: EmailId,
    /// The time it was snoozed until, in seconds since the Unix epoch.
    pub until: i64,
}

/// Wakes the snoozed messages whose time has come at `now_millis`, of one
/// account or of all: each loses its snooze keyword, is marked unread and
/// moves from the Snoozed folder to the Inbox, through the queue. A message
/// that cannot be changed is skipped and tried again at the next call.
///
/// # Errors
///
/// Fails if the store fails.
pub fn wake<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: Option<AccountId>,
    now_millis: i64,
) -> Result<Vec<Woken>, QueueError> {
    let now = now_millis.div_euclid(1000);
    let accounts: Vec<AccountId> = match account {
        Some(a) => vec![a],
        None => store.accounts()?.into_iter().map(|a| a.id).collect(),
    };
    let mut out = Vec::new();
    for account in accounts {
        for item in store.emails_with_keyword_prefix(account, UNTIL_PREFIX)? {
            let Some(at) = until(&item.keywords) else {
                continue;
            };
            if at > now {
                continue;
            }
            match bring_back(store, clock, item.id, true) {
                Ok(true) => out.push(Woken {
                    account,
                    email: item.id,
                    until: at,
                }),
                Ok(false) => {}
                Err(QueueError::Store(e)) => return Err(QueueError::Store(e)),
                Err(_) => {}
            }
        }
    }
    out.sort_by_key(|w| (w.until, w.email));
    Ok(out)
}

/// The earliest time a stored snoozed message of any account comes back,
/// in seconds since the Unix epoch, so a shell can wait until then.
///
/// # Errors
///
/// Fails if the store fails.
pub fn next_wake<S: Store>(store: &S) -> Result<Option<i64>, StoreError> {
    let mut next: Option<i64> = None;
    for account in store.accounts()? {
        for item in store.emails_with_keyword_prefix(account.id, UNTIL_PREFIX)? {
            if let Some(at) = until(&item.keywords) {
                next = Some(next.map_or(at, |n| n.min(at)));
            }
        }
    }
    Ok(next)
}

/// When a list row comes back, for the row's "Snoozed until" text.
#[must_use]
pub fn of_item(item: &EmailListItem) -> Option<i64> {
    until(&item.keywords)
}
