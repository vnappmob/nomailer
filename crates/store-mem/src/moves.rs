//! A moved mailbox and local mail (card ux-41, D51, slices 3 to 5), as
//! `crates/store-sqlite/src/moves.rs` does it.

use std::collections::BTreeSet;

use nomailer_core::account_change::{HeldChange, OLD_SERVER_MAY_SEND, RebuildPlan};
use nomailer_core::backend::mail::{Keyword, RemoteEmailId, RemoteMailboxId};
use nomailer_core::model::{
    AccountId, DraftStatus, EmailId, IdentityId, LocalSignature, Mailbox, MailboxId, ON_COMPUTER,
    ON_COMPUTER_ROOT, Operation, OperationId, OperationKind, OperationState, ReplySignature,
    on_computer,
};

use crate::State;

/// The name of the parent folder of local mail.
const ON_COMPUTER_NAME: &str = "On this computer";

/// A signature held by address through a rebuild.
#[derive(Clone)]
pub(crate) struct HeldSignature {
    text: String,
    html: String,
    local: Option<LocalSignature>,
    reply: Option<ReplySignature>,
}

impl State {
    pub(crate) fn rebuild(&mut self, account: AccountId, plan: &RebuildPlan) {
        // Signatures by address; the first identity of an address wins.
        let mut identities: Vec<_> = self
            .identities
            .values()
            .filter(|i| i.account == account)
            .cloned()
            .collect();
        identities.sort_by_key(|i| {
            (
                std::cmp::Reverse(self.identity_position.get(&i.id).copied()),
                std::cmp::Reverse(i.id),
            )
        });
        for i in &identities {
            self.held_signatures.insert(
                (account, i.email.to_lowercase()),
                HeldSignature {
                    text: i.text_signature.clone(),
                    html: i.html_signature.clone(),
                    local: self.local_signatures.get(&i.id).cloned(),
                    reply: i.reply_signature.clone(),
                },
            );
        }
        let gone: BTreeSet<IdentityId> = identities.iter().map(|i| i.id).collect();
        for d in self.drafts.values_mut().filter(|d| d.account == account) {
            if let Some(id) = d.content.identity.filter(|id| gone.contains(id)) {
                if let Some(i) = identities.iter().find(|i| i.id == id) {
                    self.draft_identity_emails
                        .insert(d.id, i.email.to_lowercase());
                }
                d.content.identity = None;
            }
            d.remote_id = None;
            d.checkpoint = None;
            d.unconfirmed = false;
        }
        for id in &plan.held_sends {
            if let Some(d) = self.drafts.get_mut(id)
                && d.account == account
            {
                d.held = None;
                d.status = DraftStatus::Sending;
                let op = OperationId(self.next_id());
                self.operations.insert(
                    op,
                    Operation {
                        id: op,
                        account,
                        kind: OperationKind::Send(*id),
                        state: OperationState::Failed,
                        attempts: 1,
                        next_attempt_at: plan.now,
                        last_error: Some(OLD_SERVER_MAY_SEND.to_owned()),
                    },
                );
            }
        }
        for id in &gone {
            self.identities.remove(id);
            self.identity_position.remove(id);
            self.local_signatures.remove(id);
        }

        for h in &plan.held {
            let id = self.next_id();
            self.held_changes.insert(
                id,
                (
                    account,
                    HeldChange {
                        id,
                        dropped: false,
                        ..h.clone()
                    },
                ),
            );
        }
        for op in &plan.dropped {
            if self
                .operations
                .get(op)
                .is_some_and(|o| o.account == account)
            {
                self.operations.remove(op);
            }
        }
        for (op, text) in &plan.refused {
            if let Some(o) = self.operations.get_mut(op)
                && o.account == account
            {
                o.state = OperationState::Failed;
                o.last_error = Some((*text).to_owned());
            }
        }

        let kept = |remote: &RemoteMailboxId| plan.kept_folders.contains(remote);
        let has_mail = self
            .emails
            .values()
            .any(|e| e.account == account && !on_computer(&e.remote_id.0));
        if plan.keep_downloaded && has_mail {
            self.convert_downloaded(account, &plan.kept_folders);
        }

        let gone: BTreeSet<MailboxId> = self
            .mailboxes
            .values()
            .filter(|m| m.account == account && !m.local && !kept(&m.remote_id))
            .map(|m| m.id)
            .collect();
        self.mailboxes.retain(|id, _| !gone.contains(id));
        for id in &gone {
            self.mailbox_states.remove(id);
        }
        let emails: Vec<EmailId> = self
            .emails
            .iter()
            .filter(|(_, e)| e.account == account && !on_computer(&e.remote_id.0))
            .map(|(id, _)| *id)
            .collect();
        for id in emails {
            self.remove_email(id);
        }
        for e in self.emails.values_mut() {
            e.mailboxes.retain(|m| !gone.contains(m));
        }
        self.quotas.remove(&account);
        self.directories.remove(&account);
        self.principals.remove(&account);
        self.listed.remove(&account);
        self.pim.rebuild(account, &plan.held_objects);
        let linked: Vec<AccountId> = self
            .accounts
            .values()
            .filter(|a| a.parent == Some(account))
            .map(|a| a.id)
            .collect();
        for id in linked {
            self.remove_account_rows(id);
        }
        if let Some(a) = self.accounts.get_mut(&account) {
            a.mail_state = None;
            if let Some(c) = &plan.connection {
                a.session_url.clone_from(&c.session_url);
                a.username.clone_from(&c.username);
            }
        }
        if let Some(c) = &plan.connection {
            if c.pending_secret {
                self.pending_secrets.insert(account);
            } else {
                self.pending_secrets.remove(&account);
            }
        }
        self.fingerprints.remove(&account);
        if let Some(p) = self.body_policies.get_mut(&account) {
            p.cut = None;
        }
        self.recount_local(account);
    }

