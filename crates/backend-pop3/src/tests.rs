//! The POP3 client and account against a scripted server with synthetic
//! data, and the core's sync engine on top of it with the in-memory store.

use std::cell::Cell;
use std::time::Duration;

use nomailer_backend_imap::{Endpoint, Security};
use nomailer_core::backend::mail::{
    EmailChange, MailBackend, MailChanges, MailError, RemoteEmailId, SyncScope,
};
use nomailer_core::backend::submit::MailSubmission;
use nomailer_core::model::{AccountId, EmailId, NewAccount, QuotaStatus};
use nomailer_core::shell::{Clock, Random, Store};
use nomailer_core::sync::sync_account;
use nomailer_store_mem::MemStore;

use crate::client::MAX_LINE;
use crate::mock::{self, PASSWORD, Server, USER, message};
use crate::{Leave, Pop3Account, Pop3Address, Pop3Settings};

/// Distinct bytes on every call, so folder ids differ (card p6-03).
#[derive(Default)]
struct Rand(Cell<u8>);

impl Random for Rand {
    fn fill_bytes(&self, buf: &mut [u8]) {
        let next = self.0.get().wrapping_add(1);
        self.0.set(next);
        buf.fill(next);
    }
}

/// A clock the tests move by whole days.
#[derive(Default)]
struct Days(Cell<i64>);

impl Clock for &Days {
    fn now_unix_millis(&self) -> i64 {
        20_000 * 86_400_000 + self.0.get() * 86_400_000 + 3_600_000
    }

    async fn sleep(&self, _duration: Duration) {}
}

type Account<'a> = Pop3Account<mock::Connector, Rand, &'a Days>;

fn settings(leave: Leave, security: Security) -> Pop3Settings {
    let endpoint = |host: &str, port| Endpoint {
        host: host.into(),
        port,
        security,
    };
    Pop3Settings {
        address: Pop3Address {
            pop: endpoint("pop.example.test", 995),
            smtp: Endpoint {
                host: "smtp.example.test".into(),
                port: 465,
                security: Security::Tls,
            },
            address: USER.into(),
            leave,
        },
        user: USER.into(),
        password: PASSWORD.into(),
        name: None,
    }
}

async fn connect<'a>(server: &Server, days: &'a Days, leave: Leave) -> Account<'a> {
    Pop3Account::connect(
        server.connector(),
        settings(leave, Security::Tls),
        Rand::default(),
        days,
    )
    .await
    .expect("connects")
}

fn store() -> (MemStore, AccountId) {
    let store = MemStore::new();
    let id = store
        .create_account(&NewAccount {
            name: USER.into(),
            session_url: "pop3s://pop.example.test".into(),
            username: USER.into(),
        })
        .expect("account");
    (store, id)
}

/// One sync on a fresh connection, as the shell does it.
async fn sync(
    server: &Server,
    store: &MemStore,
    account: AccountId,
    days: &Days,
    leave: Leave,
) -> Result<nomailer_core::sync::SyncReport, nomailer_core::sync::SyncError> {
    let mut backend = connect(server, days, leave).await;
    sync_account(&mut backend, store, account).await
}

fn inbox_ids(store: &MemStore, account: AccountId) -> Vec<EmailId> {
    let inbox = store
        .mailboxes(account)
        .expect("mailboxes")
        .into_iter()
        .find(|m| m.remote_id.0 == "inbox")
        .expect("inbox");
    store
        .emails_in_mailbox(inbox.id, nomailer_core::model::ListSort::default(), 0, 100)
        .expect("list")
        .into_iter()
        .map(|e| e.id)
        .collect()
}

fn remote(store: &MemStore, email: EmailId) -> String {
    store
        .email_locator(email)
        .expect("locator")
        .expect("exists")
        .remote_id
        .0
}

fn three() -> Server {
    Server::with(&[
        ("a1", message(1, "")),
        ("b2", message(2, "")),
        ("c3", message(3, "")),
    ])
}

#[tokio::test]
async fn a_server_that_refuses_stls_is_refused_before_any_credentials_are_sent() {
    let server = three();
    server.lock().stls = false;
    let days = Days::default();
    let result = Pop3Account::connect(
        server.connector(),
        settings(Leave::Forever, Security::StartTls),
        Rand::default(),
        &days,
    )
    .await;
    assert!(matches!(result, Err(MailError::Unsupported(_))));
    let commands = server.lock().commands.clone();
    assert_eq!(commands, ["STLS"]);
}

#[tokio::test]
async fn stls_comes_before_the_login() {
    let server = three();
    let days = Days::default();
    let account = Pop3Account::connect(
        server.connector(),
        settings(Leave::Forever, Security::StartTls),
        Rand::default(),
        &days,
    )
    .await;
    assert!(account.is_ok());
    assert_eq!(server.lock().commands, ["STLS", "USER", "PASS"]);
}

