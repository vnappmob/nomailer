//! Shared mailboxes, calendars and address books, and delegation (cards
//! p4-16 and p4-17). See "Shared mailboxes, calendars and address books,
//! delegation" in the architecture document.
//!
//! Rights are named as in JMAP (RFC 8621 section 2, RFC 9610 section 2,
//! JMAP for Calendars section 4, JMAP Mail Sharing): the data model is
//! modelled on JMAP, and IMAP ACL rights map onto the same names.

use std::collections::{BTreeMap, BTreeSet};

use crate::backend::mail::{MailBackend, MailboxChange};
use crate::backend::pim::PimKind;
use crate::model::{AccountId, LinkedAccount, MailboxId};
use crate::pim::CollectionId;
use crate::pim::ops::PimError;
use crate::pim::store::PimStore;
use crate::queue::QueueError;
use crate::shell::Clock;
use crate::shell::persistence::{Store, StoreError};

/// The rights granted on one object: the names of the rights that are true.
pub type Rights = BTreeSet<String>;

/// Who an object is shared with: principal server id to the rights granted.
pub type ShareWith = BTreeMap<String, Rights>;

/// Folder rights (RFC 8621 section 2 and JMAP Mail Sharing).
pub mod mailbox {
    pub const READ_ITEMS: &str = "mayReadItems";
    pub const ADD_ITEMS: &str = "mayAddItems";
    pub const REMOVE_ITEMS: &str = "mayRemoveItems";
    pub const SET_SEEN: &str = "maySetSeen";
    pub const SET_KEYWORDS: &str = "maySetKeywords";
    pub const CREATE_CHILD: &str = "mayCreateChild";
    pub const RENAME: &str = "mayRename";
    pub const DELETE: &str = "mayDelete";
    pub const SUBMIT: &str = "maySubmit";
    pub const SHARE: &str = "mayShare";
    /// Every folder right, in the order of the specifications.
    pub const ALL: [&str; 10] = [
        READ_ITEMS,
        ADD_ITEMS,
        REMOVE_ITEMS,
        SET_SEEN,
        SET_KEYWORDS,
        CREATE_CHILD,
        RENAME,
        DELETE,
        SUBMIT,
        SHARE,
    ];
}

/// Calendar rights (JMAP for Calendars section 4).
pub mod calendar {
    pub const READ_FREE_BUSY: &str = "mayReadFreeBusy";
    pub const READ_ITEMS: &str = "mayReadItems";
    pub const WRITE_ALL: &str = "mayWriteAll";
    pub const WRITE_OWN: &str = "mayWriteOwn";
    pub const UPDATE_PRIVATE: &str = "mayUpdatePrivate";
    pub const RSVP: &str = "mayRSVP";
    pub const SHARE: &str = "mayShare";
    pub const DELETE: &str = "mayDelete";
    pub const ALL: [&str; 8] = [
        READ_FREE_BUSY,
        READ_ITEMS,
        WRITE_ALL,
        WRITE_OWN,
        UPDATE_PRIVATE,
        RSVP,
        SHARE,
        DELETE,
    ];
}

/// Address book rights (RFC 9610 section 2).
pub mod address_book {
    pub const READ: &str = "mayRead";
    pub const WRITE: &str = "mayWrite";
    pub const SHARE: &str = "mayShare";
    pub const DELETE: &str = "mayDelete";
    pub const ALL: [&str; 4] = [READ, WRITE, SHARE, DELETE];
}

/// What kind of object a share is on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ShareTarget {
    Mailbox,
    Calendar,
    AddressBook,
}

impl ShareTarget {
    /// Every right name of this kind of object.
    #[must_use]
    pub fn all_rights(self) -> &'static [&'static str] {
        match self {
            Self::Mailbox => &mailbox::ALL,
            Self::Calendar => &calendar::ALL,
            Self::AddressBook => &address_book::ALL,
        }
    }

    /// Keeps only the right names this kind of object knows.
    #[must_use]
    pub fn known(self, rights: &Rights) -> Rights {
        rights
            .iter()
            .filter(|r| self.all_rights().contains(&r.as_str()))
            .cloned()
            .collect()
    }
}

