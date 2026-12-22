//! Basic search (mail MVP slice 3): the local full-text index first, the
//! server's results added when they arrive.
//!
//! The user's text is never handed to FTS5 as a query. [`fts_query`] turns
//! it into quoted prefix strings joined by AND, so FTS5 operators, column
//! filters and special characters in the text are searched as words. See
//! the architecture document, "Mail MVP slice 3", "Search".

use std::borrow::Cow;
use std::collections::HashSet;

use crate::backend::mail::{MailBackend, RemoteEmailId, RemoteMailboxId};
use crate::model::{AccountId, EmailListItem, MailboxId, SearchFilters, ViewEmail};
use crate::pending::ServerRead;
use crate::shell::Store;
use crate::shell::persistence::StoreError;
use crate::sync::{SyncError, store_summaries};

/// Most words of the user's text that are searched.
const MAX_WORDS: usize = 10;

/// Longest word searched, in characters.
const MAX_WORD: usize = 64;

/// Most local results.
pub const LOCAL_LIMIT: u32 = 200;

/// Most server results.
pub const SERVER_LIMIT: u32 = 50;

/// Folds the letters that the index's tokenizer keeps apart from their base
/// letter: `đ` and `Đ` become `d` (card perf-12, D111). Other diacritics and
/// case are the tokenizer's (`unicode61 remove_diacritics 2`). Text is folded
/// both when it is indexed and when it is searched.
#[must_use]
pub fn fold(text: &str) -> Cow<'_, str> {
    if text.contains(['đ', 'Đ']) {
        Cow::Owned(text.replace(['đ', 'Đ'], "d"))
    } else {
        Cow::Borrowed(text)
    }
}

/// Builds an FTS5 query from the user's text: every word, as a quoted string
/// with its quotes doubled and a prefix marker, all required. A word with `đ`
/// is searched folded or as typed, so that it also matches text indexed
/// before folding and not yet folded again. Words without
/// a letter or digit are dropped, since they cannot match a token. `None`
/// when nothing is left to search.
#[must_use]
pub fn fts_query(text: &str) -> Option<String> {
    // Control characters separate words: FTS5 stops reading a query at NUL.
    let text: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    let words: Vec<String> = text
        .split_whitespace()
        .filter(|w| w.chars().any(char::is_alphanumeric))
        .take(MAX_WORDS)
        .map(|w| {
            let word: String = w.chars().take(MAX_WORD).collect();
            let prefix = |w: &str| format!("\"{}\"*", w.replace('"', "\"\""));
            match fold(&word) {
                Cow::Borrowed(_) => prefix(&word),
                Cow::Owned(folded) => format!("({} OR {})", prefix(&folded), prefix(&word)),
            }
        })
        .collect();
    if words.is_empty() {
        None
    } else {
        Some(words.join(" AND "))
    }
}

/// The typed text split into the words to search and the operators
/// `from:`, `to:` and `subject:` (card p4-19).
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Parsed {
    /// The rest of the text, for the full-text index and the server.
    pub text: String,
    pub from: Option<String>,
    pub to: Option<String>,
    pub subject: Option<String>,
}

/// Splits `text` into words, a double-quoted phrase counting as one word
/// (an unclosed quote runs to the end).
fn tokens(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut word = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut word));
                    any = false;
                }
            }
            c => {
                word.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(word);
    }
    out
}

