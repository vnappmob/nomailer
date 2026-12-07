//! Tests of the write side, the account and the inbox watch, against the
//! hand-written transcripts in `fixtures/`.

use std::time::Duration;

use nomailer_core::backend::mail::{
    EmailAddress, EmailChange, Keyword, MailChanges, MailError, RemoteEmailId, RemoteMailboxId,
};
use nomailer_core::backend::submit::{
    Earlier, Folders, MailSubmission, OutgoingMessage, OutgoingReport, RemoteIdentityId,
    WriteCheckpoint,
};
use nomailer_core::shell::{Clock, Random};

use crate::mock::MockStream;
use crate::smtp::mock::SmtpMock;
use crate::test_connector::{TestConnector, TestStream};
use crate::{
    AccountAddress, Endpoint, ImapAccount, ImapMailBackend, ImapSettings, Security, WatchEvent,
};

const USER: &str = "user@example.test";
const PASSWORD: &str = "test-password";

fn imap_endpoint(security: Security) -> Endpoint {
    Endpoint {
        host: "imap.example.test".into(),
        port: if security == Security::Tls { 993 } else { 143 },
        security,
    }
}

async fn open(transcript: &str) -> (ImapMailBackend<TestStream>, MockStream) {
    let mock = MockStream::from_transcript(transcript);
    let connector = TestConnector {
        imap: Some(mock.clone()),
        smtp: None,
        sieve: None,
    };
    let backend = ImapMailBackend::connect(
        &connector,
        &imap_endpoint(Security::Tls),
        USER,
        &crate::Credential::Password(PASSWORD.into()),
    )
    .await
    .unwrap();
    (backend, mock)
}

fn id(uid: u32) -> RemoteEmailId {
    RemoteEmailId(format!("1700000001.{uid}.INBOX"))
}

fn mailbox(name: &str) -> RemoteMailboxId {
    RemoteMailboxId(name.into())
}

#[tokio::test]
async fn starttls_comes_before_the_login() {
    let mock = MockStream::from_transcript(include_str!("../fixtures/starttls.imap"));
    let connector = TestConnector {
        imap: Some(mock.clone()),
        smtp: None,
        sieve: None,
    };
    let backend = ImapMailBackend::connect(
        &connector,
        &imap_endpoint(Security::StartTls),
        USER,
        &crate::Credential::Password(PASSWORD.into()),
    )
    .await
    .unwrap();
    assert!(backend.supports_idle());
    assert!(mock.remaining().is_empty());
}

#[tokio::test]
async fn no_starttls_means_no_login() {
    let mock = MockStream::from_transcript(include_str!("../fixtures/starttls-refused.imap"));
    let connector = TestConnector {
        imap: Some(mock.clone()),
        smtp: None,
        sieve: None,
    };
    let err = ImapMailBackend::connect(
        &connector,
        &imap_endpoint(Security::StartTls),
        USER,
        &crate::Credential::Password(PASSWORD.into()),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, MailError::Unsupported(_)), "{err:?}");
    // The password never left.
    assert_eq!(mock.remaining().len(), 1);
}

#[tokio::test]
async fn flags_moves_deletes_and_folders() {
    let (mut b, mock) = open(include_str!("../fixtures/changes-write.imap")).await;
    let flag = EmailChange::Keyword {
        keyword: Keyword::new(Keyword::FLAGGED),
        set: true,
    };
    b.change_email(&id(5), &flag).await.unwrap();
    let unread = EmailChange::Keyword {
        keyword: Keyword::new(Keyword::SEEN),
        set: false,
    };
    b.change_email(&id(5), &unread).await.unwrap();
    let archive = EmailChange::Mailboxes {
        remove: vec![mailbox("INBOX")],
        add: mailbox("Archive"),
        replace: false,
    };
    b.change_email(&id(5), &archive).await.unwrap();
    b.change_email(&id(6), &EmailChange::Destroy).await.unwrap();
    assert_eq!(
        b.change_email(&id(7), &flag).await,
        Err(MailError::NotFound)
    );
    // As on a session taken from the pool after the server reset the
    // mailbox: the remembered selection is gone.
    b.forget_selection();
    assert_eq!(
        b.change_email(&id(8), &flag).await,
        Err(MailError::NotFound),
        "stale UIDVALIDITY"
    );
    let folder = b
        .create_folder("Báo cáo", Some(&mailbox("Projects")))
        .await
        .unwrap();
    assert_eq!(folder.id, mailbox("Projects/B&AOE-o c&AOE-o"));
    assert_eq!(folder.name, "Báo cáo");
    assert!(matches!(
        b.create_folder("Projects", None).await,
        Err(MailError::Rejected(_))
    ));
    assert!(mock.remaining().is_empty());
}