/// Outlook's permission levels, offered by the Share dialog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SharePreset {
    /// Can read.
    Reviewer,
    /// Can read and change.
    Editor,
    /// Can read, change, delete and share.
    Owner,
}

impl SharePreset {
    pub const ALL: [Self; 3] = [Self::Reviewer, Self::Editor, Self::Owner];

    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Reviewer => "reviewer",
            Self::Editor => "editor",
            Self::Owner => "owner",
        }
    }

    #[must_use]
    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.as_str() == s)
    }
}

fn set(names: &[&str]) -> Rights {
    names.iter().map(|n| (*n).to_owned()).collect()
}

/// The rights a preset grants on a kind of object (table "Presets" in the
/// architecture document).
#[must_use]
pub fn preset_rights(target: ShareTarget, preset: SharePreset) -> Rights {
    use SharePreset::{Editor, Owner, Reviewer};
    match (target, preset) {
        // `maySetKeywords` too: the reference server grants it with
        // `maySetSeen` (recorded 2026-11-22), and a reviewer flagging mail
        // for themselves changes no one's mail.
        (ShareTarget::Mailbox, Reviewer) => set(&[
            mailbox::READ_ITEMS,
            mailbox::SET_SEEN,
            mailbox::SET_KEYWORDS,
        ]),
        (ShareTarget::Mailbox, Editor) => {
            let mut r = preset_rights(target, Reviewer);
            r.extend(set(&[
                mailbox::ADD_ITEMS,
                mailbox::REMOVE_ITEMS,
                mailbox::CREATE_CHILD,
            ]));
            r
        }
        (ShareTarget::Mailbox, Owner) => {
            let mut r = preset_rights(target, Editor);
            r.extend(set(&[mailbox::RENAME, mailbox::DELETE, mailbox::SHARE]));
            r
        }
        (ShareTarget::Calendar, Reviewer) => set(&[calendar::READ_FREE_BUSY, calendar::READ_ITEMS]),
        (ShareTarget::Calendar, Editor) => set(&[
            calendar::READ_FREE_BUSY,
            calendar::READ_ITEMS,
            calendar::WRITE_ALL,
            calendar::WRITE_OWN,
            calendar::UPDATE_PRIVATE,
            calendar::RSVP,
        ]),
        (ShareTarget::Calendar, Owner) => {
            let mut r = preset_rights(target, Editor);
            r.extend(set(&[calendar::DELETE, calendar::SHARE]));
            r
        }
        (ShareTarget::AddressBook, Reviewer) => set(&[address_book::READ]),
        (ShareTarget::AddressBook, Editor) => set(&[address_book::READ, address_book::WRITE]),
        (ShareTarget::AddressBook, Owner) => set(&[
            address_book::READ,
            address_book::WRITE,
            address_book::DELETE,
            address_book::SHARE,
        ]),
    }
}

/// The preset whose rights are exactly `rights` (rights this kind of object
/// does not know, such as a server's own additions, are ignored); `None`
/// shows "Custom". For a calendar, `maySubmit`-like extras do not exist, and
/// the rights `mayWriteAll` implies are counted whether the server listed
/// them or not.
#[must_use]
pub fn preset_of(target: ShareTarget, rights: &Rights) -> Option<SharePreset> {
    let mut known = target.known(rights);
    if target == ShareTarget::Calendar && known.contains(calendar::WRITE_ALL) {
        known.extend(set(&[
            calendar::WRITE_OWN,
            calendar::UPDATE_PRIVATE,
            calendar::RSVP,
        ]));
    }
    SharePreset::ALL
        .into_iter()
        .find(|p| preset_rights(target, *p) == known)
}

/// The user's rights on a folder and who it is shared with, as the backend
/// reports them. A backend that reports neither (IMAP, POP3) leaves the
/// folder's access at `None`, which means no restriction.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MailboxAccess {
    /// The rights the user holds (`myRights`).
    pub rights: Rights,
    /// Who the folder is shared with; `None` when the server does not say
    /// (it only tells those who may share).
    pub share_with: Option<ShareWith>,
}

