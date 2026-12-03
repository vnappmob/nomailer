//! Sign-in profiles and the server's own words when it refuses a sign-in
//! (card p5-12). See "Sign-in profiles and the server's words (card p5-12)"
//! under "P5: IMAP account (early, D33)" in the architecture document.
//!
//! A sign-in profile is a small table shipped with the app, matched on the
//! host name of a server, that says how the provider expects the user to
//! sign in: with an app password, with where to learn how to create one, or
//! with OAuth in the system browser (card ux-62, D84). It is not a provider
//! database (D38): it supplies server settings in one case only, when the
//! MX host of the email domain names Microsoft (D84).

use nomailer_core::backend::mail::MailError;

/// How a provider expects the user to sign in (D78, D84).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignInMethod {
    /// A password generated for one app in the provider's account settings,
    /// not the account's own password.
    AppPassword,
    /// OAuth 2.0 in the system browser, then `XOAUTH2` with an access
    /// token (card ux-62, D84).
    OAuth(&'static OAuthProvider),
}

impl SignInMethod {
    /// The name the shells and the UI use.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AppPassword => "app_password",
            Self::OAuth(_) => "oauth",
        }
    }
}

/// How a provider expects the user to sign in. Every text is a name the UI
/// puts into its own sentences; the UI never compares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SignInProfile {
    /// The provider, as in "Google didn't accept this password" or "Sign in
    /// with Microsoft".
    pub provider_name: &'static str,
    /// The mail service, as in "Gmail needs an app password here".
    pub service_name: &'static str,
    /// The provider's account, as in "not your Google Account password".
    pub account_name: &'static str,
    /// What creating such a password needs, as in "Creating an app password
    /// needs 2-Step Verification"; empty for OAuth.
    pub requirement: &'static str,
    pub method: SignInMethod,
    /// The provider's page on creating the password, or for OAuth the
    /// page of the personal mail service; always `https:`.
    pub help_url: &'static str,
}

const GOOGLE: SignInProfile = SignInProfile {
    provider_name: "Google",
    service_name: "Gmail",
    account_name: "Google Account",
    requirement: "2-Step Verification",
    method: SignInMethod::AppPassword,
    help_url: "https://support.google.com/accounts/answer/185833",
};

const APPLE: SignInProfile = SignInProfile {
    provider_name: "Apple",
    service_name: "iCloud Mail",
    account_name: "Apple Account",
    requirement: "two-factor authentication",
    method: SignInMethod::AppPassword,
    help_url: "https://support.apple.com/en-us/102654",
};

/// The profiles by server host name. Read from the providers' help pages on
/// 2026-12-02 (Google, Apple) and 2026-12-03 (Microsoft); see the
/// architecture document.
const PROFILES: [(&str, &SignInProfile); 7] = [
    ("imap.gmail.com", &GOOGLE),
    ("smtp.gmail.com", &GOOGLE),
    ("imap.mail.me.com", &APPLE),
    ("smtp.mail.me.com", &APPLE),
    ("outlook.office365.com", &MICROSOFT_ANY),
    ("smtp.office365.com", &MICROSOFT_ANY),
    ("smtp-mail.outlook.com", &OUTLOOK_COM),
];

/// The profile of the server at `host`, matched on the whole host name
/// (case and a trailing dot ignored); `None` for any other server. An OAuth
/// profile is returned only when the build has a registered client id
/// ([`oauth_enabled`]); without one the host is treated as any other.
#[must_use]
pub fn profile_for_host(host: &str) -> Option<&'static SignInProfile> {
    profile_for_host_with(host, oauth_enabled())
}

fn profile_for_host_with(host: &str, oauth: bool) -> Option<&'static SignInProfile> {
    let host = host.trim().trim_end_matches('.');
    PROFILES
        .iter()
        .find(|(h, _)| h.eq_ignore_ascii_case(host))
        .map(|(_, p)| *p)
        .filter(|p| oauth || !matches!(p.method, SignInMethod::OAuth(_)))
}

