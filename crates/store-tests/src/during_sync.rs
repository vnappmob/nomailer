//! A sync and the operation queue running at the same time (card ux-129):
//! nobody who reads the store sees an email in the state before a change
//! the user made, whatever the moment the server carries it out.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};

use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailChange, EmailPage, EmailSummary, Keyword,
    MailBackend, MailCapabilities, MailError, MailboxChange, MailboxRole, PageRequest,
    RemoteEmailId, RemoteMailbox, RemoteMailboxId, Removed, SyncScope, SyncScopeKind, SyncToken,
};
use nomailer_core::model::{AccountId, ListSort, OperationKind, OperationState};
use nomailer_core::queue;
use nomailer_core::shell::Store;
use nomailer_core::sync::{load_older, sync_account};

use crate::{TestClock, account, email, local, mailbox, now, rid, threaded};

fn folder(id: &str) -> RemoteMailboxId {
    RemoteMailboxId(id.into())
}

/// The mail on the server, with the number of the last change of each email.
#[derive(Default)]
struct Mail {
    folders: Vec<RemoteMailbox>,
    emails: BTreeMap<String, (EmailSummary, u64)>,
    gone: Vec<(String, u64)>,
    changes: u64,
    /// The last change in each folder, an email leaving it included.
    folder_changes: BTreeMap<RemoteMailboxId, u64>,
    /// An email gets a new id when it changes folder, as on IMAP.
    renumbers: bool,
}

impl Mail {
    /// Inbox `a`, Projects `h` and Deleted Items `t`, with five emails.
    fn new() -> Self {
        let mut mail = Self {
            folders: vec![
                mailbox("a", "Inbox", Some(MailboxRole::Inbox)),
                mailbox("h", "Projects", None),
                mailbox("t", "Deleted Items", Some(MailboxRole::Trash)),
            ],
            ..Self::default()
        };
        for (id, at, folder, seen) in [
            ("e1", 100, "a", false),
            ("e2", 200, "a", false),
            ("e3", 300, "a", true),
            ("h1", 150, "h", false),
            ("t1", 50, "t", false),
        ] {
            mail.put(threaded(email(id, &[folder], Some(at), seen), id));
        }
        mail
    }

    fn put(&mut self, email: EmailSummary) {
        self.changes += 1;
        self.touch(&email.mailboxes);
        self.emails
            .insert(email.id.0.clone(), (email, self.changes));
    }

    fn touch(&mut self, folders: &[RemoteMailboxId]) {
        for f in folders {
            self.folder_changes.insert(f.clone(), self.changes);
        }
    }

    /// Changes the emails `which` selects; those left in no folder go.
    fn edit(
        &mut self,
        which: impl Fn(&EmailSummary) -> bool,
        change: impl Fn(&mut BTreeSet<Keyword>, &mut BTreeSet<RemoteMailboxId>) -> bool,
    ) {
        let found: Vec<EmailSummary> = self
            .emails
            .values()
            .map(|(e, _)| e.clone())
            .filter(which)
            .collect();
        for mut email in found {
            let mut mailboxes = email.mailboxes.iter().cloned().collect();
            let old = email.clone();
            let kept = change(&mut email.keywords, &mut mailboxes) && !mailboxes.is_empty();
            let moved = mailboxes != old.mailboxes.iter().cloned().collect();
            if !kept || (moved && self.renumbers) {
                self.changes += 1;
                self.emails.remove(&old.id.0);
                self.gone.push((old.id.0, self.changes));
                email.id = rid(&format!("n{}", self.changes));
            }
            if kept {
                email.mailboxes = mailboxes.into_iter().collect();
                self.put(email);
            }
            self.touch(&old.mailboxes);
        }
    }

    fn carry_out(&mut self, kind: &OperationKind) {
        match kind {
            OperationKind::ChangeEmail { email, change } => {
                self.edit(|e| e.id == *email, |k, m| change.apply(k, m));
            }
            OperationKind::ChangeMailbox { change } => match change {
                MailboxChange::MarkRead { mailbox, before } => self.edit(
                    |e| e.mailboxes.contains(mailbox) && e.received_at < Some(*before),
                    |k, _| {
                        k.insert(Keyword::new(Keyword::SEEN));
                        true
                    },
                ),
                MailboxChange::Empty {
                    mailbox, before, ..
                } => self.edit(
                    |e| e.mailboxes.contains(mailbox) && e.received_at < Some(*before),
                    |_, m| {
                        m.remove(mailbox);
                        true
                    },
                ),
                MailboxChange::Destroy { mailboxes, .. } => {
                    self.edit(
                        |e| e.mailboxes.iter().any(|m| mailboxes.contains(m)),
                        |_, m| {
                            m.retain(|m| !mailboxes.contains(m));
                            true
                        },
                    );
                    self.folders.retain(|f| !mailboxes.contains(&f.id));
                }
                MailboxChange::Update {
                    mailbox,
                    name,
                    parent,
                } => {
                    for f in self.folders.iter_mut().filter(|f| f.id == *mailbox) {
                        f.name.clone_from(name);
                        f.parent.clone_from(parent);
                    }
                }
                MailboxChange::Share { .. } => {}
            },
            _ => {}
        }
    }

