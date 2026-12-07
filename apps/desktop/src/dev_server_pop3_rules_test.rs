//! Rules of a POP3 account (card p6-02, D73) end to end against the POP3
//! and SMTP test mailbox, through the shell's own functions and a temporary
//! SQLite database, with the `.test` Keychain service. Ignored by default;
//! the variables are those of `dev_server_pop3`, and none is printed:
//!
//! `NOMAILER_DEV_IMAP_HOST=… NOMAILER_DEV_IMAP_USER=… NOMAILER_DEV_IMAP_PASSWORD=…
//! NOMAILER_DEV_SMTP_HOST=… NOMAILER_DEV_SMTP_PORT=… [NOMAILER_DEV_POP_PORT=995]
//! cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_pop3_rules`
//!
//! It makes a tagged synthetic Sieve script active through ManageSieve on
//! the same host (one filter that files a subject nothing sends into a
//! folder), checks that the Rules view lists it as a webmail filter that
//! keeps mail from the Inbox, saves a local rule, sends one tagged message
//! to the test address itself and checks that the download filed it into
//! Archive, read and flagged, never into the Inbox. It then restores the
//! script that was active before (or none), deletes the tagged script, and
//! deletes the message and its Sent copy, here and on the server, also
//! after a failed step. Prints booleans and counts only.

use std::time::Duration;

use nomailer_backend_imap::managesieve;
use nomailer_core::backend::mail::{EmailAddress, Keyword, MailboxRole};
use nomailer_core::compose::new_message_id;
use nomailer_core::model::{AccountId, DraftContent, EmailId};
use nomailer_core::queue;
use nomailer_core::rules::script::{Row, RulesEdit};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::shell::Store;
use nomailer_store_sqlite::SqliteStore;

use crate::connector::TcpConnector;
use crate::dev_server_pop3_test::{address, find, on_server, run};
use crate::platform::{OsRandom, SystemClock};

type Sieve = managesieve::Client<<TcpConnector as nomailer_backend_imap::StreamConnector>::Stream>;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

async fn sieve() -> Result<Sieve, String> {
    let a = address();
    managesieve::connect(
        &TcpConnector,
        &a.pop.host,
        &a.address,
        &var("NOMAILER_DEV_IMAP_PASSWORD"),
    )
    .await
    .map_err(|e| format!("ManageSieve: {:?}", e.kind()))
}

/// What the test created, for the cleanup.
#[derive(Default)]
struct Created {
    account: Option<AccountId>,
    script: Option<String>,
    subject: Option<String>,
}

#[test]
#[ignore = "needs a POP3 and SMTP test mailbox with ManageSieve, and the Keychain"]
fn dev_server_pop3_rules() {
    use std::sync::mpsc;
    use std::sync::{Mutex, OnceLock};

    use crate::config::{self, Settings};
    use crate::http::ReqwestHttp;
    use crate::mail::App;
    use crate::secrets::{CachedSecrets, Keychain};

    let dir = std::env::temp_dir().join(format!("nomailer-pop3-rules-{}", std::process::id()));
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
        let mut client = sieve().await?;
        let was_active = client
            .list_scripts()
            .await
            .map_err(|e| format!("{:?}", e.kind()))?
            .into_iter()
            .find(|s| s.active)
            .map(|s| s.name);
        println!(
            "sieve: a script was active before = {}",
            was_active.is_some()
        );
        client.logout().await;
        let mut created = Created::default();
        let outcome = steps(&app, &mut created).await;
        cleanup(&app, was_active.as_deref(), &created).await;
        outcome
    });
    std::fs::remove_dir_all(&dir).unwrap();
    result.unwrap();
}

