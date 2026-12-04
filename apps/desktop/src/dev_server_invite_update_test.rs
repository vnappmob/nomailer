//! Answering a meeting invitation and applying its update in a JMAP
//! account (card ux-85) end to end against a JMAP test server with two test
//! accounts. The first account organizes a tagged synthetic meeting with the
//! second as its only attendee and sends the invitation as iMIP through its
//! mail queue (nothing is written to its calendar); the server may place it
//! in the attendee's calendar on delivery. The second account is added to a
//! temporary database through the shell's own functions and the `.test`
//! Keychain service; it accepts the invitation as the reading pane does.
//! The organizer's update is imported into its Inbox with `Email/import`,
//! so that the server does not process it, as for an organizer on another
//! server; the second account applies it with Update calendar. After each
//! step the queue runs and the account syncs, and the test checks that no
//! write was refused, the copy on the server and the card. Before the fix,
//! the server refused the answer's patch, which removed `version`. Prints
//! booleans, counts and sequences only. Deletes the event, the tagged
//! messages of both accounts and the temporary account, also after a
//! failed step. Mail only between the two test accounts.
use std::sync::mpsc;
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::model::{AccountId, EmailId, ListSort};
use nomailer_core::pim::edit::{self, Choice, EventChanges};
use nomailer_core::pim::schedule::{self, AttendeeInput};
use nomailer_core::pim::{itip, ops as pim_ops};
use nomailer_core::queue;
use nomailer_core::shell::{Clock, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, Value, json};

use crate::config::{self, Settings};
use crate::dev_server_invitations_test::catching;
use crate::dev_server_send_test::{Env, setup, setup_as};
use crate::http::ReqwestHttp;
use crate::mail::{self, App};
use crate::platform::{OsRandom, SystemClock};
use crate::secrets::{CachedSecrets, Keychain};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

fn test_app(dir: &std::path::Path) -> App {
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

fn meeting(title: &str, organizer: &str, guest: &str) -> Map<String, Value> {
    let changes = EventChanges {
        title: title.into(),
        description: None,
        location: None,
        start: "2027-03-16T10:00:00".into(),
        end: "2027-03-16T11:00:00".into(),
        time_zone: Some("Europe/Berlin".into()),
        all_day: false,
        repeat: Choice::Keep,
        reminder_minutes: Choice::Keep,
        categories: None,
        show_as: None,
        private: None,
    };
    let mut body = schedule::with_attendees(
        &edit::new_event(&changes).unwrap(),
        &[AttendeeInput {
            email: guest.into(),
            name: Some("Guest".into()),
            kind: None,
        }],
        &AttendeeInput {
            email: organizer.into(),
            name: None,
            kind: None,
        },
    );
    let mut uid = [0u8; 8];
    nomailer_core::shell::Random::fill_bytes(&OsRandom, &mut uid);
    let uid: String = uid.iter().map(|b| format!("{b:02x}")).collect();
    body.insert(
        "uid".into(),
        json!(format!("nomailer-test-{uid}@example.test")),
    );
    body
}

/// Sends the organizer's messages for `before` → `after` from the first
/// account.
async fn send_imip(
    org: &mut Env,
    before: Option<&Map<String, Value>>,
    after: &Map<String, Value>,
) -> usize {
    let drafts = itip::queue_organizer(
        &org.store,
        &OsRandom,
        &SystemClock,
        org.account,
        before,
        Some(after),
    )
    .unwrap();
    let r = org.run().await;
    assert_eq!((r.failed, r.deferred), (0, 0), "a message was not sent");
    drafts.len()
}

/// Runs the guest's queues as the shell's runner does; returns
/// (done, failed, rolled back).
async fn run_queue(app: &App, id: AccountId) -> (usize, usize, usize) {
    let mut backend = mail::connect_account(app, id)
        .await
        .unwrap_or_else(|e| panic!("connect: {:?}", e.kind));
    let m = queue::run_due(&mut backend, &app.store, &SystemClock, id)
        .await
        .unwrap();
    let p = pim_ops::run_due(&mut backend, &app.store, &SystemClock, id)
        .await
        .unwrap();
    // A reply held for the calendar write (card ux-86) is queued now, as
    // the runner does after a run, and sent by the next mail run.
    crate::held_invitations::release(app);
    let r = queue::run_due(&mut backend, &app.store, &SystemClock, id)
        .await
        .unwrap();
    (
        m.done + p.done + r.done,
        m.failed + p.failed + r.failed,
        m.rolled_back + p.rolled_back + r.rolled_back,
    )
}

/// The organizer's copies of the guest's iMIP reply in its Inbox, after
/// waiting up to `seconds` for at least `want` of them.
async fn replies_received(org: &Env, title: &str, want: usize, seconds: u64) -> usize {
    let subject = itip::subject(
        &itip::Answer::Reply(nomailer_core::pim::event::ParticipationStatus::Accepted),
        title,
    );
    let mut found = 0;
    for _ in 0..seconds {
        found = org
            .copies_matching(&subject)
            .await
            .iter()
            .filter(|c| c.3.contains(&MailboxRole::Inbox))
            .count();
        if found >= want {
            break;
        }
        SystemClock.sleep(Duration::from_secs(1)).await;
    }
    found
}

fn inbox_message(app: &App, id: AccountId, needle: &str, prefix: &str) -> Option<EmailId> {
    let inbox = app
        .store
        .mailboxes(id)
        .ok()?
        .into_iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))?;
    app.store
        .emails_in_mailbox(inbox.id, ListSort::default(), 0, 200)
        .ok()?
        .into_iter()
        .find(|e| {
            e.subject
                .as_deref()
                .is_some_and(|s| s.starts_with(prefix) && s.contains(needle))
        })
        .map(|e| e.id)
}

