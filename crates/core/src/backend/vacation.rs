//! Automatic replies (out of office) as a capability of the Mail group.
//!
//! See the architecture document, "P2: automatic replies". An account has
//! exactly one set of settings; the backend reads and replaces it whole.

use std::future::Future;

use super::mail::MailError;

/// The account's automatic reply settings.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AutoReplySettings {
    pub enabled: bool,
    /// First moment a reply is sent, in milliseconds since the Unix epoch;
    /// `None` means from now on.
    pub from: Option<i64>,
    /// First moment no reply is sent any more, in milliseconds since the
    /// Unix epoch; `None` means until switched off.
    pub until: Option<i64>,
    /// `None` leaves the subject to the server.
    pub subject: Option<String>,
    pub text: Option<String>,
    /// The UI edits plain text only; an HTML part is kept only as the
    /// server has it and is dropped when the user saves.
    pub html: Option<String>,
}

/// Reading and replacing the automatic reply settings.
pub trait AutoReplies {
    /// Whether the account offers automatic replies. Backends that cannot
    /// return false; the UI then hides the feature.
    fn auto_replies_supported(&self) -> bool;

    /// The settings the server holds.
    fn get_auto_replies(&mut self) -> impl Future<Output = Result<AutoReplySettings, MailError>>;

    /// Replaces the settings on the server. Safe to repeat: the same
    /// settings are sent again.
    fn set_auto_replies(
        &mut self,
        settings: &AutoReplySettings,
    ) -> impl Future<Output = Result<(), MailError>>;
}
