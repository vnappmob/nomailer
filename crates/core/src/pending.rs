//! The user's changes laid over what a server answers (card ux-129).
//!
//! A server's answer describes the moment the server read its data. While
//! it travels, the user makes changes and the operation queue sends others,
//! so by the time the answer is stored it may be older than what the user
//! sees. A store therefore never writes an answer as it came: in the same
//! transaction it applies the changes that wait in the queue or are in
//! flight, and those that finished since the request was sent. What a store
//! needs for that is here, so that every store decides the same. See the
//! architecture document, "Mail MVP slice 3", "Pending changes".

use std::collections::{BTreeSet, HashMap, HashSet};

use crate::backend::mail::{
    EmailChange, EmailSummary, Keyword, MailboxChange, RemoteEmailId, RemoteMailbox,
    RemoteMailboxId,
};
use crate::model::{AccountId, Operation, OperationKind, OperationState, on_computer};
use crate::shell::Store;
use crate::shell::persistence::StoreError;

/// The moment before a request was sent, as the store counts finished
/// changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReadMark(u64);

/// A request to the server that is on its way, or whose answer is being
/// stored. Begin it before the request is sent; until it is dropped, the
/// store remembers every change that finishes.
pub struct ServerRead<'a, S: Store> {
    store: &'a S,
    mark: ReadMark,
}

impl<'a, S: Store> ServerRead<'a, S> {
    /// # Errors
    ///
    /// Fails if the store fails.
    pub fn begin(store: &'a S) -> Result<Self, StoreError> {
        Ok(Self {
            store,
            mark: store.begin_server_read()?,
        })
    }

    #[must_use]
    pub fn mark(&self) -> ReadMark {
        self.mark
    }
}

impl<S: Store> Drop for ServerRead<'_, S> {
    fn drop(&mut self) {
        self.store.end_server_read(self.mark);
    }
}

#[derive(Debug)]
enum Finished {
    Change(OperationKind),
    Created(RemoteMailboxId),
}

/// The changes the server accepted recently, kept by a store in memory. A
/// restart may lose them: no request survives it either.
#[derive(Debug, Default)]
pub struct FinishedLog {
    last: u64,
    /// The marks of the requests on their way.
    open: Vec<u64>,
    /// Changes finished since the oldest of `open`, oldest first.
    entries: Vec<(u64, AccountId, Finished)>,
    /// Emails stored with a change over a server's answer that did not
    /// show it, although the server may have had it already.
    hidden: HashMap<(AccountId, RemoteEmailId), u64>,
}

impl FinishedLog {
    pub fn begin(&mut self) -> ReadMark {
        self.open.push(self.last);
        ReadMark(self.last)
    }

    pub fn end(&mut self, mark: ReadMark) {
        if let Some(at) = self.open.iter().position(|m| *m == mark.0) {
            self.open.swap_remove(at);
        }
        match self.open.iter().min() {
            Some(oldest) => self.entries.retain(|(seq, ..)| seq > oldest),
            None => self.entries.clear(),
        }
    }

    /// Records an operation that is deleted because it is done. One that is
    /// not in flight was dismissed or replaced, not carried out.
    pub fn finished(&mut self, op: &Operation) {
        if op.state != OperationState::InFlight {
            return;
        }
        match &op.kind {
            OperationKind::ChangeEmail { .. } | OperationKind::ChangeMailbox { .. } => {
                self.push(op.account, Finished::Change(op.kind.clone()));
            }
            _ => {}
        }
    }

    /// Records a folder the server created for the user.
    pub fn created(&mut self, account: AccountId, mailbox: &RemoteMailboxId) {
        self.push(account, Finished::Created(mailbox.clone()));
    }

    fn push(&mut self, account: AccountId, what: Finished) {
        self.last += 1;
        if !self.open.is_empty() {
            self.entries.push((self.last, account, what));
        }
    }

    /// Records [`LaidOver::hidden`] of emails being stored.
    pub fn hid(&mut self, account: AccountId, emails: Vec<RemoteEmailId>) {
        if emails.is_empty() {
            return;
        }
        self.last += 1;
        for email in emails {
            self.hidden.insert((account, email), self.last);
        }
    }

    /// The emails of the account recorded with [`Self::hid`] before `mark`.
    #[must_use]
    pub fn hidden(&self, account: AccountId, mark: ReadMark) -> Vec<RemoteEmailId> {
        let mut found: Vec<_> = self
            .hidden
            .iter()
            .filter(|((a, _), seq)| *a == account && **seq <= mark.0)
            .map(|((_, email), seq)| (*seq, email.clone()))
            .collect();
        found.sort_unstable_by_key(|(seq, _)| *seq);
        found.into_iter().map(|(_, email)| email).collect()
    }

