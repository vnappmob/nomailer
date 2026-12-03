//! The mailbox quota of an account that has no IMAP backend of its own: a
//! POP3 account asks the IMAP server on the same host (card p5-10, D76).

use nomailer_core::backend::mail::{MailBackend, MailError};
use nomailer_core::model::QuotaStatus;

use crate::{Beside, Endpoint, ImapMailBackend, Security, StreamConnector};

/// The ports tried, in order: implicit TLS, then `STARTTLS`. There is no
/// unencrypted mode, as for every connection in this crate.
const ENDPOINTS: [(u16, Security); 2] = [(993, Security::Tls), (143, Security::StartTls)];

/// Signs in to the IMAP server on `host` with the given credentials, reads
/// the quota of `INBOX` and signs out. Nothing else is read or written.
///
/// `Unlimited` when the server offers quota but sets no limit,
/// `Unsupported` when it reports no quota, and when it refuses the
/// credentials (the account's POP3 login need not work on its IMAP
/// service); a network error, which may be temporary, is returned so
/// that the caller keeps what it stored.
///
/// # Errors
///
/// [`MailError::Network`] when neither port can be reached and secured, or
/// when the connection fails while reading.
pub async fn read_quota_beside<C: StreamConnector>(
    connector: &C,
    host: &str,
    user: &str,
    password: &str,
) -> Result<QuotaStatus, MailError> {
    let mut last = MailError::Network("no IMAP server".into());
    for (port, security) in ENDPOINTS {
        let endpoint = Endpoint {
            host: host.to_owned(),
            port,
            security,
        };
        // Either port may be dropped by a firewall; each costs a short
        // wait, not the shell's general connect timeout (card p2-36).
        let credential = crate::Credential::Password(password.to_owned());
        match ImapMailBackend::connect(&Beside(connector), &endpoint, user, &credential).await {
            Ok(mut backend) => {
                let quota = backend.quota().await;
                backend.logout().await;
                return quota;
            }
            Err(e @ MailError::Network(_)) => last = e,
            // Refused, or unusable: there is no quota to show.
            Err(_) => return Ok(QuotaStatus::Unsupported),
        }
    }
    Err(last)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mock::MockStream;
    use crate::test_connector::TestConnector;

    const TRANSCRIPT: &str = "S: * OK ready\n\
        C: LOGIN \"user@example.test\" \"synthetic-password\"\n\
        S: {tag} OK Logged in\n\
        C: CAPABILITY\n\
        S: * CAPABILITY IMAP4rev1 QUOTA\n\
        S: {tag} OK done\n\
        C: GETQUOTAROOT \"INBOX\"\n\
        S: * QUOTAROOT INBOX \"\"\n\
        S: * QUOTA \"\" (STORAGE 2048 10240)\n\
        S: {tag} OK done\n\
        C: LOGOUT\n\
        S: * BYE bye\n\
        S: {tag} OK done\n";

    fn connector(transcript: &str) -> (TestConnector, MockStream) {
        let imap = MockStream::from_transcript(transcript);
        (
            TestConnector {
                imap: Some(imap.clone()),
                ..TestConnector::default()
            },
            imap,
        )
    }

    #[tokio::test]
    async fn the_quota_is_read_with_the_accounts_own_login_and_the_session_closed() {
        let (c, imap) = connector(TRANSCRIPT);
        let q = read_quota_beside(
            &c,
            "mail.example.test",
            "user@example.test",
            "synthetic-password",
        )
        .await
        .unwrap()
        .limited()
        .unwrap();
        assert_eq!((q.used, q.hard_limit), (2048 * 1024, 10240 * 1024));
        assert!(imap.remaining().is_empty());
    }

    #[tokio::test]
    async fn a_refused_login_is_no_quota() {
        let (c, _) = connector(
            "S: * OK ready\nC: LOGIN \"user@example.test\" \"synthetic-password\"\n\
             S: {tag} NO [AUTHENTICATIONFAILED] no\n",
        );
        let q = read_quota_beside(
            &c,
            "mail.example.test",
            "user@example.test",
            "synthetic-password",
        )
        .await;
        assert_eq!(q.unwrap(), QuotaStatus::Unsupported);
    }

    #[tokio::test]
    async fn an_unreachable_server_is_a_network_error_so_the_stored_quota_stays() {
        let c = TestConnector::default();
        let q = read_quota_beside(
            &c,
            "mail.example.test",
            "user@example.test",
            "synthetic-password",
        )
        .await;
        assert!(matches!(q, Err(MailError::Network(_))));
    }

    /// A POP3 host that drops packets to both IMAP ports gives up after a
    /// short wait per port (card p2-36), not after the shell's general
    /// connect timeout twice.
    #[tokio::test(start_paused = true)]
    async fn ports_that_drop_packets_give_up_within_the_beside_limit() {
        use crate::test_connector::Blackhole;
        let started = tokio::time::Instant::now();
        let read = read_quota_beside(
            &Blackhole,
            "mail.example.test",
            "user@example.test",
            "synthetic-password",
        );
        let q = tokio::time::timeout(std::time::Duration::from_secs(120), read)
            .await
            .expect("the quota read never gave up");
        assert!(matches!(q, Err(MailError::Network(_))));
        assert!(started.elapsed() <= 2 * crate::BESIDE_CONNECT_TIMEOUT);
    }
}
