//! The core's [`Store`] in memory, for the web shell.
//!
//! See the architecture document, "P4: web shell foundation". Everything is
//! lost when the page closes. The semantics follow the SQLite store, and both
//! run the conformance suite in `crates/store-tests`. Search is delegated to
//! the server, so nothing is indexed. Drafts, their attachments, identities,
//! signature saves, and saves of automatic replies and rules follow the
//! SQLite store.
//!
//! The store is single-threaded, like the browser: state sits behind a
//! `RefCell` and no borrow is held across a call.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use nomailer_core::backend::mail::{
    EmailAddress, EmailChange, EmailSummary, Keyword, MailboxChange, MailboxRole, RemoteEmailId,
    RemoteMailbox, RemoteMailboxId,
};
use nomailer_core::backend::submit::{RemoteIdentity, WriteCheckpoint};
use nomailer_core::backend::vacation::AutoReplySettings;
use nomailer_core::importance::Importance;
use nomailer_core::model::LinkedAccount;
use nomailer_core::model::{
    Account, AccountId, ArrivalState, AttachmentId, AutoRepliesState, Conversation, Draft,
    DraftAttachment, DraftContent, DraftId, DraftStatus, EmailId, EmailListItem, EmailLocator,
    Identity, IdentityId, ListSort, LocalSignature, Mailbox, MailboxId, NewAccount, NewDraft,
    Operation, OperationId, OperationKind, OperationState, PendingReport, QuotaStatus, ReadFilter,
    ReplySignature, RulesSave, RulesScript, RulesState, SearchFilters, SortKey, UnifiedView,
    ViewEmail, on_computer,
};
use nomailer_core::pending::{
    Counts, FinishedLog, ReadMark, ServerFolders, StoredState, undo_changes,
};
use nomailer_core::share::{self, MailboxAccess, Principal};
use nomailer_core::shell::Store;
use nomailer_core::shell::persistence::{
    BodyCandidate, BodyPolicy, BodyQuery, Correspondent, Evicted, Eviction, StoreError,
    ThreadingLookup, ThreadingRow,
};
use nomailer_core::templates::{Template, TemplateId};

mod moves;
mod pim;

struct EmailRow {
    account: AccountId,
    remote_id: RemoteEmailId,
    message_id: Option<String>,
    thread_id: Option<String>,
    /// Parent chain for local threading.
    references: Vec<String>,
    subject: Option<String>,
    from: Vec<EmailAddress>,
    to: Vec<EmailAddress>,
    cc: Vec<EmailAddress>,
    has_attachment: bool,
    importance: Importance,
    received_at: Option<i64>,
    keywords: BTreeSet<Keyword>,
    preview: Option<String>,
    /// Size of the raw message from the server, in octets.
    size: u64,
    /// Local ids of the mailboxes the email is in.
    mailboxes: BTreeSet<MailboxId>,
}

impl EmailRow {
    /// The list row; `mailboxes` are the store's folders, for whether the
    /// email is in Sent or Drafts.
    fn item(&self, id: EmailId, mailboxes: &BTreeMap<MailboxId, Mailbox>) -> EmailListItem {
        EmailListItem {
            importance: self.importance,
            id,
            subject: self.subject.clone(),
            from: self.from.clone(),
            to: self.to.clone(),
            received_at: self.received_at,
            keywords: self.keywords.clone(),
            preview: self.preview.clone(),
            has_attachment: self.has_attachment,
            in_sent_or_drafts: self.mailboxes.iter().any(|m| {
                matches!(
                    mailboxes.get(m).and_then(|m| m.role),
                    Some(MailboxRole::Sent | MailboxRole::Drafts)
                )
            }),
        }
    }

    fn is_unread(&self) -> bool {
        !self.keywords.contains(&Keyword::new(Keyword::SEEN))
    }

    fn is_flagged(&self) -> bool {
        self.keywords.contains(&Keyword::new(Keyword::FLAGGED))
    }

    /// The first sender's name, or address, lower case (ASCII only, as
    /// SQLite's `lower`).
    fn sort_from(&self) -> String {
        self.from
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

    fn sort_subject(&self) -> String {
        self.subject
            .as_deref()
            .map(|s| {
                nomailer_core::thread::base_subject(s)
                    .0
                    .to_ascii_lowercase()
            })
            .unwrap_or_default()
    }

    /// Sort key for "newest first": arrival time, then local id. A missing
    /// time sorts before every time, as NULL does in SQLite.
    fn key(&self, id: EmailId) -> (Option<i64>, EmailId) {
        (self.received_at, id)
    }
}

/// A stored raw message with the times the body cache orders by (D49).
struct Body {
    raw: Vec<u8>,
    fetched_at: i64,
    opened_at: Option<i64>,
}

#[derive(Clone)]
struct StoredAttachment {
    draft: DraftId,
    meta: DraftAttachment,
    data: Vec<u8>,
}

#[derive(Default)]
struct State {
    last_id: i64,
    accounts: BTreeMap<AccountId, Account>,
    mailboxes: BTreeMap<MailboxId, Mailbox>,
    /// Sync tokens of backends that keep one per mailbox (D21).
    mailbox_states: HashMap<MailboxId, String>,
    /// The counts the last repair of each mailbox ended at (card ux-39).
    repaired: HashMap<MailboxId, (u32, Option<u32>)>,
    emails: BTreeMap<EmailId, EmailRow>,
    by_remote: HashMap<(AccountId, RemoteEmailId), EmailId>,
    bodies: HashMap<EmailId, Body>,
    /// Body window, cache limit and cut of root accounts (D49); defaults
    /// for an account not here.
    body_policies: HashMap<AccountId, BodyPolicy>,
    /// Emails the reader chose "Show images" for.
    images_shown: HashSet<EmailId>,
    identities: BTreeMap<IdentityId, Identity>,
    /// Suggestions the user removed, by account and lower-case address (card ux-95).
    dismissed: BTreeMap<(AccountId, String), i64>,
    /// Server order of the identities, which local ids do not follow once
    /// the server adds one in front of another.
    identity_position: HashMap<IdentityId, usize>,
    /// Local copies of signatures with pictures (card p2-sig-01).
    local_signatures: HashMap<IdentityId, LocalSignature>,
    drafts: BTreeMap<DraftId, Draft>,
    templates: BTreeMap<TemplateId, Template>,
    attachments: BTreeMap<AttachmentId, StoredAttachment>,
    auto_replies: HashMap<AccountId, AutoRepliesState>,
    rules: HashMap<AccountId, RulesState>,
    /// Rules that run on this computer (card p6-02, D73).
    local_rules: HashMap<AccountId, String>,
    arrival_marks: HashMap<AccountId, ArrivalState>,
    operations: BTreeMap<OperationId, Operation>,
    quotas: HashMap<AccountId, QuotaStatus>,
    /// Principals the server reported, per account (cards p4-16, p4-17).
    principals: HashMap<AccountId, BTreeMap<String, Principal>>,
    /// Ids of the principals in the directory listing (card p4-21).
    listed: HashMap<AccountId, BTreeSet<String>>,
    /// The state of each account's directory listing (card p4-21).
    directories: HashMap<AccountId, nomailer_core::directory::DirectoryInfo>,
    /// Linked accounts the last session left out (see
    /// `Store::replace_linked_accounts`).
    linked_missing: BTreeSet<AccountId>,
    /// The order the user chose for the accounts (card ux-38, D50).
    account_positions: HashMap<AccountId, usize>,
    /// Server fingerprints and staging marks (card ux-41, D51).
    fingerprints: HashMap<AccountId, String>,
    pending_secrets: HashSet<AccountId>,
    pim: pim::PimData,
    /// Keyword changes held through a rebuild, by id (card ux-41, D51).
    held_changes: BTreeMap<i64, (AccountId, nomailer_core::account_change::HeldChange)>,
    /// Signatures held by address through a rebuild.
    held_signatures: BTreeMap<(AccountId, String), moves::HeldSignature>,
    /// The address of the identity a draft had before a rebuild.
    draft_identity_emails: HashMap<DraftId, String>,
}

impl State {
    /// Everything stored for one account, as `ON DELETE CASCADE` removes
    /// it in SQLite; linked accounts are the caller's.
    fn remove_account_rows(&mut self, account: AccountId) {
        self.accounts.remove(&account);
        self.body_policies.remove(&account);
        self.principals.remove(&account);
        self.listed.remove(&account);
        self.directories.remove(&account);
        self.quotas.remove(&account);
        self.fingerprints.remove(&account);
        self.pending_secrets.remove(&account);
        self.mailboxes.retain(|_, m| m.account != account);
        let mailboxes = &self.mailboxes;
        self.repaired.retain(|id, _| mailboxes.contains_key(id));
        let gone: Vec<EmailId> = self
            .emails
            .iter()
            .filter(|(_, e)| e.account == account)
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            self.remove_email(id);
        }
        self.identities.retain(|_, i| i.account != account);
        self.dismissed.retain(|(a, _), _| *a != account);
        self.templates.retain(|_, t| t.account != account);
        let drafts: Vec<DraftId> = self
            .drafts
            .values()
            .filter(|d| d.account == account)
            .map(|d| d.id)
            .collect();
        for id in drafts {
            self.remove_draft(id);
        }
        self.auto_replies.remove(&account);
        self.rules.remove(&account);
        self.local_rules.remove(&account);
        self.arrival_marks.remove(&account);
        self.operations.retain(|_, o| o.account != account);
        self.account_positions.remove(&account);
        self.fingerprints.remove(&account);
        self.pending_secrets.remove(&account);
        self.pim.clear_account(account);
        self.held_changes.retain(|_, (a, _)| *a != account);
        self.held_signatures.retain(|(a, _), _| *a != account);
    }
}

impl State {
    /// Ids are issued from one counter, so they are unique across kinds and
    /// never reused.
    fn next_id(&mut self) -> i64 {
        self.last_id += 1;
        self.last_id
    }

    /// The colour for a new account, or for `except` when it is reset: the
    /// first one no other account uses.
    fn new_account_colour(&self, except: Option<AccountId>) -> u8 {
        let used: Vec<u8> = self
            .accounts
            .values()
            .filter(|a| Some(a.id) != except)
            .filter_map(|a| a.colour)
            .collect();
        nomailer_core::model::next_account_colour(&used, self.accounts.len())
    }

    fn local_mailbox(&self, account: AccountId, remote: &RemoteMailboxId) -> Option<MailboxId> {
        self.mailboxes
            .values()
            .find(|m| m.account == account && &m.remote_id == remote)
            .map(|m| m.id)
    }

    fn remove_email(&mut self, id: EmailId) {
        if let Some(row) = self.emails.remove(&id) {
            self.by_remote.remove(&(row.account, row.remote_id));
        }
        self.bodies.remove(&id);
        self.images_shown.remove(&id);
    }

    /// See [`Store::replace_mailboxes`]; folders whose server id `kept`
    /// accepts are not removed.
    fn replace_mailboxes(
        &mut self,
        account: AccountId,
        mailboxes: &[RemoteMailbox],
        kept: impl Fn(&str) -> bool,
    ) {
        for m in mailboxes {
            if let Some(local) = self.local_mailbox(account, &m.id) {
                if let Some(stored) = self.mailboxes.get_mut(&local) {
                    stored.name.clone_from(&m.name);
                    stored.parent.clone_from(&m.parent);
                    stored.role = m.role;
                    stored.total = m.total_emails;
                    stored.unread = m.unread_emails;
                    stored.access.clone_from(&m.access);
                }
            } else {
                let id = MailboxId(self.next_id());
                self.mailboxes.insert(
                    id,
                    Mailbox {
                        id,
                        account,
                        remote_id: m.id.clone(),
                        name: m.name.clone(),
                        parent: m.parent.clone(),
                        role: m.role,
                        total: m.total_emails,
                        unread: m.unread_emails,
                        list_before: None,
                        list_complete: false,
                        backfill_cursor: None,
                        backfill_done: false,
                        access: m.access.clone(),
                        local: false,
                        local_role: None,
                    },
                );
            }
        }
        let gone: BTreeSet<MailboxId> = self
            .mailboxes
            .values()
            .filter(|m| {
                m.account == account
                    && !m.local
                    && !kept(&m.remote_id.0)
                    // Folders the user made on an account that keeps
                    // its folders here (card p6-03, D74).
                    && !nomailer_core::model::made_here(&m.remote_id.0)
                    && !mailboxes.iter().any(|r| r.id == m.remote_id)
            })
            .map(|m| m.id)
            .collect();
        self.mailboxes.retain(|id, _| !gone.contains(id));
        self.repaired.retain(|id, _| !gone.contains(id));
        for e in self.emails.values_mut() {
            e.mailboxes.retain(|m| !gone.contains(m));
        }
    }

    fn push_operation(&mut self, account: AccountId, kind: OperationKind, now: i64) {
        let id = OperationId(self.next_id());
        self.operations.insert(
            id,
            Operation {
                id,
                account,
                kind,
                state: OperationState::Pending,
                attempts: 0,
                next_attempt_at: now,
                last_error: None,
            },
        );
    }

    /// Inserts a template or replaces the one with the same account and
    /// `uid`; returns its id.
    fn put_template(&mut self, item: &Template) -> TemplateId {
        let existing = self
            .templates
            .values()
            .find(|t| t.account == item.account && t.uid == item.uid)
            .map(|t| t.id);
        let id = existing.unwrap_or_else(|| TemplateId(self.next_id()));
        let mut row = item.clone();
        row.id = id;
        self.templates.insert(id, row);
        id
    }

