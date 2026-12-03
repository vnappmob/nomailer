//! The few URL operations DAV needs: reading an `https:` URL, resolving an
//! `href` or a `Location` against it, and the host rule of D83 step 5.

/// An absolute `https:` URL: host (with a port other than 443) and path
/// (with any query).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Url {
    host: String,
    path: String,
}

/// Why a text is not a URL this backend uses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UrlError {
    /// `http:` or another scheme.
    NotSecure,
    /// Not an absolute URL.
    Invalid,
}

impl Url {
    /// Reads `https://host[:port]/path`.
    ///
    /// # Errors
    ///
    /// [`UrlError::NotSecure`] for `http:`, [`UrlError::Invalid`] for
    /// anything else that is not an `https:` URL with a host.
    pub fn parse(text: &str) -> Result<Self, UrlError> {
        let text = text.trim();
        let lower = text.to_ascii_lowercase();
        let rest = if lower.starts_with("https://") {
            &text[8..]
        } else if lower.starts_with("http://") {
            return Err(UrlError::NotSecure);
        } else {
            return Err(UrlError::Invalid);
        };
        let rest = rest.split('#').next().unwrap_or(rest);
        let (authority, path) = match rest.find(['/', '?']) {
            Some(i) => (&rest[..i], &rest[i..]),
            None => (rest, "/"),
        };
        if authority.is_empty()
            || authority.contains('@')
            || authority
                .chars()
                .any(|c| c.is_whitespace() || c.is_control())
        {
            return Err(UrlError::Invalid);
        }
        let host = authority.to_ascii_lowercase();
        let host = host.strip_suffix(":443").unwrap_or(&host).to_owned();
        let path = if path.starts_with('/') {
            path.to_owned()
        } else {
            format!("/{path}")
        };
        Ok(Self { host, path })
    }

    /// The host, with a port when it is not 443.
    #[must_use]
    pub fn host(&self) -> &str {
        &self.host
    }

    /// The host without a port.
    #[must_use]
    pub fn hostname(&self) -> &str {
        match self.host.rsplit_once(':') {
            Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
            _ => &self.host,
        }
    }

    /// The path, with any query.
    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The URL as text.
    #[must_use]
    pub fn as_string(&self) -> String {
        format!("https://{}{}", self.host, self.path)
    }

    /// Resolves an `href` or a `Location`: an absolute URL, an absolute
    /// path on this host, or a path relative to this URL's directory.
    ///
    /// # Errors
    ///
    /// As [`Url::parse`] for an absolute URL.
    pub fn join(&self, href: &str) -> Result<Self, UrlError> {
        let href = href.trim();
        let lower = href.to_ascii_lowercase();
        if lower.starts_with("https://") || lower.starts_with("http://") {
            return Self::parse(href);
        }
        if href.contains("://") {
            return Err(UrlError::Invalid);
        }
        if let Some(rest) = href.strip_prefix("//") {
            return Self::parse(&format!("https://{rest}"));
        }
        let path = if href.starts_with('/') {
            href.to_owned()
        } else {
            let base = self.path.split('?').next().unwrap_or("/");
            let dir = &base[..=base.rfind('/').unwrap_or(0)];
            format!("{dir}{href}")
        };
        Ok(Self {
            host: self.host.clone(),
            path,
        })
    }
}

/// Second-level labels under which country domains register names
/// (`com.au`, `co.uk`, `com.vn`). Without a public-suffix list, a parent
/// such as `com.au` would otherwise let credentials reach any site
/// registered under it.
const SECOND_LEVEL: &[&str] = &[
    "ac", "co", "com", "edu", "gov", "govt", "ltd", "ne", "net", "nom", "or", "org", "plc",
];

/// The parent domain of a host: the host without its first label, when
/// that still has a dot (`caldav.icloud.com` gives `icloud.com`), and is
/// not a country's second level such as `com.au`.
fn parent(hostname: &str) -> Option<&str> {
    let (_, rest) = hostname.split_once('.')?;
    let (first, tld) = rest.split_once('.')?;
    let public = !tld.contains('.') && tld.len() == 2 && SECOND_LEVEL.contains(&first);
    (!public).then_some(rest)
}

/// Whether credentials confirmed for `context` may go to `other` (D83 step
/// 5): the same host, or a host under the context host's parent domain.
#[must_use]
pub fn host_allowed(context: &Url, other: &Url) -> bool {
    if context.host() == other.host() {
        return true;
    }
    let (c, o) = (context.hostname(), other.hostname());
    if c == o {
        return true;
    }
    parent(c).is_some_and(|p| o == p || o.ends_with(&format!(".{p}")))
}

