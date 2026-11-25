//! The server address stored for a POP3 account: one URL that names the
//! POP3 server, the submission server, the sending address and what to do
//! with messages on the server, for example
//! `pop3s://pop.example.test:995/?smtp=submissions://smtp.example.test:465&address=user%40example.test&leave=forever`.
//! See "Adding the account" under "P6: POP3 account (early, D34)" in the
//! architecture document.

use std::fmt;

use nomailer_backend_imap::{Endpoint, Security};

/// What happens to a message on the server after it is downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leave {
    /// It stays until the user deletes it.
    Forever,
    /// It stays this many days after it was first seen, then is deleted.
    Days(u32),
    /// It is deleted as soon as it is stored locally.
    No,
}

/// The servers and settings of a POP3 account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pop3Address {
    pub pop: Endpoint,
    pub smtp: Endpoint,
    /// The address mail is sent from.
    pub address: String,
    pub leave: Leave,
}

/// Why an address could not be read. The value itself is not repeated: it
/// contains host names and an email address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressError {
    /// Not a `pop3:` or `pop3s:` URL.
    NotPop3,
    /// A part is missing or malformed; names which.
    Invalid(&'static str),
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotPop3 => f.write_str("not a POP3 server address"),
            Self::Invalid(what) => write!(f, "the {what} is missing or not valid"),
        }
    }
}

impl std::error::Error for AddressError {}

const POP_TLS: &str = "pop3s";
const POP_STARTTLS: &str = "pop3";
const SMTP_TLS: &str = "submissions";
const SMTP_STARTTLS: &str = "submission";

impl Pop3Address {
    /// True when `url` names a POP3 account, so the shell picks this backend
    /// when it connects.
    #[must_use]
    pub fn is_pop3(url: &str) -> bool {
        let lower = url.trim().to_ascii_lowercase();
        lower.starts_with("pop3s://") || lower.starts_with("pop3://")
    }

    /// Reads an account address.
    ///
    /// # Errors
    ///
    /// Fails if it is not a POP3 URL or a part is missing or malformed.
    pub fn parse(url: &str) -> Result<Self, AddressError> {
        let url = url.trim();
        let (scheme, rest) = url.split_once("://").ok_or(AddressError::NotPop3)?;
        let security = match scheme.to_ascii_lowercase().as_str() {
            POP_TLS => Security::Tls,
            POP_STARTTLS => Security::StartTls,
            _ => return Err(AddressError::NotPop3),
        };
        let (authority, query) = rest.split_once('?').unwrap_or((rest, ""));
        let pop = endpoint(authority.trim_end_matches('/'), security, 995, 110)
            .ok_or(AddressError::Invalid("POP3 server"))?;
        let mut smtp = None;
        let mut address = None;
        let mut leave = Leave::Forever;
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (name, value) = pair.split_once('=').unwrap_or((pair, ""));
            let value = percent_decode(value).ok_or(AddressError::Invalid("address"))?;
            match name {
                "smtp" => {
                    let (scheme, rest) = value
                        .split_once("://")
                        .ok_or(AddressError::Invalid("SMTP server"))?;
                    let security = match scheme.to_ascii_lowercase().as_str() {
                        SMTP_TLS => Security::Tls,
                        SMTP_STARTTLS => Security::StartTls,
                        _ => return Err(AddressError::Invalid("SMTP server")),
                    };
                    smtp = Some(
                        endpoint(rest.trim_end_matches('/'), security, 465, 587)
                            .ok_or(AddressError::Invalid("SMTP server"))?,
                    );
                }
                "address" => address = Some(value),
                "leave" => {
                    leave = match value.as_str() {
                        "forever" => Leave::Forever,
                        "no" => Leave::No,
                        days => Leave::Days(
                            days.parse()
                                .ok()
                                .filter(|d| (1..=3650).contains(d))
                                .ok_or(AddressError::Invalid("leave on server setting"))?,
                        ),
                    };
                }
                _ => {}
            }
        }
        let address = address
            .filter(|a| valid_address(a))
            .ok_or(AddressError::Invalid("email address"))?;
        Ok(Self {
            pop,
            smtp: smtp.ok_or(AddressError::Invalid("SMTP server"))?,
            address,
            leave,
        })
    }

    /// The URL to store.
    #[must_use]
    pub fn to_url(&self) -> String {
        let scheme = |s: Security, tls: &'static str, starttls: &'static str| match s {
            Security::Tls => tls,
            Security::StartTls => starttls,
        };
        let smtp = format!(
            "{}://{}:{}",
            scheme(self.smtp.security, SMTP_TLS, SMTP_STARTTLS),
            self.smtp.host,
            self.smtp.port
        );
        let leave = match self.leave {
            Leave::Forever => "forever".to_owned(),
            Leave::No => "no".to_owned(),
            Leave::Days(d) => d.to_string(),
        };
        format!(
            "{}://{}:{}/?smtp={}&address={}&leave={}",
            scheme(self.pop.security, POP_TLS, POP_STARTTLS),
            self.pop.host,
            self.pop.port,
            percent_encode(&smtp),
            percent_encode(&self.address),
            leave
        )
    }
}