/// Syncs until the message arrives, then opens it (downloads its body).
async fn receive(app: &App, id: AccountId, needle: &str, prefix: &str) -> EmailId {
    for _ in 0..45 {
        mail::sync(app, id).await.unwrap();
        if let Some(email) = inbox_message(app, id, needle, prefix) {
            mail::load_message(app, email, false).await.unwrap();
            return email;
        }
        SystemClock.sleep(Duration::from_secs(1)).await;
    }
    panic!("no message starting with {prefix:?} arrived");
}

/// The events with `uid` in the guest's calendars on the server:
/// (sequence, title, the guest's participation status).
async fn server_copies(inspect: &Env, uid: &str) -> Vec<(u64, String, String)> {
    let client = inspect.backend.client();
    let account = client.session().calendars_account_id.clone().unwrap();
    let results = client
        .call_using(
            &[nomailer_backend_jmap::client::CAP_CALENDARS],
            &[
                (
                    "CalendarEvent/query",
                    json!({ "accountId": account, "filter": { "uid": uid } }),
                ),
                (
                    "CalendarEvent/get",
                    json!({
                        "accountId": account,
                        "#ids": { "resultOf": "0", "name": "CalendarEvent/query", "path": "/ids" },
                    }),
                ),
            ],
        )
        .await
        .unwrap();
    let me = format!("mailto:{}", inspect.me.to_ascii_lowercase());
    let address = |p: &Value| {
        [&p["calendarAddress"], &p["sendTo"]["imip"]]
            .into_iter()
            .filter_map(Value::as_str)
            .any(|a| a.eq_ignore_ascii_case(&me))
    };
    results[1].as_ref().unwrap()["list"]
        .as_array()
        .cloned()
        .unwrap_or_default()
        .iter()
        .map(|e| {
            let status = e["participants"]
                .as_object()
                .into_iter()
                .flat_map(|p| p.values())
                .find(|p| address(p))
                .map(|p| {
                    p["participationStatus"]
                        .as_str()
                        .unwrap_or("needs-action")
                        .to_owned()
                })
                .unwrap_or_else(|| "not invited".into());
            (
                e["sequence"].as_u64().unwrap_or(0),
                e["title"].as_str().unwrap_or_default().to_owned(),
                status,
            )
        })
        .collect()
}