    /// Drops the account's waiting or failed operations of one kind, so a
    /// new save replaces them.
    fn drop_waiting(&mut self, account: AccountId, kind: impl Fn(&OperationKind) -> bool) {
        self.operations.retain(|_, o| {
            !(o.account == account
                && matches!(o.state, OperationState::Pending | OperationState::Failed)
                && kind(&o.kind))
        });
    }

    /// Removes a draft with its attachments and the operations that read it.
    fn remove_draft(&mut self, draft: DraftId) {
        self.drafts.remove(&draft);
        self.attachments.retain(|_, a| a.draft != draft);
        self.operations.retain(|_, o| o.kind.draft() != Some(draft));
    }

    /// Deletes a draft and queues the removal of copies it may have on the
    /// server.
    fn discard(&mut self, draft: DraftId, now: i64) {
        let Some(d) = self.drafts.get(&draft).cloned() else {
            return;
        };
        // An operation in flight may still create a copy: its attempt
        // marked the draft unconfirmed before it left, so the discard
        // looks for it.
        let attempted = self
            .operations
            .values()
            .any(|o| o.kind.draft() == Some(draft) && o.attempts > 0);
        let unconfirmed_since = if d.unconfirmed || attempted {
            d.checkpoint.clone()
        } else {
            None
        };
        self.remove_draft(draft);
        // A first attempt still in flight has no checkpoint yet; the
        // queue queues the removal of what it creates once it ends.
        if d.remote_id.is_some() || unconfirmed_since.is_some() {
            self.push_operation(
                d.account,
                OperationKind::DiscardDraft {
                    message_id: d.message_id,
                    remote_id: d.remote_id,
                    unconfirmed_since,
                },
                now,
            );
        }
    }

    fn is_editing(&self, draft: DraftId) -> bool {
        self.drafts
            .get(&draft)
            .is_some_and(|d| d.status == DraftStatus::Editing)
    }

    /// Makes sure one save of `draft` is waiting, due at `now`.
    fn enqueue_save(&mut self, draft: DraftId, now: i64) {
        // One waiting save is enough: it reads the latest content when it
        // runs. A save in flight read older content, so another is queued.
        let mut waiting = false;
        for o in self.operations.values_mut() {
            if matches!(&o.kind, OperationKind::SaveDraft(d) if *d == draft)
                && matches!(o.state, OperationState::Pending | OperationState::Failed)
            {
                o.state = OperationState::Pending;
                o.next_attempt_at = now;
                waiting = true;
            }
        }
        if !waiting && let Some(account) = self.drafts.get(&draft).map(|d| d.account) {
            self.push_operation(account, OperationKind::SaveDraft(draft), now);
        }
    }

    /// Updates an editable draft's content; false if it is gone or frozen.
    fn update_content(
        &mut self,
        draft: DraftId,
        content: &DraftContent,
        status: DraftStatus,
        now: i64,
    ) -> bool {
        match self.drafts.get_mut(&draft) {
            Some(d) if d.status == DraftStatus::Editing => {
                d.content = content.clone();
                d.status = status;
                d.updated_at = now;
                true
            }
            _ => false,
        }
    }

    /// Adds to a mailbox's stored counts; unknown counts stay unknown and
    /// counts never go below zero.
    fn adjust(&mut self, mailbox: MailboxId, total: i64, unread: i64) {
        fn add(value: &mut Option<u32>, delta: i64) {
            if let Some(v) = value {
                *v = u32::try_from((i64::from(*v) + delta).max(0)).unwrap_or(u32::MAX);
            }
        }
        if let Some(m) = self.mailboxes.get_mut(&mailbox) {
            add(&mut m.total, total);
            add(&mut m.unread, unread);
        }
    }

    fn apply_change(
        &mut self,
        account: AccountId,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> bool {
        let Some(&id) = self.by_remote.get(&(account, email.clone())) else {
            return false;
        };
        let Some(row) = self.emails.get(&id) else {
            return false;
        };
        let was_unread = i64::from(row.is_unread());
        let mut keywords = row.keywords.clone();
        let before: BTreeSet<RemoteMailboxId> = row
            .mailboxes
            .iter()
            .filter_map(|m| self.mailboxes.get(m).map(|m| m.remote_id.clone()))
            .collect();
        let mut after = before.clone();
        if !change.apply(&mut keywords, &mut after) {
            for remote in &before {
                if let Some(mailbox) = self.local_mailbox(account, remote) {
                    self.adjust(mailbox, -1, -was_unread);
                }
            }
            self.remove_email(id);
            return true;
        }
        let now_unread = i64::from(!keywords.contains(&Keyword::new(Keyword::SEEN)));
        let mut members = row.mailboxes.clone();
        for remote in before.difference(&after) {
            if let Some(mailbox) = self.local_mailbox(account, remote) {
                self.adjust(mailbox, -1, -was_unread);
                members.remove(&mailbox);
            }
        }
        for remote in after.difference(&before) {
            if let Some(mailbox) = self.local_mailbox(account, remote) {
                self.adjust(mailbox, 1, now_unread);
                members.insert(mailbox);
            }
        }
        for remote in before.intersection(&after) {
            if let Some(mailbox) = self.local_mailbox(account, remote) {
                self.adjust(mailbox, 0, now_unread - was_unread);
            }
        }
        if let Some(row) = self.emails.get_mut(&id) {
            row.keywords = keywords;
            row.mailboxes = members;
        }
        true
    }

    /// Emails in a mailbox in the order of `sort` (card p4-19), with the
    /// same keys and ties as the SQLite store.
    fn in_mailbox_sorted(
        &self,
        mailbox: MailboxId,
        sort: ListSort<'_>,
    ) -> Vec<(EmailId, &EmailRow)> {
        self.sorted(|_, e| e.mailboxes.contains(&mailbox), sort)
    }

    /// The emails of a unified view over `accounts` (card ux-38, D50).
    fn in_view_sorted(
        &self,
        view: UnifiedView,
        accounts: &[AccountId],
        sort: ListSort<'_>,
    ) -> Vec<(EmailId, &EmailRow)> {
        let role = |m: &MailboxId| self.mailboxes.get(m).and_then(|m| m.role);
        let excluded = view.excluded_roles();
        self.sorted(
            |id, e| {
                if !accounts.contains(&e.account) || e.mailboxes.is_empty() {
                    return false;
                }
                if e.mailboxes
                    .iter()
                    .any(|m| role(m).is_some_and(|r| excluded.contains(&r)))
                {
                    return false;
                }
                match view {
                    UnifiedView::AllInboxes => e
                        .mailboxes
                        .iter()
                        .any(|m| role(m) == Some(MailboxRole::Inbox)),
                    UnifiedView::Unread => e.is_unread() || sort.held.contains(id),
                    UnifiedView::Flagged => e.is_flagged(),
                }
            },
            sort,
        )
    }

    /// Whether the email passes a list filter (card ux-20, D57); the
    /// conditions are those of the SQLite store's `read_condition`.
    fn matches(&self, e: &EmailRow, read: ReadFilter) -> bool {
        match read {
            ReadFilter::All => true,
            ReadFilter::Unread => e.is_unread(),
            ReadFilter::Read => !e.is_unread(),
            ReadFilter::Flagged => e.is_flagged(),
            ReadFilter::HasAttachment => e.has_attachment,
            ReadFilter::ToMe => {
                let mut own: Vec<String> = self
                    .identities
                    .values()
                    .filter(|i| i.account == e.account)
                    .map(|i| i.email.to_lowercase())
                    .collect();
                if let Some(a) = self.accounts.get(&e.account) {
                    if a.username.contains('@') {
                        own.push(a.username.to_lowercase());
                    }
                    own.extend(a.owner_email.iter().map(|o| o.to_lowercase()));
                }
                e.to.iter().chain(&e.cc).any(|a| {
                    let addr = a.email.to_lowercase();
                    own.iter().any(|o| match o.strip_prefix('*') {
                        Some(domain) => addr.ends_with(domain),
                        None => *o == addr,
                    })
                })
            }
        }
    }

    /// The emails `keep` selects in the order of `sort`.
    fn sorted(
        &self,
        keep: impl Fn(&EmailId, &EmailRow) -> bool,
        sort: ListSort<'_>,
    ) -> Vec<(EmailId, &EmailRow)> {
        let mut list: Vec<_> = self
            .emails
            .iter()
            .filter(|(id, e)| {
                keep(id, e)
                    && (self.matches(e, sort.read)
                        || (sort.read.by_read_state() && sort.held.contains(id)))
            })
            .map(|(id, e)| (*id, e))
            .collect();
        list.sort_by(|(a_id, a), (b_id, b)| list_order(sort, (*a_id, a), (*b_id, b)));
        list
    }

    /// Applies a folder change (card p4-19); see `Store::apply_mailbox_change`.
    fn apply_mailbox_change(&mut self, account: AccountId, change: &MailboxChange) {
        match change {
            MailboxChange::Update {
                mailbox,
                name,
                parent,
            } => {
                if let Some(id) = self.local_mailbox(account, mailbox)
                    && let Some(m) = self.mailboxes.get_mut(&id)
                {
                    m.name.clone_from(name);
                    m.parent.clone_from(parent);
                }
            }
            MailboxChange::Destroy { mailboxes, .. } => {
                for remote in mailboxes {
                    if let Some(id) = self.local_mailbox(account, remote) {
                        self.destroy_mailbox(id);
                    }
                }
            }
            MailboxChange::MarkRead { mailbox, before } => {
                let Some(id) = self.local_mailbox(account, mailbox) else {
                    return;
                };
                let unread: Vec<RemoteEmailId> = self
                    .emails
                    .values()
                    .filter(|e| {
                        e.mailboxes.contains(&id)
                            && e.is_unread()
                            && e.received_at.is_none_or(|t| t < *before)
                    })
                    .map(|e| e.remote_id.clone())
                    .collect();
                let seen = EmailChange::Keyword {
                    keyword: Keyword::new(Keyword::SEEN),
                    set: true,
                };
                for remote in unread {
                    self.apply_change(account, &remote, &seen);
                }
                let left = self
                    .emails
                    .values()
                    .filter(|e| e.mailboxes.contains(&id) && e.is_unread())
                    .count();
                if let Some(m) = self.mailboxes.get_mut(&id) {
                    m.unread = Some(u32::try_from(left).unwrap_or(u32::MAX));
                }
            }
            MailboxChange::Empty {
                mailbox,
                before,
                children,
                ..
            } => {
                if let Some(id) = self.local_mailbox(account, mailbox) {
                    let old: Vec<EmailId> = self
                        .emails
                        .iter()
                        .filter(|(_, e)| {
                            e.mailboxes.contains(&id) && e.received_at.is_none_or(|t| t < *before)
                        })
                        .map(|(i, _)| *i)
                        .collect();
                    for e in old {
                        let only_here = self.emails.get(&e).is_some_and(|r| r.mailboxes.len() == 1);
                        if only_here {
                            self.remove_email(e);
                        } else if let Some(r) = self.emails.get_mut(&e) {
                            r.mailboxes.remove(&id);
                        }
                    }
                    let (total, unread) = self
                        .emails
                        .values()
                        .filter(|e| e.mailboxes.contains(&id))
                        .fold((0u32, 0u32), |(t, u), e| {
                            (t + 1, u + u32::from(e.is_unread()))
                        });
                    if let Some(m) = self.mailboxes.get_mut(&id) {
                        m.total = Some(total);
                        m.unread = Some(unread);
                    }
                }
                for remote in children {
                    if let Some(child) = self.local_mailbox(account, remote) {
                        self.destroy_mailbox(child);
                    }
                }
            }
            MailboxChange::Share {
                mailbox,
                principal,
                rights,
            } => {
                if let Some(id) = self.local_mailbox(account, mailbox)
                    && let Some(m) = self.mailboxes.get_mut(&id)
                {
                    let access = m.access.get_or_insert_with(MailboxAccess::full);
                    share::apply_share(access, principal, rights.as_ref());
                }
            }
        }
    }

    /// Removes a folder with the emails that are only in it.
    fn destroy_mailbox(&mut self, id: MailboxId) {
        let inside: Vec<EmailId> = self
            .emails
            .iter()
            .filter(|(_, e)| e.mailboxes.contains(&id))
            .map(|(i, _)| *i)
            .collect();
        for e in inside {
            let only_here = self.emails.get(&e).is_some_and(|r| r.mailboxes.len() == 1);
            if only_here {
                self.remove_email(e);
            } else if let Some(r) = self.emails.get_mut(&e) {
                r.mailboxes.remove(&id);
            }
        }
        self.mailboxes.remove(&id);
        self.mailbox_states.remove(&id);
        self.repaired.remove(&id);
    }

    /// Emails in a mailbox, newest first.
    /// The account whose body settings apply: a linked account's parent.
    fn body_root(&self, account: AccountId) -> AccountId {
        self.accounts
            .get(&account)
            .and_then(|a| a.parent)
            .unwrap_or(account)
    }

    /// The root and its linked accounts, which share a body cache.
    fn body_group(&self, root: AccountId) -> HashSet<AccountId> {
        self.accounts
            .values()
            .filter(|a| a.id == root || a.parent == Some(root))
            .map(|a| a.id)
            .chain([root])
            .collect()
    }

    fn body_usage(&self, root: AccountId) -> u64 {
        let group = self.body_group(root);
        self.bodies
            .iter()
            .filter(|(id, _)| {
                self.emails
                    .get(id)
                    .is_some_and(|e| group.contains(&e.account) && !on_computer(&e.remote_id.0))
            })
            .map(|(_, b)| b.raw.len() as u64)
            .sum()
    }

    fn in_mailbox(&self, mailbox: MailboxId) -> Vec<(EmailId, &EmailRow)> {
        let mut list: Vec<_> = self
            .emails
            .iter()
            .filter(|(_, e)| e.mailboxes.contains(&mailbox))
            .map(|(id, e)| (*id, e))
            .collect();
        list.sort_by_key(|(id, e)| std::cmp::Reverse(e.key(*id)));
        list
    }
}

/// The in-memory store.
#[derive(Default)]
pub struct MemStore {
    state: RefCell<State>,
    /// Changes the server accepted while an answer of it is on its way
    /// (card ux-129).
    finished: RefCell<FinishedLog>,
}

impl MemStore {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> Result<T, StoreError> {
        let mut state = self
            .state
            .try_borrow_mut()
            .map_err(|_| StoreError("the store is busy".into()))?;
        Ok(f(&mut state))
    }
}

/// The order of two emails in a list sorted by `sort`: the key, then the
/// date, then the local id, all in the same direction.
fn list_order(
    sort: ListSort<'_>,
    (a_id, a): (EmailId, &EmailRow),
    (b_id, b): (EmailId, &EmailRow),
) -> std::cmp::Ordering {
    let primary = match sort.key {
        SortKey::Date => std::cmp::Ordering::Equal,
        SortKey::From => a.sort_from().cmp(&b.sort_from()),
        SortKey::Subject => a.sort_subject().cmp(&b.sort_subject()),
        SortKey::Size => a.size.cmp(&b.size),
        SortKey::Flagged => a.is_flagged().cmp(&b.is_flagged()),
    };
    let order = primary.then_with(|| a.key(a_id).cmp(&b.key(b_id)));
    if sort.descending {
        order.reverse()
    } else {
        order
    }
}

fn page<T>(list: impl Iterator<Item = T>, offset: u32, limit: u32) -> Vec<T> {
    list.skip(offset as usize).take(limit as usize).collect()
}

impl Store for MemStore {
    fn create_account(&self, account: &NewAccount) -> Result<AccountId, StoreError> {
        self.with(|s| {
            let id = AccountId(s.next_id());
            let colour = s.new_account_colour(None);
            s.accounts.insert(
                id,
                Account {
                    id,
                    name: account.name.clone(),
                    session_url: account.session_url.clone(),
                    username: account.username.clone(),
                    mail_state: None,
                    parent: None,
                    remote_account: None,
                    owner_email: None,
                    colour: Some(colour),
                    paired_with: None,
                    paired_secret: false,
                    in_pane: true,
                },
            );
            id
        })
    }

