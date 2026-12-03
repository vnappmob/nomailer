//! Changing an account's settings in place (card ux-41, D51, slice 1)
//! against the test servers, through the shell's own functions, with a
//! temporary database and the `.test` Keychain service (never the real
//! one). Each test adds the test account, syncs it, changes its settings to
//! another valid form that reaches the same mailbox, checks that the test
//! passes as the same mailbox, that saving keeps every stored message (same
//! local ids, nothing downloaded again by the next sync), then changes them
//! back. Against the JMAP server, a wrong typed password must also fail the
//! test and change nothing.
//! Each test also runs Repair (slice 2) on the account first: the sign-in
//! with the current settings and the lookup of the address's published
//! settings (no password is sent to anything found), which must change
//! nothing.
//! Prints booleans, counts and verdicts only; never a host, user name or
//! password. Sends no mail and writes nothing to the server. An empty
//! mailbox is decided by the server fingerprint alone. Ignored by
//! default; run with the variables of `dev_server_accounts` (JMAP) or
//! `dev_server_imap` (IMAP) and
//! `cargo test -p nomailer-desktop -- --ignored --nocapture dev_server_account_settings`.

use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};

use nomailer_backend_imap::Security;
use nomailer_core::model::{AccountId, ListSort, secret_key};
use nomailer_core::shell::{SecretStore, Store};
use nomailer_store_sqlite::SqliteStore;

use crate::account_settings::{self, ConnectionSettings, staging_key};
use crate::config::{self, Settings};
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::secrets::{CachedSecrets, Keychain};

pub(crate) fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