#[tokio::test]
async fn refused_credentials_and_a_locked_mailbox_are_told_apart() {
    let server = three();
    let days = Days::default();
    let mut wrong = settings(Leave::Forever, Security::Tls);
    wrong.password = "wrong".into();
    let result = Pop3Account::connect(server.connector(), wrong, Rand::default(), &days).await;
    assert!(matches!(result, Err(MailError::Authentication)));
    server.lock().locked = true;
    let result = Pop3Account::connect(
        server.connector(),
        settings(Leave::Forever, Security::Tls),
        Rand::default(),
        &days,
    )
    .await;
    assert!(matches!(result, Err(MailError::Network(_))));
}

/// The summary from `TOP n 0` cannot know about attachments; the download
/// tells (card ux-18). A picture in the body does not count.
#[tokio::test]
async fn a_downloaded_message_with_a_file_gets_the_paperclip() {
    let with_file = format!(
        "From: sender@example.test\r\nTo: {}\r\nSubject: Report\r\n\
Message-ID: <f1@example.test>\r\nDate: Mon, 02 Jan 2027 10:00:00 +0000\r\n\
MIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=m\r\n\r\n\
--m\r\nContent-Type: text/plain\r\n\r\nSee attached.\r\n\
--m\r\nContent-Type: application/pdf\r\nContent-Disposition: attachment; filename=\"r.pdf\"\r\n\
Content-Transfer-Encoding: base64\r\n\r\nJVBERi0=\r\n--m--\r\n",
        crate::mock::USER
    );
    let with_picture = format!(
        "From: sender@example.test\r\nTo: {}\r\nSubject: Picture\r\n\
Message-ID: <f2@example.test>\r\nDate: Mon, 02 Jan 2027 09:00:00 +0000\r\n\
MIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=r\r\n\r\n\
--r\r\nContent-Type: text/html\r\n\r\n<img src=\"cid:p@example.test\">\r\n\
--r\r\nContent-Type: image/png\r\nContent-ID: <p@example.test>\r\n\
Content-Transfer-Encoding: base64\r\n\r\niVBORw0K\r\n--r--\r\n",
        crate::mock::USER
    );
    let server = Server::with(&[
        ("f1", with_file.into_bytes()),
        ("f2", with_picture.into_bytes()),
        ("p3", message(3, "")),
    ]);
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    let mut rows: Vec<(String, bool)> = inbox_ids(&store, account)
        .into_iter()
        .map(|id| {
            let e = store.email(id).expect("email").expect("stored");
            (e.subject.unwrap_or_default(), e.has_attachment)
        })
        .collect();
    rows.sort();
    assert_eq!(
        rows,
        [
            ("Picture".to_owned(), false),
            ("Report".to_owned(), true),
            ("Synthetic 3".to_owned(), false),
        ]
    );
}

#[tokio::test]
async fn the_first_sync_downloads_everything_and_the_second_only_what_is_new() {
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    let report = sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    assert!(report.full);
    assert_eq!(report.stored, 3);
    let ids = inbox_ids(&store, account);
    assert_eq!(ids.len(), 3);
    for id in &ids {
        let raw = store.raw_body(*id).expect("body").expect("downloaded");
        assert!(raw.starts_with(b"From: sender@example.test"));
    }
    let retrs = server.count("RETR");
    assert_eq!(retrs, 3);
    assert_eq!(server.uidls().len(), 3, "leave on server keeps them");

    server.add("d4", message(4, ""));
    let report = sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    assert!(!report.full);
    assert_eq!(report.stored, 1);
    assert_eq!(server.count("RETR"), retrs + 1, "only the new message");
    assert_eq!(inbox_ids(&store, account).len(), 4);

    // Counts come from the store, since the server reports none.
    let inbox = store
        .mailboxes(account)
        .expect("mailboxes")
        .into_iter()
        .find(|m| m.remote_id.0 == "inbox")
        .expect("inbox");
    assert_eq!((inbox.total, inbox.unread), (Some(4), Some(4)));
}

#[tokio::test]
async fn a_message_deleted_on_the_server_stays_here() {
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    server.remove("b2");
    let report = sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    assert_eq!((report.stored, report.removed), (0, 0));
    assert_eq!(inbox_ids(&store, account).len(), 3);
    // Nothing comes back either: the vanished UIDL left the seen set only.
    let state = store
        .account(account)
        .expect("account")
        .expect("exists")
        .mail_state;
    assert!(state.is_some_and(|s| !s.contains("b2") && s.contains("a1")));
}

#[tokio::test]
async fn a_message_deleted_here_does_not_come_back_from_a_server_that_keeps_it() {
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    store
        .remove_emails(account, &[RemoteEmailId("u:a1".into())])
        .expect("remove");
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    assert_eq!(inbox_ids(&store, account).len(), 2);
    assert_eq!(server.count("RETR"), 3, "not downloaded again");
}

#[tokio::test]
async fn without_leave_on_server_the_server_copies_go_after_they_are_stored() {
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::No)
        .await
        .expect("sync");
    assert!(server.uidls().is_empty());
    assert_eq!(inbox_ids(&store, account).len(), 3);
    for id in inbox_ids(&store, account) {
        assert!(store.raw_body(id).expect("body").is_some());
    }
}