    /// Forgets what [`Self::hidden`] returned for the same mark.
    pub fn forget_hidden(&mut self, account: AccountId, mark: ReadMark) {
        self.hidden
            .retain(|(a, _), seq| *a != account || *seq > mark.0);
    }

    /// Forgets which emails of the account to read again, when its stored
    /// server mail is cleared: everything is listed again.
    pub fn forget_all_hidden(&mut self, account: AccountId) {
        self.hidden.retain(|(a, _), _| *a != account);
    }

    /// Forgets everything about an account that is deleted or gets another
    /// mailbox or server, whose ids mean something else.
    pub fn forget_account(&mut self, account: AccountId) {
        self.forget_all_hidden(account);
        self.entries.retain(|(_, a, _)| *a != account);
    }

    /// The changes to lay over an answer to a request sent at `mark`:
    /// `operations` are the account's, in every state, oldest first.
    #[must_use]
    pub fn since(
        &self,
        account: AccountId,
        mark: ReadMark,
        operations: Vec<Operation>,
    ) -> UserChanges {
        let mut changes = UserChanges::default();
        for (_, _, what) in self
            .entries
            .iter()
            .filter(|(seq, a, _)| *a == account && *seq > mark.0)
        {
            match what {
                Finished::Change(kind) => changes.push(kind.clone(), State::Finished),
                Finished::Created(id) => {
                    changes.created.insert(id.clone());
                }
            }
        }
        for op in operations {
            let state = match op.state {
                OperationState::Pending => State::Waiting,
                OperationState::InFlight => State::InFlight,
                OperationState::Failed => continue,
            };
            changes.push(op.kind, state);
        }
        changes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    Finished,
    /// Will be sent, also if an attempt was made before: a change made
    /// elsewhere is then older than it.
    Waiting,
    InFlight,
}

#[derive(Debug)]
enum Change {
    Email(EmailChange),
    Mailbox(MailboxChange),
}

/// What the user changed and a server's answer may not show yet: finished
/// changes first, then those in the queue, each oldest first, which is the
/// order the server gets them in.
#[derive(Debug, Default)]
pub struct UserChanges {
    list: Vec<(Change, State)>,
    /// Positions in `list` of the changes of each email.
    emails: HashMap<RemoteEmailId, Vec<usize>>,
    /// Positions in `list` of the folder changes.
    folders: Vec<usize>,
    created: HashSet<RemoteMailboxId>,
}

/// Emails as the user should see them.
#[derive(Debug, Default)]
pub struct LaidOver {
    /// To be stored with these keywords and folders.
    pub emails: Vec<EmailSummary>,
    /// Deleted for good by the user: not to be stored, and removed if
    /// stored.
    pub gone: Vec<RemoteEmailId>,
    /// Those of both kinds where a change in flight or finished
    /// replaced what it answered. If the answer was the newer of the two,
    /// it shows a change made elsewhere, which no later list of changes
    /// needs to name; the next sync reads these emails again.
    pub hidden: Vec<RemoteEmailId>,
}

/// The server's folder list, and what its counts need to be read right.
#[derive(Debug, Clone, Copy)]
pub struct ServerFolders<'a> {
    pub mailboxes: &'a [RemoteMailbox],
    /// The emails with a change in the queue that were read from the server
    /// after the list.
    pub asked: &'a HashSet<RemoteEmailId>,
    /// Those of them the server has, as it holds them.
    pub states: &'a [EmailSummary],
}

/// A folder's total and unread counts.
pub type Counts = (Option<u32>, Option<u32>);

impl UserChanges {
    fn push(&mut self, kind: OperationKind, state: State) {
        let at = self.list.len();
        match kind {
            OperationKind::ChangeEmail { email, change } => {
                self.emails.entry(email).or_default().push(at);
                self.list.push((Change::Email(change), state));
            }
            OperationKind::ChangeMailbox { change } => {
                self.folders.push(at);
                self.list.push((Change::Mailbox(change), state));
            }
            _ => {}
        }
    }

    /// The emails that have a change of their own.
    pub fn emails(&self) -> impl Iterator<Item = &RemoteEmailId> {
        self.emails.keys()
    }

    /// Those of `emails` that have a change of their own.
    #[must_use]
    pub fn changed(&self, emails: &[RemoteEmailId]) -> Vec<RemoteEmailId> {
        emails
            .iter()
            .filter(|id| self.emails.contains_key(id))
            .cloned()
            .collect()
    }

