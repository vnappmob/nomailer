//! DNS lookups supplied by the shell.
//!
//! The core opens no sockets (invariant 3), so even a name lookup goes
//! through the host. SRV records are used for JMAP, IMAP and submission
//! service discovery (RFC 8620 section 2.2), MX records for the autoconfig
//! lookup on the mail provider's domain.

use std::future::Future;

/// One SRV record (RFC 2782).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SrvRecord {
    pub priority: u16,
    pub weight: u16,
    pub port: u16,
    /// Host name without the trailing dot. A lone `.` means "this service
    /// is not available here" (RFC 2782) and is passed through unchanged.
    pub target: String,
}

/// One MX record (RFC 5321 section 5.1).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MxRecord {
    /// Lower is preferred.
    pub preference: u16,
    /// Host name without the trailing dot.
    pub exchange: String,
}

/// Why a lookup produced no records.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DnsError {
    /// The name or the record type does not exist.
    NotFound,
    /// The lookup failed (no network, resolver error, timeout).
    Failed(String),
}

/// Resolves DNS records on behalf of the core.
pub trait Dns {
    /// Looks up the SRV records of `name`, for example `_jmap._tcp.example.com`.
    fn srv(&self, name: &str) -> impl Future<Output = Result<Vec<SrvRecord>, DnsError>>;

    /// Looks up the MX records of `name`. A shell that cannot answer keeps
    /// the default, which reports that there are none.
    fn mx(&self, name: &str) -> impl Future<Output = Result<Vec<MxRecord>, DnsError>> {
        let _ = name;
        std::future::ready(Err(DnsError::NotFound))
    }
}
