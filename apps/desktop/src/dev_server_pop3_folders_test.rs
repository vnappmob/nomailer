//! Folders created by the user on a POP3 account (card p6-03, D74) end to
//! end against the POP3 and SMTP test mailbox, through the shell's own
//! functions and a temporary SQLite database, with the `.test` Keychain
//! service. Ignored by default; the variables are those of
//! `dev_server_pop3`, and none is printed:
//!
//! `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=…
//! NOMAILER_DEV_SMTP_HOST=… NOMAILER_DEV_SMTP_PORT=… [NOMAILER_DEV_POP_PORT=995]
//! cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_pop3_folders`
//!
//! It adds the mailbox as a POP3 account that leaves messages on the
//! server (nothing is downloaded and deleted), creates a tagged folder
//! through the queue, saves a local rule that files a tagged subject into
//! it, sends one tagged message to the test address itself and checks that
//! the download filed it there and that a later sync kept the folder. It
//! renames the folder and checks the rule followed, deletes it into Deleted
//! Items (the server copy stays), then deletes it for good and checks that
//! the server copy of the tagged message is gone. The local Sent copy, any
//! tagged message left and the account are removed, also after a failed
//! step. Only the tagged message is ever deleted on the server. Prints
//! booleans and counts only.

use std::time::Duration;

use nomailer_core::backend::mail::{EmailAddress, MailboxRole};
use nomailer_core::compose::new_message_id;
use nomailer_core::housekeeping::{self, FolderDeletion};
use nomailer_core::model::{AccountId, DraftContent, EmailId, MailboxId};
use nomailer_core::queue;
use nomailer_core::rules::script::{Row, RulesEdit};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;

use crate::dev_server_pop3_test::{address, find, on_server, run};
use crate::platform::{OsRandom, SystemClock};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

/// What the test created, for the cleanup.
#[derive(Default)]
struct Created {
    account: Option<AccountId>,
    subject: Option<String>,
}

