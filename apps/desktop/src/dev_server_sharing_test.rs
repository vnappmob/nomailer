//! Shared folders and calendars and sending on behalf end to end against a
//! JMAP test server with two test accounts (cards p4-16 and p4-17), through
//! the shell's real HTTP client, the core's queue, sync and share functions
//! and SQLite stores. Ignored by default. Needs `NOMAILER_DEV_URL`, the first
//! account in `NOMAILER_DEV_USER` and `NOMAILER_DEV_PASSWORD`, and the second
//! in `NOMAILER_DEV_USER2` and `NOMAILER_DEV_PASSWORD2`; nothing is printed
//! about either. The first account shares a tagged folder (Editor) and a
//! tagged calendar (Editor) with the second; the second finds the linked
//! account, reads and marks the tagged message, adds an event to the
//! calendar and sends one tagged message on behalf of the first to the first
//! account's own address; the first revokes both shares and the second's
//! linked account goes away. Everything created is deleted, also when a step
//! fails.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::mail::{EmailAddress, Keyword, MailboxRole, RemoteEmailId};
use nomailer_core::backend::pim::{PimBackend, PimKind};
use nomailer_core::model::{AccountId, DraftContent, NewAccount};
use nomailer_core::pim::PimStore;
use nomailer_core::pim::ops;
use nomailer_core::queue;
use nomailer_core::share::{self, SharePreset, ShareTarget};
use nomailer_core::shell::Store;
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, Value, json};

use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};

type Backend = JmapMailBackend<ReqwestHttp>;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

async fn connect(user: &str, password: &str, remote: Option<&str>) -> Backend {
    let backend = JmapMailBackend::connect(
        ReqwestHttp::new().unwrap(),
        &var("NOMAILER_DEV_URL"),
        &Credentials {
            username: var(user),
            password: var(password),
        },
    )
    .await
    .unwrap();
    match remote {
        Some(r) => backend.for_account(r).unwrap(),
        None => backend,
    }
}

fn add_account(store: &SqliteStore, user: &str) -> AccountId {
    store
        .create_account(&NewAccount {
            name: "dev".into(),
            session_url: var("NOMAILER_DEV_URL"),
            username: var(user),
        })
        .unwrap()
}

fn map(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap()
}

async fn call(backend: &Backend, extra: &[&str], method: &str, args: Value) -> Value {
    let mut results = backend
        .client()
        .call_using(extra, &[(method, args)])
        .await
        .unwrap();
    results
        .remove(0)
        .unwrap_or_else(|e| panic!("{method} failed: {}", e.kind))
}

async fn run_mail(backend: &mut Backend, store: &SqliteStore, account: AccountId) {
    let report = queue::run_due(backend, store, &SystemClock, account)
        .await
        .unwrap();
    assert_eq!(
        report.failed + report.rolled_back,
        0,
        "mail queue: {report:?}"
    );
}

async fn run_pim(backend: &mut Backend, store: &SqliteStore, account: AccountId) {
    let report = ops::run_due(backend, store, &SystemClock, account)
        .await
        .unwrap();
    assert_eq!(
        report.failed + report.rolled_back,
        0,
        "pim queue: {report:?}"
    );
}

/// What the test created on the first account, removed at the end.
#[derive(Default)]
struct Created {
    folder: Option<String>,
    calendar: Option<String>,
}

#[test]
#[ignore = "needs a JMAP test server with two test accounts"]
fn dev_server_sharing() {
    tauri::async_runtime::block_on(async {
        let mut tag = [0u8; 6];
        nomailer_core::shell::Random::fill_bytes(&OsRandom, &mut tag);
        let tag: String = tag.iter().map(|b| format!("{b:02x}")).collect();
        let created = Arc::new(Mutex::new(Created::default()));
        // In a task of its own, so that a failed step still cleans up.
        let outcome = tauri::async_runtime::spawn(steps(tag.clone(), Arc::clone(&created))).await;
        let a = connect("NOMAILER_DEV_USER", "NOMAILER_DEV_PASSWORD", None).await;
        let done = std::mem::take(&mut *created.lock().unwrap());
        cleanup(&a, &tag, &done).await;
        match outcome {
            Ok(Ok(())) => {}
            Ok(Err(e)) => panic!("{e}"),
            Err(_) => panic!("a step failed; see the message above"),
        }
    });
}

