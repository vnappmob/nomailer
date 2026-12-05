//! Follow-up flags with a due date and a reminder, kept as keywords (D43).
//! See "Follow-up flags" under "Receipts, categories and follow-up flags"
//! in the architecture document.
//!
//! | State          | Keywords                                          |
//! |----------------|---------------------------------------------------|
//! | Flagged        | `$flagged`                                        |
//! | Due on a date  | `$flagged`, `followup:due:YYYY-MM-DD`             |
//! | Reminder       | adds `followup:remind:YYYYMMDDtHHMMz` (UTC)       |
//! | Complete       | `followup:done`, without the three above          |
//!
//! Dates are the user's calendar dates; the caller passes "today" and the
//! local offset, so nothing here reads the clock or the time zone
//! (invariant 3). Every change is a keyword change through the queue.

use std::collections::BTreeSet;

use crate::backend::mail::{EmailAddress, Keyword};
use crate::model::{AccountId, EmailId};
use crate::pim::edit::{civil_seconds, civil_text, weekday};
use crate::queue::{self, QueueError};
use crate::shell::persistence::StoreError;
use crate::shell::{Clock, Store};

/// Prefix of the due-date keyword.
pub const DUE_PREFIX: &str = "followup:due:";
/// Prefix of the reminder keyword.
pub const REMIND_PREFIX: &str = "followup:remind:";
/// The keyword of a completed follow-up.
pub const DONE: &str = "followup:done";

/// Local time of the reminder the quick choices set, in minutes after
/// midnight (09:00).
pub const QUICK_REMINDER_MINUTES: i64 = 9 * 60;

/// How long after its time a reminder still shows if nobody saw it, in
/// seconds; the same as for event reminders.
pub const LOOKBACK_SECS: i64 = crate::pim::reminders::LOOKBACK_SECS;

/// The follow-up state of a message, read from its keywords.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FollowUp {
    pub flagged: bool,
    /// `YYYY-MM-DD`; only while flagged.
    pub due: Option<String>,
    /// Seconds since the Unix epoch; only while flagged.
    pub remind_at: Option<i64>,
    pub complete: bool,
}

/// What the follow-up menu sets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUpTarget {
    Today,
    Tomorrow,
    /// Friday of this week (today when that has passed).
    ThisWeek,
    /// Monday of next week.
    NextWeek,
    /// Flagged without a date.
    NoDate,
    /// A date of the user's choice (`YYYY-MM-DD`) and an optional reminder,
    /// in seconds since the Unix epoch.
    Custom {
        due: Option<String>,
        remind_at: Option<i64>,
    },
    Complete,
    Clear,
}

/// What the quick choices need to know about the user's day.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DateContext {
    /// The user's calendar date, `YYYY-MM-DD`.
    pub today: String,
    /// The local offset from UTC in minutes, east positive, used to place
    /// the 09:00 reminder of a quick choice.
    pub offset_minutes: i64,
    /// Settings, Mail, "Follow-up reminders": quick choices set a reminder.
    pub reminders: bool,
}

/// Why a follow-up could not be set.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FollowUpError {
    /// A date is not `YYYY-MM-DD`.
    InvalidDate,
}

impl std::fmt::Display for FollowUpError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidDate => f.write_str("The follow-up date is not valid."),
        }
    }
}

impl std::error::Error for FollowUpError {}

/// Seconds of midnight of a `YYYY-MM-DD` date on a clock without a zone.
fn day_start(date: &str) -> Option<i64> {
    if date.len() != 10 {
        return None;
    }
    civil_seconds(date).filter(|s| s.rem_euclid(86_400) == 0)
}

fn date_text(seconds: i64) -> String {
    civil_text(seconds)[..10].to_owned()
}

/// The keyword of a due date.
///
/// # Errors
///
/// Fails when `date` is not a valid `YYYY-MM-DD`.
pub fn due_keyword(date: &str) -> Result<Keyword, FollowUpError> {
    let start = day_start(date).ok_or(FollowUpError::InvalidDate)?;
    Ok(Keyword::new(&format!("{DUE_PREFIX}{}", date_text(start))))
}

