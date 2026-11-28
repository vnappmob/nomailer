//! The sync state of a subscription: the validators for a conditional GET,
//! a SHA-256 of the last body, and when it was fetched and is due again.
//! Opaque to the core (D21); kept in the store like any PIM sync state.

use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use nomailer_core::backend::mail::SyncToken;

/// What the last successful fetch left.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// The `ETag` the server sent, for `If-None-Match`.
    pub etag: Option<String>,
    /// The `Last-Modified` the server sent, for `If-Modified-Since`.
    pub modified: Option<String>,
    /// SHA-256 of the body, hex.
    pub sha: String,
    /// When it was fetched or confirmed unchanged, in milliseconds since the
    /// Unix epoch.
    pub at: i64,
    /// The refresh interval, in seconds.
    pub every: i64,
}

impl State {
    /// Reads a state written by [`Self::token`]; `None` for anything else.
    #[must_use]
    pub fn parse(token: &str) -> Option<Self> {
        let v: Map<String, Value> = serde_json::from_str(token).ok()?;
        if v.get("v").and_then(Value::as_i64) != Some(1) {
            return None;
        }
        let text = |k: &str| v.get(k).and_then(Value::as_str).map(str::to_owned);
        Some(Self {
            etag: text("etag"),
            modified: text("modified"),
            sha: text("sha")?,
            at: v.get("at").and_then(Value::as_i64)?,
            every: v.get("every").and_then(Value::as_i64)?,
        })
    }

    /// The state as the store keeps it.
    #[must_use]
    pub fn token(&self) -> SyncToken {
        SyncToken(
            json!({
                "v": 1,
                "etag": self.etag,
                "modified": self.modified,
                "sha": self.sha,
                "at": self.at,
                "every": self.every,
            })
            .to_string(),
        )
    }

    /// When the next fetch is due, in milliseconds since the Unix epoch.
    #[must_use]
    pub fn due_at(&self) -> i64 {
        self.at.saturating_add(self.every.saturating_mul(1000))
    }
}

/// Whether a subscription whose stored state is `token` should be fetched
/// at `now` (milliseconds since the Unix epoch): always without a usable
/// state, otherwise once its refresh interval has passed.
#[must_use]
pub fn due(token: Option<&str>, now: i64) -> bool {
    token
        .and_then(State::parse)
        .is_none_or(|s| now >= s.due_at())
}

/// SHA-256 of a body, hex.
#[must_use]
pub fn sha256_hex(body: &[u8]) -> String {
    Sha256::digest(body)
        .iter()
        .fold(String::with_capacity(64), |mut s, b| {
            use std::fmt::Write;
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_state_round_trips_and_tells_when_it_is_due() {
        let s = State {
            etag: Some("\"v1\"".into()),
            modified: None,
            sha: sha256_hex(b"abc"),
            at: 1_000_000,
            every: 3600,
        };
        assert_eq!(
            s.sha,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let token = s.token();
        assert_eq!(State::parse(&token.0), Some(s.clone()));
        assert!(!due(Some(&token.0), 1_000_000 + 3_599_999));
        assert!(due(Some(&token.0), 1_000_000 + 3_600_000));
        assert!(due(None, 0));
        assert!(due(Some("a JMAP state"), 0));
        assert_eq!(State::parse("{\"v\":2}"), None);
    }
}
