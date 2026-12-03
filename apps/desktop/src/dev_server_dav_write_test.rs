//! Writes of a CalDAV and CardDAV account against the JMAP test server's
//! DAV side (card p5-15, slice 2), through the shell's real HTTP client and
//! DNS, the DAV backend, the operation queue and an in-memory SQLite store.
//! Ignored by default; needs the same variables as `dev_server_test`.
//!
//! Makes a tagged calendar over DAV (`MKCALENDAR`) and another over JMAP,
//! sets the first one's colour through the queue (read back over DAV), then creates a tagged
//! synthetic event without attendees through the queue, changes its
//! description over JMAP and its title through the queue (both must
//! survive), moves it to the second calendar and deletes it; the same for a
//! tagged synthetic contact card in the default address book. Every step is
//! checked over JMAP. Prints booleans, counts and timings only; deletes
//! what it created, also after a failed step. Sends no mail.

use std::time::Instant;

use nomailer_backend_dav::{DavAccount, DavAddress};
use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::pim::{PimBackend, PimKind, RemoteCollectionId, RemoteObjectId};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::sync::sync_kind;
use nomailer_core::pim::{CollectionId, ObjectId, PimStore, ops};
use nomailer_core::queue::RunReport;
use nomailer_core::shell::{Clock, Random, Store};
use nomailer_store_sqlite::SqliteStore;
use serde_json::{Map, Value, json};

use crate::dns::SystemDns;
use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

/// The host of a URL, without port.
fn host_of(url: &str) -> String {
    let rest = url.split_once("://").map_or(url, |(_, r)| r);
    rest.split(['/', '?', ':']).next().unwrap_or("").to_owned()
}

fn object(v: Value) -> Map<String, Value> {
    v.as_object().cloned().unwrap_or_default()
}

struct Env {
    http: ReqwestHttp,
    jmap: JmapMailBackend<ReqwestHttp>,
    dav: DavAddress,
    user: String,
    password: String,
    store: SqliteStore,
    account: AccountId,
    tag: String,
    uids: Vec<(PimKind, String)>,
}

impl Env {
    fn backend(&self) -> DavAccount<ReqwestHttp> {
        DavAccount::new(
            self.http.clone(),
            self.dav.clone(),
            &self.user,
            &self.password,
            SystemClock.now_unix_millis(),
        )
    }

    async fn sync(&self, kind: PimKind) -> Result<(), String> {
        let mut backend = self.backend();
        sync_kind(&mut backend, &self.store, self.account, kind)
            .await
            .map(|_| ())
            .map_err(|e| format!("dav sync {}: {:?}", kind.as_str(), e.kind()))
    }

    /// Runs the queue once, as the shell does after a change.
    async fn run(&self, step: &str) -> Result<RunReport, String> {
        let started = Instant::now();
        let mut backend = self.backend();
        let r = ops::run_due(&mut backend, &self.store, &SystemClock, self.account)
            .await
            .map_err(|e| format!("{step}: queue: {e:?}"))?;
        println!(
            "{step}: done={} failed={} deferred={} in {:?}",
            r.done,
            r.failed,
            r.deferred,
            started.elapsed()
        );
        if r.done != 1 || r.failed != 0 || r.deferred != 0 {
            return Err(format!("{step}: the queued write did not succeed"));
        }
        Ok(r)
    }

    fn collection(&self, kind: PimKind, name: &str) -> Result<CollectionId, String> {
        self.store
            .collections(self.account, kind)
            .map_err(|e| format!("store: {e:?}"))?
            .into_iter()
            .find(|c| c.name == name)
            .map(|c| c.id)
            .ok_or_else(|| format!("{}: collection not synced", kind.as_str()))
    }

    async fn jmap_collection(
        &mut self,
        kind: PimKind,
        name: &str,
    ) -> Result<RemoteCollectionId, String> {
        self.jmap
            .list_collections(kind)
            .await
            .map_err(|e| format!("jmap collections: {:?}", e.kind()))?
            .into_iter()
            .find(|c| c.name == name)
            .map(|c| c.id)
            .ok_or_else(|| "collection not found over JMAP".into())
    }

