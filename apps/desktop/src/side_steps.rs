//! When the side steps of an account sync run (card p2-35, D79).
//!
//! An account sync brings the mail up to date and then, as side steps,
//! the identities, automatic replies, rules, templates, quota, server
//! fingerprint, sharing, directory, calendars and contacts. Measured on the
//! test servers, these side steps were most of the time of a sync that
//! found nothing new, and the push threads sync every few minutes. So the
//! mail part runs on every sync, and the side steps only when one of these
//! holds:
//!
//! - the account has not run them all in this app run (start-up, a new
//!   account), or [`EVERY_MS`] has passed since it last did, by the wall
//!   clock, so time asleep counts;
//! - the user asked for a sync of every account (Sync, F9, start-up,
//!   connectivity back), which asks for [`Steps::ALL`];
//! - push named the kind of data the step reads (JMAP `Identity`,
//!   `VacationResponse`, `SieveScript`, `Calendar`, `ContactCard` and so
//!   on), or the queue sent a change of that kind for the user; these ask
//!   for the step itself through [`request`];
//! - the step failed last time: it is asked for again.
//!
//! The schedule is kept in process memory, like the freshness of
//! `crate::freshness`; times are milliseconds since the Unix epoch, passed
//! in, so the rules are tested without a clock.

use std::collections::HashMap;
use std::sync::Mutex;

use nomailer_core::model::{AccountId, OperationKind};
use nomailer_core::push::SyncKinds;

/// How often an account runs every side step without being asked. A
/// change made elsewhere (in webmail, or on a server without push for
/// calendars) shows within this time; see D79 for the choice.
pub const EVERY_MS: i64 = 15 * 60 * 1000;

/// A set of side steps.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools)]
pub struct Steps {
    pub identities: bool,
    pub auto_replies: bool,
    /// The rules, with the ManageSieve probe of an IMAP account when it is
    /// due, and the server's filters of a POP3 account.
    pub rules: bool,
    pub templates: bool,
    pub quota: bool,
    /// The server fingerprint of the same-mailbox check (card ux-41).
    pub fingerprint: bool,
    /// Shared accounts and the organization's directory, which keeps its
    /// own 12-hour limit.
    pub sharing: bool,
    pub calendars: bool,
    pub contacts: bool,
}

impl Steps {
    pub const NONE: Self = Self {
        identities: false,
        auto_replies: false,
        rules: false,
        templates: false,
        quota: false,
        fingerprint: false,
        sharing: false,
        calendars: false,
        contacts: false,
    };

    pub const ALL: Self = Self {
        identities: true,
        auto_replies: true,
        rules: true,
        templates: true,
        quota: true,
        fingerprint: true,
        sharing: true,
        calendars: true,
        contacts: true,
    };

    fn bits(self) -> [bool; 9] {
        [
            self.identities,
            self.auto_replies,
            self.rules,
            self.templates,
            self.quota,
            self.fingerprint,
            self.sharing,
            self.calendars,
            self.contacts,
        ]
    }

    fn from_bits(b: [bool; 9]) -> Self {
        Self {
            identities: b[0],
            auto_replies: b[1],
            rules: b[2],
            templates: b[3],
            quota: b[4],
            fingerprint: b[5],
            sharing: b[6],
            calendars: b[7],
            contacts: b[8],
        }
    }

    #[must_use]
    pub fn is_empty(self) -> bool {
        self == Self::NONE
    }

    #[must_use]
    pub fn union(self, other: Self) -> Self {
        let (a, b) = (self.bits(), other.bits());
        Self::from_bits(std::array::from_fn(|i| a[i] || b[i]))
    }

    #[must_use]
    pub fn without(self, other: Self) -> Self {
        let (a, b) = (self.bits(), other.bits());
        Self::from_bits(std::array::from_fn(|i| a[i] && !b[i]))
    }

    /// The steps that read what push named. Mail itself is the sync's own
    /// part, not a side step. A change of the Sieve scripts also reads the
    /// automatic replies: a server may keep them as a Sieve script and
    /// report a change of them as one (the reference server does, seen on
    /// the test server).
    #[must_use]
    pub fn named_by(kinds: SyncKinds) -> Self {
        Self {
            identities: kinds.identities,
            auto_replies: kinds.auto_replies || kinds.rules,
            rules: kinds.rules,
            calendars: kinds.calendar,
            contacts: kinds.contacts,
            ..Self::NONE
        }
    }

