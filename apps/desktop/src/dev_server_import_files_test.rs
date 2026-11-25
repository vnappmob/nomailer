//! File import of calendars and contacts end to end against a JMAP test
//! server (card p4-04), through the shell's real HTTP client, the core's
//! readers, queue and sync engine and an in-memory SQLite store. Ignored by
//! default; needs the same variables as `dev_server_test`.
//!
//! Imports a synthetic `.ics`, `.vcf` and CSV into a new calendar and a new
//! address book (names tagged with a random word), runs the queue, reads the
//! objects back from the server, imports the same files again to check that
//! nothing is added twice, and deletes the calendar and address book at the
//! end, also when a step fails. Addresses are in `example.test`; no mail is
//! sent and no scheduling message is requested.

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::pim::PimKind;
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::import as read;
use nomailer_core::pim::{CollectionId, PimStore, contact, event, ops, sync};
use nomailer_core::shell::{Random, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

struct Env {
    backend: JmapMailBackend<ReqwestHttp>,
    store: SqliteStore,
    account: AccountId,
    tag: String,
    /// `(capability, method, id)` of what to delete at the end.
    collections: Vec<(&'static str, &'static str, String)>,
}

impl Env {
    async fn run_queue(&mut self) {
        let report = ops::run_due(&mut self.backend, &self.store, &SystemClock, self.account)
            .await
            .unwrap();
        assert_eq!(
            (report.failed, report.deferred),
            (0, 0),
            "{:?}",
            self.store.operations(self.account).unwrap()
        );
    }

    async fn import(
        &mut self,
        kind: PimKind,
        name: &str,
        objects: Vec<serde_json::Map<String, serde_json::Value>>,
    ) -> (CollectionId, read::Added) {
        let id = read::ensure_collection(&mut self.backend, &self.store, self.account, kind, name)
            .await
            .unwrap();
        let remote = self
            .store
            .collection(id)
            .unwrap()
            .unwrap()
            .remote_id
            .0
            .clone();
        let entry = match kind {
            PimKind::Calendar => ("urn:ietf:params:jmap:calendars", "Calendar/set", remote),
            PimKind::Contacts => ("urn:ietf:params:jmap:contacts", "AddressBook/set", remote),
        };
        if !self.collections.contains(&entry) {
            self.collections.push(entry);
        }
        let added =
            read::add_objects(&self.store, &SystemClock, self.account, kind, id, objects).unwrap();
        self.run_queue().await;
        (id, added)
    }

    async fn clean_up(&mut self) {
        let account = self.backend.client().session().account_id.clone();
        for (capability, method, id) in self.collections.clone() {
            let _ = self
                .backend
                .client()
                .call_using(
                    &[capability],
                    &[(
                        method,
                        json!({ "accountId": account, "destroy": [id],
                                "onDestroyRemoveEvents": true,
                                "onDestroyRemoveContents": true }),
                    )],
                )
                .await;
        }
    }
}

async fn steps(env: &mut Env) {
    let tag = env.tag.clone();
    let ics = format!(
        "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//Example//EN\r\n\
         BEGIN:VEVENT\r\nUID:one-{tag}@example.test\r\nDTSTAMP:20271101T000000Z\r\n\
         DTSTART:20271126T140000Z\r\nDTEND:20271126T150000Z\r\nSUMMARY:Review {tag}\r\n\
         ATTENDEE;CN=Ann:mailto:ann@example.test\r\nORGANIZER:mailto:boss@example.test\r\nEND:VEVENT\r\n\
         BEGIN:VEVENT\r\nUID:two-{tag}@example.test\r\nDTSTAMP:20271101T000000Z\r\n\
         DTSTART;VALUE=DATE:20271201\r\nRRULE:FREQ=WEEKLY;COUNT=3\r\nSUMMARY:Weekly {tag}\r\nEND:VEVENT\r\n\
         BEGIN:VTODO\r\nUID:todo-{tag}@example.test\r\nDTSTAMP:20271101T000000Z\r\nSUMMARY:Task\r\nEND:VTODO\r\n\
         END:VCALENDAR\r\n"
    );
    let vcf = format!(
        "BEGIN:VCARD\r\nVERSION:3.0\r\nUID:card-{tag}@example.test\r\nN:Doe;Jane{tag};;;\r\n\
         ORG:Example Ltd\r\nEMAIL;TYPE=WORK:jane.{tag}@example.test\r\nTEL;TYPE=CELL:+84 90 000 0000\r\n\
         BDAY:1990-02-03\r\nEND:VCARD\r\n"
    );
    let csv = format!(
        "First Name,Last Name,E-mail Address,Mobile Phone,Home City\r\nAn{tag},Le,an.{tag}@example.test,0900,HCMC\r\n"
    );

    let events = read::read_ics(ics.as_bytes());
    assert_eq!(events.objects.len(), 2);
    assert_eq!(events.skipped.values().sum::<u32>(), 1);
    let mut cards = read::read_vcf(vcf.as_bytes()).objects;
    let table = read::read_csv(&csv);
    let mapping = read::suggest_mapping(&table.header);
    cards.extend(read::read_csv_contacts(&table, &mapping).objects);
    assert_eq!(cards.len(), 2);

    let calendar_name = format!("nomailer import test {tag}");
    let (calendar, added) = env
        .import(PimKind::Calendar, &calendar_name, events.objects.clone())
        .await;
    assert_eq!(added.created, 2);
    let (book, added) = env
        .import(PimKind::Contacts, &calendar_name, cards.clone())
        .await;
    assert_eq!(added.created, 2);

    // Read back from the server by a sync into a clean store state.
    for kind in [PimKind::Calendar, PimKind::Contacts] {
        sync::sync_kind(&mut env.backend, &env.store, env.account, kind)
            .await
            .unwrap();
    }
    let stored = env
        .store
        .objects(env.account, PimKind::Calendar, Some(calendar))
        .unwrap();
    assert_eq!(stored.len(), 2, "events in the new calendar");
    let titles: Vec<_> = stored
        .iter()
        .map(|o| event::view(&o.effective()).title)
        .collect();
    assert!(titles.contains(&format!("Review {tag}")), "{titles:?}");
    let weekly = stored
        .iter()
        .find(|o| event::view(&o.effective()).title.starts_with("Weekly"))
        .unwrap();
    assert!(event::view(&weekly.effective()).recurring);
    let cards_stored = env
        .store
        .objects(env.account, PimKind::Contacts, Some(book))
        .unwrap();
    assert_eq!(cards_stored.len(), 2, "cards in the new address book");
    let names: Vec<_> = cards_stored
        .iter()
        .map(|o| contact::view(&o.effective()).display_name)
        .collect();
    assert!(
        names.iter().any(|n| n.contains(&format!("Jane{tag}"))),
        "{names:?}"
    );

    // The same files again: nothing is added, the collections are reused.
    let (again, added) = env
        .import(PimKind::Calendar, &calendar_name, events.objects)
        .await;
    assert_eq!((again, added.created, added.existing), (calendar, 0, 2));
    let (again, added) = env.import(PimKind::Contacts, &calendar_name, cards).await;
    assert_eq!((again, added.created, added.existing), (book, 0, 2));
    eprintln!("file import: 2 events and 2 cards created, then found again");
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_import_files() {
    let url = var("NOMAILER_DEV_URL");
    let credentials = Credentials {
        username: var("NOMAILER_DEV_USER"),
        password: var("NOMAILER_DEV_PASSWORD"),
    };
    tauri::async_runtime::block_on(async {
        let http = ReqwestHttp::new().unwrap();
        let backend = JmapMailBackend::connect(http, &url, &credentials)
            .await
            .unwrap();
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "dev".into(),
                session_url: url.clone(),
                username: credentials.username.clone(),
            })
            .unwrap();
        let mut tag = [0u8; 6];
        OsRandom.fill_bytes(&mut tag);
        let tag: String = tag.iter().map(|b| format!("{b:02x}")).collect();
        let mut env = Env {
            backend,
            store,
            account,
            tag: format!("t{tag}"),
            collections: Vec::new(),
        };
        let outcome = catch(steps(&mut env)).await;
        env.clean_up().await;
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
}

async fn catch<F: std::future::Future<Output = ()>>(
    future: F,
) -> Result<(), Box<dyn std::any::Any + Send>> {
    let mut future = std::pin::pin!(future);
    std::future::poll_fn(move |cx| {
        match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| future.as_mut().poll(cx))) {
            Ok(std::task::Poll::Ready(())) => std::task::Poll::Ready(Ok(())),
            Ok(std::task::Poll::Pending) => std::task::Poll::Pending,
            Err(panic) => std::task::Poll::Ready(Err(panic)),
        }
    })
    .await
}