#[tokio::test]
async fn leave_for_days_deletes_old_copies_only() {
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    let leave = Leave::Days(3);
    sync(&server, &store, account, &days, leave)
        .await
        .expect("sync");
    assert_eq!(server.uidls().len(), 3);
    days.0.set(2);
    server.add("d4", message(4, ""));
    sync(&server, &store, account, &days, leave)
        .await
        .expect("sync");
    assert_eq!(server.uidls().len(), 4, "nothing is three days old yet");
    days.0.set(3);
    sync(&server, &store, account, &days, leave)
        .await
        .expect("sync");
    assert_eq!(server.uidls(), ["d4"], "the first three are three days old");
    assert_eq!(inbox_ids(&store, account).len(), 4, "local copies stay");
}

#[tokio::test]
async fn an_interrupted_download_resumes_without_duplicates_or_loss() {
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    server.lock().die_at_retr = Some(2);
    let first = sync(&server, &store, account, &days, Leave::No).await;
    assert!(matches!(
        first,
        Err(nomailer_core::sync::SyncError::Backend(MailError::Network(
            _
        )))
    ));
    assert_eq!(server.uidls().len(), 3, "nothing is deleted before the end");
    let stored: Vec<_> = inbox_ids(&store, account)
        .into_iter()
        .filter(|id| store.raw_body(*id).expect("body").is_some())
        .collect();
    assert_eq!(stored.len(), 1);

    // The user flags the message that did arrive; resuming must not undo it.
    let kept = remote(&store, stored[0]);
    store
        .apply_email_change(
            account,
            &RemoteEmailId(kept.clone()),
            &EmailChange::Keyword {
                keyword: nomailer_core::backend::mail::Keyword::new("$flagged"),
                set: true,
            },
        )
        .expect("flag");

    server.lock().die_at_retr = None;
    let before = server.count("RETR");
    let report = sync(&server, &store, account, &days, Leave::No)
        .await
        .expect("resumed");
    assert_eq!(report.stored, 2);
    assert_eq!(
        server.count("RETR") - before,
        2,
        "the stored one is skipped"
    );
    assert!(server.uidls().is_empty());
    let ids = inbox_ids(&store, account);
    assert_eq!(ids.len(), 3);
    for id in &ids {
        assert!(store.raw_body(*id).expect("body").is_some());
    }
    let flagged = store
        .email(stored[0])
        .expect("email")
        .expect("exists")
        .keywords;
    assert!(flagged.iter().any(|k| k.as_str() == "$flagged"));
}

#[tokio::test]
async fn a_message_that_vanishes_before_it_is_fetched_is_dropped() {
    let server = three();
    server.lock().refuse_retr = vec!["b2".into()];
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    let remotes: Vec<String> = inbox_ids(&store, account)
        .into_iter()
        .map(|id| remote(&store, id))
        .collect();
    assert_eq!(remotes.len(), 2);
    assert!(!remotes.contains(&"u:b2".to_owned()));
}

#[tokio::test]
async fn dot_stuffed_lines_come_back_as_they_were() {
    let tricky = "Subject-like line\r\n.leading dot\r\n..two dots\r\n...\r\nlast\r\n";
    let server = Server::with(&[("a1", message(1, tricky))]);
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    let id = inbox_ids(&store, account)[0];
    let raw = store.raw_body(id).expect("body").expect("downloaded");
    assert_eq!(raw, message(1, tricky));
}

#[tokio::test]
async fn a_huge_line_is_refused_and_nothing_is_deleted() {
    let huge = "x".repeat(MAX_LINE + 10);
    let server = Server::with(&[("a1", message(1, &huge)), ("b2", message(2, ""))]);
    let (store, account) = store();
    let days = Days::default();
    let result = sync(&server, &store, account, &days, Leave::No).await;
    assert!(matches!(
        result,
        Err(nomailer_core::sync::SyncError::Backend(
            MailError::Protocol(_)
        ))
    ));
    assert_eq!(server.uidls().len(), 2, "the server copies stay");
    // The connection is closed after the error and used again by the next call.
    let later = Days::default();
    let mut backend = connect(&server, &later, Leave::No).await;
    let second = backend.fetch_raw(&RemoteEmailId("u:b2".into())).await;
    assert!(second.is_ok());
}

#[tokio::test]
async fn flags_and_moves_stay_local_and_destroy_deletes_the_server_copy() {
    let server = three();
    let days = Days::default();
    let mut backend = connect(&server, &days, Leave::Forever).await;
    let connections = server.lock().connections;
    let id = RemoteEmailId("u:b2".into());
    backend
        .change_email(
            &id,
            &EmailChange::Keyword {
                keyword: nomailer_core::backend::mail::Keyword::new("$seen"),
                set: true,
            },
        )
        .await
        .expect("flag");
    assert_eq!(server.lock().connections, connections);
    assert_eq!(server.count("DELE"), 0);

    backend
        .change_email(
            &RemoteEmailId("l:sent@example.test".into()),
            &EmailChange::Destroy,
        )
        .await
        .expect("local copy");
    assert_eq!(server.uidls().len(), 3);

    backend
        .change_email(&id, &EmailChange::Destroy)
        .await
        .expect("destroy");
    assert_eq!(server.uidls(), ["a1", "c3"]);
    // Gone already: still a success.
    backend
        .change_email(&id, &EmailChange::Destroy)
        .await
        .expect("again");
}

