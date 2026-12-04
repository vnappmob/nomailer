//! Pairing a CalDAV and CardDAV account with a mail account (card p5-15,
//! slice 3) through the shell's own functions, against the JMAP test
//! server and its DAV side, with a temporary database and the `.test`
//! Keychain service (never the real one). Ignored by default; needs the
//! same variables as `dev_server_test`.
//!
//! Adds the test account as a mail account, looks for its calendars and
//! contacts, refuses a wrong typed password without adding anything, adds
//! them paired with "the same password" (copied into the new account's own
//! item) and refreshes them; updates both passwords to the account's own,
//! runs Repair (nothing moved), tests and saves the servers unchanged, and
//! removes the mail account: the paired account stays, unpaired. Removes
//! both accounts and their Keychain items, also after a failed step.
//! Prints booleans and counts only; sends no mail and writes nothing to the
//! server.

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

use nomailer_core::backend::mail::ErrorKind;
use nomailer_core::backend::pim::PimKind;
use nomailer_core::model::{AccountId, secret_key};
use nomailer_core::pim::PimStore as _;
use nomailer_core::shell::{SecretStore, Store};
use nomailer_store_sqlite::SqliteStore;

use crate::config::{self, Settings};
use crate::dav::{self, NewDavAccount};
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::secrets::{CachedSecrets, Keychain};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn test_app(name: &str) -> (App, std::path::PathBuf) {
    let dir = std::env::temp_dir().join(format!("nomailer-{name}-{}", std::process::id()));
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
    (app, dir)
}

/// Whether the stored password equals `expected`, without printing either.
async fn stored_is(app: &App, id: AccountId, expected: &str) -> bool {
    app.secrets
        .get(&secret_key(id))
        .await
        .ok()
        .flatten()
        .as_deref()
        == Some(expected)
}

fn request(user: &str, hosts: &[String], mail: AccountId, password: Option<&str>) -> NewDavAccount {
    NewDavAccount {
        address: user.to_owned(),
        url: None,
        hosts: hosts.to_vec(),
        username: None,
        password: password.unwrap_or_default().to_owned(),
        paired_with: Some(mail.0),
        same_password: password.is_none(),
        create_missing: false,
    }
}

async fn steps(app: &App, created: &mut Vec<AccountId>) -> Result<(), String> {
    let (url, user, password) = (
        var("NOMAILER_DEV_URL"),
        var("NOMAILER_DEV_USER"),
        var("NOMAILER_DEV_PASSWORD"),
    );
    let mail = mail::add_account(app, &url, &user, &password)
        .await
        .map_err(|e| format!("mail account: {e}"))?
        .id;
    created.push(mail);

    // What the offer shows: discovery sends no password.
    let (found, _) = dav::discover(app, &user, None)
        .await
        .map_err(|f| format!("discovery: {:?}", f.kind))?;
    let hosts: Vec<String> = [found.cal.as_ref(), found.card.as_ref()]
        .into_iter()
        .flatten()
        .map(|c| c.url.hostname().to_owned())
        .collect();
    println!(
        "offer: calendars={} contacts={} google={}",
        found.cal.is_some(),
        found.card.is_some(),
        found.is_google()
    );

    // A wrong typed password adds nothing.
    let before = app.store.accounts().map_err(|e| format!("{e:?}"))?.len();
    let refused = dav::add_request(
        app,
        request(&user, &hosts, mail, Some("nomailer-test-not-the-password")),
    )
    .await
    .err();
    let after = app.store.accounts().map_err(|e| format!("{e:?}"))?.len();
    println!(
        "wrong password: refused={} auth={} nothing added={}",
        refused.is_some(),
        refused.as_ref().is_some_and(|f| f.kind == ErrorKind::Auth),
        before == after
    );
    if refused.is_none() || before != after {
        return Err("a wrong password was not refused cleanly".into());
    }

    // The same password: copied into the new account's own item.
    let account = dav::add_request(app, request(&user, &hosts, mail, None))
        .await
        .map_err(|f| format!("add: {:?}", f.kind))?;
    created.push(account.id);
    let dav_id = account.id;
    let colours = app.store.account(mail).ok().flatten().map(|a| a.colour);
    println!(
        "paired: with mail={} same password={} own copy={} colour of mail={}",
        account.paired_with == Some(mail),
        account.paired_secret,
        stored_is(app, dav_id, &password).await,
        colours == Some(account.colour)
    );
    if account.paired_with != Some(mail) || !account.paired_secret {
        return Err("the account was not paired".into());
    }
    mail::refresh_subscription(app, dav_id)
        .await
        .map_err(|f| format!("refresh: {:?}", f.kind))?;
    let calendars = app
        .store
        .collections(dav_id, PimKind::Calendar)
        .map_err(|e| format!("{e:?}"))?
        .len();
    let books = app
        .store
        .collections(dav_id, PimKind::Contacts)
        .map_err(|e| format!("{e:?}"))?
        .len();
    println!("refreshed: calendars={calendars} address books={books}");

    // Test and save passwords: each account checks its own.
    mail::update_password(app, mail, &password)
        .await
        .map_err(|f| format!("mail password: {:?}", f.kind))?;
    mail::update_password(app, dav_id, &password)
        .await
        .map_err(|f| format!("dav password: {:?}", f.kind))?;
    println!("passwords updated: both");

    // Repair, then the servers tested and saved as they are.
    let repaired = dav::repair(app, dav_id)
        .await
        .map_err(|f| format!("repair: {:?}", f.kind))?;
    println!("repair: moved={}", repaired.changed);
    let saved = dav::change_servers(
        app,
        dav_id,
        repaired.calendars.as_deref(),
        repaired.contacts.as_deref(),
        true,
    )
    .await
    .map_err(|f| format!("change servers: {:?}", f.kind))?;
    println!("servers tested and saved: changed={}", saved.changed);
    let refused = dav::change_servers(app, dav_id, Some("http://dav.example.test/"), None, false)
        .await
        .is_err();
    println!("an http address refused: {refused}");
    if !refused {
        return Err("an http home was accepted".into());
    }

    // Removing the mail account ends the pairing; the calendars stay.
    mail::remove_account(app, mail)
        .await
        .map_err(|e| format!("remove mail: {e}"))?;
    created.retain(|a| *a != mail);
    let left = app
        .store
        .account(dav_id)
        .map_err(|e| format!("{e:?}"))?
        .ok_or("the paired account went with the mail account")?;
    println!(
        "after removing the mail account: stays=true paired={} same password={}",
        left.paired_with.is_some(),
        left.paired_secret
    );
    if left.paired_with.is_some() || left.paired_secret {
        return Err("the pairing outlived the mail account".into());
    }
    Ok(())
}

#[test]
#[ignore = "needs a JMAP test server and the Keychain"]
fn dev_server_dav_pairing() {
    let (app, dir) = test_app("dav-pairing");
    tauri::async_runtime::block_on(async {
        let mut created = Vec::new();
        let outcome = steps(&app, &mut created).await;
        for id in created {
            let _ = mail::remove_account(&app, id).await;
        }
        if let Err(e) = outcome {
            panic!("{e}");
        }
    });
    std::fs::remove_dir_all(&dir).unwrap();
}