#[test]
#[ignore = "needs a POP3 and SMTP test mailbox and the Keychain"]
fn dev_server_pop3_folders() {
    use std::sync::mpsc;
    use std::sync::{Mutex, OnceLock};

    use crate::config::{self, Settings};
    use crate::http::ReqwestHttp;
    use crate::mail::App;
    use crate::secrets::{CachedSecrets, Keychain};

    let dir = std::env::temp_dir().join(format!("nomailer-pop3-folders-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let location = config::locate(dir.to_str(), "/never/used".into());
    assert_ne!(location.keychain_service, config::KEYCHAIN_SERVICE);
    let (wake, _woken) = mpsc::channel();
    let app = App {
        store: SqliteStore::open(&dir.join("nomailer.sqlite3")).unwrap(),
        http: ReqwestHttp::new().unwrap(),
        sync_lock: Mutex::new(()),
        wake: Mutex::new(wake),
        secrets: CachedSecrets::new(Keychain::new(&location.keychain_service)),
        settings: Settings::load(&dir),
        handle: OnceLock::new(),
        imap_pools: crate::imap_pool::ImapPools::default(),
        oauth: crate::oauth::OAuth::default(),
    };
    let result = tauri::async_runtime::block_on(async {
        let mut created = Created::default();
        let outcome = steps(&app, &mut created).await;
        cleanup(&app, &created).await;
        outcome
    });
    std::fs::remove_dir_all(&dir).unwrap();
    result.unwrap();
}

fn mailbox_named(store: &SqliteStore, id: AccountId, name: &str) -> Option<MailboxId> {
    store
        .mailboxes(id)
        .ok()?
        .into_iter()
        .find(|m| m.name == name)
        .map(|m| m.id)
}

fn in_folder(store: &SqliteStore, folder: MailboxId, subject: &str) -> Option<EmailId> {
    store
        .emails_in_mailbox(folder, nomailer_core::model::ListSort::default(), 0, 500)
        .ok()?
        .into_iter()
        .find(|e| e.subject.as_deref() == Some(subject))
        .map(|e| e.id)
}

async fn steps(app: &crate::mail::App, created: &mut Created) -> Result<(), String> {
    let a = address();
    let password = var("NOMAILER_DEV_IMAP_PASSWORD");
    let tag = new_message_id(&OsRandom, &a.address)[..8].to_owned();

    let account = crate::mail::add_pop3_account(app, a.clone(), &a.address, &password).await?;
    let id = account.id;
    created.account = Some(id);
    crate::mail::sync(app, id).await?;
    let stored = app
        .store
        .account(id)
        .map_err(|e| e.0)?
        .ok_or("no account")?;
    let copies = crate::commands::downloads_mail(&stored.session_url);
    println!("account: downloads mail={copies}");

    // A tagged folder through the queue.
    let name = format!("nomailer-folder-{tag}");
    queue::create_mailbox(&app.store, &SystemClock, id, &name, None).map_err(|e| e.to_string())?;
    run(app, id).await;
    let folder = mailbox_named(&app.store, id, &name).ok_or("the folder was not created")?;
    let remote = app
        .store
        .mailbox(folder)
        .map_err(|e| e.0)?
        .ok_or("gone")?
        .remote_id;
    println!(
        "folder: created, kept on this computer={}",
        nomailer_core::model::made_here(&remote.0)
    );

    // A local rule that files the tagged subject into it.
    let view = queue::rules(&app.store, id).map_err(|e| e.to_string())?;
    let rule = Rule {
        name: format!("nomailer folder rule {tag}"),
        enabled: true,
        conditions: vec![Condition::Contains {
            field: Field::Subject,
            text: format!("[pop-folder-{tag}]"),
        }],
        mark_read: false,
        flag: false,
        disposition: Disposition::MoveTo(name.clone()),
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

    // Send the tagged message to the test address itself.
    let subject = format!("[pop-folder-{tag}] nomailer local folder test");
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
            email: a.address.clone(),
        }],
        cc: Vec::new(),
        bcc: Vec::new(),
        subject: subject.clone(),
        body_html: "<p>Synthetic test message.</p>".into(),
        receipts: Default::default(),
    };
    queue::send_draft(&app.store, &SystemClock, draft, content).map_err(|e| e.to_string())?;
    created.subject = Some(subject.clone());
    run(app, id).await;

    let mut filed = None;
    for _ in 0..30 {
        crate::mail::sync(app, id).await?;
        filed = in_folder(&app.store, folder, &subject);
        if filed.is_some() || find(&app.store, id, MailboxRole::Inbox, &subject).is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let in_inbox = find(&app.store, id, MailboxRole::Inbox, &subject).is_some();
    println!(
        "download: filed into the folder={} in Inbox={in_inbox}",
        filed.is_some()
    );
    if filed.is_none() || in_inbox {
        return Err("the rule did not file the message into the folder".into());
    }
    // One more sync: the folder list is replaced, the folder stays.
    crate::mail::sync(app, id).await?;
    let kept = app.store.mailbox(folder).map_err(|e| e.0)?.is_some();
    println!("sync: folder kept={kept}");
    if !kept {
        return Err("a sync removed the folder".into());
    }

    // Renamed: the rule follows.
    let renamed = format!("nomailer-renamed-{tag}");
    housekeeping::rename_mailbox(&app.store, &SystemClock, folder, &renamed)
        .map_err(|e| e.to_string())?;
    run(app, id).await;
    let rules = app
        .store
        .local_rules(id)
        .map_err(|e| e.0)?
        .unwrap_or_default();
    let followed =
        rules.contains(&format!("\"{renamed}\"")) && !rules.contains(&format!("\"{name}\""));
    println!("rename: rule followed={followed}");
    if !followed {
        return Err("the rule did not follow the rename".into());
    }

    // Into Deleted Items: the server copy stays.
    let first = housekeeping::delete_mailbox_with(&app.store, &SystemClock, folder, copies)
        .map_err(|e| e.to_string())?;
    run(app, id).await;
    let after_trash = on_server(&subject).await;
    println!(
        "delete: into Deleted Items={} copies on the server after it={after_trash}",
        first == FolderDeletion::ToDeletedItems
    );
    if first != FolderDeletion::ToDeletedItems || after_trash != 1 {
        return Err("the first delete should only move the folder".into());
    }

    // For good: the folder, its message and the server copy go.
    let second = housekeeping::delete_mailbox_with(&app.store, &SystemClock, folder, copies)
        .map_err(|e| e.to_string())?;
    run(app, id).await;
    let gone_here = app.store.mailbox(folder).map_err(|e| e.0)?.is_none();
    let left = on_server(&subject).await;
    println!(
        "delete for good: permanently={} folder gone={gone_here} copies on the server={left}",
        second == FolderDeletion::Permanently
    );
    if second != FolderDeletion::Permanently || !gone_here || left != 0 {
        return Err("deleting the folder for good left something behind".into());
    }
    Ok(())
}

/// Deletes the tagged messages here and on the server and the account.
/// Every step is tried.
async fn cleanup(app: &crate::mail::App, created: &Created) {
    let Some(id) = created.account else {
        return;
    };
    if let Some(subject) = &created.subject {
        let mut ids: Vec<EmailId> = Vec::new();
        if let Ok(boxes) = app.store.mailboxes(id) {
            for m in boxes {
                ids.extend(in_folder(&app.store, m.id, subject));
            }
        }
        for email in &ids {
            let _ = queue::destroy_email(&app.store, &SystemClock, *email);
        }
        run(app, id).await;
        println!(
            "cleanup: tagged messages left here={} on the server={}",
            ids.len(),
            on_server(subject).await
        );
    }
    let _ = crate::mail::remove_account(app, id).await;
}