    fn counted(&self) -> Vec<RemoteMailbox> {
        let mut folders = self.folders.clone();
        for f in &mut folders {
            let here = self
                .emails
                .values()
                .filter(|(e, _)| e.mailboxes.contains(&f.id));
            let (mut total, mut unread) = (0, 0);
            for (e, _) in here {
                total += 1;
                unread += u32::from(!e.keywords.contains(&Keyword::new(Keyword::SEEN)));
            }
            f.total_emails = Some(total);
            f.unread_emails = Some(unread);
        }
        folders
    }

    /// The mail as [`seen`] shows a store that agrees with this server.
    fn seen(&self) -> Vec<String> {
        let mut rows = Vec::new();
        for f in self.counted() {
            rows.push(row(&f.name, f.total_emails, f.unread_emails));
            for (e, _) in self
                .emails
                .values()
                .filter(|(e, _)| e.mailboxes.contains(&f.id))
            {
                let unread = !e.keywords.contains(&Keyword::new(Keyword::SEEN));
                let flagged = e.keywords.contains(&Keyword::new(Keyword::FLAGGED));
                let id = e.subject.as_deref().unwrap().replace("Subject ", "");
                rows.push(format!("{}/{id} {unread} {flagged}", f.name));
            }
        }
        rows.sort();
        rows
    }
}

fn row(name: &str, total: Option<u32>, unread: Option<u32>) -> String {
    format!("{name}: {total:?} {unread:?}")
}

/// What a reader of the store sees: every folder with its counts and mail.
fn seen<S: Store>(store: &S, account: AccountId) -> Vec<String> {
    let mut rows = Vec::new();
    for m in store.mailboxes(account).unwrap() {
        rows.push(row(&m.name, m.total, m.unread));
        for e in store
            .emails_in_mailbox(m.id, ListSort::default(), 0, 50)
            .unwrap()
        {
            let id = e.subject.as_deref().unwrap().replace("Subject ", "");
            rows.push(format!(
                "{}/{id} {} {}",
                m.name,
                e.is_unread(),
                e.is_flagged()
            ));
        }
    }
    rows.sort();
    rows
}

/// A server that computes each answer from its mail, calling `before` first
/// and `after` while the answer is on its way, with the request's number.
struct Live<'a> {
    caps: MailCapabilities,
    mail: &'a RefCell<Mail>,
    requests: usize,
    before: Box<dyn Fn(usize) + 'a>,
    after: Box<dyn Fn(usize) + 'a>,
    /// Ids this server cannot read, as those of another protocol.
    foreign: Vec<RemoteEmailId>,
}

impl<'a> Live<'a> {
    fn new(mail: &'a RefCell<Mail>, scope: SyncScopeKind) -> Self {
        Self {
            caps: MailCapabilities {
                mailboxes: true,
                email_in_several_mailboxes: scope == SyncScopeKind::Account,
                sync_scope: scope,
                change_tracking: ChangeTracking::Exact,
                custom_keywords: true,
                stable_mailbox_ids: true,
                server_preview: true,
                server_threads: true,
                server_search: false,
                list_by_date: true,
                list_ids: false,
            },
            mail,
            requests: 0,
            before: Box::new(|_| {}),
            after: Box::new(|_| {}),
            foreign: Vec::new(),
        }
    }

    fn answer<T>(&mut self, read: impl FnOnce(&Mail) -> T) -> T {
        self.requests += 1;
        (self.before)(self.requests);
        let answer = read(&self.mail.borrow());
        (self.after)(self.requests);
        answer
    }
}