impl MailboxAccess {
    /// Every folder right, as for a folder of the user's own.
    #[must_use]
    pub fn full() -> Self {
        Self {
            rights: set(&mailbox::ALL),
            share_with: None,
        }
    }
}

/// Whether a folder with this access allows `right`.
#[must_use]
pub fn mailbox_allows(access: Option<&MailboxAccess>, right: &str) -> bool {
    access.is_none_or(|a| a.rights.contains(right))
}

/// Whether a folder with this access allows only reading: no right to add,
/// remove, flag or mark its mail.
#[must_use]
pub fn mailbox_read_only(access: Option<&MailboxAccess>) -> bool {
    [
        mailbox::ADD_ITEMS,
        mailbox::REMOVE_ITEMS,
        mailbox::SET_SEEN,
        mailbox::SET_KEYWORDS,
    ]
    .iter()
    .all(|r| !mailbox_allows(access, r))
}

/// The kind of a principal (RFC 9670 section 2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PrincipalKind {
    Individual,
    Group,
    Resource,
    Location,
    Other,
}

impl PrincipalKind {
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Individual => "individual",
            Self::Group => "group",
            Self::Resource => "resource",
            Self::Location => "location",
            Self::Other => "other",
        }
    }

    /// Unknown kinds read as `Other`, as the RFC allows new values.
    #[must_use]
    pub fn parse(s: &str) -> Self {
        match s {
            "individual" => Self::Individual,
            "group" => Self::Group,
            "resource" => Self::Resource,
            "location" => Self::Location,
            _ => Self::Other,
        }
    }
}

/// A person, group, resource or place the server knows (RFC 9670 section 2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Principal {
    /// The server's id; opaque to the core.
    pub id: String,
    pub kind: PrincipalKind,
    pub name: String,
    pub email: Option<String>,
    /// The server's description, for example a room's floor and size
    /// (card p4-21).
    pub description: Option<String>,
}

/// An account other than the user's own that the session lists, as the
/// backend reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SharedAccount {
    /// The server's account id.
    pub remote_id: String,
    /// The account's name in the session.
    pub name: String,
    /// The owner's principal id, when the server names it.
    pub owner_principal: Option<String>,
    /// The owner's address, when the server names the owner's principal and
    /// it has one; offered as "on behalf of" in the composer.
    pub owner_email: Option<String>,
    /// The owner's display name, when known.
    pub owner_name: Option<String>,
}

/// Brings the linked accounts of `parent` in line with the accounts its
/// session lists (see "Shared accounts are linked accounts"): new ones are
/// added, changed ones updated, and ones no longer listed removed with
/// everything stored for them. Returns the linked accounts that were added.
///
/// # Errors
///
/// Fails only if the store fails.
pub fn reconcile_linked_accounts<S: Store>(
    store: &S,
    parent: AccountId,
    shared: &[SharedAccount],
) -> Result<Vec<AccountId>, StoreError> {
    let linked: Vec<LinkedAccount> = shared
        .iter()
        .map(|s| LinkedAccount {
            remote_account: s.remote_id.clone(),
            name: s
                .owner_name
                .clone()
                .filter(|n| !n.trim().is_empty())
                .unwrap_or_else(|| s.name.clone()),
            owner_email: s.owner_email.clone(),
        })
        .collect();
    store.replace_linked_accounts(parent, &linked)
}

/// Checks a share before it is queued: a known principal id, rights this
/// kind of object knows, and at least one of them.
///
/// # Errors
///
/// Returns a sentence for the user.
pub fn check_share(
    target: ShareTarget,
    principal: &str,
    rights: Option<&Rights>,
) -> Result<Option<Rights>, &'static str> {
    if principal.trim().is_empty() {
        return Err("choose a person to share with");
    }
    let Some(rights) = rights else {
        return Ok(None);
    };
    let known = target.known(rights);
    if known.is_empty() || known.len() != rights.len() {
        return Err("choose a permission level");
    }
    Ok(Some(known))
}

