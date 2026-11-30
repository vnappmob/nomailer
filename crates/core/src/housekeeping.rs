//! Folder and list housekeeping (card p4-19): renaming, moving and deleting
//! folders, marking a folder read, emptying Deleted Items and Junk, Junk and
//! Not junk, and blocked senders.
//!
//! Every command writes the store and enqueues an operation in one step, as
//! the commands of [`crate::queue`] do; [`crate::queue::run_due`] sends
//! them. See the architecture document, "P4: folder and list housekeeping".

use crate::backend::mail::{
    EmailChange, Keyword, MailboxChange, MailboxRole, RemoteEmailId, RemoteMailboxId,
};
use crate::model::{AccountId, EmailId, Mailbox, MailboxId};
use crate::queue::{QueueError, save_blocked, set_keyword};
use crate::rules;
use crate::shell::{Clock, Store};

/// Longest folder name accepted, in characters.
const MAX_FOLDER_NAME: usize = 255;

/// Checks a folder name and returns it trimmed.
///
/// # Errors
///
/// Fails if the name is empty, too long or holds a control character.
pub fn folder_name(name: &str) -> Result<&str, QueueError> {
    let name = name.trim();
    if name.is_empty() {
        return Err(QueueError::Invalid("Enter a name for the folder.".into()));
    }
    if name.chars().count() > MAX_FOLDER_NAME || name.chars().any(char::is_control) {
        return Err(QueueError::Invalid(
            "That folder name is not valid. Use up to 255 characters without control characters."
                .into(),
        ));
    }
    Ok(name)
}

/// A folder of the account with the rest of its tree.
struct Tree {
    all: Vec<Mailbox>,
    folder: Mailbox,
}

impl Tree {
    fn load<S: Store>(store: &S, mailbox: MailboxId) -> Result<Self, QueueError> {
        let folder = store.mailbox(mailbox)?.ok_or(QueueError::NotFound)?;
        let all = store.mailboxes(folder.account)?;
        Ok(Self { all, folder })
    }

    fn by_remote(&self, id: &RemoteMailboxId) -> Option<&Mailbox> {
        self.all.iter().find(|m| &m.remote_id == id)
    }

    fn role(&self, role: MailboxRole) -> Option<&Mailbox> {
        self.all.iter().find(|m| m.role == Some(role))
    }

    /// True when `id` is `ancestor` or a folder under it. The depth bound
    /// guards against a server that sent a cycle.
    fn is_within(&self, id: &RemoteMailboxId, ancestor: &RemoteMailboxId) -> bool {
        let mut at = Some(id.clone());
        for _ in 0..64 {
            match at {
                Some(ref a) if a == ancestor => return true,
                Some(a) => at = self.by_remote(&a).and_then(|m| m.parent.clone()),
                None => return false,
            }
        }
        false
    }

    /// The folders under `id`, deepest first.
    fn descendants(&self, id: &RemoteMailboxId) -> Vec<RemoteMailboxId> {
        let mut out: Vec<(usize, RemoteMailboxId)> = self
            .all
            .iter()
            .filter(|m| &m.remote_id != id && self.is_within(&m.remote_id, id))
            .map(|m| (self.depth(&m.remote_id), m.remote_id.clone()))
            .collect();
        out.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
        out.into_iter().map(|(_, id)| id).collect()
    }

    fn depth(&self, id: &RemoteMailboxId) -> usize {
        let mut depth = 0;
        let mut at = self.by_remote(id).and_then(|m| m.parent.clone());
        while let Some(p) = at.filter(|_| depth < 64) {
            depth += 1;
            at = self.by_remote(&p).and_then(|m| m.parent.clone());
        }
        depth
    }

    /// The server ids of the mail stored in these folders that is in no
    /// other folder: what deleting them for good removes. With `bounded`,
    /// that folder's mail counts only when received before the time.
    /// Placeholders and mail only on this computer have no server copy.
    fn stored_mail<S: Store>(
        &self,
        store: &S,
        folders: &[RemoteMailboxId],
        bounded: Option<(&RemoteMailboxId, i64)>,
    ) -> Result<Vec<RemoteEmailId>, QueueError> {
        let mut out = std::collections::BTreeSet::new();
        for remote in folders {
            let Some(m) = self.by_remote(remote) else {
                continue;
            };
            let limit = bounded.filter(|(b, _)| *b == remote).map(|(_, t)| t);
            for e in store.emails_only_in(m.id, folders, limit)? {
                if !crate::model::on_computer(&e.0) && !e.0.starts_with("local:") {
                    out.insert(e);
                }
            }
        }
        // Mail kept in the bounded folder because it is newer than the bound
        // stays stored, even when a folder deleted with it holds it too, so
        // its server copy stays as well.
        if let Some((remote, limit)) = bounded
            && let Some(m) = self.by_remote(remote)
        {
            let older: std::collections::BTreeSet<RemoteEmailId> = store
                .emails_only_in(m.id, folders, Some(limit))?
                .into_iter()
                .collect();
            for e in store.emails_only_in(m.id, folders, None)? {
                if !older.contains(&e) {
                    out.remove(&e);
                }
            }
        }
        Ok(out.into_iter().collect())
    }

