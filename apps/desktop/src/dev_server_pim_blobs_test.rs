//! Contact photos and event attachments end to end against a JMAP test
//! server (card p4-22), through the shell's real HTTP client, the core's
//! sync engine and queue and an in-memory SQLite store. Ignored by default;
//! needs the same variables as `dev_server_test`.
//!
//! A tagged synthetic card gets a photo from the form (a `data:` URI), is
//! synced, its photo downloaded and cached, then the photo is removed. A
//! tagged synthetic event gets a text file through the queue (uploaded as a
//! blob, written as a link), is read back and downloaded, then the file is
//! removed. Both are deleted at the end, also when a step fails. Sends no
//! mail: events are written with `sendSchedulingMessages: false`. Prints
//! booleans and counts only.

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::pim::{PimBackend, PimKind};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::contact::{self, ContactInput, Photo, PhotoChange};
use nomailer_core::pim::store::BlobPurpose;
use nomailer_core::pim::{PimStore, attach, ops, photos, sync};
use nomailer_core::shell::{Random, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, json};

use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

/// A 1-by-1 PNG.
const PNG_BASE64: &str = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mP8z8BQDwAEhQGAhKmMIQAAAABJRU5ErkJggg==";

struct Env {
    backend: JmapMailBackend<ReqwestHttp>,
    store: SqliteStore,
    account: AccountId,
    tag: String,
    uids: Vec<(PimKind, String)>,
}

impl Env {
    async fn sync(&mut self, kind: PimKind) {
        sync::sync_kind(&mut self.backend, &self.store, self.account, kind)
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

    async fn clean_up(&mut self) {
        for (kind, uid) in self.uids.clone() {
            if let Ok(Some(id)) = self.backend.find_object(kind, &uid).await {
                let _ = self.backend.destroy_object(kind, &id, false).await;
            }
        }
    }
}

async fn photo_steps(env: &mut Env) {
    env.sync(PimKind::Contacts).await;
    let book = env
        .store
        .collections(env.account, PimKind::Contacts)
        .unwrap()
        .into_iter()
        .find(|c| c.may_write)
        .expect("a writable address book")
        .id;
    let input = ContactInput {
        given: format!("Photo {}", env.tag),
        surname: "Synthetic".into(),
        photo: PhotoChange::Set(format!("data:image/png;base64,{PNG_BASE64}")),
        ..ContactInput::default()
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
    env.uids.push((PimKind::Contacts, uid));
    // Shown from its own data URI before the server has it.
    let local = contact::view(&env.store.object(id).unwrap().unwrap().effective());
    assert!(matches!(local.photo, Some(Photo::Data(_))));
    env.run().await;
    env.sync(PimKind::Contacts).await;
    let stored = env.store.object(id).unwrap().unwrap();
    let view = contact::view(&stored.effective());
    let as_blob = matches!(view.photo, Some(Photo::Blob { .. }));
    println!("photo: the server keeps it as a blob: {as_blob}");
    let uri = photos::data_uri(&env.store, env.account, view.photo.as_ref()).unwrap();
    println!("photo: cached after the sync: {}", uri.is_some());
    assert!(uri.is_some(), "the photo is shown after a sync");
    let cached = env
        .store
        .pim_blob_remote_ids(env.account, BlobPurpose::Photo)
        .unwrap()
        .len();
    println!("photo: cached photos of the account: {cached}");

    // Remove the photo through the form.
    let input = ContactInput {
        photo: PhotoChange::Remove,
        given: format!("Photo {}", env.tag),
        surname: "Synthetic".into(),
        ..ContactInput::default()
    };
    let body = contact::apply_input(&stored.effective(), &input).unwrap();
    ops::edit_object(&env.store, &SystemClock, id, body).unwrap();
    env.run().await;
    env.sync(PimKind::Contacts).await;
    let after = contact::view(&env.store.object(id).unwrap().unwrap().effective());
    println!("photo: removed on the server: {}", after.photo.is_none());
    assert!(after.photo.is_none());
    ops::delete_object(&env.store, &SystemClock, id).unwrap();
    env.run().await;
}

async fn attachment_steps(env: &mut Env) {
    env.sync(PimKind::Calendar).await;
    let calendar = env
        .store
        .collections(env.account, PimKind::Calendar)
        .unwrap()
        .into_iter()
        .find(|c| c.may_write)
        .expect("a writable calendar")
        .id;
    let text = format!("Synthetic attachment {}\n", env.tag);
    let files = attach::store_files(
        &env.store,
        env.account,
        attach::MAX_ATTACHMENT_BYTES,
        attach::FilesInput {
            keep: Vec::new(),
            add: vec![attach::NewFile {
                name: format!("notes-{}.txt", env.tag),
                content_type: "text/plain".into(),
                data: text.as_bytes().to_vec(),
            }],
        },
        0,
    )
    .unwrap();
    let body = attach::with_files(
        json!({"@type": "Event", "title": format!("Attachment {}", env.tag),
               "start": "2027-01-05T10:00:00", "timeZone": "UTC", "duration": "PT30M"})
        .as_object()
        .unwrap()
        .clone(),
        Some(&files),
    );
    let id = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        PimKind::Calendar,
        &[calendar],
        body,
    )
    .unwrap();
    let uid = env.store.object(id).unwrap().unwrap().uid;
    env.uids.push((PimKind::Calendar, uid));
    env.run().await;
    // A fresh store sees the link the server keeps.
    let fresh = SqliteStore::open_in_memory().unwrap();
    let account = fresh
        .create_account(&NewAccount {
            name: "fresh".into(),
            session_url: "https://mail.example.test/jmap/session".into(),
            username: "fresh@example.test".into(),
        })
        .unwrap();
    sync::sync_kind(&mut env.backend, &fresh, account, PimKind::Calendar)
        .await
        .unwrap();
    let event = fresh
        .objects(account, PimKind::Calendar, None)
        .unwrap()
        .into_iter()
        .find(|o| {
            o.effective().get("title").and_then(|t| t.as_str())
                == Some(&format!("Attachment {}", env.tag))
        })
        .expect("the event after a sync");
    let listed = attach::list(&event.effective());
    println!("attachment: listed after a sync: {}", listed.len());
    assert_eq!(listed.len(), 1);
    assert!(listed[0].blob_id.is_some() && listed[0].local.is_none());
    let data = attach::download(&mut env.backend, &fresh, account, &listed[0], 0)
        .await
        .unwrap();
    println!(
        "attachment: downloaded bytes match: {}",
        data == text.as_bytes()
    );
    assert_eq!(data, text.as_bytes());

    // Remove the file in an edit.
    let stored = env.store.object(id).unwrap().unwrap();
    let body = attach::apply(&stored.effective(), &[], &[]);
    ops::edit_object(&env.store, &SystemClock, id, body).unwrap();
    env.run().await;
    env.sync(PimKind::Calendar).await;
    let after = attach::list(&env.store.object(id).unwrap().unwrap().effective());
    println!("attachment: removed on the server: {}", after.is_empty());
    assert!(after.is_empty());
    ops::delete_object(&env.store, &SystemClock, id).unwrap();
    env.run().await;
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_pim_blobs() {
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
        let outcome = crate::dev_server_contacts_test::futures_catch(async {
            photo_steps(&mut env).await;
            attachment_steps(&mut env).await;
        })
        .await;
        env.clean_up().await;
        if let Err(panic) = outcome {
            std::panic::resume_unwind(panic);
        }
    });
}
