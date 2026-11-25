//! Categories on mail, kept as keywords (D43). See "Categories" under
//! "Receipts, categories and follow-up flags" in the architecture document.
//!
//! A category is the keyword `category:` followed by the name in lower case,
//! with every byte outside `a`-`z`, `0`-`9`, `-` and `.` written as `+` and
//! two lower-case hex digits of its UTF-8 encoding, and a space as `_`. The
//! result is valid as a JMAP keyword and as an IMAP flag keyword. This
//! module is the only place that knows the encoding.

use std::fmt;

use crate::backend::mail::Keyword;

/// What every category keyword starts with.
pub const PREFIX: &str = "category:";

/// Longest keyword a server must accept (RFC 8621 section 4.1.1).
pub const MAX_KEYWORD_LEN: usize = 255;

/// Longest category name the master list accepts, in characters.
pub const MAX_NAME_CHARS: usize = 64;

/// Number of colours in the calendar colour palette (`SWATCHES` in
/// `ui/src/calendar/colours.ts`); [`colour_token`] picks one of them.
pub const PALETTE_SIZE: u8 = 8;

/// Why a name cannot be a category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CategoryError {
    /// The name is empty or only spaces.
    Empty,
    /// The encoded keyword would exceed [`MAX_KEYWORD_LEN`].
    TooLong,
}

impl fmt::Display for CategoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "A category needs a name.",
            Self::TooLong => "This category name is too long.",
        })
    }
}

impl std::error::Error for CategoryError {}

fn plain(b: u8) -> bool {
    b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'.'
}

/// The keyword for the category `name`. Leading and trailing spaces are
/// dropped and case is not kept: names that differ only in case are the
/// same category.
///
/// # Errors
///
/// Fails for an empty name or one whose keyword would be too long.
pub fn keyword_for(name: &str) -> Result<Keyword, CategoryError> {
    let name = name.trim().to_lowercase();
    if name.is_empty() {
        return Err(CategoryError::Empty);
    }
    let mut out = String::from(PREFIX);
    for b in name.bytes() {
        if plain(b) {
            out.push(char::from(b));
        } else if b == b' ' {
            out.push('_');
        } else {
            out.push('+');
            out.push_str(&format!("{b:02x}"));
        }
        if out.len() > MAX_KEYWORD_LEN {
            return Err(CategoryError::TooLong);
        }
    }
    Ok(Keyword::new(&out))
}

fn hex_digit(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        _ => None,
    }
}

/// The name (in lower case) of a category keyword; `None` for any other
/// keyword, including one that starts with the prefix but is not in the
/// encoding [`keyword_for`] writes.
#[must_use]
pub fn name_of(keyword: &Keyword) -> Option<String> {
    let encoded = keyword.as_str().strip_prefix(PREFIX)?;
    let bytes = encoded.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'_' => out.push(b' '),
            b'+' => {
                let high = hex_digit(*bytes.get(i + 1)?)?;
                let low = hex_digit(*bytes.get(i + 2)?)?;
                out.push(high << 4 | low);
                i += 2;
            }
            b if plain(b) => out.push(b),
            _ => return None,
        }
        i += 1;
    }
    let name = String::from_utf8(out).ok()?;
    (!name.trim().is_empty()).then_some(name)
}

/// True for a keyword that holds a category.
#[must_use]
pub fn is_category(keyword: &Keyword) -> bool {
    name_of(keyword).is_some()
}

/// The category names among `keywords`, sorted.
pub fn names<'a>(keywords: impl IntoIterator<Item = &'a Keyword>) -> Vec<String> {
    let mut list: Vec<String> = keywords.into_iter().filter_map(name_of).collect();
    list.sort();
    list.dedup();
    list
}

