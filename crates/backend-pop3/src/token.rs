//! The sync state of a POP3 account: the set of UIDLs already seen on the
//! server, each with the day it was first seen. See "Download" under "P6:
//! POP3 account (early, D34)" in the architecture document.
//!
//! Format: `pop3:1:` and then `<day>:<uidl>` entries separated by spaces.
//! UIDLs are printable ASCII without spaces (RFC 1939), so the format needs
//! no quoting.

use nomailer_core::backend::mail::{MailError, SyncToken};

const PREFIX: &str = "pop3:1:";

/// The UIDLs seen so far, in the order they were first seen.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Seen {
    entries: Vec<(i64, String)>,
}

impl Seen {
    /// Reads a token issued by this backend.
    pub(crate) fn parse(token: &SyncToken) -> Result<Self, MailError> {
        let rest = token.0.strip_prefix(PREFIX).ok_or_else(|| {
            MailError::InvalidReference("a sync state from another backend".into())
        })?;
        let mut entries = Vec::new();
        for entry in rest.split(' ').filter(|e| !e.is_empty()) {
            let (day, uidl) = entry
                .split_once(':')
                .ok_or_else(|| MailError::InvalidReference("an unreadable sync state".into()))?;
            let day = day
                .parse()
                .map_err(|_| MailError::InvalidReference("an unreadable sync state".into()))?;
            entries.push((day, uidl.to_owned()));
        }
        Ok(Self { entries })
    }

    pub(crate) fn token(&self) -> SyncToken {
        let mut text = String::from(PREFIX);
        for (i, (day, uidl)) in self.entries.iter().enumerate() {
            if i > 0 {
                text.push(' ');
            }
            text.push_str(&format!("{day}:{uidl}"));
        }
        SyncToken(text)
    }

    #[cfg(test)]
    pub(crate) fn contains(&self, uidl: &str) -> bool {
        self.entries.iter().any(|(_, u)| u == uidl)
    }

    /// The seen entries that are still on the server, then the UIDLs on the
    /// server that were not seen, first seen on `today`. Returns the new set
    /// and the new UIDLs.
    pub(crate) fn advance(&self, on_server: &[String], today: i64) -> (Self, Vec<String>) {
        let present: std::collections::HashSet<&str> =
            on_server.iter().map(String::as_str).collect();
        let mut entries: Vec<(i64, String)> = self
            .entries
            .iter()
            .filter(|(_, u)| present.contains(u.as_str()))
            .cloned()
            .collect();
        let known: std::collections::HashSet<&str> =
            self.entries.iter().map(|(_, u)| u.as_str()).collect();
        let created: Vec<String> = on_server
            .iter()
            .filter(|u| !known.contains(u.as_str()))
            .cloned()
            .collect();
        entries.extend(created.iter().map(|u| (today, u.clone())));
        (Self { entries }, created)
    }

    /// The UIDLs first seen at least `days` days before `today`.
    pub(crate) fn older_than(&self, days: u32, today: i64) -> Vec<String> {
        self.entries
            .iter()
            .filter(|(day, _)| today - day >= i64::from(days))
            .map(|(_, u)| u.clone())
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn uidls(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn round_trips() {
        let (seen, created) = Seen::default().advance(&uidls(&["a1", "b/2"]), 20_000);
        assert_eq!(created, ["a1", "b/2"]);
        let token = seen.token();
        assert_eq!(token.0, "pop3:1:20000:a1 20000:b/2");
        assert_eq!(Seen::parse(&token).unwrap(), seen);
        assert_eq!(
            Seen::parse(&Seen::default().token()).unwrap(),
            Seen::default()
        );
    }

    #[test]
    fn a_vanished_message_leaves_the_set_and_new_ones_join_it() {
        let (seen, _) = Seen::default().advance(&uidls(&["a", "b", "c"]), 10);
        let (next, created) = seen.advance(&uidls(&["a", "c", "d"]), 11);
        assert_eq!(created, ["d"]);
        assert!(!next.contains("b"));
        assert_eq!(next.token().0, "pop3:1:10:a 10:c 11:d");
        assert_eq!(next.older_than(1, 11), ["a", "c"]);
        assert!(next.older_than(2, 11).is_empty());
    }

    #[test]
    fn other_tokens_are_refused() {
        assert!(Seen::parse(&SyncToken("imap1:1:2:3".into())).is_err());
        assert!(Seen::parse(&SyncToken("pop3:1:x:a".into())).is_err());
    }
}