impl MailBackend for Live<'_> {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        Ok(self.answer(Mail::counted))
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        let emails = self.answer(|mail| {
            let mut emails: Vec<EmailSummary> = mail
                .emails
                .values()
                .map(|(e, _)| e.clone())
                .filter(|e| e.mailboxes.contains(mailbox))
                .collect();
            emails.sort_by_key(|e| std::cmp::Reverse(e.received_at));
            emails.truncate(page.limit as usize);
            emails
        });
        Ok(EmailPage {
            emails,
            next: None,
            total: None,
        })
    }

    async fn list_before(
        &mut self,
        mailbox: &RemoteMailboxId,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<EmailSummary>, MailError> {
        let page = PageRequest { limit, after: None };
        let mut emails = self.list_emails(mailbox, &page).await?.emails;
        emails.retain(|e| before.is_none_or(|t| e.received_at.is_some_and(|at| at <= t)));
        Ok(emails)
    }

    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        if ids.iter().any(|id| self.foreign.contains(id)) {
            return Err(MailError::InvalidReference(
                "not an id of this server".into(),
            ));
        }
        Ok(self.answer(|mail| {
            ids.iter()
                .filter_map(|id| mail.emails.get(&id.0))
                .map(|(e, _)| e.clone())
                .collect()
        }))
    }

    async fn fetch_raw(&mut self, _id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        Err(MailError::Unsupported("test"))
    }

    async fn current_state(&mut self, _scope: &SyncScope) -> Result<SyncToken, MailError> {
        Ok(SyncToken(self.answer(|mail| mail.changes).to_string()))
    }

    async fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        let since: u64 = since.0.parse().unwrap();
        Ok(ChangesOutcome::Changes(self.answer(|mail| {
            let here = |e: &EmailSummary| match scope {
                SyncScope::Account => true,
                SyncScope::Mailbox(m) => e.mailboxes.contains(m),
            };
            let shown = || mail.emails.values().filter(|(e, _)| here(e));
            Changes {
                created: Vec::new(),
                updated: shown()
                    .filter(|(_, at)| *at > since)
                    .map(|(e, _)| e.id.clone())
                    .collect(),
                removed: match scope {
                    SyncScope::Account => Removed::Listed(
                        mail.gone
                            .iter()
                            .filter(|(_, at)| *at > since)
                            .map(|(id, _)| rid(id))
                            .collect(),
                    ),
                    // The folder's state is unchanged: nothing to compare.
                    SyncScope::Mailbox(m)
                        if mail.folder_changes.get(m).copied().unwrap_or(0) <= since =>
                    {
                        Removed::Listed(Vec::new())
                    }
                    SyncScope::Mailbox(_) => {
                        Removed::AllExcept(shown().map(|(e, _)| e.id.clone()).collect())
                    }
                },
                new_state: SyncToken(mail.changes.to_string()),
            }
        })))
    }
}

/// The user's changes to try, each to the freshly synced mail of
/// [`Mail::new`].
const CASES: [&str; 9] = [
    "read",
    "flag",
    "move",
    "delete",
    "destroy",
    "mark read",
    "empty",
    "rename",
    "drop",
];

fn make_change<S: Store>(store: &S, account: AccountId, case: &str) {
    let e = |id: &str| store.emails_by_remote(account, &[rid(id)]).unwrap()[0].id;
    let queue_folder = |change: &MailboxChange| {
        store.queue_mailbox_change(account, change, 1_000).unwrap();
    };
    let shift = |id: &str, from: &str, to: &str| {
        let (from, to) = (local(store, account, from), local(store, account, to));
        queue::move_email(store, &TestClock, e(id), Some(from), to).unwrap();
    };
    match case {
        "read" => queue::set_keyword(store, &TestClock, e("e1"), Keyword::SEEN, true).unwrap(),
        "flag" => queue::set_keyword(store, &TestClock, e("e1"), Keyword::FLAGGED, true).unwrap(),
        "move" => shift("e1", "a", "h"),
        "delete" => queue::delete_email(store, &TestClock, e("e1")).unwrap(),
        "destroy" => queue::destroy_email(store, &TestClock, e("t1")).unwrap(),
        "mark read" => queue_folder(&MailboxChange::MarkRead {
            mailbox: folder("a"),
            before: 1_000,
        }),
        "empty" => queue_folder(&MailboxChange::Empty {
            mailbox: folder("t"),
            before: 1_000,
            children: Vec::new(),
            emails: Vec::new(),
        }),
        "rename" => queue_folder(&MailboxChange::Update {
            mailbox: folder("h"),
            name: "Renamed".into(),
            parent: None,
        }),
        "drop" => queue_folder(&MailboxChange::Destroy {
            mailboxes: vec![folder("h")],
            emails: Vec::new(),
        }),
        "h1 to inbox" => shift("h1", "h", "a"),
        "t1 to inbox" => shift("t1", "t", "a"),
        "m1 leaves projects" => shift("m1", "h", "a"),
        _ => unreachable!("{case}"),
    }
}

/// When the queue sends the change, seen from one request of the sync.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Timing {
    /// Not during this sync.
    Waits,
    /// The server has it when it answers; the queue learns so afterwards.
    AnswerIncludesIt,
    /// The server carries it out after it answered, and the queue is told
    /// before the answer is stored.
    AnswerIsOlder,
    /// As above, but the queue is told only after the next answer.
    FinishedLater,
    /// As above, but the queue is told only after the sync.
    FinishedAfterwards,
}

const TIMINGS: [Timing; 5] = [
    Timing::Waits,
    Timing::AnswerIncludesIt,
    Timing::AnswerIsOlder,
    Timing::FinishedLater,
    Timing::FinishedAfterwards,
];

fn begin<S: Store>(store: &S, account: AccountId) {
    for op in store.operations(account).unwrap() {
        store.begin_attempt(op.id).unwrap();
    }
}

fn carry_out<S: Store>(store: &S, account: AccountId, mail: &RefCell<Mail>) {
    for op in store.operations(account).unwrap() {
        mail.borrow_mut().carry_out(&op.kind);
    }
}

fn finish<S: Store>(store: &S, account: AccountId) {
    for op in store.operations(account).unwrap() {
        store.finish_operation(op.id).unwrap();
    }
}

