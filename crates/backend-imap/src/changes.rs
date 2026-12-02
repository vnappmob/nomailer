//! Changes to emails over IMAP: flags, moves, deletion and new folders.
//! See "Changes through the queue" under "P5: IMAP account (early, D33)"
//! in the architecture document.

use std::fmt;

use futures_util::TryStreamExt;
use nomailer_core::backend::mail::{
    EmailChange, Keyword, MailChanges, MailError, MailboxChange, RemoteEmailId, RemoteMailbox,
    RemoteMailboxId,
};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::backend::{ImapMailBackend, imap_error, write_error};
use crate::flags::map_flags;
use crate::refs::EmailRef;
use crate::utf7;

/// The IMAP flag or keyword for a core keyword.
pub(crate) fn flag_of(keyword: &Keyword) -> String {
    match keyword.as_str() {
        Keyword::SEEN => "\\Seen".into(),
        Keyword::FLAGGED => "\\Flagged".into(),
        Keyword::ANSWERED => "\\Answered".into(),
        Keyword::DRAFT => "\\Draft".into(),
        Keyword::FORWARDED => "$Forwarded".into(),
        Keyword::JUNK => "$Junk".into(),
        Keyword::NOT_JUNK => "$NotJunk".into(),
        other => other.to_owned(),
    }
}

/// True for a keyword that can be sent as an IMAP flag: an atom.
pub(crate) fn sendable(flag: &str) -> bool {
    !flag.is_empty()
        && flag.bytes().enumerate().all(|(i, b)| {
            (b.is_ascii_graphic() && !b"(){%*\"]".contains(&b)) && (b != b'\\' || i == 0)
        })
}

impl<S> ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    /// Selects the email's mailbox and checks that the email still exists
    /// there. Returns its UID and whether it already has `\Deleted`.
    async fn locate(&mut self, email: &RemoteEmailId) -> Result<(EmailRef, bool), MailError> {
        let r = EmailRef::decode(email)?;
        loop {
            let (uid_validity, selected_now) = self.ensure_selected(&r.mailbox).await?;
            if uid_validity != r.uid_validity {
                return Err(MailError::NotFound);
            }
            let fetched = self.fetch(&[r.uid], "(UID FLAGS)").await?;
            match fetched.iter().find(|f| f.uid == Some(r.uid)) {
                Some(found) => {
                    let deleted = map_flags(found.flags()).deleted;
                    return Ok((r, deleted));
                }
                // A server may announce a new message only on SELECT.
                None if !selected_now => self.forget_selection(),
                None => return Err(MailError::NotFound),
            }
        }
    }

    /// Adds or removes flags on one UID of the selected mailbox. Not
    /// `.SILENT`, so that an empty answer shows the message is gone.
    pub(crate) async fn store_flags(
        &mut self,
        uid: u32,
        add: bool,
        flags: &str,
    ) -> Result<(), MailError> {
        let sign = if add { '+' } else { '-' };
        let answered: Vec<_> = self
            .session
            .uid_store(uid.to_string(), format!("{sign}FLAGS ({flags})"))
            .await
            .map_err(write_error)?
            .try_collect()
            .await
            .map_err(imap_error)?;
        if answered.is_empty() {
            // Some servers do not answer for a flag that was already set;
            // ask once more before reporting the message as gone.
            let still = self.fetch(&[uid], "(UID FLAGS)").await?;
            if !still.iter().any(|f| f.uid == Some(uid)) {
                return Err(MailError::NotFound);
            }
        }
        Ok(())
    }

    /// Removes one UID of the selected mailbox: `\Deleted`, then
    /// `UID EXPUNGE` when the server has UIDPLUS. Without it no `EXPUNGE` is
    /// sent, because it would also remove messages that other clients
    /// marked; the message stays hidden (it has `\Deleted`).
    pub(crate) async fn remove_uid(&mut self, uid: u32) -> Result<(), MailError> {
        self.store_flags(uid, true, "\\Deleted").await?;
        if self.features.uidplus {
            let _: Vec<_> = self
                .session
                .uid_expunge(uid.to_string())
                .await
                .map_err(write_error)?
                .try_collect()
                .await
                .map_err(imap_error)?;
        }
        Ok(())
    }

    /// Moves one UID of the selected mailbox to `target`.
    pub(crate) async fn move_uid(&mut self, uid: u32, target: &str) -> Result<(), MailError> {
        if self.features.moves {
            self.session
                .uid_mv(uid.to_string(), target)
                .await
                .map_err(move_error)?;
            Ok(())
        } else {
            self.session
                .uid_copy(uid.to_string(), target)
                .await
                .map_err(move_error)?;
            self.remove_uid(uid).await
        }
    }
}

