//! The OAuth provider record and profile rows (card ux-62, D84).

use nomailer_core::oauth::{OAuthError, form_decode_value};
use nomailer_core::shell::dns::MxRecord;

use super::*;

fn mx(preference: u16, exchange: &str) -> MxRecord {
    MxRecord {
        preference,
        exchange: exchange.into(),
    }
}

#[test]
fn the_placeholder_client_id_is_never_used() {
    assert_eq!(configured_client_id(None), None);
    assert_eq!(configured_client_id(Some("")), None);
    assert_eq!(configured_client_id(Some("  ")), None);
    assert_eq!(configured_client_id(Some(MICROSOFT_CLIENT_ID)), None);
    assert_eq!(
        configured_client_id(Some("11111111-2222-3333-4444-555555555555")),
        Some("11111111-2222-3333-4444-555555555555")
    );
    // The placeholder says what it is.
    assert!(MICROSOFT_CLIENT_ID.starts_with("NOT-REGISTERED"));
}

#[test]
fn the_build_without_a_client_id_offers_no_oauth() {
    // CI builds without NOMAILER_MS_CLIENT_ID: the Microsoft hosts are
    // treated like any other server.
    if option_env!("NOMAILER_MS_CLIENT_ID").is_none() {
        assert!(!oauth_enabled());
        assert_eq!(profile_for_host("outlook.office365.com"), None);
        assert_eq!(
            profile_for_mx(&[mx(0, "contoso-example.mail.protection.outlook.com")]),
            None
        );
    }
    // Password profiles are unaffected.
    assert_eq!(
        profile_for_host("imap.gmail.com").unwrap().provider_name,
        "Google"
    );
}

#[test]
fn microsoft_hosts_match_whole_names() {
    let p = profile_for_host_with("Outlook.Office365.com.", true).unwrap();
    assert_eq!(p.method.as_str(), "oauth");
    assert_eq!(p.provider_name, "Microsoft");
    assert_eq!(p.service_name, "Microsoft 365 or Outlook.com");
    assert_eq!(
        profile_for_host_with("smtp-mail.outlook.com", true)
            .unwrap()
            .service_name,
        "Outlook.com"
    );
    assert!(profile_for_host_with("smtp.office365.com", true).is_some());
    assert_eq!(
        profile_for_host_with("outlook.office365.com.example.test", true),
        None
    );
    assert_eq!(profile_for_host_with("xoutlook.office365.com", true), None);
    assert_eq!(
        oauth_provider(profile_for_host_with("outlook.office365.com", true)),
        Some(&MICROSOFT)
    );
    assert_eq!(
        oauth_provider(profile_for_host_with("imap.gmail.com", true)),
        None
    );
}

#[test]
fn mx_rows_supply_microsofts_servers() {
    let m = profile_for_mx_with(
        &[
            mx(20, "backup.example.test"),
            mx(0, "contoso-example-test.mail.protection.outlook.com."),
        ],
        true,
    )
    .unwrap();
    assert_eq!(m.profile.service_name, "Microsoft 365");
    assert_eq!(m.imap.host, "outlook.office365.com");
    assert_eq!((m.imap.port, m.imap.security), (993, crate::Security::Tls));
    assert_eq!(m.smtp.host, "smtp.office365.com");
    assert_eq!(
        (m.smtp.port, m.smtp.security),
        (587, crate::Security::StartTls)
    );

    let m = profile_for_mx_with(&[mx(2, "hotmail-com.olc.protection.outlook.com")], true).unwrap();
    assert_eq!(m.profile.service_name, "Outlook.com");
    assert_eq!(m.smtp.host, "smtp-mail.outlook.com");

    // Only the highest-priority host counts.
    assert_eq!(
        profile_for_mx_with(
            &[
                mx(0, "filter.example.test"),
                mx(10, "x.mail.protection.outlook.com")
            ],
            true
        ),
        None
    );
    // The suffix alone or a look-alike is not a match.
    assert_eq!(
        profile_for_mx_with(&[mx(0, "mail.protection.outlook.com")], true),
        None
    );
    assert_eq!(
        profile_for_mx_with(&[mx(0, "x.mail.protection.outlook.com.example.test")], true),
        None
    );
    assert_eq!(profile_for_mx_with(&[], true), None);
    // Without a client id, nothing.
    assert_eq!(
        profile_for_mx_with(&[mx(0, "x.mail.protection.outlook.com")], false),
        None
    );
}