/// A host with an optional port. Only ASCII host names and IP literals.
fn endpoint(
    authority: &str,
    security: Security,
    tls_port: u16,
    starttls_port: u16,
) -> Option<Endpoint> {
    let default = match security {
        Security::Tls => tls_port,
        Security::StartTls => starttls_port,
    };
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = match after.strip_prefix(':') {
            Some(p) => p.parse().ok()?,
            None if after.is_empty() => default,
            None => return None,
        };
        (format!("[{host}]"), port)
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) => (host.to_owned(), port.parse().ok()?),
            None => (authority.to_owned(), default),
        }
    };
    let host_ok = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-[]:".contains(&b));
    (host_ok && port != 0).then_some(Endpoint {
        host: host.to_ascii_lowercase(),
        port,
        security,
    })
}

fn valid_address(a: &str) -> bool {
    a.split_once('@')
        .is_some_and(|(l, d)| !l.is_empty() && !d.is_empty())
        && !a.contains(char::is_whitespace)
        && !a.contains(['<', '>'])
}

fn percent_encode(text: &str) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/".contains(&b) {
            out.push(char::from(b));
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

fn percent_decode(text: &str) -> Option<String> {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = text.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Pop3Address {
        Pop3Address {
            pop: Endpoint {
                host: "pop.example.test".into(),
                port: 995,
                security: Security::Tls,
            },
            smtp: Endpoint {
                host: "smtp.example.test".into(),
                port: 587,
                security: Security::StartTls,
            },
            address: "user+tag@example.test".into(),
            leave: Leave::Forever,
        }
    }

    #[test]
    fn round_trips() {
        let a = sample();
        let url = a.to_url();
        assert_eq!(
            url,
            "pop3s://pop.example.test:995/?smtp=submission://smtp.example.test:587&address=user%2Btag%40example.test&leave=forever"
        );
        assert!(Pop3Address::is_pop3(&url));
        assert_eq!(Pop3Address::parse(&url).unwrap(), a);
        for leave in [Leave::No, Leave::Days(30)] {
            let b = Pop3Address { leave, ..sample() };
            assert_eq!(Pop3Address::parse(&b.to_url()).unwrap(), b);
        }
    }

    #[test]
    fn defaults_follow_the_scheme() {
        let a = Pop3Address::parse(
            "pop3://POP.example.test?smtp=submissions://smtp.example.test&address=a%40example.test",
        )
        .unwrap();
        assert_eq!((a.pop.port, a.pop.security), (110, Security::StartTls));
        assert_eq!(a.pop.host, "pop.example.test");
        assert_eq!(a.leave, Leave::Forever);
    }

    #[test]
    fn bad_addresses_are_refused_without_echoing_them() {
        assert_eq!(
            Pop3Address::parse("imaps://imap.example.test/"),
            Err(AddressError::NotPop3)
        );
        assert!(!Pop3Address::is_pop3("imaps://imap.example.test"));
        let no_smtp = Pop3Address::parse("pop3s://pop.example.test/?address=a%40example.test");
        assert_eq!(no_smtp, Err(AddressError::Invalid("SMTP server")));
        let bad_leave = Pop3Address::parse(
            "pop3s://p.example.test/?smtp=submissions://s.example.test&address=a%40b&leave=0",
        );
        assert_eq!(
            bad_leave,
            Err(AddressError::Invalid("leave on server setting"))
        );
        let err = AddressError::Invalid("POP3 server").to_string();
        assert!(!err.contains("example"));
    }
}
