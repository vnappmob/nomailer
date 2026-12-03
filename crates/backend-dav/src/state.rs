//! The sync state of one kind (calendars or contacts) of a DAV account, as
//! the opaque token the core stores: for each collection, its
//! `sync-collection` token (RFC 6578), or its `getctag` with the `getetag`
//! of every object when the collection offers no token (D83, "Sync").
//!
//! `{"v":1,"at":<ms>,"c":{"<href>":{"t":"<token>"}|{"ctag":"…","e":{"<href>":"<etag>"}}}}`
//!
//! `at` is when the state was taken from a full listing. The reference
//! server answers a token it no longer knows with a full listing rather
//! than an error, which reports nothing as removed, so a state older than a
//! day is answered with a reset.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

/// A full listing is redone after this long, in milliseconds.
pub const RESET_AFTER_MS: i64 = 24 * 60 * 60 * 1000;

/// One collection's state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Collection {
    /// A `sync-collection` token.
    Token(String),
    /// A `getctag` (possibly empty) and the `getetag` of every object.
    Tags {
        ctag: String,
        etags: BTreeMap<String, String>,
    },
}

/// The state of one kind.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct State {
    /// When the last full listing was taken, in milliseconds.
    pub at: i64,
    /// By collection href.
    pub collections: BTreeMap<String, Collection>,
}

impl State {
    /// Reads a stored state; `None` for anything this version did not write.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let v: Value = serde_json::from_str(text).ok()?;
        if v.get("v")?.as_i64()? != 1 {
            return None;
        }
        let at = v.get("at")?.as_i64()?;
        let mut collections = BTreeMap::new();
        for (href, c) in v.get("c")?.as_object()? {
            let c = if let Some(t) = c.get("t") {
                Collection::Token(t.as_str()?.to_owned())
            } else {
                let mut etags = BTreeMap::new();
                for (h, e) in c.get("e")?.as_object()? {
                    etags.insert(h.clone(), e.as_str()?.to_owned());
                }
                Collection::Tags {
                    ctag: c.get("ctag")?.as_str()?.to_owned(),
                    etags,
                }
            };
            collections.insert(href.clone(), c);
        }
        Some(Self { at, collections })
    }

    /// The state as stored.
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut c = Map::new();
        for (href, col) in &self.collections {
            c.insert(
                href.clone(),
                match col {
                    Collection::Token(t) => json!({ "t": t }),
                    Collection::Tags { ctag, etags } => json!({ "ctag": ctag, "e": etags }),
                },
            );
        }
        json!({ "v": 1, "at": self.at, "c": c }).to_string()
    }

    /// The state is old enough that a full listing is due.
    #[must_use]
    pub fn reset_due(&self, now_ms: i64) -> bool {
        now_ms.saturating_sub(self.at) >= RESET_AFTER_MS || now_ms < self.at
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_round_trips() {
        let mut s = State {
            at: 1_000,
            ..State::default()
        };
        s.collections.insert(
            "/dav/cal/u/default/".into(),
            Collection::Token("urn:t:1".into()),
        );
        s.collections.insert(
            "/dav/cal/u/other/".into(),
            Collection::Tags {
                ctag: "\"7\"".into(),
                etags: BTreeMap::from([("/dav/cal/u/other/a.ics".into(), "\"e1\"".into())]),
            },
        );
        let text = s.to_text();
        assert_eq!(State::parse(&text), Some(s.clone()));
        assert_eq!(State::parse("{\"v\":2}"), None);
        assert_eq!(State::parse("x"), None);
        assert!(!s.reset_due(1_000 + RESET_AFTER_MS - 1));
        assert!(s.reset_due(1_000 + RESET_AFTER_MS));
        assert!(s.reset_due(999));
    }
}