/// The profile of an account from its incoming and outgoing servers: the
/// incoming server's, else the outgoing server's. An OAuth profile needs
/// both servers to be the provider's: the access token goes to both, so a
/// host that only one of them matches (a server list from an autoconfig
/// file or typed settings) never receives one.
#[must_use]
pub fn profile_for_hosts(incoming: &str, outgoing: &str) -> Option<&'static SignInProfile> {
    profile_for_hosts_with(incoming, outgoing, oauth_enabled())
}

fn profile_for_hosts_with(
    incoming: &str,
    outgoing: &str,
    oauth: bool,
) -> Option<&'static SignInProfile> {
    let is_oauth =
        |p: Option<&SignInProfile>| p.is_some_and(|p| matches!(p.method, SignInMethod::OAuth(_)));
    let (i, o) = (
        profile_for_host_with(incoming, oauth),
        profile_for_host_with(outgoing, oauth),
    );
    let profile = i.or(o)?;
    if matches!(profile.method, SignInMethod::OAuth(_)) && !(is_oauth(i) && is_oauth(o)) {
        return None;
    }
    Some(profile)
}

// ---------------------------------------------------------------------------
// OAuth providers (card ux-62, D84)
// ---------------------------------------------------------------------------

/// An OAuth 2.0 provider whose mail servers take `XOAUTH2`, compiled into
/// the app. Endpoints are `https:`.
#[derive(Debug, PartialEq, Eq)]
pub struct OAuthProvider {
    pub authorize_url: &'static str,
    pub token_url: &'static str,
    /// Where an administrator grants consent for the whole organization;
    /// the client id, scopes and redirect are added by
    /// [`OAuthProvider::admin_consent_url`].
    pub admin_consent_endpoint: &'static str,
    /// Scopes asked for at sign-in and at each renewal.
    pub scopes: &'static [&'static str],
    /// Further authorization parameters.
    pub extra: &'static [(&'static str, &'static str)],
    /// The scopes the administrator consents to (without the OpenID ones,
    /// which need no consent).
    pub admin_scopes: &'static [&'static str],
}

impl OAuthProvider {
    /// The client id this build uses: [`MICROSOFT_CLIENT_ID`], or the value
    /// of `NOMAILER_MS_CLIENT_ID` at build time. `None` while it is the
    /// placeholder, so the sign-in is never offered with an id that cannot
    /// work.
    #[must_use]
    pub fn client_id(&self) -> Option<&'static str> {
        configured_client_id(option_env!("NOMAILER_MS_CLIENT_ID"))
    }

    /// The administrator consent address for this app (D84): `organizations`
    /// (not `common`), the client id, the scopes and the redirect.
    #[must_use]
    pub fn admin_consent_url(&self, client_id: &str) -> String {
        let scope = self.admin_scopes.join(" ");
        format!(
            "{}?{}",
            self.admin_consent_endpoint,
            nomailer_core::oauth::form_encode(&[
                ("client_id", client_id),
                ("scope", &scope),
                ("redirect_uri", "http://localhost"),
            ])
        )
    }
}

/// The client id committed to the repository. It is not a secret (RFC 8252
/// section 8.4, D84). Until the maintainers' registration exists it is
/// this placeholder, which Microsoft would refuse (and which
/// [`OAuthProvider::client_id`] never returns), so builds without
/// `NOMAILER_MS_CLIENT_ID` offer no Microsoft sign-in at all.
pub const MICROSOFT_CLIENT_ID: &str = "NOT-REGISTERED-placeholder-client-id";