#[tokio::test]
async fn a_delete_cut_off_by_the_network_is_finished_by_the_retry() {
    // Before QUIT: nothing was deleted, the retry deletes. After QUIT: the
    // server deleted, the answer was lost, and the retry finds the message
    // gone. Either way the error is one the queue retries, and the retry
    // succeeds with the message gone and nothing else touched.
    for after in [false, true] {
        let server = three();
        let days = Days::default();
        let mut backend = connect(&server, &days, Leave::Forever).await;
        let id = RemoteEmailId("u:b2".into());
        if after {
            server.lock().die_after_quit = true;
        } else {
            server.lock().die_before_quit = true;
        }
        let first = backend.change_email(&id, &EmailChange::Destroy).await;
        assert!(
            first.as_ref().is_err_and(MailError::is_transient),
            "after: {after}: {first:?}"
        );
        let expected: &[&str] = if after {
            &["a1", "c3"]
        } else {
            &["a1", "b2", "c3"]
        };
        assert_eq!(server.uidls(), expected, "after: {after}");
        backend
            .change_email(&id, &EmailChange::Destroy)
            .await
            .expect("retry");
        assert_eq!(server.uidls(), ["a1", "c3"], "after: {after}");
    }
}

#[tokio::test]
async fn the_account_declares_what_it_is() {
    let server = three();
    let days = Days::default();
    let mut backend = connect(&server, &days, Leave::Forever).await;
    assert!(backend.downloads_mail());
    let caps = backend.capabilities().clone();
    assert!(!caps.server_search && !caps.list_by_date && !caps.email_in_several_mailboxes);
    let names: Vec<String> = backend
        .list_mailboxes()
        .await
        .expect("mailboxes")
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(
        names,
        ["Inbox", "Drafts", "Sent", "Archive", "Junk", "Trash"]
    );
    let identities = backend.identities().await.expect("identities");
    assert_eq!(identities[0].email, USER);
    // The state of a fresh account is the empty set; another backend's is refused.
    let state = backend
        .current_state(&SyncScope::Account)
        .await
        .expect("state");
    assert_eq!(state.0, "pop3:1:");
    let other = nomailer_core::backend::mail::SyncToken("imap1:1:2:3".into());
    assert!(matches!(
        backend.changes(&SyncScope::Account, &other).await,
        Err(MailError::InvalidReference(_))
    ));
}

// ---- rules that run on this computer (card p6-02, D73) ----------------------

fn folder_emails(store: &MemStore, account: AccountId, remote_id: &str) -> Vec<EmailId> {
    let folder = store
        .mailboxes(account)
        .expect("mailboxes")
        .into_iter()
        .find(|m| m.remote_id.0 == remote_id)
        .expect("folder");
    store
        .emails_in_mailbox(folder.id, nomailer_core::model::ListSort::default(), 0, 100)
        .expect("list")
        .into_iter()
        .map(|e| e.id)
        .collect()
}

/// Saves `rules` as the account's local rules, as the dialog does after a
/// sync has recorded that they run here.
async fn save_local_rules(
    server: &Server,
    store: &MemStore,
    account: AccountId,
    days: &Days,
    rules: Vec<nomailer_core::rules::Rule>,
) {
    use nomailer_core::queue;
    use nomailer_core::rules::script::{Row, RulesEdit};
    let mut backend = connect(server, days, Leave::Forever).await;
    queue::sync_rules(&mut backend, store, &days, account)
        .await
        .expect("rules sync");
    let view = queue::rules(store, account).expect("view");
    assert!(view.local && view.supported);
    let edit = RulesEdit {
        rows: rules
            .into_iter()
            .map(|rule| Row::Rule { block: None, rule })
            .collect(),
        blocked: None,
    };
    queue::save_rules(
        store,
        &days,
        account,
        &view.base,
        view.expected.as_deref(),
        &edit,
        false,
    )
    .expect("saved");
}

fn orders_rule() -> nomailer_core::rules::Rule {
    use nomailer_core::rules::{Condition, Disposition, Field, Rule};
    Rule {
        name: "Order confirmations".into(),
        enabled: true,
        conditions: vec![Condition::Contains {
            field: Field::Subject,
            text: "order #".into(),
        }],
        mark_read: true,
        flag: false,
        disposition: Disposition::MoveTo("Archive".into()),
        stop: false,
    }
}

fn order(n: usize) -> Vec<u8> {
    format!(
        "From: Shop <orders@shop.example.test>\r\nTo: {USER}\r\nSubject: Order #{n}\r\n\
Message-ID: <o{n}@example.test>\r\nDate: Mon, 02 Jan 2027 11:00:00 +0000\r\n\r\nThanks {n}\r\n"
    )
    .into_bytes()
}