/// Shares a folder with `principal` with `rights`, or stops sharing it with
/// `None`: applied to the stored folder and queued in one transaction.
///
/// # Errors
///
/// Fails if the folder does not exist, the user may not share it, the
/// share is not valid, or the store fails.
pub fn share_mailbox<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    mailbox: MailboxId,
    principal: &str,
    rights: Option<&Rights>,
) -> Result<(), QueueError> {
    let folder = store.mailbox(mailbox)?.ok_or(QueueError::NotFound)?;
    if folder.remote_id.0.starts_with("local:") {
        return Err(QueueError::Invalid(
            "the folder is still being created; try again in a moment".into(),
        ));
    }
    if !mailbox_allows(folder.access.as_ref(), mailbox::SHARE) || folder.access.is_none() {
        return Err(QueueError::Invalid(format!(
            "You cannot share the folder \"{}\".",
            folder.name
        )));
    }
    let rights = check_share(ShareTarget::Mailbox, principal, rights)
        .map_err(|e| QueueError::Invalid(e.into()))?;
    store.queue_mailbox_change(
        folder.account,
        &MailboxChange::Share {
            mailbox: folder.remote_id,
            principal: principal.to_owned(),
            rights,
        },
        clock.now_unix_millis(),
    )?;
    Ok(())
}

/// Shares a calendar or address book with `principal`, or stops sharing it
/// with `None`: recorded as a pending change and queued in one transaction.
///
/// # Errors
///
/// Fails if the collection does not exist, the user may not share it, the
/// share is not valid, or the store fails.
pub fn share_collection<S: PimStore, C: Clock>(
    store: &S,
    clock: &C,
    id: CollectionId,
    principal: &str,
    rights: Option<&Rights>,
) -> Result<(), PimError> {
    let collection = store.collection(id)?.ok_or(PimError::NotFound)?;
    if !collection.may_share {
        return Err(PimError::ReadOnly);
    }
    let target = match collection.kind {
        PimKind::Calendar => ShareTarget::Calendar,
        PimKind::Contacts => ShareTarget::AddressBook,
    };
    let rights = check_share(target, principal, rights).map_err(PimError::Invalid)?;
    store.queue_collection_share(id, principal, rights.as_ref(), clock.now_unix_millis())?;
    Ok(())
}

// ---- stored form ---------------------------------------------------------

/// Rights as a JSON array of names.
#[must_use]
pub fn rights_to_json(rights: &Rights) -> serde_json::Value {
    serde_json::Value::Array(rights.iter().map(|r| r.clone().into()).collect())
}