    /// Refuses a folder with a role.
    fn editable(&self) -> Result<(), QueueError> {
        if self.folder.role.is_some() {
            return Err(QueueError::Invalid(
                "This folder is one of the account's standard folders and cannot be renamed, \
                 moved or deleted."
                    .into(),
            ));
        }
        Ok(())
    }

    /// Refuses a name that a sibling under `parent` already has.
    fn name_free(&self, name: &str, parent: Option<&RemoteMailboxId>) -> Result<(), QueueError> {
        let lower = name.to_lowercase();
        let taken = self.all.iter().any(|m| {
            m.id != self.folder.id && m.parent.as_ref() == parent && m.name.to_lowercase() == lower
        });
        if taken {
            return Err(QueueError::Invalid(
                "A folder with that name already exists there.".into(),
            ));
        }
        Ok(())
    }
}

/// Why a change that mixes folders on this computer with folders on the
/// server is refused (card ux-41, D51).
pub const MIXED_FOLDERS: &str = "Folders on this computer and folders on the server can't be \
     mixed. To move mail to the server, use Upload to server.";

fn queue<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    change: &MailboxChange,
) -> Result<(), QueueError> {
    check(store, account, change)?;
    Ok(store.queue_mailbox_change(account, change, clock.now_unix_millis())?)
}

/// Refuses a change that mixes folders on this computer with others, or
/// that the folders' rights do not allow.
fn check<S: Store>(
    store: &S,
    account: AccountId,
    change: &MailboxChange,
) -> Result<(), QueueError> {
    let folders = change.mailboxes();
    let local = folders
        .iter()
        .filter(|m| crate::model::on_computer(&m.0))
        .count();
    if local != 0 && local != folders.len() {
        return Err(QueueError::Invalid(MIXED_FOLDERS.into()));
    }
    folder_rights(store, account, change)
}

/// Refuses a folder change the folder's rights do not allow (cards p4-16,
/// p4-17): renaming and moving need `mayRename` (and `mayCreateChild` on a
/// new parent), deleting needs `mayDelete`, marking read `maySetSeen` and
/// emptying `mayRemoveItems`. Folders without reported rights allow
/// everything.
fn folder_rights<S: Store>(
    store: &S,
    account: AccountId,
    change: &MailboxChange,
) -> Result<(), QueueError> {
    use crate::share::{mailbox as right, mailbox_allows};
    let folders = store.mailboxes(account)?;
    let check = |id: &RemoteMailboxId, needed: &str| -> Result<(), QueueError> {
        match folders.iter().find(|m| &m.remote_id == id) {
            Some(m) if !mailbox_allows(m.access.as_ref(), needed) => {
                Err(QueueError::Invalid(format!(
                    "You do not have permission to change the folder \u{201c}{}\u{201d}.",
                    m.name
                )))
            }
            _ => Ok(()),
        }
    };
    match change {
        MailboxChange::Update {
            mailbox, parent, ..
        } => {
            let stored = folders.iter().find(|m| &m.remote_id == mailbox);
            let trash = folders
                .iter()
                .find(|m| m.role == Some(crate::backend::mail::MailboxRole::Trash))
                .map(|m| &m.remote_id);
            if parent.is_some() && parent.as_ref() == trash {
                check(mailbox, right::DELETE)?;
            } else {
                check(mailbox, right::RENAME)?;
            }
            if let Some(p) = parent
                && stored.and_then(|m| m.parent.as_ref()) != Some(p)
            {
                check(p, right::CREATE_CHILD)?;
            }
            Ok(())
        }
        MailboxChange::Destroy { mailboxes, .. } => {
            mailboxes.iter().try_for_each(|m| check(m, right::DELETE))
        }
        MailboxChange::MarkRead { mailbox, .. } => check(mailbox, right::SET_SEEN),
        MailboxChange::Empty { mailbox, .. } => check(mailbox, right::REMOVE_ITEMS),
        MailboxChange::Share { mailbox, .. } => check(mailbox, right::SHARE),
    }
}

