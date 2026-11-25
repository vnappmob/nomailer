//! The POP3 + SMTP adapter: a Mail backend that downloads by UIDL into the
//! local store, with an option to leave messages on the server, and sends
//! through the SMTP client of `nomailer-backend-imap`. Started early under
//! D34. See "P6: POP3 account (early, D34)" in the architecture document.
//!
//! The adapter speaks over byte streams that the shell opens, through
//! `nomailer_backend_imap::StreamConnector`. The crate is native-only:
//! browsers offer no raw TCP. Nothing in it logs, and its errors carry no
//! server text (architecture invariant 8).

mod account;
mod address;
mod client;
mod summary;
mod token;

#[cfg(test)]
mod mock;
#[cfg(test)]
mod tests;

pub use account::{Pop3Account, Pop3Settings};
pub use address::{AddressError, Leave, Pop3Address};
