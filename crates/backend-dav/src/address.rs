//! The stored server address of a DAV account (the account row's
//! `session_url`): `dav://<host>/?cal=…&card=…&address=…&via=…`, with the
//! calendar home and the address-book home found (either may be missing),
//! the user's address, how the server was found, and whether the server
//! sends scheduling messages (`sched`, slice 4: the schedule outbox when
//! it does, `none` when it does not, absent when not checked yet), and
//! whether the server lets the user create calendars and address books
//! (`mkcal`, `mkcard`: `1` or `0`, absent when not checked yet; card
//! ux-80). The
//! scheme marks the kind for the shell alone, as `ics` does for
//! subscriptions.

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

/// Whether the calendar server sends scheduling messages (RFC 6638): its
/// calendar home's `DAV` header names `calendar-auto-schedule` and the
/// principal has a `schedule-outbox-URL` (D83, "Scheduling").
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Scheduling {
    /// Not checked yet (an account added before slice 4): checked by the
    /// next calendar sync.
    #[default]
    Unknown,
    /// The server sends none: invitations go out as iMIP mail.
    None,
    /// The server sends them; the principal's schedule outbox.
    Server(Url),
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
    pub scheduling: Scheduling,
    /// The server lets the user create calendars (`MKCALENDAR`, RFC 4791
    /// section 5.3.1); `None` when not checked yet (card ux-80).
    pub create_cal: Option<bool>,
    /// The server lets the user create address books (extended `MKCOL`,
    /// RFC 5689); `None` when not checked yet (card ux-80).
    pub create_card: Option<bool>,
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
        match &self.scheduling {
            Scheduling::Unknown => {}
            Scheduling::None => query.push("sched=none".into()),
            Scheduling::Server(u) => {
                query.push(format!("sched={}", encode_component(&u.as_string())));
            }
        }
        for (key, value) in [("mkcal", self.create_cal), ("mkcard", self.create_card)] {
            if let Some(v) = value {
                query.push(format!("{key}={}", u8::from(v)));
            }
        }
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
        let mut scheduling = Scheduling::Unknown;
        let (mut create_cal, mut create_card) = (None, None);
        for pair in query.split('&') {
            let (k, v) = pair.split_once('=')?;
            let v = decoded(v);
            match k {
                "cal" => cal = Some(Url::parse(&v).ok()?),
                "card" => card = Some(Url::parse(&v).ok()?),
                "address" => address = v,
                "via" => via = Via::parse(&v).unwrap_or(Via::Manual),
                "sched" if v == "none" => scheduling = Scheduling::None,
                // An outbox that cannot be read counts as not checked.
                "sched" => {
                    scheduling = Url::parse(&v).map_or(Scheduling::Unknown, Scheduling::Server);
                }
                "mkcal" => create_cal = Some(v == "1"),
                "mkcard" => create_card = Some(v == "1"),
                _ => {}
            }
        }
        (cal.is_some() || card.is_some()).then_some(Self {
            cal,
            card,
            address,
            via,
            scheduling,
            create_cal,
            create_card,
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
            scheduling: Scheduling::Unknown,
            create_cal: None,
            create_card: None,
        };
        let s = a.session_url();
        assert!(
            s.starts_with("dav://caldav.example.test/?cal=https%3A%2F%2F"),
            "{s}"
        );
        assert!(is_dav(&s));
        assert!(!is_dav("ics://x"));
        assert_eq!(DavAddress::parse(&s), Some(a.clone()));
        assert_eq!(DavAddress::parse("dav://x/?address=a"), None);
        for scheduling in [
            Scheduling::None,
            Scheduling::Server(
                Url::parse("https://caldav.example.test/dav/itip/u/outbox/").unwrap(),
            ),
        ] {
            let b = DavAddress {
                scheduling,
                ..a.clone()
            };
            assert_eq!(DavAddress::parse(&b.session_url()), Some(b));
        }
        let c = DavAddress {
            create_cal: Some(true),
            create_card: Some(false),
            ..a.clone()
        };
        let s = c.session_url();
        assert!(s.ends_with("&mkcal=1&mkcard=0"), "{s}");
        assert_eq!(DavAddress::parse(&s), Some(c));
    }
}
