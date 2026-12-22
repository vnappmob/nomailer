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
use nomailer_core::model::{AccountId, ListSort, OperationKind};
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
        self.emails
            .insert(email.id.0.clone(), (email, self.changes));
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
            if change(&mut email.keywords, &mut mailboxes) && !mailboxes.is_empty() {
                email.mailboxes = mailboxes.into_iter().collect();
                self.put(email);
            } else {
                self.changes += 1;
                self.emails.remove(&email.id.0);
                self.gone.push((email.id.0, self.changes));
            }
        }
    }

    fn carry_out(&mut self, kind: &OperationKind) {
        match kind {
            OperationKind::ChangeEmail { email, change } => {
                self.edit(|e| e.id == *email, |k, m| change.apply(k, m));
            }
            OperationKind::ChangeMailbox { change } => match change {
                MailboxChange::MarkRead { mailbox, .. } => self.edit(
                    |e| e.mailboxes.contains(mailbox),
                    |k, _| {
                        k.insert(Keyword::new(Keyword::SEEN));
                        true
                    },
                ),
                MailboxChange::Empty { mailbox, .. } => self.edit(
                    |e| e.mailboxes.contains(mailbox),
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
                rows.push(format!("{}/{} {unread} {flagged}", f.name, e.id.0));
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
    match case {
        "read" => queue::set_keyword(store, &TestClock, e("e1"), Keyword::SEEN, true).unwrap(),
        "flag" => queue::set_keyword(store, &TestClock, e("e1"), Keyword::FLAGGED, true).unwrap(),
        "move" => {
            let (from, to) = (local(store, account, "a"), local(store, account, "h"));
            queue::move_email(store, &TestClock, e("e1"), Some(from), to).unwrap();
        }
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