    /// The object over JMAP: its collections and body.
    async fn over_jmap(
        &mut self,
        kind: PimKind,
        uid: &str,
    ) -> Result<Option<(Vec<RemoteCollectionId>, Map<String, Value>)>, String> {
        let Some(id) = self
            .jmap
            .find_object(kind, uid)
            .await
            .map_err(|e| format!("jmap find: {:?}", e.kind()))?
        else {
            return Ok(None);
        };
        let found = self
            .jmap
            .get_objects(kind, &[id])
            .await
            .map_err(|e| format!("jmap get: {:?}", e.kind()))?;
        Ok(found.into_iter().next().map(|o| (o.collections, o.body)))
    }

    async fn jmap_id(&mut self, kind: PimKind, uid: &str) -> Result<RemoteObjectId, String> {
        self.jmap
            .find_object(kind, uid)
            .await
            .map_err(|e| format!("jmap find: {:?}", e.kind()))?
            .ok_or_else(|| format!("{}: not on the server", kind.as_str()))
    }

    async fn clean_up(&mut self) {
        for (kind, uid) in self.uids.clone() {
            if let Ok(Some(id)) = self.jmap.find_object(kind, &uid).await {
                let _ = self.jmap.destroy_object(kind, &id, false).await;
            }
        }
        // The tagged calendars, with whatever is left in them.
        let Ok(calendars) = self.jmap.list_collections(PimKind::Calendar).await else {
            return;
        };
        let account = self.jmap.client().session().account_id.clone();
        for c in calendars.iter().filter(|c| c.name.contains(&self.tag)) {
            let _ = self
                .jmap
                .client()
                .call_using(&["urn:ietf:params:jmap:calendars"], &[(
                    "Calendar/set",
                    json!({ "accountId": account, "destroy": [c.id.0], "onDestroyRemoveEvents": true }),
                )])
                .await;
        }
    }

    fn stored(&self, id: ObjectId) -> Result<nomailer_core::pim::StoredObject, String> {
        self.store
            .object(id)
            .map_err(|e| format!("store: {e:?}"))?
            .ok_or_else(|| "the object left the store".into())
    }
}

