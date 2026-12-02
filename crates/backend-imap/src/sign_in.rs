//! Sign-in profiles and the server's own words when it refuses a sign-in
//! (card p5-12). See "Sign-in profiles and the server's words (card p5-12)"
//! under "P5: IMAP account (early, D33)" in the architecture document.
//!
//! A sign-in profile is a small table shipped with the app, matched on the
//! host name of a server, that says how the provider expects the user to
//! sign in: today only that it needs an app password, with where to learn
//! how to create one. It is not a provider database (D38): it never supplies
//! server settings, only how to describe the password for servers that
//! discovery or the user already named.

use nomailer_core::backend::mail::MailError;

/// The kind of password a provider expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PasswordKind {
    /// A password generated for one app in the provider's account settings,
    /// not the account's own password.
    AppPassword,
}

impl PasswordKind {
    /// The name the shells and the UI use.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AppPassword => "app_password",
        }
    }
}

/// How a provider expects the user to sign in. Every text is a name the UI
/// puts into its own sentences; the UI never compares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignInProfile {
    /// The provider, as in "Google didn't accept this password".
    pub provider_name: &'static str,
    /// The mail service, as in "Gmail needs an app password here".
    pub service_name: &'static str,
    /// The provider's account, as in "not your Google Account password".
    pub account_name: &'static str,
    /// What creating such a password needs, as in "Creating an app password
    /// needs 2-Step Verification".
    pub requirement: &'static str,
    pub password_kind: PasswordKind,
    /// The provider's page on creating the password; always `https:`.
    pub help_url: &'static str,
}

const GOOGLE: SignInProfile = SignInProfile {
    provider_name: "Google",
    service_name: "Gmail",
    account_name: "Google Account",
    requirement: "2-Step Verification",
    password_kind: PasswordKind::AppPassword,
    help_url: "https://support.google.com/accounts/answer/185833",
};

const APPLE: SignInProfile = SignInProfile {
    provider_name: "Apple",
    service_name: "iCloud Mail",
    account_name: "Apple Account",
    requirement: "two-factor authentication",
    password_kind: PasswordKind::AppPassword,
    help_url: "https://support.apple.com/en-us/102654",
};

/// The profiles by server host name. Read from the providers' help pages on
/// 2026-12-02; see the architecture document.
const PROFILES: [(&str, &SignInProfile); 4] = [
    ("imap.gmail.com", &GOOGLE),
    ("smtp.gmail.com", &GOOGLE),
    ("imap.mail.me.com", &APPLE),
    ("smtp.mail.me.com", &APPLE),
];

/// The profile of the server at `host`, matched on the whole host name
/// (case and a trailing dot ignored); `None` for any other server.
#[must_use]
pub fn profile_for_host(host: &str) -> Option<&'static SignInProfile> {
    let host = host.trim().trim_end_matches('.');
    PROFILES
        .iter()
        .find(|(h, _)| h.eq_ignore_ascii_case(host))
        .map(|(_, p)| *p)
}

/// The profile of an account from its incoming and outgoing servers: the
/// incoming server's, else the outgoing server's.
#[must_use]
pub fn profile_for_hosts(incoming: &str, outgoing: &str) -> Option<&'static SignInProfile> {
    profile_for_host(incoming).or_else(|| profile_for_host(outgoing))
}

/// The password as it is sent: an app password loses every whitespace
/// character, since providers show it in groups (Google in four groups of
/// four letters) and users paste the spaces with it. Any other password is
/// sent as typed.
#[must_use]
pub fn password_to_send(profile: Option<&SignInProfile>, password: &str) -> String {
    match profile.map(|p| p.password_kind) {
        Some(PasswordKind::AppPassword) => {
            password.chars().filter(|c| !c.is_whitespace()).collect()
        }
        None => password.to_owned(),
    }
}

