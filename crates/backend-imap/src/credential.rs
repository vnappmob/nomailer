//! What the IMAP and SMTP clients sign in with (card ux-62, D84): the
//! account's password, or an OAuth access token sent with the `XOAUTH2`
//! SASL mechanism. The mechanism follows from the variant and the server's
//! advertised methods, never from a host or provider name.

use std::fmt;

/// A credential for one connection. Kept in memory only (invariant 8);
/// `Debug` prints neither value.
#[derive(Clone, PartialEq, Eq)]
pub enum Credential {
    /// The account's password (or app password), sent with `LOGIN`,
    /// `AUTH PLAIN` or `AUTH LOGIN`.
    Password(String),
    /// An OAuth 2.0 access token, sent with `XOAUTH2`.
    Bearer(String),
}

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Password(_) => "Credential::Password(..)",
            Self::Bearer(_) => "Credential::Bearer(..)",
        })
    }
}

impl Credential {
    /// The password, `None` for a token.
    #[must_use]
    pub fn password(&self) -> Option<&str> {
        match self {
            Self::Password(p) => Some(p),
            Self::Bearer(_) => None,
        }
    }

    /// Whether this is an access token.
    #[must_use]
    pub fn is_bearer(&self) -> bool {
        matches!(self, Self::Bearer(_))
    }
}

/// The initial client response of `XOAUTH2`, before base64:
/// `user=<user>^Aauth=Bearer <token>^A^A`. `None` when the user or the
/// token holds a control character, which would change the string's
/// structure.
#[must_use]
pub fn xoauth2_payload(user: &str, token: &str) -> Option<Vec<u8>> {
    if user.is_empty()
        || token.is_empty()
        || user.chars().any(char::is_control)
        || !token.bytes().all(|b| b.is_ascii_graphic())
    {
        return None;
    }
    Some(format!("user={user}\x01auth=Bearer {token}\x01\x01").into_bytes())
}

/// Answers `AUTHENTICATE XOAUTH2`: the payload to the first challenge, and
/// an empty line to the error challenge that follows a refusal (a base64
/// JSON status), after which the server ends the exchange with `NO`.
pub(crate) struct Xoauth2 {
    payload: Option<Vec<u8>>,
}

impl Xoauth2 {
    pub(crate) fn new(payload: Vec<u8>) -> Self {
        Self {
            payload: Some(payload),
        }
    }
}

impl async_imap::Authenticator for Xoauth2 {
    type Response = Vec<u8>;

    fn process(&mut self, _challenge: &[u8]) -> Vec<u8> {
        self.payload.take().unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_payload_has_the_documented_bytes() {
        assert_eq!(
            xoauth2_payload("user@example.test", "EwBAAl3BAAUFFpUAo7J3Ve").unwrap(),
            b"user=user@example.test\x01auth=Bearer EwBAAl3BAAUFFpUAo7J3Ve\x01\x01"
        );
        // Base64 of the same, as it goes on the wire (the example string of
        // Microsoft's page has the same shape; this one is synthetic).
        assert_eq!(
            nomailer_core::mime::base64(&xoauth2_payload("u@example.test", "t").unwrap()),
            "dXNlcj11QGV4YW1wbGUudGVzdAFhdXRoPUJlYXJlciB0AQE="
        );
    }

    #[test]
    fn control_characters_refuse_the_payload() {
        assert_eq!(xoauth2_payload("u\x01@example.test", "t"), None);
        assert_eq!(xoauth2_payload("u@example.test", "t\r\n"), None);
        assert_eq!(xoauth2_payload("u@example.test", "a b"), None);
        assert_eq!(xoauth2_payload("", "t"), None);
        assert_eq!(xoauth2_payload("u@example.test", ""), None);
    }

    #[test]
    fn the_authenticator_answers_an_error_challenge_with_nothing() {
        use async_imap::Authenticator;
        let mut a = Xoauth2::new(b"payload".to_vec());
        assert_eq!(a.process(b""), b"payload");
        assert_eq!(a.process(br#"{"status":"401"}"#), b"");
    }

    #[test]
    fn debug_prints_no_secret() {
        let shown = format!(
            "{:?} {:?}",
            Credential::Password("pw-1".into()),
            Credential::Bearer("tok-1".into())
        );
        assert!(!shown.contains("pw-1") && !shown.contains("tok-1"));
    }
}
