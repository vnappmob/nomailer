//! Importing messages and creating mailboxes, as a capability of the Mail
//! group (P2: PST import, D30).
//!
//! The default methods describe a backend without the capability, so only
//! backends that have it implement anything (invariant 5).

use std::future::Future;

use super::mail::{Keyword, MailError, RemoteEmailId, RemoteMailboxId};

/// One message to import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportRequest {
    /// The complete RFC 5322 message.
    pub raw: Vec<u8>,
    pub mailbox: RemoteMailboxId,
    pub keywords: Vec<Keyword>,
    /// Seconds since the Unix epoch; the server's time of import if `None`.
    pub received_at: Option<i64>,
}

/// What the server did with one message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportResult {
    Created(RemoteEmailId),
    /// The server refused a second copy and named the existing one.
    Exists(RemoteEmailId),
    /// The server refused this message; the error type, safe to report.
    Refused(String),
}

/// Creating mailboxes and importing messages into them.
pub trait MailImport {
    /// Whether the account can import messages. The UI disables import for
    /// accounts without it.
    fn import_supported(&self) -> bool {
        false
    }

    /// Creates a mailbox and returns its id.
    fn create_mailbox(
        &mut self,
        _name: &str,
        _parent: Option<&RemoteMailboxId>,
    ) -> impl Future<Output = Result<RemoteMailboxId, MailError>> {
        async { Err(MailError::Unsupported("importing mail")) }
    }

    /// Imports messages, returning one result per request in order. An
    /// error means the outcome of the whole call is unknown: some messages
    /// may have been created.
    fn import_emails(
        &mut self,
        _emails: Vec<ImportRequest>,
    ) -> impl Future<Output = Result<Vec<ImportResult>, MailError>> {
        async { Err(MailError::Unsupported("importing mail")) }
    }
}
