//! The contact form's bodies and groups end to end against a JMAP test
//! server (P3-11), through the shell's real HTTP client, the core's sync
//! engine and queue and an in-memory SQLite store. Ignored by default;
//! needs the same variables as `dev_server_test`.
//!
//! Creates a card from the form (name, title, organisation, labelled
//! emails and phones, an address, a birthday, notes), edits it, creates a
//! group, adds the card, checks recipient suggestions, and deletes both.
//! Everything is tagged with a random word and deleted at the end, also
//! when a step fails. Addresses are in `example.test`; no mail is sent.

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::pim::{PimBackend, PimKind, RemoteObjectId};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::contact::{self, Birthday, ContactInput, EntryInput};
use nomailer_core::pim::{self, PimStore, SuggestionKind, ops, sync};
use nomailer_core::shell::{Random, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, Value, json};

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
    uids: Vec<String>,
}

impl Env {
    async fn sync(&mut self) {
        sync::sync_kind(
            &mut self.backend,
            &self.store,
            self.account,
            PimKind::Contacts,
        )
        .await
        .unwrap();
    }

    async fn run(&mut self) {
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

    async fn on_server(&self, id: &RemoteObjectId) -> Map<String, Value> {
        let account = self.backend.client().session().account_id.clone();
        let r = self
            .backend
            .client()
            .call_using(
                &["urn:ietf:params:jmap:contacts"],
                &[(
                    "ContactCard/get",
                    json!({ "accountId": account, "ids": [id.0] }),
                )],
            )
            .await
            .unwrap();
        r[0].as_ref().unwrap()["list"][0]
            .as_object()
            .unwrap()
            .clone()
    }

    async fn clean_up(&mut self) {
        for uid in self.uids.clone() {
            if let Ok(Some(id)) = self.backend.find_object(PimKind::Contacts, &uid).await {
                let _ = self
                    .backend
                    .destroy_object(PimKind::Contacts, &id, false)
                    .await;
            }
        }
    }
}

fn entry(label: &str, value: &str) -> EntryInput {
    EntryInput {
        key: None,
        label: label.into(),
        value: value.into(),
    }
}

async fn steps(env: &mut Env) {
    let tag = env.tag.clone();
    env.sync().await;
    let book = env
        .store
        .collections(env.account, PimKind::Contacts)
        .unwrap()
        .into_iter()
        .find(|c| c.is_default && c.may_write)
        .expect("a writable default address book")
        .id;

    // Create from the form.
    let input = ContactInput {
        given: format!("Lan{tag}"),
        surname: "Nguyen".into(),
        title: "Procurement manager".into(),
        organization: "Riverside Trading".into(),
        emails: vec![
            entry("work", &format!("lan.{tag}@example.test")),
            entry("home", &format!("lan.home.{tag}@example.test")),
        ],
        phones: vec![
            entry("work", "+84 28 5550 0142"),
            entry("mobile", "+84 90 555 0188"),
        ],
        addresses: vec![entry("work", "12 Example Street, District 1")],
        birthday: Some(Birthday {
            day: 14,
            month: 3,
            year: None,
        }),
        notes: "Synthetic contact for a test".into(),
        photo: Default::default(),
    };
    let body = contact::apply_input(&Map::new(), &input).unwrap();
    let id = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Contacts,
        &[book],
        body,
    )
    .unwrap();
    let uid = env.store.object(id).unwrap().unwrap().uid;
    env.uids.push(uid.clone());
    env.run().await;
    let remote = env.store.object(id).unwrap().unwrap().remote_id.unwrap();
    let server = env.on_server(&remote).await;
    eprintln!("server body keys: {:?}", server.keys().collect::<Vec<_>>());
    let seen = contact::view(&server);
    assert_eq!(seen.display_name, format!("Lan{tag} Nguyen"));
    assert_eq!(seen.titles, ["Procurement manager"]);
    assert_eq!(seen.organizations, ["Riverside Trading"]);
    assert_eq!(seen.emails.len(), 2);
    let labels: Vec<_> = seen
        .emails
        .iter()
        .map(|e| contact::label_of(&e.contexts, &[]))
        .collect();
    assert!(
        labels.contains(&"work") && labels.contains(&"home"),
        "{labels:?}"
    );
    let phone_labels: Vec<_> = seen
        .phones
        .iter()
        .map(|p| contact::label_of(&[], &p.features))
        .collect();
    assert!(phone_labels.contains(&"mobile"), "{phone_labels:?}");
    assert_eq!(seen.addresses[0].text, "12 Example Street, District 1");
    assert_eq!(
        seen.birthday,
        Some(Birthday {
            day: 14,
            month: 3,
            year: None
        })
    );
    assert_eq!(seen.notes, ["Synthetic contact for a test"]);

