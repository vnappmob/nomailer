//! Rules that run on this computer while mail is downloaded (card p6-02,
//! D73). The rules are a script in the format of D72 kept in the store; this
//! module decides, without I/O, where a message being downloaded goes and
//! which flags it gets. See "Rules for POP3 accounts" in the architecture
//! document.

use crate::backend::mail::{EmailSummary, Keyword, RemoteMailboxId};
use crate::model::{Mailbox, on_computer};

use super::script::{Kind, Loaded, Row, RulesEdit, Script, load};
use super::{Condition, Disposition, Field, Rule, address_header, folder_paths};

/// The Sieve extensions a local rule may use: the core implements them.
pub const LOCAL_EXTENSIONS: [&str; 3] = ["fileinto", "imap4flags", "mime"];

/// What the rules decided for a message.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Placement {
    /// The folder path of the first rule that moved or deleted it.
    pub folder: Option<String>,
    pub mark_read: bool,
    pub flag: bool,
}

/// Whether every condition of an enabled rule holds for a message being
/// downloaded: a header's decoded value contains the text, ignoring ASCII
/// case, as Sieve's `header :contains` decides it; `Cc` is known here.
#[must_use]
pub fn matches_arrival(rule: &Rule, message: &EmailSummary, has_attachment: bool) -> bool {
    rule.enabled
        && rule.conditions.iter().all(|c| match c {
            Condition::HasAttachment => has_attachment,
            Condition::Contains { field, text } => {
                let value = match field {
                    Field::From => address_header(&message.from),
                    Field::To => address_header(&message.to),
                    Field::Cc => address_header(&message.cc),
                    Field::Subject => message.subject.clone().unwrap_or_default(),
                };
                value
                    .to_ascii_lowercase()
                    .contains(&text.to_ascii_lowercase())
            }
        })
}

/// Runs the rules of `script` from top to bottom on a message: the
/// blocked senders file it into their folder and stop; mark as read and
/// flag add up; the first rule that moves or deletes decides the folder (a
/// downloaded message is in one folder); stop ends. Read-only and disabled
/// rules are skipped.
#[must_use]
pub fn place(script: &Script, message: &EmailSummary, has_attachment: bool) -> Placement {
    let mut out = Placement::default();
    for block in script.blocks() {
        match &block.kind {
            Kind::Blocked { addresses, junk } => {
                let blocked = message.from.iter().any(|a| {
                    addresses
                        .iter()
                        .any(|b| b.eq_ignore_ascii_case(a.email.trim()))
                });
                if blocked {
                    out.folder.get_or_insert_with(|| junk.clone());
                    return out;
                }
            }
            Kind::Rule(r) => {
                let Some(rule) = r.rule.as_ref().filter(|_| r.enabled) else {
                    continue;
                };
                if !matches_arrival(rule, message, has_attachment) {
                    continue;
                }
                out.mark_read |= rule.mark_read;
                out.flag |= rule.flag;
                if let Disposition::MoveTo(f) | Disposition::Delete(f) = &rule.disposition {
                    out.folder.get_or_insert_with(|| f.clone());
                }
                if rule.stop {
                    return out;
                }
            }
            _ => {}
        }
    }
    out
}

/// The account's local rules, ready to apply to downloads.
#[derive(Debug, Clone)]
pub struct DownloadRules {
    script: Script,
    /// Folder paths of the account and the folders they name.
    folders: Vec<(String, RemoteMailboxId)>,
}

impl DownloadRules {
    /// The rules of `text` for an account with `mailboxes`, or `None` when
    /// there is nothing to apply or the text cannot be read. Folders only
    /// on this computer after a move to another server (card ux-41) are
    /// not destinations: mail cannot move between them and the account's
    /// own folders.
    #[must_use]
    pub fn new(text: &str, mailboxes: &[Mailbox], separator: &str) -> Option<Self> {
        let Loaded { script, .. } = load(text).ok()?;
        let any = script
            .blocks()
            .iter()
            .any(|b| matches!(b.kind, Kind::Rule(_) | Kind::Blocked { .. }));
        if !any {
            return None;
        }
        let folders = folder_paths(mailboxes, separator)
            .into_iter()
            .zip(mailboxes)
            .filter(|(_, m)| !on_computer(&m.remote_id.0))
            .map(|(p, m)| (p.path, m.remote_id.clone()))
            .collect();
        Some(Self { script, folders })
    }

    /// Applies the rules to a message before it is stored: its folder,
    /// read state and flag. A folder path that names no folder of the
    /// account leaves the message where it is.
    pub fn apply(&self, message: &mut EmailSummary, has_attachment: bool) {
        let placed = place(&self.script, message, has_attachment);
        if placed.mark_read {
            message.keywords.insert(Keyword::new(Keyword::SEEN));
        }
        if placed.flag {
            message.keywords.insert(Keyword::new(Keyword::FLAGGED));
        }
        if let Some(id) = placed
            .folder
            .and_then(|f| self.folders.iter().find(|(p, _)| *p == f))
            .map(|(_, id)| id.clone())
        {
            message.mailboxes = vec![id];
        }
    }
}

/// The script with every editable rule that moves mail into the folder
/// `old`, or a folder under it, moving it into the same place under `new`
/// instead (card p6-03, D74): rules follow a folder that is renamed or
/// moved. `None` when no rule names it or the script cannot be read; rules
/// the editor cannot represent are kept as they are.
#[must_use]
pub fn follow_folder(text: &str, old: &str, new: &str, separator: &str) -> Option<String> {
    if old == new || old.is_empty() {
        return None;
    }
    let Loaded { script, legacy, .. } = load(text).ok()?;
    if legacy {
        return None;
    }
    let moved = |path: &str| -> Option<String> {
        if path == old {
            return Some(new.to_owned());
        }
        let rest = path.strip_prefix(old)?.strip_prefix(separator)?;
        Some(format!("{new}{separator}{rest}"))
    };
    let mut changed = false;
    let rows = script
        .rules()
        .map(|(block, r)| match &r.rule {
            Some(rule) => match &rule.disposition {
                Disposition::MoveTo(path) => match moved(path) {
                    Some(path) => {
                        changed = true;
                        let mut rule = rule.clone();
                        rule.disposition = Disposition::MoveTo(path);
                        Row::Rule {
                            block: Some(block),
                            rule,
                        }
                    }
                    None => Row::Keep {
                        block,
                        enabled: r.enabled,
                    },
                },
                _ => Row::Keep {
                    block,
                    enabled: r.enabled,
                },
            },
            None => Row::Keep {
                block,
                enabled: r.enabled,
            },
        })
        .collect::<Vec<_>>();
    if !changed {
        return None;
    }
    script
        .apply(
            &RulesEdit {
                rows,
                blocked: None,
            },
            None,
        )
        .ok()
}

#[cfg(test)]
#[path = "local_tests.rs"]
mod tests;
