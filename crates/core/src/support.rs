//! Report a problem to the support contact (card ux-127, D104).
//!
//! The user describes a problem, may pick it from the problems the app
//! shows, and sends it with the problem report ([`crate::report`]) as an
//! ordinary message from one of their own accounts: through the operation
//! queue and the Outbox like any other (invariant 2), with a copy in Sent.
//! Both shells build the message here, so it is the same everywhere. The
//! report text must already be redacted by the shell; see "P2: report a
//! problem to the support contact" in the architecture document.

use crate::backend::mail::EmailAddress;
use crate::compose::escape_html;
use crate::model::{AccountId, DraftContent, DraftId};
use crate::queue::{self, QueueError};
use crate::shell::{Clock, Random, Store};

/// The name of the attached report, the same as the file Save writes.
pub const REPORT_FILE: &str = "nomailer-problem-report.txt";
/// The subject without a chosen problem.
pub const SUBJECT: &str = "NoMailer problem report";
/// The body when the user wrote nothing.
pub const NO_DESCRIPTION: &str = "(No description)";

/// A problem the app shows, as the report names it: by kind and account
/// number, never by name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProblemKind {
    /// The server refused the account's password or sign-in.
    SignIn,
    /// A message in the Outbox was not sent.
    NotSent,
    /// A calendar or address book server answered with an error.
    ServerError,
}

impl ProblemKind {
    /// From the bridge's name; anything else is "Something else".
    #[must_use]
    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "signIn" => Some(Self::SignIn),
            "notSent" => Some(Self::NotSent),
            "serverError" => Some(Self::ServerError),
            _ => None,
        }
    }

    fn report_text(self) -> &'static str {
        match self {
            Self::SignIn => "sign-in refused",
            Self::NotSent => "message not sent",
            Self::ServerError => "server answered with an error",
        }
    }
}

/// What the user chose in About: the words they saw, and what the report
/// says about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Problem {
    /// As shown in About, for example "Personal can't sign in". It may name
    /// an account by the name the user gave it; it goes into the subject
    /// and body only, which the user reads before sending.
    pub label: String,
    pub kind: ProblemKind,
    /// The account the problem is about, when there is one.
    pub account: Option<AccountId>,
}

/// Everything the message is built from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupportReport {
    /// The support contact.
    pub to: String,
    /// `None` is "Something else".
    pub problem: Option<Problem>,
    /// What happened?, as typed.
    pub description: String,
    /// "NoMailer 0.1.30 on Windows (x86_64)".
    pub app_line: String,
    /// The redacted report text, when the user included it.
    pub report: Option<String>,
}

/// The line that names the app, its version and the system it runs on.
#[must_use]
pub fn app_line(version: &str, system: &str, arch: &str) -> String {
    format!("NoMailer {version} on {system} ({arch})")
}

/// A readable name for `std::env::consts::OS`.
#[must_use]
pub fn system_name(os: &str) -> String {
    match os {
        "macos" => "macOS".to_owned(),
        "windows" => "Windows".to_owned(),
        "linux" => "Linux".to_owned(),
        other => other.to_owned(),
    }
}

/// Whether `address` looks like one email address: `local@domain` with a
/// dot inside the domain, no spaces and no second `@`. The setting is
/// refused otherwise.
#[must_use]
pub fn is_address(address: &str) -> bool {
    let a = address.trim();
    let Some((local, domain)) = a.split_once('@') else {
        return false;
    };
    !local.is_empty()
        && !domain.contains('@')
        && !a
            .chars()
            .any(|c| c.is_whitespace() || c.is_control() || "<>,;\"".contains(c))
        && domain
            .split_once('.')
            .is_some_and(|(head, tail)| !head.is_empty() && !tail.is_empty())
        && !domain.ends_with('.')
        && !domain.contains("..")
}

/// "NoMailer problem report", with the chosen problem after a colon.
#[must_use]
pub fn subject(problem: Option<&Problem>) -> String {
    match problem.map(|p| p.label.trim()).filter(|l| !l.is_empty()) {
        Some(label) => format!("{SUBJECT}: {}", one_line(label)),
        None => SUBJECT.to_owned(),
    }
}