async fn calendars(env: &mut Env) -> Result<(), String> {
    let kind = PimKind::Calendar;
    let first = format!("DAV write A {}", env.tag);
    let second = format!("DAV write B {}", env.tag);

    // A new calendar over DAV, as an import makes one; another over JMAP.
    let started = Instant::now();
    env.backend()
        .create_collection(kind, &first)
        .await
        .map_err(|e| format!("MKCALENDAR: {:?}", e.kind()))?;
    println!("MKCALENDAR: ok in {:?}", started.elapsed());
    env.jmap
        .create_collection(kind, &second)
        .await
        .map_err(|e| format!("jmap calendar: {:?}", e.kind()))?;
    env.sync(kind).await?;
    let a = env.collection(kind, &first)?;
    let b = env.collection(kind, &second)?;
    let writable = env
        .store
        .collections(env.account, kind)
        .map_err(|e| format!("store: {e:?}"))?
        .iter()
        .filter(|c| c.name.contains(&env.tag) && c.may_write)
        .count();
    println!("tagged calendars writable over DAV: {writable}");
    if writable != 2 {
        return Err("the tagged calendars are not writable".into());
    }
    let b_remote = env.jmap_collection(kind, &second).await?;

    // Colour through the queue (PROPPATCH), read back with a fresh DAV
    // connection. The reference server's JMAP side does not show a colour
    // set over DAV (checked 2026-12-03), so JMAP is asked only whether it
    // reports one.
    ops::set_collection_color(&env.store, &SystemClock, a, "#7c3aed")
        .map_err(|e| format!("colour: {e:?}"))?;
    env.run("colour").await?;
    let colour = env
        .backend()
        .list_collections(kind)
        .await
        .map_err(|e| format!("dav collections: {:?}", e.kind()))?
        .into_iter()
        .find(|c| c.name == first)
        .and_then(|c| c.color);
    let over_jmap = env
        .jmap
        .list_collections(kind)
        .await
        .map_err(|e| format!("jmap collections: {:?}", e.kind()))?
        .into_iter()
        .find(|c| c.name == first)
        .and_then(|c| c.color)
        .is_some();
    let same = colour.is_some_and(|c| c.eq_ignore_ascii_case("#7c3aed"));
    println!("colour read back over DAV: {same}; JMAP reports a colour: {over_jmap}");
    if !same {
        return Err("the colour did not reach the server".into());
    }

    // Create through the queue (PUT with If-None-Match).
    let id = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        kind,
        &[a],
        object(json!({
            "title": format!("DAV write {}", env.tag),
            "start": "2026-12-24T09:00:00",
            "timeZone": "Europe/Berlin",
            "duration": "PT1H",
        })),
    )
    .map_err(|e| format!("create: {e:?}"))?;
    let uid = env.stored(id)?.uid;
    env.uids.push((kind, uid.clone()));
    env.run("event create").await?;
    let (_, body) = env
        .over_jmap(kind, &uid)
        .await?
        .ok_or("the event is not on the server")?;
    let zone = body.get("timeZone").and_then(Value::as_str) == Some("Europe/Berlin");
    println!("event over JMAP: present=true zone kept={zone}");
    if !zone {
        return Err("the event's zone was lost".into());
    }

    // Another client changes the description; the user changes the title.
    let jmap_id = env.jmap_id(kind, &uid).await?;
    env.jmap
        .update_object(
            kind,
            &jmap_id,
            None,
            &object(json!({ "description": format!("Changed elsewhere {}", env.tag) })),
            false,
        )
        .await
        .map_err(|e| format!("jmap update: {:?}", e.kind()))?;
    let mut edited = env.stored(id)?.effective();
    edited.insert("title".into(), json!(format!("DAV edited {}", env.tag)));
    ops::edit_object(&env.store, &SystemClock, id, edited).map_err(|e| format!("edit: {e:?}"))?;
    env.run("event update").await?;
    let (_, body) = env
        .over_jmap(kind, &uid)
        .await?
        .ok_or("the event left the server")?;
    let title = body
        .get("title")
        .and_then(Value::as_str)
        .is_some_and(|t| t.starts_with("DAV edited"));
    let description = body
        .get("description")
        .and_then(Value::as_str)
        .is_some_and(|t| t.starts_with("Changed elsewhere"));
    println!("after update: title changed={title} other client's description kept={description}");
    if !(title && description) {
        return Err("the update lost a change".into());
    }

    // Move to the second calendar (MOVE), checked over JMAP and in the store.
    let before = env.stored(id)?.remote_id;
    ops::set_collections(&env.store, &SystemClock, id, &[b]).map_err(|e| format!("move: {e:?}"))?;
    env.run("event move").await?;
    let (cols, _) = env
        .over_jmap(kind, &uid)
        .await?
        .ok_or("the moved event left the server")?;
    let moved = cols == [b_remote];
    let href_changed = env.stored(id)?.remote_id != before;
    println!("after move: in the second calendar={moved} stored href changed={href_changed}");
    if !moved {
        return Err("the event did not move".into());
    }
    env.sync(kind).await?;
    let still = env.store.object(id).ok().flatten().is_some();
    println!("after move and sync: one stored copy={still}");

    // Delete (DELETE).
    ops::delete_object(&env.store, &SystemClock, id).map_err(|e| format!("delete: {e:?}"))?;
    env.run("event delete").await?;
    let gone = env.over_jmap(kind, &uid).await?.is_none();
    println!("after delete: gone over JMAP={gone}");
    if !gone {
        return Err("the event stayed on the server".into());
    }
    Ok(())
}

