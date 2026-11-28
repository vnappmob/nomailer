//! Copies of a message by `Message-ID`: appending drafts and sent copies,
//! finding them again and removing them. See "Drafts" under "P5: IMAP
//! account (early, D33)" in the architecture document.

use std::fmt;

use nomailer_core::backend::mail::{MailError, MailboxRole, RemoteEmailId, RemoteMailboxId};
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

    /// Imports one message into `mailbox` (card ux-41, slice 5: local mail
    /// uploaded to the server) with `APPEND`, its keywords as flags and its
    /// received time as the internal date, and returns the copy's id when
    /// the server's search finds it by `Message-ID`. A copy already there
    /// with the same `Message-ID` is not appended again.
    pub(crate) async fn import_one(
        &mut self,
        request: &nomailer_core::backend::import::ImportRequest,
    ) -> Result<nomailer_core::backend::import::ImportResult, MailError> {
        use nomailer_core::backend::import::ImportResult;
        let (message_id, _) = nomailer_core::message::identity(&request.raw);
        let message_id = message_id.filter(|m| searchable(m));
        if let Some(id) = &message_id {
            let (uid_validity, uids) = self.copies(&request.mailbox, id, false).await?;
            if let Some(&uid) = uids.last() {
                return Ok(ImportResult::Exists(
                    EmailRef {
                        mailbox: request.mailbox.0.clone(),
                        uid_validity,
                        uid,
                    }
                    .encode(),
                ));
            }
        }
        let flags: Vec<String> = request
            .keywords
            .iter()
            .map(crate::changes::flag_of)
            .filter(|f| crate::changes::sendable(f))
            .collect();
        let flags = format!("({})", flags.join(" "));
        let date = request
            .received_at
            .map(|t| format!("\"{}\"", nomailer_core::mime::imap_date(t)));
        self.drain_unsolicited();
        self.session
            .append(
                &request.mailbox.0,
                Some(&flags),
                date.as_deref(),
                &request.raw,
            )
            .await
            .map_err(write_error)?;
        let Some(id) = message_id else {
            // Without a Message-ID the copy cannot be found again; the
            // upload counts it as done.
            return Ok(ImportResult::Created(
                nomailer_core::backend::mail::RemoteEmailId(String::new()),
            ));
        };
        let (uid_validity, uids) = self.copies(&request.mailbox, &id, false).await?;
        Ok(ImportResult::Created(match uids.last() {
            Some(&uid) => EmailRef {
                mailbox: request.mailbox.0.clone(),
                uid_validity,
                uid,
            }
            .encode(),
            None => nomailer_core::backend::mail::RemoteEmailId(String::new()),
        }))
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

    /// Files a template message (card ux-57, D62) in the `Templates`
    /// folder, creating the folder when it is missing, and returns the
    /// id of the copy just appended. UIDs only grow, so the highest copy
    /// with the message's `Message-ID` is the new one. Only `\Seen` is
    /// set: the header marks the message, and a server need not accept a
    /// flag of its own.
    pub(crate) async fn file_template(&mut self, raw: &[u8]) -> Result<RemoteEmailId, MailError> {
        let message_id = nomailer_core::message::identity(raw)
            .0
            .ok_or_else(|| MailError::InvalidReference("a template without a Message-ID".into()))?;
        let found = nomailer_core::backend::MailBackend::list_mailboxes(self)
            .await?
            .into_iter()
            .find(nomailer_core::templates::is_folder);
        let folder = match found {
            Some(folder) => folder.id,
            None => {
                nomailer_core::backend::MailChanges::create_folder(
                    self,
                    nomailer_core::templates::FOLDER_NAME,
                    None,
                )
                .await?
                .id
            }
        };
        self.append(&folder, "(\\Seen)", raw).await?;
        let (uid_validity, uids) = self.copies(&folder, &message_id, false).await?;
        let newest = uids
            .last()
            .copied()
            .ok_or_else(|| MailError::Protocol("the server did not keep the template".into()))?;
        Ok(EmailRef {
            mailbox: folder.0,
            uid_validity,
            uid: newest,
        }
        .encode())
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