/// Synced mail with the change `case` queued. The server marked `e1`,
/// `h1` and `t1` as answered since, so the next sync reads them again.
fn changed<S: Store>(store: &S, scope: SyncScopeKind, case: &str) -> (AccountId, RefCell<Mail>) {
    let account = account(store);
    let mail = RefCell::new(Mail::new());
    if scope == SyncScopeKind::Account {
        // In two folders.
        let both = email("m1", &["a", "h"], Some(120), false);
        mail.borrow_mut().put(threaded(both, "m1"));
    }
    now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
    assert_eq!(seen(store, account), mail.borrow().seen());
    mail.borrow_mut().edit(
        |e| ["e1", "h1", "t1"].contains(&e.id.0.as_str()),
        |k, _| {
            k.insert(Keyword::new("$answered"));
            true
        },
    );
    make_change(store, account, case);
    (account, mail)
}

/// Runs a sync in which the change is sent at the `at`-th request as
/// `timing` says. `watch` runs while each answer is on its way, `elsewhere`
/// right after the server carried the change out. Returns the number of
/// requests.
fn sync_meanwhile<S: Store>(
    store: &S,
    account: AccountId,
    mail: &RefCell<Mail>,
    (scope, timing, at): (SyncScopeKind, Timing, usize),
    watch: &dyn Fn(usize),
    elsewhere: &dyn Fn(),
) -> usize {
    let send = || {
        carry_out(store, account, mail);
        elsewhere();
    };
    let mut server = Live::new(mail, scope);
    server.before = Box::new(|n| {
        if n == at && timing != Timing::Waits {
            begin(store, account);
            if timing == Timing::AnswerIncludesIt {
                send();
            }
        }
    });
    server.after = Box::new(|n| {
        watch(n);
        if n == at && !matches!(timing, Timing::Waits | Timing::AnswerIncludesIt) {
            send();
        }
        if (n == at && matches!(timing, Timing::AnswerIsOlder | Timing::AnswerIncludesIt))
            || (n == at + 1 && timing == Timing::FinishedLater)
        {
            finish(store, account);
        }
        watch(n);
    });
    now(sync_account(&mut server, store, account)).unwrap();
    server.requests
}

/// Calls `check` for every scope, change and timing, at every request a
/// sync makes; `check` returns how many it made.
fn every_moment(mut check: impl FnMut(&str, (SyncScopeKind, Timing, usize)) -> usize) {
    for scope in [SyncScopeKind::Account, SyncScopeKind::PerMailbox] {
        for case in CASES {
            for timing in TIMINGS {
                let mut at = 1;
                loop {
                    let requests = check(case, (scope, timing, at));
                    assert!(requests > 1);
                    if at >= requests || timing == Timing::Waits {
                        break;
                    }
                    at += 1;
                }
            }
        }
    }
}

/// Rows and folder counts stay as the user left them at every moment of a
/// sync, whenever the queue sends the change; the next sync agrees with the
/// server.
pub fn no_reader_sees_the_state_before_a_change<S: Store>(store: &S) {
    every_moment(|case, when| {
        let (account, mail) = changed(store, when.0, case);
        let wanted = seen(store, account);
        let requests = sync_meanwhile(
            store,
            account,
            &mail,
            when,
            &|n| assert_eq!(seen(store, account), wanted, "{case} {when:?}, request {n}"),
            &|| {},
        );
        assert_eq!(seen(store, account), wanted, "{case} {when:?}, stored");
        // The queue is followed by a sync whenever it changed something.
        begin(store, account);
        if when.1 == Timing::Waits {
            carry_out(store, account, &mail);
        }
        finish(store, account);
        now(sync_account(&mut Live::new(&mail, when.0), store, account)).unwrap();
        assert_eq!(seen(store, account), wanted, "{case} {when:?}, next sync");
        assert_eq!(mail.borrow().seen(), wanted, "{case} {when:?}, server");
        requests
    });
}

/// Another device changes the same mail right after the server carried out
/// the user's change. The user's own may hide it during that sync; the next
/// one shows what the server holds.
pub fn a_change_made_elsewhere_afterwards_wins<S: Store>(store: &S) {
    every_moment(|case, when| {
        let (account, mail) = changed(store, when.0, case);
        let elsewhere = || {
            mail.borrow_mut().edit(
                |e| e.id == rid("e1"),
                |keywords, mailboxes| {
                    keywords.clear();
                    *mailboxes = BTreeSet::from([folder("a")]);
                    true
                },
            );
        };
        let requests = sync_meanwhile(store, account, &mail, when, &|_| {}, &elsewhere);
        begin(store, account);
        if when.1 == Timing::Waits {
            carry_out(store, account, &mail);
            elsewhere();
        }
        finish(store, account);
        now(sync_account(&mut Live::new(&mail, when.0), store, account)).unwrap();
        assert_eq!(
            seen(store, account),
            mail.borrow().seen(),
            "{case} {when:?}"
        );
        requests
    });
}