    fn replace_linked_accounts(
        &self,
        parent: AccountId,
        linked: &[LinkedAccount],
    ) -> Result<Vec<AccountId>, StoreError> {
        let (created, gone) = self.with(|s| {
            let Some(base) = s
                .accounts
                .get(&parent)
                .filter(|a| a.parent.is_none())
                .cloned()
            else {
                return (Vec::new(), Vec::new());
            };
            let mut created = Vec::new();
            for l in linked {
                let found = s.accounts.values_mut().find(|a| {
                    a.parent == Some(parent)
                        && a.remote_account.as_deref() == Some(&l.remote_account)
                });
                if let Some(a) = found {
                    a.name.clone_from(&l.name);
                    a.owner_email.clone_from(&l.owner_email);
                    let id = a.id;
                    s.linked_missing.remove(&id);
                } else {
                    let id = AccountId(s.next_id());
                    let colour = s.new_account_colour(None);
                    s.accounts.insert(
                        id,
                        Account {
                            id,
                            name: l.name.clone(),
                            session_url: base.session_url.clone(),
                            username: base.username.clone(),
                            mail_state: None,
                            parent: Some(parent),
                            remote_account: Some(l.remote_account.clone()),
                            owner_email: l.owner_email.clone(),
                            colour: Some(colour),
                            paired_with: None,
                            paired_secret: false,
                            in_pane: true,
                        },
                    );
                    created.push(id);
                }
            }
            let gone: Vec<AccountId> = s
                .accounts
                .values()
                .filter(|a| {
                    a.parent == Some(parent)
                        && !linked
                            .iter()
                            .any(|l| a.remote_account.as_deref() == Some(&l.remote_account))
                })
                .map(|a| a.id)
                .collect();
            // Gone after two sessions in a row without it.
            let mut delete = Vec::new();
            for id in gone {
                if !s.linked_missing.insert(id) {
                    s.linked_missing.remove(&id);
                    delete.push(id);
                }
            }
            (created, delete)
        })?;
        for id in gone {
            self.delete_account(id)?;
        }
        Ok(created)
    }