fn hex_pair(a: u8, b: u8) -> Option<u8> {
    let d = |c: u8| char::from(c).to_digit(16);
    u8::try_from(d(a)? * 16 + d(b)?).ok()
}

/// Percent-decodes a path for comparison; invalid escapes stay as they are.
#[must_use]
pub fn decoded(path: &str) -> String {
    let bytes = path.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Some(b) = hex_pair(bytes[i + 1], bytes[i + 2])
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Whether two paths name the same resource: percent-decoded, a trailing
/// `/` ignored.
#[must_use]
pub fn same_path(a: &str, b: &str) -> bool {
    let norm = |p: &str| decoded(p).trim_end_matches('/').to_owned();
    norm(a) == norm(b)
}

/// Percent-encodes everything but unreserved characters, for a query value.
#[must_use]
pub fn encode_component(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn urls_are_read_and_joined() {
        let u = Url::parse("HTTPS://Dav.Example.Test:443/dav/cal/").unwrap();
        assert_eq!(u.host(), "dav.example.test");
        assert_eq!(u.as_string(), "https://dav.example.test/dav/cal/");
        assert_eq!(Url::parse("http://x.test/"), Err(UrlError::NotSecure));
        assert_eq!(Url::parse("ftp://x.test/"), Err(UrlError::Invalid));
        assert_eq!(Url::parse("https://u@x.test/"), Err(UrlError::Invalid));
        assert_eq!(
            u.join("/dav/pal/a%40b/").unwrap().as_string(),
            "https://dav.example.test/dav/pal/a%40b/"
        );
        assert_eq!(u.join("default/").unwrap().path(), "/dav/cal/default/");
        assert_eq!(
            u.join("https://p01.example.test/x").unwrap().host(),
            "p01.example.test"
        );
        assert_eq!(
            u.join("http://p01.example.test/x"),
            Err(UrlError::NotSecure)
        );
        let port = Url::parse("https://dav.example.test:8443").unwrap();
        assert_eq!(port.path(), "/");
        assert_eq!(port.hostname(), "dav.example.test");
    }

    #[test]
    fn credentials_stay_within_the_parent_domain() {
        let ctx = Url::parse("https://caldav.icloud.example.test/").unwrap();
        let ok = |h: &str| host_allowed(&ctx, &Url::parse(&format!("https://{h}/")).unwrap());
        assert!(ok("caldav.icloud.example.test"));
        assert!(ok("p42-caldav.icloud.example.test"));
        assert!(ok("icloud.example.test"));
        assert!(!ok("evil.example.test"));
        assert!(!ok("icloud.example.test.evil.test"));
        // A two-label context host allows only itself.
        let short = Url::parse("https://example.test/").unwrap();
        assert!(!host_allowed(
            &short,
            &Url::parse("https://other.test/").unwrap()
        ));
        assert!(!host_allowed(
            &short,
            &Url::parse("https://a.example.test/").unwrap()
        ));
        // A country's second level is not a parent domain.
        for (ctx, other) in [
            ("https://dav.com.au/", "https://evil.com.au/"),
            ("https://dav.co.uk/", "https://evil.co.uk/"),
        ] {
            let ctx = Url::parse(ctx).unwrap();
            assert!(!host_allowed(&ctx, &Url::parse(other).unwrap()));
        }
        let au = Url::parse("https://dav.example.com.au/").unwrap();
        assert!(host_allowed(
            &au,
            &Url::parse("https://p1.example.com.au/").unwrap()
        ));
    }

    #[test]
    fn decoding_does_not_panic_inside_a_multibyte_character() {
        assert_eq!(decoded("/a/%a\u{20ac}"), "/a/%a\u{20ac}");
        assert_eq!(decoded("/a/%\u{e9}x"), "/a/%\u{e9}x");
        assert!(!same_path("/a/%a\u{20ac}", "/a/b"));
    }

    #[test]
    fn paths_compare_decoded() {
        assert!(same_path("/dav/cal/a%40b/", "/dav/cal/a@b"));
        assert!(!same_path("/dav/cal/a/", "/dav/cal/b/"));
        assert_eq!(encode_component("a@b c/"), "a%40b%20c%2F");
    }
}