/// A folder the queue creates while the server's folder list, which lacks
/// it, is on its way stays, with the mail moved into it.
pub fn a_folder_created_during_a_sync_is_kept<S: Store>(store: &S) {
    for scope in [SyncScopeKind::Account, SyncScopeKind::PerMailbox] {
        let account = account(store);
        let mail = RefCell::new(Mail::new());
        now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
        let temp = queue::create_mailbox(store, &TestClock, account, "New", None).unwrap();
        let e1 = store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].id;
        let inbox = local(store, account, "a");
        queue::move_email(store, &TestClock, e1, Some(inbox), temp.id).unwrap();
        let wanted = seen(store, account);
        let done = Cell::new(false);
        let mut server = Live::new(&mail, scope);
        server.after = Box::new(|_| {
            if !done.replace(true) {
                let created = mailbox("n", "New", None);
                mail.borrow_mut().folders.push(created.clone());
                store
                    .complete_mailbox_creation(account, &temp.remote_id, &created)
                    .unwrap();
            }
        });
        now(sync_account(&mut server, store, account)).unwrap();
        drop(server);
        assert_eq!(seen(store, account), wanted, "{scope:?}");
    }
}

/// An operation deleted without having been in flight was dismissed or
/// replaced: the server never carried it out, so its answer is shown.
pub fn a_dismissed_change_is_not_laid_over_an_answer<S: Store>(store: &S) {
    let (account, mail) = changed(store, SyncScopeKind::Account, "read");
    for op in store.operations(account).unwrap() {
        store.begin_attempt(op.id).unwrap();
        store.fail_operation(op.id, "refused").unwrap();
    }
    let mut server = Live::new(&mail, SyncScopeKind::Account);
    server.after = Box::new(|n| {
        if n == 1 {
            finish(store, account);
        }
    });
    now(sync_account(&mut server, store, account)).unwrap();
    drop(server);
    assert_eq!(seen(store, account), mail.borrow().seen());
}

/// Scrolling to older mail: the page was read before the server carried
/// out the change and is stored after the queue finished it.
pub fn older_pages_do_not_undo_a_finished_change<S: Store>(store: &S) {
    for change in [
        EmailChange::Keyword {
            keyword: Keyword::new(Keyword::SEEN),
            set: true,
        },
        EmailChange::Mailboxes {
            remove: vec![folder("a")],
            add: folder("t"),
            replace: true,
        },
    ] {
        let account = account(store);
        let mail = RefCell::new(Mail::new());
        now(sync_account(
            &mut Live::new(&mail, SyncScopeKind::Account),
            store,
            account,
        ))
        .unwrap();
        let inbox = local(store, account, "a");
        store.set_mailbox_listing(inbox, Some(300), false).unwrap();
        store
            .queue_email_change(account, &rid("e1"), &change, 1_000)
            .unwrap();
        let wanted = seen(store, account);
        let mut server = Live::new(&mail, SyncScopeKind::Account);
        server.after = Box::new(|_| {
            begin(store, account);
            finish(store, account);
        });
        now(load_older(&mut server, store, inbox)).unwrap();
        assert!(server.requests > 0);
        drop(server);
        assert_eq!(seen(store, account), wanted);
    }
}

fn ids(ids: &[&str]) -> Vec<RemoteEmailId> {
    ids.iter().map(|id| rid(id)).collect()
}

/// Several changes wait at once, those of folders between those of emails:
/// each one acts on what the earlier ones left, not on what came after it.
pub fn queued_changes_are_laid_over_in_their_order<S: Store>(store: &S) {
    let unread = |store: &S, account| {
        let e1 = store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].id;
        queue::set_keyword(store, &TestClock, e1, Keyword::SEEN, false).unwrap();
    };
    let to_inbox = |store: &S, account| {
        let t1 = store.emails_by_remote(account, &[rid("t1")]).unwrap()[0].id;
        let (from, to) = (local(store, account, "t"), local(store, account, "a"));
        queue::move_email(store, &TestClock, t1, Some(from), to).unwrap();
    };
    let leave_other = |store: &S, account| {
        let m1 = store.emails_by_remote(account, &[rid("m1")]).unwrap()[0].id;
        let (from, to) = (local(store, account, "h"), local(store, account, "a"));
        queue::move_email(store, &TestClock, m1, Some(from), to).unwrap();
    };
    for scope in [SyncScopeKind::Account, SyncScopeKind::PerMailbox] {
        for changes in [
            &["empty", "delete"][..],
            &["delete", "empty"],
            &["mark read", "unread"],
            &["unread", "mark read"],
            &["to inbox", "empty"],
            &["to inbox", "mark read"],
            &["mark read", "to inbox"],
            &["mark read", "delete"],
            &["delete", "mark read"],
            &["move", "drop"],
            &["rename", "move"],
            // The second mark does not cover the email that left.
            &["mark read", "move", "mark read"],
            // The email was in the marked folder before it left the other.
            &["mark read", "leave other"],
        ] {
            if scope == SyncScopeKind::PerMailbox && changes.contains(&"leave other") {
                continue;
            }
            for timing in [
                Timing::Waits,
                Timing::AnswerIncludesIt,
                Timing::AnswerIsOlder,
            ] {
                let mut at = 1;
                loop {
                    let (account, mail) = changed(store, scope, "flag");
                    for change in changes {
                        match *change {
                            "unread" => unread(store, account),
                            "to inbox" => to_inbox(store, account),
                            "leave other" => leave_other(store, account),
                            other => make_change(store, account, other),
                        }
                    }
                    let when = (scope, timing, at);
                    let wanted = seen(store, account);
                    let requests = sync_meanwhile(
                        store,
                        account,
                        &mail,
                        when,
                        &|n| {
                            assert_eq!(
                                seen(store, account),
                                wanted,
                                "{changes:?} {when:?}, request {n}"
                            );
                        },
                        &|| {},
                    );
                    assert_eq!(seen(store, account), wanted, "{changes:?} {when:?}, stored");
                    begin(store, account);
                    if timing == Timing::Waits {
                        carry_out(store, account, &mail);
                    }
                    finish(store, account);
                    now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
                    assert_eq!(seen(store, account), wanted, "{changes:?} {when:?}, next");
                    assert_eq!(mail.borrow().seen(), wanted, "{changes:?} {when:?}, server");
                    if at >= requests || timing == Timing::Waits {
                        break;
                    }
                    at += 1;
                }
            }
        }
    }
}

