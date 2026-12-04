//! Meeting invitations, replies, proposals and free/busy end to end against
//! a JMAP test server (P3, card p4-03), through the shell's real HTTP
//! client, the core's queues and a SQLite store. Ignored by default; needs
//! the same variables as `dev_server_test`.
//!
//! The attendee is a sub-address (`+inv`) of the test account, so every
//! message stays in the test domain and arrives in the test account's own
//! Inbox. The test creates one tagged meeting and sends its invitation,
//! moves it and sends the update, looks up free/busy, answers the received
//! invitation with a REPLY and a COUNTER through the mail queue, cancels
//! the meeting, and checks the `METHOD` of every message that arrives.
//! Everything is deleted at the end, also when a step fails.

use std::time::Duration;

use nomailer_core::backend::mail::{MailBackend, RemoteEmailId};
use nomailer_core::backend::pim::{Availability, BusyStatus, PimBackend, PimKind};
use nomailer_core::pim::edit::{self, Choice, EventChanges};
use nomailer_core::pim::event::ParticipationStatus;
use nomailer_core::pim::schedule::{self, AttendeeInput};
use nomailer_core::pim::{PimStore, invite, itip, ops, sync};
use nomailer_core::shell::Clock;
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Value, json};

use crate::dev_server_send_test::{Env, setup};
use crate::platform::{OsRandom, SystemClock};

/// 2027-03-12T00:00:00Z.
const DAY: i64 = 1_804_809_600;

async fn run_pim(env: &mut Env) {
    let report = ops::run_due(&mut env.backend, &env.store, &SystemClock, env.account)
        .await
        .unwrap();
    assert_eq!(
        (report.failed, report.deferred),
        (0, 0),
        "a calendar write failed"
    );
}

/// The server's messages with this run's tag: (id, subject).
async fn messages(env: &Env) -> Vec<(String, String)> {
    let account = env.backend.client().session().account_id.clone();
    let results = env
        .backend
        .client()
        .call(&[
            (
                "Email/query",
                json!({ "accountId": account, "filter": { "subject": env.tag } }),
            ),
            (
                "Email/get",
                json!({
                    "accountId": account,
                    "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
                    "properties": ["subject", "keywords"],
                }),
            ),
        ])
        .await
        .unwrap();
    results[1].as_ref().unwrap()["list"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|e| e["keywords"].get("$draft").is_none())
        .map(|e| {
            (
                e["id"].as_str().unwrap().to_owned(),
                e["subject"].as_str().unwrap_or_default().to_owned(),
            )
        })
        .collect()
}

/// Waits for a delivered message whose subject starts with `prefix`, and
/// returns its raw form.
async fn arrived(env: &mut Env, prefix: &str) -> Vec<u8> {
    for _ in 0..40 {
        let found = messages(env)
            .await
            .into_iter()
            .find(|(_, s)| s.starts_with(prefix));
        if let Some((id, _)) = found {
            return env.backend.fetch_raw(&RemoteEmailId(id)).await.unwrap();
        }
        SystemClock.sleep(Duration::from_secs(1)).await;
    }
    panic!("no message starting with {prefix:?} arrived");
}

/// The `METHOD` of the first calendar part (a REPLY has no start, so it is
/// not read as an invitation).
pub(crate) fn method(raw: &[u8]) -> String {
    invite::calendar_parts(raw)
        .iter()
        .find_map(|p| {
            String::from_utf8_lossy(p)
                .lines()
                .find_map(|l| l.trim().strip_prefix("METHOD:").map(str::to_owned))
        })
        .unwrap_or_default()
}

fn header_has(raw: &[u8], needle: &str) -> bool {
    String::from_utf8_lossy(raw)
        .to_ascii_lowercase()
        .contains(&needle.to_ascii_lowercase())
}