/// The plain-text body: the user's words (or "(No description)"), an empty
/// line, the problem when one was chosen, and the app line.
#[must_use]
pub fn body_text(report: &SupportReport) -> String {
    let description = report.description.trim();
    let mut out = String::new();
    out.push_str(if description.is_empty() {
        NO_DESCRIPTION
    } else {
        description
    });
    out.push_str("\n\n");
    if let Some(p) = report
        .problem
        .as_ref()
        .filter(|p| !p.label.trim().is_empty())
    {
        out.push_str(&format!("Problem: {}\n", one_line(p.label.trim())));
    }
    out.push_str(&report.app_line);
    out
}

/// The body as the composer keeps a plain-text draft (D96): one paragraph
/// per line, an empty paragraph for an empty line.
#[must_use]
pub fn body_paragraphs(text: &str) -> String {
    text.replace("\r\n", "\n")
        .split('\n')
        .map(|line| format!("<p>{}</p>", escape_html(line)))
        .collect()
}

/// The report's number for `account`, as in the report: 1 for the first
/// of `accounts`, the stored accounts in the store's order.
#[must_use]
pub fn account_number(accounts: &[AccountId], account: AccountId) -> Option<usize> {
    accounts.iter().position(|a| *a == account).map(|i| i + 1)
}

/// The report text with "Reported problem: account 2, sign-in refused"
/// first when a problem was chosen. Names nothing but the number.
#[must_use]
pub fn attachment_text(report: &str, problem: Option<&Problem>, accounts: &[AccountId]) -> String {
    let Some(p) = problem else {
        return report.to_owned();
    };
    let line = match p.account.and_then(|a| account_number(accounts, a)) {
        Some(n) => format!("Reported problem: account {n}, {}\n", p.kind.report_text()),
        None => format!("Reported problem: {}\n", p.kind.report_text()),
    };
    format!("{line}{report}")
}

