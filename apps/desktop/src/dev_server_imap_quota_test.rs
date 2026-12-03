//! The mailbox quota of an IMAP account and of a POP3 account (card p5-10,
//! D76) against the IMAP test mailbox, through the shell's real
//! connections. Ignored by default; the variables are those of
//! `dev_server_imap`, and none is printed.
//!
//! It reads the quota through the IMAP backend (`GETQUOTAROOT INBOX`) and
//! again as a POP3 account would, by signing in to the IMAP server on the
//! same host with the same credentials, and checks that the two agree. A
//! mailbox without a limit reports none, and the test passes, saying so.
//! It prints the status (limited, unlimited or unsupported) and the percent; no mail is
//! sent, nothing is written to the server, and no quota is ever set.

use nomailer_backend_imap::{ImapAccount, read_quota_beside};
use nomailer_core::backend::mail::MailBackend;
use nomailer_core::model::QuotaStatus;

use crate::connector::TcpConnector;
use crate::dev_server_imap_test::settings;
use crate::platform::{OsRandom, SystemClock};

fn status_name(s: QuotaStatus) -> &'static str {
    match s {
        QuotaStatus::Limited(_) => "limited",
        QuotaStatus::Unlimited => "unlimited",
        QuotaStatus::Unsupported => "unsupported",
    }
}

#[test]
#[ignore = "needs an IMAP test mailbox"]
fn dev_server_imap_quota() {
    tauri::async_runtime::block_on(async {
        let s = settings();
        let mut backend = ImapAccount::connect(TcpConnector, settings(), OsRandom, SystemClock)
            .await
            .unwrap();
        let through_imap = backend.quota().await.expect("the quota command");
        println!(
            "imap: status={} percent={}",
            status_name(through_imap),
            through_imap.limited().map_or(0, |q| q.percent())
        );

        let beside = read_quota_beside(
            &TcpConnector,
            &s.address.imap.host,
            &s.user,
            s.credential.password().unwrap_or_default(),
        )
        .await
        .expect("the IMAP server beside a POP3 account");
        println!(
            "pop3 beside imap: status={} percent={}",
            status_name(beside),
            beside.limited().map_or(0, |q| q.percent())
        );
        // Usage may move between the two reads; the limit does not.
        assert_eq!(
            through_imap.limited().map(|q| q.hard_limit),
            beside.limited().map(|q| q.hard_limit)
        );
        assert_eq!(
            through_imap == QuotaStatus::Unlimited,
            beside == QuotaStatus::Unlimited
        );
        if through_imap.limited().is_none() {
            println!("the mailbox has no quota limit set; nothing more to check");
        }
    });
}
