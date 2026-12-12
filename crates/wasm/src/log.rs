//! The web shell's diagnostic log: the last lines in the module's memory,
//! for the problem report. Nothing reaches browser storage or the console,
//! and the log is gone when the tab closes. Every line is redacted before it
//! is kept (invariant 8), as the desktop's log file is. See the architecture
//! document, "P4: web parity: Settings, automatic replies, rules and the
//! problem report".

use std::cell::RefCell;
use std::collections::VecDeque;

use nomailer_core::model::Account;
use nomailer_core::redact::Redactor;
use nomailer_core::report::{LOG_LINES, iso_utc, learn_accounts};
use nomailer_core::shell::Clock;
use nomailer_core::shell::log::{Level, Log};

use crate::shell::BrowserClock;

/// Longest line kept, in characters, as on the desktop.
const MAX_LINE: usize = 400;

#[derive(Default)]
pub struct MemoryLog {
    lines: RefCell<VecDeque<String>>,
    redactor: RefCell<Redactor>,
}

impl MemoryLog {
    /// Teaches the redactor what identifies an account, before a line about
    /// it is written.
    pub fn learn_account(&self, account: &Account) {
        learn_accounts(
            &mut self.redactor.borrow_mut(),
            std::slice::from_ref(account),
        );
    }

    /// A copy of the redactor, for the report.
    pub fn redactor(&self) -> Redactor {
        self.redactor.borrow().clone()
    }

    /// The kept lines, oldest first.
    pub fn recent_lines(&self) -> Vec<String> {
        self.lines.borrow().iter().cloned().collect()
    }
}

impl Log for MemoryLog {
    fn log(&self, level: Level, target: &str, message: &str) {
        let flat: String = message
            .chars()
            .map(|c| {
                if nomailer_core::redact::is_line_break(c) {
                    ' '
                } else {
                    c
                }
            })
            .take(MAX_LINE)
            .collect();
        let target: String = target.chars().filter(char::is_ascii_alphanumeric).collect();
        let stamp = iso_utc(BrowserClock.now_unix_millis());
        let line = self
            .redactor
            .borrow()
            .redact(&format!("{stamp} {} {target} {flat}", level.label()));
        let mut lines = self.lines.borrow_mut();
        lines.push_back(line);
        while lines.len() > LOG_LINES {
            lines.pop_front();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use nomailer_core::model::AccountId;

    fn account() -> Account {
        Account {
            owner_email: None,
            colour: None,
            paired_with: None,
            paired_secret: false,
            in_pane: true,
            parent: None,
            remote_account: None,
            id: AccountId(1),
            name: "alice@example.test".into(),
            session_url: "https://mail.example.test/jmap".into(),
            username: "alice@example.test".into(),
            mail_state: None,
        }
    }

    #[test]
    fn lines_are_redacted_flattened_and_capped() {
        crate::shell::tests::set_now(0);
        let log = MemoryLog::default();
        log.learn_account(&account());
        log.log(
            Level::Warn,
            "sync",
            "failed for alice@example.test at mail.example.test\nsecond\u{2028}password=hunter2",
        );
        let lines = log.recent_lines();
        assert_eq!(lines.len(), 1);
        assert!(lines[0].starts_with("1970-01-01T00:00:00.000Z WARN sync failed for"));
        for needle in ["alice", "example", "hunter2", "mail.", "\n", "\u{2028}"] {
            assert!(!lines[0].contains(needle), "{needle}: {}", lines[0]);
        }
        for i in 0..(LOG_LINES + 5) {
            log.log(Level::Info, "queue", &format!("line {i}"));
        }
        let lines = log.recent_lines();
        assert_eq!(lines.len(), LOG_LINES);
        assert!(
            lines
                .last()
                .unwrap()
                .ends_with(&format!("line {}", LOG_LINES + 4))
        );
        log.log(Level::Info, "queue", &"x".repeat(5000));
        assert!(log.recent_lines().last().unwrap().chars().count() < MAX_LINE + 50);
    }
}
