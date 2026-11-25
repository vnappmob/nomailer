//! Protocol backends, split into capability groups (see the architecture
//! document, "Backends").
//!
//! The read side of the Mail group was drafted in a spike (card p0-09,
//! decision D21) and is used by the sync engine from slice 1 of the mail
//! MVP; the write side (drafts and submission) is added in slice 2.
//! Contacts and Calendar share the trait in [`pim`] (P3, D29).

pub mod import;
pub mod mail;
pub mod pim;
pub mod sieve;
pub mod submit;
pub mod vacation;

pub use import::MailImport;
pub use mail::{MailBackend, MailChanges};
pub use pim::PimBackend;
pub use sieve::SieveScripts;
pub use submit::MailSubmission;
pub use vacation::AutoReplies;