impl<S> ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    /// The full names of the account's mailboxes, from a fresh `LIST`
    /// (which also learns the delimiters and ends the selection).
    async fn mailbox_names(&mut self) -> Result<Vec<String>, MailError> {
        Ok(nomailer_core::backend::MailBackend::list_mailboxes(self)
            .await?
            .into_iter()
            .map(|m| m.id.0)
            .collect())
    }

    /// `RENAME` to the name and parent asked for. A repeat whose earlier
    /// attempt went through finds the old name gone and the new one there.
    async fn rename(
        &mut self,
        mailbox: &RemoteMailboxId,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<(), MailError> {
        let names = self.mailbox_names().await?;
        let delimiter = self
            .delimiters
            .get(&mailbox.0)
            .or_else(|| parent.and_then(|p| self.delimiters.get(&p.0)))
            .cloned()
            .unwrap_or_else(|| "/".into());
        let leaf = utf7::encode(name);
        if leaf.contains(&delimiter) {
            return Err(MailError::Rejected("invalidName".into()));
        }
        let full = match parent {
            Some(p) => format!("{}{delimiter}{leaf}", p.0),
            None => leaf,
        };
        if full == mailbox.0 {
            return Ok(());
        }
        let there = |n: &str| names.iter().any(|x| x == n);
        if !there(&mailbox.0) {
            return if there(&full) {
                Ok(())
            } else {
                Err(MailError::NotFound)
            };
        }
        self.forget_selection();
        self.session
            .rename(&mailbox.0, &full)
            .await
            .map_err(write_error)
    }

    /// `DELETE` of each folder in order; one that is gone counts as deleted.
    async fn delete_all(&mut self, mailboxes: &[RemoteMailboxId]) -> Result<(), MailError> {
        if mailboxes.is_empty() {
            return Ok(());
        }
        let names = self.mailbox_names().await?;
        self.forget_selection();
        for m in mailboxes {
            if !names.contains(&m.0) {
                continue;
            }
            self.session.delete(&m.0).await.map_err(write_error)?;
        }
        Ok(())
    }

    /// Adds a flag to every message of a folder, without answers.
    async fn flag_all(&mut self, mailbox: &RemoteMailboxId, flag: &str) -> Result<u32, MailError> {
        let (selected, _) = self.select(&mailbox.0).await?;
        if selected.exists == 0 {
            return Ok(0);
        }
        let _: Vec<_> = self
            .session
            .store("1:*", format!("+FLAGS.SILENT ({flag})"))
            .await
            .map_err(write_error)?
            .try_collect()
            .await
            .map_err(imap_error)?;
        Ok(selected.exists)
    }

    async fn folder_change(&mut self, change: &MailboxChange) -> Result<(), MailError> {
        match change {
            MailboxChange::Update {
                mailbox,
                name,
                parent,
            } => self.rename(mailbox, name, parent.as_ref()).await,
            MailboxChange::Destroy { mailboxes, .. } => self.delete_all(mailboxes).await,
            // IMAP's SEARCH counts days, not seconds; the whole folder is
            // marked (see the architecture document).
            MailboxChange::MarkRead { mailbox, .. } => {
                self.flag_all(mailbox, "\\Seen").await.map(|_| ())
            }
            MailboxChange::Empty {
                mailbox, children, ..
            } => {
                // A plain EXPUNGE is right here: every message of the
                // folder goes, including any other client marked.
                if self.flag_all(mailbox, "\\Deleted").await? > 0 {
                    let _: Vec<_> = self
                        .session
                        .expunge()
                        .await
                        .map_err(write_error)?
                        .try_collect()
                        .await
                        .map_err(imap_error)?;
                }
                self.delete_all(children).await
            }
            // IMAP ACLs (RFC 4314) are not built; sharing is offered only
            // where the backend reports it.
            MailboxChange::Share { .. } => Err(MailError::Unsupported("sharing folders")),
        }
    }
}

