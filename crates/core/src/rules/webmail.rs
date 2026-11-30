//! The server's filters that keep mail from a POP3 account (card p6-02,
//! D73): rules of the active Sieve script that take mail out of the Inbox
//! before it is downloaded. Read-only; see "Rules for POP3 accounts" in the
//! architecture document.

use super::script::{self, BLOCKED_NAME, Kind};

/// One filter of the warning "Some mail will not reach nomailer".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WebmailFilter {
    pub name: String,
    /// What it does, as a rule's summary when the editor could represent
    /// it, else "Filter set up in webmail" and where the mail goes.
    pub summary: String,
}

/// The enabled rules of `text` that take mail out of the Inbox: `fileinto`
/// without `:copy`, `discard`, or `redirect` without `:copy` or `keep`,
/// and the blocked senders. Rules that only mark, flag or keep a copy are
/// left out; so is everything when the script cannot be read.
#[must_use]
pub fn leaving_inbox(text: &str) -> Vec<WebmailFilter> {
    let Ok(loaded) = script::load(text) else {
        return Vec::new();
    };
    loaded
        .script
        .blocks()
        .iter()
        .filter_map(|b| match &b.kind {
            Kind::Rule(r) if r.enabled => {
                let leaves = r.leaves_inbox.as_ref()?;
                Some(WebmailFilter {
                    name: r.name.clone().unwrap_or_else(|| "Unnamed rule".into()),
                    summary: if r.rule.is_some() {
                        r.summary.clone()
                    } else {
                        format!("Filter set up in webmail \u{b7} {leaves}")
                    },
                })
            }
            Kind::Blocked { addresses, junk } if !addresses.is_empty() => Some(WebmailFilter {
                name: BLOCKED_NAME.into(),
                summary: format!(
                    "Sender is one of {} blocked address{} \u{b7} move to {junk}",
                    addresses.len(),
                    if addresses.len() == 1 { "" } else { "es" }
                ),
            }),
            _ => None,
        })
        .collect()
}

#[cfg(test)]
#[path = "webmail_tests.rs"]
mod tests;
