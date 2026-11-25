//! PST import end to end against a JMAP test server, through the shell's
//! real HTTP client, the core's import job and a SQLite store in memory.
//! Ignored by default; needs the variables of `dev_server_test` and
//! `NOMAILER_DEV_PST=<file.pst>`.
//!
//! It imports every mail folder of the file into a new top-level folder
//! `nomailer-import-test-<time>`. With `NOMAILER_DEV_PST_STOP_AFTER=<n>` it
//! stops after `n` progress reports and resumes, and the first import call
//! after the resume has its response lost, so the resumed job must settle
//! that batch against the server without duplicates. At the end it compares
//! per-folder counts with the server's totals and deletes the folder with
//! its messages (unless `NOMAILER_DEV_PST_KEEP=1`). With
//! `NOMAILER_DEV_PST_MAX_MB=<n>` it imports only whole mail folders whose
//! converted messages fit in `n` MB together, for servers that limit uploads.
//!
//! It prints counts, sizes, timings and error classes only; folders are
//! named by a hash of their names (as in the PST library spike), so it may
//! run on real files under D23.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use nomailer_backend_jmap::{Credentials, JmapMailBackend};
use nomailer_core::backend::mail::RemoteMailboxId;
use nomailer_core::import::{
    self, ImportControl, ImportProgress, ImportSource, ImportStore, NewImportJob, RunEnd,
    SourceFolder, SourceItem,
};
use nomailer_core::model::NewAccount;
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use nomailer_core::shell::{Clock, HttpClient, Store};
use nomailer_core::sync::sync_account;
use nomailer_import_pst::{FolderKind, PstFile, fingerprint};
use nomailer_store_sqlite::SqliteStore;
use serde_json::json;

use crate::http::ReqwestHttp;
use crate::import::PstSource;
use crate::platform::SystemClock;

fn var(name: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| panic!("set {name}"))
}

/// The real client; can lose the response of the next `Email/import`.
#[derive(Clone)]
struct LossyHttp {
    inner: ReqwestHttp,
    lose_next_import: Arc<AtomicBool>,
}

impl HttpClient for LossyHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let imports = request
            .body
            .windows(b"Email/import".len())
            .any(|w| w == b"Email/import");
        let size = request.body.len();
        let response = match self.inner.send(request).await {
            Ok(r) => r,
            Err(e) => {
                eprintln!(
                    "http\terror\tbytes={size}\t{}",
                    if imports { "import" } else { "other" }
                );
                return Err(e);
            }
        };
        if response.status >= 300 {
            eprintln!("http\tstatus={}\tbytes={size}", response.status);
        }
        if imports && self.lose_next_import.swap(false, Ordering::SeqCst) {
            return Err(HttpError::Network("response lost (test)".into()));
        }
        Ok(response)
    }
}

struct Control {
    stop_after: Option<usize>,
    reports: RefCell<usize>,
    last: RefCell<Option<ImportProgress>>,
}

impl ImportControl for Control {
    fn stop_requested(&self) -> bool {
        self.stop_after.is_some_and(|n| *self.reports.borrow() >= n)
    }

    fn progress(&self, progress: &ImportProgress) {
        *self.reports.borrow_mut() += 1;
        *self.last.borrow_mut() = Some(progress.clone());
    }
}

/// Records what each message was sent with: Message-ID to (keywords,
/// received time).
struct Recording {
    inner: PstSource,
    sent: BTreeMap<String, (Vec<String>, Option<i64>)>,
}

impl ImportSource for Recording {
    fn items(&mut self, folder: &str) -> Result<Vec<String>, String> {
        self.inner.items(folder)
    }

    fn read(&mut self, item: &str) -> SourceItem {
        let read = self.inner.read(item);
        if let SourceItem::Mail(m) = &read {
            let mut keywords = m.keywords.clone();
            keywords.sort();
            self.sent
                .insert(m.message_id.clone(), (keywords, m.received_at));
        }
        read
    }
}

/// The spike's folder label: FNV-1a 64 of the name, top 32 bits.
fn label(name: &str) -> String {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in name.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{:08x}", h >> 32)
}

