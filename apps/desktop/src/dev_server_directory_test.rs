//! The organization's directory, room booking, Show as and Private end to
//! end against a JMAP test server (card p4-21), through the shell's real
//! HTTP client, the core's queue and a SQLite store. Ignored by default;
//! needs the variables of `dev_server_test`, and optionally
//! `NOMAILER_DEV_USER2` (the second test account, searched by address) and
//! `NOMAILER_DEV_ROOM` (a room address to book).
//!
//! Sends no mail: the booking is written with `sendSchedulingMessages:
//! false`, so the room is not told. Prints counts, kinds and booleans only.
//! The tagged event is deleted at the end, also when a step fails.

use nomailer_core::backend::pim::{Availability, PimBackend, PimKind};
use nomailer_core::directory::{self, DirectoryState};
use nomailer_core::pim::edit::{self, Choice, EventChanges};
use nomailer_core::pim::event::{self, ShowAs};
use nomailer_core::pim::schedule::{self, AttendeeInput};
use nomailer_core::pim::{self, PimStore, ops, sync};
use nomailer_core::share::{self, PrincipalKind};
use nomailer_core::shell::{Clock, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::dev_server_send_test::{Env, setup};
use crate::platform::{OsRandom, SystemClock};

/// 2027-03-12T00:00:00Z.
const DAY: i64 = 1_804_809_600;

fn optional(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.trim().is_empty())
}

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