#[tokio::test]
async fn local_rules_place_mail_as_it_is_downloaded() {
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("first sync");
    save_local_rules(&server, &store, account, &days, vec![orders_rule()]).await;
    assert!(server.count("RETR") == 3);

    server.add("o4", order(4));
    server.add("d5", message(5, ""));
    let report = sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    assert_eq!(report.stored, 2);
    // The order went straight to Archive, read; the other stays in the Inbox.
    let archived = folder_emails(&store, account, "archive");
    assert_eq!(archived.len(), 1);
    assert_eq!(remote(&store, archived[0]), "u:o4");
    let email = store.email(archived[0]).expect("email").expect("stored");
    assert!(email.keywords.iter().any(|k| k.as_str() == "$seen"));
    assert!(store.raw_body(archived[0]).expect("body").is_some());
    let inbox: Vec<String> = inbox_ids(&store, account)
        .into_iter()
        .map(|id| remote(&store, id))
        .collect();
    assert_eq!(inbox.len(), 4);
    assert!(!inbox.contains(&"u:o4".to_owned()));
    // Mail already in folders was not touched.
    assert!(inbox.contains(&"u:a1".to_owned()));
    // Counts follow the destination: the order is read in Archive.
    let archive = store
        .mailboxes(account)
        .expect("mailboxes")
        .into_iter()
        .find(|m| m.remote_id.0 == "archive")
        .expect("archive");
    assert_eq!((archive.total, archive.unread), (Some(1), Some(0)));
}

#[tokio::test]
async fn an_interrupted_download_places_the_resumed_messages_too() {
    let server = Server::with(&[("o1", order(1)), ("o2", order(2)), ("o3", order(3))]);
    let (store, account) = store();
    let days = Days::default();
    // The rules exist before the first download.
    let mut backend = connect(&server, &days, Leave::No).await;
    nomailer_core::queue::sync_rules(&mut backend, &store, &&days, account)
        .await
        .expect("rules sync");
    drop(backend);
    sync(&server, &store, account, &days, Leave::No).await.ok();
    save_local_rules(&server, &store, account, &days, vec![orders_rule()]).await;
    // Nothing was downloaded twice; add messages and cut the download.
    server.add("o4", order(4));
    server.add("o5", order(5));
    let before = server.count("RETR");
    server.lock().die_at_retr = Some(before + 2);
    assert!(
        sync(&server, &store, account, &days, Leave::No)
            .await
            .is_err()
    );
    server.lock().die_at_retr = None;
    sync(&server, &store, account, &days, Leave::No)
        .await
        .expect("resumed");
    let archived: Vec<String> = folder_emails(&store, account, "archive")
        .into_iter()
        .map(|id| remote(&store, id))
        .collect();
    assert!(archived.contains(&"u:o4".to_owned()) && archived.contains(&"u:o5".to_owned()));
    for id in folder_emails(&store, account, "archive") {
        assert!(store.raw_body(id).expect("body").is_some());
    }
    assert!(server.uidls().is_empty(), "every copy released once stored");
}

#[tokio::test]
async fn the_server_filters_are_read_only_when_the_shell_allows_it() {
    use nomailer_core::backend::sieve::SieveScripts;
    let server = three();
    let days = Days::default();
    let mut backend = connect(&server, &days, Leave::Forever).await;
    assert!(backend.rules_run_locally());
    assert!(!backend.sieve_supported());
    assert!(matches!(
        backend.sieve_scripts().await,
        Err(MailError::Unsupported(_))
    ));
    // Allowed: the scripted POP3 server does not speak ManageSieve, so the
    // read fails, once, and the next call is "not now" again.
    backend.allow_sieve_read();
    let first = backend.sieve_scripts().await;
    assert!(first.is_err() && !matches!(first, Err(MailError::Unsupported(_))));
    assert!(matches!(
        backend.sieve_scripts().await,
        Err(MailError::Unsupported(_))
    ));
}

#[tokio::test]
async fn the_quota_is_asked_of_the_imap_server_only_when_the_shell_allows_it() {
    let server = three();
    let days = Days::default();
    let mut backend = connect(&server, &days, Leave::Forever).await;
    assert!(matches!(
        backend.quota().await,
        Err(MailError::Unsupported(_))
    ));
    // Allowed: the scripted POP3 server is not an IMAP server, so nothing
    // is read; the answer is never a panic, and the next call is "not now".
    backend.allow_quota_read();
    let first = backend.quota().await;
    assert!(!matches!(first, Ok(QuotaStatus::Limited(_))));
    assert!(matches!(
        backend.quota().await,
        Err(MailError::Unsupported(_))
    ));
}

// ---- folders created by the user (card p6-03, D74) ---------------------------

/// Runs the queue on a fresh connection, as the shell does after a change.
async fn run_queue(server: &Server, store: &MemStore, account: AccountId, days: &Days) {
    let mut backend = connect(server, days, Leave::Forever).await;
    let report = nomailer_core::queue::run_due(&mut backend, store, &days, account)
        .await
        .expect("queue");
    assert_eq!(report.failed, 0, "{report:?}");
    assert_eq!(store.operations(account).expect("ops").len(), 0);
}

fn folder(store: &MemStore, account: AccountId, name: &str) -> nomailer_core::model::Mailbox {
    store
        .mailboxes(account)
        .expect("mailboxes")
        .into_iter()
        .find(|m| m.name == name)
        .expect("folder")
}

