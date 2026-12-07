//! The IMAP compatibility suite (P5 exit criterion): one run against any
//! IMAP and SMTP server described by the same variables as
//! `dev_server_imap`, reporting the capabilities the server advertised, the
//! code path the backend takes in each area, and pass or fail per step.
//! See "Compatibility suite" in the architecture document.
//!
//! `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_PORT=… NOMAILER_DEV_SMTP_HOST=…
//! NOMAILER_DEV_SMTP_PORT=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=…
//! [NOMAILER_DEV_COMPAT_LABEL=<name>] [NOMAILER_DEV_COMPAT_OUT=<file>]
//! cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_imap_compat`
//!
//! It logs in only as the test user, sends two messages with a tagged
//! subject to the test address itself (the second a reply to the first),
//! changes and deletes only those and their copies, and creates no
//! folders. The report holds capability names, path names, counts and
//! durations only: never the host, the account or message content. It is
//! printed, and written to `NOMAILER_DEV_COMPAT_OUT` when set. The test
//! fails if any step failed.

use std::fmt::Write as _;
use std::time::{Duration, Instant};

use nomailer_backend_imap::{ImapAccount, WatchEvent};
use nomailer_core::backend::mail::{
    EmailAddress, EmailChange, Keyword, MailBackend, MailChanges, MailboxRole,
};
use nomailer_core::backend::submit::{Earlier, Folders, MailSubmission, OutgoingMessage};
use nomailer_core::compose::new_message_id;
use nomailer_core::model::{AccountId, EmailId, NewAccount};
use nomailer_core::shell::Store;
use nomailer_core::sync::{raw_message, sync_account};
use nomailer_store_sqlite::SqliteStore;

use crate::backend::ImapBackend;
use crate::connector::TcpConnector;
use crate::dev_server_imap_test::settings;
use crate::platform::{OsRandom, SystemClock};

const ROLES: [MailboxRole; 4] = [
    MailboxRole::Inbox,
    MailboxRole::Sent,
    MailboxRole::Drafts,
    MailboxRole::Trash,
];

#[derive(Default)]
struct Report {
    steps: Vec<(String, Result<String, String>, Duration)>,
}

impl Report {
    fn record(&mut self, name: &str, started: Instant, result: Result<String, String>) -> bool {
        let ok = result.is_ok();
        self.steps
            .push((name.to_owned(), result, started.elapsed()));
        ok
    }

    fn skip(&mut self, name: &str) {
        self.steps.push((
            name.to_owned(),
            Err("skipped: an earlier step failed".into()),
            Duration::ZERO,
        ));
    }

    fn failed(&self) -> usize {
        self.steps.iter().filter(|(_, r, _)| r.is_err()).count()
    }

    fn render(&self, label: &str, server: Option<&nomailer_backend_imap::ServerReport>) -> String {
        let mut out = String::new();
        let _ = writeln!(out, "# IMAP compatibility: {label}\n");
        if let Some(server) = server {
            let _ = writeln!(
                out,
                "## Capabilities\n\n{}\n",
                server.capabilities.join(" ")
            );
            let _ = writeln!(out, "## Paths\n\n| Area | Path |\n|---|---|");
            for (area, path) in &server.paths {
                let _ = writeln!(out, "| {area} | {path} |");
            }
            out.push('\n');
        }
        let _ = writeln!(
            out,
            "## Steps\n\n| Step | Result | Detail | ms |\n|---|---|---|---|"
        );
        for (name, result, took) in &self.steps {
            let (mark, detail) = match result {
                Ok(d) => ("pass", d.as_str()),
                Err(e) => ("FAIL", e.as_str()),
            };
            let _ = writeln!(out, "| {name} | {mark} | {detail} | {} |", took.as_millis());
        }
        let _ = writeln!(
            out,
            "\n{} steps, {} failed",
            self.steps.len(),
            self.failed()
        );
        out
    }
}

fn mailbox(
    store: &SqliteStore,
    account: AccountId,
    role: MailboxRole,
) -> Option<nomailer_core::model::Mailbox> {
    store
        .mailboxes(account)
        .ok()?
        .into_iter()
        .find(|m| m.role == Some(role))
}

/// Stored emails with `subject` in the folder with `role`.
fn find_all(
    store: &SqliteStore,
    account: AccountId,
    role: MailboxRole,
    subject: &str,
) -> Vec<EmailId> {
    let Some(m) = mailbox(store, account, role) else {
        return Vec::new();
    };
    store
        .emails_in_mailbox(m.id, nomailer_core::model::ListSort::default(), 0, 500)
        .unwrap_or_default()
        .into_iter()
        .filter(|e| e.subject.as_deref() == Some(subject))
        .map(|e| e.id)
        .collect()
}