    // A sync returns the same card without duplicating it.
    env.sync().await;
    let found = env
        .store
        .search_contacts(env.account, &[tag.to_lowercase()], 10)
        .unwrap();
    assert_eq!(found.len(), 1);

    // Edit: rename, drop a phone, give the birthday a year.
    let current = env.store.object(id).unwrap().unwrap().effective();
    let seen = contact::view(&current);
    let mut edit = input.clone();
    edit.surname = "Tran".into();
    edit.title = String::new();
    edit.emails = seen
        .emails
        .iter()
        .map(|e| EntryInput {
            key: Some(e.key.clone()),
            label: contact::label_of(&e.contexts, &[]).into(),
            value: e.address.clone(),
        })
        .collect();
    edit.phones = vec![entry("mobile", "+84 90 555 0188")];
    edit.birthday = Some(Birthday {
        day: 14,
        month: 3,
        year: Some(1990),
    });
    let edited = contact::apply_input(&current, &edit).unwrap();
    ops::edit_object(&env.store, &SystemClock, id, edited).unwrap();
    env.run().await;
    let server = env.on_server(&remote).await;
    let seen = contact::view(&server);
    assert_eq!(seen.display_name, format!("Lan{tag} Tran"));
    assert!(seen.titles.is_empty());
    assert_eq!(seen.phones.len(), 1);
    assert_eq!(
        seen.birthday,
        Some(Birthday {
            day: 14,
            month: 3,
            year: Some(1990)
        })
    );

    // A group with the card as its member.
    let group = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Contacts,
        &[book],
        contact::group_body(&format!("Group {tag}")),
    )
    .unwrap();
    let group_uid = env.store.object(group).unwrap().unwrap().uid;
    env.uids.push(group_uid);
    env.run().await;
    let g = env.store.object(group).unwrap().unwrap();
    let with_member = contact::set_members(&g.effective(), std::slice::from_ref(&uid));
    ops::edit_object(&env.store, &SystemClock, group, with_member).unwrap();
    env.run().await;
    let g_remote = env.store.object(group).unwrap().unwrap().remote_id.unwrap();
    let on_server = contact::view(&env.on_server(&g_remote).await);
    assert!(on_server.is_group);
    assert_eq!(on_server.members, std::slice::from_ref(&uid));
    env.sync().await;
    let g = env.store.object(group).unwrap().unwrap();
    assert_eq!(pim::group_members(&env.store, &g).unwrap().len(), 1);

    // Autocomplete finds the card by name and by address, and the group.
    let own = vec![];
    let by_name = pim::suggest_recipients(&env.store, env.account, &tag, &own, 8).unwrap();
    let kinds: Vec<_> = by_name.iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&SuggestionKind::Contact), "{kinds:?}");
    assert!(kinds.contains(&SuggestionKind::Group), "{kinds:?}");

    // Delete both.
    ops::delete_object(&env.store, &SystemClock, group).unwrap();
    ops::delete_object(&env.store, &SystemClock, id).unwrap();
    env.run().await;
    env.sync().await;
    assert!(
        env.store
            .search_contacts(env.account, &[tag.to_lowercase()], 10)
            .unwrap()
            .is_empty()
    );
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_contacts() {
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
            uids: Vec::new(),
        };
        let outcome = futures_catch(steps(&mut env)).await;
        env.clean_up().await;
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
}

/// Runs a future and catches a panic in it, so the clean-up still runs.
pub(crate) async fn futures_catch<F: std::future::Future<Output = ()>>(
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
