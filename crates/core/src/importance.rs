//! Message importance (card ux-21, D67): High, Normal or Low, read from the
//! header of a received message and written on a message that is composed.
//!
//! Three fields can carry it, and the first one present wins:
//!
//! 1. `Importance: low | normal | high` (RFC 2156 section 5.3.4, registered
//!    for mail by RFC 4021).
//! 2. `X-Priority: <digit> [(text)]`, a field of no standard: 1 and 2 are
//!    high, 3 normal, 4 and 5 low (the scale mail clients commonly write;
//!    unverified against a specification).
//! 3. `Priority: normal | non-urgent | urgent` (RFC 2156, registered by
//!    RFC 4021), the least used of the three.
//!
//! The order follows Microsoft's description of how it maps these fields
//! (MS-OXCMAIL section 2.2.3.2.5, read 2026-11-29). A value that is not
//! understood counts as absent, so the next field is tried.

use crate::receipts::header_block;

/// How important the sender marked a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Importance {
    Low,
    #[default]
    Normal,
    High,
}

impl Importance {
    /// The value of the `Importance` field.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Low => "low",
            Self::Normal => "normal",
            Self::High => "high",
        }
    }

    /// As stored and sent to the UI: -1 low, 0 normal, 1 high.
    #[must_use]
    pub fn bits(self) -> i64 {
        match self {
            Self::Low => -1,
            Self::Normal => 0,
            Self::High => 1,
        }
    }

    /// From [`Self::bits`]; anything else is normal.
    #[must_use]
    pub fn from_bits(bits: i64) -> Self {
        match bits {
            -1 => Self::Low,
            1 => Self::High,
            _ => Self::Normal,
        }
    }

    /// The value written in `X-Priority` for a message that is not normal.
    #[must_use]
    pub fn x_priority(self) -> Option<&'static str> {
        match self {
            Self::Low => Some("5"),
            Self::Normal => None,
            Self::High => Some("1"),
        }
    }

    /// From a name as sent to and from the UI: `low`, `normal` or `high`;
    /// anything else is normal.
    #[must_use]
    pub fn from_name(name: &str) -> Self {
        parse_importance(name).unwrap_or_default()
    }

    /// From the three fields' values, each as found (or `None`). The first
    /// one with a usable value decides; none gives Normal.
    #[must_use]
    pub fn from_fields(
        importance: Option<&str>,
        x_priority: Option<&str>,
        priority: Option<&str>,
    ) -> Self {
        importance
            .and_then(parse_importance)
            .or_else(|| x_priority.and_then(parse_x_priority))
            .or_else(|| priority.and_then(parse_priority))
            .unwrap_or_default()
    }

    /// From the header of a raw message (or a header-only fetch).
    #[must_use]
    pub fn of(raw: &[u8]) -> Self {
        let (mut importance, mut x_priority, mut priority) = (None, None, None);
        for line in header_block(raw).split(|&b| b == b'\n') {
            let line = line.strip_suffix(b"\r").unwrap_or(line);
            let Some(colon) = line.iter().position(|&b| b == b':') else {
                continue;
            };
            let slot = match &line[..colon] {
                n if n.eq_ignore_ascii_case(b"Importance") => &mut importance,
                n if n.eq_ignore_ascii_case(b"X-Priority") => &mut x_priority,
                n if n.eq_ignore_ascii_case(b"Priority") => &mut priority,
                _ => continue,
            };
            // The first field of a name is used; a folded value's
            // continuation lines carry nothing needed here.
            if slot.is_none() {
                *slot = Some(String::from_utf8_lossy(&line[colon + 1..]).into_owned());
            }
        }
        Self::from_fields(
            importance.as_deref(),
            x_priority.as_deref(),
            priority.as_deref(),
        )
    }
}

fn parse_importance(value: &str) -> Option<Importance> {
    match value.trim().to_ascii_lowercase().as_str() {
        "high" => Some(Importance::High),
        "normal" => Some(Importance::Normal),
        "low" => Some(Importance::Low),
        _ => None,
    }
}

fn parse_x_priority(value: &str) -> Option<Importance> {
    match value.trim().chars().next()? {
        '1' | '2' => Some(Importance::High),
        '3' => Some(Importance::Normal),
        '4' | '5' => Some(Importance::Low),
        _ => None,
    }
}

fn parse_priority(value: &str) -> Option<Importance> {
    match value.trim().to_ascii_lowercase().as_str() {
        "urgent" => Some(Importance::High),
        "normal" => Some(Importance::Normal),
        "non-urgent" => Some(Importance::Low),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn importance_field_wins_over_the_others() {
        let raw = b"X-Priority: 1\r\nImportance: Low\r\nSubject: x\r\n\r\nbody";
        assert_eq!(Importance::of(raw), Importance::Low);
    }

    #[test]
    fn x_priority_scale_and_trailing_text() {
        for (value, want) in [
            ("1", Importance::High),
            ("2 (High)", Importance::High),
            ("3 (Normal)", Importance::Normal),
            ("4", Importance::Low),
            ("5 (Lowest)", Importance::Low),
            ("9", Importance::Normal),
        ] {
            let raw = format!("X-Priority: {value}\r\n\r\n");
            assert_eq!(Importance::of(raw.as_bytes()), want, "{value}");
        }
    }

    #[test]
    fn priority_field_is_the_last_resort() {
        assert_eq!(
            Importance::of(b"Priority: urgent\r\n\r\n"),
            Importance::High
        );
        assert_eq!(
            Importance::of(b"Priority: non-urgent\r\n\r\n"),
            Importance::Low
        );
        assert_eq!(
            Importance::of(b"Importance: bogus\r\nPriority: urgent\r\n\r\n"),
            Importance::High
        );
    }

    #[test]
    fn names_are_case_insensitive_and_the_body_is_ignored() {
        assert_eq!(
            Importance::of(b"importance: HIGH\r\n\r\nImportance: low"),
            Importance::High
        );
        assert_eq!(Importance::of(b"Subject: x\r\n\r\n"), Importance::Normal);
        assert_eq!(Importance::of(b""), Importance::Normal);
    }

    #[test]
    fn bits_round_trip() {
        for i in [Importance::Low, Importance::Normal, Importance::High] {
            assert_eq!(Importance::from_bits(i.bits()), i);
        }
        assert_eq!(Importance::from_bits(7), Importance::Normal);
    }
}