/// The text Save to file… writes: what happened and About above the
/// report. The shell redacts all of it before writing.
#[must_use]
pub fn file_text(problem: Option<&Problem>, description: &str, report: Option<&str>) -> String {
    let description = description.trim();
    let mut out = String::from("What happened?\n");
    out.push_str(if description.is_empty() {
        NO_DESCRIPTION
    } else {
        description
    });
    out.push_str("\n\nAbout: ");
    out.push_str(
        problem
            .map(|p| p.label.trim())
            .filter(|l| !l.is_empty())
            .unwrap_or("Something else"),
    );
    out.push('\n');
    if let Some(r) = report {
        out.push('\n');
        out.push_str(r);
    }
    out
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Builds the message and queues it for sending from `account`: a new
/// draft, the report as an attachment, and the send, through the queue like
/// any message. Returns the draft, which the Outbox lists until it is sent.
/// A draft left half made by a failure is discarded.
///
/// # Errors
///
/// Fails if the address is not one, the account has no sending identity,
/// the report is too large for the account, or the store fails.
pub fn queue_report<S: Store, R: Random, C: Clock>(
    store: &S,
    random: &R,
    clock: &C,
    account: AccountId,
    report: &SupportReport,
    attachment_limit: usize,
) -> Result<DraftId, QueueError> {
    if !is_address(&report.to) {
        return Err(QueueError::Invalid(
            "The support contact is not an email address. Change it in Settings, Diagnostics."
                .into(),
        ));
    }
    let draft = queue::create_draft(store, random, clock, account)?;
    let made = (|| {
        let identity = store.draft(draft)?.and_then(|d| d.content.identity);
        if let Some(text) = &report.report {
            queue::add_attachment_within(
                store,
                clock,
                draft,
                REPORT_FILE,
                text.as_bytes(),
                attachment_limit,
            )?;
        }
        let content = DraftContent {
            identity,
            to: vec![EmailAddress {
                name: Some("Support".to_owned()),
                email: report.to.trim().to_owned(),
            }],
            subject: subject(report.problem.as_ref()),
            body_html: body_paragraphs(&body_text(report)),
            plain_text: true,
            ..DraftContent::default()
        };
        queue::send_draft(store, clock, draft, content)
    })();
    match made {
        Ok(()) => Ok(draft),
        Err(e) => {
            let _ = queue::discard_draft(store, clock, draft);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(kind: ProblemKind, account: Option<i64>) -> Problem {
        Problem {
            label: "Personal can\u{2019}t sign in".into(),
            kind,
            account: account.map(AccountId),
        }
    }

    fn report(description: &str, problem: Option<Problem>) -> SupportReport {
        SupportReport {
            to: "support@example.test".into(),
            problem,
            description: description.into(),
            app_line: app_line("0.1.30", "Windows", "x86_64"),
            report: Some("NoMailer problem report\n".into()),
        }
    }

    #[test]
    fn subject_names_the_chosen_problem() {
        assert_eq!(subject(None), "NoMailer problem report");
        let p = problem(ProblemKind::SignIn, Some(2));
        assert_eq!(
            subject(Some(&p)),
            "NoMailer problem report: Personal can\u{2019}t sign in"
        );
        let blank = Problem {
            label: " \n ".into(),
            ..p.clone()
        };
        assert_eq!(subject(Some(&blank)), "NoMailer problem report");
        let two_lines = Problem {
            label: "A\nB".into(),
            ..p
        };
        assert_eq!(subject(Some(&two_lines)), "NoMailer problem report: A B");
    }

    #[test]
    fn body_has_the_description_the_problem_and_the_app() {
        let r = report(
            "  Messages stay in the Outbox.\nI restarted once.  ",
            Some(problem(ProblemKind::NotSent, None)),
        );
        assert_eq!(
            body_text(&r),
            "Messages stay in the Outbox.\nI restarted once.\n\nProblem: Personal can\u{2019}t sign in\nNoMailer 0.1.30 on Windows (x86_64)"
        );
    }

    #[test]
    fn an_empty_description_says_so() {
        assert_eq!(
            body_text(&report(" \n", None)),
            "(No description)\n\nNoMailer 0.1.30 on Windows (x86_64)"
        );
    }

    #[test]
    fn paragraphs_escape_and_keep_empty_lines() {
        assert_eq!(
            body_paragraphs("a <b>\r\n\nc & d"),
            "<p>a &lt;b&gt;</p><p></p><p>c &amp; d</p>"
        );
        assert_eq!(
            crate::compose::plain_draft_text(&body_paragraphs("one\n\ntwo"), None).trim_end(),
            "one\n\ntwo"
        );
    }

    #[test]
    fn the_attachment_numbers_the_account_and_never_names_it() {
        let accounts = [AccountId(7), AccountId(9)];
        let p = problem(ProblemKind::SignIn, Some(9));
        let text = attachment_text("REPORT", Some(&p), &accounts);
        assert_eq!(text, "Reported problem: account 2, sign-in refused\nREPORT");
        assert!(!text.contains("Personal"));
        let unknown = problem(ProblemKind::ServerError, Some(1));
        assert_eq!(
            attachment_text("R", Some(&unknown), &accounts),
            "Reported problem: server answered with an error\nR"
        );
        assert_eq!(attachment_text("R", None, &accounts), "R");
    }

    #[test]
    fn the_file_has_what_happened_and_about_above_the_report() {
        assert_eq!(
            file_text(None, "", Some("REPORT")),
            "What happened?\n(No description)\n\nAbout: Something else\n\nREPORT"
        );
        let p = problem(ProblemKind::SignIn, Some(1));
        assert_eq!(
            file_text(Some(&p), "x", None),
            "What happened?\nx\n\nAbout: Personal can\u{2019}t sign in\n"
        );
    }

    #[test]
    fn addresses_are_checked() {
        for good in ["support@example.test", " a.b+c@mail.example.test "] {
            assert!(is_address(good), "{good}");
        }
        for bad in [
            "",
            "support",
            "support@",
            "@example.test",
            "support@example",
            "a@b@example.test",
            "a b@example.test",
            "Support <s@example.test>",
            "s@example.test, t@example.test",
            "s@.test",
            "s@example.",
            "s@example..test",
        ] {
            assert!(!is_address(bad), "{bad}");
        }
    }

    #[test]
    fn problem_kinds_parse_from_the_bridge() {
        assert_eq!(ProblemKind::parse("signIn"), Some(ProblemKind::SignIn));
        assert_eq!(ProblemKind::parse("notSent"), Some(ProblemKind::NotSent));
        assert_eq!(
            ProblemKind::parse("serverError"),
            Some(ProblemKind::ServerError)
        );
        assert_eq!(ProblemKind::parse("other"), None);
        assert_eq!(system_name("windows"), "Windows");
        assert_eq!(system_name("macos"), "macOS");
    }
}