/// A refused sign-in, with what the server said about it when it said
/// something meant for the user. The text may name the account, so it is
/// shown to the user and never logged or written to a report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignInError {
    pub error: MailError,
    pub server_says: Option<String>,
}

impl From<MailError> for SignInError {
    fn from(error: MailError) -> Self {
        Self {
            error,
            server_says: None,
        }
    }
}

/// The longest server text passed on, in characters.
pub const SERVER_TEXT_MAX: usize = 200;

/// A server's text as plain text for the user: control characters become
/// spaces, runs of white space one space, at most [`SERVER_TEXT_MAX`]
/// characters (with an ellipsis when cut). `None` when nothing is left.
#[must_use]
pub fn plain_text(text: &str) -> Option<String> {
    let mut out = String::new();
    let mut space = false;
    for c in text.chars() {
        if c.is_whitespace() || c.is_control() {
            space = !out.is_empty();
            continue;
        }
        if space {
            out.push(' ');
            space = false;
        }
        out.push(c);
    }
    if out.is_empty() {
        return None;
    }
    if out.chars().count() > SERVER_TEXT_MAX {
        out = out.chars().take(SERVER_TEXT_MAX - 1).collect::<String>();
        out.truncate(out.trim_end().len());
        out.push('…');
    }
    Some(out)
}

/// The text of an IMAP `NO` answer to `LOGIN` when it is meant for the user:
/// the `[ALERT]` response code (RFC 3501 section 7.1) or `[AUTHENTICATIONFAILED]`
/// (RFC 5530) followed by text. `refusal` is the error text of `async-imap`
/// 0.12, `code: <code:?>, info: <information:?>`, in which an unknown code
/// stays at the start of the information.
#[must_use]
pub fn imap_server_says(refusal: &str) -> Option<String> {
    let (code, info) = refusal.split_once(", info: ")?;
    let alert = code.trim() == "code: Some(Alert)";
    let info = debug_string(info.trim())?;
    let rest = info.trim_start();
    let (failed, rest) = match rest.strip_prefix('[') {
        Some(after) => {
            let (inner, rest) = after.split_once(']')?;
            (inner.eq_ignore_ascii_case("AUTHENTICATIONFAILED"), rest)
        }
        None => (false, rest),
    };
    if alert || failed {
        plain_text(rest)
    } else {
        None
    }
}

/// The value of `Some("…")` as Rust's `Debug` writes it, unescaped.
fn debug_string(text: &str) -> Option<String> {
    let quoted = text.strip_prefix("Some(\"")?.strip_suffix("\")")?;
    let mut out = String::new();
    let mut chars = quoted.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            'n' | 'r' | 't' | '0' => out.push(' '),
            'u' => {
                let rest: String = chars.by_ref().take_while(|&c| c != '}').collect();
                let hex = rest.strip_prefix('{')?;
                out.push(char::from_u32(u32::from_str_radix(hex, 16).ok()?)?);
            }
            other => out.push(other),
        }
    }
    Some(out)
}

/// The text of an SMTP refusal of `AUTH` (RFC 4954): the reply's lines
/// joined, each without its enhanced status code (RFC 3463, as `5.7.8`).
#[must_use]
pub fn smtp_server_says(lines: &[String]) -> Option<String> {
    let text: Vec<&str> = lines
        .iter()
        .map(|line| {
            let line = line.trim_start();
            match line.split_once(' ') {
                Some((first, rest)) if is_status_code(first) => rest,
                _ if is_status_code(line) => "",
                _ => line,
            }
        })
        .collect();
    plain_text(&text.join(" "))
}