fn find(
    store: &SqliteStore,
    account: AccountId,
    role: MailboxRole,
    subject: &str,
) -> Option<EmailId> {
    find_all(store, account, role, subject).into_iter().next()
}

fn message(address: &str, id: &str, subject: &str, parent: Option<&str>) -> OutgoingMessage {
    OutgoingMessage {
        importance: Default::default(),
        sensitivity: Default::default(),
        sender: None,
        message_id: id.to_owned(),
        identity: None,
        from: EmailAddress {
            name: Some("nomailer test".into()),
            email: address.to_owned(),
        },
        to: vec![EmailAddress {
            name: None,
            email: address.to_owned(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: subject.to_owned(),
        html: "<p>Synthetic compatibility test message.</p>".into(),
        text: "Synthetic compatibility test message.".into(),
        in_reply_to: parent.map(|p| vec![p.to_owned()]).unwrap_or_default(),
        references: parent.map(|p| vec![p.to_owned()]).unwrap_or_default(),
        attachments: Vec::new(),
        read_receipt_to: None,
        delivery_receipt: false,
    }
}

/// Syncs until `subject` is in the Inbox, for up to a minute.
async fn arrive(
    backend: &mut ImapBackend,
    store: &SqliteStore,
    account: AccountId,
    subject: &str,
) -> Result<EmailId, String> {
    for _ in 0..30 {
        sync_account(backend, store, account)
            .await
            .map_err(|e| e.to_string())?;
        if let Some(id) = find(store, account, MailboxRole::Inbox, subject) {
            return Ok(id);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err("did not arrive within 60 s".into())
}

async fn connect() -> Result<ImapBackend, String> {
    ImapAccount::connect(TcpConnector, settings(), OsRandom, SystemClock)
        .await
        .map_err(|e| e.to_string())
}

#[test]
#[ignore = "needs an IMAP and SMTP test server"]
#[allow(clippy::too_many_lines)]
fn dev_server_imap_compat() {
    let label = std::env::var("NOMAILER_DEV_COMPAT_LABEL").unwrap_or_else(|_| "server".into());
    let mut report = Report::default();
    let mut server = None;
    tauri::async_runtime::block_on(async {
        let t = Instant::now();
        let mut backend = match connect().await {
            Ok(b) => {
                report.record("IMAP login", t, Ok("implicit TLS".into()));
                b
            }
            Err(e) => {
                report.record("IMAP login", t, Err(e));
                return;
            }
        };
        server = backend.server_report();

        let t = Instant::now();
        let smtp = backend.check_submission().await.map(|()| String::new());
        report.record("SMTP sign-in", t, smtp.map_err(|e| e.to_string()));

        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "compat".into(),
                session_url: settings().address.to_url(),
                username: settings().user,
            })
            .unwrap();

        let t = Instant::now();
        let first = sync_account(&mut backend, &store, account).await;
        let first_ok = report.record(
            "first sync",
            t,
            first.map_err(|e| e.to_string()).and_then(|r| {
                let folders = store.mailboxes(account).map(|m| m.len()).unwrap_or(0);
                r.full
                    .then(|| format!("{folders} folders"))
                    .ok_or_else(|| "not a full sync".into())
            }),
        );
        if !first_ok {
            backend.logout().await;
            return;
        }

        let t = Instant::now();
        let missing: Vec<String> = ROLES
            .iter()
            .filter(|r| mailbox(&store, account, **r).is_none())
            .map(|r| format!("{r:?}"))
            .collect();
        report.record(
            "folder roles",
            t,
            if missing.is_empty() {
                Ok("Inbox, Sent, Drafts, Trash".into())
            } else {
                Err(format!("missing: {}", missing.join(", ")))
            },
        );

        let t = Instant::now();
        let second = sync_account(&mut backend, &store, account).await;
        report.record(
            "incremental sync",
            t,
            second.map_err(|e| e.to_string()).and_then(|r| {
                (!r.full)
                    .then(String::new)
                    .ok_or_else(|| "a full sync again".into())
            }),
        );

        let address = settings().address.address;
        let first_id = new_message_id(&OsRandom, &address);
        let subject = format!("nomailer compat {}", &first_id[..8]);
        let reply_subject = format!("Re: {subject}");
        let folders = Folders {
            drafts: mailbox(&store, account, MailboxRole::Drafts)
                .map(|m| m.remote_id)
                .unwrap_or_else(|| nomailer_core::backend::mail::RemoteMailboxId("Drafts".into())),
            sent: mailbox(&store, account, MailboxRole::Sent).map(|m| m.remote_id),
        };
        let none = Earlier {
            known: None,
            unconfirmed_since: None,
        };

        // Draft, then send: the draft is replaced and the copy filed.
        let t = Instant::now();
        let first_msg = message(&address, &first_id, &subject, None);
        let sent = async {
            backend
                .save_draft(&first_msg, &folders, none)
                .await
                .map_err(|e| e.to_string())?;
            backend
                .send(&first_msg, &folders, none)
                .await
                .map_err(|e| e.to_string())?;
            Ok::<_, String>(String::new())
        }
        .await;
        let sent_ok = report.record("draft, send to self", t, sent);

        let t = Instant::now();
        let arrived = if sent_ok {
            arrive(&mut backend, &store, account, &subject).await
        } else {
            Err("nothing sent".into())
        };
        let email = arrived.clone().ok();
        report.record("arrival", t, arrived.map(|_| String::new()));

        let t = Instant::now();
        let draft_left = find(&store, account, MailboxRole::Drafts, &subject);
        let sent_copy = find(&store, account, MailboxRole::Sent, &subject);
        report.record(
            "draft removed, copy in Sent",
            t,
            match (email, draft_left, sent_copy) {
                (None, ..) => Err("skipped: no message".into()),
                (_, Some(_), _) => Err("the draft is still there".into()),
                (_, None, None) => Err("no copy in Sent".into()),
                (_, None, Some(_)) => Ok(String::new()),
            },
        );

        // Labels (D81): on a server whose folders are views of All Mail,
        // what the Inbox and Sent show of the message is stored once, in
        // All Mail.
        let t = Instant::now();
        let labels = match backend.views().await {
            Err(e) => Err(e.to_string()),
            Ok(views) if views.is_empty() => Ok("one copy per folder".into()),
            Ok(views) => {
                let all = find_all(&store, account, MailboxRole::Archive, &subject);
                let inbox = find_all(&store, account, MailboxRole::Inbox, &subject);
                let sent = find_all(&store, account, MailboxRole::Sent, &subject);
                let counts = format!(
                    "{} views; {} in All Mail, {} in Inbox, {} in Sent",
                    views.len(),
                    all.len(),
                    inbox.len(),
                    sent.len()
                );
                if inbox.is_empty() || all.is_empty() {
                    Err(format!("not found: {counts}"))
                } else if inbox.iter().chain(&sent).all(|e| all.contains(e)) {
                    Ok(counts)
                } else {
                    Err(format!("stored apart from All Mail: {counts}"))
                }
            }
        };
        report.record("labels", t, labels);

        let t = Instant::now();
        let body = match email {
            Some(e) => raw_message(&mut backend, &store, e, 0)
                .await
                .map_err(|e| e.to_string())
                .and_then(|raw| {
                    String::from_utf8_lossy(&raw)
                        .contains(&first_id)
                        .then(|| format!("{} octets", raw.len()))
                        .ok_or_else(|| "the body is not the message sent".into())
                }),
            None => Err("skipped: no message".into()),
        };
        report.record("body", t, body);

        // A reply to it, while a second connection watches the Inbox.
        let mut watch = if backend.supports_idle() {
            match connect().await {
                Ok(b) => b.watch_inbox().await.ok(),
                Err(_) => None,
            }
        } else {
            None
        };
        let t = Instant::now();
        let reply_id = new_message_id(&OsRandom, &address);
        let reply = message(&address, &reply_id, &reply_subject, Some(&first_id));
        let replied = match email {
            Some(_) => match backend.send(&reply, &folders, none).await {
                Ok(_) => arrive(&mut backend, &store, account, &reply_subject).await,
                Err(e) => Err(e.to_string()),
            },
            None => Err("skipped: no message".into()),
        };
        let reply_email = replied.clone().ok();
        report.record("reply to self", t, replied.map(|_| String::new()));

        let t = Instant::now();
        let threaded = match (email, reply_email) {
            (Some(a), Some(b)) => store
                .conversation_of(a)
                .map_err(|e| e.to_string())
                .and_then(|c| {
                    c.iter()
                        .any(|e| e.id == b)
                        .then(|| format!("{} emails in the conversation", c.len()))
                        .ok_or_else(|| "the reply is not in the conversation".into())
                }),
            _ => Err("skipped: no reply".into()),
        };
        report.record("local threading", t, threaded);

        let t = Instant::now();
        match watch.as_mut() {
            Some(w) => {
                let event = w.wait(Duration::from_secs(10)).await;
                report.record(
                    "IDLE",
                    t,
                    match event {
                        Ok(WatchEvent::Changed) => Ok("reported the new message".into()),
                        Ok(WatchEvent::Quiet) => Err("no change reported".into()),
                        Err(e) => Err(e.to_string()),
                    },
                );
            }
            None if backend.supports_idle() => {
                report.record("IDLE", t, Err("could not start".into()));
            }
            None => {
                report.record("IDLE", t, Ok("not offered; polling".into()));
            }
        }
        drop(watch);

        // Flag, read the change back, move to Trash.
        let t = Instant::now();
        let flagged = match email {
            Some(e) => {
                let remote = store.email_locator(e).unwrap().unwrap().remote_id;
                let flag = EmailChange::Keyword {
                    keyword: Keyword::new(Keyword::FLAGGED),
                    set: true,
                };
                match backend.change_email(&remote, &flag).await {
                    Ok(()) => match sync_account(&mut backend, &store, account).await {
                        Ok(_) => store
                            .email(e)
                            .ok()
                            .flatten()
                            .filter(|m| m.keywords.contains(&Keyword::new(Keyword::FLAGGED)))
                            .map(|_| String::new())
                            .ok_or_else(|| "the flag did not come back".into()),
                        Err(err) => Err(err.to_string()),
                    },
                    Err(err) => Err(err.to_string()),
                }
            }
            None => Err("skipped: no message".into()),
        };
        report.record("flag and read back", t, flagged);

        let t = Instant::now();
        let moved = match (email, mailbox(&store, account, MailboxRole::Trash)) {
            (Some(e), Some(trash)) => {
                let inbox = mailbox(&store, account, MailboxRole::Inbox).unwrap();
                let remote = store.email_locator(e).unwrap().unwrap().remote_id;
                let change = EmailChange::Mailboxes {
                    remove: vec![inbox.remote_id],
                    add: trash.remote_id,
                    replace: true,
                };
                match backend.change_email(&remote, &change).await {
                    Ok(()) => match sync_account(&mut backend, &store, account).await {
                        Ok(_) => {
                            let in_trash = find(&store, account, MailboxRole::Trash, &subject);
                            let in_inbox = find(&store, account, MailboxRole::Inbox, &subject);
                            match (in_trash, in_inbox) {
                                (Some(_), None) => Ok(String::new()),
                                (None, _) => Err("not in Trash".into()),
                                (_, Some(_)) => Err("still in the Inbox".into()),
                            }
                        }
                        Err(err) => Err(err.to_string()),
                    },
                    Err(err) => Err(err.to_string()),
                }
            }
            _ => Err("skipped: no message or no Trash".into()),
        };
        report.record("move to Trash", t, moved);

        // Clean up every tagged message in the four folders, then check. A
        // message shown in several of them (Gmail's labels, D81) is deleted
        // once.
        let t = Instant::now();
        let mut removed = 0;
        let mut errors = Vec::new();
        let mut tagged = Vec::new();
        for role in ROLES {
            for s in [&subject, &reply_subject] {
                for e in find_all(&store, account, role, s) {
                    if !tagged.contains(&e) {
                        tagged.push(e);
                    }
                }
            }
        }
        for e in tagged {
            let remote = store.email_locator(e).unwrap().unwrap().remote_id;
            match backend.change_email(&remote, &EmailChange::Destroy).await {
                Ok(()) => removed += 1,
                Err(err) => errors.push(err.to_string()),
            }
        }
        let cleaned = if errors.is_empty() {
            match sync_account(&mut backend, &store, account).await {
                Ok(_) => {
                    let left: usize = ROLES
                        .iter()
                        .map(|r| {
                            find_all(&store, account, *r, &subject).len()
                                + find_all(&store, account, *r, &reply_subject).len()
                        })
                        .sum();
                    if left == 0 {
                        Ok(format!("{removed} messages deleted"))
                    } else {
                        Err(format!("{left} left after deleting {removed}"))
                    }
                }
                Err(err) => Err(err.to_string()),
            }
        } else {
            Err(errors.join("; "))
        };
        report.record("delete for good", t, cleaned);

        let t = Instant::now();
        backend.logout().await;
        report.record("logout", t, Ok(String::new()));
    });
    if report.steps.len() < 2 && server.is_none() {
        report.skip("everything after the login");
    }
    let text = report.render(&label, server.as_ref());
    println!("{text}");
    if let Ok(path) = std::env::var("NOMAILER_DEV_COMPAT_OUT") {
        std::fs::write(&path, &text).unwrap();
    }
    assert_eq!(report.failed(), 0, "failed steps; see the report above");
}