/// Puts the organizer's update into the guest's Inbox with `Email/import`,
/// as a message the server did not process on delivery (an organizer on
/// another server, as reported); returns the subject.
async fn import_update(
    org: &Env,
    inspect: &mut Env,
    before: &Map<String, Value>,
    after: &Map<String, Value>,
) -> String {
    use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
    let messages = itip::organizer_messages(
        Some(before),
        Some(after),
        SystemClock.now_unix_millis() / 1000,
    )
    .unwrap();
    assert_eq!(messages.len(), 1);
    let m = &messages[0];
    let raw = format!(
        "From: <{from}>\r\nTo: <{to}>\r\nSubject: {subject}\r\n\
         Message-ID: <nomailer-test-{tag}-update@example.test>\r\n\
         Date: Thu, 04 Dec 2026 10:00:00 +0000\r\nMIME-Version: 1.0\r\n\
         Content-Type: multipart/alternative; boundary=b\r\n\r\n\
         --b\r\nContent-Type: text/plain; charset=utf-8\r\n\r\nThe meeting was moved.\r\n\
         --b\r\nContent-Type: text/calendar; method={method}; charset=utf-8\r\n\r\n{ics}\r\n--b--\r\n",
        from = org.me,
        to = inspect.me,
        subject = m.subject,
        tag = org.tag,
        method = m.method,
        ics = m.ics,
    );
    let inbox = inspect
        .store
        .mailboxes(inspect.account)
        .unwrap()
        .into_iter()
        .find(|b| b.role == Some(MailboxRole::Inbox))
        .unwrap()
        .remote_id;
    let result = inspect
        .backend
        .import_emails(vec![ImportRequest {
            raw: raw.into_bytes(),
            mailbox: inbox,
            keywords: Vec::new(),
            received_at: None,
        }])
        .await
        .unwrap();
    assert!(matches!(result[..], [ImportResult::Created(_)]));
    m.subject.clone()
}

fn card(app: &App, email: EmailId) -> crate::calendar::InvitationDto {
    crate::calendar::invitation_of(app, email.0, "UTC")
        .unwrap()
        .unwrap()
}