/// `YYYYMMDDtHHMMz` of `at` (seconds, UTC), to the minute: the time format
/// of the reminder keyword, shared with the snooze keyword (card ux-56).
#[must_use]
pub fn compact_time(at: i64) -> String {
    let t = civil_text(at.div_euclid(60) * 60);
    // `YYYY-MM-DDTHH:MM:SS` to `YYYYMMDDtHHMMz`.
    format!(
        "{}{}{}t{}{}z",
        &t[..4],
        &t[5..7],
        &t[8..10],
        &t[11..13],
        &t[14..16]
    )
}

/// The time of a `YYYYMMDDtHHMMz` text, in seconds since the Unix epoch.
#[must_use]
pub fn parse_compact_time(s: &str) -> Option<i64> {
    let b = s.as_bytes();
    if b.len() != 14 || b[8] != b't' || b[13] != b'z' {
        return None;
    }
    let digits =
        |r: std::ops::Range<usize>| s.get(r).filter(|d| d.bytes().all(|c| c.is_ascii_digit()));
    let text = format!(
        "{}-{}-{}T{}:{}:00",
        digits(0..4)?,
        digits(4..6)?,
        digits(6..8)?,
        digits(9..11)?,
        digits(11..13)?
    );
    civil_seconds(&text)
}

/// The keyword of a reminder at `at` (seconds, UTC), to the minute.
#[must_use]
pub fn remind_keyword(at: i64) -> Keyword {
    Keyword::new(&format!("{REMIND_PREFIX}{}", compact_time(at)))
}

/// The time of a reminder keyword, in seconds since the Unix epoch.
#[must_use]
pub fn remind_time(keyword: &Keyword) -> Option<i64> {
    parse_compact_time(keyword.as_str().strip_prefix(REMIND_PREFIX)?)
}

/// The date of a due keyword.
#[must_use]
pub fn due_date(keyword: &Keyword) -> Option<String> {
    let date = keyword.as_str().strip_prefix(DUE_PREFIX)?;
    day_start(date).map(date_text)
}

/// True for a keyword this module manages.
#[must_use]
pub fn is_follow_up(keyword: &Keyword) -> bool {
    let k = keyword.as_str();
    k == Keyword::FLAGGED || k == DONE || k.starts_with(DUE_PREFIX) || k.starts_with(REMIND_PREFIX)
}

/// The follow-up state of a message. A date or reminder without
/// `$flagged` (another client cleared the flag) is ignored.
#[must_use]
pub fn state(keywords: &BTreeSet<Keyword>) -> FollowUp {
    let flagged = keywords.contains(&Keyword::new(Keyword::FLAGGED));
    let due = keywords.iter().filter_map(due_date).min();
    let remind_at = keywords.iter().filter_map(remind_time).min();
    FollowUp {
        flagged,
        due: due.filter(|_| flagged),
        remind_at: remind_at.filter(|_| flagged),
        complete: !flagged && keywords.contains(&Keyword::new(DONE)),
    }
}

/// The due date of a quick choice, as midnight seconds.
fn quick_due(target: &FollowUpTarget, today: i64) -> Option<i64> {
    const DAY: i64 = 86_400;
    // Days after Monday.
    let from_monday = match weekday(today) {
        "mo" => 0,
        "tu" => 1,
        "we" => 2,
        "th" => 3,
        "fr" => 4,
        "sa" => 5,
        _ => 6,
    };
    match target {
        FollowUpTarget::Today => Some(today),
        FollowUpTarget::Tomorrow => Some(today + DAY),
        FollowUpTarget::ThisWeek => Some((today + (4 - from_monday) * DAY).max(today)),
        FollowUpTarget::NextWeek => Some(today + (7 - from_monday) * DAY),
        _ => None,
    }
}