#[tokio::test]
async fn folders_are_renamed_marked_emptied_and_deleted() {
    use nomailer_core::backend::mail::MailboxChange;
    let (mut b, mock) = open(include_str!("../fixtures/changes-folders.imap")).await;
    let rename = MailboxChange::Update {
        mailbox: mailbox("Projects"),
        name: "Khách".into(),
        parent: Some(mailbox("Trash")),
    };
    b.change_folder(&rename).await.unwrap();
    // A repeat after a lost answer: the old name is gone, the new is there.
    b.change_folder(&rename).await.unwrap();
    b.change_folder(&MailboxChange::MarkRead {
        mailbox: mailbox("Trash/Kh&AOE-ch"),
        before: 0,
    })
    .await
    .unwrap();
    b.change_folder(&MailboxChange::Empty {
        mailbox: mailbox("Trash"),
        before: 0,
        children: vec![mailbox("Trash/Kh&AOE-ch/Old"), mailbox("Trash/Kh&AOE-ch")],
        emails: Vec::new(),
    })
    .await
    .unwrap();
    assert!(mock.remaining().is_empty());
}

/// The start of a session on a server with MOVE and UIDPLUS, INBOX selected.
const SESSION: &str = "S: * OK Test server ready
C: LOGIN \"user@example.test\" \"test-password\"
S: {tag} OK Logged in
C: CAPABILITY
S: * CAPABILITY IMAP4rev1 IDLE MOVE UIDPLUS SPECIAL-USE
S: {tag} OK CAPABILITY completed
C: SELECT \"INBOX\"
S: * 3 EXISTS
S: * OK [UIDVALIDITY 1700000001] UIDs valid
S: * OK [UIDNEXT 9] Predicted next UID
S: {tag} OK [READ-WRITE] SELECT completed
";

#[tokio::test]
async fn a_move_whose_answer_is_lost_is_done_when_retried() {
    // The server moves the message, then the connection dies before the
    // tagged answer. The error is one the queue retries.
    let lost = format!(
        "{SESSION}C: UID FETCH 5 (UID FLAGS)
S: * 2 FETCH (UID 5 FLAGS (\\Seen))
S: {{tag}} OK FETCH completed
C: UID MOVE 5 \"Archive\"
S: * OK [COPYUID 1700000009 5 31] Moved
S: * 2 EXPUNGE
"
    );
    let archive = EmailChange::Mailboxes {
        remove: vec![mailbox("INBOX")],
        add: mailbox("Archive"),
        replace: false,
    };
    let (mut b, mock) = open(&lost).await;
    let first = b.change_email(&id(5), &archive).await;
    assert!(
        first.as_ref().is_err_and(MailError::is_transient),
        "{first:?}"
    );
    assert!(mock.remaining().is_empty());
    // On a new connection the message is no longer in INBOX: not found,
    // which the queue counts as done, so the move is not undone.
    let retry = format!(
        "{SESSION}C: UID FETCH 5 (UID FLAGS)
S: {{tag}} OK FETCH completed
"
    );
    let (mut b, mock) = open(&retry).await;
    assert_eq!(
        b.change_email(&id(5), &archive).await,
        Err(MailError::NotFound)
    );
    assert!(mock.remaining().is_empty());
}

#[tokio::test]
async fn without_move_a_copy_is_marked_deleted_and_not_expunged() {
    let (mut b, mock) = open(include_str!("../fixtures/changes-copy.imap")).await;
    let trash = EmailChange::Mailboxes {
        remove: vec![mailbox("INBOX")],
        add: mailbox("Deleted Items"),
        replace: true,
    };
    b.change_email(&id(5), &trash).await.unwrap();
    // Marked \Deleted already: hidden, so the change finds nothing.
    assert_eq!(
        b.change_email(&id(5), &trash).await,
        Err(MailError::NotFound)
    );
    assert!(mock.remaining().is_empty());
}

#[tokio::test]
async fn without_move_but_with_uidplus_the_copy_source_is_expunged_by_uid() {
    let (mut b, mock) = open(include_str!("../fixtures/changes-copy-uidplus.imap")).await;
    let trash = EmailChange::Mailboxes {
        remove: vec![mailbox("INBOX")],
        add: mailbox("Deleted Items"),
        replace: true,
    };
    b.change_email(&id(5), &trash).await.unwrap();
    assert!(mock.remaining().is_empty());
    assert_eq!(
        b.server_report()
            .paths
            .iter()
            .find(|(area, _)| *area == "move")
            .map(|(_, path)| *path),
        Some("UID COPY, then removal")
    );
}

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

fn settings() -> ImapSettings {
    ImapSettings {
        address: AccountAddress::parse(
            "imaps://imap.example.test/?smtp=submissions://smtp.example.test&address=user%40example.test",
        )
        .unwrap(),
        user: USER.into(),
        credential: crate::Credential::Password(PASSWORD.into()),
        name: Some("User Example".into()),
    }
}