/// Renames a folder. Folders with a role cannot be renamed.
///
/// # Errors
///
/// Fails if the folder does not exist or has a role, the name is not valid
/// or a sibling has it, or the store fails.
pub fn rename_mailbox<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
    name: &str,
) -> Result<(), QueueError> {
    let tree = Tree::load(store, mailbox)?;
    tree.editable()?;
    let name = folder_name(name)?;
    if name == tree.folder.name {
        return Ok(());
    }
    tree.name_free(name, tree.folder.parent.as_ref())?;
    let parent = tree.folder.parent.clone();
    queue_update(store, clock, &tree, name, parent)
}

/// Moves a folder under `parent`, or to the top level without one.
///
/// # Errors
///
/// Fails if a folder does not exist or is of another account, the folder
/// has a role, `parent` is the folder or under it, a folder there has the
/// same name, or the store fails.
pub fn move_mailbox<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
    parent: Option<MailboxId>,
) -> Result<(), QueueError> {
    let tree = Tree::load(store, mailbox)?;
    tree.editable()?;
    let parent = match parent {
        Some(p) => {
            let p = tree
                .all
                .iter()
                .find(|m| m.id == p)
                .ok_or(QueueError::NotFound)?;
            if tree.is_within(&p.remote_id, &tree.folder.remote_id) {
                return Err(QueueError::Invalid(
                    "A folder cannot be moved into itself or a folder under it.".into(),
                ));
            }
            Some(p.remote_id.clone())
        }
        None => None,
    };
    if parent == tree.folder.parent {
        return Ok(());
    }
    tree.name_free(&tree.folder.name, parent.as_ref())?;
    let name = tree.folder.name.clone();
    queue_update(store, clock, &tree, &name, parent)
}

/// Queues a rename or move of the tree's folder, with the account's local
/// rules following it (card p6-03, D74) in the same store write.
fn queue_update<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    tree: &Tree,
    name: &str,
    parent: Option<RemoteMailboxId>,
) -> Result<(), QueueError> {
    let change = MailboxChange::Update {
        mailbox: tree.folder.remote_id.clone(),
        name: name.to_owned(),
        parent: parent.clone(),
    };
    match following_rules(store, tree, name, parent.as_ref())? {
        Some(rules) => {
            check(store, tree.folder.account, &change)?;
            Ok(store.queue_mailbox_change_with_rules(
                tree.folder.account,
                &change,
                &rules,
                clock.now_unix_millis(),
            )?)
        }
        None => queue(store, clock, tree.folder.account, &change),
    }
}

/// The account's local rules rewritten for the tree's folder renamed to
/// `name` under `parent`, when a rule moves mail into it or a folder under
/// it. A move into Deleted Items is a delete: the rules keep the old path,
/// so their mail stays in the Inbox until the folder is back.
fn following_rules<S: Store>(
    store: &S,
    tree: &Tree,
    name: &str,
    parent: Option<&RemoteMailboxId>,
) -> Result<Option<String>, QueueError> {
    let account = tree.folder.account;
    let Some(text) = store.local_rules(account)? else {
        return Ok(None);
    };
    if crate::model::on_computer(&tree.folder.remote_id.0) {
        return Ok(None);
    }
    if let (Some(p), Some(trash)) = (parent, tree.role(MailboxRole::Trash))
        && tree.is_within(p, &trash.remote_id)
    {
        return Ok(None);
    }
    let separator = crate::queue::rule_folder_separator(store, account)?;
    let at = tree
        .all
        .iter()
        .position(|m| m.id == tree.folder.id)
        .ok_or(QueueError::NotFound)?;
    let path_of = |all: &[Mailbox]| {
        rules::folder_paths(all, &separator)
            .into_iter()
            .nth(at)
            .map(|p| p.path)
    };
    let Some(old) = path_of(&tree.all) else {
        return Ok(None);
    };
    let mut after = tree.all.clone();
    if let Some(m) = after.get_mut(at) {
        name.clone_into(&mut m.name);
        m.parent = parent.cloned();
    }
    let Some(new) = path_of(&after) else {
        return Ok(None);
    };
    Ok(rules::local::follow_folder(&text, &old, &new, &separator))
}

/// What deleting a folder does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderDeletion {
    /// The folder moves into Deleted Items with everything in it.
    ToDeletedItems,
    /// The folder is in Deleted Items, or the account has none: it is
    /// deleted for good with its mail and subfolders.
    Permanently,
}