/// Reads rights written by [`rights_to_json`]; anything else is no rights.
#[must_use]
pub fn rights_from_json(value: &serde_json::Value) -> Rights {
    value
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|r| r.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

/// Shares as a JSON object of principal ids to arrays of right names.
#[must_use]
pub fn share_with_to_json(shares: &ShareWith) -> serde_json::Value {
    serde_json::Value::Object(
        shares
            .iter()
            .map(|(p, r)| (p.clone(), rights_to_json(r)))
            .collect(),
    )
}

/// Reads shares written by [`share_with_to_json`].
#[must_use]
pub fn share_with_from_json(value: &serde_json::Value) -> Option<ShareWith> {
    value.as_object().map(|o| {
        o.iter()
            .map(|(p, r)| (p.clone(), rights_from_json(r)))
            .collect()
    })
}

/// A folder's access as the text the stores keep.
#[must_use]
pub fn access_to_text(access: &MailboxAccess) -> String {
    serde_json::json!({
        "rights": rights_to_json(&access.rights),
        "shareWith": access.share_with.as_ref().map(share_with_to_json),
    })
    .to_string()
}

/// Reads a folder's access written by [`access_to_text`].
#[must_use]
pub fn access_from_text(text: &str) -> Option<MailboxAccess> {
    let value: serde_json::Value = serde_json::from_str(text).ok()?;
    Some(MailboxAccess {
        rights: rights_from_json(value.get("rights")?),
        share_with: value.get("shareWith").and_then(share_with_from_json),
    })
}

/// Pending share changes as the text the stores keep: principal ids to an
/// array of right names, or `null` for a removal.
#[must_use]
pub fn pending_to_text(pending: &BTreeMap<String, Option<Rights>>) -> String {
    serde_json::Value::Object(
        pending
            .iter()
            .map(|(p, r)| {
                (
                    p.clone(),
                    r.as_ref().map_or(serde_json::Value::Null, rights_to_json),
                )
            })
            .collect(),
    )
    .to_string()
}

/// Reads pending share changes written by [`pending_to_text`].
#[must_use]
pub fn pending_from_text(text: &str) -> BTreeMap<String, Option<Rights>> {
    let Ok(serde_json::Value::Object(o)) = serde_json::from_str(text) else {
        return BTreeMap::new();
    };
    o.iter()
        .map(|(p, r)| (p.clone(), (!r.is_null()).then(|| rights_from_json(r))))
        .collect()
}

/// Applies a share change to a folder's access: the stores' local effect
/// of [`MailboxChange::Share`]. A folder whose shares are unknown starts
/// from none.
pub fn apply_share(access: &mut MailboxAccess, principal: &str, rights: Option<&Rights>) {
    let shares = access.share_with.get_or_insert_with(ShareWith::new);
    match rights {
        Some(r) => {
            shares.insert(principal.to_owned(), r.clone());
        }
        None => {
            shares.remove(principal);
        }
    }
}

// ---- views for the UI ------------------------------------------------------

/// One row of a "Shared with" list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShareRow {
    pub principal: String,
    /// The principal's name, or its id when the store does not know it.
    pub name: String,
    pub email: Option<String>,
    /// `None` shows "Custom".
    pub preset: Option<SharePreset>,
    pub rights: Rights,
    /// The change is still waiting for the server.
    pub pending: bool,
}

/// The rows of a "Shared with" list, by name, from the stored shares and
/// the principals the store knows. `pending` names the principals whose
/// change the server has not confirmed yet.
#[must_use]
pub fn share_rows(
    target: ShareTarget,
    shares: &ShareWith,
    principals: &[Principal],
    pending: &BTreeSet<String>,
) -> Vec<ShareRow> {
    let mut rows: Vec<ShareRow> = shares
        .iter()
        .map(|(id, rights)| {
            let known = principals.iter().find(|p| &p.id == id);
            ShareRow {
                principal: id.clone(),
                name: known
                    .map(|p| p.name.clone())
                    .filter(|n| !n.trim().is_empty())
                    .or_else(|| known.and_then(|p| p.email.clone()))
                    .unwrap_or_else(|| id.clone()),
                email: known.and_then(|p| p.email.clone()),
                preset: preset_of(target, rights),
                rights: rights.clone(),
                pending: pending.contains(id),
            }
        })
        .collect();
    rows.sort_by_key(|r| r.name.to_lowercase());
    rows
}

/// The principals named by waiting share changes of a folder (cards p4-16,
/// p4-17), read from the account's queue.
///
/// # Errors
///
/// Fails if the store fails.
pub fn pending_folder_shares<S: Store>(
    store: &S,
    account: AccountId,
    mailbox: &crate::backend::mail::RemoteMailboxId,
) -> Result<BTreeSet<String>, StoreError> {
    Ok(store
        .operations(account)?
        .into_iter()
        .filter_map(|o| match o.kind {
            crate::model::OperationKind::ChangeMailbox {
                change:
                    MailboxChange::Share {
                        mailbox: m,
                        principal,
                        ..
                    },
            } if &m == mailbox && o.state != crate::model::OperationState::Failed => {
                Some(principal)
            }
            _ => None,
        })
        .collect())
}

/// What a linked account shares with the user, for Settings, Accounts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkedSummary {
    pub account: AccountId,
    pub name: String,
    pub owner_email: Option<String>,
    /// Shared folders, with the preset matching the user's rights (`None`
    /// for "Custom").
    pub folders: Vec<(String, Option<SharePreset>)>,
    pub calendars: Vec<(String, Option<SharePreset>)>,
    pub address_books: Vec<(String, Option<SharePreset>)>,
}

