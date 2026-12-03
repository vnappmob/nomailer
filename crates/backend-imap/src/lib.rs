//! The IMAP + SMTP adapter: an IMAP Mail backend with changes, drafts and
//! the copy in Sent, an SMTP submission client, and the inbox watch for
//! IDLE. Read-only spike in P0 (card p0-09); read-write from the early start
//! of P5 (D33). See "P5: IMAP account (early, D33)" in the architecture
//! document.
//!
//! The adapter speaks over byte streams that the shell opens, through
//! [`StreamConnector`], as the JMAP backend speaks through the shell's HTTP
//! client (D12). The crate is native-only: browsers offer no raw TCP, so
//! IMAP is not available to the web client (see the capability table in
//! the architecture document).
//!
//! `async_imap` and `imap_proto` log every command and response at `trace`,
//! including the `LOGIN` password and message content (architecture
//! invariant 8). Every shell that uses this crate must cap those targets at
//! `warn`; the desktop shell does so in `logging::LogBridge`. The SMTP
//! client logs nothing.

mod account;
mod address;
mod backend;
mod changes;
pub mod credential;
pub mod discovery;
mod flags;
mod gmail;
mod headers;
pub mod managesieve;
mod pool;
mod quota;
mod refs;
pub mod sign_in;
pub mod smtp;
mod submit;
pub mod utf7;
mod watch;

#[cfg(test)]
mod backfill_tests;
#[cfg(test)]
mod gmail_tests;
#[cfg(test)]
mod mock;
#[cfg(test)]
mod pool_tests;
#[cfg(test)]
mod rules_arrival_tests;
#[cfg(test)]
mod rw_tests;
#[cfg(test)]
mod sieve_tests;
#[cfg(test)]
mod sign_in_tests;
#[cfg(test)]
mod test_connector;
#[cfg(test)]
mod xoauth2_tests;

use std::fmt;
use std::future::Future;
use std::io;

use tokio::io::{AsyncRead, AsyncWrite};

pub use account::{ImapAccount, ImapSettings, SieveProbe};
pub use address::{AccountAddress, AddressError};
pub use backend::{ImapMailBackend, ServerReport};
pub use credential::Credential;
pub use pool::{PoolLimits, SessionPool};
pub use quota::read_quota_beside;
pub use sign_in::{SignInError, SignInProfile};
pub use watch::{InboxWatch, WatchEvent};

/// Longest wait for a connection to a service beside the account's own
/// server: ManageSieve on port 4190 (card p5-08), and the IMAP server a
/// POP3 account reads its quota from (card p5-10). The account's own server
/// on the same host has just answered, so a connection that does not open
/// within this time means a firewall drops the packets, not a slow network
/// (card p2-36).
pub const BESIDE_CONNECT_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// How a connection is encrypted. There is no unencrypted mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Security {
    /// TLS from the first byte (IMAP 993, SMTP 465).
    Tls,
    /// A plain connection upgraded with `STARTTLS` before anything else is
    /// sent (IMAP 143, SMTP 587).
    StartTls,
}

/// Where a server is. Supplied by account configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Endpoint {
    pub host: String,
    pub port: u16,
    pub security: Security,
}

/// Opens byte streams to a server.
///
/// Implemented by the shell, which owns sockets, TLS, timeouts and
/// certificate policy, as it does for HTTP (decision D12).
pub trait StreamConnector {
    /// A plain TCP stream, used only until `STARTTLS`.
    type Plain: AsyncRead + AsyncWrite + Unpin + Send;
    /// An encrypted stream.
    type Stream: AsyncRead + AsyncWrite + Unpin + fmt::Debug + Send;

    /// Opens a stream with TLS from the first byte.
    fn connect_tls(&self, endpoint: &Endpoint) -> impl Future<Output = io::Result<Self::Stream>>;

    /// Opens a plain stream, to be upgraded with [`Self::start_tls`].
    fn connect_plain(&self, endpoint: &Endpoint) -> impl Future<Output = io::Result<Self::Plain>>;

    /// Starts TLS on a plain stream, checking the certificate against
    /// `host`.
    fn start_tls(
        &self,
        plain: Self::Plain,
        host: &str,
    ) -> impl Future<Output = io::Result<Self::Stream>>;
}

/// A connector that gives up opening a stream after [`BESIDE_CONNECT_TIMEOUT`]
/// (card p2-36); `STARTTLS` and everything after it keep their own limits.
pub(crate) struct Beside<'a, C>(pub(crate) &'a C);

fn gave_up() -> io::Error {
    io::Error::from(io::ErrorKind::TimedOut)
}

impl<C: StreamConnector> StreamConnector for Beside<'_, C> {
    type Plain = C::Plain;
    type Stream = C::Stream;

    async fn connect_tls(&self, endpoint: &Endpoint) -> io::Result<Self::Stream> {
        tokio::time::timeout(BESIDE_CONNECT_TIMEOUT, self.0.connect_tls(endpoint))
            .await
            .map_err(|_| gave_up())?
    }

    async fn connect_plain(&self, endpoint: &Endpoint) -> io::Result<Self::Plain> {
        tokio::time::timeout(BESIDE_CONNECT_TIMEOUT, self.0.connect_plain(endpoint))
            .await
            .map_err(|_| gave_up())?
    }

    async fn start_tls(&self, plain: Self::Plain, host: &str) -> io::Result<Self::Stream> {
        self.0.start_tls(plain, host).await
    }
}
