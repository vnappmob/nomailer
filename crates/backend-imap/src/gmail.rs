//! Gmail labels as views of All Mail (card p5-13, D81).
//!
//! Gmail lists every label as a folder, so one message is listed once per
//! label. On a server with `X-GM-EXT-1` and a folder with `\All`, the
//! sources (All Mail, Trash, Spam) are the only folders the sync reads;
//! every other folder is a view, and the folders of a message in All Mail
//! come from its `X-GM-LABELS`. Changes to label folders are label changes.
//! See "Gmail labels" in the architecture document.
//!
//! The backend branches on the capability and on folder attributes, never
//! on a host name (invariant 5).

use std::borrow::Cow;
use std::fmt;

use async_imap::imap_proto::NameAttribute;
use futures_util::TryStreamExt;
use nomailer_core::backend::mail::{EmailChange, MailError, RemoteMailboxId};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::backend::{ImapMailBackend, imap_error, write_error};

/// Items of a summary fetched from All Mail: the usual ones and the labels.
pub(crate) const LABELLED_SUMMARY_ITEMS: &str = "(UID FLAGS INTERNALDATE RFC822.SIZE ENVELOPE \
     BODYSTRUCTURE X-GM-LABELS BODY.PEEK[HEADER.FIELDS (REFERENCES IMPORTANCE X-PRIORITY \
     PRIORITY)])";

/// One listed folder, as the label mapping sees it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Folder {
    /// The name as listed (modified UTF-7), which is the folder's id.
    name: String,
    /// The name decoded from modified UTF-7.
    decoded: String,
    /// The system label this folder shows (`\Inbox`, `\Starred`, …).
    system: Option<&'static str>,
}

/// What the last `LIST` told about a Gmail account's folders (D81).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct GmailFolders {
    /// The folder with `\All`. Without it there are no views and the
    /// account is synced like any IMAP account.
    pub all: Option<String>,
    /// The folder with `\Trash`.
    pub trash: Option<String>,
    /// The folder with `\Junk` (Spam).
    pub spam: Option<String>,
    folders: Vec<Folder>,
}