/// What each linked account of `parent` shares with the user, from the
/// store.
///
/// # Errors
///
/// Fails if the store fails.
pub fn linked_summaries<S: Store + PimStore>(
    store: &S,
    parent: AccountId,
) -> Result<Vec<LinkedSummary>, StoreError> {
    let mut out = Vec::new();
    for a in store.accounts()? {
        if a.parent != Some(parent) {
            continue;
        }
        let folders = store
            .mailboxes(a.id)?
            .into_iter()
            .map(|m| {
                let preset = m
                    .access
                    .as_ref()
                    .and_then(|x| preset_of(ShareTarget::Mailbox, &x.rights));
                (m.name, preset)
            })
            .collect();
        let collection_rows = |kind: PimKind, target: ShareTarget| -> Result<Vec<_>, StoreError> {
            Ok(store
                .collections(a.id, kind)?
                .into_iter()
                .map(|c| {
                    let rights = collection_rights(target, c.may_write, c.may_delete, c.may_share);
                    (c.name, preset_of(target, &rights))
                })
                .collect())
        };
        out.push(LinkedSummary {
            account: a.id,
            calendars: collection_rows(PimKind::Calendar, ShareTarget::Calendar)?,
            address_books: collection_rows(PimKind::Contacts, ShareTarget::AddressBook)?,
            name: a.name,
            owner_email: a.owner_email,
            folders,
        });
    }
    Ok(out)
}

/// The rights a stored collection's flags stand for, to name them with a
/// preset. The store keeps only the flags the UI needs.
#[must_use]
pub fn collection_rights(
    target: ShareTarget,
    may_write: bool,
    may_delete: bool,
    may_share: bool,
) -> Rights {
    let preset = match (may_write, may_delete && may_share) {
        (false, _) => SharePreset::Reviewer,
        (true, false) => SharePreset::Editor,
        (true, true) => SharePreset::Owner,
    };
    preset_rights(target, preset)
}

/// Whether the user may send on behalf of the owner of the linked account.
///
/// # Errors
///
/// Fails if the store fails.
pub fn may_send_on_behalf<S: Store>(store: &S, account: AccountId) -> Result<bool, StoreError> {
    // JMAP has no right for sending as or on behalf of another user. The
    // owner granting `maySubmit` (RFC 8621: messages may be submitted to
    // the folder) on a shared folder is the nearest the share says; without
    // it the user's own identity is used. What a server enforces is an
    // open question in the architecture document.
    let Some(stored) = store.account(account)? else {
        return Ok(false);
    };
    if !stored.is_linked() || !stored.owner_email.as_deref().is_some_and(is_plain_address) {
        return Ok(false);
    }
    Ok(store.mailboxes(account)?.iter().any(|m| {
        m.access
            .as_ref()
            .is_some_and(|a| a.rights.contains(mailbox::SUBMIT))
    }))
}

/// Whether `address` is one plain addr-spec: a local part and a domain
/// around one `@`, with no spaces, controls or characters that would let it
/// be read as several addresses or a display name.
#[must_use]
pub fn is_plain_address(address: &str) -> bool {
    let mut parts = address.split('@');
    let (Some(local), Some(domain), None) = (parts.next(), parts.next(), parts.next()) else {
        return false;
    };
    !local.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && address.chars().all(|c| {
            if c.is_ascii() {
                c.is_ascii_graphic() && !"<>,;:\\\"()[]".contains(c)
            } else {
                !c.is_control() && !c.is_whitespace()
            }
        })
}

/// Most principals one refresh asks the server for.
const PRINCIPAL_BATCH: usize = 100;

