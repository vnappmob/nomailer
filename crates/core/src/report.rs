//! The problem report: a plain-text file the user can attach to an email.
//!
//! It holds counts and state, never content: no addresses, host names,
//! subjects, bodies or credentials. The UI shows the exact text before it is
//! saved, and the saved file is that text (see "P2: logs and problem
//! reports" in the architecture document). Both shells build it here, each
//! with its own log lines and versions.

use crate::model::{Account, OperationState};
use crate::redact::Redactor;
use crate::shell::Store;

/// How many recent log lines the report carries.
pub const LOG_LINES: usize = 200;
/// How many warnings and errors are listed separately.
const ERROR_LINES: usize = 30;

pub struct AccountSummary {
    pub synced: bool,
    pub mailboxes: usize,
    pub emails: u64,
    pub auto_replies_supported: Option<bool>,
    pub pending: usize,
    pub in_flight: usize,
    pub failed: usize,
    pub max_attempts: u32,
    pub failures: Vec<String>,
}

pub struct ReportInput {
    pub generated_at: i64,
    pub app_version: String,
    pub core_version: String,
    pub os: String,
    pub arch: String,
    pub accounts: Vec<AccountSummary>,
    pub log_lines: Vec<String>,
}

/// Builds the report text from `input`, redacted a last time as a whole.
#[must_use]
pub fn render(input: &ReportInput, redactor: &Redactor) -> String {
    let mut out = String::new();
    out.push_str("nomailer problem report\n");
    out.push_str(
        "This file holds counts and technical state only. It contains no email\n\
         addresses, server names, subjects, message text or passwords; lines that\n\
         might have held them were removed automatically. Read it before you send it.\n\n",
    );
    out.push_str("== Application ==\n");
    out.push_str(&format!("Created: {}\n", iso_utc(input.generated_at)));
    out.push_str(&format!("nomailer: {}\n", input.app_version));
    out.push_str(&format!("Core: {}\n", input.core_version));
    out.push_str(&format!("System: {} {}\n\n", input.os, input.arch));

    out.push_str(&format!("== Accounts ({}) ==\n", input.accounts.len()));
    for (i, a) in input.accounts.iter().enumerate() {
        out.push_str(&format!(
            "Account {}: first sync {}, {} folders, {} messages in folders\n",
            i + 1,
            if a.synced { "done" } else { "not yet done" },
            a.mailboxes,
            a.emails
        ));
        let replies = match a.auto_replies_supported {
            Some(true) => "supported",
            Some(false) => "not offered by the server",
            None => "not checked yet",
        };
        out.push_str(&format!("  Automatic replies: {replies}\n"));
        out.push_str(&format!(
            "  Queue: {} waiting, {} in progress, {} failed, most attempts {}\n",
            a.pending, a.in_flight, a.failed, a.max_attempts
        ));
        for f in &a.failures {
            out.push_str(&format!("  Failure: {f}\n"));
        }
    }
    out.push('\n');

    let problems: Vec<&String> = input
        .log_lines
        .iter()
        .filter(|l| l.contains(" ERROR ") || l.contains(" WARN "))
        .collect();
    out.push_str("== Recent warnings and errors ==\n");
    if problems.is_empty() {
        out.push_str("(none)\n");
    }
    for l in problems
        .iter()
        .skip(problems.len().saturating_sub(ERROR_LINES))
    {
        out.push_str(l);
        out.push('\n');
    }
    out.push_str(&format!(
        "\n== Recent log ({} lines) ==\n",
        input.log_lines.len()
    ));
    for l in &input.log_lines {
        out.push_str(l);
        out.push('\n');
    }
    redactor.redact(&out)
}

/// What the report says about each stored account, read from the store.
/// An account whose state cannot be read is reported with zeros.
#[must_use]
pub fn account_summaries<S: Store>(store: &S, accounts: &[Account]) -> Vec<AccountSummary> {
    accounts
        .iter()
        .map(|account| {
            let mailboxes = store.mailboxes(account.id).unwrap_or_default();
            let operations = store.operations(account.id).unwrap_or_default();
            let count =
                |state: OperationState| operations.iter().filter(|o| o.state == state).count();
            AccountSummary {
                synced: account.mail_state.is_some(),
                mailboxes: mailboxes.len(),
                emails: mailboxes
                    .iter()
                    .map(|m| u64::from(m.total.unwrap_or(0)))
                    .sum(),
                auto_replies_supported: store
                    .auto_replies(account.id)
                    .ok()
                    .flatten()
                    .map(|s| s.supported),
                pending: count(OperationState::Pending),
                in_flight: count(OperationState::InFlight),
                failed: count(OperationState::Failed),
                max_attempts: operations.iter().map(|o| o.attempts).max().unwrap_or(0),
                failures: operations
                    .iter()
                    .filter_map(|o| o.last_error.clone())
                    .take(5)
                    .collect(),
            }
        })
        .collect()
}

/// Teaches the redactor what identifies the accounts: each user name, server
/// and account name.
pub fn learn_accounts(redactor: &mut Redactor, accounts: &[Account]) {
    for a in accounts {
        redactor.learn_address(&a.username);
        redactor.learn_url(&a.session_url);
        redactor.learn(&a.name);
    }
}

/// `2026-11-21T10:12:03.123Z` for milliseconds since the Unix epoch.
pub fn iso_utc(millis: i64) -> String {
    let secs = millis.div_euclid(1000);
    let ms = millis.rem_euclid(1000);
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Civil-from-days (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}.{ms:03}Z",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

#[cfg(test)]
#[allow(clippy::unwrap_used)]
mod tests {
    use super::*;

    fn input() -> ReportInput {
        ReportInput {
            generated_at: 0,
            app_version: "1.2.3".into(),
            core_version: "1.2.3".into(),
            os: "macos".into(),
            arch: "aarch64".into(),
            accounts: vec![AccountSummary {
                synced: true,
                mailboxes: 7,
                emails: 120,
                auto_replies_supported: Some(true),
                pending: 1,
                in_flight: 0,
                failed: 1,
                max_attempts: 3,
                failures: vec!["Refused for alice@example.test".into()],
            }],
            log_lines: vec![
                "2026-11-21T10:00:00.000Z INFO sync ok".into(),
                "2026-11-21T10:00:01.000Z ERROR sync could not reach mail.example.test".into(),
            ],
        }
    }

    #[test]
    fn the_report_has_the_expected_parts_and_no_identifying_text() {
        let mut r = Redactor::new();
        r.learn_address("alice@example.test");
        let text = render(&input(), &r);
        for part in [
            "== Application ==",
            "nomailer: 1.2.3",
            "== Accounts (1) ==",
            "Automatic replies: supported",
            "1 waiting, 0 in progress, 1 failed",
            "== Recent warnings and errors ==",
            "ERROR sync could not reach",
            "== Recent log (2 lines) ==",
        ] {
            assert!(text.contains(part), "missing {part}\n{text}");
        }
        for needle in ["alice", "example", "mail."] {
            assert!(!text.contains(needle), "{needle} in\n{text}");
        }
    }

    #[test]
    fn a_report_without_problems_says_so() {
        let mut i = input();
        i.log_lines = vec!["2026-11-21T10:00:00.000Z INFO sync ok".into()];
        let text = render(&i, &Redactor::new());
        assert!(text.contains("(none)"));
    }
}
