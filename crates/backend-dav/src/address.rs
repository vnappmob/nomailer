//! The stored server address of a DAV account (the account row's
//! `session_url`): `dav://<host>/?cal=…&card=…&address=…&via=…`, with the
//! calendar home and the address-book home found (either may be missing),
//! the user's address, and how the server was found. The scheme marks the
//! kind for the shell alone, as `ics` does for subscriptions.

use crate::url::{Url, decoded, encode_component};

/// How the server was found, for the account's Server tab.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// The SRV records of the address's domain (RFC 6764 section 3).
    Srv,
    /// `/.well-known/` on the address's domain (RFC 6764 section 5).
    WellKnown,
    /// `/.well-known/` on the mail account's server.
    MailHost,
    /// A server URL the user entered.
    Manual,
}

impl Via {
    /// The name in the stored address.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Srv => "srv",
            Self::WellKnown => "well-known",
            Self::MailHost => "mail-host",
            Self::Manual => "manual",
        }
    }

    /// Reads a name written by [`Self::as_str`].
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "srv" => Some(Self::Srv),
            "well-known" => Some(Self::WellKnown),
            "mail-host" => Some(Self::MailHost),
            "manual" => Some(Self::Manual),
            _ => None,
        }
    }
}

/// A DAV account's stored address.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DavAddress {
    /// The calendar home, when the server offers calendars.
    pub cal: Option<Url>,
    /// The address-book home, when the server offers contacts.
    pub card: Option<Url>,
    /// The user's address, from which the server was found.
    pub address: String,
    pub via: Via,
}

/// Whether a stored server address is a DAV account's.
#[must_use]
pub fn is_dav(session_url: &str) -> bool {
    session_url
        .get(..6)
        .is_some_and(|s| s.eq_ignore_ascii_case("dav://"))
}

impl DavAddress {
    /// The host shown for the account: the calendar home's, else the
    /// address book's.
    #[must_use]
    pub fn host(&self) -> &str {
        self.cal
            .as_ref()
            .or(self.card.as_ref())
            .map_or("", |u| u.hostname())
    }

    /// The address as the account row keeps it.
    #[must_use]
    pub fn session_url(&self) -> String {
        let mut query = Vec::new();
        if let Some(c) = &self.cal {
            query.push(format!("cal={}", encode_component(&c.as_string())));
        }
        if let Some(c) = &self.card {
            query.push(format!("card={}", encode_component(&c.as_string())));
        }
        query.push(format!("address={}", encode_component(&self.address)));
        query.push(format!("via={}", self.via.as_str()));
        format!("dav://{}/?{}", self.host(), query.join("&"))
    }

    /// Reads an address written by [`Self::session_url`]; `None` for
    /// anything else, or one without a home.
    #[must_use]
    pub fn parse(session_url: &str) -> Option<Self> {
        if !is_dav(session_url) {
            return None;
        }
        let (_, query) = session_url.split_once('?')?;
        let (mut cal, mut card, mut address, mut via) = (None, None, String::new(), Via::Manual);
        for pair in query.split('&') {
            let (k, v) = pair.split_once('=')?;
            let v = decoded(v);
            match k {
                "cal" => cal = Some(Url::parse(&v).ok()?),
                "card" => card = Some(Url::parse(&v).ok()?),
                "address" => address = v,
                "via" => via = Via::parse(&v).unwrap_or(Via::Manual),
                _ => {}
            }
        }
        (cal.is_some() || card.is_some()).then_some(Self {
            cal,
            card,
            address,
            via,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_round_trips() {
        let a = DavAddress {
            cal: Some(
                Url::parse("https://caldav.example.test/dav/cal/user%40example.test/").unwrap(),
            ),
            card: None,
            address: "user@example.test".into(),
            via: Via::Srv,
        };
        let s = a.session_url();
        assert!(
            s.starts_with("dav://caldav.example.test/?cal=https%3A%2F%2F"),
            "{s}"
        );
        assert!(is_dav(&s));
        assert!(!is_dav("ics://x"));
        assert_eq!(DavAddress::parse(&s), Some(a));
        assert_eq!(DavAddress::parse("dav://x/?address=a"), None);
    }
}