fn rule_targets(store: &MemStore, account: AccountId) -> Vec<String> {
    let text = store.local_rules(account).expect("rules").expect("saved");
    nomailer_core::rules::script::load(&text)
        .expect("readable")
        .script
        .rules()
        .filter_map(|(_, r)| match r.rule.as_ref()?.disposition.clone() {
            nomailer_core::rules::Disposition::MoveTo(p) => Some(p),
            _ => None,
        })
        .collect()
}

#[tokio::test]
async fn a_folder_made_here_is_kept_by_the_sync_and_rules_file_into_it() {
    use nomailer_core::{housekeeping, queue};
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("first sync");
    let connections = server.lock().connections;

    let orders = queue::create_mailbox(&store, &&days, account, "Orders", None).expect("create");
    let returns =
        queue::create_mailbox(&store, &&days, account, "Returns", Some(orders.id)).expect("child");
    run_queue(&server, &store, account, &days).await;
    // Only the queue's own connection: creating folders asks no server.
    assert_eq!(server.lock().connections, connections + 1);
    assert_eq!(server.count("DELE"), 0);
    let orders = store.mailbox(orders.id).expect("read").expect("kept");
    assert!(nomailer_core::model::made_here(&orders.remote_id.0));
    let returns = store.mailbox(returns.id).expect("read").expect("kept");
    assert_eq!(returns.parent.as_ref(), Some(&orders.remote_id));

    let mut rule = orders_rule();
    rule.disposition = nomailer_core::rules::Disposition::MoveTo("Orders/Returns".into());
    save_local_rules(&server, &store, account, &days, vec![rule]).await;
    server.add("o4", order(4));
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    // The sync that listed the fixed folders kept both, and the rule filed
    // the order into the subfolder.
    assert!(store.mailbox(orders.id).expect("read").is_some());
    let filed = folder_emails(&store, account, &returns.remote_id.0);
    assert_eq!(filed.len(), 1);
    assert_eq!(remote(&store, filed[0]), "u:o4");

    // Renamed and moved: the rule follows, in the same write.
    housekeeping::rename_mailbox(&store, &&days, orders.id, "Shop").expect("rename");
    assert_eq!(rule_targets(&store, account), ["Shop/Returns"]);
    let archive = folder(&store, account, "Archive");
    housekeeping::move_mailbox(&store, &&days, returns.id, Some(archive.id)).expect("move");
    assert_eq!(rule_targets(&store, account), ["Archive/Returns"]);
    run_queue(&server, &store, account, &days).await;
    server.add("o5", order(5));
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    assert_eq!(
        folder_emails(&store, account, &returns.remote_id.0).len(),
        2
    );
    assert_eq!(server.count("DELE"), 0);
}

#[tokio::test]
async fn a_deleted_folder_keeps_the_rule_and_its_mail_stays_in_the_inbox() {
    use nomailer_core::housekeeping::{self, FolderDeletion};
    use nomailer_core::queue;
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("first sync");
    let orders = queue::create_mailbox(&store, &&days, account, "Orders", None).expect("create");
    run_queue(&server, &store, account, &days).await;
    let mut rule = orders_rule();
    rule.disposition = nomailer_core::rules::Disposition::MoveTo("Orders".into());
    save_local_rules(&server, &store, account, &days, vec![rule]).await;

    let done = housekeeping::delete_mailbox_with(&store, &&days, orders.id, true).expect("delete");
    assert_eq!(done, FolderDeletion::ToDeletedItems);
    // A delete is not a move the rule follows.
    assert_eq!(rule_targets(&store, account), ["Orders"]);
    run_queue(&server, &store, account, &days).await;
    server.add("o4", order(4));
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    let inbox: Vec<String> = inbox_ids(&store, account)
        .into_iter()
        .map(|id| remote(&store, id))
        .collect();
    assert!(inbox.contains(&"u:o4".to_owned()));
    assert!(
        folder_emails(
            &store,
            account,
            &store.mailbox(orders.id).unwrap().unwrap().remote_id.0
        )
        .is_empty()
    );
    assert_eq!(server.count("DELE"), 0);
}

#[tokio::test]
async fn deleting_a_folder_for_good_deletes_the_server_copies_in_one_session() {
    use nomailer_core::housekeeping::{self, FolderDeletion};
    use nomailer_core::queue;
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("first sync");
    let orders = queue::create_mailbox(&store, &&days, account, "Orders", None).expect("create");
    let returns =
        queue::create_mailbox(&store, &&days, account, "Returns", Some(orders.id)).expect("child");
    run_queue(&server, &store, account, &days).await;
    let orders = store.mailbox(orders.id).unwrap().unwrap();
    let returns = store.mailbox(returns.id).unwrap().unwrap();
    // a1 into Orders, b2 into Returns; c3 stays in the Inbox.
    let ids = inbox_ids(&store, account);
    for id in ids {
        let to = match remote(&store, id).as_str() {
            "u:a1" => orders.id,
            "u:b2" => returns.id,
            _ => continue,
        };
        queue::move_email(&store, &&days, id, None, to).expect("move");
    }
    run_queue(&server, &store, account, &days).await;

    // Into Deleted Items first: nothing leaves the server.
    housekeeping::delete_mailbox_with(&store, &&days, orders.id, true).expect("to trash");
    run_queue(&server, &store, account, &days).await;
    assert_eq!(server.uidls(), ["a1", "b2", "c3"]);

    let connections = server.lock().connections;
    let done =
        housekeeping::delete_mailbox_with(&store, &&days, orders.id, true).expect("for good");
    assert_eq!(done, FolderDeletion::Permanently);
    assert!(store.mailbox(orders.id).unwrap().is_none());
    assert!(store.mailbox(returns.id).unwrap().is_none());
    run_queue(&server, &store, account, &days).await;
    assert_eq!(server.uidls(), ["c3"]);
    assert_eq!(server.lock().connections, connections + 1, "one session");
    assert_eq!(server.count("DELE"), 2);
    // The messages are not downloaded again.
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    assert_eq!(inbox_ids(&store, account).len(), 1);
}