/// On a server that gives a moved email a new id, the email is listed once
/// after the next sync, whenever the queue sent the move.
pub fn a_moved_email_with_a_new_id_is_listed_once<S: Store>(store: &S) {
    for case in ["move", "delete", "destroy", "empty"] {
        for timing in TIMINGS {
            let mut at = 1;
            loop {
                let when = (SyncScopeKind::PerMailbox, timing, at);
                let (account, mail) = changed(store, when.0, case);
                mail.borrow_mut().renumbers = true;
                let requests = sync_meanwhile(store, account, &mail, when, &|_| {}, &|| {});
                begin(store, account);
                if timing == Timing::Waits {
                    carry_out(store, account, &mail);
                }
                finish(store, account);
                now(sync_account(&mut Live::new(&mail, when.0), store, account)).unwrap();
                assert_eq!(
                    seen(store, account),
                    mail.borrow().seen(),
                    "{case} {when:?}"
                );
                if at >= requests || timing == Timing::Waits {
                    break;
                }
                at += 1;
            }
        }
    }
}

/// Records `e1` and `h1` as emails whose answer a change in flight hid.
fn hide<S: Store>(store: &S, account: AccountId) {
    let set = |id: &str| {
        let email = store.emails_by_remote(account, &[rid(id)]).unwrap()[0].id;
        queue::set_keyword(store, &TestClock, email, Keyword::SEEN, true).unwrap();
    };
    set("e1");
    set("h1");
    begin(store, account);
    let asked = store.begin_server_read().unwrap();
    store
        .store_server_emails(
            account,
            &[
                email("e1", &["a"], Some(100), false),
                email("h1", &["h"], Some(150), false),
            ],
            asked,
        )
        .unwrap();
    store.end_server_read(asked);
    finish(store, account);
    assert_eq!(hidden(store, account), ids(&["e1", "h1"]));
}

fn hidden<S: Store>(store: &S, account: AccountId) -> Vec<RemoteEmailId> {
    let now = store.begin_server_read().unwrap();
    let mut found = store.hidden_emails(account, now).unwrap();
    store.end_server_read(now);
    found.sort();
    found
}

/// The emails to read again go with the server ids they name.
pub fn emails_to_read_again_go_with_the_accounts_mail<S: Store>(store: &S) {
    use nomailer_core::account_change::{self, RebuildPlan};
    let forgets: [&dyn Fn(AccountId); 4] = [
        &|a| store.clear_emails(a).unwrap(),
        &|a| account_change::rebuild(store, a, &RebuildPlan::default()).unwrap(),
        &|a| store.restart_downloads(a, None, None).unwrap(),
        &|a| store.delete_account(a).unwrap(),
    ];
    for (n, forget) in forgets.iter().enumerate() {
        let (account, _) = changed(store, SyncScopeKind::Account, "flag");
        let (other, _) = changed(store, SyncScopeKind::Account, "flag");
        hide(store, account);
        hide(store, other);
        forget(account);
        assert!(hidden(store, account).is_empty(), "{n}");
        assert_eq!(hidden(store, other), ids(&["e1", "h1"]), "{n}");
    }
}

/// An id the server cannot read does not fail the sync, nor keep the
/// others from being read again.
pub fn an_id_the_server_cannot_read_does_not_stop_a_sync<S: Store>(store: &S) {
    for scope in [SyncScopeKind::Account, SyncScopeKind::PerMailbox] {
        let account = account(store);
        let mail = RefCell::new(Mail::new());
        now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
        hide(store, account);
        let mut server = Live::new(&mail, scope);
        server.foreign = ids(&["h1"]);
        now(sync_account(&mut server, store, account)).unwrap();
        drop(server);
        assert!(hidden(store, account).is_empty(), "{scope:?}");
        let e1 = &store.emails_by_remote(account, &[rid("e1")]).unwrap()[0];
        assert!(e1.is_unread(), "{scope:?}");
    }
}

