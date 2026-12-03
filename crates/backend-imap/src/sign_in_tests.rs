//! Refused sign-ins on the host names of the sign-in profiles (card p5-12),
//! against the synthetic transcripts `fixtures/signin-*`: the server's text
//! reaches the caller, an app password is sent without spaces, and other
//! refusals carry no text.

use std::time::Duration;

use nomailer_core::backend::mail::MailError;
use nomailer_core::shell::{Clock, Random};

use crate::mock::MockStream;
use crate::sign_in::{password_to_send, profile_for_hosts};
use crate::smtp::mock::SmtpMock;
use crate::test_connector::TestConnector;
use crate::{AccountAddress, ImapAccount, ImapSettings};

struct Fixed;
impl Random for Fixed {
    fn fill_bytes(&self, buf: &mut [u8]) {
        buf.fill(7);
    }
}
impl Clock for Fixed {
    fn now_unix_millis(&self) -> i64 {
        1_795_338_300_000
    }
    async fn sleep(&self, _: Duration) {}
}

/// Settings as the shell builds them: the typed password passed through the
/// profile of the servers.
fn settings(url: &str, typed: &str) -> ImapSettings {
    let address = AccountAddress::parse(url).unwrap();
    let profile = profile_for_hosts(&address.imap.host, &address.smtp.host);
    ImapSettings {
        address,
        user: "user@example.test".into(),
        credential: crate::Credential::Password(password_to_send(profile, typed)),
        name: None,
    }
}

const GOOGLE: &str =
    "imaps://imap.gmail.com:993/?smtp=submission://smtp.gmail.com:587&address=user%40example.test";
const APPLE: &str = "imaps://imap.mail.me.com:993/?smtp=submission://smtp.mail.me.com:587&address=user%40example.test";

#[tokio::test]
async fn google_imap_alert_is_passed_on_and_the_app_password_loses_its_spaces() {
    let imap = MockStream::from_transcript(include_str!("../fixtures/signin-google.imap"));
    let connector = TestConnector::both(imap.clone(), SmtpMock::from_transcript(""));
    let err = ImapAccount::connect_reporting(
        connector,
        settings(GOOGLE, "abcd efgh ijkl mnop"),
        Fixed,
        Fixed,
    )
    .await
    .err()
    .unwrap();
    assert_eq!(err.error, MailError::Authentication);
    assert_eq!(
        err.server_says.as_deref(),
        Some(
            "Application-specific password required: https://support.google.com/accounts/answer/185833 (Failure)"
        )
    );
    assert!(imap.remaining().is_empty());
}

#[tokio::test]
async fn google_smtp_refusal_text_is_passed_on_without_status_codes() {
    let smtp = SmtpMock::from_transcript(include_str!("../fixtures/signin-google.smtp"));
    let connector = TestConnector::smtp(smtp.clone());
    let s = settings(GOOGLE, " abcd efgh ijkl mnop ");
    let err = crate::smtp::check_reporting(&connector, &s.address.smtp, &s.user, &s.credential)
        .await
        .unwrap_err();
    assert_eq!(err.error, MailError::Authentication);
    assert_eq!(
        err.server_says.as_deref(),
        Some(
            "Application-specific password required. For more information, go to https://support.google.com/mail/?p=InvalidSecondFactor synthetic"
        )
    );
    // The password never appears in what was sent, only its base64 form.
    assert!(smtp.sent().iter().all(|l| !l.contains("abcdefghijklmnop")));
}

#[tokio::test]
async fn apple_authenticationfailed_is_passed_on_and_hyphens_stay() {
    let imap = MockStream::from_transcript(include_str!("../fixtures/signin-apple.imap"));
    let connector = TestConnector::both(imap.clone(), SmtpMock::from_transcript(""));
    let err = ImapAccount::connect_reporting(
        connector,
        settings(APPLE, "abcd-efgh-ijkl-mnop"),
        Fixed,
        Fixed,
    )
    .await
    .err()
    .unwrap();
    assert_eq!(err.error, MailError::Authentication);
    assert_eq!(err.server_says.as_deref(), Some("Authentication failed."));

    let smtp = SmtpMock::from_transcript(include_str!("../fixtures/signin-apple.smtp"));
    let connector = TestConnector::smtp(smtp);
    let s = settings(APPLE, "abcd-efgh-ijkl-mnop");
    let err = crate::smtp::check_reporting(&connector, &s.address.smtp, &s.user, &s.credential)
        .await
        .unwrap_err();
    assert_eq!(err.error, MailError::Authentication);
    assert_eq!(
        err.server_says.as_deref(),
        Some("Authentication credentials invalid")
    );
}

#[tokio::test]
async fn a_plain_refusal_or_a_temporary_one_carries_no_text() {
    let plain = "S: * OK ready\nC: LOGIN \"user@example.test\" \"pw\"\nS: {tag} NO LOGIN failed for user@example.test\n";
    let url = "imaps://imap.example.test/?smtp=submissions://smtp.example.test&address=user%40example.test";
    let connector = TestConnector::both(
        MockStream::from_transcript(plain),
        SmtpMock::from_transcript(""),
    );
    let err = ImapAccount::connect_reporting(connector, settings(url, "pw"), Fixed, Fixed)
        .await
        .err()
        .unwrap();
    assert_eq!(err.error, MailError::Authentication);
    assert_eq!(err.server_says, None);

    let busy = "S: * OK ready\nC: LOGIN \"user@example.test\" \"pw\"\nS: {tag} NO [UNAVAILABLE] [ALERT] try later\n";
    let connector = TestConnector::both(
        MockStream::from_transcript(busy),
        SmtpMock::from_transcript(""),
    );
    let err = ImapAccount::connect_reporting(connector, settings(url, "pw"), Fixed, Fixed)
        .await
        .err()
        .unwrap();
    assert!(matches!(err.error, MailError::Network(_)));
    assert_eq!(err.server_says, None);
}