#[tokio::test]
async fn emptying_deleted_items_deletes_the_server_copies_and_a_repeat_is_harmless() {
    use nomailer_core::backend::mail::{MailChanges, MailboxChange, RemoteMailboxId};
    use nomailer_core::housekeeping;
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("first sync");
    let trash = folder(&store, account, "Trash");
    for id in inbox_ids(&store, account) {
        if remote(&store, id) != "u:c3" {
            nomailer_core::queue::move_email(&store, &&days, id, None, trash.id).expect("move");
        }
    }
    run_queue(&server, &store, account, &days).await;
    // Later than the synthetic messages' dates: Empty takes mail received
    // before the moment it is chosen.
    days.0.set(3000);
    housekeeping::empty_mailbox_with(&store, &&days, trash.id, true).expect("empty");
    let op = store.operations(account).unwrap();
    let emails = match &op[0].kind {
        nomailer_core::model::OperationKind::ChangeMailbox {
            change: MailboxChange::Empty { emails, .. },
        } => emails.clone(),
        other => panic!("{other:?}"),
    };
    assert_eq!(emails.len(), 2);
    run_queue(&server, &store, account, &days).await;
    assert_eq!(server.uidls(), ["c3"]);
    // A repeat after a lost answer finds nothing to delete; an id of a copy
    // made here is skipped.
    let mut backend = connect(&server, &days, Leave::Forever).await;
    let mut again = emails.clone();
    again.push(RemoteEmailId("l:sent@example.test".into()));
    backend
        .change_folder(&MailboxChange::Empty {
            mailbox: RemoteMailboxId("trash".into()),
            before: 0,
            children: Vec::new(),
            emails: again,
        })
        .await
        .expect("repeat");
    assert_eq!(server.count("DELE"), 2);
    // Without server copies (the default), the change carries none.
    let (store2, account2) = self::store();
    sync(&server, &store2, account2, &days, Leave::Forever)
        .await
        .expect("sync");
    let trash2 = folder(&store2, account2, "Trash");
    housekeeping::empty_mailbox(&store2, &&days, trash2.id).expect("empty");
    let ops = store2.operations(account2).unwrap();
    assert!(matches!(
        &ops[0].kind,
        nomailer_core::model::OperationKind::ChangeMailbox {
            change: MailboxChange::Empty { emails, .. },
        } if emails.is_empty()
    ));
}

// ---- QA of card p6-03: attempts to break the deletion of server copies -------

/// Puts a stored message in exactly these folders (server ids), as a copy
/// into a second folder would.
fn put_in(store: &MemStore, account: AccountId, uidl: &str, folders: &[&str], received_at: i64) {
    use nomailer_core::backend::mail::{EmailSummary, RemoteMailboxId};
    let summary = EmailSummary {
        id: RemoteEmailId(format!("u:{uidl}")),
        mailboxes: folders
            .iter()
            .map(|f| RemoteMailboxId((*f).into()))
            .collect(),
        message_id: Some(format!("{uidl}@example.test")),
        thread_id: None,
        references: Vec::new(),
        subject: Some(format!("Subject {uidl}")),
        from: Vec::new(),
        to: Vec::new(),
        cc: Vec::new(),
        received_at: Some(received_at),
        keywords: Default::default(),
        size: 10,
        preview: None,
        has_attachment: false,
        importance: Default::default(),
    };
    store.upsert_emails(account, &[summary]).expect("upsert");
}

#[tokio::test]
async fn mail_also_in_a_folder_outside_the_deleted_one_keeps_its_server_copy() {
    use nomailer_core::housekeeping::{self, FolderDeletion};
    use nomailer_core::queue;
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("first sync");
    let orders = queue::create_mailbox(&store, &&days, account, "Orders", None).expect("create");
    run_queue(&server, &store, account, &days).await;
    let orders = store.mailbox(orders.id).unwrap().unwrap();
    // a1 is in Orders and in the Inbox; b2 only in Orders.
    put_in(&store, account, "a1", &["inbox", &orders.remote_id.0], 100);
    put_in(&store, account, "b2", &[&orders.remote_id.0], 100);
    housekeeping::delete_mailbox_with(&store, &&days, orders.id, true).expect("to trash");
    let done = housekeeping::delete_mailbox_with(&store, &&days, orders.id, true).expect("good");
    assert_eq!(done, FolderDeletion::Permanently);
    run_queue(&server, &store, account, &days).await;
    assert_eq!(server.uidls(), ["a1", "c3"]);
    assert!(
        inbox_ids(&store, account)
            .iter()
            .any(|id| remote(&store, *id) == "u:a1")
    );
}