#[test]
#[ignore = "needs a JMAP test server and a PST file"]
fn dev_server_import_pst() {
    let url = var("NOMAILER_DEV_URL");
    let credentials = Credentials {
        username: var("NOMAILER_DEV_USER"),
        password: var("NOMAILER_DEV_PASSWORD"),
    };
    let path = std::path::PathBuf::from(var("NOMAILER_DEV_PST"));
    let stop_after: Option<usize> = std::env::var("NOMAILER_DEV_PST_STOP_AFTER")
        .ok()
        .and_then(|v| v.parse().ok());
    let keep = std::env::var("NOMAILER_DEV_PST_KEEP").is_ok_and(|v| v == "1");

    let pst = PstFile::open(&path).unwrap();
    let folders = pst.folders().unwrap();
    let labels: BTreeMap<String, String> = {
        let mut out = BTreeMap::new();
        for f in &folders {
            let own = label(&f.name);
            let path = match f.parent.and_then(|p| out.get(&p.to_string()).cloned()) {
                Some(parent) => format!("{parent}/{own}"),
                None => own,
            };
            out.insert(f.id.to_string(), path);
        }
        out
    };
    // With a budget, whole mail folders are chosen in tree order while
    // their converted size fits, so per-folder counts stay comparable.
    let budget: Option<u64> = std::env::var("NOMAILER_DEV_PST_MAX_MB")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
        .map(|mb| mb * 1024 * 1024);
    let mut chosen: Option<std::collections::BTreeSet<u32>> = None;
    if let Some(budget) = budget {
        let mut set = std::collections::BTreeSet::new();
        let mut used = 0u64;
        let mut scan = PstSource::new(PstFile::open(&path).unwrap(), 0);
        for f in folders
            .iter()
            .filter(|f| f.kind == FolderKind::Mail && f.items > 0)
        {
            let mut bytes = 0u64;
            for item in scan.items(&f.id.to_string()).unwrap_or_default() {
                if let SourceItem::Mail(m) = scan.read(&item) {
                    bytes += m.raw.len() as u64;
                }
                if used + bytes > budget {
                    break;
                }
            }
            if used + bytes <= budget {
                used += bytes;
                set.insert(f.id);
            }
        }
        println!("subset\tfolders={}\tconverted_bytes={used}", set.len());
        chosen = Some(set);
    }
    let source_folders: Vec<SourceFolder> = folders
        .iter()
        .map(|f| SourceFolder {
            key: f.id.to_string(),
            parent: f.parent.map(|p| p.to_string()),
            name: f.name.clone(),
            items: f.items,
            selected: f.kind == FolderKind::Mail
                && chosen.as_ref().is_none_or(|c| c.contains(&f.id)),
            kind: nomailer_core::import::FolderKind::Mail,
        })
        .collect();
    let print = fingerprint(&path).unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    let mail_items: u32 = folders
        .iter()
        .filter(|f| f.kind == FolderKind::Mail)
        .map(|f| f.mail_items)
        .sum();
    println!(
        "file\tbytes={size}\tfolders={}\tmail_folders={}\titems={}\tmail_items={mail_items}",
        folders.len(),
        source_folders.iter().filter(|f| f.selected).count(),
        folders.iter().map(|f| f.items).sum::<u32>()
    );
    let mut source = Recording {
        inner: PstSource::new(pst, print),
        sent: BTreeMap::new(),
    };

    tauri::async_runtime::block_on(async {
        let lose = Arc::new(AtomicBool::new(false));
        let http = LossyHttp {
            inner: ReqwestHttp::new().unwrap(),
            lose_next_import: Arc::clone(&lose),
        };
        let mut backend = JmapMailBackend::connect(http, &url, &credentials)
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
        let target = format!("nomailer-import-test-{}", SystemClock.now_unix_millis());
        let job = import::create_job(
            &store,
            SystemClock.now_unix_millis(),
            &NewImportJob {
                account,
                locator: "test".into(),
                name: "test.pst".into(),
                size,
                fingerprint: format!("{print:016x}"),
                target,
                calendar_target: None,
                contacts_target: None,
            },
            &source_folders,
        )
        .unwrap();

        let started = SystemClock.now_unix_millis();
        let first = Control {
            stop_after,
            reports: RefCell::new(0),
            last: RefCell::new(None),
        };
        let mut end = import::run(&mut backend, &store, &mut source, &SystemClock, &first, job)
            .await
            .unwrap();
        if end == RunEnd::Stopped {
            let p = first.last.borrow().clone().unwrap();
            println!(
                "stopped\tafter_ms={}\tdone={}\tfailed={}\tskipped={}",
                SystemClock.now_unix_millis() - started,
                p.done,
                p.failed,
                p.skipped
            );
            lose.store(true, Ordering::SeqCst);
            let second = Control {
                stop_after: None,
                reports: RefCell::new(0),
                last: RefCell::new(None),
            };
            end = import::run(
                &mut backend,
                &store,
                &mut source,
                &SystemClock,
                &second,
                job,
            )
            .await
            .unwrap();
            assert!(!lose.load(Ordering::SeqCst), "a response was lost");
        }
        let elapsed = SystemClock.now_unix_millis() - started;
        assert_eq!(end, RunEnd::Done);

        sync_account(&mut backend, &store, account).await.unwrap();
        let report = import::report(&store, job).unwrap();
        let job_folders = store.import_folders(job).unwrap();
        let mut classes: BTreeMap<(String, String), u32> = BTreeMap::new();
        let (mut done, mut failed, mut skipped, mut mismatched) = (0, 0, 0, 0);
        println!("# folder\tsource_items\tdone\tskipped\tfailed\twaiting\tserver_total");
        for (row, folder) in report.folders.iter().zip(&job_folders) {
            let c = row.counts;
            done += c.done;
            failed += c.failed;
            skipped += c.skipped;
            if row.selected && row.server_total != Some(c.done) {
                mismatched += 1;
            }
            for (state, class, n) in &row.classes {
                *classes.entry((state.clone(), class.clone())).or_default() += n;
            }
            println!(
                "{}\t{}\t{}\t{}\t{}\t{}\t{}",
                labels.get(&folder.key).cloned().unwrap_or_default(),
                row.source_items,
                c.done,
                c.skipped,
                c.failed,
                c.pending + c.in_flight,
                row.server_total.map_or("-".into(), |t| t.to_string())
            );
        }
        for ((state, class), n) in &classes {
            println!("class\t{state}\t{class}\t{n}");
        }
        println!(
            "total\tdone={done}\tfailed={failed}\tskipped={skipped}\tfolders_mismatched={mismatched}\tms={elapsed}"
        );

        // Keywords and received times as stored by the server.
        let account_id = backend.client().session().account_id.clone();
        let (mut checked, mut keyword_diffs, mut time_diffs, mut unknown) = (0, 0, 0, 0);
        for folder in job_folders.iter().filter(|f| f.selected) {
            let Some(mailbox) = &folder.mailbox else {
                continue;
            };
            let mut position = 0;
            loop {
                let result = backend
                    .client()
                    .call(&[
                        (
                            "Email/query",
                            json!({ "accountId": account_id, "filter": { "inMailbox": mailbox.0 },
                                    "position": position, "limit": 500 }),
                        ),
                        (
                            "Email/get",
                            json!({ "accountId": account_id,
                                    "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
                                    "properties": ["messageId", "keywords", "receivedAt"] }),
                        ),
                    ])
                    .await
                    .unwrap();
                let list = result[1].as_ref().unwrap()["list"]
                    .as_array()
                    .unwrap()
                    .clone();
                if list.is_empty() {
                    break;
                }
                position += list.len();
                for email in list {
                    checked += 1;
                    let id = email["messageId"][0]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned();
                    let Some((keywords, received)) = source.sent.get(&id) else {
                        unknown += 1;
                        continue;
                    };
                    let mut on_server: Vec<String> = email["keywords"]
                        .as_object()
                        .map(|o| o.keys().cloned().collect())
                        .unwrap_or_default();
                    // The reference server adds these by itself.
                    on_server.retain(|k| k != "$hasattachment" && k != "$hasnoattachment");
                    on_server.sort();
                    if &on_server != keywords {
                        if keyword_diffs < 3 {
                            println!("keywords\tsent={keywords:?}\tserver={on_server:?}");
                        }
                        keyword_diffs += 1;
                    }
                    let expected = received.map(nomailer_backend_jmap::backend::format_utc_date);
                    if expected.is_some() && email["receivedAt"].as_str() != expected.as_deref() {
                        time_diffs += 1;
                    }
                }
            }
        }
        println!(
            "server_check\temails={checked}\tkeywords_differ={keyword_diffs}\treceived_at_differ={time_diffs}\tunknown_message_id={unknown}"
        );

        if !keep {
            // Children first, with their messages.
            let ids: Vec<RemoteMailboxId> = job_folders
                .iter()
                .rev()
                .filter_map(|f| f.mailbox.clone())
                .collect();
            for id in ids {
                let result = backend
                    .client()
                    .call(&[(
                        "Mailbox/set",
                        json!({
                            "accountId": account_id,
                            "destroy": [id.0],
                            "onDestroyRemoveEmails": true,
                        }),
                    )])
                    .await
                    .unwrap();
                let value = result.into_iter().next().unwrap().unwrap();
                assert!(
                    value.get("notDestroyed").is_none_or(
                        |n| n.is_null() || n.as_object().is_some_and(serde_json::Map::is_empty)
                    ),
                    "a test folder was not deleted"
                );
            }
            println!("cleanup\tdeleted the test folders and their messages");
        }
        assert_eq!(mismatched, 0, "server totals differ from imported counts");
    });
}
