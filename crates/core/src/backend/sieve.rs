//! Server-side Sieve scripts as a capability of the Mail group.
//!
//! See the architecture document, "P2: rules as Sieve". The default methods
//! describe a backend without the capability, so only backends that have it
//! implement anything.

use std::future::Future;

use super::mail::MailError;

/// A script the server holds, without its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SieveScriptInfo {
    /// Opaque id owned by the backend.
    pub id: String,
    pub name: String,
    /// The account has at most one active script.
    pub active: bool,
}

/// Listing, reading and replacing Sieve scripts.
pub trait SieveScripts {
    /// Whether the account can store Sieve scripts. The UI hides rules when
    /// it cannot.
    fn sieve_supported(&self) -> bool {
        false
    }

    /// The Sieve extensions the server accepts in a script.
    fn sieve_extensions(&self) -> Vec<String> {
        Vec::new()
    }

    /// What the server puts between the names of nested folders in a
    /// `fileinto` mailbox name: an IMAP server's hierarchy delimiter (for
    /// example `.`). `None` when the backend does not know it, in which
    /// case the one stored at the last sync, else `/`, is used.
    fn sieve_folder_separator(&self) -> Option<String> {
        None
    }

    /// Every script of the account.
    fn sieve_scripts(&mut self) -> impl Future<Output = Result<Vec<SieveScriptInfo>, MailError>> {
        async { Err(MailError::Unsupported("sieve scripts")) }
    }

    /// The text of a script.
    fn sieve_content(&mut self, _id: &str) -> impl Future<Output = Result<String, MailError>> {
        async { Err(MailError::Unsupported("sieve scripts")) }
    }

    /// Stores `content` as the script `name` (replacing the script `existing`
    /// when there is one) and makes it the active script. The previously
    /// active script is deactivated, not deleted. Safe to repeat.
    fn store_sieve_script(
        &mut self,
        _existing: Option<&str>,
        _name: &str,
        _content: &str,
    ) -> impl Future<Output = Result<(), MailError>> {
        async { Err(MailError::Unsupported("sieve scripts")) }
    }

    /// Deactivates (if needed) and deletes a script.
    fn delete_sieve_script(&mut self, _id: &str) -> impl Future<Output = Result<(), MailError>> {
        async { Err(MailError::Unsupported("sieve scripts")) }
    }
}