    /// The step that reads back what a queued operation changed on the
    /// server, so the user's own change shows as the server holds it.
    #[must_use]
    pub fn written_by(kind: &OperationKind) -> Self {
        match kind {
            OperationKind::SetAutoReplies(_) => Self {
                auto_replies: true,
                ..Self::NONE
            },
            OperationKind::SetSignature { .. } => Self {
                identities: true,
                ..Self::NONE
            },
            OperationKind::SaveTemplate(_) | OperationKind::DeleteTemplate { .. } => Self {
                templates: true,
                ..Self::NONE
            },
            OperationKind::SetRules { .. } => Self {
                rules: true,
                ..Self::NONE
            },
            OperationKind::DestroyObject {
                kind: nomailer_core::backend::pim::PimKind::Calendar,
                ..
            } => Self {
                calendars: true,
                ..Self::NONE
            },
            OperationKind::DestroyObject {
                kind: nomailer_core::backend::pim::PimKind::Contacts,
                ..
            } => Self {
                contacts: true,
                ..Self::NONE
            },
            // The operation names an object, not its kind; both reads are
            // cheap next to a missed change.
            OperationKind::SaveObject { .. } => Self {
                calendars: true,
                contacts: true,
                ..Self::NONE
            },
            // A collection's colour or its shares: the names of the people
            // shared with come with the sharing step.
            OperationKind::SaveCollection(_) => Self {
                calendars: true,
                contacts: true,
                sharing: true,
                ..Self::NONE
            },
            // A new calendar or address book (card ux-80): the next sync
            // lists it as the server has it.
            OperationKind::CreateCollection { kind, .. } => Self {
                calendars: *kind == nomailer_core::backend::pim::PimKind::Calendar,
                contacts: *kind == nomailer_core::backend::pim::PimKind::Contacts,
                ..Self::NONE
            },
            OperationKind::ChangeMailbox {
                change: nomailer_core::backend::mail::MailboxChange::Share { .. },
            } => Self {
                sharing: true,
                ..Self::NONE
            },
            OperationKind::SaveDraft(_)
            | OperationKind::Send(_)
            | OperationKind::CancelScheduled(_)
            | OperationKind::DiscardDraft { .. }
            | OperationKind::ChangeEmail { .. }
            | OperationKind::ChangeMailbox { .. }
            | OperationKind::CreateMailbox { .. }
            | OperationKind::SendReport(_) => Self::NONE,
        }
    }
}

#[derive(Debug, Default, Clone, Copy)]
struct Account {
    /// When every step last started, in this app run.
    all_at: Option<i64>,
    /// Steps asked for since they last ran.
    pending: Steps,
}

/// The schedule of every account.
#[derive(Debug, Default)]
pub struct Schedule {
    accounts: HashMap<AccountId, Account>,
}

impl Schedule {
    /// Asks for `steps` at the account's next sync.
    pub fn request(&mut self, id: AccountId, steps: Steps) {
        let a = self.accounts.entry(id).or_default();
        a.pending = a.pending.union(steps);
    }

    /// The steps a sync at `now` runs, taken out of the schedule: every
    /// step when `all` is asked for, when they have not all run in this app
    /// run, when [`EVERY_MS`] has passed, or when the clock went back;
    /// otherwise the steps asked for. Steps asked for while these run stay
    /// for the next sync. A sync that does not get to run them gives them
    /// back with [`Self::request`].
    pub fn take(&mut self, id: AccountId, now: i64, all: bool) -> Steps {
        let a = self.accounts.entry(id).or_default();
        let due = all || a.all_at.is_none_or(|at| now - at >= EVERY_MS || now < at);
        let steps = if due { Steps::ALL } else { a.pending };
        if due {
            a.all_at = Some(now);
        }
        a.pending = a.pending.without(steps);
        steps
    }

    /// The account was removed or its connection settings changed.
    pub fn forget(&mut self, id: AccountId) {
        self.accounts.remove(&id);
    }
}

static SCHEDULE: Mutex<Option<Schedule>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Schedule) -> T) -> T {
    // A panic while the lock was held leaves only timestamps behind.
    let mut guard = SCHEDULE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    f(guard.get_or_insert_with(Schedule::default))
}

/// [`Schedule::request`] on the app's schedule.
pub fn request(id: AccountId, steps: Steps) {
    if !steps.is_empty() {
        with(|s| s.request(id, steps));
    }
}

/// [`Schedule::take`] on the app's schedule.
pub fn take(id: AccountId, now: i64, all: bool) -> Steps {
    with(|s| s.take(id, now, all))
}

