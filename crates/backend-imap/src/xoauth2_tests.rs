//! `XOAUTH2` on IMAP and SMTP (card ux-62, D84), against hand-written
//! transcripts in `fixtures/xoauth2-*`. Exchange Online's real replies are
//! unverified until a recorded session from a test tenant replaces them.

use nomailer_core::backend::mail::{MailBackend, MailError};

use crate::mock::MockStream;
use crate::smtp::mock::SmtpMock;
use crate::test_connector::TestConnector;
use crate::{Credential, Endpoint, ImapMailBackend, Security};

const USER: &str = "user@example.test";
const TOKEN: &str = "synthetic-access-token";
const PAYLOAD: &str =
    "dXNlcj11c2VyQGV4YW1wbGUudGVzdAFhdXRoPUJlYXJlciBzeW50aGV0aWMtYWNjZXNzLXRva2VuAQE=";

fn bearer() -> Credential {
    Credential::Bearer(TOKEN.into())
}

fn imap_endpoint(security: Security) -> Endpoint {
    Endpoint {
        host: "imap.example.test".into(),
        port: if security == Security::Tls { 993 } else { 143 },
        security,
    }
}

fn smtp_endpoint() -> Endpoint {
    Endpoint {
        host: "smtp.example.test".into(),
        port: 587,
        security: Security::Tls,
    }
}

#[test]
fn the_transcripts_carry_the_payload_of_the_documented_string() {
    let payload = crate::credential::xoauth2_payload(USER, TOKEN).unwrap();
    assert_eq!(nomailer_core::mime::base64(&payload), PAYLOAD);
}

#[tokio::test]
async fn imap_authenticate_xoauth2_succeeds() {
    let stream = MockStream::from_transcript(include_str!("../fixtures/xoauth2-ok.imap"));
    let b = ImapMailBackend::login(stream.clone(), USER, &bearer())
        .await
        .unwrap();
    assert!(b.capabilities().mailboxes);
    assert!(stream.remaining().is_empty());
}

#[tokio::test]
async fn imap_xoauth2_after_starttls_asks_for_capabilities_again() {
    let stream = MockStream::from_transcript(include_str!("../fixtures/xoauth2-starttls.imap"));
    let connector = TestConnector {
        imap: Some(stream.clone()),
        ..TestConnector::default()
    };
    ImapMailBackend::connect(
        &connector,
        &imap_endpoint(Security::StartTls),
        USER,
        &bearer(),
    )
    .await
    .unwrap();
    assert!(stream.remaining().is_empty());
}

#[tokio::test]
async fn imap_refusal_answers_the_error_challenge_and_keeps_no_text() {
    let stream = MockStream::from_transcript(include_str!("../fixtures/xoauth2-refused.imap"));
    let connector = TestConnector {
        imap: Some(stream.clone()),
        ..TestConnector::default()
    };
    let err = ImapMailBackend::connect_reporting(
        &connector,
        &imap_endpoint(Security::Tls),
        USER,
        &bearer(),
    )
    .await
    .unwrap_err();
    assert_eq!(err.error, MailError::Authentication);
    // "AUTHENTICATE failed." carries no ALERT or AUTHENTICATIONFAILED code.
    assert_eq!(err.server_says, None);
    assert!(stream.remaining().is_empty());
}

#[tokio::test]
async fn imap_server_without_xoauth2_never_receives_the_token() {
    let stream = MockStream::from_transcript(include_str!("../fixtures/xoauth2-not-offered.imap"));
    let err = ImapMailBackend::login(stream.clone(), USER, &bearer())
        .await
        .unwrap_err();
    assert!(matches!(err, MailError::Unsupported(_)), "{err:?}");
    assert!(stream.remaining().is_empty());
}