async fn steps(env: &mut Env, uids: &mut Vec<String>) {
    // The directory, listed and stored.
    let state = directory::refresh(
        &mut env.backend,
        &env.store,
        env.account,
        SystemClock.now_unix_millis(),
        true,
    )
    .await
    .unwrap();
    println!(
        "directory: {}",
        state.map_or("none", DirectoryState::as_str)
    );
    assert_eq!(
        state,
        Some(DirectoryState::Listed),
        "the directory is listed"
    );
    let listed = env.store.directory(env.account).unwrap();
    let count = |k: PrincipalKind| listed.iter().filter(|p| p.kind == k).count();
    println!(
        "listed: {} (individual {}, group {}, location {}, resource {})",
        listed.len(),
        count(PrincipalKind::Individual),
        count(PrincipalKind::Group),
        count(PrincipalKind::Location),
        count(PrincipalKind::Resource)
    );
    assert!(!listed.is_empty());
    // Within 12 hours a sync does not read it again.
    let again = directory::refresh(
        &mut env.backend,
        &env.store,
        env.account,
        SystemClock.now_unix_millis(),
        false,
    )
    .await
    .unwrap();
    assert_eq!(again, None);

    // The second test account: found by a directory search, and offered by
    // autocomplete from the store.
    if let Some(user2) = optional("NOMAILER_DEV_USER2") {
        let found = share::search_principals(&mut env.backend, &env.store, env.account, &user2)
            .await
            .unwrap();
        let hit = found.iter().any(|p| {
            p.email
                .as_deref()
                .is_some_and(|e| e.eq_ignore_ascii_case(&user2))
        });
        println!("second account found by search: {hit}");
        assert!(hit);
        let local = user2.split('@').next().unwrap_or_default();
        let offered = pim::suggest_recipients(&env.store, env.account, local, &[], 20)
            .unwrap()
            .into_iter()
            .any(|s| {
                s.kind == pim::SuggestionKind::Directory && s.email.eq_ignore_ascii_case(&user2)
            });
        println!("second account offered by autocomplete: {offered}");
        assert!(offered);
    } else {
        println!("second account: skipped (NOMAILER_DEV_USER2 not set)");
    }

    // The room: what the server says it is, then a tagged booking.
    let Some(room) = optional("NOMAILER_DEV_ROOM") else {
        println!("room: skipped (NOMAILER_DEV_ROOM not set)");
        return;
    };
    let principal = listed.iter().find(|p| {
        p.email
            .as_deref()
            .is_some_and(|e| e.eq_ignore_ascii_case(&room))
    });
    println!(
        "room principal: {}",
        principal.map_or("not listed", |p| p.kind.as_str())
    );
    let kind = principal
        .filter(|p| directory::is_bookable(p.kind))
        .map_or("location", |p| p.kind.as_str());
    assert!(
        sync::sync_kind(&mut env.backend, &env.store, env.account, PimKind::Calendar)
            .await
            .unwrap()
            .supported
    );
    let calendar = env
        .store
        .collections(env.account, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.is_default && c.may_write)
        .unwrap()
        .id;
    let changes = EventChanges {
        title: format!("nomailer test {} room", env.tag),
        description: None,
        location: None,
        start: "2027-03-12T10:00:00".into(),
        end: "2027-03-12T11:00:00".into(),
        time_zone: Some("Europe/Berlin".into()),
        all_day: false,
        repeat: Choice::Keep,
        reminder_minutes: Choice::Keep,
        categories: None,
        show_as: Some(ShowAs::Tentative),
        private: Some(true),
    };
    let body = schedule::with_attendees(
        &edit::new_event(&changes).unwrap(),
        &[AttendeeInput {
            email: room.clone(),
            name: Some("Room".into()),
            kind: Some(kind.into()),
        }],
        &AttendeeInput {
            email: env.me.clone(),
            name: None,
            kind: None,
        },
    );
    // Not notified: no scheduling message, so no mail.
    let id = ops::create_object_notify(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Calendar,
        &[calendar],
        body,
        false,
    )
    .unwrap();
    let uid = env.store.object(id).unwrap().unwrap().uid;
    uids.push(uid.clone());
    run_pim(env).await;

    // Read back from the server through a sync into a fresh store.
    let fresh = SqliteStore::open_in_memory().unwrap();
    let other = fresh
        .create_account(&nomailer_core::model::NewAccount {
            name: "check".into(),
            session_url: "https://example.test".into(),
            username: env.me.clone(),
        })
        .unwrap();
    sync::sync_kind(&mut env.backend, &fresh, other, PimKind::Calendar)
        .await
        .unwrap();
    let remote = fresh
        .objects_by_uid(other, PimKind::Calendar, std::slice::from_ref(&uid))
        .unwrap();
    let body = remote
        .first()
        .expect("the booking reached the server")
        .effective();
    let view = event::view(&body);
    let booked = schedule::attendees(&body)
        .into_iter()
        .find(|p| {
            p.email
                .as_deref()
                .is_some_and(|e| e.eq_ignore_ascii_case(&room))
        })
        .expect("the room is a participant");
    println!(
        "room participant kind: {}, status: {}",
        booked.kind.as_deref().unwrap_or("none"),
        booked.status.as_str()
    );
    assert_eq!(booked.kind.as_deref(), Some(kind));
    let fields = edit::fields(&body);
    println!(
        "show as: {}, private: {}",
        fields.show_as.as_str(),
        fields.private
    );
    assert_eq!(fields.show_as, ShowAs::Tentative);
    assert!(fields.private && view.is_private());

    // The room's free/busy, asked by id after the directory lookup.
    let found = env
        .backend
        .availability(
            std::slice::from_ref(&room),
            std::slice::from_ref(&env.me),
            DAY,
            DAY + 86_400,
        )
        .await
        .unwrap();
    match &found[0] {
        Availability::Busy(periods) => println!("room free/busy: {} busy periods", periods.len()),
        Availability::NotAvailable => println!("room free/busy: not available"),
    }
    assert!(matches!(found[0], Availability::Busy(_)));

    // Show as Free, not private, through the queue; then delete.
    let mut back = changes.clone();
    back.show_as = Some(ShowAs::Free);
    back.private = Some(false);
    let series = env.store.object(id).unwrap().unwrap().effective();
    let edited = edit::apply_to_series(&series, &back).unwrap();
    ops::edit_object_notify(&env.store, &SystemClock, id, edited, false).unwrap();
    run_pim(env).await;
    let raw = env
        .backend
        .find_object(PimKind::Calendar, &uid)
        .await
        .unwrap()
        .expect("still on the server");
    let account = env.backend.client().session().account_id.clone();
    let got = env
        .backend
        .client()
        .call_using(
            &[nomailer_backend_jmap::client::CAP_CALENDARS],
            &[(
                "CalendarEvent/get",
                json!({ "accountId": account, "ids": [raw.0],
                        "properties": ["freeBusyStatus", "status", "privacy"] }),
            )],
        )
        .await
        .unwrap();
    let e = &got[0].as_ref().unwrap()["list"][0];
    println!(
        "after edit: freeBusyStatus {}, status {}, privacy {}",
        e["freeBusyStatus"], e["status"], e["privacy"]
    );
    assert_eq!(e["freeBusyStatus"], "free");
    assert!(e["privacy"].is_null() || e["privacy"] == "public");
    ops::delete_object_notify(&env.store, &SystemClock, id, false).unwrap();
    run_pim(env).await;
    assert!(
        env.backend
            .find_object(PimKind::Calendar, &uid)
            .await
            .unwrap()
            .is_none()
    );
    uids.clear();
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_directory() {
    tauri::async_runtime::block_on(async {
        let mut env = setup(SqliteStore::open_in_memory().unwrap()).await;
        let mut uids = Vec::new();
        let outcome = catching(steps(&mut env, &mut uids)).await;
        for uid in &uids {
            if let Ok(Some(remote)) = env.backend.find_object(PimKind::Calendar, uid).await {
                let _ = env
                    .backend
                    .destroy_object(PimKind::Calendar, &remote, false)
                    .await;
            }
        }
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
}

/// Runs a future and catches a panic in it, so the clean-up still runs.
async fn catching<F: std::future::Future<Output = ()>>(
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