/// [`Schedule::forget`] on the app's schedule.
pub fn forget(id: AccountId) {
    with(|s| s.forget(id));
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: i64 = 1_795_165_200_000;
    const A: AccountId = AccountId(1);
    const B: AccountId = AccountId(2);

    fn only(f: impl FnOnce(&mut Steps)) -> Steps {
        let mut s = Steps::NONE;
        f(&mut s);
        s
    }

    #[test]
    fn the_first_sync_of_an_account_runs_every_step() {
        let mut s = Schedule::default();
        assert_eq!(s.take(A, T, false), Steps::ALL);
        // Another account has its own schedule.
        assert_eq!(s.take(B, T + 1000, false), Steps::ALL);
    }

    #[test]
    fn syncs_in_between_run_no_step_until_the_interval_passes() {
        let mut s = Schedule::default();
        s.take(A, T, false);
        assert_eq!(s.take(A, T + 5 * 60_000, false), Steps::NONE);
        assert_eq!(s.take(A, T + EVERY_MS - 1, false), Steps::NONE);
        assert_eq!(s.take(A, T + EVERY_MS, false), Steps::ALL);
        // The interval counts from the last run of every step.
        assert_eq!(s.take(A, T + EVERY_MS + 60_000, false), Steps::NONE);
    }

    #[test]
    fn the_users_sync_runs_every_step_and_restarts_the_interval() {
        let mut s = Schedule::default();
        s.take(A, T, false);
        assert_eq!(s.take(A, T + 60_000, true), Steps::ALL);
        assert_eq!(s.take(A, T + EVERY_MS, false), Steps::NONE);
        assert_eq!(s.take(A, T + 60_000 + EVERY_MS, false), Steps::ALL);
    }

    #[test]
    fn a_step_asked_for_runs_alone_at_the_next_sync() {
        let mut s = Schedule::default();
        s.take(A, T, false);
        let rules = only(|s| s.rules = true);
        s.request(A, rules);
        s.request(B, only(|s| s.calendars = true));
        assert_eq!(s.take(A, T + 1000, false), rules);
        assert_eq!(s.take(A, T + 2000, false), Steps::NONE);
    }

    #[test]
    fn a_failed_step_given_back_runs_again() {
        let mut s = Schedule::default();
        assert_eq!(s.take(A, T, false), Steps::ALL);
        let quota = only(|s| s.quota = true);
        s.request(A, quota);
        assert_eq!(s.take(A, T + 1000, false), quota);
        // A sync that failed before its side steps gives them all back.
        s.request(A, Steps::ALL);
        assert_eq!(s.take(A, T + 2000, false), Steps::ALL);
    }

    #[test]
    fn time_asleep_counts_and_a_clock_set_back_runs_every_step() {
        let mut s = Schedule::default();
        s.take(A, T, false);
        // Eight hours asleep: the wall clock moved on.
        assert_eq!(s.take(A, T + 8 * 3_600_000, false), Steps::ALL);
        assert_eq!(s.take(A, T - 60_000, false), Steps::ALL);
    }

    #[test]
    fn a_forgotten_account_starts_again() {
        let mut s = Schedule::default();
        s.take(A, T, false);
        s.forget(A);
        assert_eq!(s.take(A, T + 1000, false), Steps::ALL);
    }

    #[test]
    fn push_names_the_steps_of_its_kinds_and_mail_none() {
        let mail = SyncKinds::MAIL;
        assert_eq!(Steps::named_by(mail), Steps::NONE);
        let named = Steps::named_by(SyncKinds {
            auto_replies: true,
            contacts: true,
            ..SyncKinds::default()
        });
        assert_eq!(
            named,
            only(|s| {
                s.auto_replies = true;
                s.contacts = true;
            })
        );
        let rules = SyncKinds {
            rules: true,
            ..SyncKinds::default()
        };
        assert_eq!(
            Steps::named_by(rules),
            only(|s| {
                s.rules = true;
                s.auto_replies = true;
            })
        );
        assert_eq!(
            Steps::named_by(SyncKinds::ALL),
            only(|s| {
                s.identities = true;
                s.auto_replies = true;
                s.rules = true;
                s.calendars = true;
                s.contacts = true;
            })
        );
    }

    #[test]
    fn the_users_queued_changes_ask_for_the_step_that_reads_them_back() {
        use nomailer_core::backend::vacation::AutoReplySettings;
        use nomailer_core::model::IdentityId;
        let replies = OperationKind::SetAutoReplies(AutoReplySettings::default());
        assert_eq!(Steps::written_by(&replies), only(|s| s.auto_replies = true));
        let signature = OperationKind::SetSignature {
            identity: IdentityId(1),
            text: String::new(),
            html: String::new(),
        };
        assert_eq!(Steps::written_by(&signature), only(|s| s.identities = true));
        let collection = OperationKind::SaveCollection(nomailer_core::pim::CollectionId(4));
        assert!(Steps::written_by(&collection).sharing);
        let flag = OperationKind::CancelScheduled(nomailer_core::model::DraftId(3));
        assert_eq!(Steps::written_by(&flag), Steps::NONE);
    }

    #[test]
    fn union_and_without() {
        let a = only(|s| s.quota = true);
        let b = only(|s| s.rules = true);
        assert_eq!(a.union(b).without(a), b);
        assert!(Steps::ALL.without(Steps::ALL).is_empty());
    }
}