    fn upsert_principals(
        &self,
        account: AccountId,
        principals: &[Principal],
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return;
            }
            let known = s.principals.entry(account).or_default();
            for p in principals {
                known.insert(p.id.clone(), p.clone());
            }
        })
    }

    fn replace_directory(
        &self,
        account: AccountId,
        listed: &[Principal],
        complete: bool,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return;
            }
            let known = s.principals.entry(account).or_default();
            for p in listed {
                known.insert(p.id.clone(), p.clone());
            }
            let ids = s.listed.entry(account).or_default();
            if complete {
                ids.clear();
            }
            ids.extend(listed.iter().map(|p| p.id.clone()));
        })
    }

    fn directory(&self, account: AccountId) -> Result<Vec<Principal>, StoreError> {
        let listed = self.with(|s| s.listed.get(&account).cloned().unwrap_or_default())?;
        Ok(self
            .principals(account)?
            .into_iter()
            .filter(|p| listed.contains(&p.id))
            .collect())
    }

    fn set_directory_state(
        &self,
        account: AccountId,
        state: nomailer_core::directory::DirectoryState,
        at: i64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if s.accounts.contains_key(&account) {
                s.directories.insert(
                    account,
                    nomailer_core::directory::DirectoryInfo {
                        state,
                        refreshed_at: at,
                    },
                );
            }
        })
    }

    fn directory_state(
        &self,
        account: AccountId,
    ) -> Result<Option<nomailer_core::directory::DirectoryInfo>, StoreError> {
        self.with(|s| s.directories.get(&account).copied())
    }

    fn principals(&self, account: AccountId) -> Result<Vec<Principal>, StoreError> {
        self.with(|s| {
            let mut list: Vec<Principal> = s
                .principals
                .get(&account)
                .map(|m| m.values().cloned().collect())
                .unwrap_or_default();
            list.sort_by(|a, b| {
                a.name
                    .to_lowercase()
                    .cmp(&b.name.to_lowercase())
                    .then_with(|| a.id.cmp(&b.id))
            });
            list
        })
    }

    fn rename_account(&self, account: AccountId, name: &str) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(a) = s.accounts.get_mut(&account) {
                a.name = name.to_owned();
            }
        })
    }

    fn delete_account(&self, account: AccountId) -> Result<(), StoreError> {
        // Linked accounts go with the account they are reached through, as
        // `ON DELETE CASCADE` does in SQLite.
        let linked: Vec<AccountId> = self.with(|s| {
            s.accounts
                .values()
                .filter(|a| a.parent == Some(account))
                .map(|a| a.id)
                .collect()
        })?;
        for id in linked {
            self.delete_account(id)?;
        }
        self.finished.borrow_mut().forget_account(account);
        self.with(|s| {
            // As `ON DELETE SET NULL` on `paired_with` in SQLite.
            for a in s.accounts.values_mut() {
                if a.paired_with == Some(account) {
                    a.paired_with = None;
                    a.paired_secret = false;
                }
            }
            s.remove_account_rows(account);
        })
    }

    fn set_account_pairing(
        &self,
        account: AccountId,
        paired_with: Option<AccountId>,
        same_secret: bool,
    ) -> Result<(), StoreError> {
        if paired_with == Some(account) {
            return Err(StoreError("an account cannot be paired with itself".into()));
        }
        self.with(|s| {
            if let Some(a) = s.accounts.get_mut(&account) {
                a.paired_with = paired_with;
                a.paired_secret = paired_with.is_some() && same_secret;
            }
        })
    }

    fn accounts(&self) -> Result<Vec<Account>, StoreError> {
        self.with(|s| s.accounts.values().cloned().collect())
    }

    fn account(&self, account: AccountId) -> Result<Option<Account>, StoreError> {
        self.with(|s| s.accounts.get(&account).cloned())
    }

    fn account_order(&self) -> Result<Vec<AccountId>, StoreError> {
        self.with(|s| {
            let mut ids: Vec<AccountId> = s.accounts.keys().copied().collect();
            ids.sort_by_key(|id| {
                (
                    s.account_positions.get(id).map_or((1, 0), |p| (0, *p)),
                    id.0,
                )
            });
            ids
        })
    }

    fn set_account_colour(&self, account: AccountId, colour: Option<u8>) -> Result<(), StoreError> {
        if colour.is_some_and(|c| !(1..=nomailer_core::model::ACCOUNT_COLOURS).contains(&c)) {
            return Err(StoreError("the colour is not in the palette".into()));
        }
        self.with(|s| {
            let chosen = colour.unwrap_or_else(|| s.new_account_colour(Some(account)));
            if let Some(a) = s.accounts.get_mut(&account) {
                a.colour = Some(chosen);
            }
        })
    }

    fn set_account_in_pane(&self, account: AccountId, in_pane: bool) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(a) = s.accounts.get_mut(&account) {
                a.in_pane = in_pane;
            }
        })
    }

    fn set_account_order(&self, order: &[AccountId]) -> Result<(), StoreError> {
        self.with(|s| {
            s.account_positions = order
                .iter()
                .enumerate()
                .filter(|(_, id)| s.accounts.contains_key(id))
                .map(|(position, id)| (*id, position))
                .collect();
        })
    }

    fn set_mail_state(&self, account: AccountId, state: Option<&str>) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(a) = s.accounts.get_mut(&account) {
                a.mail_state = state.map(str::to_owned);
            }
        })
    }

    fn server_fingerprint(&self, account: AccountId) -> Result<Option<String>, StoreError> {
        self.with(|s| s.fingerprints.get(&account).cloned())
    }

    fn set_server_fingerprint(
        &self,
        account: AccountId,
        fingerprint: Option<&str>,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return;
            }
            match fingerprint {
                Some(f) => {
                    s.fingerprints.insert(account, f.to_owned());
                }
                None => {
                    s.fingerprints.remove(&account);
                }
            }
        })
    }

    fn change_connection(
        &self,
        account: AccountId,
        session_url: &str,
        username: &str,
        pending_secret: bool,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return;
            }
            for a in s.accounts.values_mut() {
                if a.id == account || a.parent == Some(account) {
                    a.session_url = session_url.to_owned();
                    a.username = username.to_owned();
                }
            }
            if pending_secret {
                s.pending_secrets.insert(account);
            } else {
                s.pending_secrets.remove(&account);
            }
        })
    }

    fn pending_secret(&self, account: AccountId) -> Result<bool, StoreError> {
        self.with(|s| s.pending_secrets.contains(&account))
    }

    fn clear_pending_secret(&self, account: AccountId) -> Result<(), StoreError> {
        self.with(|s| {
            s.pending_secrets.remove(&account);
        })
    }

    fn email_samples(
        &self,
        mailbox: MailboxId,
        limit: u32,
    ) -> Result<Vec<nomailer_core::model::SampleEmail>, StoreError> {
        self.with(|s| {
            s.in_mailbox(mailbox)
                .into_iter()
                .take(limit as usize)
                .map(|(_, e)| nomailer_core::model::SampleEmail {
                    id: e.remote_id.clone(),
                    message_id: e.message_id.clone(),
                    size: e.size,
                })
                .collect()
        })
    }

    fn emails_only_in(
        &self,
        mailbox: MailboxId,
        within: &[RemoteMailboxId],
        before: Option<i64>,
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        self.with(|s| {
            let inside = |m: &MailboxId| {
                s.mailboxes
                    .get(m)
                    .is_some_and(|m| within.contains(&m.remote_id))
            };
            s.emails
                .values()
                .filter(|e| {
                    e.mailboxes.contains(&mailbox)
                        && e.mailboxes.iter().all(inside)
                        && before.is_none_or(|b| e.received_at.is_none_or(|t| t < b))
                })
                .map(|e| e.remote_id.clone())
                .collect()
        })
    }

    fn replace_mailboxes(
        &self,
        account: AccountId,
        mailboxes: &[RemoteMailbox],
    ) -> Result<(), StoreError> {
        self.with(|s| s.replace_mailboxes(account, mailboxes, |_| false))
    }

    fn mailboxes(&self, account: AccountId) -> Result<Vec<Mailbox>, StoreError> {
        self.with(|s| {
            s.mailboxes
                .values()
                .filter(|m| m.account == account)
                .cloned()
                .collect()
        })
    }

    fn upsert_emails(&self, account: AccountId, emails: &[EmailSummary]) -> Result<(), StoreError> {
        self.with(|s| {
            for e in emails {
                let members: BTreeSet<MailboxId> = e
                    .mailboxes
                    .iter()
                    .filter_map(|m| s.local_mailbox(account, m))
                    .collect();
                let key = (account, e.id.clone());
                // As in the SQLite store: a summary without a thread id keeps
                // the one already stored (local threading sets it).
                let stored_thread = s
                    .by_remote
                    .get(&key)
                    .and_then(|id| s.emails.get(id))
                    .and_then(|row| row.thread_id.clone());
                let row = EmailRow {
                    account,
                    remote_id: e.id.clone(),
                    message_id: e.message_id.clone(),
                    thread_id: e.thread_id.clone().or(stored_thread),
                    references: e.references.clone(),
                    subject: e.subject.clone(),
                    from: e.from.clone(),
                    to: e.to.clone(),
                    cc: e.cc.clone(),
                    has_attachment: e.has_attachment,
                    importance: e.importance,
                    received_at: e.received_at,
                    keywords: e.keywords.clone(),
                    preview: e.preview.clone(),
                    size: e.size,
                    mailboxes: members,
                };
                let id = match s.by_remote.get(&key) {
                    Some(id) => *id,
                    None => {
                        let id = EmailId(s.next_id());
                        s.by_remote.insert(key, id);
                        id
                    }
                };
                s.emails.insert(id, row);
            }
        })
    }

    fn begin_server_read(&self) -> Result<ReadMark, StoreError> {
        Ok(self.finished.borrow_mut().begin())
    }

    fn end_server_read(&self, mark: ReadMark) {
        self.finished.borrow_mut().end(mark);
    }

    fn store_server_emails(
        &self,
        account: AccountId,
        emails: &[EmailSummary],
        asked: ReadMark,
    ) -> Result<(), StoreError> {
        let operations = self.operations(account)?;
        let changes = self.finished.borrow().since(account, asked, operations);
        let laid = changes.lay_over(emails);
        self.upsert_emails(account, &laid.emails)?;
        self.remove_emails(account, &laid.gone)?;
        self.finished.borrow_mut().hid(account, laid.hidden);
        Ok(())
    }

    fn store_server_mailboxes(
        &self,
        account: AccountId,
        folders: &ServerFolders<'_>,
        asked: ReadMark,
    ) -> Result<(), StoreError> {
        let operations = self.operations(account)?;
        let changes = self.finished.borrow().since(account, asked, operations);
        self.with(|s| {
            let old: HashMap<RemoteMailboxId, Counts> = s
                .mailboxes
                .values()
                .filter(|m| m.account == account)
                .map(|m| (m.remote_id.clone(), (m.total, m.unread)))
                .collect();
            let mailboxes = changes.folders(folders, &old, |id| {
                s.by_remote.contains_key(&(account, id.clone()))
            });
            s.replace_mailboxes(account, &mailboxes, |id| changes.created(id));
        })?;
        // The store is single-threaded: nothing reads between the steps.
        let laid = changes.lay_over(folders.states);
        self.upsert_emails(account, &laid.emails)?;
        self.remove_emails(account, &laid.gone)?;
        self.finished.borrow_mut().hid(account, laid.hidden);
        self.with(|s| {
            for change in &changes.folder_changes() {
                s.apply_mailbox_change(account, change);
            }
        })
    }

    fn hidden_emails(
        &self,
        account: AccountId,
        until: ReadMark,
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        Ok(self.finished.borrow().hidden(account, until))
    }

    fn forget_hidden_emails(&self, account: AccountId, until: ReadMark) -> Result<(), StoreError> {
        self.finished.borrow_mut().forget_hidden(account, until);
        Ok(())
    }

    fn read_emails_again(
        &self,
        account: AccountId,
        emails: &[RemoteEmailId],
        asked: ReadMark,
    ) -> Result<(), StoreError> {
        let operations = self.operations(account)?;
        let changes = self.finished.borrow().since(account, asked, operations);
        self.finished
            .borrow_mut()
            .hid(account, changes.changed(emails));
        Ok(())
    }

    fn emails_with_changes(
        &self,
        account: AccountId,
        asked: ReadMark,
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        let operations = self.operations(account)?;
        let changes = self.finished.borrow().since(account, asked, operations);
        Ok(changes.emails().cloned().collect())
    }

    fn undo_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        undo: &[EmailChange],
    ) -> Result<(), StoreError> {
        self.finished.borrow_mut().hid(account, vec![email.clone()]);
        let operations = self.operations(account)?;
        self.with(|s| {
            let Some(row) = s
                .by_remote
                .get(&(account, email.clone()))
                .and_then(|id| s.emails.get(id))
            else {
                return;
            };
            let state = StoredState {
                keywords: row.keywords.clone(),
                mailboxes: row
                    .mailboxes
                    .iter()
                    .filter_map(|m| s.mailboxes.get(m).map(|m| m.remote_id.clone()))
                    .collect(),
                received_at: row.received_at,
            };
            for change in undo_changes(email, state, undo, &operations) {
                s.apply_change(account, email, &change);
            }
        })
    }

    fn remove_emails(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<usize, StoreError> {
        self.with(|s| {
            let mut removed = 0;
            for remote in ids {
                if let Some(&id) = s.by_remote.get(&(account, remote.clone())) {
                    s.remove_email(id);
                    removed += 1;
                }
            }
            removed
        })
    }

    fn clear_emails(&self, account: AccountId) -> Result<(), StoreError> {
        self.finished.borrow_mut().forget_all_hidden(account);
        self.with(|s| {
            // Local mail is the only copy and no server lists it (card ux-41).
            let gone: Vec<EmailId> = s
                .emails
                .iter()
                .filter(|(_, e)| e.account == account && !on_computer(&e.remote_id.0))
                .map(|(id, _)| *id)
                .collect();
            for id in gone {
                s.remove_email(id);
            }
            for m in s
                .mailboxes
                .values_mut()
                .filter(|m| m.account == account && !m.local)
            {
                m.list_before = None;
                m.list_complete = false;
                m.backfill_cursor = None;
                m.backfill_done = false;
                s.repaired.remove(&m.id);
            }
            let ids: Vec<MailboxId> = s
                .mailboxes
                .values()
                .filter(|m| m.account == account)
                .map(|m| m.id)
                .collect();
            for id in ids {
                s.mailbox_states.remove(&id);
            }
        })
    }

    fn emails_in_mailbox(
        &self,
        mailbox: MailboxId,
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError> {
        self.with(|s| {
            // Pinned emails first, each part in the order of `sort` (card
            // ux-56, D61); the sort is stable.
            let mut list = s.in_mailbox_sorted(mailbox, sort);
            list.sort_by_key(|(_, e)| {
                !e.keywords
                    .contains(&Keyword::new(nomailer_core::pin::PINNED))
            });
            page(
                list.into_iter().map(|(id, e)| e.item(id, &s.mailboxes)),
                offset,
                limit,
            )
        })
    }

    fn emails_in_view(
        &self,
        view: UnifiedView,
        accounts: &[AccountId],
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<ViewEmail>, StoreError> {
        self.with(|s| {
            page(
                s.in_view_sorted(view, accounts, sort)
                    .into_iter()
                    .map(|(id, e)| ViewEmail {
                        account: e.account,
                        mailboxes: e.mailboxes.iter().copied().collect(),
                        email: e.item(id, &s.mailboxes),
                    }),
                offset,
                limit,
            )
        })
    }

    fn rule_candidates(
        &self,
        mailbox: MailboxId,
        limit: u32,
    ) -> Result<Vec<nomailer_core::rules::Candidate>, StoreError> {
        self.with(|s| {
            s.in_mailbox(mailbox)
                .into_iter()
                .take(limit as usize)
                .map(|(id, e)| nomailer_core::rules::Candidate {
                    id,
                    subject: e.subject.clone().unwrap_or_default(),
                    from: e.from.clone(),
                    to: e.to.clone(),
                    has_attachment: e.has_attachment,
                    keywords: e.keywords.clone(),
                })
                .collect()
        })
    }

    fn conversations_sorted(
        &self,
        mailbox: MailboxId,
        sort: ListSort<'_>,
        offset: u32,
        limit: u32,
    ) -> Result<Vec<Conversation>, StoreError> {
        let read = sort.read;
        self.with(|s| {
            // Newest first, so the first email seen of a group is its row.
            // How many emails of each group pass the filter; Read is the
            // complement of Unread. Held emails (card ux-132) keep theirs.
            let held = |id: &EmailId| read.by_read_state() && sort.held.contains(id);
            let wanted = if read == ReadFilter::Read {
                ReadFilter::Unread
            } else {
                read
            };
            let mut matching: Vec<u32> = Vec::new();
            let mut kept: Vec<bool> = Vec::new();
            let mut groups: Vec<Conversation> = Vec::new();
            let mut index: HashMap<&str, usize> = HashMap::new();
            for (id, e) in s.in_mailbox(mailbox) {
                let unread = u32::from(e.is_unread());
                let hit = u32::from(s.matches(e, wanted));
                let existing = e.thread_id.as_deref().and_then(|t| index.get(t).copied());
                if let Some(n) = existing.and_then(|i| matching.get_mut(i)) {
                    *n += hit;
                }
                if let Some(k) = existing.and_then(|i| kept.get_mut(i)) {
                    *k |= held(&id);
                }
                if let Some(group) = existing.and_then(|i| groups.get_mut(i)) {
                    group.count += 1;
                    group.unread += unread;
                    group.has_attachment |= e.has_attachment;
                    continue;
                }
                if let Some(thread) = e.thread_id.as_deref() {
                    index.insert(thread, groups.len());
                }
                matching.push(hit);
                kept.push(held(&id));
                groups.push(Conversation {
                    latest: e.item(id, &s.mailboxes),
                    count: 1,
                    unread,
                    has_attachment: e.has_attachment,
                    size: e.size,
                });
            }
            let mut groups: Vec<Conversation> = groups
                .into_iter()
                .zip(matching.into_iter().zip(kept))
                .filter(|(_, (n, kept))| match read {
                    ReadFilter::All => true,
                    ReadFilter::Read => *n == 0 || *kept,
                    _ => *n > 0 || *kept,
                })
                .map(|(g, _)| g)
                .collect();
            // Pinned conversations first (card ux-56, D61): any of their
            // emails in the folder is pinned. The sort is stable.
            let pinned_threads: std::collections::HashSet<String> = s
                .in_mailbox(mailbox)
                .into_iter()
                .filter(|(_, e)| {
                    e.keywords
                        .contains(&Keyword::new(nomailer_core::pin::PINNED))
                })
                .map(|(id, e)| e.thread_id.clone().unwrap_or_else(|| format!("#{}", id.0)))
                .collect();
            // In the chosen order by each row's own email (card ux-19, D69).
            groups.sort_by(
                |a, b| match (s.emails.get(&a.latest.id), s.emails.get(&b.latest.id)) {
                    (Some(x), Some(y)) => list_order(sort, (a.latest.id, x), (b.latest.id, y)),
                    _ => std::cmp::Ordering::Equal,
                },
            );
            groups.sort_by_key(|g| {
                let key = s.emails.get(&g.latest.id).and_then(|e| e.thread_id.clone());
                !pinned_threads.contains(&key.unwrap_or_else(|| format!("#{}", g.latest.id.0)))
            });
            page(groups.into_iter(), offset, limit)
        })
    }

    fn conversation_of(&self, email: EmailId) -> Result<Vec<EmailListItem>, StoreError> {
        self.with(|s| {
            let Some(target) = s.emails.get(&email) else {
                return Vec::new();
            };
            let mut list: Vec<_> = s
                .emails
                .iter()
                .filter(|(id, e)| {
                    **id == email
                        || (target.thread_id.is_some()
                            && e.account == target.account
                            && e.thread_id == target.thread_id)
                })
                .collect();
            list.sort_by_key(|(id, e)| e.key(**id));
            list.into_iter()
                .map(|(id, e)| e.item(*id, &s.mailboxes))
                .collect()
        })
    }

    fn emails_without_thread(
        &self,
        account: AccountId,
        limit: u32,
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        self.with(|s| {
            let mut list: Vec<_> = s
                .emails
                .iter()
                .filter(|(_, e)| e.account == account && e.thread_id.is_none())
                .collect();
            list.sort_by_key(|(id, e)| std::cmp::Reverse(e.key(**id)));
            page(list.into_iter().map(|(_, e)| e.remote_id.clone()), 0, limit)
        })
    }

    fn threading_rows(
        &self,
        account: AccountId,
        lookup: &ThreadingLookup,
    ) -> Result<Vec<ThreadingRow>, StoreError> {
        self.with(|s| {
            let mut unthreaded: Vec<_> = s
                .emails
                .iter()
                .filter(|(_, e)| e.account == account && e.thread_id.is_none())
                .collect();
            unthreaded.sort_by_key(|(id, e)| std::cmp::Reverse(e.key(**id)));
            let mut picked: BTreeSet<EmailId> = unthreaded
                .into_iter()
                .take(usize::try_from(lookup.unthreaded).unwrap_or(usize::MAX))
                .map(|(id, _)| *id)
                .collect();
            let ids: BTreeSet<&str> = lookup.ids.iter().map(String::as_str).collect();
            let threads: BTreeSet<&str> = lookup.thread_ids.iter().map(String::as_str).collect();
            for (id, e) in &s.emails {
                if e.account != account {
                    continue;
                }
                let by_id = e.message_id.as_deref().is_some_and(|m| ids.contains(m))
                    || e.references.iter().any(|r| ids.contains(r.as_str()));
                let by_thread = e.thread_id.as_deref().is_some_and(|t| threads.contains(t));
                let by_subject = !lookup.subjects.is_empty()
                    && e.received_at.is_some_and(|date| {
                        let base = e
                            .subject
                            .as_deref()
                            .map(|subject| nomailer_core::thread::base_subject(subject).0)
                            .unwrap_or_default();
                        !base.is_empty()
                            && lookup
                                .subjects
                                .iter()
                                .any(|w| w.base == base && (w.from..=w.to).contains(&date))
                    });
                if by_id || by_thread || by_subject {
                    picked.insert(*id);
                }
            }
            picked
                .into_iter()
                .filter_map(|id| {
                    s.emails.get(&id).map(|e| ThreadingRow {
                        email: id,
                        message_id: e.message_id.clone(),
                        references: e.references.clone(),
                        subject: e.subject.clone(),
                        received_at: e.received_at,
                        thread_id: e.thread_id.clone(),
                    })
                })
                .collect()
        })
    }

    fn set_thread_ids(
        &self,
        account: AccountId,
        threads: &[(EmailId, String)],
    ) -> Result<(), StoreError> {
        self.with(|s| {
            for (id, thread) in threads {
                if let Some(e) = s.emails.get_mut(id)
                    && e.account == account
                {
                    e.thread_id = Some(thread.clone());
                }
            }
        })
    }

    fn email(&self, email: EmailId) -> Result<Option<EmailListItem>, StoreError> {
        self.with(|s| s.emails.get(&email).map(|e| e.item(email, &s.mailboxes)))
    }

    fn email_locator(&self, email: EmailId) -> Result<Option<EmailLocator>, StoreError> {
        self.with(|s| {
            s.emails.get(&email).map(|e| EmailLocator {
                account: e.account,
                remote_id: e.remote_id.clone(),
            })
        })
    }

    fn recount_mailboxes(&self, account: AccountId) -> Result<(), StoreError> {
        self.with(|s| {
            let counts: Vec<(MailboxId, u32, u32)> = s
                .mailboxes
                .iter()
                .filter(|(_, m)| m.account == account)
                .map(|(id, _)| {
                    let members = s.emails.values().filter(|e| e.mailboxes.contains(id));
                    let (mut total, mut unread) = (0_u32, 0_u32);
                    for e in members {
                        total += 1;
                        unread += u32::from(e.is_unread());
                    }
                    (*id, total, unread)
                })
                .collect();
            for (id, total, unread) in counts {
                if let Some(m) = s.mailboxes.get_mut(&id) {
                    m.total = Some(total);
                    m.unread = Some(unread);
                }
            }
        })
    }

    fn email_by_remote(
        &self,
        account: AccountId,
        remote: &RemoteEmailId,
    ) -> Result<Option<EmailId>, StoreError> {
        self.with(|s| s.by_remote.get(&(account, remote.clone())).copied())
    }

    fn raw_body(&self, email: EmailId) -> Result<Option<Vec<u8>>, StoreError> {
        self.with(|s| s.bodies.get(&email).map(|b| b.raw.clone()))
    }

    fn images_shown(&self, email: EmailId) -> Result<bool, StoreError> {
        self.with(|s| s.images_shown.contains(&email))
    }

    fn show_images(&self, email: EmailId) -> Result<(), StoreError> {
        self.with(|s| {
            if s.emails.contains_key(&email) {
                s.images_shown.insert(email);
            }
        })
    }

    fn emails_without_body(
        &self,
        account: AccountId,
        query: &BodyQuery,
    ) -> Result<Vec<BodyCandidate>, StoreError> {
        self.with(|s| {
            let mut list: Vec<(EmailId, &EmailRow)> = s
                .emails
                .iter()
                .filter(|(id, e)| {
                    e.account == account
                        && e.size <= query.max_size
                        && query
                            .received_since
                            .is_none_or(|since| e.received_at.is_some_and(|at| at >= since))
                        && !s.bodies.contains_key(id)
                        && query.mailbox.is_none_or(|m| e.mailboxes.contains(&m))
                        && e.mailboxes.iter().any(|m| {
                            s.mailboxes.get(m).is_some_and(|m| {
                                m.role.is_none_or(|r| !query.skip_roles.contains(&r))
                            })
                        })
                })
                .map(|(id, e)| (*id, e))
                .collect();
            list.sort_by_key(|(id, e)| std::cmp::Reverse(e.key(*id)));
            list.into_iter()
                .take(query.limit as usize)
                .map(|(id, e)| BodyCandidate {
                    email: id,
                    size: e.size,
                    received_at: e.received_at,
                })
                .collect()
        })
    }

    fn body_policy(&self, account: AccountId) -> Result<BodyPolicy, StoreError> {
        self.with(|s| {
            let root = s.body_root(account);
            s.body_policies.get(&root).copied().unwrap_or_default()
        })
    }

    fn set_body_policy(
        &self,
        account: AccountId,
        window_months: u32,
        cache_mb: u64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            let root = s.body_root(account);
            if s.accounts.contains_key(&root) {
                let speed = s
                    .body_policies
                    .get(&root)
                    .map(|p| p.speed)
                    .unwrap_or_default();
                s.body_policies.insert(
                    root,
                    BodyPolicy {
                        window_months,
                        cache_mb,
                        cut: None,
                        speed,
                    },
                );
            }
        })
    }

    fn set_download_speed(
        &self,
        account: AccountId,
        speed: nomailer_core::model::DownloadSpeed,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            let root = s.body_root(account);
            if s.accounts.contains_key(&root) {
                s.body_policies.entry(root).or_default().speed = speed;
            }
        })
    }

    fn set_body_cut(&self, account: AccountId, cut: Option<i64>) -> Result<(), StoreError> {
        self.with(|s| {
            let root = s.body_root(account);
            if s.accounts.contains_key(&root) {
                s.body_policies.entry(root).or_default().cut = cut;
            }
        })
    }

    fn body_usage(&self, account: AccountId) -> Result<u64, StoreError> {
        self.with(|s| s.body_usage(s.body_root(account)))
    }

    fn search_text_usage(&self, _account: AccountId) -> Result<u64, StoreError> {
        // This store indexes no body text (see `set_body_text`).
        Ok(0)
    }

    fn evict_bodies(&self, account: AccountId, eviction: &Eviction) -> Result<Evicted, StoreError> {
        self.with(|s| {
            let root = s.body_root(account);
            let group = s.body_group(root);
            let mut usage = s.body_usage(root);
            let mut done = Evicted::default();
            if usage > eviction.target {
                let drafts = |e: &EmailRow| {
                    e.mailboxes.iter().any(|m| {
                        s.mailboxes
                            .get(m)
                            .is_some_and(|m| m.role == Some(MailboxRole::Drafts))
                    })
                };
                let mut outside = Vec::new();
                let mut inside = Vec::new();
                for (id, body) in &s.bodies {
                    let Some(e) = s.emails.get(id) else { continue };
                    if !group.contains(&e.account)
                        || drafts(e)
                        || eviction.keep.contains(id)
                        || on_computer(&e.remote_id.0)
                    {
                        continue;
                    }
                    let size = body.raw.len() as u64;
                    match e.received_at {
                        Some(at) if eviction.window_start.is_none_or(|w| at >= w) => {
                            if eviction.in_window_before.is_none_or(|b| at < b) {
                                inside.push(((at, *id), size));
                            }
                        }
                        at => outside
                            .push(((body.opened_at.unwrap_or(body.fetched_at), at, *id), size)),
                    }
                }
                outside.sort_unstable();
                inside.sort_unstable();
                let order = outside
                    .into_iter()
                    .map(|((_, _, id), size)| (id, size, None))
                    .chain(
                        inside
                            .into_iter()
                            .map(|((at, id), size)| (id, size, Some(at))),
                    );
                let mut gone = Vec::new();
                for (id, size, in_window) in order {
                    if usage <= eviction.target {
                        break;
                    }
                    gone.push(id);
                    usage = usage.saturating_sub(size);
                    done.count += 1;
                    done.freed = done.freed.saturating_add(size);
                    if in_window.is_some() {
                        done.newest_in_window = done.newest_in_window.max(in_window);
                    }
                }
                for id in gone {
                    s.bodies.remove(&id);
                }
            }
            done.usage = usage;
            done
        })
    }

    fn set_raw_body(&self, email: EmailId, raw: &[u8], fetched_at: i64) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(row) = s.emails.get_mut(&email) {
                // The stored message is the authority on its header fields
                // (card ux-21, D67), as in the SQLite store.
                row.importance = Importance::of(raw);
                s.bodies.insert(
                    email,
                    Body {
                        raw: raw.to_vec(),
                        fetched_at,
                        opened_at: None,
                    },
                );
            }
        })
    }

    fn set_body_opened(&self, email: EmailId, at: i64) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(body) = s.bodies.get_mut(&email) {
                body.opened_at = Some(at);
            }
        })
    }

    fn set_has_attachment(&self, email: EmailId, value: bool) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(e) = s.emails.get_mut(&email) {
                e.has_attachment = value;
            }
        })
    }

    fn replace_identities(
        &self,
        account: AccountId,
        identities: &[RemoteIdentity],
    ) -> Result<(), StoreError> {
        self.with(|s| {
            // A signature save that has not reached the server stays as the
            // user left it.
            let waiting: BTreeSet<IdentityId> = s
                .operations
                .values()
                .filter(|o| {
                    o.account == account
                        && matches!(o.state, OperationState::Pending | OperationState::InFlight)
                })
                .filter_map(|o| match &o.kind {
                    OperationKind::SetSignature { identity, .. } => Some(*identity),
                    _ => None,
                })
                .collect();
            let mut kept = BTreeSet::new();
            for (position, remote) in identities.iter().enumerate() {
                let existing = s
                    .identities
                    .values()
                    .find(|i| i.account == account && i.remote_id == remote.id)
                    .map(|i| i.id);
                let id = existing.unwrap_or_else(|| IdentityId(s.next_id()));
                kept.insert(id);
                s.identity_position.insert(id, position);
                let reply_signature = s
                    .identities
                    .get(&id)
                    .and_then(|i| i.reply_signature.clone());
                let (text_signature, html_signature) = match s.identities.get(&id) {
                    Some(old) if waiting.contains(&id) => {
                        (old.text_signature.clone(), old.html_signature.clone())
                    }
                    _ => (remote.text_signature.clone(), remote.html_signature.clone()),
                };
                s.identities.insert(
                    id,
                    Identity {
                        id,
                        account,
                        remote_id: remote.id.clone(),
                        name: remote.name.clone(),
                        email: remote.email.clone(),
                        text_signature,
                        html_signature,
                        reply_signature,
                    },
                );
            }
            let gone: Vec<IdentityId> = s
                .identities
                .values()
                .filter(|i| i.account == account && !kept.contains(&i.id))
                .map(|i| i.id)
                .collect();
            for id in gone {
                s.identities.remove(&id);
                s.identity_position.remove(&id);
                s.local_signatures.remove(&id);
                // A draft keeps its content when its identity goes.
                for d in s.drafts.values_mut() {
                    if d.content.identity == Some(id) {
                        d.content.identity = None;
                    }
                }
            }
            // After a switch to a moved mailbox (card ux-41).
            s.attach_held(account);
        })
    }

    fn identities(&self, account: AccountId) -> Result<Vec<Identity>, StoreError> {
        self.with(|s| {
            let mut list: Vec<Identity> = s
                .identities
                .values()
                .filter(|i| i.account == account)
                .cloned()
                .map(|mut i| {
                    if let Some(l) = s.local_signatures.get(&i.id)
                        && l.server_html == i.html_signature
                    {
                        i.html_signature = l.html.clone();
                        i.text_signature = l.text.clone();
                    }
                    i
                })
                .collect();
            list.sort_by_key(|i| (s.identity_position.get(&i.id).copied(), i.id));
            list
        })
    }

    fn set_local_signature(
        &self,
        identity: IdentityId,
        local: Option<&LocalSignature>,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.identities.contains_key(&identity) {
                return false;
            }
            match local {
                Some(l) => s.local_signatures.insert(identity, l.clone()),
                None => s.local_signatures.remove(&identity),
            };
            true
        })
    }

    fn set_reply_signature(
        &self,
        identity: IdentityId,
        reply: &ReplySignature,
    ) -> Result<bool, StoreError> {
        self.with(|s| match s.identities.get_mut(&identity) {
            Some(stored) => {
                stored.reply_signature = Some(reply.clone());
                true
            }
            None => false,
        })
    }

    fn queue_signature(
        &self,
        identity: IdentityId,
        text: &str,
        html: &str,
        now: i64,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            let Some(stored) = s.identities.get_mut(&identity) else {
                return false;
            };
            stored.text_signature = text.to_owned();
            stored.html_signature = html.to_owned();
            let account = stored.account;
            // The last save of an identity wins; an attempt in flight
            // finishes first because the runner handles operations in order.
            s.operations.retain(|_, o| {
                let stale = o.account == account
                    && matches!(o.state, OperationState::Pending | OperationState::Failed)
                    && matches!(&o.kind, OperationKind::SetSignature { identity: i, .. } if *i == identity);
                !stale
            });
            s.push_operation(
                account,
                OperationKind::SetSignature {
                    identity,
                    text: text.to_owned(),
                    html: html.to_owned(),
                },
                now,
            );
            true
        })
    }

    fn templates(&self, account: AccountId) -> Result<Vec<Template>, StoreError> {
        self.with(|s| {
            let mut list: Vec<Template> = s
                .templates
                .values()
                .filter(|t| t.account == account)
                .cloned()
                .collect();
            // As the SQLite store orders them: quick text after templates
            // ('template' sorts after 'quick-text', descending), then name.
            list.sort_by(|a, b| {
                b.kind
                    .as_str()
                    .cmp(a.kind.as_str())
                    .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
                    .then_with(|| a.id.cmp(&b.id))
            });
            list
        })
    }

    fn template(&self, id: TemplateId) -> Result<Option<Template>, StoreError> {
        self.with(|s| s.templates.get(&id).cloned())
    }

    fn template_by_uid(
        &self,
        account: AccountId,
        uid: &str,
    ) -> Result<Option<Template>, StoreError> {
        self.with(|s| {
            s.templates
                .values()
                .find(|t| t.account == account && t.uid == uid)
                .cloned()
        })
    }

    fn queue_template(&self, item: &Template, now: i64) -> Result<TemplateId, StoreError> {
        self.with(|s| {
            let id = s.put_template(item);
            s.operations.retain(|_, o| {
                !(o.account == item.account
                    && matches!(o.state, OperationState::Pending | OperationState::Failed)
                    && matches!(&o.kind, OperationKind::SaveTemplate(x) if *x == id))
            });
            s.push_operation(item.account, OperationKind::SaveTemplate(id), now);
            id
        })
    }

    fn queue_template_delete(&self, id: TemplateId, now: i64) -> Result<(), StoreError> {
        self.with(|s| {
            let Some(item) = s.templates.remove(&id) else {
                return;
            };
            s.operations.retain(|_, o| {
                !(o.account == item.account
                    && matches!(o.state, OperationState::Pending | OperationState::Failed)
                    && matches!(&o.kind, OperationKind::SaveTemplate(x) if *x == id))
            });
            if let Some(remote) = item.remote_id {
                s.push_operation(item.account, OperationKind::DeleteTemplate { remote }, now);
            }
        })
    }

    fn save_template_row(&self, item: &Template) -> Result<TemplateId, StoreError> {
        self.with(|s| s.put_template(item))
    }

    fn remove_template_row(&self, id: TemplateId) -> Result<(), StoreError> {
        self.with(|s| {
            s.templates.remove(&id);
        })
    }

    fn set_template_remote(
        &self,
        id: TemplateId,
        remote: Option<&RemoteEmailId>,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(t) = s.templates.get_mut(&id) {
                t.remote_id = remote.cloned();
            }
        })
    }

    fn create_draft(&self, draft: &NewDraft) -> Result<DraftId, StoreError> {
        self.with(|s| {
            // The Message-ID is unique, as in the SQLite store.
            if s.drafts.values().any(|d| d.message_id == draft.message_id) {
                return Err(StoreError("a draft with this Message-ID exists".into()));
            }
            let id = DraftId(s.next_id());
            s.drafts.insert(
                id,
                Draft {
                    id,
                    account: draft.account,
                    message_id: draft.message_id.clone(),
                    content: draft.content.clone(),
                    quote: draft.quote.clone(),
                    in_reply_to: draft.in_reply_to.clone(),
                    references: draft.references.clone(),
                    source: draft.source.clone(),
                    remote_id: None,
                    checkpoint: None,
                    unconfirmed: false,
                    status: DraftStatus::Editing,
                    send_at: None,
                    held: None,
                    updated_at: draft.now,
                },
            );
            Ok(id)
        })?
    }

    fn draft(&self, draft: DraftId) -> Result<Option<Draft>, StoreError> {
        self.with(|s| s.drafts.get(&draft).cloned())
    }

    fn drafts(&self, account: AccountId) -> Result<Vec<Draft>, StoreError> {
        self.with(|s| {
            s.drafts
                .values()
                .filter(|d| d.account == account)
                .cloned()
                .collect()
        })
    }

    fn draft_for_email(&self, email: EmailId) -> Result<Option<DraftId>, StoreError> {
        self.with(|s| {
            let row = s.emails.get(&email)?;
            let message_id = row.message_id.as_deref()?;
            s.drafts
                .values()
                .find(|d| d.account == row.account && d.message_id == message_id)
                .map(|d| d.id)
        })
    }

    fn save_draft(
        &self,
        draft: DraftId,
        content: &DraftContent,
        now: i64,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.update_content(draft, content, DraftStatus::Editing, now) {
                return false;
            }
            s.enqueue_save(draft, now);
            true
        })
    }

    fn drop_draft_quote(&self, draft: DraftId) -> Result<bool, StoreError> {
        self.with(|s| match s.drafts.get_mut(&draft) {
            Some(d) if d.status == DraftStatus::Editing => {
                d.quote = None;
                true
            }
            _ => false,
        })
    }

    fn queue_send(
        &self,
        draft: DraftId,
        content: &DraftContent,
        now: i64,
        send_at: Option<i64>,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.update_content(draft, content, DraftStatus::Sending, now) {
                return false;
            }
            if let Some(d) = s.drafts.get_mut(&draft) {
                d.send_at = send_at;
                d.held = None;
            }
            // A save in flight finishes and records its copy; the send
            // replaces it.
            s.operations.retain(|_, o| {
                !(matches!(&o.kind, OperationKind::SaveDraft(d) if *d == draft)
                    && o.state != OperationState::InFlight)
            });
            if let Some(account) = s.drafts.get(&draft).map(|d| d.account) {
                s.push_operation(account, OperationKind::Send(draft), now);
            }
            true
        })
    }

    fn reopen_draft(&self, draft: DraftId) -> Result<bool, StoreError> {
        self.with(|s| {
            let before = s.operations.len();
            s.operations.retain(|_, o| {
                !(matches!(&o.kind, OperationKind::Send(d) if *d == draft)
                    && matches!(o.state, OperationState::Failed | OperationState::Pending))
            });
            if s.operations.len() == before {
                return false;
            }
            if let Some(d) = s.drafts.get_mut(&draft) {
                d.status = DraftStatus::Editing;
                d.send_at = None;
            }
            true
        })
    }

    fn record_send_held(&self, draft: DraftId, submission: &str) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(d) = s.drafts.get_mut(&draft) {
                d.held = Some(submission.to_owned());
            }
        })
    }

    fn reopen_held(&self, draft: DraftId, remote_id: &RemoteEmailId) -> Result<bool, StoreError> {
        self.with(|s| {
            let Some(d) = s.drafts.get_mut(&draft) else {
                return false;
            };
            d.status = DraftStatus::Editing;
            d.send_at = None;
            d.held = None;
            d.remote_id = Some(remote_id.clone());
            d.checkpoint = None;
            d.unconfirmed = false;
            s.operations.retain(
                |_, o| !(matches!(&o.kind, OperationKind::CancelScheduled(x) if *x == draft)),
            );
            true
        })
    }

    fn purge_released(&self, before: i64) -> Result<usize, StoreError> {
        self.with(|s| {
            let gone: Vec<DraftId> = s
                .drafts
                .values()
                .filter(|d| d.held.is_some() && d.send_at.is_some_and(|t| t < before))
                .map(|d| d.id)
                .collect();
            for id in &gone {
                s.remove_draft(*id);
            }
            gone.len()
        })
    }

    fn queue_cancel_scheduled(&self, draft: DraftId, now: i64) -> Result<bool, StoreError> {
        self.with(|s| {
            let Some(account) = s
                .drafts
                .get(&draft)
                .filter(|d| d.held.is_some())
                .map(|d| d.account)
            else {
                return false;
            };
            let queued = s
                .operations
                .values()
                .any(|o| matches!(&o.kind, OperationKind::CancelScheduled(x) if *x == draft));
            if !queued {
                s.push_operation(account, OperationKind::CancelScheduled(draft), now);
            }
            true
        })
    }

    fn quota(&self, account: AccountId) -> Result<QuotaStatus, StoreError> {
        self.with(|s| {
            s.quotas
                .get(&account)
                .copied()
                .unwrap_or(QuotaStatus::Unsupported)
        })
    }

    fn set_quota(&self, account: AccountId, quota: QuotaStatus) -> Result<(), StoreError> {
        self.with(|s| match quota {
            QuotaStatus::Unsupported => {
                s.quotas.remove(&account);
            }
            q => {
                s.quotas.insert(account, q);
            }
        })
    }

    fn queue_discard(&self, draft: DraftId, now: i64) -> Result<(), StoreError> {
        self.with(|s| s.discard(draft, now))
    }

    fn move_draft(&self, draft: DraftId, new: &NewDraft) -> Result<Option<DraftId>, StoreError> {
        self.with(|s| {
            if !s.is_editing(draft) {
                return Ok(None);
            }
            // The Message-ID is unique, as in the SQLite store.
            if s.drafts.values().any(|d| d.message_id == new.message_id) {
                return Err(StoreError("a draft with this Message-ID exists".into()));
            }
            let id = DraftId(s.next_id());
            s.drafts.insert(
                id,
                Draft {
                    id,
                    account: new.account,
                    message_id: new.message_id.clone(),
                    content: new.content.clone(),
                    quote: new.quote.clone(),
                    in_reply_to: new.in_reply_to.clone(),
                    references: new.references.clone(),
                    source: new.source.clone(),
                    remote_id: None,
                    checkpoint: None,
                    unconfirmed: false,
                    status: DraftStatus::Editing,
                    send_at: None,
                    held: None,
                    updated_at: new.now,
                },
            );
            let copies: Vec<StoredAttachment> = s
                .attachments
                .values()
                .filter(|a| a.draft == draft)
                .cloned()
                .collect();
            for copy in copies {
                let attachment = AttachmentId(s.next_id());
                s.attachments.insert(
                    attachment,
                    StoredAttachment {
                        draft: id,
                        meta: DraftAttachment {
                            id: attachment,
                            ..copy.meta
                        },
                        data: copy.data,
                    },
                );
            }
            s.discard(draft, new.now);
            s.enqueue_save(id, new.now);
            Ok(Some(id))
        })?
    }

    fn queue_discard_copies(
        &self,
        account: AccountId,
        message_id: &str,
        remote_id: Option<&RemoteEmailId>,
        unconfirmed_since: Option<&WriteCheckpoint>,
        now: i64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            s.push_operation(
                account,
                OperationKind::DiscardDraft {
                    message_id: message_id.to_owned(),
                    remote_id: remote_id.cloned(),
                    unconfirmed_since: unconfirmed_since.cloned(),
                },
                now,
            );
        })
    }

    fn set_draft_checkpoint(
        &self,
        draft: DraftId,
        checkpoint: Option<&WriteCheckpoint>,
        unconfirmed: bool,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(d) = s.drafts.get_mut(&draft) {
                d.checkpoint = checkpoint.cloned();
                d.unconfirmed = unconfirmed;
            }
        })
    }

    fn record_draft_saved(
        &self,
        draft: DraftId,
        remote_id: &RemoteEmailId,
        checkpoint: &WriteCheckpoint,
    ) -> Result<bool, StoreError> {
        self.with(|s| match s.drafts.get_mut(&draft) {
            Some(d) => {
                d.remote_id = Some(remote_id.clone());
                d.checkpoint = Some(checkpoint.clone());
                d.unconfirmed = false;
                true
            }
            None => false,
        })
    }

    fn add_draft_attachment(
        &self,
        draft: DraftId,
        name: &str,
        content_type: &str,
        data: &[u8],
        now: i64,
    ) -> Result<Option<AttachmentId>, StoreError> {
        self.with(|s| {
            if !s.is_editing(draft) {
                return None;
            }
            let id = AttachmentId(s.next_id());
            s.attachments.insert(
                id,
                StoredAttachment {
                    draft,
                    meta: DraftAttachment {
                        id,
                        name: name.to_owned(),
                        content_type: content_type.to_owned(),
                        size: data.len(),
                    },
                    data: data.to_vec(),
                },
            );
            s.enqueue_save(draft, now);
            Some(id)
        })
    }

    fn remove_draft_attachment(
        &self,
        draft: DraftId,
        attachment: AttachmentId,
        now: i64,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.is_editing(draft) {
                return false;
            }
            if s.attachments
                .get(&attachment)
                .is_some_and(|a| a.draft == draft)
            {
                s.attachments.remove(&attachment);
            }
            s.enqueue_save(draft, now);
            true
        })
    }

    fn draft_attachments(&self, draft: DraftId) -> Result<Vec<DraftAttachment>, StoreError> {
        self.with(|s| {
            s.attachments
                .values()
                .filter(|a| a.draft == draft)
                .map(|a| a.meta.clone())
                .collect()
        })
    }

    fn draft_attachment_data(
        &self,
        attachment: AttachmentId,
    ) -> Result<Option<Vec<u8>>, StoreError> {
        self.with(|s| s.attachments.get(&attachment).map(|a| a.data.clone()))
    }

    fn delete_draft(&self, draft: DraftId) -> Result<(), StoreError> {
        self.with(|s| s.remove_draft(draft))
    }

    fn due_operations(&self, now: i64) -> Result<Vec<Operation>, StoreError> {
        self.with(|s| {
            s.operations
                .values()
                .filter(|o| o.state == OperationState::Pending && o.next_attempt_at <= now)
                .cloned()
                .collect()
        })
    }

    fn next_due(&self) -> Result<Option<i64>, StoreError> {
        self.with(|s| {
            s.operations
                .values()
                .filter(|o| o.state == OperationState::Pending)
                .map(|o| o.next_attempt_at)
                .min()
        })
    }

    fn operations(&self, account: AccountId) -> Result<Vec<Operation>, StoreError> {
        self.with(|s| {
            s.operations
                .values()
                .filter(|o| o.account == account)
                .cloned()
                .collect()
        })
    }

    fn begin_attempt(&self, op: OperationId) -> Result<bool, StoreError> {
        self.with(|s| match s.operations.get_mut(&op) {
            Some(o) if o.state == OperationState::Pending => {
                o.state = OperationState::InFlight;
                o.attempts += 1;
                true
            }
            _ => false,
        })
    }

    fn finish_operation(&self, op: OperationId) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(done) = s.operations.remove(&op) {
                self.finished.borrow_mut().finished(&done);
            }
        })
    }

    fn defer_operation(
        &self,
        op: OperationId,
        next_attempt_at: i64,
        error: &str,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(o) = s.operations.get_mut(&op) {
                o.state = OperationState::Pending;
                o.next_attempt_at = next_attempt_at;
                o.last_error = Some(error.to_owned());
            }
        })
    }

    fn fail_operation(&self, op: OperationId, error: &str) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(o) = s.operations.get_mut(&op) {
                o.state = OperationState::Failed;
                o.last_error = Some(error.to_owned());
            }
        })
    }

    fn retry_draft_operations(&self, draft: DraftId, now: i64) -> Result<(), StoreError> {
        self.with(|s| {
            for o in s.operations.values_mut() {
                if o.kind.draft() == Some(draft)
                    && matches!(o.state, OperationState::Pending | OperationState::Failed)
                {
                    o.state = OperationState::Pending;
                    o.next_attempt_at = now;
                }
            }
        })
    }

    fn wake_operations(&self, account: AccountId, now: i64) -> Result<(), StoreError> {
        self.with(|s| {
            for o in s.operations.values_mut() {
                if o.account == account
                    && o.state == OperationState::Pending
                    && o.next_attempt_at > now
                {
                    o.next_attempt_at = now;
                }
            }
        })
    }

    fn reset_in_flight(&self) -> Result<(), StoreError> {
        self.with(|s| {
            for o in s.operations.values_mut() {
                if o.state == OperationState::InFlight {
                    o.state = OperationState::Pending;
                }
            }
        })
    }

    fn mailbox(&self, mailbox: MailboxId) -> Result<Option<Mailbox>, StoreError> {
        self.with(|s| s.mailboxes.get(&mailbox).cloned())
    }

    fn email_mailboxes(&self, email: EmailId) -> Result<Vec<RemoteMailboxId>, StoreError> {
        self.with(|s| {
            let mut list: Vec<RemoteMailboxId> = s
                .emails
                .get(&email)
                .map(|e| {
                    e.mailboxes
                        .iter()
                        .filter_map(|m| s.mailboxes.get(m).map(|m| m.remote_id.clone()))
                        .collect()
                })
                .unwrap_or_default();
            list.sort();
            list
        })
    }

    fn apply_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<bool, StoreError> {
        self.with(|s| s.apply_change(account, email, change))
    }

    fn queue_email_change(
        &self,
        account: AccountId,
        email: &RemoteEmailId,
        change: &EmailChange,
        now: i64,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.apply_change(account, email, change) {
                return false;
            }
            if let EmailChange::Keyword { keyword, .. } = change {
                s.operations.retain(|_, o| {
                    let same = o.account == account
                        && o.state == OperationState::Pending
                        && matches!(&o.kind, OperationKind::ChangeEmail {
                            email: e,
                            change: EmailChange::Keyword { keyword: k, .. },
                        } if e == email && k == keyword);
                    !same
                });
            }
            s.push_operation(
                account,
                OperationKind::ChangeEmail {
                    email: email.clone(),
                    change: change.clone(),
                },
                now,
            );
            true
        })
    }

    fn apply_mailbox_change(
        &self,
        account: AccountId,
        change: &MailboxChange,
    ) -> Result<(), StoreError> {
        self.with(|s| s.apply_mailbox_change(account, change))
    }

    fn queue_mailbox_change(
        &self,
        account: AccountId,
        change: &MailboxChange,
        now: i64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            s.apply_mailbox_change(account, change);
            // Something queued since may have taken mail out of the folder
            // that only the earlier mark covers.
            let newest = s
                .operations
                .values()
                .filter(|o| o.account == account)
                .map(|o| o.id)
                .max();
            let marks = matches!(change, MailboxChange::MarkRead { .. });
            s.operations.retain(|_, o| {
                let same = o.account == account
                    && (!marks || Some(o.id) == newest)
                    && o.state == OperationState::Pending
                    && matches!(&o.kind, OperationKind::ChangeMailbox { change: c } if match (c, change) {
                        (MailboxChange::Update { mailbox: a, .. }, MailboxChange::Update { mailbox: b, .. })
                        | (MailboxChange::MarkRead { mailbox: a, .. }, MailboxChange::MarkRead { mailbox: b, .. }) => a == b,
                        (
                            MailboxChange::Share { mailbox: a, principal: p, .. },
                            MailboxChange::Share { mailbox: b, principal: q, .. },
                        ) => a == b && p == q,
                        _ => false,
                    });
                !same
            });
            s.push_operation(
                account,
                OperationKind::ChangeMailbox {
                    change: change.clone(),
                },
                now,
            );
        })
    }

    fn queue_mailbox_change_with_rules(
        &self,
        account: AccountId,
        change: &MailboxChange,
        local_rules: &str,
        now: i64,
    ) -> Result<(), StoreError> {
        // The web shell runs on one thread: nothing reads between the two.
        self.queue_mailbox_change(account, change, now)?;
        self.with(|s| {
            if s.accounts.contains_key(&account) {
                s.local_rules.insert(account, local_rules.to_owned());
            }
        })
    }

    fn queue_create_mailbox(
        &self,
        account: AccountId,
        name: &str,
        parent: Option<MailboxId>,
        now: i64,
    ) -> Result<Option<Mailbox>, StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return None;
            }
            let parent_remote = match parent {
                Some(p) => match s.mailboxes.get(&p) {
                    Some(m) if m.account == account => Some(m.remote_id.clone()),
                    _ => return None,
                },
                None => None,
            };
            let id = MailboxId(s.next_id());
            let temp = RemoteMailboxId(format!("local:{}", id.0));
            let mailbox = Mailbox {
                access: None,
                id,
                account,
                remote_id: temp.clone(),
                name: name.to_owned(),
                parent: parent_remote.clone(),
                role: None,
                total: Some(0),
                unread: Some(0),
                list_before: None,
                list_complete: false,
                backfill_cursor: None,
                backfill_done: false,
                local: false,
                local_role: None,
            };
            s.mailboxes.insert(id, mailbox.clone());
            s.push_operation(
                account,
                OperationKind::CreateMailbox {
                    temp,
                    name: name.to_owned(),
                    parent: parent_remote,
                },
                now,
            );
            Some(mailbox)
        })
    }

    fn complete_mailbox_creation(
        &self,
        account: AccountId,
        temp: &RemoteMailboxId,
        created: &RemoteMailbox,
    ) -> Result<(), StoreError> {
        self.finished.borrow_mut().created(account, &created.id);
        self.with(|s| {
            let swap = |id: &RemoteMailboxId| {
                if id == temp {
                    created.id.clone()
                } else {
                    id.clone()
                }
            };
            if let Some(local) = s.local_mailbox(account, temp) {
                if let Some(real) = s.local_mailbox(account, &created.id) {
                    for e in s.emails.values_mut() {
                        if e.mailboxes.remove(&local) {
                            e.mailboxes.insert(real);
                        }
                    }
                    s.mailboxes.remove(&local);
                } else if let Some(m) = s.mailboxes.get_mut(&local) {
                    m.remote_id = created.id.clone();
                }
            }
            for m in s.mailboxes.values_mut().filter(|m| m.account == account) {
                m.parent = m.parent.as_ref().map(swap);
            }
            for o in s.operations.values_mut().filter(|o| o.account == account) {
                match &mut o.kind {
                    OperationKind::ChangeEmail {
                        change: EmailChange::Mailboxes { remove, add, .. },
                        ..
                    } => {
                        for r in remove.iter_mut() {
                            *r = swap(r);
                        }
                        *add = swap(add);
                    }
                    OperationKind::CreateMailbox { parent, .. } => {
                        *parent = parent.as_ref().map(swap);
                    }
                    OperationKind::ChangeMailbox { change } => match change {
                        MailboxChange::Update {
                            mailbox, parent, ..
                        } => {
                            *mailbox = swap(mailbox);
                            *parent = parent.as_ref().map(swap);
                        }
                        MailboxChange::Destroy { mailboxes, .. } => {
                            for m in mailboxes.iter_mut() {
                                *m = swap(m);
                            }
                        }
                        MailboxChange::MarkRead { mailbox, .. }
                        | MailboxChange::Share { mailbox, .. } => *mailbox = swap(mailbox),
                        MailboxChange::Empty {
                            mailbox, children, ..
                        } => {
                            *mailbox = swap(mailbox);
                            for m in children.iter_mut() {
                                *m = swap(m);
                            }
                        }
                    },
                    _ => {}
                }
            }
        })
    }

    fn discard_placeholder_mailbox(
        &self,
        account: AccountId,
        temp: &RemoteMailboxId,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            let gone: Vec<MailboxId> = s
                .mailboxes
                .values()
                .filter(|m| {
                    m.account == account
                        && (&m.remote_id == temp || m.parent.as_ref() == Some(temp))
                })
                .map(|m| m.id)
                .collect();
            for id in gone {
                s.mailboxes.remove(&id);
                for e in s.emails.values_mut() {
                    e.mailboxes.remove(&id);
                }
            }
        })
    }

    fn auto_replies(&self, account: AccountId) -> Result<Option<AutoRepliesState>, StoreError> {
        self.with(|s| s.auto_replies.get(&account).cloned())
    }

    fn set_auto_replies_support(
        &self,
        account: AccountId,
        supported: bool,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            s.auto_replies
                .entry(account)
                .or_insert_with(|| AutoRepliesState {
                    supported,
                    settings: AutoReplySettings::default(),
                })
                .supported = supported;
        })
    }

    fn replace_auto_replies(
        &self,
        account: AccountId,
        settings: &AutoReplySettings,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            s.auto_replies.insert(
                account,
                AutoRepliesState {
                    supported: true,
                    settings: settings.clone(),
                },
            );
        })
    }

    fn queue_auto_replies(
        &self,
        account: AccountId,
        settings: &AutoReplySettings,
        now: i64,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return false;
            }
            s.auto_replies.insert(
                account,
                AutoRepliesState {
                    supported: true,
                    settings: settings.clone(),
                },
            );
            // The last save wins; an attempt in flight finishes first
            // because the runner handles operations in order.
            s.drop_waiting(account, |k| matches!(k, OperationKind::SetAutoReplies(_)));
            s.push_operation(
                account,
                OperationKind::SetAutoReplies(settings.clone()),
                now,
            );
            true
        })
    }

    fn rules(&self, account: AccountId) -> Result<Option<RulesState>, StoreError> {
        self.with(|s| s.rules.get(&account).cloned())
    }

    fn replace_rules(
        &self,
        account: AccountId,
        supported: bool,
        extensions: &[String],
        folder_separator: &str,
        script: &RulesScript,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            s.rules.insert(
                account,
                RulesState {
                    supported,
                    extensions: extensions.to_vec(),
                    folder_separator: folder_separator.to_owned(),
                    script: script.clone(),
                },
            );
        })
    }

    fn queue_rules(
        &self,
        account: AccountId,
        save: &RulesSave,
        now: i64,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return false;
            }
            let (supported, extensions, folder_separator) = s.rules.get(&account).map_or_else(
                || {
                    (
                        true,
                        Vec::new(),
                        nomailer_core::rules::DEFAULT_FOLDER_SEPARATOR.to_owned(),
                    )
                },
                |r| {
                    (
                        r.supported,
                        r.extensions.clone(),
                        r.folder_separator.clone(),
                    )
                },
            );
            s.rules.insert(
                account,
                RulesState {
                    supported,
                    extensions,
                    folder_separator,
                    script: RulesScript::Script {
                        name: save.script.clone(),
                        text: save.text.clone(),
                        active: true,
                    },
                },
            );
            s.drop_waiting(account, |k| matches!(k, OperationKind::SetRules { .. }));
            s.push_operation(
                account,
                OperationKind::SetRules {
                    save: Box::new(save.clone()),
                },
                now,
            );
            true
        })
    }

    fn local_rules(&self, account: AccountId) -> Result<Option<String>, StoreError> {
        self.with(|s| s.local_rules.get(&account).cloned())
    }

    fn set_local_rules(&self, account: AccountId, text: &str) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return false;
            }
            s.local_rules.insert(account, text.to_owned());
            true
        })
    }

    fn arrival_mark(&self, account: AccountId) -> Result<Option<ArrivalState>, StoreError> {
        self.with(|s| s.arrival_marks.get(&account).cloned())
    }

    fn set_arrival_mark(
        &self,
        account: AccountId,
        state: Option<&ArrivalState>,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            if !s.accounts.contains_key(&account) {
                return false;
            }
            match state {
                Some(state) => s.arrival_marks.insert(account, state.clone()),
                None => s.arrival_marks.remove(&account),
            };
            true
        })
    }

    fn set_mailbox_listing(
        &self,
        mailbox: MailboxId,
        before: Option<i64>,
        complete: bool,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(m) = s.mailboxes.get_mut(&mailbox) {
                m.list_before = before;
                m.list_complete = complete;
            }
        })
    }

    fn set_mailbox_backfill(
        &self,
        mailbox: MailboxId,
        cursor: Option<&str>,
        done: bool,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(m) = s.mailboxes.get_mut(&mailbox) {
                m.backfill_cursor = cursor.map(str::to_owned);
                m.backfill_done = done;
            }
        })
    }

    fn repaired_counts(
        &self,
        account: AccountId,
    ) -> Result<Vec<(MailboxId, u32, Option<u32>)>, StoreError> {
        self.with(|s| {
            let mut out: Vec<(MailboxId, u32, Option<u32>)> = s
                .repaired
                .iter()
                .filter(|(id, _)| s.mailboxes.get(id).is_some_and(|m| m.account == account))
                .map(|(id, (stored, total))| (*id, *stored, *total))
                .collect();
            out.sort_unstable_by_key(|r| r.0);
            out
        })
    }

    fn set_repaired_counts(
        &self,
        mailbox: MailboxId,
        counts: Option<(u32, Option<u32>)>,
    ) -> Result<(), StoreError> {
        self.with(|s| match counts {
            Some(c) if s.mailboxes.contains_key(&mailbox) => {
                s.repaired.insert(mailbox, c);
            }
            _ => {
                s.repaired.remove(&mailbox);
            }
        })
    }

    fn missing_remote_ids(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<RemoteEmailId>, StoreError> {
        self.with(|s| {
            ids.iter()
                .filter(|id| !s.by_remote.contains_key(&(account, (*id).clone())))
                .cloned()
                .collect()
        })
    }

    fn mailbox_stored_counts(
        &self,
        account: AccountId,
    ) -> Result<Vec<(MailboxId, u32)>, StoreError> {
        self.with(|s| {
            let mut counts: BTreeMap<MailboxId, u32> = BTreeMap::new();
            for e in s.emails.values().filter(|e| e.account == account) {
                for m in &e.mailboxes {
                    *counts.entry(*m).or_default() += 1;
                }
            }
            counts.into_iter().collect()
        })
    }

    fn mailbox_sync_state(&self, mailbox: MailboxId) -> Result<Option<String>, StoreError> {
        self.with(|s| {
            s.mailboxes
                .contains_key(&mailbox)
                .then(|| s.mailbox_states.get(&mailbox).cloned())
                .flatten()
        })
    }

    fn set_mailbox_sync_state(
        &self,
        mailbox: MailboxId,
        state: Option<&str>,
    ) -> Result<(), StoreError> {
        self.with(|s| match state {
            Some(state) if s.mailboxes.contains_key(&mailbox) => {
                s.mailbox_states.insert(mailbox, state.to_owned());
            }
            _ => {
                s.mailbox_states.remove(&mailbox);
            }
        })
    }

    fn remote_ids_in_mailbox(&self, mailbox: MailboxId) -> Result<Vec<RemoteEmailId>, StoreError> {
        self.with(|s| {
            s.emails
                .values()
                .filter(|e| e.mailboxes.contains(&mailbox))
                .map(|e| e.remote_id.clone())
                .collect()
        })
    }

    fn set_body_text(&self, _email: EmailId, _text: &str) -> Result<(), StoreError> {
        // Nothing is indexed: search is delegated to the server.
        Ok(())
    }

    /// Indexes no text, so a full-text query finds nothing; without one the
    /// filters select from the stored emails (card p4-19), as the SQLite
    /// store does, newest first.
    fn search_emails(
        &self,
        account: AccountId,
        query: Option<&str>,
        filters: &SearchFilters,
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError> {
        if query.is_some() {
            return Ok(Vec::new());
        }
        let contains = |hay: &str, value: &Option<String>| {
            let hay = hay.to_lowercase();
            value.as_deref().is_none_or(|v| {
                nomailer_core::search::filter_parts(v)
                    .iter()
                    .all(|p| hay.contains(&p.to_lowercase()))
            })
        };
        let people = |list: &[EmailAddress]| {
            list.iter()
                .map(|a| format!("{} {}", a.name.as_deref().unwrap_or(""), a.email))
                .collect::<Vec<_>>()
                .join(" ")
        };
        self.with(|s| {
            let mut rows: Vec<(EmailId, &EmailRow)> = s
                .emails
                .iter()
                .filter(|(id, e)| {
                    e.account == account
                        && filters.mailbox.is_none_or(|m| e.mailboxes.contains(&m))
                        && contains(&people(&e.from), &filters.from)
                        && contains(&people(&e.to), &filters.to)
                        && contains(e.subject.as_deref().unwrap_or(""), &filters.subject)
                        && (!filters.flagged || e.is_flagged())
                        && (!filters.unread || e.is_unread() || filters.held.contains(id))
                        && (!filters.has_attachment || e.has_attachment)
                        && filters
                            .after
                            .is_none_or(|t| e.received_at.is_some_and(|r| r >= t))
                        && filters
                            .before
                            .is_none_or(|t| e.received_at.is_some_and(|r| r < t))
                        && filters.within.as_ref().is_none_or(|w| w.contains(id))
                        && filters
                            .keyword
                            .as_ref()
                            .is_none_or(|k| e.keywords.contains(k))
                })
                .map(|(id, e)| (*id, e))
                .collect();
            rows.sort_by_key(|(id, e)| std::cmp::Reverse(e.key(*id)));
            rows.into_iter()
                .take(limit as usize)
                .map(|(id, e)| e.item(id, &s.mailboxes))
                .collect()
        })
    }

    fn recent_senders(
        &self,
        account: AccountId,
        scan: u32,
    ) -> Result<Vec<EmailAddress>, StoreError> {
        self.with(|s| {
            let mut rows: Vec<(&EmailId, &EmailRow)> = s
                .emails
                .iter()
                .filter(|(_, e)| e.account == account)
                .collect();
            rows.sort_by(|a, b| {
                b.1.received_at
                    .cmp(&a.1.received_at)
                    .then_with(|| b.0.cmp(a.0))
            });
            let mut seen = std::collections::HashSet::new();
            let mut out = Vec::new();
            for (_, e) in rows.into_iter().take(scan as usize) {
                for a in &e.from {
                    if seen.insert(a.email.to_lowercase()) {
                        out.push(a.clone());
                    }
                }
            }
            out
        })
    }

    fn recent_correspondents(
        &self,
        account: AccountId,
        scan: u32,
    ) -> Result<Vec<Correspondent>, StoreError> {
        self.with(|s| {
            let mut rows: Vec<(&EmailId, &EmailRow)> = s
                .emails
                .iter()
                .filter(|(_, e)| e.account == account)
                .collect();
            rows.sort_by(|a, b| {
                b.1.received_at
                    .cmp(&a.1.received_at)
                    .then_with(|| b.0.cmp(a.0))
            });
            let mut tally = nomailer_core::shell::RecipientTally::default();
            for (_, e) in rows.into_iter().take(scan as usize) {
                let names: Vec<EmailAddress> = e.from.iter().chain(e.to.iter()).cloned().collect();
                tally.add(&names, e.received_at.unwrap_or(0));
            }
            tally.finish()
        })
    }

    fn dismiss_suggestion(
        &self,
        account: AccountId,
        email: &str,
        at: i64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if s.accounts.contains_key(&account) {
                s.dismissed
                    .insert((account, email.trim().to_lowercase()), at);
            }
        })
    }

    fn dismissed_suggestions(&self, account: AccountId) -> Result<Vec<(String, i64)>, StoreError> {
        self.with(|s| {
            s.dismissed
                .iter()
                .filter(|((a, _), _)| *a == account)
                .map(|((_, e), at)| (e.clone(), *at))
                .collect()
        })
    }

    fn emails_with_addresses(
        &self,
        account: AccountId,
        addresses: &[String],
        limit: u32,
    ) -> Result<Vec<EmailListItem>, StoreError> {
        let wanted: Vec<String> = addresses.iter().map(|a| a.to_lowercase()).collect();
        self.with(|s| {
            let mut rows: Vec<(&EmailId, &EmailRow)> = s
                .emails
                .iter()
                .filter(|(_, e)| {
                    e.account == account
                        && e.from
                            .iter()
                            .chain(e.to.iter())
                            .any(|a| wanted.contains(&a.email.trim().to_lowercase()))
                })
                .collect();
            rows.sort_by(|a, b| {
                b.1.received_at
                    .cmp(&a.1.received_at)
                    .then_with(|| b.0.cmp(a.0))
            });
            rows.into_iter()
                .take(limit as usize)
                .map(|(id, e)| e.item(*id, &s.mailboxes))
                .collect()
        })
    }

    fn emails_by_remote(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<EmailListItem>, StoreError> {
        self.with(|s| {
            ids.iter()
                .filter_map(|r| {
                    let id = *s.by_remote.get(&(account, r.clone()))?;
                    s.emails.get(&id).map(|e| e.item(id, &s.mailboxes))
                })
                .collect()
        })
    }

    fn emails_with_keyword_prefix(
        &self,
        account: AccountId,
        prefix: &str,
    ) -> Result<Vec<EmailListItem>, StoreError> {
        if prefix.is_empty() {
            return Ok(Vec::new());
        }
        self.with(|s| {
            let mut rows: Vec<(EmailId, &EmailRow)> = s
                .emails
                .iter()
                .filter(|(_, e)| {
                    e.account == account
                        && e.keywords.iter().any(|k| k.as_str().starts_with(prefix))
                })
                .map(|(id, e)| (*id, e))
                .collect();
            rows.sort_by_key(|(id, e)| std::cmp::Reverse(e.key(*id)));
            rows.into_iter()
                .map(|(id, e)| e.item(id, &s.mailboxes))
                .collect()
        })
    }

    fn queue_report(
        &self,
        account: AccountId,
        report: &PendingReport,
        now: i64,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            s.push_operation(
                account,
                OperationKind::SendReport(Box::new(report.clone())),
                now,
            );
        })
    }

    fn set_report_checkpoint(
        &self,
        op: OperationId,
        checkpoint: Option<&WriteCheckpoint>,
        unconfirmed: bool,
    ) -> Result<(), StoreError> {
        self.with(|s| {
            if let Some(Operation {
                kind: OperationKind::SendReport(report),
                ..
            }) = s.operations.get_mut(&op)
            {
                report.checkpoint = checkpoint.cloned();
                report.unconfirmed = unconfirmed;
            }
        })
    }

    fn samples_by_remote(
        &self,
        account: AccountId,
        ids: &[RemoteEmailId],
    ) -> Result<Vec<nomailer_core::model::SampleEmail>, StoreError> {
        self.with(|s| {
            ids.iter()
                .filter_map(|id| {
                    let local = s.by_remote.get(&(account, id.clone()))?;
                    let e = s.emails.get(local)?;
                    Some(nomailer_core::model::SampleEmail {
                        id: id.clone(),
                        message_id: e.message_id.clone(),
                        size: e.size,
                    })
                })
                .collect()
        })
    }

    fn rebuild_account(
        &self,
        account: AccountId,
        plan: &nomailer_core::account_change::RebuildPlan,
    ) -> Result<(), StoreError> {
        self.finished.borrow_mut().forget_account(account);
        self.with(|s| s.rebuild(account, plan))
    }

    fn held_changes(
        &self,
        account: AccountId,
    ) -> Result<Vec<nomailer_core::account_change::HeldChange>, StoreError> {
        self.with(|s| s.held_changes_of(account))
    }

    fn remove_held_changes(&self, ids: &[i64]) -> Result<(), StoreError> {
        self.with(|s| {
            for id in ids {
                s.held_changes.remove(id);
            }
        })
    }

    fn drop_held_changes(&self, ids: &[i64]) -> Result<(), StoreError> {
        self.with(|s| {
            for id in ids {
                if let Some((_, h)) = s.held_changes.get_mut(id) {
                    h.dropped = true;
                }
            }
        })
    }

    fn emails_by_message_id(
        &self,
        account: AccountId,
        message_id: &str,
    ) -> Result<Vec<EmailId>, StoreError> {
        self.with(|s| {
            s.emails
                .iter()
                .filter(|(_, e)| {
                    e.account == account
                        && e.message_id.as_deref() == Some(message_id)
                        && !on_computer(&e.remote_id.0)
                })
                .map(|(id, _)| *id)
                .collect()
        })
    }

    fn local_mail_usage(&self, account: AccountId) -> Result<(u32, u64), StoreError> {
        self.with(|s| {
            s.emails
                .iter()
                .filter(|(_, e)| e.account == account && on_computer(&e.remote_id.0))
                .fold((0u32, 0u64), |(n, size), (id, e)| {
                    let bytes = s.bodies.get(id).map_or(e.size, |b| b.raw.len() as u64);
                    (n + 1, size + bytes)
                })
        })
    }

    fn local_duplicates(&self, account: AccountId) -> Result<Vec<EmailId>, StoreError> {
        self.with(|s| s.local_duplicates_of(account))
    }

    fn delete_local_emails(
        &self,
        account: AccountId,
        ids: &[EmailId],
    ) -> Result<usize, StoreError> {
        self.with(|s| s.delete_local(account, ids))
    }

    fn has_local_copy(
        &self,
        account: AccountId,
        message_id: &str,
        size: u64,
    ) -> Result<bool, StoreError> {
        self.with(|s| {
            s.emails.values().any(|e| {
                e.account == account
                    && on_computer(&e.remote_id.0)
                    && e.size == size
                    && e.message_id.as_deref() == Some(message_id)
            })
        })
    }

    fn restart_downloads(
        &self,
        account: AccountId,
        state: Option<&str>,
        connection: Option<&nomailer_core::account_change::NewConnection>,
    ) -> Result<(), StoreError> {
        self.finished.borrow_mut().forget_account(account);
        self.with(|s| s.restart_downloads(account, state, connection))
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    nomailer_store_tests::conformance!(MemStore::new());

    #[test]
    fn nothing_is_indexed_for_local_search() {
        let store = MemStore::new();
        store.set_body_text(EmailId(1), "budget").unwrap();
        assert!(
            store
                .search_emails(
                    AccountId(1),
                    Some("\"budget\"*"),
                    &SearchFilters::default(),
                    10
                )
                .unwrap()
                .is_empty()
        );
    }
}