async fn steps(tag: String, created: Arc<Mutex<Created>>) -> Result<(), String> {
    let tag = tag.as_str();
    let a = &mut connect("NOMAILER_DEV_USER", "NOMAILER_DEV_PASSWORD", None).await;
    let name = format!("nomailer-test-{tag}");
    let store_a = SqliteStore::open_in_memory().unwrap();
    let acc_a = add_account(&store_a, "NOMAILER_DEV_USER");
    sync_account(a, &store_a, acc_a).await.unwrap();
    queue::sync_identities(a, &store_a, acc_a).await.unwrap();
    let me_a = store_a.identities(acc_a).unwrap()[0].email.clone();

    // The first account creates a tagged folder and calendar.
    queue::create_mailbox(&store_a, &SystemClock, acc_a, &name, None).unwrap();
    run_mail(a, &store_a, acc_a).await;
    sync_account(a, &store_a, acc_a).await.unwrap();
    let folder = store_a
        .mailboxes(acc_a)
        .unwrap()
        .into_iter()
        .find(|m| m.name == name)
        .ok_or("the tagged folder was not created")?;
    created.lock().unwrap().folder = Some(folder.remote_id.0.clone());
    let calendar_remote = a
        .create_collection(PimKind::Calendar, &name)
        .await
        .map_err(|e| format!("creating the calendar: {e:?}"))?;
    created.lock().unwrap().calendar = Some(calendar_remote.0.clone());
    nomailer_core::pim::sync::sync_calendars_and_contacts(a, &store_a, acc_a)
        .await
        .unwrap();
    let calendar = store_a
        .collections(acc_a, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.remote_id == calendar_remote)
        .ok_or("the tagged calendar was not synced")?;
    if !calendar.may_share {
        return Err("the server does not let the owner share the calendar".into());
    }

    // The second account is found in the directory by its address.
    let user_b = var("NOMAILER_DEV_USER2");
    let found = share::search_principals(a, &store_a, acc_a, &user_b)
        .await
        .map_err(|e| format!("directory search: {e:?}"))?;
    let b_principal = found
        .iter()
        .find(|p| {
            p.email
                .as_deref()
                .is_some_and(|e| e.eq_ignore_ascii_case(&user_b))
        })
        .ok_or("the second account was not found in the directory")?
        .id
        .clone();

    // A message in the folder, then both shares through the queue.
    let account_id = a.client().session().account_id.clone();
    call(
        a,
        &[],
        "Email/set",
        json!({ "accountId": account_id, "create": { "m": {
            "mailboxIds": { &folder.remote_id.0: true },
            "subject": format!("nomailer test {tag} shared"),
            "from": [{ "email": me_a }],
            "bodyValues": { "1": { "value": "Synthetic message." } },
            "textBody": [{ "partId": "1", "type": "text/plain" }],
        } } }),
    )
    .await;
    // Editor plus `maySubmit`, which lets the second account send on the
    // first one's behalf (see "Sending as and on behalf").
    let mut editor = share::preset_rights(ShareTarget::Mailbox, SharePreset::Editor);
    editor.insert(share::mailbox::SUBMIT.to_owned());
    share::share_mailbox(
        &store_a,
        &SystemClock,
        folder.id,
        &b_principal,
        Some(&editor),
    )
    .map_err(|e| e.to_string())?;
    let cal_editor = share::preset_rights(ShareTarget::Calendar, SharePreset::Editor);
    share::share_collection(
        &store_a,
        &SystemClock,
        calendar.id,
        &b_principal,
        Some(&cal_editor),
    )
    .map_err(|e| e.to_string())?;
    run_mail(a, &store_a, acc_a).await;
    run_pim(a, &store_a, acc_a).await;
    sync_account(a, &store_a, acc_a).await.unwrap();
    share::refresh_sharing(a, &store_a, acc_a).await.unwrap();
    let rows = share::share_rows(
        ShareTarget::Mailbox,
        &store_a
            .mailbox(folder.id)
            .unwrap()
            .unwrap()
            .access
            .and_then(|x| x.share_with)
            .unwrap_or_default(),
        &store_a.principals(acc_a).unwrap(),
        &Default::default(),
    );
    println!(
        "folder share as read back: {:?}",
        rows.iter().map(|r| r.preset).collect::<Vec<_>>()
    );
    if rows.len() != 1 || rows[0].rights != editor {
        return Err("the folder share was not read back as granted".into());
    }

    // The second account finds the linked account.
    let store_b = SqliteStore::open_in_memory().unwrap();
    let acc_b = add_account(&store_b, "NOMAILER_DEV_USER2");
    let mut b = connect("NOMAILER_DEV_USER2", "NOMAILER_DEV_PASSWORD2", None).await;
    sync_account(&mut b, &store_b, acc_b).await.unwrap();
    queue::sync_identities(&mut b, &store_b, acc_b)
        .await
        .unwrap();
    let added = share::refresh_sharing(&mut b, &store_b, acc_b)
        .await
        .unwrap();
    let linked_id = *added.first().ok_or("no linked account was added")?;
    let linked = store_b.account(linked_id).unwrap().unwrap();
    if !linked
        .owner_email
        .as_deref()
        .is_some_and(|e| e.eq_ignore_ascii_case(&me_a))
    {
        return Err("the linked account does not name its owner's address".into());
    }
    let remote = linked.remote_account.clone().unwrap();
    let mut lb = connect(
        "NOMAILER_DEV_USER2",
        "NOMAILER_DEV_PASSWORD2",
        Some(&remote),
    )
    .await;
    sync_account(&mut lb, &store_b, linked_id).await.unwrap();
    let shared_folder = store_b
        .mailboxes(linked_id)
        .unwrap()
        .into_iter()
        .find(|m| m.name == name)
        .ok_or("the shared folder is not in the linked account")?;
    if !shared_folder
        .access
        .clone()
        .unwrap_or_default()
        .rights
        .is_superset(&editor)
    {
        return Err("the shared folder's rights are not the ones granted".into());
    }
    let list = store_b
        .emails_in_mailbox(shared_folder.id, Default::default(), 0, 10)
        .unwrap();
    let message = list.first().ok_or("the tagged message is not listed")?;
    // Marked read and flagged by the second account through the queue.
    queue::set_keyword(&store_b, &SystemClock, message.id, Keyword::SEEN, true).unwrap();
    queue::set_keyword(&store_b, &SystemClock, message.id, Keyword::FLAGGED, true).unwrap();
    run_mail(&mut lb, &store_b, linked_id).await;
    let remote_email = store_b
        .email_locator(message.id)
        .unwrap()
        .unwrap()
        .remote_id;
    let got = call(
        a,
        &[],
        "Email/get",
        json!({ "accountId": account_id, "ids": [remote_email.0], "properties": ["keywords"] }),
    )
    .await;
    let keywords = &got["list"][0]["keywords"];
    if keywords.get("$seen") != Some(&json!(true)) || keywords.get("$flagged") != Some(&json!(true))
    {
        return Err("the owner does not see the second account's changes".into());
    }

    // An event in the shared calendar, written by the second account.
    nomailer_core::pim::sync::sync_calendars_and_contacts(&mut lb, &store_b, linked_id)
        .await
        .unwrap();
    let shared_cal = store_b
        .collections(linked_id, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.name == name)
        .ok_or("the shared calendar is not in the linked account")?;
    if !shared_cal.may_write {
        return Err("the shared calendar is not writable".into());
    }
    ops::create_object(
        &store_b,
        &OsRandom,
        &SystemClock,
        linked_id,
        PimKind::Calendar,
        &[shared_cal.id],
        map(json!({
            "title": format!("nomailer test {tag} delegated"),
            "start": "2027-03-08T09:30:00", "timeZone": "UTC", "duration": "PT30M",
        })),
    )
    .map_err(|e| e.to_string())?;
    run_pim(&mut lb, &store_b, linked_id).await;
    let events = call(
        a,
        &["urn:ietf:params:jmap:calendars"],
        "CalendarEvent/query",
        json!({ "accountId": account_id, "filter": { "inCalendar": calendar_remote.0 } }),
    )
    .await;
    if events["ids"].as_array().map_or(0, Vec::len) != 1 {
        return Err("the owner does not see the delegate's event".into());
    }

    // A message written from the shared mailbox goes out on behalf of its
    // owner, through the second account, to the owner's own address.
    let draft = queue::create_draft(&store_b, &OsRandom, &SystemClock, linked_id).unwrap();
    let stored = store_b.draft(draft).unwrap().unwrap();
    if stored.account != acc_b || stored.content.on_behalf_of.is_none() {
        return Err("the draft is not on the second account on behalf of the owner".into());
    }
    // `NOMAILER_DEV_SKIP_SEND` leaves the send out, for runs that must send
    // no mail (a rate-limited test server).
    if std::env::var_os("NOMAILER_DEV_SKIP_SEND").is_some() {
        println!("send on behalf: skipped (NOMAILER_DEV_SKIP_SEND)");
    } else {
        let content = DraftContent {
            // To the delegate's own address: mail between the two test
            // accounts was not delivered by the pre-production server
            // (2026-11-22), mail to oneself is.
            to: vec![EmailAddress {
                name: None,
                email: user_b.clone(),
            }],
            subject: format!("nomailer test {tag} on behalf"),
            body_html: "<p>Synthetic message.</p>".into(),
            ..stored.content.clone()
        };
        queue::send_draft(&store_b, &SystemClock, draft, content).unwrap();
        let report = queue::run_due(&mut b, &store_b, &SystemClock, acc_b)
            .await
            .unwrap();
        println!("send on behalf: queue report {report:?}");
        let b_account = b.client().session().account_id.clone();
        let mine = call(
            &b,
            &[],
            "Email/query",
            json!({ "accountId": b_account, "filter": { "subject": format!("{tag} on behalf") } }),
        )
        .await;
        println!(
            "send on behalf: copies in the delegate's account: {}",
            mine["ids"].as_array().map_or(0, Vec::len)
        );
        if report.failed + report.rolled_back > 0 {
            return Err(format!(
                "the server refused sending on behalf ({report:?}); this is not verified"
            ));
        } else {
            let mut seen = None;
            for _ in 0..40 {
                let got = call(
                &b,
                &[],
                "Email/query",
                json!({ "accountId": b_account,
                        "filter": { "subject": format!("{tag} on behalf"), "inMailbox": inbox_of(&store_b, acc_b) } }),
            )
            .await;
                if let Some(id) = got["ids"].as_array().and_then(|i| i.first()).cloned() {
                    seen = Some(id);
                    break;
                }
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            let id = seen.ok_or("the message sent on behalf did not arrive")?;
            let got = call(
            &b,
            &[],
            "Email/get",
            json!({ "accountId": b_account, "ids": [id], "properties": ["from", "sender", "mailboxIds"] }),
        )
        .await;
            let inbox = inbox_of(&store_b, acc_b);
            let folders: Vec<String> = got["list"][0]["mailboxIds"]
                .as_object()
                .map(|m| {
                    m.keys()
                        .map(|k| {
                            if *k == inbox {
                                "inbox".to_owned()
                            } else {
                                "other".to_owned()
                            }
                        })
                        .collect()
                })
                .unwrap_or_default();
            println!("send on behalf: arrived in {folders:?}");
            let from = got["list"][0]["from"][0]["email"]
                .as_str()
                .unwrap_or_default();
            let sender = got["list"][0]["sender"][0]["email"]
                .as_str()
                .unwrap_or_default();
            if !from.eq_ignore_ascii_case(&me_a) || !sender.eq_ignore_ascii_case(&user_b) {
                return Err("the message is not From the owner with the delegate as Sender".into());
            }
            println!("send on behalf: delivered with From the owner and Sender the delegate");
        }
    }

    // The owner stops sharing; the linked account goes away.
    share::share_mailbox(&store_a, &SystemClock, folder.id, &b_principal, None)
        .map_err(|e| e.to_string())?;
    share::share_collection(&store_a, &SystemClock, calendar.id, &b_principal, None)
        .map_err(|e| e.to_string())?;
    run_mail(a, &store_a, acc_a).await;
    run_pim(a, &store_a, acc_a).await;
    let mut b = connect("NOMAILER_DEV_USER2", "NOMAILER_DEV_PASSWORD2", None).await;
    sync_account(&mut b, &store_b, acc_b).await.unwrap();
    // A linked account is removed only after two refreshes without it.
    for _ in 0..2 {
        share::refresh_sharing(&mut b, &store_b, acc_b)
            .await
            .unwrap();
    }
    if store_b.account(linked_id).unwrap().is_some() {
        return Err("the linked account stayed after the owner stopped sharing".into());
    }
    // The delegate's own tagged copies (Sent) are removed.
    delete_tagged(&b, tag).await;
    Ok(())
}

fn inbox_of(store: &SqliteStore, account: AccountId) -> String {
    store
        .mailboxes(account)
        .unwrap()
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
        .unwrap()
        .remote_id
        .0
}

/// Deletes every message of the account whose subject has the tag.
async fn delete_tagged(backend: &Backend, tag: &str) {
    let account = backend.client().session().account_id.clone();
    let found = call(
        backend,
        &[],
        "Email/query",
        json!({ "accountId": account, "filter": { "subject": tag } }),
    )
    .await;
    let ids: Vec<RemoteEmailId> = found["ids"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(|s| RemoteEmailId(s.into())))
        .collect();
    if !ids.is_empty() {
        let ids: Vec<&str> = ids.iter().map(|i| i.0.as_str()).collect();
        call(
            backend,
            &[],
            "Email/set",
            json!({ "accountId": account, "destroy": ids }),
        )
        .await;
    }
}

async fn cleanup(a: &Backend, tag: &str, created: &Created) {
    let account = a.client().session().account_id.clone();
    if let Some(calendar) = &created.calendar {
        call(
            a,
            &["urn:ietf:params:jmap:calendars"],
            "Calendar/set",
            json!({ "accountId": account, "destroy": [calendar], "onDestroyRemoveEvents": true }),
        )
        .await;
    }
    if let Some(folder) = &created.folder {
        call(
            a,
            &[],
            "Mailbox/set",
            json!({ "accountId": account, "destroy": [folder], "onDestroyRemoveEmails": true }),
        )
        .await;
    }
    delete_tagged(a, tag).await;
    let b = connect("NOMAILER_DEV_USER2", "NOMAILER_DEV_PASSWORD2", None).await;
    delete_tagged(&b, tag).await;
}