/// Reads the operators `from:`, `to:` and `subject:` out of the typed text.
/// Each takes the rest of its word, or the next word or quoted phrase when
/// nothing follows the colon (`from: anna`, `subject:"budget 2027"`). An
/// operator without a value, and any other `word:`, is searched as typed.
/// A second use of the same operator adds its words to the first.
#[must_use]
pub fn parse(text: &str) -> Parsed {
    let mut parsed = Parsed::default();
    let mut rest: Vec<String> = Vec::new();
    let words = tokens(text);
    let mut i = 0;
    while let Some(word) = words.get(i) {
        i += 1;
        let found = ["from:", "to:", "subject:"].into_iter().find_map(|op| {
            word.get(..op.len())
                .filter(|head| head.eq_ignore_ascii_case(op))
                .and_then(|_| word.get(op.len()..))
                .map(|value| (op, value))
        });
        let Some((op, value)) = found else {
            rest.push(word.clone());
            continue;
        };
        let mut value = value.trim().to_owned();
        if value.is_empty() {
            match words.get(i) {
                Some(next) => {
                    value = next.clone();
                    i += 1;
                }
                None => {
                    rest.push(word.clone());
                    continue;
                }
            }
        }
        let slot = match op {
            "from:" => &mut parsed.from,
            "to:" => &mut parsed.to,
            _ => &mut parsed.subject,
        };
        *slot = Some(match slot.take() {
            Some(before) => format!("{before} {value}"),
            None => value,
        });
    }
    parsed.text = rest
        .iter()
        .map(|w| {
            if w.chars().any(char::is_whitespace) {
                format!("\"{w}\"")
            } else {
                w.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(" ");
    parsed
}

/// Applies the operators of the typed text to `filters`: an operator's value
/// joins a filter of the same field set in the filter row (both must match).
/// Returns the text left to search.
#[must_use]
pub fn with_operators(text: &str, filters: &SearchFilters) -> (String, SearchFilters) {
    let parsed = parse(text);
    let mut f = filters.clone();
    let join = |slot: &mut Option<String>, value: Option<String>| {
        if let Some(v) = value {
            *slot = Some(match slot.take().filter(|s| !s.trim().is_empty()) {
                Some(s) => format!("{s}\u{0}{v}"),
                None => v,
            });
        }
    };
    join(&mut f.from, parsed.from);
    join(&mut f.to, parsed.to);
    join(&mut f.subject, parsed.subject);
    (parsed.text, f)
}

/// The account's stored emails that match `text` and `filters`, newest
/// first. With no usable text, the filters alone select the emails; with
/// neither, nothing matches.
///
/// # Errors
///
/// Fails if the store fails.
pub fn local<S: Store>(
    store: &S,
    account: AccountId,
    text: &str,
    filters: &SearchFilters,
) -> Result<Vec<EmailListItem>, StoreError> {
    let (text, filters) = with_operators(text, filters);
    let filters = &filters;
    let query = fts_query(&text);
    let filters = clean(filters);
    if query.is_none() && filters.is_empty() {
        return Ok(Vec::new());
    }
    store.search_emails(account, query.as_deref(), &filters, LOCAL_LIMIT)
}

/// Where a search with a scope looks (card ux-42, slice 6, D68): an
/// account, and optionally one of its folders.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchTarget {
    pub account: AccountId,
    /// Only this folder of the account; `None` searches every folder.
    pub mailbox: Option<MailboxId>,
}

/// Searches several accounts in the store (D68): the local search of
/// [`local`] for each target, a target's folder replacing the filters'
/// folder, merged newest first and cut to [`LOCAL_LIMIT`]. Emails without a
/// date come last; ties keep the targets' order. The store is asked one
/// account at a time, so every query uses that account's index.
///
/// # Errors
///
/// Fails if the store fails for any target.
pub fn local_in<S: Store>(
    store: &S,
    targets: &[SearchTarget],
    text: &str,
    filters: &SearchFilters,
) -> Result<Vec<ViewEmail>, StoreError> {
    let mut found = Vec::new();
    for target in targets {
        let mut narrowed = filters.clone();
        if target.mailbox.is_some() || targets.len() > 1 {
            // A folder belongs to one account, so a folder filter cannot
            // narrow a search of several accounts.
            narrowed.mailbox = target.mailbox;
        }
        found.extend(
            local(store, target.account, text, &narrowed)?
                .into_iter()
                .map(|email| ViewEmail {
                    account: target.account,
                    mailboxes: Vec::new(),
                    email,
                }),
        );
    }
    // A stable sort, so equal dates keep the targets' order.
    found.sort_by_key(|r| std::cmp::Reverse(r.email.received_at));
    found.truncate(LOCAL_LIMIT as usize);
    Ok(found)
}

/// The filters with blank texts dropped and long ones cut. A text filter
/// may hold several values separated by NUL (a filter and an operator of the
/// same field); each must match.
fn clean(filters: &SearchFilters) -> SearchFilters {
    let tidy = |v: Option<String>| {
        v.map(|s| {
            s.split('\0')
                .map(|p| p.trim().chars().take(MAX_WORD).collect::<String>())
                .filter(|p| !p.is_empty())
                .collect::<Vec<_>>()
                .join("\u{0}")
        })
        .filter(|s| !s.is_empty())
    };
    let mut f = filters.clone();
    f.from = tidy(f.from);
    f.to = tidy(f.to);
    f.subject = tidy(f.subject);
    f
}

/// The parts of a text filter that must all match, trimmed.
#[must_use]
pub fn filter_parts(value: &str) -> Vec<String> {
    value
        .split('\0')
        .map(|p| p.trim().to_owned())
        .filter(|p| !p.is_empty())
        .collect()
}

/// Asks the server for emails that match `text`, stores them and returns
/// those that also match `filters`, as stored, newest first. Returns nothing when the backend cannot
/// search.
///
/// # Errors
///
/// Fails if the backend or the store fails.
pub async fn server<B: MailBackend, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    text: &str,
    filters: &SearchFilters,
) -> Result<Vec<EmailListItem>, SyncError> {
    let (text, filters) = with_operators(text, filters);
    let filters = &filters;
    let text = text.trim();
    if !backend.capabilities().server_search || text.is_empty() {
        return Ok(Vec::new());
    }
    let asked = ServerRead::begin(store)?;
    let found = backend.search(text, SERVER_LIMIT).await?;
    let mut known: HashSet<RemoteMailboxId> = store
        .mailboxes(account)?
        .into_iter()
        .map(|m| m.remote_id)
        .collect();
    store_summaries(backend, store, account, &mut known, &found, &asked).await?;
    let ids: Vec<RemoteEmailId> = found.into_iter().map(|e| e.id).collect();
    let items = store.emails_by_remote(account, &ids)?;
    if filters.is_empty() {
        return Ok(items);
    }
    // The server searched the text only; the filters apply to what it found.
    let mut narrowed = clean(filters);
    narrowed.within = Some(items.iter().map(|i| i.id).collect());
    Ok(store.search_emails(account, None, &narrowed, SERVER_LIMIT)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn operators_become_filters() {
        let p = parse(r#"budget FROM:anna to: "Le Van" subject:"Q3 plan" ok:fine"#);
        assert_eq!(p.text, "budget ok:fine");
        assert_eq!(p.from.as_deref(), Some("anna"));
        assert_eq!(p.to.as_deref(), Some("Le Van"));
        assert_eq!(p.subject.as_deref(), Some("Q3 plan"));
    }

    #[test]
    fn an_operator_without_a_value_is_a_word() {
        let p = parse("report from:");
        assert_eq!(p.text, "report from:");
        assert_eq!(p.from, None);
        let p = parse("from:a from:b \"two words\"");
        assert_eq!(p.from.as_deref(), Some("a b"));
        assert_eq!(p.text, "\"two words\"");
    }

    #[test]
    fn operators_join_the_filter_row() {
        let row = SearchFilters {
            from: Some("acme".into()),
            ..SearchFilters::default()
        };
        let (text, f) = with_operators("from:anna x", &row);
        assert_eq!(text, "x");
        assert_eq!(f.from.as_deref(), Some("acme\u{0}anna"));
        assert_eq!(filter_parts(f.from.as_deref().unwrap()), ["acme", "anna"]);
        let blank = SearchFilters {
            to: Some("  ".into()),
            ..SearchFilters::default()
        };
        assert!(clean(&blank).is_empty());
    }

    #[test]
    fn filters_default_to_empty() {
        assert!(SearchFilters::default().is_empty());
        let f = SearchFilters {
            unread: true,
            ..SearchFilters::default()
        };
        assert!(!f.is_empty());
    }

    #[test]
    fn blank_sender_text_is_dropped() {
        let f = SearchFilters {
            from: Some("  ".into()),
            ..SearchFilters::default()
        };
        assert_eq!(clean(&f).from, None);
    }

    #[test]
    fn words_become_quoted_prefixes() {
        assert_eq!(
            fts_query("  quarterly  report ").as_deref(),
            Some("\"quarterly\"* AND \"report\"*")
        );
    }

    #[test]
    fn operators_and_quotes_are_searched_as_words() {
        assert_eq!(
            fts_query("subject:x OR \"a NEAR(b\" -c ^d").as_deref(),
            Some(
                "\"subject:x\"* AND \"OR\"* AND \"\"\"a\"* AND \"NEAR(b\"\"\"* AND \"-c\"* AND \"^d\"*"
            )
        );
    }

    #[test]
    fn d_with_stroke_folds_to_d() {
        assert_eq!(fold("Đà Nẵng, hợp đồng"), "dà Nẵng, hợp dồng");
        assert!(matches!(fold("Huế"), Cow::Borrowed(_)));
    }

    #[test]
    fn a_word_with_d_stroke_is_searched_folded_or_as_typed() {
        assert_eq!(
            fts_query("Đà nẵng").as_deref(),
            Some("(\"dà\"* OR \"Đà\"*) AND \"nẵng\"*")
        );
    }

    #[test]
    fn empty_and_punctuation_only_text_searches_nothing() {
        assert_eq!(fts_query(""), None);
        assert_eq!(fts_query(" \" * - ( ) "), None);
        assert_eq!(
            fts_query("a\0b\tc").as_deref(),
            Some("\"a\"* AND \"b\"* AND \"c\"*")
        );
    }

    #[test]
    fn long_text_is_bounded() {
        let text = "w ".repeat(50) + &"x".repeat(500);
        let query = fts_query(&text).unwrap_or_default();
        assert_eq!(query.matches(" AND ").count(), MAX_WORDS - 1);
        let long = fts_query(&"y".repeat(500)).unwrap_or_default();
        assert_eq!(long.len(), MAX_WORD + 3);
    }
}
