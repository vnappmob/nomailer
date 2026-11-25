//! Push over EventSource end to end against a JMAP test server (P1): the
//! shell's push loop holds the stream, and a message sent to the test
//! account itself reaches the store through the sync that the server's
//! state change starts. Ignored by default; needs the same variables as
//! `dev_server_test`. The message is deleted at the end.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::{Duration, Instant};

use nomailer_core::queue;
use nomailer_core::search;
use nomailer_core::shell::Clock;
use nomailer_core::sync::sync_account;
use nomailer_store_sqlite::SqliteStore;

use tauri::async_runtime::block_on;

use crate::dev_server_send_test::{Env, setup};
use crate::http::ReqwestHttp;
use crate::platform::{OsRandom, SystemClock};
use crate::push::{self, Host, OpenError, Stream};

/// The receiving side: its own store, synced only by the push loop.
struct TestHost {
    env: Mutex<Env>,
    http: ReqwestHttp,
    opened: AtomicUsize,
    syncs: Mutex<Vec<Instant>>,
}

impl Host for TestHost {
    fn exists(&self) -> bool {
        true
    }

    fn sync(&self, _kinds: nomailer_core::push::SyncKinds) {
        let mut env = self.env.lock().unwrap();
        let env = &mut *env;
        tauri::async_runtime::handle()
            .block_on(sync_account(&mut env.backend, &env.store, env.account))
            .unwrap();
        self.syncs.lock().unwrap().push(Instant::now());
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
        std::thread::sleep(Duration::from_millis(100));
    }
    start.elapsed()
}

#[test]
#[ignore = "needs a JMAP test server"]
fn dev_server_push_starts_a_sync() {
    let mut sender = block_on(setup(SqliteStore::open_in_memory().unwrap()));
    block_on(sender.cleanup());
    let receiver = block_on(setup(SqliteStore::open_in_memory().unwrap()));
    let tag = sender.tag.clone();
    let host = TestHost {
        env: Mutex::new(receiver),
        http: ReqwestHttp::new().unwrap(),
        opened: AtomicUsize::new(0),
        syncs: Mutex::new(Vec::new()),
    };
    let (signals, receive) = mpsc::channel();
    std::thread::scope(|scope| {
        let host = &host;
        scope.spawn(move || push::run(host, &receive));

        // The stream opens and the catch-up sync runs.
        wait_for("the stream", Duration::from_secs(30), || {
            host.opened.load(Ordering::SeqCst) == 1 && host.syncs.lock().unwrap().len() == 1
        });

        // A message to ourselves, sent by another connection.
        let draft =
            queue::create_draft(&sender.store, &OsRandom, &SystemClock, sender.account).unwrap();
        queue::send_draft(
            &sender.store,
            &SystemClock,
            draft,
            sender.content("push", "<p>Pushed.</p>"),
        )
        .unwrap();
        assert_eq!(block_on(sender.run()).done, 1);
        let sent = Instant::now();

        let found = |host: &TestHost| {
            let env = host.env.lock().unwrap();
            !search::local(&env.store, env.account, &tag, &Default::default())
                .unwrap()
                .is_empty()
        };
        let took = wait_for("the pushed message", Duration::from_secs(30), || {
            found(host)
        });
        let syncs = host.syncs.lock().unwrap().clone();
        eprintln!(
            "push: stored {} ms after sending, {} syncs",
            took.as_millis(),
            syncs.len()
        );
        // The message came with a sync started after sending, which only a
        // state change could start: the fallback sync is minutes away.
        assert!(syncs.iter().skip(1).any(|t| *t >= sent));
        assert_eq!(host.opened.load(Ordering::SeqCst), 1);

        // Stopping the app ends the loop at its next look at its messages.
        drop(signals);
    });
    block_on(SystemClock.sleep(Duration::from_secs(1)));
    block_on(sender.cleanup());
}
