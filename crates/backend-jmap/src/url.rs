//! The little URL handling the JMAP layer needs: origins, resolving the
//! session's relative URLs, URI templates and percent-encoding. A full URL
//! parser is not needed for this, and keeping it here avoids a dependency.

/// Scheme and authority of an absolute `http` or `https` URL, in lower case,
/// for example `https://mail.example.com:8443`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Origin {
    pub scheme: String,
    pub authority: String,
}

impl Origin {
    /// Parses the origin of an absolute URL. Returns `None` for other
    /// schemes, a missing host, or user information in the authority.
    #[must_use]
    pub fn of(url: &str) -> Option<Self> {
        let (scheme, rest) = url.split_once("://")?;
        let scheme = scheme.to_ascii_lowercase();
        if scheme != "http" && scheme != "https" {
            return None;
        }
        let end = rest.find(['/', '?', '#']).unwrap_or(rest.len());
        let authority = rest[..end].to_ascii_lowercase();
        if authority.is_empty() || authority.contains('@') {
            return None;
        }
        Some(Self { scheme, authority })
    }

    /// The host without port or IPv6 brackets.
    #[must_use]
    pub fn host(&self) -> &str {
        let a = self.authority.as_str();
        if let Some(rest) = a.strip_prefix('[') {
            return rest.split(']').next().unwrap_or(rest);
        }
        a.split(':').next().unwrap_or(a)
    }

    /// True for `localhost` and loopback addresses.
    #[must_use]
    pub fn is_loopback(&self) -> bool {
        let host = self.host();
        if host == "localhost" || host == "::1" {
            return true;
        }
        let octets: Vec<_> = host.split('.').map(str::parse::<u8>).collect();
        octets.len() == 4 && octets.iter().all(Result::is_ok) && octets[0] == Ok(127)
    }

    #[must_use]
    pub fn as_prefix(&self) -> String {
        format!("{}://{}", self.scheme, self.authority)
    }
}

/// Resolves a URL from the session document against the session URL.
/// Handles absolute URLs, absolute paths and relative paths, which is what
/// servers send in practice.
#[must_use]
pub fn resolve(base: &str, reference: &str) -> Option<String> {
    if Origin::of(reference).is_some() {
        return Some(reference.to_owned());
    }
    let origin = Origin::of(base)?;
    if reference.starts_with("//") {
        return Some(format!("{}:{reference}", origin.scheme));
    }
    if reference.starts_with('/') {
        return Some(format!("{}{reference}", origin.as_prefix()));
    }
    // Relative path: replace everything after the base's last slash.
    let after_scheme = base.split_once("://")?.1;
    let path_start = after_scheme
        .find('/')
        .map_or(base.len(), |i| base.len() - after_scheme.len() + i);
    let path = base[path_start..]
        .split(['?', '#'])
        .next()
        .unwrap_or_default();
    let dir = path.rfind('/').map_or("/", |i| &path[..=i]);
    Some(format!("{}{dir}{reference}", origin.as_prefix()))
}

/// Percent-encodes everything except unreserved characters (RFC 3986
/// section 2.3), for values put into a URI template.
#[must_use]
pub fn encode_component(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// Expands a level-1 URI template (RFC 6570) with the given variables.
#[must_use]
pub fn expand(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_owned();
    for (name, value) in vars {
        out = out.replace(&format!("{{{name}}}"), &encode_component(value));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn origins() {
        let o = Origin::of("HTTPS://Mail.Example.com:8443/jmap/session").unwrap();
        assert_eq!(o.as_prefix(), "https://mail.example.com:8443");
        assert_eq!(o.host(), "mail.example.com");
        assert!(!o.is_loopback());
        assert!(Origin::of("http://127.0.0.1:18080").unwrap().is_loopback());
        assert!(Origin::of("http://[::1]:80/").unwrap().is_loopback());
        assert!(Origin::of("http://localhost/").unwrap().is_loopback());
        assert!(!Origin::of("http://127.example.com/").unwrap().is_loopback());
        assert_eq!(Origin::of("ftp://example.com/"), None);
        assert_eq!(Origin::of("https://user@example.com/"), None);
        assert_eq!(Origin::of("/jmap/"), None);
    }

    #[test]
    fn resolving() {
        let base = "http://127.0.0.1:18080/jmap/session";
        assert_eq!(
            resolve(base, "/jmap/").unwrap(),
            "http://127.0.0.1:18080/jmap/"
        );
        assert_eq!(
            resolve(base, "ws/x").unwrap(),
            "http://127.0.0.1:18080/jmap/ws/x"
        );
        assert_eq!(
            resolve(base, "https://other.example.com/api").unwrap(),
            "https://other.example.com/api"
        );
        assert_eq!(
            resolve("http://h.example.com", "x").unwrap(),
            "http://h.example.com/x"
        );
    }

    #[test]
    fn templates() {
        assert_eq!(
            expand(
                "/d/{accountId}/{blobId}/{name}?accept={type}",
                &[
                    ("accountId", "c"),
                    ("blobId", "b 1"),
                    ("name", "m.eml"),
                    ("type", "message/rfc822")
                ]
            ),
            "/d/c/b%201/m.eml?accept=message%2Frfc822"
        );
    }
}