async fn steps(env: &mut Env, uids: &mut Vec<String>) {
    let tag = env.tag.clone();
    let (local, domain) = env.me.split_once('@').unwrap();
    let invitee = format!("{local}+inv@{domain}");
    assert!(
        sync::sync_kind(&mut env.backend, &env.store, env.account, PimKind::Calendar)
            .await
            .unwrap()
            .supported
    );
    assert!(
        env.backend
            .pim_capabilities(PimKind::Calendar)
            .unwrap()
            .server_scheduling
    );
    let calendar = env
        .store
        .collections(env.account, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.is_default && c.may_write)
        .unwrap()
        .id;

    // Invitation: the organizer saves the meeting with Send.
    let changes = EventChanges {
        title: format!("nomailer test {tag} meeting"),
        description: None,
        location: None,
        start: "2027-03-12T10:00:00".into(),
        end: "2027-03-12T11:00:00".into(),
        time_zone: Some("Europe/Berlin".into()),
        all_day: false,
        repeat: Choice::Keep,
        reminder_minutes: Choice::Keep,
        categories: None,
        show_as: None,
        private: None,
    };
    let body = schedule::with_attendees(
        &edit::new_event(&changes).unwrap(),
        &[AttendeeInput {
            email: invitee.clone(),
            name: Some("Invitee".into()),
            kind: None,
        }],
        &AttendeeInput {
            email: env.me.clone(),
            name: None,
            kind: None,
        },
    );
    assert!(schedule::is_organizer(&body, std::slice::from_ref(&env.me)));
    let id = ops::create_object_notify(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Calendar,
        &[calendar],
        body,
        true,
    )
    .unwrap();
    uids.push(env.store.object(id).unwrap().unwrap().uid);
    run_pim(env).await;
    let raw = arrived(env, "Invitation").await;
    assert_eq!(method(&raw), "REQUEST");

    // Update: moved by an hour, sent.
    let moved = edit::shift(&env.store.object(id).unwrap().unwrap().effective(), 3600);
    ops::edit_object_notify(&env.store, &SystemClock, id, moved, true).unwrap();
    run_pim(env).await;
    let update = arrived(env, "Updated invitation").await;
    assert_eq!(method(&update), "REQUEST");

    // Free/busy: the user's own time from the server; the attendee is not
    // available (directory queries are disabled on the reference server).
    let found = env
        .backend
        .availability(
            &[env.me.clone(), invitee.clone()],
            std::slice::from_ref(&env.me),
            DAY,
            DAY + 86_400,
        )
        .await
        .unwrap();
    match &found[0] {
        Availability::Busy(list) => assert!(
            list.iter().any(|p| p.start == DAY + 10 * 3600
                && p.end == DAY + 11 * 3600
                && p.status == BusyStatus::Confirmed),
            "{list:?}"
        ),
        Availability::NotAvailable => panic!("own free/busy not available"),
    }
    assert_eq!(found[1], Availability::NotAvailable);

    // Reply and proposal from the attendee's side, through the mail queue.
    let invitation = invite::find(&update).unwrap();
    let me_attendee = itip::Attendee {
        email: invitee.clone(),
        name: Some("Invitee".into()),
    };
    itip::queue(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        &invitation.body,
        &me_attendee,
        &itip::Answer::Reply(ParticipationStatus::Accepted),
    )
    .unwrap();
    assert_eq!(env.run().await.done, 1);
    let reply = arrived(env, "Accepted:").await;
    assert_eq!(method(&reply), "REPLY");
    assert!(header_has(&reply, "method=REPLY"));
    let start = DAY + 14 * 3600;
    itip::queue(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        &invitation.body,
        &me_attendee,
        &itip::Answer::Counter {
            start,
            end: start + 1800,
        },
    )
    .unwrap();
    assert_eq!(env.run().await.done, 1);
    let counter = arrived(env, "New time proposed:").await;
    assert_eq!(method(&counter), "COUNTER");
    assert!(header_has(&counter, "DTSTART:20270312T140000Z"));

    // What the server did with the REPLY it received is recorded, not
    // asserted (unverified for replies from other servers).
    sync::sync_kind(&mut env.backend, &env.store, env.account, PimKind::Calendar)
        .await
        .unwrap();
    let after = env.store.object(id).unwrap().unwrap().effective();
    let status: Vec<Value> = after["participants"]
        .as_object()
        .unwrap()
        .values()
        .map(|p| p["participationStatus"].clone())
        .collect();
    println!("participant statuses after the reply: {status:?}");

    // Cancellation: the organizer deletes the meeting with Send.
    ops::delete_object_notify(&env.store, &SystemClock, id, true).unwrap();
    run_pim(env).await;
    let cancel = arrived(env, "Cancelled").await;
    assert_eq!(method(&cancel), "CANCEL");
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_invitations() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        env.cleanup().await;
        let mut uids = Vec::new();
        let outcome = catching(steps(&mut env, &mut uids)).await;
        // Clean up whatever happened: the events, then the messages.
        for uid in &uids {
            if let Ok(Some(remote)) = env.backend.find_object(PimKind::Calendar, uid).await {
                let _ = env
                    .backend
                    .destroy_object(PimKind::Calendar, &remote, false)
                    .await;
            }
        }
        let ids: Vec<String> = messages(&env).await.into_iter().map(|m| m.0).collect();
        let account = env.backend.client().session().account_id.clone();
        let _ = env
            .backend
            .client()
            .call(&[("Email/set", json!({ "accountId": account, "destroy": ids }))])
            .await;
        env.cleanup().await;
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
}

/// Runs a future and catches a panic in it, so the clean-up still runs.
pub(crate) async fn catching<F: std::future::Future<Output = ()>>(
    f: F,
) -> Result<(), Box<dyn std::any::Any + Send>> {
    let mut f = std::pin::pin!(f);
    std::future::poll_fn(|cx| {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f.as_mut().poll(cx))) {
            Ok(std::task::Poll::Ready(())) => std::task::Poll::Ready(Ok(())),
            Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    })
    .await
}
