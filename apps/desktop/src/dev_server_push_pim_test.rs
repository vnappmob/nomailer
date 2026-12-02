//! Push for calendars and contacts end to end against a JMAP test server
//! (card p4-10): the shell's push loop holds a stream that asks for the
//! calendar and contact types, another connection creates a tagged event
//! and a tagged contact card directly over JMAP, and each reaches the
//! receiving store through a sync of that kind alone, started by the
//! server's state change. Ignored by default; needs the same variables as
//! `dev_server_test`. Prints timings only. Both objects are deleted at the
//! end, also when a step fails.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use nomailer_core::backend::pim::PimKind;
use nomailer_core::pim::{PimStore, sync::sync_kind};
use nomailer_core::push::SyncKinds;
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Value, json};

use tauri::async_runtime::block_on;

use crate::dev_server_send_test::{Env, setup};
use crate::http::ReqwestHttp;
use crate::push::{self, Host, OpenError, Stream};
use crate::side_steps::Steps as SideSteps;

const CALENDARS: &str = "urn:ietf:params:jmap:calendars";
const CONTACTS: &str = "urn:ietf:params:jmap:contacts";
const VACATION: &str = "urn:ietf:params:jmap:vacationresponse";

/// The receiving side: its own store, synced only by the push loop, the
/// way the app's host does it.
struct TestHost {
    env: Mutex<Env>,
    http: ReqwestHttp,
    opened: AtomicUsize,
    syncs: Mutex<Vec<(Instant, SyncKinds)>>,
    /// What the stream named before each sync (card p2-35).
    signalled: Mutex<Vec<SyncKinds>>,
}

impl Host for TestHost {
    fn exists(&self) -> bool {
        true
    }

    fn sync(&self, kinds: SyncKinds) {
        let mut env = self.env.lock().unwrap();
        let env = &mut *env;
        let rt = tauri::async_runtime::handle();
        if kinds.mail {
            rt.block_on(sync_account(&mut env.backend, &env.store, env.account))
                .unwrap();
        }
        for (wanted, kind) in [
            (kinds.calendar, PimKind::Calendar),
            (kinds.contacts, PimKind::Contacts),
        ] {
            if wanted {
                rt.block_on(sync_kind(&mut env.backend, &env.store, env.account, kind))
                    .unwrap();
            }
        }
        self.syncs.lock().unwrap().push((Instant::now(), kinds));
    }

    fn signalled(&self, kinds: SyncKinds) {
        self.signalled.lock().unwrap().push(kinds);
    }

    fn open(&self) -> Result<Stream, OpenError> {
        let env = self.env.lock().unwrap();
        let stream = tauri::async_runtime::handle()
            .block_on(push::open_stream(&self.http, env.backend.client()));
        if stream.is_ok() {
            self.opened.fetch_add(1, Ordering::SeqCst);
        }
        stream
    }
}

fn wait_for(what: &str, limit: Duration, done: impl Fn() -> bool) -> Duration {
    let start = Instant::now();
    while !done() {
        assert!(start.elapsed() < limit, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(50));
    }
    start.elapsed()
}

/// One call through the sender's connection; the first response's
/// arguments.
async fn call(env: &Env, using: &str, method: &str, args: Value) -> Value {
    let results = env
        .backend
        .client()
        .call_using(&[using], &[(method, args)])
        .await
        .unwrap();
    match results.into_iter().next() {
        Some(Ok(args)) => args,
        other => panic!("{method} failed: {:?}", other.map(|r| r.err())),
    }
}

/// The id of the first collection that `method` lists.
async fn first_collection(env: &Env, using: &str, method: &str, account: &str) -> String {
    let response = call(
        env,
        using,
        method,
        json!({ "accountId": account, "ids": null, "properties": ["id"] }),
    )
    .await;
    response["list"][0]["id"].as_str().unwrap().to_owned()
}

/// The server id created under the creation id `key`.
fn created_id(v: &Value, key: &str) -> Option<String> {
    v["created"][key]["id"].as_str().map(str::to_owned)
}