    /// What the user changed about the folders themselves, to be applied
    /// again after the server's list was stored: names, places, shares and
    /// deletions. Never the mail in them: the stored emails already show
    /// every change in the order the user made it, and marking a folder read
    /// or emptying it once more would also catch what the user did later.
    #[must_use]
    pub fn folder_changes(&self) -> Vec<MailboxChange> {
        self.folder_list()
            .filter_map(|change| match change {
                MailboxChange::Update { .. }
                | MailboxChange::Share { .. }
                | MailboxChange::Destroy { .. } => Some(change.clone()),
                MailboxChange::Empty { children, .. } if !children.is_empty() => {
                    Some(MailboxChange::Destroy {
                        mailboxes: children.clone(),
                        emails: Vec::new(),
                    })
                }
                MailboxChange::Empty { .. } | MailboxChange::MarkRead { .. } => None,
            })
            .collect()
    }

    fn folder_list(&self) -> impl Iterator<Item = &MailboxChange> {
        self.folders
            .iter()
            .filter_map(|at| match self.list.get(*at) {
                Some((Change::Mailbox(change), _)) => Some(change),
                _ => None,
            })
    }

    /// True for a folder created for the user after the server's list was
    /// asked for, which therefore may lack it.
    #[must_use]
    pub fn created(&self, mailbox: &str) -> bool {
        self.created.iter().any(|m| m.0 == mailbox)
    }

    /// Applies the changes to emails as the server holds them. The stored
    /// counts of the folders already include the changes, so storing the
    /// result must leave them alone.
    #[must_use]
    pub fn lay_over(&self, emails: &[EmailSummary]) -> LaidOver {
        let mut laid = LaidOver::default();
        for email in emails {
            let mut email = email.clone();
            let (kept, hidden) = self.apply(&mut email);
            if hidden {
                laid.hidden.push(email.id.clone());
            }
            if kept {
                laid.emails.push(email);
            } else {
                laid.gone.push(email.id);
            }
        }
        laid
    }

    /// Applies the changes to one email. Returns whether it is kept, and
    /// whether a change in flight or finished altered it.
    fn apply(&self, email: &mut EmailSummary) -> (bool, bool) {
        let own = self.emails.get(&email.id).map_or(&[][..], Vec::as_slice);
        if own.is_empty() && self.folders.is_empty() {
            return (true, false);
        }
        let mut order: Vec<usize> = own.iter().chain(&self.folders).copied().collect();
        order.sort_unstable();
        let mut mailboxes: BTreeSet<RemoteMailboxId> = email.mailboxes.iter().cloned().collect();
        let before = mailboxes.clone();
        let (mut kept, mut hidden) = (true, false);
        for (at, (change, state)) in order
            .iter()
            .filter_map(|at| self.list.get(*at).map(|entry| (*at, entry)))
        {
            if matches!(change, Change::Mailbox(_)) && self.already_made(own, at, &mailboxes) {
                continue;
            }
            let was = (*state != State::Waiting && !hidden)
                .then(|| (email.keywords.clone(), mailboxes.clone()));
            kept = match change {
                Change::Email(change) => change.apply(&mut email.keywords, &mut mailboxes),
                Change::Mailbox(change) => apply_folder(change, email, &mut mailboxes),
            };
            hidden |= was.is_some_and(|(k, m)| !kept || k != email.keywords || m != mailboxes);
            if !kept {
                break;
            }
        }
        if mailboxes != before {
            email.mailboxes = mailboxes.into_iter().collect();
        }
        (kept, hidden)
    }

    /// Whether the server already made the folder change at `at` when it
    /// answered, told by the email's next move after it: the server makes
    /// changes in their order, so an answer that shows the move includes
    /// everything before. Then the folder change must not be made again: the
    /// move may have brought the email into the folder only later.
    fn already_made(
        &self,
        own: &[usize],
        at: usize,
        mailboxes: &BTreeSet<RemoteMailboxId>,
    ) -> bool {
        own.iter()
            .filter(|own| **own > at)
            .find_map(|own| match self.list.get(*own) {
                Some((Change::Email(EmailChange::Mailboxes { remove, add, .. }), _)) => {
                    Some((remove, add))
                }
                _ => None,
            })
            .is_some_and(|(remove, add)| {
                let mut left = remove.iter().filter(|m| *m != add).peekable();
                left.peek().is_some()
                    && mailboxes.contains(add)
                    && !left.any(|m| mailboxes.contains(m))
            })
    }

