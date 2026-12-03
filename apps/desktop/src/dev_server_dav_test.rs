//! CalDAV and CardDAV against the JMAP test server's DAV side (card p5-15,
//! slices 1 and 2), through the shell's real HTTP client and DNS, the DAV backend
//! and an in-memory SQLite store. Ignored by default; needs the same
//! variables as `dev_server_test`.
//!
//! Finds the server from the test account's address (and the JMAP host as
//! the mail server), signs in, syncs calendars and contacts, then creates a
//! tagged synthetic event and contact card over JMAP and checks that an
//! incremental DAV sync stores them, deletes them over JMAP and checks that
//! the next DAV sync removes them. The DAV side only reads. Prints
//! booleans, counts and timings only; deletes what it created, also after
//! a failed step. Sends no mail.

use std::time::Instant;

use nomailer_backend_dav::{DavAccount, DavAddress};
use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::pim::{PimBackend, PimKind, RemoteObjectId};
use nomailer_core::model::{AccountId, NewAccount};
use nomailer_core::pim::PimStore;
use nomailer_core::pim::sync::{PimSyncReport, sync_kind};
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

struct Env {
    http: ReqwestHttp,
    jmap: JmapMailBackend<ReqwestHttp>,
    dav: DavAddress,
    user: String,
    password: String,
    store: SqliteStore,
    account: AccountId,
    tag: String,
    created: Vec<(PimKind, String)>,
}

impl Env {
    async fn sync(&self, kind: PimKind) -> Result<PimSyncReport, String> {
        let mut backend = DavAccount::new(
            self.http.clone(),
            self.dav.clone(),
            &self.user,
            &self.password,
            SystemClock.now_unix_millis(),
        );
        sync_kind(&mut backend, &self.store, self.account, kind)
            .await
            .map_err(|e| format!("dav sync {}: {:?}", kind.as_str(), e.kind()))
    }

    /// How many stored objects of the kind carry the tag.
    fn tagged(&self, kind: PimKind) -> usize {
        let ids = self.store.remote_object_ids(self.account, kind).unwrap();
        self.store
            .objects_for_sync(self.account, kind, &ids, &[])
            .unwrap()
            .iter()
            .filter(|o| {
                let b = o.effective();
                let text = match kind {
                    PimKind::Calendar => b.get("title").and_then(Value::as_str),
                    PimKind::Contacts => b
                        .get("name")
                        .and_then(|n| n.get("full"))
                        .and_then(Value::as_str),
                };
                text.is_some_and(|t| t.contains(&self.tag))
            })
            .count()
    }

    async fn create_over_jmap(&mut self, kind: PimKind) -> Result<RemoteObjectId, String> {
        let collections = self
            .jmap
            .list_collections(kind)
            .await
            .map_err(|e| format!("jmap collections: {:?}", e.kind()))?;
        let target = collections
            .iter()
            .find(|c| c.is_default && c.may_write)
            .or_else(|| collections.iter().find(|c| c.may_write))
            .ok_or("no writable collection over JMAP")?
            .id
            .clone();
        let uid = format!("dav-{}-{}@example.test", kind.as_str(), self.tag);
        let body: Map<String, Value> = match kind {
            PimKind::Calendar => json!({
                "@type": "Event",
                "uid": uid,
                "title": format!("DAV check {}", self.tag),
                "start": "2026-12-24T09:00:00",
                "timeZone": "Etc/UTC",
                "duration": "PT1H",
            }),
            PimKind::Contacts => json!({
                "@type": "Card",
                "version": "1.0",
                "uid": uid,
                "name": { "full": format!("DAV check {}", self.tag) },
            }),
        }
        .as_object()
        .cloned()
        .unwrap_or_default();
        self.created.push((kind, uid));
        self.jmap
            .create_object(kind, &[target], &body, false)
            .await
            .map_err(|e| format!("jmap create {}: {:?}", kind.as_str(), e.kind()))
    }

    async fn clean_up(&mut self) {
        for (kind, uid) in self.created.clone() {
            if let Ok(Some(id)) = self.jmap.find_object(kind, &uid).await {
                let _ = self.jmap.destroy_object(kind, &id, false).await;
            }
        }
    }
}