fn outgoing() -> OutgoingMessage {
    let addr = |email: &str| EmailAddress {
        name: None,
        email: email.into(),
    };
    OutgoingMessage {
        importance: Default::default(),
        sensitivity: Default::default(),
        sender: None,
        message_id: "m1@example.test".into(),
        identity: Some(RemoteIdentityId("primary".into())),
        from: EmailAddress {
            name: Some("User Example".into()),
            email: "user@example.test".into(),
        },
        to: vec![addr("bob@example.test")],
        cc: Vec::new(),
        bcc: vec![addr("hidden@example.test")],
        subject: "Plans".into(),
        html: "<p>Hi</p>".into(),
        text: "Hi".into(),
        in_reply_to: Vec::new(),
        references: Vec::new(),
        attachments: Vec::new(),
        read_receipt_to: None,
        delivery_receipt: false,
    }
}

fn folders() -> Folders {
    Folders {
        drafts: mailbox("Drafts"),
        sent: Some(mailbox("Sent")),
    }
}

const SMTP_OK: &str = "S: 220 smtp.example.test ESMTP\n\
C: EHLO [127.0.0.1]\nS: 250-smtp.example.test\nS: 250 AUTH PLAIN\n\
C: AUTH PLAIN AHVzZXJAZXhhbXBsZS50ZXN0AHRlc3QtcGFzc3dvcmQ=\nS: 235 ok\n\
C: MAIL FROM:<user@example.test>\nS: 250 ok\n\
C: RCPT TO:<bob@example.test>\nS: 250 ok\n\
C: RCPT TO:<hidden@example.test>\nS: 250 ok\n\
C: DATA\nS: 354 go\nC: <data>\nS: 250 queued\nC: QUIT\nS: 221 bye\n";

#[tokio::test]
async fn drafts_are_replaced_and_sent_mail_is_filed() {
    let imap = MockStream::from_transcript(include_str!("../fixtures/account-send.imap"));
    let smtp = SmtpMock::from_transcript(SMTP_OK);
    let connector = TestConnector::both(imap.clone(), smtp.clone());
    let mut account = ImapAccount::connect(connector, settings(), Fixed, Fixed)
        .await
        .unwrap();
    let identities = account.identities().await.unwrap();
    assert_eq!(identities[0].email, "user@example.test");
    let earlier = Earlier {
        known: None,
        unconfirmed_since: None,
    };
    let saved = account
        .save_draft(&outgoing(), &folders(), earlier)
        .await
        .unwrap();
    assert_eq!(
        saved.remote_id,
        Some(RemoteEmailId("1700000005.4.Drafts".into()))
    );
    let sent = account
        .send(&outgoing(), &folders(), earlier)
        .await
        .unwrap();
    assert!(!sent.already_sent);
    assert!(imap.remaining().is_empty());
    assert!(smtp.remaining().is_empty());

    let literals = imap.literals();
    let draft = String::from_utf8_lossy(&literals[0]);
    let filed = String::from_utf8_lossy(&literals[1]);
    let delivered = String::from_utf8_lossy(&smtp.data()[0]).into_owned();
    // The stored copies keep Bcc; the delivered message does not.
    assert!(draft.contains("Bcc: hidden@example.test"));
    assert!(filed.contains("Bcc: hidden@example.test"));
    assert!(!delivered.contains("hidden@example.test"));
    assert!(delivered.contains("Message-ID: <m1@example.test>"));
}

const SMTP_REPORT: &str = "S: 220 smtp.example.test ESMTP\n\
C: EHLO [127.0.0.1]\nS: 250-smtp.example.test\nS: 250-DSN\nS: 250 AUTH PLAIN\n\
C: AUTH PLAIN AHVzZXJAZXhhbXBsZS50ZXN0AHRlc3QtcGFzc3dvcmQ=\nS: 235 ok\n\
C: MAIL FROM:<>\nS: 250 ok\n\
C: RCPT TO:<bob@example.test>\nS: 250 ok\n\
C: DATA\nS: 354 go\nC: <data>\nS: 250 queued\nC: QUIT\nS: 221 bye\n";