/// A change undone without the server's answer is checked by the next sync.
pub fn a_change_undone_blindly_is_read_again<S: Store>(store: &S) {
    let account = account(store);
    let mail = RefCell::new(Mail::new());
    let scope = SyncScopeKind::Account;
    now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
    store
        .undo_email_change(
            account,
            &rid("e1"),
            &[EmailChange::Keyword {
                keyword: Keyword::new(Keyword::SEEN),
                set: true,
            }],
        )
        .unwrap();
    assert_eq!(hidden(store, account), ids(&["e1"]));
    now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
    assert!(store.emails_by_remote(account, &[rid("e1")]).unwrap()[0].is_unread());
}

/// Undoing a refused change without the server's answer keeps every later
/// change that still waits, those of whole folders included, in their order.
pub fn a_change_undone_blindly_keeps_the_later_ones<S: Store>(store: &S) {
    for changes in [
        // The first one is refused.
        &["read", "mark read"][..],
        &["read", "move", "mark read"],
        &["read", "mark read", "move"],
        &["read", "mark read", "move", "drop"],
        &["move", "mark read", "delete"],
        &["h1 to inbox", "mark read"],
        &["h1 to inbox", "drop"],
        &["t1 to inbox", "empty"],
        &["m1 leaves projects", "drop"],
        &["flag", "mark read", "rename"],
    ] {
        let (account, mail) = changed(store, SyncScopeKind::Account, changes[0]);
        for case in &changes[1..] {
            make_change(store, account, case);
        }
        let refused = store.operations(account).unwrap().remove(0);
        store.begin_attempt(refused.id).unwrap();
        store.fail_operation(refused.id, "refused").unwrap();
        let OperationKind::ChangeEmail { email, change } = &refused.kind else {
            unreachable!("{changes:?}");
        };
        store
            .undo_email_change(account, email, &change.undo())
            .unwrap();
        for op in &store.operations(account).unwrap()[1..] {
            mail.borrow_mut().carry_out(&op.kind);
        }
        // Not known any more: whether the email was unread before the folder
        // was marked, and that it was in both folders before the move. The
        // sync below reads it again.
        let guessed = [["h1 to inbox", "mark read"], ["m1 leaves projects", "drop"]];
        if !guessed.iter().any(|g| changes == g) {
            assert_eq!(seen(store, account), mail.borrow().seen(), "{changes:?}");
        }
        for op in &store.operations(account).unwrap()[1..] {
            store.begin_attempt(op.id).unwrap();
            store.finish_operation(op.id).unwrap();
        }
        let scope = SyncScopeKind::Account;
        now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
        assert_eq!(
            seen(store, account),
            mail.borrow().seen(),
            "{changes:?}, next"
        );
    }
}

/// An email deleted elsewhere while a change of it waits is kept for that
/// change, and goes once the change is settled, although its folder does not
/// change again.
pub fn an_email_deleted_elsewhere_goes_after_its_change<S: Store>(store: &S) {
    for syncs_while_waiting in [1, 3] {
        let scope = SyncScopeKind::PerMailbox;
        let (account, mail) = changed(store, scope, "flag");
        mail.borrow_mut().edit(|e| e.id == rid("e1"), |_, _| false);
        let sync = || now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
        for _ in 0..syncs_while_waiting {
            sync();
            let kept = store.email_by_remote(account, &rid("e1")).unwrap();
            assert!(kept.is_some(), "{syncs_while_waiting}");
        }
        begin(store, account);
        finish(store, account);
        sync();
        assert_eq!(
            seen(store, account),
            mail.borrow().seen(),
            "{syncs_while_waiting}"
        );
    }
}

/// A small generator with a fixed seed (xorshift).
struct Dice(Cell<u64>);

impl Dice {
    fn roll(&self, sides: u64) -> u64 {
        let mut x = self.0.get();
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0.set(x);
        (x >> 11) % sides
    }
}