/// The keyword changes that take a message with `current` keywords to
/// `target`: the old date and reminder are removed and the new ones added.
/// Keywords already right are left alone; the order is removals first.
///
/// # Errors
///
/// Fails when `context.today` or a custom date is not a valid date.
pub fn changes(
    current: &BTreeSet<Keyword>,
    target: &FollowUpTarget,
    context: &DateContext,
) -> Result<Vec<(Keyword, bool)>, FollowUpError> {
    let today = day_start(&context.today).ok_or(FollowUpError::InvalidDate)?;
    let mut wanted: BTreeSet<Keyword> = BTreeSet::new();
    let flagged = Keyword::new(Keyword::FLAGGED);
    match target {
        FollowUpTarget::Clear => {}
        FollowUpTarget::Complete => {
            wanted.insert(Keyword::new(DONE));
        }
        FollowUpTarget::NoDate => {
            wanted.insert(flagged);
        }
        FollowUpTarget::Custom { due, remind_at } => {
            wanted.insert(flagged);
            if let Some(due) = due {
                wanted.insert(due_keyword(due)?);
            }
            if let Some(at) = remind_at {
                wanted.insert(remind_keyword(*at));
            }
        }
        quick => {
            wanted.insert(flagged);
            if let Some(due) = quick_due(quick, today) {
                wanted.insert(Keyword::new(&format!("{DUE_PREFIX}{}", date_text(due))));
                if context.reminders {
                    let local = due + QUICK_REMINDER_MINUTES * 60;
                    wanted.insert(remind_keyword(local - context.offset_minutes * 60));
                }
            }
        }
    }
    let mut out: Vec<(Keyword, bool)> = current
        .iter()
        .filter(|k| is_follow_up(k) && !wanted.contains(*k))
        .map(|k| (k.clone(), false))
        .collect();
    out.extend(
        wanted
            .into_iter()
            .filter(|k| !current.contains(k))
            .map(|k| (k, true)),
    );
    Ok(out)
}

/// Sets the follow-up of an email: computes the keyword changes and queues
/// each one.
///
/// # Errors
///
/// Fails if the email does not exist, a date is not valid, or the store
/// fails.
pub fn apply<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    target: &FollowUpTarget,
    context: &DateContext,
) -> Result<(), QueueError> {
    let current = store.email(email)?.ok_or(QueueError::NotFound)?.keywords;
    let list =
        changes(&current, target, context).map_err(|e| QueueError::Invalid(e.to_string()))?;
    for (keyword, set) in list {
        queue::set_keyword(store, clock, email, keyword.as_str(), set)?;
    }
    Ok(())
}

/// A follow-up reminder that has come due.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FollowUpReminder {
    pub account: AccountId,
    pub email: EmailId,
    /// Seconds since the Unix epoch.
    pub remind_at: i64,
    /// `YYYY-MM-DD`, when the follow-up has a date.
    pub due: Option<String>,
    pub subject: Option<String>,
    pub from: Vec<EmailAddress>,
}

/// The stored emails whose reminder has come due at `now_millis`, at most
/// [`LOOKBACK_SECS`] ago, of one account or of all; earliest first.
///
/// # Errors
///
/// Fails if the store fails.
pub fn due<S: Store>(
    store: &S,
    account: Option<AccountId>,
    now_millis: i64,
) -> Result<Vec<FollowUpReminder>, StoreError> {
    let now = now_millis.div_euclid(1000);
    let accounts: Vec<AccountId> = match account {
        Some(a) => vec![a],
        None => store.accounts()?.into_iter().map(|a| a.id).collect(),
    };
    let mut out = Vec::new();
    for account in accounts {
        for item in store.emails_with_keyword_prefix(account, REMIND_PREFIX)? {
            let s = state(&item.keywords);
            let Some(at) = s.remind_at else { continue };
            if at <= now && at > now - LOOKBACK_SECS {
                out.push(FollowUpReminder {
                    account,
                    email: item.id,
                    remind_at: at,
                    due: s.due,
                    subject: item.subject,
                    from: item.from,
                });
            }
        }
    }
    out.sort_by_key(|r| (r.remind_at, r.email));
    Ok(out)
}