#[tokio::test]
async fn copies_made_here_and_an_empty_server_are_harmless() {
    use nomailer_core::backend::mail::{EmailSummary, RemoteMailboxId};
    use nomailer_core::housekeeping;
    use nomailer_core::queue;
    let server = Server::with(&[]);
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("sync");
    let orders = queue::create_mailbox(&store, &&days, account, "Orders", None).expect("create");
    run_queue(&server, &store, account, &days).await;
    let orders = store.mailbox(orders.id).unwrap().unwrap();
    let mut sent = EmailSummary {
        id: RemoteEmailId("l:sent1".into()),
        mailboxes: vec![RemoteMailboxId(orders.remote_id.0.clone())],
        message_id: None,
        thread_id: None,
        references: Vec::new(),
        subject: None,
        from: Vec::new(),
        to: Vec::new(),
        cc: Vec::new(),
        received_at: Some(1),
        keywords: Default::default(),
        size: 1,
        preview: None,
        has_attachment: false,
        importance: Default::default(),
    };
    store.upsert_emails(account, &[sent.clone()]).expect("copy");
    // A stored message the server no longer has.
    put_in(&store, account, "gone", &[&orders.remote_id.0], 1);
    sent.id = RemoteEmailId("local:x".into());
    housekeeping::delete_mailbox_with(&store, &&days, orders.id, true).expect("to trash");
    housekeeping::delete_mailbox_with(&store, &&days, orders.id, true).expect("good");
    run_queue(&server, &store, account, &days).await;
    assert_eq!(server.count("DELE"), 0);
    assert!(server.uidls().is_empty());
}

#[tokio::test]
async fn emptying_takes_no_server_copy_of_mail_that_stays_here() {
    use nomailer_core::housekeeping;
    use nomailer_core::queue;
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("first sync");
    let trash = folder(&store, account, "Trash");
    let child =
        queue::create_mailbox(&store, &&days, account, "Old", Some(trash.id)).expect("child");
    run_queue(&server, &store, account, &days).await;
    let child = store.mailbox(child.id).unwrap().unwrap();
    // a1 is in Deleted Items and its subfolder, dated after the moment the
    // user empties: Empty leaves it in Deleted Items, so its copy stays.
    put_in(
        &store,
        account,
        "a1",
        &["trash", &child.remote_id.0],
        99_999_999_999,
    );
    housekeeping::empty_mailbox_with(&store, &&days, trash.id, true).expect("empty");
    run_queue(&server, &store, account, &days).await;
    let still_here = folder_emails(&store, account, "trash")
        .iter()
        .any(|id| remote(&store, *id) == "u:a1");
    let on_server = server.uidls().contains(&"a1".to_owned());
    assert!(
        still_here == on_server,
        "stored here: {still_here}, on the server: {on_server}"
    );
}

#[tokio::test]
async fn rules_follow_only_the_folder_renamed_and_never_one_with_a_longer_name() {
    use nomailer_core::housekeeping;
    use nomailer_core::queue;
    use nomailer_core::rules::Disposition;
    let server = three();
    let (store, account) = store();
    let days = Days::default();
    sync(&server, &store, account, &days, Leave::Forever)
        .await
        .expect("first sync");
    let orders = queue::create_mailbox(&store, &&days, account, "Orders", None).expect("create");
    queue::create_mailbox(&store, &&days, account, "Orders2", None).expect("create");
    let x = queue::create_mailbox(&store, &&days, account, "OrdersX", None).expect("create");
    queue::create_mailbox(&store, &&days, account, "Returns", Some(orders.id)).expect("child");
    queue::create_mailbox(&store, &&days, account, "Returns", Some(x.id)).expect("child");
    run_queue(&server, &store, account, &days).await;
    let rules = ["Orders2", "Orders", "Orders/Returns", "OrdersX/Returns"]
        .iter()
        .map(|p| {
            let mut r = orders_rule();
            r.name = (*p).into();
            r.disposition = Disposition::MoveTo((*p).into());
            r
        })
        .collect();
    save_local_rules(&server, &store, account, &days, rules).await;
    housekeeping::rename_mailbox(&store, &&days, orders.id, "Shop").expect("rename");
    assert_eq!(
        rule_targets(&store, account),
        ["Orders2", "Shop", "Shop/Returns", "OrdersX/Returns"]
    );
    // Into Deleted Items: the rules keep the old paths.
    let trash = folder(&store, account, "Trash");
    housekeeping::move_mailbox(&store, &&days, orders.id, Some(trash.id)).expect("move");
    assert_eq!(
        rule_targets(&store, account),
        ["Orders2", "Shop", "Shop/Returns", "OrdersX/Returns"]
    );
}