pub(crate) fn test_app(name: &str) -> (App, std::path::PathBuf) {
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

/// Removes what a run left, also after a failed step: the password items
/// of every account of the temporary database in the `.test` Keychain
/// service, then the database. A left item would make the next build of
/// the test binary ask the user for Keychain access.
pub(crate) fn clean_up(app: &App, dir: &std::path::Path, passed: bool) {
    tauri::async_runtime::block_on(async {
        for account in app.store.accounts().unwrap_or_default() {
            if account.is_linked() {
                continue;
            }
            let _ = app.secrets.delete(&secret_key(account.id)).await;
            let _ = app.secrets.delete(&staging_key(account.id)).await;
        }
    });
    let _ = std::fs::remove_dir_all(dir);
    assert!(passed, "a step failed; see the output above");
}

/// Every stored message of the account by local id and server id: the same
/// after a change of settings for the same mailbox.
fn stored_messages(app: &App, id: AccountId) -> Vec<(i64, String)> {
    let mut out = Vec::new();
    for folder in app.store.mailboxes(id).unwrap() {
        for e in app
            .store
            .emails_in_mailbox(folder.id, ListSort::default(), 0, 100_000)
            .unwrap()
        {
            let locator = app.store.email_locator(e.id).unwrap().unwrap();
            out.push((e.id.0, locator.remote_id.0));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Tests `form` (with a typed password when given) and saves it; checks
/// the verdict, that nothing stored changed, that the staging item is gone
/// and that the next sync downloads nothing again. Prints the verdict and
/// counts only.
async fn change_to(
    app: &App,
    id: AccountId,
    form: &ConnectionSettings,
    password: Option<&str>,
    label: &str,
) {
    let before = stored_messages(app, id);
    let report = account_settings::test(app, id, form, password)
        .await
        .map_err(|f| f.message)
        .unwrap();
    println!(
        "{label}: test signed_in={:?} verdict={:?} moved_because={:?} gained={} lost={}",
        report
            .servers
            .iter()
            .map(|s| s.signed_in)
            .collect::<Vec<_>>(),
        report.verdict,
        report.moved_because,
        report.gained.len(),
        report.lost.len()
    );
    assert!(report.passed, "{label}: the test did not pass");
    let started = std::time::Instant::now();
    let outcome = account_settings::save(
        app,
        id,
        form,
        password,
        &account_settings::SaveChoices::default(),
    )
    .await
    .map_err(|f| f.message)
    .unwrap();
    assert!(outcome.saved, "{label}: not saved");
    assert_eq!(
        app.secrets.get(&staging_key(id)).await.unwrap(),
        None,
        "{label}: a staging item was left"
    );
    assert!(!app.store.pending_secret(id).unwrap());
    // The same mailbox: the stored messages keep their local and server ids.
    assert_eq!(
        stored_messages(app, id),
        before,
        "{label}: stored messages changed"
    );
    let report = mail::sync(app, id).await.unwrap();
    println!(
        "{label}: saved in {} ms; next sync full={} stored={} removed={}; messages kept={}",
        started.elapsed().as_millis(),
        report.full,
        report.stored,
        report.removed,
        before.len()
    );
    assert!(!report.full, "{label}: the next sync started over");
    // Mail may arrive meanwhile; nothing beyond it is downloaded again.
    assert!(
        report.stored < 5,
        "{label}: {} messages were stored again",
        report.stored
    );
}

/// A wrong typed password fails the test with the kind `auth` and is not
/// saved; the stored settings and password stay.
async fn wrong_password_changes_nothing(
    app: &App,
    id: AccountId,
    form: &ConnectionSettings,
    right: &str,
) {
    let account = app.store.account(id).unwrap().unwrap();
    let wrong = "nomailer-test-not-the-password";
    let outcome = account_settings::save(
        app,
        id,
        form,
        Some(wrong),
        &account_settings::SaveChoices::default(),
    )
    .await
    .map_err(|f| f.message)
    .unwrap();
    let kinds: Vec<_> = outcome.report.servers.iter().map(|s| s.kind).collect();
    println!("wrong password: saved={} kinds={kinds:?}", outcome.saved);
    assert!(!outcome.saved);
    assert!(kinds.contains(&Some("auth")));
    for s in &outcome.report.servers {
        assert!(!s.message.as_deref().unwrap_or("").contains(wrong));
    }
    let after = app.store.account(id).unwrap().unwrap();
    assert_eq!(
        (after.session_url, after.username),
        (account.session_url, account.username)
    );
    assert_eq!(
        app.secrets.get(&secret_key(id)).await.unwrap().as_deref(),
        Some(right)
    );
    assert_eq!(app.secrets.get(&staging_key(id)).await.unwrap(), None);
}

/// The same server address in another form: an explicit port 443 and the
/// well-known path, which the server resolves to the same session.
/// Repair (slice 2) for the account: signs in with its current settings and
/// looks up what its address publishes. Prints the outcome and counts only
/// (never a host or an address); checks that signing in works, that
/// every row it reports is one of the known keys, and that nothing was
/// changed.
async fn repair_step(app: &App, id: AccountId, label: &str) {
    let before = app.store.account(id).unwrap().unwrap().session_url;
    let report = account_settings::repair(app, id).await.unwrap();
    println!(
        "{label}: repair signed_in={} servers={} outcome={} found={} rows={} differing={} tried={}",
        report.signed_in,
        report.servers.len(),
        report.outcome,
        report.found.is_some(),
        report.rows.len(),
        report.rows.iter().filter(|r| r.differs).count(),
        report.tried.len()
    );
    assert!(report.signed_in, "{label}: the current settings sign in");
    assert_eq!(report.rows.is_empty(), report.found.is_none());
    assert!(["match", "differs", "jmap", "none"].contains(&report.outcome));
    let after = app.store.account(id).unwrap().unwrap().session_url;
    assert_eq!(before, after, "{label}: repair changed the settings");
}

fn equivalent_jmap(url: &str) -> String {
    let rest = url.trim_end_matches('/');
    let (scheme, host_path) = rest.split_once("://").unwrap_or(("https", rest));
    let host = host_path.split('/').next().unwrap_or(host_path);
    if host.contains(':') {
        format!("{scheme}://{host}/.well-known/jmap")
    } else {
        format!("{scheme}://{host}:443/.well-known/jmap")
    }
}

#[test]
#[ignore = "needs a JMAP test server and the Keychain"]
fn dev_server_account_settings_jmap() {
    let (app, dir) = test_app("settings-jmap");
    let app = std::sync::Arc::new(app);
    let shared = std::sync::Arc::clone(&app);
    let (url, user, password) = (
        var("NOMAILER_DEV_URL"),
        var("NOMAILER_DEV_USER"),
        var("NOMAILER_DEV_PASSWORD"),
    );
    // On a thread of its own, so that a failed step still reaches the
    // clean-up below.
    let outcome = std::thread::spawn(move || {
        tauri::async_runtime::block_on(async move {
            let app = shared;
            let account = mail::add_account(&app, &url, &user, &password)
                .await
                .unwrap();
            let id = account.id;
            mail::sync(&app, id).await.unwrap();
            let fingerprint = app.store.server_fingerprint(id).unwrap();
            println!(
                "jmap: fingerprint stored={} messages={}",
                fingerprint.is_some(),
                stored_messages(&app, id).len()
            );
            assert!(fingerprint.is_some_and(|f| f.starts_with("jmap1:")));
            repair_step(&app, id, "jmap").await;
            let original = account_settings::form(&app, id).unwrap().settings;
            let mut changed = original.clone();
            changed.server = equivalent_jmap(&url);
            assert_ne!(changed.server, original.server);
            wrong_password_changes_nothing(&app, id, &changed, &password).await;
            // With the account's own password typed: it goes through the
            // staging item of the `.test` Keychain service.
            change_to(
                &app,
                id,
                &changed,
                Some(&password),
                "jmap equivalent address",
            )
            .await;
            change_to(&app, id, &original, None, "jmap back").await;
            let back = app.store.account(id).unwrap().unwrap();
            assert_eq!(back.session_url, account.session_url);
            mail::remove_account(&app, id).await.unwrap();
        })
    })
    .join();
    clean_up(&app, &dir, outcome.is_ok());
}

#[test]
#[ignore = "needs an IMAP and SMTP test server and the Keychain"]
fn dev_server_account_settings_imap() {
    let (app, dir) = test_app("settings-imap");
    let app = std::sync::Arc::new(app);
    let shared = std::sync::Arc::clone(&app);
    let s = crate::dev_server_imap_test::settings();
    // On a thread of its own, so that a failed step still reaches the
    // clean-up below.
    let outcome = std::thread::spawn(move || {
        tauri::async_runtime::block_on(async move {
            let app = shared;
            let account = mail::add_imap_account(
                &app,
                s.address.clone(),
                &s.user,
                s.credential.password().unwrap_or_default(),
            )
            .await
            .unwrap();
            let id = account.id;
            mail::sync(&app, id).await.unwrap();
            let fingerprint = app.store.server_fingerprint(id).unwrap();
            println!(
                "imap: fingerprint stored={} messages={}",
                fingerprint.is_some(),
                stored_messages(&app, id).len()
            );
            assert!(fingerprint.is_some_and(|f| f.starts_with("imap1:")));
            repair_step(&app, id, "imap").await;
            let original = account_settings::form(&app, id).unwrap().settings;
            // Another valid combination on the same servers: STARTTLS on 143
            // for IMAP and the other submission port for SMTP (both kept
            // encrypted).
            let mut changed = original.clone();
            let incoming = changed.incoming.as_mut().unwrap();
            incoming.port = 143;
            incoming.security = "starttls".into();
            let outgoing = changed.outgoing.as_mut().unwrap();
            if s.address.smtp.security == Security::StartTls {
                outgoing.port = 465;
                outgoing.security = "tls".into();
            } else {
                outgoing.port = 587;
                outgoing.security = "starttls".into();
            }
            // No wrong password here: the mail server of this test mailbox may
            // ban an address after refused logins.
            change_to(
                &app,
                id,
                &changed,
                Some(s.credential.password().unwrap_or_default()),
                "imap other ports",
            )
            .await;
            let stored = app.store.account(id).unwrap().unwrap();
            assert_ne!(stored.session_url, account.session_url);
            change_to(&app, id, &original, None, "imap back").await;
            let back = app.store.account(id).unwrap().unwrap();
            assert_eq!(back.session_url, account.session_url);
            mail::remove_account(&app, id).await.unwrap();
        })
    })
    .join();
    clean_up(&app, &dir, outcome.is_ok());
}