/// One change of the user, chosen at random; some are refused, for example
/// deleting what is already in Deleted Items.
fn random_change<S: Store>(store: &S, account: AccountId, dice: &Dice) {
    let folders = store.mailboxes(account).unwrap();
    let remote = |id: &str| folders.iter().find(|m| m.remote_id.0 == id);
    let any = |n: usize| usize::try_from(dice.roll(n as u64)).unwrap();
    let queue_folder = |change: &MailboxChange| {
        store.queue_mailbox_change(account, change, 1_000).unwrap();
    };
    match dice.roll(12) {
        0 => queue_folder(&MailboxChange::MarkRead {
            mailbox: folders[any(folders.len())].remote_id.clone(),
            before: 1_000,
        }),
        1 => queue_folder(&MailboxChange::Empty {
            mailbox: folder("t"),
            before: 1_000,
            children: Vec::new(),
            emails: Vec::new(),
        }),
        2 if remote("h").is_some() => queue_folder(&MailboxChange::Update {
            mailbox: folder("h"),
            name: format!("Projects {}", dice.roll(100)),
            parent: None,
        }),
        3 if remote("h").is_some() && dice.roll(4) == 0 => queue_folder(&MailboxChange::Destroy {
            mailboxes: vec![folder("h")],
            emails: Vec::new(),
        }),
        roll => {
            let from = &folders[any(folders.len())];
            let rows = store
                .emails_in_mailbox(from.id, ListSort::default(), 0, 50)
                .unwrap();
            if rows.is_empty() {
                return;
            }
            let row = &rows[any(rows.len())];
            let to = folders[any(folders.len())].id;
            // A refusal changes nothing.
            let _ = match roll {
                4 | 5 => {
                    queue::set_keyword(store, &TestClock, row.id, Keyword::SEEN, row.is_unread())
                }
                6 => queue::set_keyword(
                    store,
                    &TestClock,
                    row.id,
                    Keyword::FLAGGED,
                    !row.is_flagged(),
                ),
                7 | 8 => queue::delete_email(store, &TestClock, row.id),
                9 => queue::destroy_email(store, &TestClock, row.id),
                _ => queue::move_email(store, &TestClock, row.id, Some(from.id), to),
            };
        }
    }
}

/// The queue at random moments: it sends one operation at a time, oldest
/// first, and learns the result some time after the server carried it out.
fn random_queue_step<S: Store>(
    store: &S,
    account: AccountId,
    mail: &RefCell<Mail>,
    carried: &Cell<bool>,
) {
    let Some(op) = store.operations(account).unwrap().into_iter().next() else {
        return;
    };
    if op.state == OperationState::Pending {
        store.begin_attempt(op.id).unwrap();
        carried.set(false);
    } else if carried.replace(true) {
        store.finish_operation(op.id).unwrap();
        carried.set(false);
    } else {
        mail.borrow_mut().carry_out(&op.kind);
    }
}

/// Changes of emails and folders, the queue and two syncs interleaved at
/// random, with a fixed seed: every reader sees exactly what the user left,
/// and once the queue is done the store agrees with the server. In every
/// other round another device changes mail too, and only the end is checked.
pub fn random_changes_during_syncs_never_show_an_older_state<S: Store>(store: &S) {
    for round in 0..200u64 {
        let scope = if round % 2 == 0 {
            SyncScopeKind::Account
        } else {
            SyncScopeKind::PerMailbox
        };
        let elsewhere = round % 4 >= 2;
        let dice = Dice(Cell::new(0x9e37_79b9_7f4a_7c15 ^ (round + 1)));
        let account = account(store);
        let mail = RefCell::new(Mail::new());
        // Received after every folder change was made.
        mail.borrow_mut()
            .put(threaded(email("e9", &["a"], Some(2_000), false), "e9"));
        if scope == SyncScopeKind::Account {
            mail.borrow_mut()
                .put(threaded(email("m1", &["a", "h"], Some(120), false), "m1"));
        }
        now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
        let wanted = RefCell::new(seen(store, account));
        let carried = Cell::new(false);
        let step = |moment: &str, n: usize| {
            if !elsewhere {
                assert_eq!(
                    seen(store, account),
                    *wanted.borrow(),
                    "round {round}, {moment} {n}"
                );
            }
            for _ in 0..dice.roll(4) {
                if dice.roll(3) == 0 {
                    random_change(store, account, &dice);
                    *wanted.borrow_mut() = seen(store, account);
                } else {
                    random_queue_step(store, account, &mail, &carried);
                }
            }
            if elsewhere && dice.roll(3) == 0 {
                let id = ["e1", "e2", "h1", "t1"][usize::try_from(dice.roll(4)).unwrap()];
                let (flag, away) = (dice.roll(2) == 0, dice.roll(3) == 0);
                mail.borrow_mut().edit(
                    |e| e.id == rid(id),
                    |keywords, mailboxes| {
                        if flag {
                            keywords.clear();
                        } else {
                            keywords.insert(Keyword::new(Keyword::FLAGGED));
                        }
                        if away {
                            *mailboxes = BTreeSet::from([folder("a")]);
                        }
                        true
                    },
                );
            }
        };
        for sync in 0..2 {
            for n in 0..2 {
                step("between", n);
            }
            let mut server = Live::new(&mail, scope);
            server.before = Box::new(|n| step("before", n + 100 * sync));
            server.after = Box::new(|n| step("after", n + 100 * sync));
            now(sync_account(&mut server, store, account)).unwrap();
        }
        while !store.operations(account).unwrap().is_empty() {
            random_queue_step(store, account, &mail, &carried);
        }
        now(sync_account(&mut Live::new(&mail, scope), store, account)).unwrap();
        assert_eq!(
            seen(store, account),
            mail.borrow().seen(),
            "round {round}, at the end"
        );
        if !elsewhere {
            assert_eq!(seen(store, account), *wanted.borrow(), "round {round}");
        }
        store.delete_account(account).unwrap();
    }
}