async fn steps(env: &mut Env) -> Result<(), String> {
    let kinds = [PimKind::Calendar, PimKind::Contacts];
    for kind in kinds {
        let started = Instant::now();
        let r = env.sync(kind).await?;
        let collections = env.store.collections(env.account, kind).unwrap();
        let objects = env.store.remote_object_ids(env.account, kind).unwrap();
        println!(
            "first {}: supported={} full={} collections={} objects={} in {:?}",
            kind.as_str(),
            r.supported,
            r.full,
            collections.len(),
            objects.len(),
            started.elapsed()
        );
        if !r.supported || !r.full || collections.is_empty() {
            return Err(format!("{}: nothing synced", kind.as_str()));
        }
        if !collections.iter().any(|c| c.may_write) {
            return Err(format!("{}: no writable collection", kind.as_str()));
        }
    }

    let mut remote = Vec::new();
    for kind in kinds {
        remote.push((kind, env.create_over_jmap(kind).await?));
    }
    for kind in kinds {
        let started = Instant::now();
        let r = env.sync(kind).await?;
        let found = env.tagged(kind);
        println!(
            "after create {}: full={} stored={} removed={} tagged={} in {:?}",
            kind.as_str(),
            r.full,
            r.stored,
            r.removed,
            found,
            started.elapsed()
        );
        if found != 1 || r.full {
            return Err(format!(
                "{}: the new object did not arrive incrementally",
                kind.as_str()
            ));
        }
    }

    for (kind, id) in &remote {
        env.jmap
            .destroy_object(*kind, id, false)
            .await
            .map_err(|e| format!("jmap destroy: {:?}", e.kind()))?;
    }
    for kind in kinds {
        let r = env.sync(kind).await?;
        let found = env.tagged(kind);
        println!(
            "after delete {}: full={} removed={} tagged={}",
            kind.as_str(),
            r.full,
            r.removed,
            found
        );
        if found != 0 {
            return Err(format!("{}: the deleted object stayed", kind.as_str()));
        }
    }

    // Nothing new: one PROPFIND per kind, nothing stored.
    for kind in kinds {
        let started = Instant::now();
        let r = env.sync(kind).await?;
        println!(
            "unchanged {}: full={} stored={} removed={} in {:?}",
            kind.as_str(),
            r.full,
            r.stored,
            r.removed,
            started.elapsed()
        );
    }
    Ok(())
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_dav() {
    let url = var("NOMAILER_DEV_URL");
    let user = var("NOMAILER_DEV_USER");
    let password = var("NOMAILER_DEV_PASSWORD");
    tauri::async_runtime::block_on(async {
        let http = ReqwestHttp::new().unwrap();
        let dns = SystemDns::new();

        let started = Instant::now();
        // Errors are shown by kind only: their text may name the server.
        let found = nomailer_backend_dav::find(&http, &dns, &user, Some(&host_of(&url)))
            .await
            .unwrap_or_else(|e| panic!("discovery: {:?}", e.kind()));
        println!(
            "discovery: calendars={} contacts={} via={:?} google={} looked={} in {:?}",
            found.cal.is_some(),
            found.card.is_some(),
            found
                .cal
                .as_ref()
                .or(found.card.as_ref())
                .map(|c| c.via.as_str()),
            found.is_google(),
            found.looked.len(),
            started.elapsed()
        );
        assert!(!found.is_empty(), "no DAV server found");

        let wrong =
            nomailer_backend_dav::sign_in(&http, &found, &user, &user, "not-the-password").await;
        println!("wrong password refused: {}", wrong.is_err());
        assert!(wrong.is_err());

        let dav = nomailer_backend_dav::sign_in(&http, &found, &user, &user, &password)
            .await
            .unwrap_or_else(|e| panic!("sign-in: {:?}", e.kind()));
        println!(
            "sign-in: calendar home={} contacts home={}",
            dav.cal.is_some(),
            dav.card.is_some()
        );
        assert_eq!(DavAddress::parse(&dav.session_url()).as_ref(), Some(&dav));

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
            created: Vec::new(),
        };
        let outcome = steps(&mut env).await;
        env.clean_up().await;
        if let Err(e) = outcome {
            panic!("{e}");
        }
    });
}
