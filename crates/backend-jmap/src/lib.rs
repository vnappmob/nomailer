//! Thin JMAP layer and the JMAP Mail backend (decision D12).
//!
//! Requests go through the shell's `HttpClient`, so this crate builds for
//! native targets and for `wasm32`. Slice 1 of the mail MVP covers session
//! discovery, `Mailbox/get`, `Email/query`, `Email/get`, `Email/changes`
//! and blob download; slice 2 adds `Identity/get`, `Email/set` and
//! `EmailSubmission/set`; P1 adds push over EventSource; P3 adds calendars
//! and contacts. See the architecture document, "Mail MVP slice 1", "Mail
//! MVP slice 2", "P1: push over EventSource" and "P3: calendar and contacts
//! core".

pub mod backend;
pub mod client;
pub mod discovery;
mod folders;
mod import;
mod pim;
pub mod push;
mod sieve;
mod submit;
mod url;
mod vacation;

pub use backend::JmapMailBackend;
pub use client::{Credentials, JmapClient, Session, session_url};