fn stored(host: &TestHost, kind: PimKind, uid: &str) -> bool {
    let env = host.env.lock().unwrap();
    env.store
        .objects(env.account, kind, None)
        .unwrap()
        .iter()
        .any(|o| o.uid == uid)
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_push_pim_syncs_calendars_and_contacts() {
    let sender = block_on(setup(SqliteStore::open_in_memory().unwrap()));
    let receiver = block_on(setup(SqliteStore::open_in_memory().unwrap()));
    let session = sender.backend.client().session().clone();
    let (Some(cal_account), Some(card_account)) = (
        session.calendars_account_id.clone(),
        session.contacts_account_id.clone(),
    ) else {
        panic!("the test server offers no calendars or contacts");
    };
    let tag = sender.tag.clone();
    let event_uid = format!("{tag}-event@example.test");
    let card_uid = format!("{tag}-card@example.test");
    let calendar = block_on(first_collection(
        &sender,
        CALENDARS,
        "Calendar/get",
        &cal_account,
    ));
    let book = block_on(first_collection(
        &sender,
        CONTACTS,
        "AddressBook/get",
        &card_account,
    ));

    let host = TestHost {
        env: Mutex::new(receiver),
        http: ReqwestHttp::new().unwrap(),
        opened: AtomicUsize::new(0),
        syncs: Mutex::new(Vec::new()),
        signalled: Mutex::new(Vec::new()),
    };
    let mut created: (Option<String>, Option<String>) = (None, None);
    let mut subject: Option<Value> = None;
    let (signals, receive) = mpsc::channel();
    let outcome = std::thread::scope(|scope| {
        let host = &host;
        scope.spawn(move || push::run(host, &receive));
        let created = &mut created;
        let subject = &mut subject;
        let steps = std::panic::AssertUnwindSafe(move || {
            // The stream opens and the catch-up sync covers everything.
            wait_for("the stream", Duration::from_secs(60), || {
                host.opened.load(Ordering::SeqCst) == 1 && host.syncs.lock().unwrap().len() == 1
            });
            assert_eq!(host.syncs.lock().unwrap()[0].1, SyncKinds::ALL);

            // An event, created by another connection.
            let response = block_on(call(
                &sender,
                CALENDARS,
                "CalendarEvent/set",
                json!({ "accountId": cal_account, "sendSchedulingMessages": false,
                        "create": { "e": {
                            "@type": "Event", "uid": event_uid,
                            "calendarIds": { calendar.as_str(): true },
                            "title": format!("push {tag}"),
                            "start": "2030-01-01T10:00:00", "duration": "PT1H",
                            "timeZone": "Etc/UTC" } } }),
            ));
            created.0 = created_id(&response, "e");
            assert!(created.0.is_some(), "the event was not created");
            let sent = Instant::now();
            let took = wait_for("the pushed event", Duration::from_secs(15), || {
                stored(host, PimKind::Calendar, &event_uid)
            });
            eprintln!(
                "push: event stored {} ms after it was created",
                took.as_millis()
            );
            // Mail activity on the account (another test sending to it) may
            // join the same sync; the other PIM kind must not.
            let syncs = host.syncs.lock().unwrap().clone();
            let pushed = syncs
                .iter()
                .find(|(t, k)| *t >= sent && k.calendar && !k.contacts)
                .map(|(_, k)| *k);
            assert!(
                pushed.is_some(),
                "the event did not come with a sync of the calendars"
            );
            eprintln!(
                "push: calendar sync with mail: {}",
                pushed.is_some_and(|k| k.mail)
            );

            // A contact card, created by another connection.
            let response = block_on(call(
                &sender,
                CONTACTS,
                "ContactCard/set",
                json!({ "accountId": card_account,
                        "create": { "c": {
                            "@type": "Card", "version": "1.0", "uid": card_uid,
                            "addressBookIds": { book.as_str(): true },
                            "name": { "full": format!("Push {tag}") } } } }),
            ));
            created.1 = created_id(&response, "c");
            assert!(created.1.is_some(), "the card was not created");
            let sent = Instant::now();
            let took = wait_for("the pushed card", Duration::from_secs(15), || {
                stored(host, PimKind::Contacts, &card_uid)
            });
            eprintln!(
                "push: card stored {} ms after it was created",
                took.as_millis()
            );
            // Mail activity on the account (another test sending to it) may
            // join the same sync; the other PIM kind must not.
            let syncs = host.syncs.lock().unwrap().clone();
            let pushed = syncs
                .iter()
                .find(|(t, k)| *t >= sent && k.contacts && !k.calendar)
                .map(|(_, k)| *k);
            assert!(
                pushed.is_some(),
                "the card did not come with a sync of the contacts"
            );
            eprintln!(
                "push: contacts sync with mail: {}",
                pushed.is_some_and(|k| k.mail)
            );
            // The automatic reply settings, changed by another connection
            // (card p2-35): the stream names them. The subject alone is
            // changed, tagged, and put back below; nothing is switched on.
            if session.can_auto_reply {
                let current = block_on(call(
                    &sender,
                    VACATION,
                    "VacationResponse/get",
                    json!({ "accountId": session.account_id, "ids": ["singleton"] }),
                ));
                *subject = Some(current["list"][0]["subject"].clone());
                block_on(call(
                    &sender,
                    VACATION,
                    "VacationResponse/set",
                    json!({ "accountId": session.account_id, "update": { "singleton": {
                        "subject": format!("push {tag}") } } }),
                ));
                let before = host.signalled.lock().unwrap().len();
                let start = Instant::now();
                while start.elapsed() < Duration::from_secs(15)
                    && !host
                        .signalled
                        .lock()
                        .unwrap()
                        .iter()
                        .any(|k| k.auto_replies || k.rules)
                {
                    std::thread::sleep(Duration::from_millis(50));
                }
                let named: Vec<SyncKinds> = host.signalled.lock().unwrap()[before..].to_vec();
                // The reference server keeps automatic replies as a Sieve
                // script and reports their change as one; either way the
                // shell then reads the automatic replies.
                let steps = named
                    .iter()
                    .fold(SideSteps::NONE, |s, k| s.union(SideSteps::named_by(*k)));
                assert!(steps.auto_replies, "the automatic replies were not named");
                eprintln!(
                    "push: automatic replies named in {} ms (as VacationResponse: {}, as SieveScript: {})",
                    start.elapsed().as_millis(),
                    named.iter().any(|k| k.auto_replies),
                    named.iter().any(|k| k.rules)
                );
            } else {
                eprintln!("push: the server offers no automatic replies; step skipped");
            }
            assert_eq!(host.opened.load(Ordering::SeqCst), 1);
            eprintln!("push: {} syncs in all", host.syncs.lock().unwrap().len());
        });
        let outcome = std::panic::catch_unwind(steps);
        // Stopping the app ends the loop at its next look at its messages.
        drop(signals);
        outcome
    });

    // Clean up, also after a failed step.
    let sender = block_on(setup(SqliteStore::open_in_memory().unwrap()));
    let session = sender.backend.client().session().clone();
    if let (Some(id), Some(account)) = (&created.0, &session.calendars_account_id) {
        block_on(call(
            &sender,
            CALENDARS,
            "CalendarEvent/set",
            json!({ "accountId": account, "sendSchedulingMessages": false, "destroy": [id] }),
        ));
    }
    if let (Some(id), Some(account)) = (&created.1, &session.contacts_account_id) {
        block_on(call(
            &sender,
            CONTACTS,
            "ContactCard/set",
            json!({ "accountId": account, "destroy": [id] }),
        ));
    }
    if let Some(old) = subject {
        block_on(call(
            &sender,
            VACATION,
            "VacationResponse/set",
            json!({ "accountId": session.account_id, "update": { "singleton": { "subject": old } } }),
        ));
    }
    if let Err(panic) = outcome {
        std::panic::resume_unwind(panic);
    }
}