async fn steps(
    app: &App,
    org: &mut Env,
    inspect: &mut Env,
    guest: &mut Option<AccountId>,
    uid: &mut String,
) {
    let (url, user, password) = (
        var("NOMAILER_DEV_URL"),
        var("NOMAILER_DEV_USER2"),
        var("NOMAILER_DEV_PASSWORD2"),
    );
    let id = mail::add_account(app, &url, &user, &password)
        .await
        .unwrap()
        .id;
    *guest = Some(id);
    mail::sync(app, id).await.unwrap();

    let tag = org.tag.clone();
    let title = format!("nomailer test {tag} meeting");
    let body = itip::next_sequence(None, &meeting(&title, &org.me, &inspect.me));
    *uid = body["uid"].as_str().unwrap().to_owned();

    // The invitation, delivered: the server may place it in the calendar.
    assert_eq!(send_imip(org, None, &body).await, 1);
    let invitation = receive(app, id, &tag, "Invitation").await;
    println!(
        "invitation: card={:?} copies on server={}",
        card(app, invitation).freshness,
        server_copies(inspect, uid).await.len()
    );
    // Placed in the calendar on delivery: the server may send the reply.
    let stored_before = card(app, invitation).freshness.is_some();
    let answered = crate::calendar::respond(app, invitation.0, "accepted").unwrap();
    let (done, failed, rolled_back) = run_queue(app, id).await;
    mail::sync(app, id).await.unwrap();
    let copies = server_copies(inspect, uid).await;
    println!(
        "accepted: reply queued={} queue done={done} failed={failed} rolled back={rolled_back} copies on server={} status={:?} card={:?}",
        answered.reply_queued,
        copies.len(),
        copies.iter().map(|c| c.2.as_str()).collect::<Vec<_>>(),
        card(app, invitation).freshness
    );
    assert_eq!((failed, rolled_back), (0, 0), "the answer was refused");
    assert_eq!(copies.len(), 1, "one copy on the server");
    assert_eq!(copies[0].2, "accepted", "the server holds the answer");
    // Card ux-86: a reply the app sends goes out after the write, once.
    let held = crate::held_invitations::count(app);
    let mailed =
        answered.reply_queued && !(stored_before && crate::mail::replies_by_server(app, id));
    let received = replies_received(org, &title, usize::from(mailed), 30).await;
    println!(
        "reply: mailed={mailed} held after the run={held} received by the organizer={received}"
    );
    assert_eq!(held, 0, "the reply is released after the write");
    assert!(received <= 1, "the reply is sent once");
    if mailed {
        assert_eq!(received, 1, "the reply reaches the organizer");
    }

    // The update: an hour later, with a new title and the next sequence,
    // in the Inbox without the server's processing.
    let mut moved = edit::shift(&body, 3600);
    moved.insert("title".into(), json!(format!("{title} moved")));
    let moved = itip::next_sequence(Some(&body), &moved);
    let subject = import_update(org, inspect, &body, &moved).await;
    let prefix = subject.split(':').next().unwrap_or_default().to_owned();
    let update = receive(app, id, &tag, &prefix).await;
    let shown = card(app, update);
    println!(
        "update received: card={:?} changes={:?}",
        shown.freshness, shown.changes
    );
    assert_eq!(shown.freshness, Some("newer"));
    let applied = crate::calendar::respond(app, update.0, "update").unwrap();
    let (done, failed, rolled_back) = run_queue(app, id).await;
    mail::sync(app, id).await.unwrap();
    let copies = server_copies(inspect, uid).await;
    let moved_title = copies.iter().any(|c| c.1.ends_with(" moved"));
    let shown = card(app, update);
    println!(
        "update: reply queued={} queue done={done} failed={failed} rolled back={rolled_back} copies on server={} sequences={:?} title moved={moved_title} status={:?} card={:?}",
        applied.reply_queued,
        copies.len(),
        copies.iter().map(|c| c.0).collect::<Vec<_>>(),
        copies.iter().map(|c| c.2.as_str()).collect::<Vec<_>>(),
        shown.freshness
    );
    assert!(!applied.reply_queued);
    assert_eq!((failed, rolled_back), (0, 0), "the update was refused");
    assert_eq!(copies.len(), 1, "one copy on the server");
    assert!(moved_title, "the server holds the update");
    assert_eq!(copies[0].0, 1, "the server holds the update's sequence");
    assert_eq!(copies[0].2, "accepted", "the answer is kept");
    assert_eq!(shown.freshness, Some("same"), "the card shows it applied");
}

#[test]
#[ignore = "needs a JMAP test server with two test accounts"]
fn dev_server_invite_update() {
    tauri::async_runtime::block_on(async {
        let mut org = setup(SqliteStore::open_in_memory().unwrap()).await;
        let mut inspect = setup_as(
            SqliteStore::open_in_memory().unwrap(),
            "NOMAILER_DEV_USER2",
            "NOMAILER_DEV_PASSWORD2",
        )
        .await;
        inspect.tag = org.tag.clone();
        let dir = std::env::temp_dir().join(format!("nomailer-ux85-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let app = test_app(&dir);
        let mut guest = None;
        let mut uid = String::new();
        let outcome = catching(steps(&app, &mut org, &mut inspect, &mut guest, &mut uid)).await;

        // Clean up whatever happened.
        let mut events = 0;
        if !uid.is_empty() {
            use nomailer_core::backend::pim::{PimBackend, PimKind};
            for _ in 0..3 {
                match inspect.backend.find_object(PimKind::Calendar, &uid).await {
                    Ok(Some(remote)) => {
                        let _ = inspect
                            .backend
                            .destroy_object(PimKind::Calendar, &remote, false)
                            .await;
                    }
                    _ => break,
                }
            }
            events = server_copies(&inspect, &uid).await.len();
        }
        org.cleanup().await;
        inspect.cleanup().await;
        if let Some(id) = guest {
            let _ = mail::remove_account(&app, id).await;
        }
        drop(app);
        let _ = std::fs::remove_dir_all(&dir);
        let mail_left = org.copies_matching(&org.tag).await.len()
            + inspect.copies_matching(&org.tag).await.len();
        println!("left after clean-up: events={events} messages={mail_left}");
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
}
