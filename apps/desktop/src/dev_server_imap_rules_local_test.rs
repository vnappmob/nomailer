//! Rules on this computer for an IMAP account whose server keeps none
//! (card p5-14, D82) end to end against the IMAP and SMTP test mailbox,
//! through the shell's own functions, a temporary SQLite database and the
//! `.test` Keychain service. Ignored by default; the variables are those of
//! `dev_server_imap`, and none is printed:
//!
//! `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_PORT=… NOMAILER_DEV_SMTP_HOST=…
//! NOMAILER_DEV_SMTP_PORT=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=…
//! cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_imap_rules_local`
//!
//! The test mailbox's server keeps rules (ManageSieve), so the test records
//! in the shell's probe record that it keeps none, as a probe of such a
//! server would; it never reads, writes or activates a script on the
//! server. It creates a tagged folder, saves a local rule that files a
//! tagged subject into it, read and flagged, and sends one tagged message
//! to the test address itself, which the rules step after a sync must file
//! through the queue. It then sends a second one, drops the app, opens the
//! same data directory as a new app run and checks that the first sync of
//! that run files it too, and that the first message is not handled again.
//! It deletes the tagged messages (also their copies in Sent), the folder
//! and the account, also after a failed step. Prints booleans and counts
//! only.

use std::path::Path;
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use nomailer_backend_imap::SieveProbe;
use nomailer_core::backend::mail::{
    EmailAddress, EmailChange, Keyword, MailBackend, MailChanges, MailboxChange, MailboxRole,
    PageRequest, RemoteMailboxId,
};
use nomailer_core::compose::new_message_id;
use nomailer_core::model::{AccountId, DraftContent, EmailId, ListSort, RulesScript};
use nomailer_core::queue;
use nomailer_core::rules::script::{Row, RulesEdit};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;

use crate::config::{self, Settings};
use crate::dev_server_imap_test::settings;
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::platform::{OsRandom, SystemClock};
use crate::secrets::{CachedSecrets, Keychain};

/// An app run on the data directory `dir`.
fn open_app(dir: &Path) -> App {
    let location = config::locate(dir.to_str(), "/never/used".into());
    assert_ne!(location.keychain_service, config::KEYCHAIN_SERVICE);
    let (wake, _woken) = mpsc::channel();
    App {
        store: SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap(),
        http: ReqwestHttp::new().unwrap(),
        sync_lock: Mutex::new(()),
        wake: Mutex::new(wake),
        secrets: CachedSecrets::new(Keychain::new(&location.keychain_service)),
        settings: Settings::load(dir),
        handle: OnceLock::new(),
        imap_pools: crate::imap_pool::ImapPools::default(),
        oauth: crate::oauth::OAuth::default(),
    }
}

/// What the test created, for the cleanup.
#[derive(Default)]
struct Created {
    account: Option<AccountId>,
    folder: Option<RemoteMailboxId>,
    subjects: Vec<String>,
}

#[test]
#[ignore = "needs an IMAP and SMTP test mailbox and the Keychain"]
fn dev_server_imap_rules_local() {
    let dir =
        std::env::temp_dir().join(format!("nomailer-imap-rules-local-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let result = tauri::async_runtime::block_on(async {
        let mut created = Created::default();
        let mut app = open_app(&dir);
        let outcome = steps(&dir, &mut app, &mut created).await;
        cleanup(&app, &created).await;
        outcome
    });
    std::fs::remove_dir_all(&dir).unwrap();
    result.unwrap();
}

/// Runs the account's due operations as the queue runner does.
async fn run(app: &App, id: AccountId) -> Result<(), String> {
    let mut backend = mail::connect_account(app, id)
        .await
        .map_err(|e| e.message)?;
    let report = queue::run_due(&mut backend, &app.store, &SystemClock, id)
        .await
        .map_err(|e| e.to_string())?;
    if report.failed > 0 {
        return Err(format!("{} queued changes failed", report.failed));
    }
    Ok(())
}

/// The stored message with `subject` in the folder `mailbox`, if any.
fn find_in(
    app: &App,
    account: AccountId,
    folder: &RemoteMailboxId,
    subject: &str,
) -> Option<EmailId> {
    let mailbox = app
        .store
        .mailboxes(account)
        .ok()?
        .into_iter()
        .find(|m| &m.remote_id == folder)?;
    app.store
        .emails_in_mailbox(mailbox.id, ListSort::default(), 0, 200)
        .ok()?
        .into_iter()
        .find(|e| e.subject.as_deref() == Some(subject))
        .map(|e| e.id)
}

