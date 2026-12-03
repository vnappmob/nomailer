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

    /// Whether the account's rules run on this computer as mail is
    /// downloaded (card p6-02, D73): its mail is downloaded and the server
    /// keeps no rules that apply to it (POP3). Such a backend may still
    /// read the server's scripts ([`Self::sieve_scripts`],
    /// [`Self::sieve_content`]) for the warning about filters that move
    /// mail out of the Inbox; [`MailError::Unsupported`] then means "not
    /// read this time", and the last answer stands.
    fn rules_run_locally(&self) -> bool {
        false
    }

    /// Whether the account's local rules apply to mail the server already
    /// holds, once a sync has stored it, through the operation queue (card
    /// p5-14, D82): an IMAP account whose server keeps no rules. Only
    /// meaningful with [`Self::rules_run_locally`]; a backend that
    /// downloads mail applies them while it downloads instead.
    fn rules_on_arrival(&self) -> bool {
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

    /// Names of scripts the server manages itself, which the app must not
    /// edit as rules: the JMAP reference server's automatic-reply script
    /// (D72).
    fn sieve_reserved_scripts(&self) -> Vec<String> {
        Vec::new()
    }

    /// Every script of the account.
    fn sieve_scripts(&mut self) -> impl Future<Output = Result<Vec<SieveScriptInfo>, MailError>> {
        async { Err(MailError::Unsupported("sieve scripts")) }
    }

    /// The text of a script.
    fn sieve_content(&mut self, _id: &str) -> impl Future<Output = Result<String, MailError>> {
        async { Err(MailError::Unsupported("sieve scripts")) }
    }

    /// Stores `content` as the script `name`, replacing the script
    /// `existing` when there is one, without changing which script is
    /// active; with `activate`, it then becomes the active script and the
    /// previously active one is deactivated, not deleted. Safe to repeat.
    fn store_sieve_script(
        &mut self,
        _existing: Option<&str>,
        _name: &str,
        _content: &str,
        _activate: bool,
    ) -> impl Future<Output = Result<(), MailError>> {
        async { Err(MailError::Unsupported("sieve scripts")) }
    }

    /// Deactivates (if needed) and deletes a script.
    fn delete_sieve_script(&mut self, _id: &str) -> impl Future<Output = Result<(), MailError>> {
        async { Err(MailError::Unsupported("sieve scripts")) }
    }
}