async fn steps(app: &crate::mail::App, created: &mut Created) -> Result<(), String> {
    let a = address();
    let password = var("NOMAILER_DEV_IMAP_PASSWORD");
    let tag = new_message_id(&OsRandom, &a.address)[..8].to_owned();

    // A webmail filter that moves mail out of the Inbox; its subject is
    // never sent, so it files nothing.
    let name = format!("nomailer-test-pop-{tag}");
    let text = format!(
        "require [\"fileinto\"];\r\n\
         # rule:[nomailer test filter {tag}]\r\n\
         if header :contains \"subject\" \"[never-{tag}]\"\r\n\
         {{\r\n\tfileinto \"INBOX.nomailer-test-{tag}\";\r\n}}\r\n"
    );
    {
        let mut client = sieve().await?;
        client
            .put_script(&name, &text)
            .await
            .map_err(|e| format!("put: {:?}", e.kind()))?;
        created.script = Some(name.clone());
        client
            .set_active(&name)
            .await
            .map_err(|e| format!("activate: {:?}", e.kind()))?;
        client.logout().await;
    }

    let account = crate::mail::add_pop3_account(app, a.clone(), &a.address, &password).await?;
    let id = account.id;
    created.account = Some(id);
    // The first sync downloads the mailbox, then records that rules run
    // here and reads the server's filters (due on a fresh start).
    crate::mail::sync(app, id).await?;
    let view = queue::rules(&app.store, id).map_err(|e| e.to_string())?;
    let listed = view
        .webmail_filters
        .iter()
        .any(|f| f.name == format!("nomailer test filter {tag}") && f.summary.contains("move to"));
    println!(
        "rules: local={} supported={} filters={} tagged filter listed={listed}",
        view.local,
        view.supported,
        view.webmail_filters.len()
    );
    if !view.local || !listed {
        return Err("the webmail filter was not listed".into());
    }

    // A local rule for the tagged subject.
    let subject = format!("[pop-rule-{tag}] nomailer local rule test");
    let rule = Rule {
        name: format!("nomailer local rule {tag}"),
        enabled: true,
        conditions: vec![Condition::Contains {
            field: Field::Subject,
            text: format!("[pop-rule-{tag}]"),
        }],
        mark_read: true,
        flag: true,
        disposition: Disposition::MoveTo("Archive".into()),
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

    // Send it to the test address itself.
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
        filed = find(&app.store, id, MailboxRole::Archive, &subject);
        if filed.is_some() || find(&app.store, id, MailboxRole::Inbox, &subject).is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    let in_inbox = find(&app.store, id, MailboxRole::Inbox, &subject).is_some();
    let email = app
        .store
        .email(filed.ok_or(format!("not filed into Archive (in the Inbox: {in_inbox})"))?)
        .map_err(|e| e.0)?
        .ok_or("gone")?;
    let read = email.keywords.contains(&Keyword::new(Keyword::SEEN));
    let flagged = email.keywords.contains(&Keyword::new(Keyword::FLAGGED));
    println!("download: in Archive=true in Inbox={in_inbox} read={read} flagged={flagged}");
    if in_inbox || !read || !flagged {
        return Err("the local rule did not apply as saved".into());
    }
    Ok(())
}

/// Restores the active script, deletes the tagged script, the tagged
/// messages here and on the server, and the account. Every step is tried.
async fn cleanup(app: &crate::mail::App, was_active: Option<&str>, created: &Created) {
    match sieve().await {
        Ok(mut client) => {
            let restored = client.set_active(was_active.unwrap_or("")).await.is_ok();
            let deleted = match &created.script {
                Some(name) => client.delete_script(name).await.is_ok(),
                None => true,
            };
            client.logout().await;
            println!("cleanup: script restored={restored} tagged script deleted={deleted}");
        }
        Err(e) => println!("cleanup: {e}"),
    }
    let Some(id) = created.account else {
        return;
    };
    if let Some(subject) = &created.subject {
        let mut ids: Vec<EmailId> = Vec::new();
        for role in [MailboxRole::Archive, MailboxRole::Inbox, MailboxRole::Sent] {
            ids.extend(find(&app.store, id, role, subject));
        }
        for email in &ids {
            let _ = queue::delete_email(&app.store, &SystemClock, *email);
        }
        run(app, id).await;
        for email in &ids {
            let _ = queue::destroy_email(&app.store, &SystemClock, *email);
        }
        run(app, id).await;
        println!(
            "cleanup: tagged messages left on the server={}",
            on_server(subject).await
        );
    }
    let _ = crate::mail::remove_account(app, id).await;
}
