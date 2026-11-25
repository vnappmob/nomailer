//! IMAP flags to JMAP keywords, following RFC 8621 section 4.1.1.

use std::collections::BTreeSet;

use async_imap::types::Flag;
use nomailer_core::backend::mail::Keyword;

/// What the flags of one message mean for the core.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Mapped {
    pub keywords: BTreeSet<Keyword>,
    /// The message has `\Deleted`. RFC 8621 says such a message must not be
    /// visible through JMAP, so the backend hides it.
    pub deleted: bool,
}

pub(crate) fn map_flags<'a>(flags: impl IntoIterator<Item = Flag<'a>>) -> Mapped {
    let mut mapped = Mapped::default();
    for flag in flags {
        let keyword = match flag {
            Flag::Seen => Keyword::SEEN,
            Flag::Answered => Keyword::ANSWERED,
            Flag::Flagged => Keyword::FLAGGED,
            Flag::Draft => Keyword::DRAFT,
            Flag::Deleted => {
                mapped.deleted = true;
                continue;
            }
            // `\Recent` is not exposed through JMAP; `\*` is not a message flag.
            Flag::Recent | Flag::MayCreate => continue,
            Flag::Custom(name) => {
                // A system flag the library does not know (leading `\`) has no
                // JMAP keyword. IMAP keywords are atoms, so the rest are valid.
                if name.starts_with('\\') {
                    continue;
                }
                mapped.keywords.insert(Keyword::new(&name));
                continue;
            }
        };
        mapped.keywords.insert(Keyword::new(keyword));
    }
    mapped
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::borrow::Cow;

    #[test]
    fn system_flags_map_to_dollar_keywords() {
        let m = map_flags([
            Flag::Seen,
            Flag::Answered,
            Flag::Flagged,
            Flag::Draft,
            Flag::Recent,
        ]);
        let names: Vec<_> = m.keywords.iter().map(Keyword::as_str).collect();
        assert_eq!(names, ["$answered", "$draft", "$flagged", "$seen"]);
        assert!(!m.deleted);
    }

    #[test]
    fn deleted_is_reported_not_mapped() {
        let m = map_flags([Flag::Deleted]);
        assert!(m.deleted);
        assert!(m.keywords.is_empty());
    }

    #[test]
    fn custom_keywords_are_lower_cased_and_unknown_system_flags_dropped() {
        let m = map_flags([
            Flag::Custom(Cow::Borrowed("$Forwarded")),
            Flag::Custom(Cow::Borrowed("\\Important")),
        ]);
        let names: Vec<_> = m.keywords.iter().map(Keyword::as_str).collect();
        assert_eq!(names, ["$forwarded"]);
    }
}