fn configured_client_id(build_override: Option<&'static str>) -> Option<&'static str> {
    let id = build_override
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or(MICROSOFT_CLIENT_ID);
    (id != MICROSOFT_CLIENT_ID).then_some(id)
}

/// Whether this build can sign in with OAuth: it has a registered client
/// id. Without one the OAuth profiles are never matched, so the app
/// behaves as before card ux-62.
#[must_use]
pub fn oauth_enabled() -> bool {
    MICROSOFT.client_id().is_some()
}

/// Microsoft's identity platform, `common` authority (work, school and
/// personal accounts). Read from Microsoft's documentation on 2026-12-03.
pub static MICROSOFT: OAuthProvider = OAuthProvider {
    authorize_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
    token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
    admin_consent_endpoint: "https://login.microsoftonline.com/organizations/v2.0/adminconsent",
    scopes: &[
        "offline_access",
        "openid",
        "email",
        "profile",
        "https://outlook.office.com/IMAP.AccessAsUser.All",
        "https://outlook.office.com/SMTP.Send",
    ],
    extra: &[("response_mode", "query")],
    admin_scopes: &[
        "https://outlook.office.com/IMAP.AccessAsUser.All",
        "https://outlook.office.com/SMTP.Send",
    ],
};

/// A Microsoft mailbox found by its server host, which both services share.
const MICROSOFT_ANY: SignInProfile = SignInProfile {
    provider_name: "Microsoft",
    service_name: "Microsoft 365 or Outlook.com",
    account_name: "Microsoft account",
    requirement: "",
    method: SignInMethod::OAuth(&MICROSOFT),
    help_url: "https://outlook.live.com",
};

/// A Microsoft 365 (Exchange Online) organization's domain.
const MICROSOFT_365: SignInProfile = SignInProfile {
    provider_name: "Microsoft",
    service_name: "Microsoft 365",
    account_name: "work or school account",
    requirement: "",
    method: SignInMethod::OAuth(&MICROSOFT),
    help_url: "https://outlook.live.com",
};

/// An Outlook.com, Hotmail or Live address.
const OUTLOOK_COM: SignInProfile = SignInProfile {
    provider_name: "Microsoft",
    service_name: "Outlook.com",
    account_name: "Microsoft account",
    requirement: "",
    method: SignInMethod::OAuth(&MICROSOFT),
    help_url: "https://outlook.live.com",
};

/// Servers a profile supplies when the email domain's MX host names the
/// provider (D84, an exception to D38 and D78 for this provider only).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MxMatch {
    pub profile: &'static SignInProfile,
    pub imap: crate::Endpoint,
    pub smtp: crate::Endpoint,
}

/// The MX suffixes of Microsoft's mail, with the profile and the outgoing
/// server each implies. Incoming is `outlook.office365.com:993` for both.
const MX_ROWS: [(&str, &SignInProfile, &str); 2] = [
    (
        ".mail.protection.outlook.com",
        &MICROSOFT_365,
        "smtp.office365.com",
    ),
    (
        ".olc.protection.outlook.com",
        &OUTLOOK_COM,
        "smtp-mail.outlook.com",
    ),
];

/// The OAuth profile and servers for an email domain whose highest-priority
/// MX host ends with one of Microsoft's suffixes; `None` otherwise, and
/// always `None` in a build without a registered client id.
#[must_use]
pub fn profile_for_mx(records: &[nomailer_core::shell::dns::MxRecord]) -> Option<MxMatch> {
    profile_for_mx_with(records, oauth_enabled())
}

fn profile_for_mx_with(
    records: &[nomailer_core::shell::dns::MxRecord],
    oauth: bool,
) -> Option<MxMatch> {
    if !oauth {
        return None;
    }
    let best = records
        .iter()
        .filter(|r| !r.exchange.is_empty() && r.exchange != ".")
        .min_by_key(|r| r.preference)?;
    let host = best
        .exchange
        .trim()
        .trim_end_matches('.')
        .to_ascii_lowercase();
    MX_ROWS.iter().find_map(|(suffix, profile, smtp)| {
        (host.ends_with(suffix) && host.len() > suffix.len()).then(|| MxMatch {
            profile,
            imap: crate::Endpoint {
                host: "outlook.office365.com".into(),
                port: 993,
                security: crate::Security::Tls,
            },
            smtp: crate::Endpoint {
                host: (*smtp).into(),
                port: 587,
                security: crate::Security::StartTls,
            },
        })
    })
}