    /// The folder list to store: the server's, with counts that include the
    /// user's changes. `old` are the stored counts, `stored` tells whether
    /// the store holds an email.
    ///
    /// The server's counts describe its own state of every email, so each
    /// change moves them by what it does to the email as the server holds
    /// it (card ux-76). When that cannot be told, the stored counts stay,
    /// which already include every change, and the next sync takes the
    /// server's: the queue is followed by one whenever it changed something.
    #[must_use]
    pub fn folders(
        &self,
        server: &ServerFolders<'_>,
        old: &HashMap<RemoteMailboxId, Counts>,
        stored: impl Fn(&RemoteEmailId) -> bool,
    ) -> Vec<RemoteMailbox> {
        let moved = self
            .counts_comparable(server, stored)
            .then(|| self.count_moves(server.states));
        // What emptying takes from the server's count is not known, since
        // the store may not hold all of the folder's mail.
        let emptied: HashSet<&RemoteMailboxId> = self
            .folder_list()
            .filter_map(|change| match change {
                MailboxChange::Empty { mailbox, .. } => Some(mailbox),
                _ => None,
            })
            .collect();
        let plus = |count: Option<u32>, by: i64| {
            count.map(|n| u32::try_from((i64::from(n) + by).max(0)).unwrap_or(u32::MAX))
        };
        server
            .mailboxes
            .iter()
            .map(|m| {
                let mut m = m.clone();
                let kept = old.get(&m.id);
                match (moved.as_ref().filter(|_| !emptied.contains(&m.id)), kept) {
                    (None, Some((total, unread))) => {
                        m.total_emails = *total;
                        m.unread_emails = *unread;
                    }
                    (None, None) => {}
                    (Some(moved), kept) => {
                        let (total, unread) = moved.get(&m.id).copied().unwrap_or_default();
                        // A server that gives no count leaves the stored one.
                        m.total_emails =
                            plus(m.total_emails, total).or(kept.and_then(|counts| counts.0));
                        m.unread_emails =
                            plus(m.unread_emails, unread).or(kept.and_then(|counts| counts.1));
                    }
                }
                m
            })
            .collect()
    }

    /// Whether it is known, for every change, if the server's counts
    /// include it.
    fn counts_comparable(
        &self,
        server: &ServerFolders<'_>,
        stored: impl Fn(&RemoteEmailId) -> bool,
    ) -> bool {
        // Finished while the counts were on their way: before or after the
        // server counted.
        let finished = self.list.iter().any(|(change, state)| {
            *state == State::Finished
                && !matches!(
                    change,
                    Change::Mailbox(MailboxChange::Update { .. } | MailboxChange::Share { .. })
                )
        });
        // Marking a folder read changes the unread count of every folder its
        // mail is also in, by emails the store may not hold.
        let marked = self
            .folder_list()
            .any(|change| matches!(change, MailboxChange::MarkRead { .. }));
        if finished || marked {
            return false;
        }
        let states: HashMap<&RemoteEmailId, &EmailSummary> =
            server.states.iter().map(|e| (&e.id, e)).collect();
        self.emails
            .iter()
            .filter(|(id, _)| !on_computer(&id.0))
            .all(|(id, own)| {
                let own = || own.iter().filter_map(|at| self.list.get(*at));
                if !server.asked.contains(id) {
                    // Changed after the emails were read. One that was never
                    // stored here moved no count.
                    let destroyed = self.folder_list().any(|c| {
                        matches!(
                            c,
                            MailboxChange::Empty { .. } | MailboxChange::Destroy { .. }
                        )
                    }) || own()
                        .any(|(c, _)| matches!(c, Change::Email(EmailChange::Destroy)));
                    return !destroyed && !stored(id);
                }
                // In flight and already visible in the email: the server
                // may have carried it out before or after it counted.
                let flying: Vec<&EmailChange> = own()
                    .filter(|(_, state)| *state == State::InFlight)
                    .filter_map(|(change, _)| match change {
                        Change::Email(change) => Some(change),
                        Change::Mailbox(_) => None,
                    })
                    .collect();
                match states.get(id) {
                    None => flying.is_empty(),
                    Some(email) => flying.iter().all(|change| {
                        let mut keywords = email.keywords.clone();
                        let before: BTreeSet<_> = email.mailboxes.iter().cloned().collect();
                        let mut mailboxes = before.clone();
                        !change.apply(&mut keywords, &mut mailboxes)
                            || keywords != email.keywords
                            || mailboxes != before
                    }),
                }
            })
    }

