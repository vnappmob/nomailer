//! The server address stored for an IMAP account: one URL that names the
//! IMAP server, the submission server and the sending address, for example
//! `imaps://imap.example.test:993/?smtp=submissions://smtp.example.test:465&address=user%40example.test`.
//! See "Account settings" under "P5: IMAP account (early, D33)" in the
//! architecture document.

use std::fmt;

use crate::{Endpoint, Security};

/// The servers and address of an IMAP account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountAddress {
    pub imap: Endpoint,
    pub smtp: Endpoint,
    /// The address mail is sent from.
    pub address: String,
}

/// Why an address could not be read. The value itself is not repeated:
/// it contains host names and an email address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AddressError {
    /// Not an `imap:` or `imaps:` URL.
    NotImap,
    /// A part is missing or malformed; names which.
    Invalid(&'static str),
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotImap => f.write_str("not an IMAP server address"),
            Self::Invalid(what) => write!(f, "the {what} is missing or not valid"),
        }
    }
}

impl std::error::Error for AddressError {}

const IMAP_TLS: &str = "imaps";
const IMAP_STARTTLS: &str = "imap";
const SMTP_TLS: &str = "submissions";
const SMTP_STARTTLS: &str = "submission";

impl AccountAddress {
    /// True when `url` names an IMAP account, so the shell picks this
    /// backend when it connects.
    #[must_use]
    pub fn is_imap(url: &str) -> bool {
        let lower = url.trim().to_ascii_lowercase();
        lower.starts_with("imaps://") || lower.starts_with("imap://")
    }

    /// Reads an account address.
    ///
    /// # Errors
    ///
    /// Fails if it is not an IMAP URL or a part is missing or malformed.
    pub fn parse(url: &str) -> Result<Self, AddressError> {
        let url = url.trim();
        let (scheme, rest) = url.split_once("://").ok_or(AddressError::NotImap)?;
        let security = match scheme.to_ascii_lowercase().as_str() {
            IMAP_TLS => Security::Tls,
            IMAP_STARTTLS => Security::StartTls,
            _ => return Err(AddressError::NotImap),
        };
        let (authority, query) = match rest.split_once('?') {
            Some((a, q)) => (a, q),
            None => (rest, ""),
        };
        let imap = endpoint(authority.trim_end_matches('/'), security, 993, 143)
            .ok_or(AddressError::Invalid("IMAP server"))?;
        let mut smtp = None;
        let mut address = None;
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
                _ => {}
            }
        }
        let address = address
            .filter(|a| valid_address(a))
            .ok_or(AddressError::Invalid("email address"))?;
        Ok(Self {
            imap,
            smtp: smtp.ok_or(AddressError::Invalid("SMTP server"))?,
            address,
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
        format!(
            "{}://{}:{}/?smtp={}&address={}",
            scheme(self.imap.security, IMAP_TLS, IMAP_STARTTLS),
            self.imap.host,
            self.imap.port,
            percent_encode(&smtp),
            percent_encode(&self.address)
        )
    }
}

/// A host with an optional port. Only ASCII host names and IP literals.
impl AccountAddress {
    /// The stored address of an account that signs in with OAuth (card
    /// ux-62, D84): [`Self::to_url`] with `auth=oauth`, so the account keeps
    /// its method even if the profile table changes.
    #[must_use]
    pub fn to_oauth_url(&self) -> String {
        format!("{}&auth=oauth", self.to_url())
    }

    /// Whether a stored IMAP address says the account signs in with OAuth.
    #[must_use]
    pub fn signs_in_with_oauth(url: &str) -> bool {
        Self::is_imap(url)
            && url
                .split_once('?')
                .is_some_and(|(_, q)| q.split('&').any(|p| p == "auth=oauth"))
    }
}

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
    let mut out = String::new();
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~:/".contains(&b) {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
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

    #[test]
    fn the_oauth_marker_survives_parsing() {
        let a = AccountAddress::parse(
            "imaps://outlook.office365.com:993/?smtp=submission://smtp.office365.com:587&address=u%40example.test",
        )
        .unwrap();
        let url = a.to_oauth_url();
        assert!(url.ends_with("&auth=oauth"));
        assert!(AccountAddress::signs_in_with_oauth(&url));
        assert_eq!(AccountAddress::parse(&url).unwrap(), a);
        assert!(!AccountAddress::signs_in_with_oauth(&a.to_url()));
        assert!(!AccountAddress::signs_in_with_oauth(
            "pop3s://x/?auth=oauth"
        ));
        assert!(!AccountAddress::signs_in_with_oauth(
            "imaps://x/?address=auth%3Doauth"
        ));
    }

    #[test]
    fn round_trips() {
        let a = AccountAddress {
            imap: Endpoint {
                host: "imap.example.test".into(),
                port: 993,
                security: Security::Tls,
            },
            smtp: Endpoint {
                host: "smtp.example.test".into(),
                port: 587,
                security: Security::StartTls,
            },
            address: "user+tag@example.test".into(),
        };
        let url = a.to_url();
        assert_eq!(
            url,
            "imaps://imap.example.test:993/?smtp=submission://smtp.example.test:587&address=user%2Btag%40example.test"
        );
        assert!(AccountAddress::is_imap(&url));
        assert_eq!(AccountAddress::parse(&url).unwrap(), a);
    }

    #[test]
    fn default_ports_follow_the_scheme() {
        let a = AccountAddress::parse(
            "imap://IMAP.example.test?smtp=submissions://smtp.example.test&address=a%40example.test",
        )
        .unwrap();
        assert_eq!((a.imap.port, a.imap.security), (143, Security::StartTls));
        assert_eq!(a.imap.host, "imap.example.test");
        assert_eq!((a.smtp.port, a.smtp.security), (465, Security::Tls));
    }

    #[test]
    fn bad_addresses_are_refused_without_echoing_them() {
        assert_eq!(
            AccountAddress::parse("https://mail.example.test/.well-known/jmap"),
            Err(AddressError::NotImap)
        );
        assert!(!AccountAddress::is_imap("https://mail.example.test"));
        let no_smtp = AccountAddress::parse("imaps://imap.example.test/?address=a%40example.test");
        assert_eq!(no_smtp, Err(AddressError::Invalid("SMTP server")));
        let no_from =
            AccountAddress::parse("imaps://imap.example.test/?smtp=submissions://s.example.test");
        assert_eq!(no_from, Err(AddressError::Invalid("email address")));
        let bad_port = AccountAddress::parse(
            "imaps://imap.example.test:0/?smtp=submissions://s.example.test&address=a%40b",
        );
        assert_eq!(bad_port, Err(AddressError::Invalid("IMAP server")));
        let plain_smtp = AccountAddress::parse(
            "imaps://i.example.test/?smtp=smtp://s.example.test&address=a%40b",
        );
        assert_eq!(plain_smtp, Err(AddressError::Invalid("SMTP server")));
        let err = AddressError::Invalid("IMAP server").to_string();
        assert!(!err.contains("example"));
    }

    #[test]
    fn ip_literals_are_accepted() {
        let a = AccountAddress::parse(
            "imaps://[::1]:1993/?smtp=submissions://127.0.0.1:1465&address=a%40example.test",
        )
        .unwrap();
        assert_eq!(a.imap.host, "[::1]");
        assert_eq!(a.imap.port, 1993);
        assert_eq!(a.smtp.host, "127.0.0.1");
    }
}
