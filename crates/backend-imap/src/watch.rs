//! A watch on the inbox over IDLE (RFC 2177), on a connection of its own.
//! See "IDLE and polling" under "P5: IMAP account (early, D33)" in the
//! architecture document.

use std::fmt;
use std::time::Duration;

use async_imap::Session;
use async_imap::extensions::idle::{Handle, IdleResponse};
use async_imap::imap_proto::{MailboxDatum, Response};
use nomailer_core::backend::mail::MailError;
use tokio::io::{AsyncRead, AsyncWrite};

use crate::ImapMailBackend;
use crate::backend::imap_error;

/// What a wait on the inbox found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WatchEvent {
    /// The inbox changed: a message arrived, went away or changed flags.
    Changed,
    /// Nothing changed, and the server answered the end of IDLE: the
    /// connection is alive.
    Quiet,
}

/// The inbox under IDLE. Each [`Self::wait`] runs one IDLE command and ends
/// it, so the connection is checked at least once per wait.
pub struct InboxWatch<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    session: Option<Session<S>>,
}

impl<S> fmt::Debug for InboxWatch<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("InboxWatch").finish_non_exhaustive()
    }
}

/// True for a response during IDLE that means the inbox changed.
fn is_change(response: &Response<'_>) -> bool {
    matches!(
        response,
        Response::MailboxData(MailboxDatum::Exists(_) | MailboxDatum::Recent(_))
            | Response::Expunge(_)
            | Response::Fetch(..)
            | Response::Vanished { .. }
    )
}

impl<S> InboxWatch<S>
where
    S: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send,
{
    /// Selects the inbox on `backend`'s connection, which the watch takes
    /// over.
    ///
    /// # Errors
    ///
    /// [`MailError::Unsupported`] when the server has no IDLE; otherwise as
    /// for selecting a mailbox.
    pub async fn start(mut backend: ImapMailBackend<S>) -> Result<Self, MailError> {
        if !backend.supports_idle() {
            return Err(MailError::Unsupported("IDLE"));
        }
        backend.select("INBOX").await?;
        backend.drain_unsolicited();
        Ok(Self {
            session: Some(backend.session),
        })
    }

    /// Waits up to `limit` for a change to the inbox, then ends IDLE.
    ///
    /// # Errors
    ///
    /// [`MailError::Network`] when the connection is lost; the watch is then
    /// unusable and must be dropped.
    pub async fn wait(&mut self, limit: Duration) -> Result<WatchEvent, MailError> {
        let session = self
            .session
            .take()
            .ok_or_else(|| MailError::Network("connection lost".into()))?;
        let mut handle: Handle<S> = session.idle();
        handle.init().await.map_err(imap_error)?;
        let outcome = {
            let (wait, _stop) = handle.wait_with_timeout(limit);
            wait.await.map_err(imap_error)?
        };
        let mut changed = match outcome {
            IdleResponse::NewData(data) => is_change(data.parsed()),
            IdleResponse::Timeout => false,
            IdleResponse::ManualInterrupt => {
                return Err(MailError::Network("connection lost".into()));
            }
        };
        let session = handle.done().await.map_err(imap_error)?;
        // Responses that came with the end of IDLE count too.
        while let Ok(response) = session.unsolicited_responses.try_recv() {
            changed |= matches!(
                response,
                async_imap::types::UnsolicitedResponse::Exists(_)
                    | async_imap::types::UnsolicitedResponse::Recent(_)
                    | async_imap::types::UnsolicitedResponse::Expunge(_)
            ) || matches!(&response, async_imap::types::UnsolicitedResponse::Other(d)
                    if is_change(d.parsed()));
        }
        self.session = Some(session);
        Ok(if changed {
            WatchEvent::Changed
        } else {
            WatchEvent::Quiet
        })
    }
}