/// A refused `MOVE` or `COPY`: the target is gone or may not be written.
fn move_error(error: async_imap::error::Error) -> MailError {
    match write_error(error) {
        MailError::Rejected(_) => MailError::Rejected("imapTargetRefused".into()),
        other => other,
    }
}

impl<S> MailChanges for ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    async fn change_email(
        &mut self,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        // Gmail with views (D81): folders are labels. Read before the
        // message is located, since a `LIST` ends the selection.
        let labels = match change {
            EmailChange::Keyword { .. } => None,
            _ => self.gmail_folders().await?.filter(|g| g.labels()).cloned(),
        };
        let (r, deleted) = self.locate(email).await?;
        if deleted {
            // Already on its way out; there is nothing left to change.
            return Err(MailError::NotFound);
        }
        // The message may have been found in a label folder, for a change
        // queued before D81.
        if let Some(folders) = labels {
            return self.gmail_change(&folders, &r.mailbox, r.uid, change).await;
        }
        match change {
            EmailChange::Keyword { keyword, set } => {
                let flag = flag_of(keyword);
                if !sendable(&flag) {
                    return Err(MailError::Rejected("invalidKeyword".into()));
                }
                match self.store_flags(r.uid, *set, &flag).await {
                    // `$Junk` and `$NotJunk` are advice to the server's
                    // filter; a mailbox that keeps no custom keywords
                    // refusing them does not fail the user's Junk command
                    // (card p4-19).
                    Err(MailError::Rejected(_))
                        if matches!(keyword.as_str(), Keyword::JUNK | Keyword::NOT_JUNK) =>
                    {
                        Ok(())
                    }
                    other => other,
                }
            }
            EmailChange::Mailboxes { add, .. } => {
                // An IMAP message is in exactly one mailbox, so every move is
                // a move out of the one it is in.
                if add.0 == r.mailbox {
                    return Ok(());
                }
                self.move_uid(r.uid, &add.0).await
            }
            EmailChange::Destroy => self.remove_uid(r.uid).await,
        }
    }

    async fn create_folder(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailbox, MailError> {
        let leaf = utf7::encode(name);
        let full = match parent {
            Some(parent) => {
                if self.delimiters.is_empty() {
                    // Learn the delimiters; the list itself is not needed.
                    let _ = nomailer_core::backend::MailBackend::list_mailboxes(self).await?;
                }
                let delimiter = self
                    .delimiters
                    .get(&parent.0)
                    .cloned()
                    .ok_or(MailError::NotFound)?;
                if leaf.contains(&delimiter) {
                    return Err(MailError::Rejected("invalidName".into()));
                }
                format!("{}{delimiter}{leaf}", parent.0)
            }
            None => leaf,
        };
        self.session.create(&full).await.map_err(write_error)?;
        Ok(RemoteMailbox {
            access: None,
            id: RemoteMailboxId(full),
            name: name.to_owned(),
            parent: parent.cloned(),
            role: None,
            can_hold_emails: true,
            total_emails: Some(0),
            unread_emails: Some(0),
        })
    }

    async fn change_folder(&mut self, change: &MailboxChange) -> Result<(), MailError> {
        self.folder_change(change).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keywords_become_flags() {
        assert_eq!(flag_of(&Keyword::new("$seen")), "\\Seen");
        assert_eq!(flag_of(&Keyword::new("$forwarded")), "$Forwarded");
        assert_eq!(flag_of(&Keyword::new("$junk")), "$Junk");
        assert!(sendable("\\Seen"));
        assert!(sendable("$forwarded"));
        assert!(!sendable("two words"));
        assert!(!sendable("a)b"));
        assert!(!sendable("a\\b"));
    }
}