    /// How the changes move the total and unread counts of each folder.
    fn count_moves(&self, states: &[EmailSummary]) -> HashMap<RemoteMailboxId, (i64, i64)> {
        let mut moves: HashMap<RemoteMailboxId, (i64, i64)> = HashMap::new();
        let mut add = |email: &EmailSummary, sign: i64| {
            let unread = i64::from(!email.keywords.contains(&Keyword::new(Keyword::SEEN)));
            for m in email.mailboxes.iter().collect::<BTreeSet<_>>() {
                let count = moves.entry(m.clone()).or_default();
                count.0 += sign;
                count.1 += sign * unread;
            }
        };
        for state in states {
            add(state, -1);
            let mut seen = state.clone();
            if self.apply(&mut seen).0 {
                add(&seen, 1);
            }
        }
        moves
    }
}

/// Applies a folder change to one email in `mailboxes`; false if it
/// deletes the email.
fn apply_folder(
    change: &MailboxChange,
    email: &mut EmailSummary,
    mailboxes: &mut BTreeSet<RemoteMailboxId>,
) -> bool {
    on_email(change, email.received_at, mailboxes)
        .is_none_or(|change| change.apply(&mut email.keywords, mailboxes))
}

/// What a folder change does to one email in `mailboxes`, if anything.
fn on_email(
    change: &MailboxChange,
    received_at: Option<i64>,
    mailboxes: &BTreeSet<RemoteMailboxId>,
) -> Option<EmailChange> {
    let old = |before: i64| received_at.is_none_or(|t| t < before);
    let left: Vec<&RemoteMailboxId> = match change {
        MailboxChange::MarkRead { mailbox, before } => {
            return (mailboxes.contains(mailbox) && old(*before)).then(|| EmailChange::Keyword {
                keyword: Keyword::new(Keyword::SEEN),
                set: true,
            });
        }
        MailboxChange::Empty {
            mailbox,
            before,
            children,
            ..
        } => children
            .iter()
            .chain(old(*before).then_some(mailbox))
            .collect(),
        MailboxChange::Destroy { mailboxes, .. } => mailboxes.iter().collect(),
        MailboxChange::Update { .. } | MailboxChange::Share { .. } => return None,
    };
    if !left.iter().any(|m| mailboxes.contains(*m)) {
        return None;
    }
    Some(match mailboxes.iter().find(|m| !left.contains(m)) {
        Some(stays) => EmailChange::Mailboxes {
            remove: left.into_iter().cloned().collect(),
            add: stays.clone(),
            replace: false,
        },
        None => EmailChange::Destroy,
    })
}

/// A stored email, as far as the user's changes touch it.
#[derive(Debug, Clone)]
pub struct StoredState {
    pub keywords: BTreeSet<Keyword>,
    pub mailboxes: BTreeSet<RemoteMailboxId>,
    pub received_at: Option<i64>,
}

/// The changes to make to a stored email to undo a refused one (`undo`)
/// while `operations`, the account's, still wait or are in flight. The email
/// first goes back through its later moves, so that a change of a whole
/// folder finds it where it was; after the undo, each operation is made
/// again, oldest first. `Store::undo_email_change` applies them.
#[must_use]
pub fn undo_changes(
    email: &RemoteEmailId,
    mut state: StoredState,
    undo: &[EmailChange],
    operations: &[Operation],
) -> Vec<EmailChange> {
    let waiting = || {
        operations
            .iter()
            .filter(|op| op.state != OperationState::Failed)
    };
    let moves_back = waiting().rev().filter_map(|op| match &op.kind {
        OperationKind::ChangeEmail { email: e, change }
            if e == email && matches!(change, EmailChange::Mailboxes { .. }) =>
        {
            Some(change.undo())
        }
        _ => None,
    });
    let mut made: Vec<EmailChange> = moves_back.flatten().chain(undo.iter().cloned()).collect();
    for change in &made {
        change.apply(&mut state.keywords, &mut state.mailboxes);
    }
    for op in waiting() {
        let change = match &op.kind {
            OperationKind::ChangeEmail { email: e, change } if e == email => Some(change.clone()),
            OperationKind::ChangeMailbox { change } => {
                on_email(change, state.received_at, &state.mailboxes)
            }
            _ => None,
        };
        if let Some(change) = change {
            let kept = change.apply(&mut state.keywords, &mut state.mailboxes);
            made.push(change);
            if !kept {
                break;
            }
        }
    }
    made
}
