//! Copying a mail folder to another of the user's accounts (card ux-61,
//! D66): the plan of the import job that carries the copy. The job itself
//! is [`crate::import`]; the shell supplies the source (the stored messages
//! of the source account) and runs it with [`crate::import::RunOptions`].
//! See "Copying a folder to another account" in the architecture document.

use std::collections::HashSet;

use crate::backend::mail::RemoteMailboxId;
use crate::import::{FolderKind, SourceFolder};
use crate::model::{AccountId, Mailbox, MailboxId};

/// Prefix of the locator of a copy job:
/// `copy:<source account id>:<target parent server id>`.
pub const LOCATOR: &str = "copy:";

/// Prefix of the key of a job folder: a source folder by local id.
const FOLDER: &str = "folder:";

/// The keywords a copy keeps: those every IMAP and JMAP server keeps.
pub const KEPT_KEYWORDS: &[&str] = &["$seen", "$flagged", "$answered", "$draft"];

/// The locator of a copy from `source` into `parent` (`None`: the top
/// level of the target account).
#[must_use]
pub fn locator(source: AccountId, parent: Option<&RemoteMailboxId>) -> String {
    format!(
        "{LOCATOR}{}:{}",
        source.0,
        parent.map_or("", |p| p.0.as_str())
    )
}

/// The source account and target parent of a copy job's locator; `None`
/// when the locator is not one.
#[must_use]
pub fn parse_locator(locator: &str) -> Option<(AccountId, Option<RemoteMailboxId>)> {
    let rest = locator.strip_prefix(LOCATOR)?;
    let (account, parent) = rest.split_once(':')?;
    let account = AccountId(account.parse().ok()?);
    let parent = (!parent.is_empty()).then(|| RemoteMailboxId(parent.to_owned()));
    Some((account, parent))
}

/// The key of the job folder that copies `folder`.
#[must_use]
pub fn folder_key(folder: MailboxId) -> String {
    format!("{FOLDER}{}", folder.0)
}

/// The source folder of a job folder key.
#[must_use]
pub fn parse_folder_key(key: &str) -> Option<MailboxId> {
    key.strip_prefix(FOLDER)?.parse().ok().map(MailboxId)
}

/// The folders of a copy of `source`, in tree order: the source folder as
/// the top folder, then (with `subfolders`) each folder below it under its
/// parent, siblings by name. `None` when `source` is not among `mailboxes`.
#[must_use]
pub fn plan(
    mailboxes: &[Mailbox],
    source: MailboxId,
    subfolders: bool,
) -> Option<Vec<SourceFolder>> {
    let top = mailboxes.iter().find(|m| m.id == source)?;
    let mut out = vec![SourceFolder {
        key: folder_key(top.id),
        parent: None,
        name: top.name.clone(),
        items: top.total.unwrap_or(0),
        selected: true,
        kind: FolderKind::Mail,
    }];
    if subfolders {
        let mut seen: HashSet<MailboxId> = HashSet::from([top.id]);
        add_children(mailboxes, top, &mut seen, &mut out);
    }
    Some(out)
}

fn add_children(
    mailboxes: &[Mailbox],
    parent: &Mailbox,
    seen: &mut HashSet<MailboxId>,
    out: &mut Vec<SourceFolder>,
) {
    let mut children: Vec<&Mailbox> = mailboxes
        .iter()
        .filter(|m| m.parent.as_ref() == Some(&parent.remote_id) && m.account == parent.account)
        .collect();
    children.sort_by_key(|m| m.name.to_lowercase());
    for child in children {
        // A loop in a server's answer must not repeat folders.
        if !seen.insert(child.id) {
            continue;
        }
        out.push(SourceFolder {
            key: folder_key(child.id),
            parent: Some(folder_key(parent.id)),
            name: child.name.clone(),
            items: child.total.unwrap_or(0),
            selected: true,
            kind: FolderKind::Mail,
        });
        add_children(mailboxes, child, seen, out);
    }
}

/// The folders of a plan whose message list is not complete in the store
/// yet, by name: the header backfill (D49) of an account that backfills
/// has not reached their oldest message. Folders on this computer are
/// always complete.
#[must_use]
pub fn incomplete(mailboxes: &[Mailbox], plan: &[SourceFolder], backfills: bool) -> Vec<String> {
    if !backfills {
        return Vec::new();
    }
    plan.iter()
        .filter_map(|f| parse_folder_key(&f.key))
        .filter_map(|id| mailboxes.iter().find(|m| m.id == id))
        .filter(|m| !m.local && !m.backfill_done)
        .map(|m| m.name.clone())
        .collect()
}

