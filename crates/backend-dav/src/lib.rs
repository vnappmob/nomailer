//! CalDAV and CardDAV accounts without mail (card p5-15, D83): calendars and
//! address books on a DAV server, found from an address (RFC 6764) and
//! synced with `sync-collection` (RFC 6578) or, where a collection offers
//! no token, with `getctag` and `getetag`.
//!
//! Every request goes through the shell's `HttpClient`, so this crate builds
//! for native targets and for `wasm32` like the other backends; only the
//! desktop shell offers it. Events and cards are converted by the core's
//! readers (`pim::icalendar`, `pim::vcard`). Slice 1 is read-only. See
//! "CalDAV and CardDAV (card p5-15, D83)" in the architecture document.

pub mod address;
pub mod backend;
pub mod discover;
pub mod request;
pub mod state;
pub mod url;
pub mod xml;

pub use address::{DavAddress, Scheduling, Via, is_dav};
pub use backend::{DavAccount, Skipped, object_name};
pub use discover::{Found, Looked, find, manual, sign_in};
pub use request::describe;
