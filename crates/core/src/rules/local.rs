//! Rules that run on this computer while mail is downloaded (card p6-02,
//! D73). The rules are a script in the format of D72 kept in the store; this
//! module decides, without I/O, where a message being downloaded goes and
//! which flags it gets. See "Rules for POP3 accounts" in the architecture
//! document.

use crate::backend::mail::{EmailAddress, EmailSummary, Keyword, RemoteMailboxId};
use crate::model::{Mailbox, on_computer};

use super::script::{Kind, Loaded, Row, RulesEdit, Script, load};
use super::{Candidate, Condition, Disposition, Field, Rule, address_header, folder_paths};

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

/// The headers a local rule looks at, decoded.
#[derive(Debug, Clone, Copy)]
pub struct Headers<'a> {
    pub from: &'a [EmailAddress],
    pub to: &'a [EmailAddress],
    /// Empty when unknown (stored mail keeps no `Cc`).
    pub cc: &'a [EmailAddress],
    pub subject: &'a str,
    pub has_attachment: bool,
}

impl<'a> Headers<'a> {
    /// The headers of a message summary, with the attachment test given.
    #[must_use]
    pub fn of(message: &'a EmailSummary, has_attachment: bool) -> Self {
        Self {
            from: &message.from,
            to: &message.to,
            cc: &message.cc,
            subject: message.subject.as_deref().unwrap_or_default(),
            has_attachment,
        }
    }

    /// The headers of stored mail (card p5-14, Run rules now).
    #[must_use]
    pub fn stored(message: &'a Candidate) -> Self {
        Self {
            from: &message.from,
            to: &message.to,
            cc: &[],
            subject: &message.subject,
            has_attachment: message.has_attachment,
        }
    }
}

/// Whether every condition of an enabled rule holds for a message being
/// downloaded: a header's decoded value contains the text, ignoring ASCII
/// case, as Sieve's `header :contains` decides it; `Cc` is known here.
#[must_use]
pub fn matches_arrival(rule: &Rule, message: &EmailSummary, has_attachment: bool) -> bool {
    matches_headers(rule, &Headers::of(message, has_attachment))
}

fn matches_headers(rule: &Rule, message: &Headers<'_>) -> bool {
    rule.enabled
        && rule.conditions.iter().all(|c| match c {
            Condition::HasAttachment => message.has_attachment,
            Condition::Contains { field, text } => {
                let value = match field {
                    Field::From => address_header(message.from),
                    Field::To => address_header(message.to),
                    Field::Cc => address_header(message.cc),
                    Field::Subject => message.subject.to_owned(),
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
    place_headers(script, &Headers::of(message, has_attachment), None)
}

/// [`place`] on any headers. With `only`, just the rules whose blocks are
/// listed run, enabled or not, and the blocked senders do not (Run rules
/// now, card p5-14).
#[must_use]
pub fn place_headers(script: &Script, message: &Headers<'_>, only: Option<&[usize]>) -> Placement {
    let mut out = Placement::default();
    for (index, block) in script.blocks().iter().enumerate() {
        match &block.kind {
            Kind::Blocked { addresses, junk } if only.is_none() => {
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
                let chosen = only.is_none_or(|o| o.contains(&index));
                let Some(rule) = r
                    .rule
                    .as_ref()
                    .filter(|_| chosen && (r.enabled || only.is_some()))
                else {
                    continue;
                };
                let mut rule = std::borrow::Cow::Borrowed(rule);
                if only.is_some() && !rule.enabled {
                    rule.to_mut().enabled = true;
                }
                if !matches_headers(&rule, message) {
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

/// Where the rules send a message, resolved against the account's
/// folders.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Decision {
    /// The destination; `None` when no rule moves it or its folder is
    /// missing.
    pub folder: Option<RemoteMailboxId>,
    /// A rule moves it into a folder the account does not have.
    pub folder_missing: bool,
    pub mark_read: bool,
    pub flag: bool,
}

impl Decision {
    /// Whether the rules change anything.
    #[must_use]
    pub fn acts(&self) -> bool {
        self.folder.is_some() || self.mark_read || self.flag
    }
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
        let decided = self.decide(&Headers::of(message, has_attachment), None);
        if decided.mark_read {
            message.keywords.insert(Keyword::new(Keyword::SEEN));
        }
        if decided.flag {
            message.keywords.insert(Keyword::new(Keyword::FLAGGED));
        }
        if let Some(id) = decided.folder {
            message.mailboxes = vec![id];
        }
    }

    /// What the rules (all of them, or with `only` the rules of those
    /// blocks, as [`place_headers`]) do to a message, with the folder
    /// resolved.
    #[must_use]
    pub fn decide(&self, message: &Headers<'_>, only: Option<&[usize]>) -> Decision {
        let placed = place_headers(&self.script, message, only);
        let folder = placed.folder.as_ref().and_then(|f| {
            self.folders
                .iter()
                .find(|(p, _)| p == f)
                .map(|(_, id)| id.clone())
        });
        Decision {
            folder_missing: placed.folder.is_some() && folder.is_none(),
            folder,
            mark_read: placed.mark_read,
            flag: placed.flag,
        }
    }

    /// The script the rules come from.
    #[must_use]
    pub fn script(&self) -> &Script {
        &self.script
    }

    /// The path of a folder the rules may name, if the account has it.
    #[must_use]
    pub fn has_folder(&self, path: &str) -> bool {
        self.folders.iter().any(|(p, _)| p == path)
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