/// The colour a category gets when none was chosen on this device: a token
/// of the calendar palette, 1 to [`PALETTE_SIZE`], derived from the name
/// without regard to case, so every device shows the same colour. The UI
/// maps the token to its colour (`--cal-<token>`).
#[must_use]
pub fn colour_token(name: &str) -> u8 {
    // FNV-1a, 32 bits: stable across platforms and releases, unlike the
    // standard library's hasher.
    let mut hash: u32 = 0x811c_9dc5;
    for b in name.trim().to_lowercase().bytes() {
        hash ^= u32::from(b);
        hash = hash.wrapping_mul(0x0100_0193);
    }
    // The remainder is below PALETTE_SIZE, so it fits in a u8.
    u8::try_from(hash % u32::from(PALETTE_SIZE)).unwrap_or(0) + 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(name: &str) -> String {
        name_of(&keyword_for(name).unwrap()).unwrap()
    }

    #[test]
    fn plain_names_stay_readable() {
        assert_eq!(keyword_for("Red").unwrap().as_str(), "category:red");
        assert_eq!(
            keyword_for("Project X").unwrap().as_str(),
            "category:project_x"
        );
        assert_eq!(
            keyword_for("v1.2-beta").unwrap().as_str(),
            "category:v1.2-beta"
        );
    }

    #[test]
    fn other_bytes_are_hex_escaped() {
        assert_eq!(keyword_for("a_b").unwrap().as_str(), "category:a+5fb");
        assert_eq!(keyword_for("a+b").unwrap().as_str(), "category:a+2bb");
        assert_eq!(
            keyword_for("Khách").unwrap().as_str(),
            "category:kh+c3+a1ch"
        );
        // Every character of the keyword is one JMAP and IMAP accept.
        let k = keyword_for("Khách hàng (VIP) \"%*\\{]").unwrap();
        assert!(
            k.as_str()
                .bytes()
                .all(|b| (0x21..=0x7e).contains(&b) && !b"(){]%*\"\\".contains(&b))
        );
    }

    #[test]
    fn names_round_trip_in_lower_case() {
        assert_eq!(round_trip("Khách hàng"), "khách hàng");
        assert_eq!(round_trip("  Two  spaces "), "two  spaces");
        assert_eq!(round_trip("a_b+c"), "a_b+c");
        assert_eq!(round_trip("ĐƠN HÀNG"), "đơn hàng");
        assert_eq!(round_trip("日本"), "日本");
        assert_eq!(keyword_for("Red").unwrap(), keyword_for("RED").unwrap());
    }

    #[test]
    fn empty_and_long_names_are_refused() {
        assert_eq!(keyword_for("   "), Err(CategoryError::Empty));
        let fits = "a".repeat(MAX_KEYWORD_LEN - PREFIX.len());
        assert_eq!(keyword_for(&fits).unwrap().as_str().len(), MAX_KEYWORD_LEN);
        assert_eq!(
            keyword_for(&format!("{fits}a")),
            Err(CategoryError::TooLong)
        );
        // Vietnamese letters take six keyword characters each.
        assert_eq!(keyword_for(&"ư".repeat(50)), Err(CategoryError::TooLong));
    }

    #[test]
    fn other_keywords_are_not_categories() {
        for k in [
            "$flagged",
            "category:",
            "category:a+zz",
            "category:a+4",
            "category:a,b",
            "category:+ff",
            "followup:done",
        ] {
            assert!(!is_category(&Keyword::new(k)), "{k}");
        }
        // Keywords are kept in lower case, so this one decodes.
        assert_eq!(
            name_of(&Keyword::new("category:Upper")).as_deref(),
            Some("upper")
        );
        let set = [
            Keyword::new("$seen"),
            keyword_for("b").unwrap(),
            keyword_for("A").unwrap(),
        ];
        assert_eq!(names(&set), ["a", "b"]);
    }

    #[test]
    fn the_derived_colour_is_stable_and_in_the_palette() {
        assert_eq!(colour_token("Khách hàng"), colour_token("KHÁCH HÀNG "));
        let tokens: std::collections::BTreeSet<u8> = [
            "red",
            "blue",
            "green",
            "project",
            "khách hàng",
            "a",
            "b",
            "c",
            "d",
        ]
        .iter()
        .map(|n| colour_token(n))
        .collect();
        assert!(tokens.iter().all(|t| (1..=PALETTE_SIZE).contains(t)));
        assert!(tokens.len() > 1);
    }
}