/// Run by the shell after a successful sync of an account, as
/// [`crate::sync::refresh_quota`] is: for an account of the user's own,
/// brings its linked accounts in line with the session; then fetches the
/// principals named in the account's shares that the store does not know.
/// Returns the linked accounts added. A failed principal lookup is ignored
/// (names show as the server's ids until the next sync).
///
/// # Errors
///
/// Fails if the store fails.
pub async fn refresh_sharing<B: MailBackend, S: Store + PimStore>(
    backend: &mut B,
    store: &S,
    account: AccountId,
) -> Result<Vec<AccountId>, StoreError> {
    let Some(stored) = store.account(account)? else {
        return Ok(Vec::new());
    };
    let added = if stored.is_linked() {
        Vec::new()
    } else {
        let mut shared = backend.shared_accounts();
        // The owners' names and addresses come from their principals.
        let owners: Vec<String> = shared
            .iter()
            .filter_map(|s| s.owner_principal.clone())
            .collect();
        if !owners.is_empty()
            && let Ok(found) = backend.get_principals(&owners).await
        {
            for s in &mut shared {
                if let Some(p) = found
                    .iter()
                    .find(|p| s.owner_principal.as_deref() == Some(p.id.as_str()))
                {
                    s.owner_name = Some(p.name.clone()).filter(|n| !n.trim().is_empty());
                    if p.email.is_some() {
                        s.owner_email.clone_from(&p.email);
                    }
                }
            }
            store.upsert_principals(account, &found)?;
        }
        reconcile_linked_accounts(store, account, &shared)?
    };
    if !backend.sharing_supported() {
        return Ok(added);
    }
    // Principals belong to the user's own account's directory.
    let directory = stored.parent.unwrap_or(account);
    let mut named: BTreeSet<String> = BTreeSet::new();
    for m in store.mailboxes(account)? {
        if let Some(shares) = m.access.and_then(|a| a.share_with) {
            named.extend(shares.into_keys());
        }
    }
    for kind in [PimKind::Calendar, PimKind::Contacts] {
        for c in store.collections(account, kind)? {
            named.extend(c.effective_shares().into_keys());
        }
    }
    let known: BTreeSet<String> = store
        .principals(directory)?
        .into_iter()
        .map(|p| p.id)
        .collect();
    let missing: Vec<String> = named.difference(&known).cloned().collect();
    for chunk in missing.chunks(PRINCIPAL_BATCH) {
        if let Ok(found) = backend.get_principals(chunk).await {
            store.upsert_principals(directory, &found)?;
        }
    }
    Ok(added)
}