async fn contacts(env: &mut Env) -> Result<(), String> {
    let kind = PimKind::Contacts;
    env.sync(kind).await?;
    let book = env
        .store
        .collections(env.account, kind)
        .map_err(|e| format!("store: {e:?}"))?
        .into_iter()
        .find(|c| c.is_default && c.may_write)
        .ok_or("no writable address book over DAV")?
        .id;
    let id = ops::create_object(
        &env.store,
        &OsRandom,
        &SystemClock,
        env.account,
        kind,
        &[book],
        object(json!({
            "name": { "full": format!("DAV write {}", env.tag) },
            "emails": { "e1": { "address": format!("dav-{}@example.test", env.tag) } },
        })),
    )
    .map_err(|e| format!("create: {e:?}"))?;
    let uid = env.stored(id)?.uid;
    env.uids.push((kind, uid.clone()));
    env.run("card create").await?;
    if env.over_jmap(kind, &uid).await?.is_none() {
        return Err("the card is not on the server".into());
    }

    let jmap_id = env.jmap_id(kind, &uid).await?;
    env.jmap
        .update_object(
            kind,
            &jmap_id,
            None,
            &object(
                json!({ "notes": { "n1": { "note": format!("Changed elsewhere {}", env.tag) } } }),
            ),
            false,
        )
        .await
        .map_err(|e| format!("jmap update: {:?}", e.kind()))?;
    let mut edited = env.stored(id)?.effective();
    edited.insert(
        "name".into(),
        json!({ "full": format!("DAV edited {}", env.tag) }),
    );
    ops::edit_object(&env.store, &SystemClock, id, edited).map_err(|e| format!("edit: {e:?}"))?;
    env.run("card update").await?;
    let (_, body) = env
        .over_jmap(kind, &uid)
        .await?
        .ok_or("the card left the server")?;
    let name = body
        .get("name")
        .and_then(|n| n.get("full"))
        .and_then(Value::as_str)
        .is_some_and(|t| t.starts_with("DAV edited"));
    let note = body
        .get("notes")
        .and_then(Value::as_object)
        .is_some_and(|n| {
            n.values().any(|v| {
                v.get("note")
                    .and_then(Value::as_str)
                    .is_some_and(|t| t.starts_with("Changed elsewhere"))
            })
        });
    println!("after card update: name changed={name} other client's note kept={note}");
    if !(name && note) {
        return Err("the card update lost a change".into());
    }

    ops::delete_object(&env.store, &SystemClock, id).map_err(|e| format!("delete: {e:?}"))?;
    env.run("card delete").await?;
    let gone = env.over_jmap(kind, &uid).await?.is_none();
    println!("after card delete: gone over JMAP={gone}");
    if !gone {
        return Err("the card stayed on the server".into());
    }
    Ok(())
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_dav_write() {
    let url = var("NOMAILER_DEV_URL");
    let user = var("NOMAILER_DEV_USER");
    let password = var("NOMAILER_DEV_PASSWORD");
    tauri::async_runtime::block_on(async {
        let http = ReqwestHttp::new().unwrap();
        let dns = SystemDns::new();
        // Errors are shown by kind only: their text may name the server.
        let found = nomailer_backend_dav::find(&http, &dns, &user, Some(&host_of(&url)))
            .await
            .unwrap_or_else(|e| panic!("discovery: {:?}", e.kind()));
        let dav = nomailer_backend_dav::sign_in(&http, &found, &user, &user, &password)
            .await
            .unwrap_or_else(|e| panic!("sign-in: {:?}", e.kind()));
        let credentials = Credentials {
            username: user.clone(),
            password: password.clone(),
        };
        let jmap = JmapMailBackend::connect(http.clone(), &url, &credentials)
            .await
            .unwrap_or_else(|e| panic!("jmap: {:?}", e.kind()));
        let store = SqliteStore::open_in_memory().unwrap();
        let account = store
            .create_account(&NewAccount {
                name: "Calendars and contacts".into(),
                session_url: dav.session_url(),
                username: user.clone(),
            })
            .unwrap();
        let mut tag = [0u8; 6];
        OsRandom.fill_bytes(&mut tag);
        let tag: String = tag.iter().map(|b| format!("{b:02x}")).collect();
        let mut env = Env {
            http,
            jmap,
            dav,
            user,
            password,
            store,
            account,
            tag,
            uids: Vec::new(),
        };
        let mut outcome = calendars(&mut env).await;
        if outcome.is_ok() {
            outcome = contacts(&mut env).await;
        }
        env.clean_up().await;
        let left = env
            .jmap
            .list_collections(PimKind::Calendar)
            .await
            .map(|c| c.iter().filter(|c| c.name.contains(&env.tag)).count());
        println!("tagged calendars left after clean-up: {left:?}");
        if let Err(e) = outcome {
            panic!("{e}");
        }
    });
}