#[tokio::test]
async fn imap_token_with_a_line_break_is_never_sent() {
    let stream = MockStream::from_transcript(
        "S: * OK ready\nC: CAPABILITY\nS: * CAPABILITY IMAP4rev1 AUTH=XOAUTH2\nS: {tag} OK done\n",
    );
    let err = ImapMailBackend::login(stream, USER, &Credential::Bearer("a\r\nb".into()))
        .await
        .unwrap_err();
    assert!(matches!(err, MailError::Unsupported(_)), "{err:?}");
}

#[tokio::test]
async fn smtp_auth_xoauth2_succeeds() {
    let mock = SmtpMock::from_transcript(include_str!("../fixtures/xoauth2-ok.smtp"));
    let connector = TestConnector::smtp(mock.clone());
    crate::smtp::check(&connector, &smtp_endpoint(), USER, &bearer())
        .await
        .unwrap();
    assert!(mock.remaining().is_empty());
    assert!(
        mock.sent()
            .iter()
            .any(|l| l == &format!("AUTH XOAUTH2 {PAYLOAD}"))
    );
}

#[tokio::test]
async fn smtp_refusal_with_a_json_challenge_is_an_authentication_error() {
    let mock = SmtpMock::from_transcript(include_str!("../fixtures/xoauth2-refused.smtp"));
    let connector = TestConnector::smtp(mock.clone());
    let err = crate::smtp::check_reporting(&connector, &smtp_endpoint(), USER, &bearer())
        .await
        .unwrap_err();
    assert_eq!(err.error, MailError::Authentication);
    assert_eq!(
        err.server_says.as_deref(),
        Some("Authentication unsuccessful")
    );
    assert!(mock.remaining().is_empty());
    // The empty line answered the challenge.
    assert_eq!(mock.sent().last().map(String::as_str), Some(""));
}

#[tokio::test]
async fn smtp_auth_turned_off_is_not_a_wrong_token() {
    let mock = SmtpMock::from_transcript(include_str!("../fixtures/xoauth2-disabled.smtp"));
    let connector = TestConnector::smtp(mock.clone());
    let err = crate::smtp::check_reporting(&connector, &smtp_endpoint(), USER, &bearer())
        .await
        .unwrap_err();
    assert_eq!(
        err.error,
        MailError::Rejected(crate::smtp::SMTP_AUTH_DISABLED.into())
    );
    let said = err.server_says.unwrap();
    assert!(said.starts_with("Authentication unsuccessful, SmtpClientAuthentication"));
    assert!(!said.contains("5.7.139"));
}

#[tokio::test]
async fn smtp_server_without_xoauth2_never_receives_the_token() {
    let mock = SmtpMock::from_transcript(include_str!("../fixtures/xoauth2-not-offered.smtp"));
    let connector = TestConnector::smtp(mock.clone());
    let err = crate::smtp::check(&connector, &smtp_endpoint(), USER, &bearer())
        .await
        .unwrap_err();
    assert!(matches!(err, MailError::Unsupported(_)), "{err:?}");
    assert!(!mock.sent().iter().any(|l| l.contains(PAYLOAD)));
}

#[tokio::test]
async fn a_password_is_never_sent_with_xoauth2() {
    // A server offering both: the password still goes with PLAIN/LOGIN.
    let mock = SmtpMock::from_transcript(
        "S: 220 ready\nC: EHLO [127.0.0.1]\nS: 250-hi\nS: 250 AUTH LOGIN XOAUTH2\n\
         C: AUTH LOGIN\nS: 334 VXNlcm5hbWU6\nC: dXNlckBleGFtcGxlLnRlc3Q=\nS: 334 UGFzc3dvcmQ6\n\
         C: cHc=\nS: 235 ok\nC: QUIT\nS: 221 bye\n",
    );
    let connector = TestConnector::smtp(mock.clone());
    crate::smtp::check(
        &connector,
        &smtp_endpoint(),
        USER,
        &Credential::Password("pw".into()),
    )
    .await
    .unwrap();
    assert!(mock.remaining().is_empty());
}