fn inbox(app: &App, account: AccountId) -> Result<RemoteMailboxId, String> {
    app.store
        .mailboxes(account)
        .map_err(|e| e.0)?
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
        .map(|m| m.remote_id)
        .ok_or_else(|| "no Inbox".into())
}

/// Sends a message with `subject` to the test address itself through the queue.
async fn send(app: &App, id: AccountId, subject: &str) -> Result<(), String> {
    let s = settings();
    let draft =
        queue::create_draft(&app.store, &OsRandom, &SystemClock, id).map_err(|e| e.to_string())?;
    let identity = app.store.identities(id).map_err(|e| e.0)?.remove(0).id;
    let content = DraftContent {
        plain_text: false,
        sensitivity: Default::default(),
        importance: Default::default(),
        on_behalf_of: None,
        identity: Some(identity),
        to: vec![EmailAddress {
            name: None,
            email: s.address.address.clone(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: subject.to_owned(),
        body_html: "<p>Synthetic test message.</p>".into(),
        receipts: Default::default(),
    };
    queue::send_draft(&app.store, &SystemClock, draft, content).map_err(|e| e.to_string())?;
    run(app, id).await
}

/// Syncs until the message with `subject` is stored in the folder or in the
/// Inbox; true when it is in the folder.
async fn wait_filed(
    app: &App,
    id: AccountId,
    folder: &RemoteMailboxId,
    subject: &str,
) -> Result<bool, String> {
    let inbox = inbox(app, id)?;
    for _ in 0..30 {
        mail::sync(app, id).await?;
        // The rules step queued the move; send it as the runner would.
        run(app, id).await?;
        if find_in(app, id, folder, subject).is_some() {
            return Ok(true);
        }
        if find_in(app, id, &inbox, subject).is_some() {
            return Ok(false);
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    Err("the message did not arrive".into())
}

/// Read, flagged and in the folder on the server too, after a fresh sync.
async fn check_on_server(
    app: &App,
    id: AccountId,
    folder: &RemoteMailboxId,
    subject: &str,
) -> Result<(), String> {
    mail::sync(app, id).await?;
    let email = find_in(app, id, folder, subject).ok_or("not in the folder after a sync")?;
    let in_inbox = find_in(app, id, &inbox(app, id)?, subject).is_some();
    let stored = app.store.email(email).map_err(|e| e.0)?.ok_or("gone")?;
    let read = stored.keywords.contains(&Keyword::new(Keyword::SEEN));
    let flagged = stored.keywords.contains(&Keyword::new(Keyword::FLAGGED));
    println!("filed: in folder=true in Inbox={in_inbox} read={read} flagged={flagged}");
    if in_inbox || !read || !flagged {
        return Err("the rule did not apply as saved".into());
    }
    Ok(())
}

async fn steps(dir: &Path, app: &mut App, created: &mut Created) -> Result<(), String> {
    let s = settings();
    let tag = new_message_id(&OsRandom, &s.address.address)[..8].to_owned();
    let account = mail::add_imap_account(
        app,
        s.address.clone(),
        &s.user,
        s.credential.password().unwrap_or_default(),
    )
    .await?;
    let id = account.id;
    created.account = Some(id);
    // The first sync probes ManageSieve (inline in a harness).
    mail::sync(app, id).await?;
    println!(
        "probe: server keeps rules={}",
        app.imap_pools.sieve_without_rules(id) == Some(false)
    );

    // What a probe of a server without ManageSieve records.
    let recorded = mail::remember_sieve(
        app,
        id,
        SieveProbe {
            offered: false,
            extensions: Vec::new(),
        },
        false,
        false,
        None,
    );
    if !recorded || app.imap_pools.sieve_without_rules(id) != Some(true) {
        return Err("the probe record was not taken".into());
    }

    // A tagged folder to file into.
    let folder = {
        let mut backend = mail::connect_account(app, id)
            .await
            .map_err(|e| e.message)?;
        backend
            .create_folder(&format!("nomailer-local-rules-{tag}"), None)
            .await
            .map_err(|e| format!("create folder: {:?}", e.kind()))?
            .id
    };
    created.folder = Some(folder.clone());

    // This sync runs the rules step in the new mode and sets the mark.
    mail::sync(app, id).await?;
    let state = app
        .store
        .rules(id)
        .map_err(|e| e.0)?
        .ok_or("no rules row")?;
    let mode = matches!(state.script, RulesScript::Local { arrival: true, .. });
    let mark = app.store.arrival_mark(id).map_err(|e| e.0)?;
    println!("mode: on arrival={mode} mark set={}", mark.is_some());
    if !mode || mark.is_none() {
        return Err("the account did not enter the mode".into());
    }

    let paths = queue::rule_folders(&app.store, id).map_err(|e| e.to_string())?;
    let position = app
        .store
        .mailboxes(id)
        .map_err(|e| e.0)?
        .into_iter()
        .position(|m| m.remote_id == folder)
        .ok_or("the new folder was not synced")?;
    let path = paths[position].path.clone();
    let view = queue::rules(&app.store, id).map_err(|e| e.to_string())?;
    let rule = Rule {
        name: format!("nomailer local rule {tag}"),
        enabled: true,
        conditions: vec![Condition::Contains {
            field: Field::Subject,
            text: format!("[local-rule-{tag}]"),
        }],
        mark_read: true,
        flag: true,
        disposition: Disposition::MoveTo(path),
        stop: true,
    };
    let edit = RulesEdit {
        rows: view
            .rows
            .iter()
            .map(|r| Row::Keep {
                block: r.block,
                enabled: r.enabled,
            })
            .chain([Row::Rule { block: None, rule }])
            .collect(),
        blocked: None,
    };
    queue::save_rules(
        &app.store,
        &SystemClock,
        id,
        &view.base,
        view.expected.as_deref(),
        &edit,
        false,
    )
    .map_err(|e| e.to_string())?;

    // A message while the app runs.
    let first = format!("[local-rule-{tag}] nomailer local rule test 1");
    created.subjects.push(first.clone());
    send(app, id, &first).await?;
    if !wait_filed(app, id, &folder, &first).await? {
        return Err("the first message stayed in the Inbox".into());
    }
    check_on_server(app, id, &folder, &first).await?;

    // A message while the app is closed: sent, then a new app run on the
    // same data directory.
    let second = format!("[local-rule-{tag}] nomailer local rule test 2");
    created.subjects.push(second.clone());
    send(app, id, &second).await?;
    *app = open_app(dir);
    crate::rules_arrival::forget(id);
    tokio::time::sleep(Duration::from_secs(5)).await;
    let before = app.store.arrival_mark(id).map_err(|e| e.0)?.map(|m| m.mark);
    if !wait_filed(app, id, &folder, &second).await? {
        return Err("the second message stayed in the Inbox after a restart".into());
    }
    check_on_server(app, id, &folder, &second).await?;
    let after = app.store.arrival_mark(id).map_err(|e| e.0)?.map(|m| m.mark);
    println!("restart: mark advanced={}", after > before);
    // The first message is still filed once, unchanged.
    if find_in(app, id, &folder, &first).is_none() {
        return Err("the first message left the folder".into());
    }
    Ok(())
}

/// Deletes the tagged messages (also in Inbox and Sent), the folder and the
/// account. Every step is tried.
async fn cleanup(app: &App, created: &Created) {
    let Some(id) = created.account else {
        return;
    };
    let mut messages = 0;
    let mut folder_gone = created.folder.is_none();
    match mail::connect_account(app, id).await {
        Ok(mut backend) => {
            if let Ok(mailboxes) = backend.list_mailboxes().await {
                for m in mailboxes.iter().filter(|m| {
                    matches!(m.role, Some(MailboxRole::Sent | MailboxRole::Inbox))
                        || Some(&m.id) == created.folder.as_ref()
                }) {
                    let Ok(page) = backend
                        .list_emails(
                            &m.id,
                            &PageRequest {
                                limit: 100,
                                after: None,
                            },
                        )
                        .await
                    else {
                        continue;
                    };
                    for e in page.emails.into_iter().filter(|e| {
                        e.subject
                            .as_deref()
                            .is_some_and(|s| created.subjects.iter().any(|t| t == s))
                    }) {
                        if backend
                            .change_email(&e.id, &EmailChange::Destroy)
                            .await
                            .is_ok()
                        {
                            messages += 1;
                        }
                    }
                }
            }
            if let Some(folder) = &created.folder {
                folder_gone = backend
                    .change_folder(&MailboxChange::Destroy {
                        mailboxes: vec![folder.clone()],
                        emails: Vec::new(),
                    })
                    .await
                    .is_ok();
            }
        }
        Err(_) => println!("cleanup: could not connect"),
    }
    let removed = mail::remove_account(app, id).await.is_ok();
    println!(
        "cleanup: messages deleted={messages} folder deleted={folder_gone} account removed={removed}"
    );
}