/// Searches the server's directory for the Share dialog and keeps what it
/// finds in the store. The user's own principal is left out by the caller,
/// which knows it.
///
/// # Errors
///
/// Returns the backend's error (a refused directory search is
/// [`crate::backend::mail::MailError::Rejected`]) or a store failure as a
/// protocol error.
pub async fn search_principals<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    text: &str,
) -> Result<Vec<Principal>, crate::backend::mail::MailError> {
    const LIMIT: u32 = 20;
    let text = text.trim();
    if text.is_empty() {
        return Ok(Vec::new());
    }
    let found = backend.search_principals(text, LIMIT).await?;
    store
        .upsert_principals(account, &found)
        .map_err(|e| crate::backend::mail::MailError::Protocol(e.to_string()))?;
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_round_trip_for_every_kind() {
        for target in [
            ShareTarget::Mailbox,
            ShareTarget::Calendar,
            ShareTarget::AddressBook,
        ] {
            for preset in SharePreset::ALL {
                let rights = preset_rights(target, preset);
                assert_eq!(preset_of(target, &rights), Some(preset), "{target:?}");
                assert!(
                    rights
                        .iter()
                        .all(|r| target.all_rights().contains(&r.as_str()))
                );
            }
        }
    }

    #[test]
    fn presets_are_nested() {
        for target in [
            ShareTarget::Mailbox,
            ShareTarget::Calendar,
            ShareTarget::AddressBook,
        ] {
            let r = preset_rights(target, SharePreset::Reviewer);
            let e = preset_rights(target, SharePreset::Editor);
            let o = preset_rights(target, SharePreset::Owner);
            assert!(r.is_subset(&e) && e.is_subset(&o) && r != e && e != o);
        }
    }

    #[test]
    fn server_extras_and_implied_calendar_rights_still_match() {
        // The reference server adds `maySetMetadata` and omits nothing.
        let mut rights = preset_rights(ShareTarget::AddressBook, SharePreset::Editor);
        rights.insert("maySetMetadata".into());
        assert_eq!(
            preset_of(ShareTarget::AddressBook, &rights),
            Some(SharePreset::Editor)
        );
        // A calendar shared with only `mayWriteAll` and reading.
        let rights = set(&[
            calendar::READ_FREE_BUSY,
            calendar::READ_ITEMS,
            calendar::WRITE_ALL,
        ]);
        assert_eq!(
            preset_of(ShareTarget::Calendar, &rights),
            Some(SharePreset::Editor)
        );
        assert_eq!(
            preset_of(ShareTarget::Mailbox, &set(&[mailbox::READ_ITEMS])),
            None
        );
        assert!(!preset_rights(ShareTarget::Mailbox, SharePreset::Owner).contains(mailbox::SUBMIT));
    }

    #[test]
    fn folder_access() {
        assert!(mailbox_allows(None, mailbox::DELETE));
        assert!(!mailbox_read_only(None));
        let reader = MailboxAccess {
            rights: set(&[mailbox::READ_ITEMS]),
            share_with: None,
        };
        assert!(mailbox_read_only(Some(&reader)));
        assert!(!mailbox_allows(Some(&reader), mailbox::REMOVE_ITEMS));
        assert!(!mailbox_read_only(Some(&MailboxAccess::full())));
        let reviewer = MailboxAccess {
            rights: preset_rights(ShareTarget::Mailbox, SharePreset::Reviewer),
            share_with: None,
        };
        // A reviewer may mark mail read, so the folder is not read-only.
        assert!(!mailbox_read_only(Some(&reviewer)));
    }

    #[test]
    fn shares_are_checked() {
        let r = preset_rights(ShareTarget::Calendar, SharePreset::Reviewer);
        assert_eq!(
            check_share(ShareTarget::Calendar, "g", Some(&r)),
            Ok(Some(r.clone()))
        );
        assert_eq!(check_share(ShareTarget::Calendar, "g", None), Ok(None));
        assert!(check_share(ShareTarget::Calendar, " ", Some(&r)).is_err());
        assert!(check_share(ShareTarget::AddressBook, "g", Some(&r)).is_err());
        assert!(check_share(ShareTarget::AddressBook, "g", Some(&Rights::new())).is_err());
    }

    #[test]
    fn stored_forms_round_trip() {
        let mut access = MailboxAccess::full();
        assert_eq!(
            access_from_text(&access_to_text(&access)),
            Some(access.clone())
        );
        apply_share(
            &mut access,
            "g",
            Some(&preset_rights(ShareTarget::Mailbox, SharePreset::Editor)),
        );
        apply_share(&mut access, "h", Some(&set(&[mailbox::READ_ITEMS])));
        apply_share(&mut access, "h", None);
        assert_eq!(access.share_with.as_ref().map(BTreeMap::len), Some(1));
        assert_eq!(access_from_text(&access_to_text(&access)), Some(access));
        let mut pending = BTreeMap::new();
        pending.insert("g".to_owned(), Some(set(&[address_book::READ])));
        pending.insert("h".to_owned(), None);
        assert_eq!(pending_from_text(&pending_to_text(&pending)), pending);
        assert!(pending_from_text("not json").is_empty());
        assert_eq!(access_from_text("[]"), None);
    }

    #[test]
    fn plain_addresses() {
        assert!(is_plain_address("team@example.test"));
        assert!(is_plain_address("first.last+tag@example.test"));
        for bad in [
            "",
            "team",
            "a@b@example.test",
            "team@example.test>, <b@example.test",
            "Team <team@example.test>",
            "team @example.test",
            "team@example",
            "team@example.test\r\nBcc: x",
            "\"a,b\"@example.test",
        ] {
            assert!(!is_plain_address(bad), "{bad}");
        }
    }

    #[test]
    fn principal_kinds_parse() {
        for k in [
            PrincipalKind::Individual,
            PrincipalKind::Group,
            PrincipalKind::Resource,
            PrincipalKind::Location,
            PrincipalKind::Other,
        ] {
            assert_eq!(PrincipalKind::parse(k.as_str()), k);
        }
        assert_eq!(PrincipalKind::parse("robot"), PrincipalKind::Other);
    }
}