#[tokio::test]
async fn a_report_goes_out_with_the_null_sender_and_is_filed_once() {
    let imap = MockStream::from_transcript(include_str!("../fixtures/account-report.imap"));
    let smtp = SmtpMock::from_transcript(SMTP_REPORT);
    let connector = TestConnector::both(imap.clone(), smtp.clone());
    let mut account = ImapAccount::connect(connector, settings(), Fixed, Fixed)
        .await
        .unwrap();
    assert!(!account.delivery_receipts(), "not known before EHLO");
    let report = OutgoingReport {
        message_id: "mdn1@example.test".into(),
        identity: Some(RemoteIdentityId("primary".into())),
        from: EmailAddress {
            name: None,
            email: "user@example.test".into(),
        },
        to: vec![
            EmailAddress {
                name: None,
                email: "bob@example.test".into(),
            },
            EmailAddress {
                name: None,
                email: "Bob@Example.test".into(),
            },
        ],
        raw: b"Message-ID: <mdn1@example.test>\r\nSubject: Read: x\r\n\r\nx\r\n".to_vec(),
    };
    let outcome = account
        .send_report(
            &report,
            &folders(),
            Earlier {
                known: None,
                unconfirmed_since: None,
            },
        )
        .await
        .unwrap();
    assert!(!outcome.already_sent);
    assert_eq!(smtp.data().len(), 1);
    assert_eq!(imap.literals()[0], report.raw);
    // A retry after an unknown outcome finds the copy and sends nothing.
    let checkpoint = WriteCheckpoint("imap".into());
    let again = account
        .send_report(
            &report,
            &folders(),
            Earlier {
                known: None,
                unconfirmed_since: Some(&checkpoint),
            },
        )
        .await
        .unwrap();
    assert!(again.already_sent);
    assert_eq!(smtp.data().len(), 1);
    assert!(imap.remaining().is_empty());
    assert!(smtp.remaining().is_empty());
}

#[tokio::test]
async fn a_send_asks_for_delivery_receipts_and_learns_the_support() {
    let imap = MockStream::from_transcript(include_str!("../fixtures/account-send.imap"));
    let smtp = SmtpMock::from_transcript(
        &SMTP_OK
            .replace("S: 250 AUTH PLAIN", "S: 250-DSN\nS: 250 AUTH PLAIN")
            .replace("<user@example.test>", "<user@example.test> RET=HDRS")
            .replace(
                "<bob@example.test>",
                "<bob@example.test> NOTIFY=SUCCESS,FAILURE",
            )
            .replace(
                "<hidden@example.test>",
                "<hidden@example.test> NOTIFY=SUCCESS,FAILURE",
            ),
    );
    let connector = TestConnector::both(imap.clone(), smtp.clone());
    let mut account = ImapAccount::connect(connector, settings(), Fixed, Fixed)
        .await
        .unwrap();
    let earlier = Earlier {
        known: None,
        unconfirmed_since: None,
    };
    let mut message = outgoing();
    message.read_receipt_to = Some(message.from.clone());
    message.delivery_receipt = true;
    account
        .save_draft(&outgoing(), &folders(), earlier)
        .await
        .unwrap();
    account.send(&message, &folders(), earlier).await.unwrap();
    assert!(smtp.remaining().is_empty());
    assert!(account.delivery_receipts());
    let delivered = String::from_utf8_lossy(&smtp.data()[0]).into_owned();
    assert!(
        delivered.contains("Disposition-Notification-To: \"User Example\" <user@example.test>")
            || delivered.contains("Disposition-Notification-To: User Example <user@example.test>")
    );
    // The saved draft carried no request.
    let draft = String::from_utf8_lossy(&imap.literals()[0]).into_owned();
    assert!(!draft.contains("Disposition-Notification-To"));
}

#[tokio::test]
async fn a_copy_in_sent_stops_a_second_submission() {
    let imap = MockStream::from_transcript(include_str!("../fixtures/account-resend.imap"));
    // No SMTP script: any connection would fail the test.
    let smtp = SmtpMock::from_transcript("");
    let connector = TestConnector::both(imap.clone(), smtp.clone());
    let mut account = ImapAccount::connect(connector, settings(), Fixed, Fixed)
        .await
        .unwrap();
    let checkpoint = WriteCheckpoint("imap".into());
    let sent = account
        .send(
            &outgoing(),
            &folders(),
            Earlier {
                known: None,
                unconfirmed_since: Some(&checkpoint),
            },
        )
        .await
        .unwrap();
    assert!(sent.already_sent);
    assert!(smtp.sent().is_empty());
    let known = RemoteEmailId("1700000005.4.Drafts".into());
    account
        .discard_draft(
            "m1@example.test",
            Earlier {
                known: Some(&known),
                unconfirmed_since: None,
            },
        )
        .await
        .unwrap();
    assert!(imap.remaining().is_empty());
}

#[tokio::test]
async fn idle_reports_new_mail_and_a_lost_connection() {
    let (b, mock) = open(include_str!("../fixtures/idle.imap")).await;
    let mut watch = crate::InboxWatch::start(b).await.unwrap();
    assert_eq!(
        watch.wait(Duration::from_secs(5)).await,
        Ok(WatchEvent::Changed)
    );
    // The scripted server closes the connection during the second IDLE.
    assert!(matches!(
        watch.wait(Duration::from_secs(5)).await,
        Err(MailError::Network(_))
    ));
    assert!(mock.remaining().is_empty());
}