#[test]
fn the_admin_consent_address_uses_organizations() {
    let url = MICROSOFT.admin_consent_url("client-1");
    assert!(url.starts_with("https://login.microsoftonline.com/organizations/v2.0/adminconsent?"));
    let query = url.split_once('?').unwrap().1;
    let pairs: Vec<(String, String)> = query
        .split('&')
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap();
            (k.to_owned(), form_decode_value(v).unwrap())
        })
        .collect();
    assert_eq!(
        pairs,
        vec![
            ("client_id".into(), "client-1".into()),
            (
                "scope".into(),
                "https://outlook.office.com/IMAP.AccessAsUser.All https://outlook.office.com/SMTP.Send"
                    .into()
            ),
            ("redirect_uri".into(), "http://localhost".into()),
        ]
    );
}

#[test]
fn the_provider_asks_for_imap_smtp_and_a_refresh_token_only() {
    assert!(MICROSOFT.authorize_url.starts_with("https://"));
    assert!(MICROSOFT.token_url.starts_with("https://"));
    assert!(MICROSOFT.scopes.contains(&"offline_access"));
    assert!(!MICROSOFT.scopes.iter().any(|s| s.contains("POP")));
    assert_eq!(MICROSOFT.extra, &[("response_mode", "query")]);
}

fn err(error: &str, description: Option<&str>, codes: &[u64]) -> OAuthError {
    OAuthError {
        error: error.into(),
        description: description.map(Into::into),
        codes: codes.to_vec(),
    }
}

#[test]
fn refusals_are_mapped_from_codes_never_from_text() {
    for code in [90_094, 90_093, 65_001, 90_095, 900_941, 900_981] {
        let e = err(
            "access_denied",
            Some(&format!("AADSTS{code}: synthetic text. Trace ID: x")),
            &[],
        );
        assert_eq!(oauth_refusal(&e), OAuthRefusal::AdminApproval, "{code}");
    }
    assert_eq!(
        oauth_refusal(&err("consent_required", None, &[65_001])),
        OAuthRefusal::AdminApproval
    );
    assert_eq!(
        oauth_refusal(&err(
            "access_denied",
            Some("AADSTS65004: User declined."),
            &[]
        )),
        OAuthRefusal::Cancelled
    );
    assert_eq!(
        oauth_refusal(&err("access_denied", None, &[])),
        OAuthRefusal::Cancelled
    );
    assert_eq!(
        oauth_refusal(&err(
            "invalid_grant",
            Some("AADSTS700082: expired"),
            &[700_082]
        )),
        OAuthRefusal::SignInAgain
    );
    assert_eq!(
        oauth_refusal(&err("interaction_required", None, &[50_076])),
        OAuthRefusal::SignInAgain
    );
    assert_eq!(
        oauth_refusal(&err("invalid_client", None, &[])),
        OAuthRefusal::Other
    );
    assert_eq!(
        aadsts_codes(&err(
            "x",
            Some("AADSTS50173 and AADSTS50173, AADSTS9"),
            &[1]
        )),
        vec![1, 50_173, 9]
    );
}

#[test]
fn an_oauth_profile_needs_both_servers_to_be_the_providers() {
    // The access token is sent to both servers: one foreign host must not
    // get the account an OAuth profile.
    assert!(profile_for_hosts_with("outlook.office365.com", "smtp.office365.com", true).is_some());
    assert!(
        profile_for_hosts_with("outlook.office365.com", "smtp-mail.outlook.com", true).is_some()
    );
    assert_eq!(
        profile_for_hosts_with("imap.example.test", "smtp.office365.com", true),
        None
    );
    assert_eq!(
        profile_for_hosts_with("outlook.office365.com", "smtp.example.test", true),
        None
    );
    // Password profiles keep matching on either host.
    assert_eq!(
        profile_for_hosts_with("imap.example.test", "smtp.gmail.com", true)
            .unwrap()
            .provider_name,
        "Google"
    );
}