/// The earliest reminder time after `now_millis` among the stored emails of
/// every account, in seconds, so a shell can wait until then instead of
/// checking on a timer (card p2-37).
///
/// # Errors
///
/// Fails if the store fails.
pub fn next<S: Store>(store: &S, now_millis: i64) -> Result<Option<i64>, StoreError> {
    let now = now_millis.div_euclid(1000);
    let mut next: Option<i64> = None;
    for account in store.accounts()? {
        for item in store.emails_with_keyword_prefix(account.id, REMIND_PREFIX)? {
            if let Some(at) = state(&item.keywords).remind_at.filter(|at| *at > now) {
                next = Some(next.map_or(at, |n| n.min(at)));
            }
        }
    }
    Ok(next)
}

/// Removes the reminder of an email through the queue, so it is dismissed
/// on every device. The flag and date stay.
///
/// # Errors
///
/// Fails if the email does not exist or the store fails.
pub fn dismiss<S: Store, C: Clock>(store: &S, clock: &C, email: EmailId) -> Result<(), QueueError> {
    let current = store.email(email)?.ok_or(QueueError::NotFound)?.keywords;
    for k in current
        .iter()
        .filter(|k| k.as_str().starts_with(REMIND_PREFIX))
    {
        queue::set_keyword(store, clock, email, k.as_str(), false)?;
    }
    Ok(())
}

