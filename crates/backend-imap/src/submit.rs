//! Copies of a message by `Message-ID`: appending drafts and sent copies,
//! finding them again and removing them. See "Drafts" under "P5: IMAP
//! account (early, D33)" in the architecture document.

use std::fmt;

use nomailer_core::backend::mail::{MailError, MailboxRole, RemoteMailboxId};
use tokio::io::{AsyncRead, AsyncWrite};

use crate::backend::{ImapMailBackend, write_error};
use crate::refs::EmailRef;

/// True for a message id that can go into a quoted search string as is.
/// The core generates ids of letters, digits, `.`, `-` and `@`; anything
/// with quotes, backslashes or line breaks is refused rather than escaped.
fn searchable(message_id: &str) -> bool {
    !message_id.is_empty()
        && message_id
            .bytes()
            .all(|b| b.is_ascii_graphic() && b != b'"' && b != b'\\')
}

impl<S> ImapMailBackend<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    /// Appends a message to `mailbox` with `flags`, for example
    /// `(\Draft \Seen)`.
    pub(crate) async fn append(
        &mut self,
        mailbox: &RemoteMailboxId,
        flags: &str,
        raw: &[u8],
    ) -> Result<(), MailError> {
        self.drain_unsolicited();
        self.session
            .append(&mailbox.0, Some(flags), None, raw)
            .await
            .map_err(write_error)
    }

    /// Selects `mailbox` and returns its UIDVALIDITY and the UIDs of the
    /// copies with `message_id`, ascending; with `drafts_only`, only those
    /// with `\Draft`.
    pub(crate) async fn copies(
        &mut self,
        mailbox: &RemoteMailboxId,
        message_id: &str,
        drafts_only: bool,
    ) -> Result<(u32, Vec<u32>), MailError> {
        if !searchable(message_id) {
            return Err(MailError::InvalidReference(
                "a Message-ID that cannot be searched for".into(),
            ));
        }
        let (_, uid_validity) = self.select(&mailbox.0).await?;
        let draft = if drafts_only { " DRAFT" } else { "" };
        let uids = self
            .search(&format!(
                "UNDELETED HEADER Message-ID \"<{message_id}>\"{draft}"
            ))
            .await?;
        Ok((uid_validity, uids))
    }

    /// Removes the given UIDs of the selected mailbox. Messages already
    /// gone are skipped.
    pub(crate) async fn remove_uids(&mut self, uids: &[u32]) -> Result<(), MailError> {
        for &uid in uids {
            match self.remove_uid(uid).await {
                Ok(()) | Err(MailError::NotFound) => {}
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    /// Appends a new draft copy, then keeps only the newest copy with the
    /// same `Message-ID` in Drafts. UIDs only grow, so the highest is the
    /// copy just appended; every earlier one, known or left by a lost
    /// attempt, is removed. Returns the new copy's id, if the server's
    /// search finds it.
    pub(crate) async fn replace_draft(
        &mut self,
        drafts: &RemoteMailboxId,
        message_id: &str,
        raw: &[u8],
    ) -> Result<Option<EmailRef>, MailError> {
        if !searchable(message_id) {
            return Err(MailError::InvalidReference(
                "a Message-ID that cannot be searched for".into(),
            ));
        }
        self.append(drafts, "(\\Draft \\Seen)", raw).await?;
        let (uid_validity, uids) = self.copies(drafts, message_id, false).await?;
        let Some((&newest, older)) = uids.split_last() else {
            return Ok(None);
        };
        self.remove_uids(older).await?;
        Ok(Some(EmailRef {
            mailbox: drafts.0.clone(),
            uid_validity,
            uid: newest,
        }))
    }

    /// Removes every draft copy with `message_id` from `drafts`.
    pub(crate) async fn remove_drafts(
        &mut self,
        drafts: &RemoteMailboxId,
        message_id: &str,
    ) -> Result<(), MailError> {
        let (_, uids) = match self.copies(drafts, message_id, true).await {
            Err(MailError::NotFound) => return Ok(()),
            other => other?,
        };
        self.remove_uids(&uids).await
    }

    /// The server id of the mailbox with `role`, from a fresh `LIST`.
    pub(crate) async fn mailbox_with_role(
        &mut self,
        role: MailboxRole,
    ) -> Result<Option<RemoteMailboxId>, MailError> {
        let boxes = nomailer_core::backend::MailBackend::list_mailboxes(self).await?;
        Ok(boxes
            .into_iter()
            .find(|m| m.role == Some(role))
            .map(|m| m.id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_plain_message_ids_are_searched() {
        assert!(searchable("1a2b.c@example.test"));
        assert!(!searchable("a\"b@example.test"));
        assert!(!searchable("a b@example.test"));
        assert!(!searchable(""));
    }
}
