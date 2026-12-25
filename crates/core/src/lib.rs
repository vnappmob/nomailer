//! Portable core of nomailer.
//!
//! The core holds the API the UI calls, the sync engine, the operation queue
//! and the data model. It must build for native targets and for `wasm32`, so
//! it never reaches threads, the filesystem, the keychain, sockets, wall-clock
//! time or randomness directly. Each of those is a trait in [`shell`],
//! implemented by the desktop and web shells.
//!
//! Slice 1 of the mail MVP (decision D22) adds the data model, the read-only
//! sync engine and message rendering; slice 2 adds composing, drafts and the
//! operation queue; slice 3 adds changes to emails and search; P1 adds the
//! push scheduler; P3 adds calendars and contacts without UI (D27, D29).

pub mod account_change;
pub mod attachment;
pub mod autoconfig;
pub mod autolink;
pub mod backend;
pub mod category;
pub mod charset;
pub mod compose;
pub mod copy;
pub mod css;
pub mod directory;
pub mod export;
pub mod followup;
pub mod housekeeping;
pub mod import;
pub mod importance;
pub mod join;
pub mod links;
pub mod mailto;
pub mod message;
pub mod mime;
pub mod model;
pub mod mute;
pub mod oauth;
pub mod pending;
mod picture;
pub mod pim;
pub mod pin;
pub mod prefetch;
pub mod push;
pub mod queue;
pub mod receipts;
pub mod reconcile;
pub mod redact;
pub mod report;
pub mod rules;
pub mod rules_sync;
pub mod search;
pub mod sensitivity;
pub mod share;
pub mod shell;
pub mod snooze;
pub mod support;
pub mod sync;
pub mod templates;
pub mod thread;
pub mod trackers;
pub mod unified;
pub mod unsubscribe;

/// Returns the version of the core crate.
///
/// Placeholder API call used to prove that each shell can reach the core.
#[must_use]
pub fn version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_matches_manifest() {
        assert_eq!(version(), env!("CARGO_PKG_VERSION"));
        assert!(!version().is_empty());
    }
}