/// The keywords of a message that a copy keeps.
#[must_use]
pub fn kept_keywords<'a>(keywords: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let mut out: Vec<String> = keywords
        .into_iter()
        .filter(|k| {
            KEPT_KEYWORDS
                .iter()
                .any(|kept| kept.eq_ignore_ascii_case(k))
        })
        .map(str::to_ascii_lowercase)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mailbox(id: i64, name: &str, parent: Option<&str>) -> Mailbox {
        Mailbox {
            id: MailboxId(id),
            account: AccountId(1),
            remote_id: RemoteMailboxId(format!("m{id}")),
            name: name.into(),
            parent: parent.map(|p| RemoteMailboxId(p.into())),
            role: None,
            total: Some(u32::try_from(id).unwrap_or(0) * 10),
            unread: None,
            list_before: None,
            list_complete: true,
            backfill_cursor: None,
            backfill_done: true,
            access: None,
            local: false,
            local_role: None,
        }
    }

    fn tree() -> Vec<Mailbox> {
        vec![
            mailbox(1, "Inbox", None),
            mailbox(2, "Projects", None),
            mailbox(3, "zeta", Some("m2")),
            mailbox(4, "Alpha", Some("m2")),
            mailbox(5, "Deep", Some("m4")),
            mailbox(6, "Other", Some("m1")),
        ]
    }

    #[test]
    fn the_source_folder_is_the_top_and_subfolders_follow_in_tree_order() {
        let plan = plan(&tree(), MailboxId(2), true).unwrap_or_default();
        let shape: Vec<(&str, Option<&str>, &str, u32)> = plan
            .iter()
            .map(|f| {
                (
                    f.key.as_str(),
                    f.parent.as_deref(),
                    f.name.as_str(),
                    f.items,
                )
            })
            .collect();
        assert_eq!(
            shape,
            vec![
                ("folder:2", None, "Projects", 20),
                ("folder:4", Some("folder:2"), "Alpha", 40),
                ("folder:5", Some("folder:4"), "Deep", 50),
                ("folder:3", Some("folder:2"), "zeta", 30),
            ]
        );
        assert!(
            plan.iter()
                .all(|f| f.selected && f.kind == FolderKind::Mail)
        );
    }

    #[test]
    fn without_subfolders_only_the_folder_is_copied() {
        let plan = plan(&tree(), MailboxId(2), false).unwrap_or_default();
        assert_eq!(plan.len(), 1);
        assert_eq!(plan[0].name, "Projects");
        assert!(super::plan(&tree(), MailboxId(99), true).is_none());
    }

    #[test]
    fn a_loop_in_the_tree_does_not_repeat_folders() {
        let mut boxes = tree();
        // Projects claims to be below Deep, which is below Projects.
        boxes[1].parent = Some(RemoteMailboxId("m5".into()));
        let plan = plan(&boxes, MailboxId(2), true).unwrap_or_default();
        assert_eq!(plan.len(), 4);
    }

    #[test]
    fn folders_still_being_listed_are_named() {
        let mut boxes = tree();
        boxes[4].backfill_done = false;
        let plan = plan(&boxes, MailboxId(2), true).unwrap_or_default();
        assert_eq!(incomplete(&boxes, &plan, true), vec!["Deep".to_owned()]);
        assert!(incomplete(&boxes, &plan, false).is_empty());
        boxes[4].local = true;
        assert!(incomplete(&boxes, &plan, true).is_empty());
    }

    #[test]
    fn only_the_system_flags_are_kept() {
        assert_eq!(
            kept_keywords([
                "$Seen",
                "$flagged",
                "$forwarded",
                "$junk",
                "work",
                "$answered",
                "$draft",
                "$seen"
            ]),
            vec!["$answered", "$draft", "$flagged", "$seen"]
        );
    }

    #[test]
    fn locators_round_trip() {
        let parent = RemoteMailboxId("a:b".into());
        let with = locator(AccountId(7), Some(&parent));
        assert_eq!(with, "copy:7:a:b");
        assert_eq!(parse_locator(&with), Some((AccountId(7), Some(parent))));
        assert_eq!(
            parse_locator(&locator(AccountId(3), None)),
            Some((AccountId(3), None))
        );
        assert_eq!(parse_locator("upload:keep"), None);
        assert_eq!(parse_locator("copy:x:"), None);
        assert_eq!(
            parse_folder_key(&folder_key(MailboxId(12))),
            Some(MailboxId(12))
        );
        assert_eq!(parse_folder_key("root"), None);
    }
}