/// The system label a folder's attributes name, if any. Gmail's names for
/// them are taken from its documentation and are unverified for `STORE`.
fn system_label(inbox: bool, attributes: &[NameAttribute<'_>]) -> Option<&'static str> {
    if inbox {
        return Some("\\Inbox");
    }
    attributes.iter().find_map(|a| match a {
        NameAttribute::Flagged => Some("\\Starred"),
        NameAttribute::Sent => Some("\\Sent"),
        NameAttribute::Drafts => Some("\\Draft"),
        NameAttribute::Extension(e) if e.eq_ignore_ascii_case("\\Important") => Some("\\Important"),
        _ => None,
    })
}

impl GmailFolders {
    /// Adds a listed folder; the first folder of each special use wins.
    pub(crate) fn add(&mut self, name: &str, decoded: String, attributes: &[NameAttribute<'_>]) {
        let has = |wanted: &NameAttribute<'_>| attributes.iter().any(|a| a == wanted);
        let selectable = !attributes.iter().any(|a| {
            matches!(a, NameAttribute::NoSelect)
                || matches!(a, NameAttribute::Extension(e) if e.eq_ignore_ascii_case("\\NonExistent"))
        });
        if selectable {
            for (attribute, slot) in [
                (NameAttribute::All, &mut self.all),
                (NameAttribute::Trash, &mut self.trash),
                (NameAttribute::Junk, &mut self.spam),
            ] {
                if slot.is_none() && has(&attribute) {
                    *slot = Some(name.to_owned());
                }
            }
        }
        let mut system = system_label(name.eq_ignore_ascii_case("INBOX"), attributes);
        if system.is_some_and(|s| self.folders.iter().any(|f| f.system == Some(s))) {
            system = None;
        }
        self.folders.push(Folder {
            name: name.to_owned(),
            decoded,
            system,
        });
    }

    /// True when the account has views: the `\All` folder is listed.
    pub(crate) fn labels(&self) -> bool {
        self.all.is_some()
    }

    /// Trash or Spam: a message there has no labels of its own.
    pub(crate) fn is_bin(&self, mailbox: &str) -> bool {
        self.trash.as_deref() == Some(mailbox) || self.spam.as_deref() == Some(mailbox)
    }

    fn is_source(&self, mailbox: &str) -> bool {
        self.all.as_deref() == Some(mailbox) || self.is_bin(mailbox)
    }

    /// Every listed folder that is not a source, when there are views.
    pub(crate) fn views(&self) -> Vec<RemoteMailboxId> {
        if !self.labels() {
            return Vec::new();
        }
        self.folders
            .iter()
            .filter(|f| !self.is_source(&f.name))
            .map(|f| RemoteMailboxId(f.name.clone()))
            .collect()
    }

    /// The folders of a message listed in `mailbox`: for All Mail, All Mail
    /// and the folder of each label (labels without a listed folder are
    /// left out); for any other folder, that folder alone.
    pub(crate) fn memberships(
        &self,
        mailbox: &str,
        labels: Option<&Vec<Cow<'_, str>>>,
    ) -> Vec<RemoteMailboxId> {
        let mut out = vec![RemoteMailboxId(mailbox.to_owned())];
        if self.all.as_deref() != Some(mailbox) {
            return out;
        }
        for label in labels.into_iter().flatten() {
            if let Some(folder) = self.folder_of(&unescape(label))
                && !out.iter().any(|m| m.0 == folder.name)
            {
                out.push(RemoteMailboxId(folder.name.clone()));
            }
        }
        out
    }

    /// The folder that shows `label`.
    fn folder_of(&self, label: &str) -> Option<&Folder> {
        if label.starts_with('\\') {
            return self
                .folders
                .iter()
                .find(|f| f.system.is_some_and(|s| s.eq_ignore_ascii_case(label)));
        }
        self.folders
            .iter()
            .find(|f| f.name == label)
            .or_else(|| self.folders.iter().find(|f| f.decoded == label))
            .filter(|f| !self.is_source(&f.name))
    }

    /// The label to `STORE` for a folder: its system label, or its name as
    /// a quoted string. `None` for the sources, which are not labels.
    pub(crate) fn label_of(&self, mailbox: &str) -> Option<String> {
        if self.is_source(mailbox) {
            return None;
        }
        let folder = self.folders.iter().find(|f| f.name == mailbox);
        Some(match folder.and_then(|f| f.system) {
            Some(system) => system.to_owned(),
            None => quoted(mailbox),
        })
    }
}

/// A label as Gmail sent it, with the escapes of a quoted string undone:
/// Gmail sends system labels quoted (`"\\Inbox"`, seen on a Gmail test
/// mailbox), and imap-proto 0.17 returns a quoted string's content as it
/// is on the wire. A backslash not followed by `\` or `"` is kept, so a
/// label sent as a flag (`\Inbox`) is unchanged.
fn unescape(label: &str) -> Cow<'_, str> {
    if !label.contains("\\\\") && !label.contains("\\\"") {
        return Cow::Borrowed(label);
    }
    let mut out = String::with_capacity(label.len());
    let mut chars = label.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\\'
            && let Some(&next) = chars.peek()
            && (next == '\\' || next == '"')
        {
            out.push(next);
            chars.next();
            continue;
        }
        out.push(c);
    }
    Cow::Owned(out)
}

/// An IMAP quoted string (RFC 9051 section 4.3).
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if c == '"' || c == '\\' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

impl<S> ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    /// The Gmail folders of the last `LIST`, listing first when this
    /// session has not listed yet. `None` without `X-GM-EXT-1`.
    pub(crate) async fn gmail_folders(&mut self) -> Result<Option<&GmailFolders>, MailError> {
        if !self.features.gmail {
            return Ok(None);
        }
        if self.gmail.is_none() {
            let _ = nomailer_core::backend::MailBackend::list_mailboxes(self).await?;
        }
        Ok(self.gmail.as_ref())
    }

    /// Adds (`add`) or removes labels on one UID of the selected folder.
    async fn store_labels(&mut self, uid: u32, add: bool, labels: &str) -> Result<(), MailError> {
        let sign = if add { '+' } else { '-' };
        let _: Vec<_> = self
            .session
            .uid_store(uid.to_string(), format!("{sign}X-GM-LABELS ({labels})"))
            .await
            .map_err(write_error)?
            .try_collect()
            .await
            .map_err(imap_error)?;
        Ok(())
    }

    /// Applies a folder change of a message on a Gmail account with views
    /// (D81). `mailbox` and `uid` are where the message was found, which
    /// may be a label folder for a change queued before D81. Keyword
    /// changes are made by the caller, as on any server.
    pub(crate) async fn gmail_change(
        &mut self,
        folders: &GmailFolders,
        mailbox: &str,
        uid: u32,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        match change {
            EmailChange::Mailboxes { remove, add, .. } => {
                // Into Trash or Spam, or out of them: a move, as Gmail
                // documents for deleting.
                if folders.is_bin(&add.0) || folders.is_bin(mailbox) {
                    if add.0 == mailbox {
                        return Ok(());
                    }
                    return self.move_uid(uid, &add.0).await;
                }
                if let Some(label) = folders.label_of(&add.0) {
                    self.store_labels(uid, true, &label).await?;
                }
                let gone: Vec<String> = remove
                    .iter()
                    .filter(|m| *m != add)
                    .filter_map(|m| folders.label_of(&m.0))
                    .collect();
                if !gone.is_empty() {
                    self.store_labels(uid, false, &gone.join(" ")).await?;
                }
                Ok(())
            }
            EmailChange::Destroy => {
                if folders.is_bin(mailbox) {
                    return self.remove_uid(uid).await;
                }
                // Gmail deletes for good only from Trash: move it there and
                // find it again by its Gmail id.
                let Some(trash) = folders.trash.clone() else {
                    return Err(MailError::Rejected("noTrash".into()));
                };
                let msgid = self
                    .fetch(&[uid], "(UID X-GM-MSGID)")
                    .await?
                    .iter()
                    .filter(|f| f.uid == Some(uid))
                    .find_map(|f| f.gmail_msg_id().copied())
                    .ok_or_else(|| MailError::Protocol("the server gave no X-GM-MSGID".into()))?;
                self.move_uid(uid, &trash).await?;
                self.select(&trash).await?;
                for found in self.search(&format!("X-GM-MSGID {msgid}")).await? {
                    self.remove_uid(found).await?;
                }
                Ok(())
            }
            EmailChange::Keyword { .. } => Ok(()),
        }
    }
}