    /// Attaches held signatures and drafts to the identity with the same
    /// address, after identities were listed.
    pub(crate) fn attach_held(&mut self, account: AccountId) {
        let keys: Vec<(AccountId, String)> = self
            .held_signatures
            .keys()
            .filter(|(a, _)| *a == account)
            .cloned()
            .collect();
        for key in keys {
            let mut matching: Vec<_> = self
                .identities
                .values()
                .filter(|i| i.account == account && i.email.to_lowercase() == key.1)
                .map(|i| (self.identity_position.get(&i.id).copied(), i.id))
                .collect();
            matching.sort();
            let Some(&(_, id)) = matching.first() else {
                continue;
            };
            let Some(held) = self.held_signatures.remove(&key) else {
                continue;
            };
            let differs = (!held.text.is_empty() || !held.html.is_empty())
                && self.identities.get(&id).is_some_and(|i| {
                    i.text_signature != held.text || i.html_signature != held.html
                });
            if let Some(i) = self.identities.get_mut(&id) {
                if differs {
                    i.text_signature.clone_from(&held.text);
                    i.html_signature.clone_from(&held.html);
                }
                if held.reply.is_some() {
                    i.reply_signature.clone_from(&held.reply);
                }
            }
            if differs {
                self.push_operation(
                    account,
                    OperationKind::SetSignature {
                        identity: id,
                        text: held.text.clone(),
                        html: held.html.clone(),
                    },
                    0,
                );
            }
            if let Some(local) = held.local {
                self.local_signatures.insert(id, local);
            }
        }
        let waiting: Vec<(nomailer_core::model::DraftId, String)> = self
            .draft_identity_emails
            .iter()
            .map(|(d, e)| (*d, e.clone()))
            .collect();
        for (draft, email) in waiting {
            let Some(d) = self.drafts.get(&draft) else {
                self.draft_identity_emails.remove(&draft);
                continue;
            };
            if d.account != account || d.content.identity.is_some() {
                continue;
            }
            let mut matching: Vec<_> = self
                .identities
                .values()
                .filter(|i| i.account == account && i.email.to_lowercase() == email)
                .map(|i| (self.identity_position.get(&i.id).copied(), i.id))
                .collect();
            matching.sort();
            if let Some(&(_, id)) = matching.first() {
                if let Some(d) = self.drafts.get_mut(&draft) {
                    d.content.identity = Some(id);
                }
                self.draft_identity_emails.remove(&draft);
            }
        }
    }

    /// Recounts the account's local folders.
    pub(crate) fn recount_local(&mut self, account: AccountId) {
        let ids: Vec<MailboxId> = self
            .mailboxes
            .values()
            .filter(|m| m.account == account && m.local)
            .map(|m| m.id)
            .collect();
        for id in ids {
            let (total, unread) = self
                .emails
                .values()
                .filter(|e| e.mailboxes.contains(&id))
                .fold((0u32, 0u32), |(t, u), e| {
                    (
                        t + 1,
                        u + u32::from(!e.keywords.contains(&Keyword::new(Keyword::SEEN))),
                    )
                });
            if let Some(m) = self.mailboxes.get_mut(&id) {
                m.total = Some(total);
                m.unread = Some(unread);
            }
        }
    }

    pub(crate) fn held_changes_of(&self, account: AccountId) -> Vec<HeldChange> {
        self.held_changes
            .values()
            .filter(|(a, _)| *a == account)
            .map(|(_, h)| h.clone())
            .collect()
    }

    fn is_local_mail(&self, id: EmailId, account: AccountId) -> bool {
        self.emails
            .get(&id)
            .is_some_and(|e| e.account == account && on_computer(&e.remote_id.0))
    }

