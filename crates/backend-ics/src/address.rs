//! The address of a subscription and the account's stored server address.
//!
//! The full address is a credential (published addresses often carry a
//! token in the path or query), so it lives only in the OS secret store; the
//! account row keeps `ics://<host>`, which marks the kind and names the host
//! without the path or query. See "Calendar subscriptions (card l-01, D59)"
//! in the architecture document.

use std::fmt;

/// The scheme of the account's stored server address.
pub const SCHEME: &str = "ics://";

/// Why an address cannot be subscribed to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AddressError {
    /// `http:`: the address is a credential and would travel in the clear.
    NotSecure,
    /// Not an `https:` or `webcal:` address with a host.
    Invalid,
}

impl AddressError {
    /// What the user reads.
    #[must_use]
    pub fn message(self) -> &'static str {
        match self {
            Self::NotSecure => "This address is not secure. Use an https address.",
            Self::Invalid => {
                "This is not a calendar address. Enter an address that starts with https:// or webcal://."
            }
        }
    }
}

impl fmt::Display for AddressError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

/// A subscription address, as fetched: always `https:`.
///
/// `Debug` shows the host only; the rest of the address is a secret.
#[derive(Clone, PartialEq, Eq)]
pub struct Address {
    url: String,
    host: String,
}

impl fmt::Debug for Address {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Address")
            .field("host", &self.host)
            .finish_non_exhaustive()
    }
}

impl Address {
    /// Reads an address the user typed or the secret store kept:
    /// `webcal://` and `webcals://` become `https://`, `https://` is used as
    /// given, `http://` is refused.
    ///
    /// # Errors
    ///
    /// [`AddressError::NotSecure`] for `http:`, [`AddressError::Invalid`]
    /// for anything that is not an address with a host.
    pub fn parse(input: &str) -> Result<Self, AddressError> {
        let input = input.trim();
        let (scheme, rest) = input.split_once("://").ok_or(AddressError::Invalid)?;
        match scheme.to_ascii_lowercase().as_str() {
            "https" | "webcal" | "webcals" => {}
            "http" => return Err(AddressError::NotSecure),
            _ => return Err(AddressError::Invalid),
        }
        if rest.chars().any(|c| c.is_whitespace() || c.is_control()) {
            return Err(AddressError::Invalid);
        }
        let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
        // User information in the address would be sent as part of it; a
        // published calendar does not need it.
        if authority.contains('@') {
            return Err(AddressError::Invalid);
        }
        let host = host_of(authority).ok_or(AddressError::Invalid)?;
        let tail = &rest[authority.len()..];
        let tail = tail.split('#').next().unwrap_or_default();
        let path = if tail.is_empty() { "/" } else { tail };
        let path = if path.starts_with('?') {
            format!("/{path}")
        } else {
            path.to_owned()
        };
        Ok(Self {
            url: format!("https://{}{path}", authority.to_ascii_lowercase()),
            host,
        })
    }

    /// The address to fetch.
    #[must_use]
    pub fn url(&self) -> &str {
        &self.url
    }

    /// The host, without port, in lower case.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The account's stored server address: the kind and the host only.
    #[must_use]
    pub fn session_url(&self) -> String {
        format!("{SCHEME}{}", self.host)
    }