/// Replaces the reminder of an email with one at `until` (seconds since the
/// Unix epoch), through the queue.
///
/// # Errors
///
/// Fails if the email does not exist or the store fails.
pub fn snooze<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    until: i64,
) -> Result<(), QueueError> {
    let current = store.email(email)?.ok_or(QueueError::NotFound)?.keywords;
    let new = remind_keyword(until);
    for k in current
        .iter()
        .filter(|k| k.as_str().starts_with(REMIND_PREFIX) && **k != new)
    {
        queue::set_keyword(store, clock, email, k.as_str(), false)?;
    }
    if !current.contains(&new) {
        queue::set_keyword(store, clock, email, new.as_str(), true)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(list: &[&str]) -> BTreeSet<Keyword> {
        list.iter().map(|k| Keyword::new(k)).collect()
    }

    fn context(today: &str) -> DateContext {
        DateContext {
            today: today.into(),
            offset_minutes: 7 * 60,
            reminders: true,
        }
    }

    fn names(list: &[(Keyword, bool)]) -> Vec<String> {
        list.iter()
            .map(|(k, on)| format!("{}{}", if *on { "+" } else { "-" }, k.as_str()))
            .collect()
    }

    #[test]
    fn keywords_round_trip() {
        let at = civil_seconds("2026-11-23T02:00:00").unwrap();
        let k = remind_keyword(at + 59);
        assert_eq!(k.as_str(), "followup:remind:20261123t0200z");
        assert_eq!(remind_time(&k), Some(at));
        assert_eq!(
            due_keyword("2026-11-27").unwrap().as_str(),
            "followup:due:2026-11-27"
        );
        assert_eq!(
            due_date(&Keyword::new("followup:due:2026-11-27")).as_deref(),
            Some("2026-11-27")
        );
        for bad in [
            "followup:remind:2026112t0200z",
            "followup:remind:20261123t02x0z",
            "followup:remind:20261323t0200z",
        ] {
            assert_eq!(remind_time(&Keyword::new(bad)), None, "{bad}");
        }
        assert_eq!(
            due_keyword("2026-11-27T09:00:00"),
            Err(FollowUpError::InvalidDate)
        );
        assert_eq!(due_keyword("27/11/2026"), Err(FollowUpError::InvalidDate));
    }

    #[test]
    fn quick_choices_set_a_date_and_a_local_nine_oclock_reminder() {
        // 2026-11-25 is a Wednesday; the offset is UTC+7, so 09:00 local
        // is 02:00 UTC.
        let c = context("2026-11-25");
        let none = BTreeSet::new();
        for (target, due, remind) in [
            (FollowUpTarget::Today, "2026-11-25", "20261125t0200z"),
            (FollowUpTarget::Tomorrow, "2026-11-26", "20261126t0200z"),
            (FollowUpTarget::ThisWeek, "2026-11-27", "20261127t0200z"),
            (FollowUpTarget::NextWeek, "2026-11-30", "20261130t0200z"),
        ] {
            assert_eq!(
                names(&changes(&none, &target, &c).unwrap()),
                [
                    "+$flagged".to_owned(),
                    format!("+followup:due:{due}"),
                    format!("+followup:remind:{remind}"),
                ],
                "{target:?}"
            );
        }
        // On a Sunday, this week is today and next week is tomorrow.
        let sunday = context("2026-11-29");
        let this = changes(&none, &FollowUpTarget::ThisWeek, &sunday).unwrap();
        assert!(names(&this).contains(&"+followup:due:2026-11-29".to_owned()));
        let next = changes(&none, &FollowUpTarget::NextWeek, &sunday).unwrap();
        assert!(names(&next).contains(&"+followup:due:2026-11-30".to_owned()));
        // Without reminders, only the date.
        let quiet = DateContext {
            reminders: false,
            ..c
        };
        assert_eq!(
            names(&changes(&none, &FollowUpTarget::Today, &quiet).unwrap()),
            ["+$flagged", "+followup:due:2026-11-25"]
        );
    }

    #[test]
    fn a_new_date_replaces_the_old_one_and_complete_clears_everything() {
        let c = context("2026-11-25");
        let current = set(&[
            "$seen",
            "$flagged",
            "followup:due:2026-11-20",
            "followup:remind:20261120t0200z",
        ]);
        assert_eq!(
            names(&changes(&current, &FollowUpTarget::Tomorrow, &c).unwrap()),
            [
                "-followup:due:2026-11-20",
                "-followup:remind:20261120t0200z",
                "+followup:due:2026-11-26",
                "+followup:remind:20261126t0200z",
            ]
        );
        assert_eq!(
            names(&changes(&current, &FollowUpTarget::Complete, &c).unwrap()),
            [
                "-$flagged",
                "-followup:due:2026-11-20",
                "-followup:remind:20261120t0200z",
                "+followup:done",
            ]
        );
        assert_eq!(
            names(&changes(&current, &FollowUpTarget::NoDate, &c).unwrap()),
            [
                "-followup:due:2026-11-20",
                "-followup:remind:20261120t0200z"
            ]
        );
        assert_eq!(
            names(&changes(&set(&["followup:done"]), &FollowUpTarget::Clear, &c).unwrap()),
            ["-followup:done"]
        );
        let custom = FollowUpTarget::Custom {
            due: Some("2026-12-01".into()),
            remind_at: Some(civil_seconds("2026-11-30T15:30:00").unwrap()),
        };
        assert_eq!(
            names(&changes(&set(&["$flagged"]), &custom, &c).unwrap()),
            [
                "+followup:due:2026-12-01",
                "+followup:remind:20261130t1530z"
            ]
        );
        let bad = FollowUpTarget::Custom {
            due: Some("2026-13-01".into()),
            remind_at: None,
        };
        assert_eq!(changes(&current, &bad, &c), Err(FollowUpError::InvalidDate));
    }

    #[test]
    fn a_date_without_the_flag_is_ignored() {
        let s = state(&set(&[
            "followup:due:2026-11-20",
            "followup:remind:20261120t0200z",
        ]));
        assert_eq!(s, FollowUp::default());
        let s = state(&set(&[
            "$flagged",
            "followup:due:2026-11-20",
            "followup:remind:20261120t0200z",
        ]));
        assert!(s.flagged);
        assert_eq!(s.due.as_deref(), Some("2026-11-20"));
        assert_eq!(s.remind_at, civil_seconds("2026-11-20T02:00:00"));
        assert!(state(&set(&["followup:done"])).complete);
    }
}