    pub(crate) fn local_duplicates_of(&self, account: AccountId) -> Vec<EmailId> {
        self.emails
            .iter()
            .filter(|(_, l)| l.account == account && on_computer(&l.remote_id.0))
            .filter(|(_, l)| {
                l.message_id.as_ref().is_some_and(|mid| {
                    self.emails.values().any(|s| {
                        s.account == account
                            && !on_computer(&s.remote_id.0)
                            && s.message_id.as_ref() == Some(mid)
                            && s.size == l.size
                    })
                })
            })
            .map(|(id, _)| *id)
            .collect()
    }

    pub(crate) fn delete_local(&mut self, account: AccountId, ids: &[EmailId]) -> usize {
        let mut deleted = 0;
        for id in ids {
            if self.is_local_mail(*id, account) {
                self.remove_email(*id);
                deleted += 1;
            }
        }
        self.recount_local(account);
        deleted
    }

    pub(crate) fn restart_downloads(
        &mut self,
        account: AccountId,
        state: Option<&str>,
        connection: Option<&nomailer_core::account_change::NewConnection>,
    ) {
        self.convert_downloaded(account, &[]);
        // Their effect is in the store; their ids name the old server's mail.
        self.operations.retain(|_, o| {
            o.account != account
                || !matches!(
                    o.kind,
                    OperationKind::ChangeEmail { .. } | OperationKind::ChangeMailbox { .. }
                )
        });
        if let Some(a) = self.accounts.get_mut(&account) {
            a.mail_state = state.map(str::to_owned);
            if let Some(c) = connection {
                a.session_url.clone_from(&c.session_url);
                a.username.clone_from(&c.username);
            }
        }
        if let Some(c) = connection {
            if c.pending_secret {
                self.pending_secrets.insert(account);
            } else {
                self.pending_secrets.remove(&account);
            }
        }
        self.fingerprints.remove(&account);
        self.recount_local(account);
    }

    /// Turns every folder of the account that is not local (except the
    /// placeholders in `kept`) into a local folder under "On this computer",
    /// and every message into local mail.
    fn convert_downloaded(&mut self, account: AccountId, kept: &[RemoteMailboxId]) {
        let kept = |remote: &RemoteMailboxId| kept.contains(remote);
        let root = match self.local_mailbox(account, &RemoteMailboxId(ON_COMPUTER_ROOT.into())) {
            Some(id) => id,
            None => {
                let id = MailboxId(self.next_id());
                self.mailboxes.insert(
                    id,
                    Mailbox {
                        id,
                        account,
                        remote_id: RemoteMailboxId(ON_COMPUTER_ROOT.into()),
                        name: ON_COMPUTER_NAME.into(),
                        parent: None,
                        role: None,
                        total: None,
                        unread: None,
                        list_before: None,
                        list_complete: true,
                        backfill_cursor: None,
                        backfill_done: true,
                        access: None,
                        local: true,
                        local_role: None,
                    },
                );
                id
            }
        };
        let converted: Vec<(MailboxId, RemoteMailboxId)> = self
            .mailboxes
            .values()
            .filter(|m| m.account == account && !m.local && !kept(&m.remote_id))
            .map(|m| (m.id, m.remote_id.clone()))
            .collect();
        let new_id = |remote: &RemoteMailboxId| {
            converted
                .iter()
                .find(|(_, r)| r == remote)
                .map(|(id, _)| RemoteMailboxId(format!("{ON_COMPUTER}{}", id.0)))
        };
        let parents: Vec<(MailboxId, RemoteMailboxId)> = converted
            .iter()
            .map(|(id, _)| {
                let parent = self
                    .mailboxes
                    .get(id)
                    .and_then(|m| m.parent.as_ref())
                    .and_then(new_id)
                    .unwrap_or_else(|| RemoteMailboxId(ON_COMPUTER_ROOT.into()));
                (*id, parent)
            })
            .collect();
        for (id, parent) in parents {
            if let Some(m) = self.mailboxes.get_mut(&id) {
                m.remote_id = RemoteMailboxId(format!("{ON_COMPUTER}{}", id.0));
                m.parent = Some(parent);
                m.local = true;
                m.local_role = m.role.take();
                m.access = None;
                m.list_complete = true;
                m.backfill_done = true;
                m.backfill_cursor = None;
            }
            self.mailbox_states.remove(&id);
        }
        let _ = root;
        let emails: Vec<EmailId> = self
            .emails
            .iter()
            .filter(|(_, e)| e.account == account && !on_computer(&e.remote_id.0))
            .map(|(id, _)| *id)
            .collect();
        for id in emails {
            if let Some(e) = self.emails.get_mut(&id) {
                let old = std::mem::replace(
                    &mut e.remote_id,
                    RemoteEmailId(format!("{ON_COMPUTER}{}", id.0)),
                );
                self.by_remote.remove(&(account, old));
                self.by_remote.insert((account, e.remote_id.clone()), id);
            }
        }
    }
}