/// What [`delete_mailbox`] would do with the folder.
///
/// # Errors
///
/// Fails if the folder does not exist or the store fails.
pub fn deletion<S: Store>(store: &S, mailbox: MailboxId) -> Result<FolderDeletion, QueueError> {
    let tree = Tree::load(store, mailbox)?;
    // Folders on this computer have no Deleted Items of their own to go to
    // (card ux-41, D51).
    if crate::model::on_computer(&tree.folder.remote_id.0) {
        return Ok(FolderDeletion::Permanently);
    }
    Ok(match tree.role(MailboxRole::Trash) {
        Some(t) if !tree.is_within(&tree.folder.remote_id, &t.remote_id) => {
            FolderDeletion::ToDeletedItems
        }
        _ => FolderDeletion::Permanently,
    })
}

/// Deletes a folder as Outlook does: into Deleted Items, or for good when
/// it is already there (the UI asks first in both cases). Returns what was
/// done.
///
/// # Errors
///
/// Fails if the folder does not exist or has a role, Deleted Items already
/// holds a folder of that name, or the store fails.
pub fn delete_mailbox<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
) -> Result<FolderDeletion, QueueError> {
    delete_mailbox_with(store, clock, mailbox, false)
}

/// As [`delete_mailbox`]. With `server_copies` (an account whose backend
/// downloads mail, so copies may be left on its server), a deletion for
/// good carries the server ids of the stored mail it removes, so the
/// backend deletes those copies too (card p6-03, D74).
///
/// # Errors
///
/// As [`delete_mailbox`].
pub fn delete_mailbox_with<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
    server_copies: bool,
) -> Result<FolderDeletion, QueueError> {
    let tree = Tree::load(store, mailbox)?;
    tree.editable()?;
    let how = deletion(store, mailbox)?;
    let change = match (how, tree.role(MailboxRole::Trash)) {
        (FolderDeletion::ToDeletedItems, Some(trash)) => {
            if tree
                .name_free(&tree.folder.name, Some(&trash.remote_id))
                .is_err()
            {
                return Err(QueueError::Invalid(
                    "Deleted Items already holds a folder with that name. Rename one of them \
                     first."
                        .into(),
                ));
            }
            MailboxChange::Update {
                mailbox: tree.folder.remote_id.clone(),
                name: tree.folder.name.clone(),
                parent: Some(trash.remote_id.clone()),
            }
        }
        _ => {
            let mut mailboxes = tree.descendants(&tree.folder.remote_id);
            mailboxes.push(tree.folder.remote_id.clone());
            let emails = if server_copies {
                tree.stored_mail(store, &mailboxes, None)?
            } else {
                Vec::new()
            };
            MailboxChange::Destroy { mailboxes, emails }
        }
    };
    queue(store, clock, tree.folder.account, &change)?;
    Ok(how)
}

/// The bound of a bulk change chosen now: mail received up to this second
/// is included (`before` is exclusive).
fn bound<C: Clock>(clock: &C) -> i64 {
    clock.now_unix_millis().div_euclid(1000) + 1
}

/// Marks every message of a folder read, also the ones not stored, on the
/// server (mail that arrives after now is left alone).
///
/// # Errors
///
/// Fails if the folder does not exist or the store fails.
pub fn mark_mailbox_read<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
) -> Result<(), QueueError> {
    let folder = store.mailbox(mailbox)?.ok_or(QueueError::NotFound)?;
    queue(
        store,
        clock,
        folder.account,
        &MailboxChange::MarkRead {
            mailbox: folder.remote_id,
            before: bound(clock),
        },
    )
}

/// Deletes every message of Deleted Items or Junk for good, also the ones
/// not stored, with the folders under it (mail that arrives after now is
/// left alone). The UI asks first, with the count.
///
/// # Errors
///
/// Fails if the folder does not exist, is not Deleted Items or Junk, or the
/// store fails.
pub fn empty_mailbox<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
) -> Result<(), QueueError> {
    empty_mailbox_with(store, clock, mailbox, false)
}

