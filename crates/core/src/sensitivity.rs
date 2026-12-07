//! Message sensitivity (card ux-97, D96): Normal, Personal, Private or
//! Confidential, read from the header of a received message and written on a
//! message that is composed.
//!
//! The field is `Sensitivity: Personal | Private | Company-Confidential`
//! (RFC 2156 section 5.3.4, registered for mail by RFC 4021, both read
//! 2026-12-07). A message without the field, or with a value that is not
//! understood, is Normal; Normal is never written. Values are compared
//! without regard to case, which RFC 2156 does not state (unverified).
//!
//! The level is a label for the reader only: nothing is enforced, and
//! forwarding, printing and copying stay allowed.

use crate::receipts::header_block;

/// How the sender asked the message to be treated.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Sensitivity {
    #[default]
    Normal,
    Personal,
    Private,
    Confidential,
}

impl Sensitivity {
    /// The name sent to and from the UI.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Personal => "personal",
            Self::Private => "private",
            Self::Confidential => "confidential",
        }
    }

    /// From [`Self::as_str`]; anything else is Normal.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        match name {
            "personal" => Self::Personal,
            "private" => Self::Private,
            "confidential" => Self::Confidential,
            _ => Self::Normal,
        }
    }

    /// As stored: 0 Normal, 1 Personal, 2 Private, 3 Confidential.
    #[must_use]
    pub fn bits(self) -> i64 {
        match self {
            Self::Normal => 0,
            Self::Personal => 1,
            Self::Private => 2,
            Self::Confidential => 3,
        }
    }

    /// From [`Self::bits`]; anything else is Normal.
    #[must_use]
    pub fn from_bits(bits: i64) -> Self {
        match bits {
            1 => Self::Personal,
            2 => Self::Private,
            3 => Self::Confidential,
            _ => Self::Normal,
        }
    }

    /// The value written in the `Sensitivity` field; `None` for Normal,
    /// which is not written.
    #[must_use]
    pub fn header_value(self) -> Option<&'static str> {
        match self {
            Self::Normal => None,
            Self::Personal => Some("Personal"),
            Self::Private => Some("Private"),
            Self::Confidential => Some("Company-Confidential"),
        }
    }

    /// From the field's value as found.
    #[must_use]
    pub fn from_value(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "personal" => Self::Personal,
            "private" => Self::Private,
            "company-confidential" => Self::Confidential,
            _ => Self::Normal,
        }
    }

    /// From the header of a raw message: the first `Sensitivity` field.
    #[must_use]
    pub fn of(raw: &[u8]) -> Self {
        for line in header_block(raw).split(|&b| b == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let Some(colon) = line.iter().position(|&b| b == b':') else {
                continue;
            };
            if line[..colon].eq_ignore_ascii_case(b"Sensitivity") {
                return Self::from_value(&String::from_utf8_lossy(&line[colon + 1..]));
            }
        }
        Self::Normal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_three_values_of_rfc_2156() {
        let of = |v: &str| {
            Sensitivity::of(format!("Subject: x\r\nSensitivity: {v}\r\n\r\nbody").as_bytes())
        };
        assert_eq!(of("Personal"), Sensitivity::Personal);
        assert_eq!(of("Private"), Sensitivity::Private);
        assert_eq!(of("Company-Confidential"), Sensitivity::Confidential);
        assert_eq!(of(" company-confidential "), Sensitivity::Confidential);
        assert_eq!(of("Secret"), Sensitivity::Normal);
    }

    #[test]
    fn a_message_without_the_field_is_normal() {
        assert_eq!(
            Sensitivity::of(b"Subject: x\r\n\r\nSensitivity: Private\r\n"),
            Sensitivity::Normal
        );
    }

    #[test]
    fn names_bits_and_header_values_round_trip() {
        for s in [
            Sensitivity::Normal,
            Sensitivity::Personal,
            Sensitivity::Private,
            Sensitivity::Confidential,
        ] {
            assert_eq!(Sensitivity::from_name(s.as_str()), s);
            assert_eq!(Sensitivity::from_bits(s.bits()), s);
            assert_eq!(
                s.header_value()
                    .map_or(Sensitivity::Normal, Sensitivity::from_value),
                s
            );
        }
        assert_eq!(Sensitivity::Normal.header_value(), None);
    }
}