    /// Resolves a redirect's `Location` against this address. Only `https:`
    /// targets are followed.
    ///
    /// # Errors
    ///
    /// [`AddressError::NotSecure`] for a target that is not `https:`,
    /// [`AddressError::Invalid`] for one that cannot be read.
    pub fn redirect(&self, location: &str) -> Result<Self, AddressError> {
        let location = location.trim();
        // Absolute only when it starts with a scheme: `/go?u=https://x` is
        // a path.
        let scheme = location.split_once("://").map(|(s, _)| s).filter(|s| {
            s.chars().next().is_some_and(|c| c.is_ascii_alphabetic())
                && s.chars()
                    .all(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.'))
        });
        if let Some(scheme) = scheme {
            return if scheme.eq_ignore_ascii_case("https") {
                Self::parse(location)
            } else if scheme.eq_ignore_ascii_case("http") {
                Err(AddressError::NotSecure)
            } else {
                Err(AddressError::Invalid)
            };
        }
        let after_scheme = &self.url["https://".len()..];
        let origin_end = after_scheme.find(['/', '?']).unwrap_or(after_scheme.len());
        let origin = &self.url[..("https://".len() + origin_end)];
        let path_and_query = &after_scheme[origin_end..];
        let path = path_and_query.split('?').next().unwrap_or_default();
        if location.is_empty() || location.starts_with('#') {
            return Ok(self.clone());
        }
        if location.starts_with('?') {
            return Self::parse(&format!("{origin}{path}{location}"));
        }
        if let Some(rest) = location.strip_prefix("//") {
            return Self::parse(&format!("https://{rest}"));
        }
        if location.starts_with('/') {
            return Self::parse(&format!("{origin}{location}"));
        }
        let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
        Self::parse(&format!("{origin}{dir}{location}"))
    }
}

/// True for an account's stored server address of this kind.
#[must_use]
pub fn is_subscription(session_url: &str) -> bool {
    session_url
        .get(..SCHEME.len())
        .is_some_and(|s| s.eq_ignore_ascii_case(SCHEME))
}

/// The host of `user@host:port`-free authority, lower case, or `None`.
fn host_of(authority: &str) -> Option<String> {
    let host = if let Some(rest) = authority.strip_prefix('[') {
        // An IPv6 literal, then nothing or a port.
        let end = rest.find(']')?;
        let after = &rest[end + 1..];
        if !after.is_empty()
            && after
                .strip_prefix(':')
                .is_none_or(|p| p.is_empty() || !p.chars().all(|c| c.is_ascii_digit()))
        {
            return None;
        }
        &authority[..end + 2]
    } else {
        let host = authority.split(':').next()?;
        if let Some(port) = authority.split_once(':').map(|(_, p)| p)
            && (port.is_empty() || !port.chars().all(|c| c.is_ascii_digit()))
        {
            return None;
        }
        host
    };
    let ok = !host.is_empty()
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | '[' | ']' | ':'));
    ok.then(|| host.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn webcal_becomes_https_and_https_is_kept() {
        let a = Address::parse(" webcal://Cal.Example.test/pub/abc.ics?token=s3cret ").unwrap();
        assert_eq!(a.url(), "https://cal.example.test/pub/abc.ics?token=s3cret");
        assert_eq!(a.host(), "cal.example.test");
        assert_eq!(a.session_url(), "ics://cal.example.test");
        let b = Address::parse("https://cal.example.test:8443/x.ics#frag").unwrap();
        assert_eq!(b.url(), "https://cal.example.test:8443/x.ics");
        assert_eq!(b.host(), "cal.example.test");
        assert_eq!(
            Address::parse("https://[::1]:8443/a.ics").unwrap().host(),
            "[::1]"
        );
        let c = Address::parse("WEBCALS://cal.example.test").unwrap();
        assert_eq!(c.url(), "https://cal.example.test/");
        let d = Address::parse("https://cal.example.test?x=1").unwrap();
        assert_eq!(d.url(), "https://cal.example.test/?x=1");
    }

    #[test]
    fn http_and_other_addresses_are_refused() {
        assert_eq!(
            Address::parse("http://cal.example.test/a.ics"),
            Err(AddressError::NotSecure)
        );
        assert_eq!(
            Address::parse("HTTP://cal.example.test/a.ics"),
            Err(AddressError::NotSecure)
        );
        for bad in [
            "",
            "cal.example.test/a.ics",
            "ftp://cal.example.test/a.ics",
            "https://",
            "https:///a.ics",
            "https://user:pw@cal.example.test/a.ics",
            "https://cal.example.test/a b.ics",
            "https://cal.example.test:port/a.ics",
            "https://[::1]junk/a.ics",
            "file:///etc/passwd",
        ] {
            assert_eq!(Address::parse(bad), Err(AddressError::Invalid), "{bad}");
        }
    }

    #[test]
    fn debug_shows_the_host_only() {
        let a = Address::parse("https://cal.example.test/secret-token/basic.ics").unwrap();
        let shown = format!("{a:?}");
        assert!(shown.contains("cal.example.test"));
        assert!(!shown.contains("secret-token"));
    }

    #[test]
    fn redirects_resolve_and_stay_on_https() {
        let a = Address::parse("https://cal.example.test/a/b.ics?t=1").unwrap();
        assert_eq!(
            a.redirect("https://other.example.test/c.ics")
                .unwrap()
                .url(),
            "https://other.example.test/c.ics"
        );
        assert_eq!(
            a.redirect("/d.ics").unwrap().url(),
            "https://cal.example.test/d.ics"
        );
        assert_eq!(
            a.redirect("e.ics").unwrap().url(),
            "https://cal.example.test/a/e.ics"
        );
        assert_eq!(
            a.redirect("//cdn.example.test/f.ics").unwrap().url(),
            "https://cdn.example.test/f.ics"
        );
        assert_eq!(
            a.redirect("http://cal.example.test/a/b.ics"),
            Err(AddressError::NotSecure)
        );
        assert_eq!(
            a.redirect("webcal://cal.example.test/a/b.ics"),
            Err(AddressError::Invalid)
        );
        // A relative location that carries an address in its query.
        assert_eq!(
            a.redirect("/go?u=https://other.example.test/x")
                .unwrap()
                .url(),
            "https://cal.example.test/go?u=https://other.example.test/x"
        );
        assert_eq!(
            a.redirect("?t=2").unwrap().url(),
            "https://cal.example.test/a/b.ics?t=2"
        );
        assert_eq!(a.redirect("#top").unwrap().url(), a.url());
    }

    #[test]
    fn the_kind_is_read_from_the_stored_address() {
        assert!(is_subscription("ics://cal.example.test"));
        assert!(is_subscription("ICS://cal.example.test"));
        assert!(!is_subscription("https://mail.example.test/jmap"));
        assert!(!is_subscription("imap://x"));
    }
}