/// As [`empty_mailbox`], with `server_copies` as for
/// [`delete_mailbox_with`] (card p6-03, D74).
///
/// # Errors
///
/// As [`empty_mailbox`].
pub fn empty_mailbox_with<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
    server_copies: bool,
) -> Result<(), QueueError> {
    let tree = Tree::load(store, mailbox)?;
    if !matches!(
        tree.folder.role,
        Some(MailboxRole::Trash | MailboxRole::Junk)
    ) {
        return Err(QueueError::Invalid(
            "Only Deleted Items and Junk can be emptied.".into(),
        ));
    }
    let children = tree.descendants(&tree.folder.remote_id);
    let before = bound(clock);
    let emails = if server_copies {
        let mut all = children.clone();
        all.push(tree.folder.remote_id.clone());
        // The folder's own mail goes only when received before `before`,
        // as the local effect does; the subfolders go whole.
        tree.stored_mail(store, &all, Some((&tree.folder.remote_id, before)))?
    } else {
        Vec::new()
    };
    queue(
        store,
        clock,
        tree.folder.account,
        &MailboxChange::Empty {
            mailbox: tree.folder.remote_id.clone(),
            before,
            children,
            emails,
        },
    )
}

/// Marks a message as junk (moves it to Junk with `$junk`) or, with
/// `junk` false, as not junk (moves it to the Inbox with `$notjunk`). The
/// keywords are advice to the server's filter: a backend that cannot store
/// them drops them without failing. `from` is the folder the message is
/// shown in; without it (search results) the message leaves every folder.
///
/// # Errors
///
/// Fails if the message does not exist, the account has no Junk (or Inbox)
/// folder, or the store fails.
pub fn mark_junk<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: EmailId,
    from: Option<MailboxId>,
    junk: bool,
) -> Result<(), QueueError> {
    let locator = store.email_locator(email)?.ok_or(QueueError::NotFound)?;
    let all = store.mailboxes(locator.account)?;
    let role = if junk {
        MailboxRole::Junk
    } else {
        MailboxRole::Inbox
    };
    let target = all.iter().find(|m| m.role == Some(role)).ok_or_else(|| {
        QueueError::Invalid(if junk {
            "This account has no Junk folder; sync the account and try again.".into()
        } else {
            "This account has no Inbox; sync the account and try again.".into()
        })
    })?;
    let (set, clear) = if junk {
        (Keyword::JUNK, Keyword::NOT_JUNK)
    } else {
        (Keyword::NOT_JUNK, Keyword::JUNK)
    };
    set_keyword(store, clock, email, set, true)?;
    set_keyword(store, clock, email, clear, false)?;
    let inside = store.email_mailboxes(email)?;
    if inside == [target.remote_id.clone()] {
        return Ok(());
    }
    let change = match from.and_then(|f| all.iter().find(|m| m.id == f)) {
        Some(f) if inside.contains(&f.remote_id) => EmailChange::Mailboxes {
            remove: vec![f.remote_id.clone()],
            add: target.remote_id.clone(),
            replace: false,
        },
        _ => EmailChange::Mailboxes {
            remove: inside,
            add: target.remote_id.clone(),
            replace: true,
        },
    };
    if store.queue_email_change(
        locator.account,
        &locator.remote_id,
        &change,
        clock.now_unix_millis(),
    )? {
        Ok(())
    } else {
        Err(QueueError::NotFound)
    }
}

/// Adds `address` to the account's blocked senders, whose mail the server
/// files into Junk; saved through the rules script, where the blocked list
/// is one rule (D72). Blocking an address that is already blocked changes
/// nothing.
///
/// # Errors
///
/// Fails if the account does not offer rules, the rules script cannot be
/// read, the address is not valid, the list is full, the account has no
/// Junk folder, or the store fails.
pub fn block_sender<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    address: &str,
) -> Result<(), QueueError> {
    let address =
        rules::blocked_address(address).map_err(|e| QueueError::Invalid(e.to_string()))?;
    let paths = crate::queue::rule_folders(store, account)?;
    let junk = paths
        .into_iter()
        .find(|p| p.role == Some(MailboxRole::Junk))
        .map(|p| p.path);
    save_blocked(store, clock, account, |set| {
        if set.addresses.contains(&address) {
            return Ok(false);
        }
        let junk = junk.ok_or_else(|| {
            QueueError::Invalid("This account has no Junk folder; sync the account first.".into())
        })?;
        set.addresses.push(address);
        set.addresses.sort();
        set.junk = junk;
        Ok(true)
    })
}

/// Removes `address` from the blocked senders.
///
/// # Errors
///
/// Fails like [`block_sender`]; unblocking an address that is not blocked
/// changes nothing.
pub fn unblock_sender<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    address: &str,
) -> Result<(), QueueError> {
    let address = address.trim().to_lowercase();
    save_blocked(store, clock, account, |set| {
        let before = set.addresses.len();
        set.addresses.retain(|a| *a != address);
        Ok(set.addresses.len() != before)
    })
}