/// The OAuth provider of an account's servers, `None` for a password
/// account.
#[must_use]
pub fn oauth_provider(profile: Option<&SignInProfile>) -> Option<&'static OAuthProvider> {
    match profile?.method {
        SignInMethod::OAuth(p) => Some(p),
        SignInMethod::AppPassword => None,
    }
}

/// What an OAuth refusal means for the user (D84, "Errors shown to the
/// user"). Decided from `error` and Microsoft's `AADSTS` codes only; the
/// description itself is never shown or logged.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OAuthRefusal {
    /// The organization requires an administrator's approval.
    AdminApproval,
    /// The user cancelled or declined.
    Cancelled,
    /// The grant is no longer good: sign in again.
    SignInAgain,
    /// A fault of the server; may work later.
    Temporary,
    /// Anything else.
    Other,
}

impl OAuthRefusal {
    /// The name the shells and the UI use.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::AdminApproval => "admin_approval",
            Self::Cancelled => "cancelled",
            Self::SignInAgain => "sign_in_again",
            Self::Temporary => "temporary",
            Self::Other => "other",
        }
    }
}

/// `AADSTS` codes that mean an administrator must approve the app (consent
/// policy, admin consent workflow, or an app judged risky).
const ADMIN_CODES: [u64; 6] = [90_094, 90_093, 65_001, 90_095, 900_941, 900_981];

/// The `AADSTS` numbers in an error: the provider's `error_codes` list and
/// any `AADSTS<digits>` in the description.
#[must_use]
pub fn aadsts_codes(error: &nomailer_core::oauth::OAuthError) -> Vec<u64> {
    let mut codes = error.codes.clone();
    if let Some(text) = &error.description {
        let mut rest = text.as_str();
        while let Some(at) = rest.find("AADSTS") {
            rest = &rest[at + 6..];
            let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
            if let Ok(n) = digits.parse::<u64>()
                && !codes.contains(&n)
            {
                codes.push(n);
            }
        }
    }
    codes
}

/// Classifies an error of the authorization or token endpoint.
#[must_use]
pub fn oauth_refusal(error: &nomailer_core::oauth::OAuthError) -> OAuthRefusal {
    use nomailer_core::oauth::ErrorClass;
    let codes = aadsts_codes(error);
    if codes.contains(&65_004) {
        // Also returned after the user sent an admin consent request and
        // chose to go back (D84); the shell tells the two apart by what the
        // attempt before this one ended with.
        return OAuthRefusal::Cancelled;
    }
    if codes.iter().any(|c| ADMIN_CODES.contains(c)) {
        return OAuthRefusal::AdminApproval;
    }
    match error.class() {
        ErrorClass::SignInAgain => OAuthRefusal::SignInAgain,
        ErrorClass::Cancelled => OAuthRefusal::Cancelled,
        ErrorClass::Temporary => OAuthRefusal::Temporary,
        ErrorClass::Other => OAuthRefusal::Other,
    }
}

/// The tenant id of personal Microsoft accounts (Outlook.com, Hotmail,
/// Live), as the `tid` claim of their ID tokens names it.
pub const MICROSOFT_PERSONAL_TENANT: &str = "9188040d-6c67-4c5b-b112-36a304b66dad";

/// The password as it is sent: an app password loses every whitespace
/// character, since providers show it in groups (Google in four groups of
/// four letters) and users paste the spaces with it. Any other password is
/// sent as typed.
#[must_use]
pub fn password_to_send(profile: Option<&SignInProfile>, password: &str) -> String {
    match profile.map(|p| p.method) {
        Some(SignInMethod::AppPassword) => {
            password.chars().filter(|c| !c.is_whitespace()).collect()
        }
        Some(SignInMethod::OAuth(_)) | None => password.to_owned(),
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
#[path = "sign_in_oauth_tests.rs"]
mod oauth_tests;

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