fn is_status_code(word: &str) -> bool {
    let parts: Vec<&str> = word.split('.').collect();
    parts.len() == 3
        && matches!(parts[0], "2" | "4" | "5")
        && parts[1..]
            .iter()
            .all(|p| (1..=3).contains(&p.len()) && p.bytes().all(|b| b.is_ascii_digit()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiles_match_whole_host_names_only() {
        assert_eq!(
            profile_for_host("imap.gmail.com").unwrap().provider_name,
            "Google"
        );
        assert_eq!(
            profile_for_host("SMTP.Gmail.com.").unwrap().provider_name,
            "Google"
        );
        assert_eq!(
            profile_for_host("imap.mail.me.com").unwrap().provider_name,
            "Apple"
        );
        assert_eq!(
            profile_for_host("smtp.mail.me.com").unwrap().service_name,
            "iCloud Mail"
        );
        assert_eq!(profile_for_host("imap.gmail.com.example.test"), None);
        assert_eq!(profile_for_host("xgmail.com"), None);
        assert_eq!(profile_for_host("imap.example.test"), None);
        assert_eq!(
            profile_for_hosts("imap.example.test", "smtp.gmail.com")
                .unwrap()
                .provider_name,
            "Google"
        );
        for (_, p) in PROFILES {
            assert!(p.help_url.starts_with("https://"));
            assert_eq!(p.password_kind.as_str(), "app_password");
        }
    }

    #[test]
    fn only_app_passwords_lose_their_spaces() {
        let google = profile_for_host("imap.gmail.com");
        assert_eq!(
            password_to_send(google, " abcd efgh\tijkl mnop "),
            "abcdefghijklmnop"
        );
        // Apple shows hyphens; they are part of what the user copied and stay.
        let apple = profile_for_host("imap.mail.me.com");
        assert_eq!(
            password_to_send(apple, "abcd-efgh-ijkl-mnop"),
            "abcd-efgh-ijkl-mnop"
        );
        assert_eq!(password_to_send(None, " pass word "), " pass word ");
    }

    #[test]
    fn imap_alert_and_authenticationfailed_texts_are_passed_on() {
        assert_eq!(
            imap_server_says(r#"code: Some(Alert), info: Some("Application-specific password required: https://example.test/help (Failure)")"#)
                .as_deref(),
            Some("Application-specific password required: https://example.test/help (Failure)")
        );
        assert_eq!(
            imap_server_says(
                r#"code: None, info: Some("[AUTHENTICATIONFAILED] Invalid credentials (Failure)")"#
            )
            .as_deref(),
            Some("Invalid credentials (Failure)")
        );
        assert_eq!(
            imap_server_says(
                r#"code: None, info: Some("[authenticationfailed] Say \"hi\"\r\n\u{e9}")"#
            )
            .as_deref(),
            Some("Say \"hi\" é")
        );
        // Other codes and plain refusals carry nothing meant for the user.
        assert_eq!(
            imap_server_says(r#"code: None, info: Some("LOGIN failed")"#),
            None
        );
        assert_eq!(
            imap_server_says(r#"code: None, info: Some("[UNAVAILABLE] later")"#),
            None
        );
        assert_eq!(imap_server_says(r#"code: Some(Alert), info: None"#), None);
        assert_eq!(imap_server_says("unexpected"), None);
    }

    #[test]
    fn smtp_texts_lose_status_codes_and_are_capped() {
        let lines = vec![
            "5.7.9 Application-specific password required. For more information, go to".to_owned(),
            "5.7.9  https://example.test/help?p=x - test".to_owned(),
        ];
        assert_eq!(
            smtp_server_says(&lines).as_deref(),
            Some(
                "Application-specific password required. For more information, go to https://example.test/help?p=x - test"
            )
        );
        assert_eq!(smtp_server_says(&["5.7.8".to_owned()]), None);
        assert_eq!(
            smtp_server_says(&["Authentication failed".to_owned()]).as_deref(),
            Some("Authentication failed")
        );
        let long = plain_text(&"word ".repeat(100)).unwrap();
        assert!(long.chars().count() <= SERVER_TEXT_MAX);
        assert!(long.ends_with('…'));
        assert_eq!(plain_text("\u{1b}[31m red"), Some("[31m red".to_owned()));
    }
}
