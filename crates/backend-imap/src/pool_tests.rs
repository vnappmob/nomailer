//! The session pool and the account's use of it (card p5-06), against
//! scripted servers: a session is reused, a dropped one is replaced, an
//! unhealthy one is not given back, and the pool keeps to its limits.

use std::collections::VecDeque;
use std::io;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use nomailer_core::backend::mail::{MailBackend, MailError, RemoteEmailId};
use nomailer_core::shell::{Clock, Random};

use crate::mock::MockStream;
use crate::pool::{PoolLimits, SessionPool};
use crate::{
    AccountAddress, Endpoint, ImapAccount, ImapMailBackend, ImapSettings, StreamConnector,
};

const USER: &str = "user@example.test";
const PASSWORD: &str = "test-password";

/// Hands out one scripted server per connection, in order, and counts the
/// connections.
#[derive(Clone, Default)]
struct SeqConnector {
    streams: Arc<Mutex<VecDeque<MockStream>>>,
    opened: Arc<AtomicUsize>,
}

impl SeqConnector {
    fn new(streams: &[&MockStream]) -> Self {
        Self {
            streams: Arc::new(Mutex::new(streams.iter().map(|s| (*s).clone()).collect())),
            opened: Arc::default(),
        }
    }

    fn opened(&self) -> usize {
        self.opened.load(Ordering::SeqCst)
    }

    fn next(&self) -> io::Result<MockStream> {
        self.opened.fetch_add(1, Ordering::SeqCst);
        self.streams
            .lock()
            .unwrap()
            .pop_front()
            .ok_or_else(|| io::ErrorKind::ConnectionRefused.into())
    }
}

impl StreamConnector for SeqConnector {
    type Plain = MockStream;
    type Stream = MockStream;

    async fn connect_tls(&self, _endpoint: &Endpoint) -> io::Result<MockStream> {
        self.next()
    }

    async fn connect_plain(&self, _endpoint: &Endpoint) -> io::Result<MockStream> {
        self.next()
    }

    async fn start_tls(&self, plain: MockStream, _host: &str) -> io::Result<MockStream> {
        Ok(plain)
    }
}

struct Fixed;
impl Random for Fixed {
    fn fill_bytes(&self, buf: &mut [u8]) {
        buf.fill(7);
    }
}
impl Clock for Fixed {
    fn now_unix_millis(&self) -> i64 {
        1_795_338_300_000
    }
    async fn sleep(&self, _duration: Duration) {}
}

fn settings() -> ImapSettings {
    ImapSettings {
        address: AccountAddress::parse(
            "imaps://imap.example.test/?smtp=submissions://smtp.example.test&address=user%40example.test",
        )
        .unwrap(),
        user: USER.into(),
        credential: crate::Credential::Password(PASSWORD.into()),
        name: None,
    }
}

fn body(uid: u32) -> RemoteEmailId {
    RemoteEmailId(format!("1700000001.{uid}.INBOX"))
}

type Account = ImapAccount<SeqConnector, Fixed, Fixed>;

async fn pooled(connector: &SeqConnector, pool: &SessionPool<MockStream>, now: Instant) -> Account {
    ImapAccount::connect_pooled_at(
        connector.clone(),
        settings(),
        Fixed,
        Fixed,
        pool.clone(),
        now,
    )
    .await
    .unwrap()
}

async fn session(transcript: &str) -> (ImapMailBackend<MockStream>, MockStream) {
    let mock = MockStream::from_transcript(transcript);
    let backend = ImapMailBackend::login(
        mock.clone(),
        USER,
        &crate::Credential::Password(PASSWORD.into()),
    )
    .await
    .unwrap();
    (backend, mock)
}

#[tokio::test]
async fn a_dropped_account_gives_its_session_to_the_next_one() {
    let server = MockStream::from_transcript(include_str!("../fixtures/pool-session.imap"));
    let connector = SeqConnector::new(&[&server]);
    let pool = SessionPool::new(PoolLimits::default());
    let now = Instant::now();

    let mut first = pooled(&connector, &pool, now).await;
    assert!(!first.reused());
    assert!(
        first
            .fetch_raw(&body(5))
            .await
            .unwrap()
            .ends_with(b"First.\r\n")
    );
    drop(first);
    assert_eq!(pool.idle_count(), 1);

    // No login and no SELECT: INBOX is still selected.
    let mut second = pooled(&connector, &pool, now + Duration::from_secs(1)).await;
    assert!(second.reused());
    assert!(second.supports_idle());
    assert!(
        second
            .fetch_raw(&body(4))
            .await
            .unwrap()
            .ends_with(b"Second.\r\n")
    );
    drop(second);
    assert_eq!(connector.opened(), 1);
    assert_eq!(pool.idle_count(), 1);
    assert!(server.remaining().is_empty());
}

#[tokio::test]
async fn a_read_on_a_dropped_pooled_session_is_repeated_on_a_new_connection() {
    let old = MockStream::from_transcript(include_str!("../fixtures/pool-session.imap"));
    let new = MockStream::from_transcript(include_str!("../fixtures/pool-fresh.imap"));
    let connector = SeqConnector::new(&[&old, &new]);
    let pool = SessionPool::new(PoolLimits::default());
    let now = Instant::now();

    let mut first = pooled(&connector, &pool, now).await;
    first.fetch_raw(&body(5)).await.unwrap();
    drop(first);
    // The server or a router drops the waiting connection.
    old.close();

    let mut second = pooled(&connector, &pool, now + Duration::from_secs(1)).await;
    assert!(second.reused());
    let raw = second.fetch_raw(&body(4)).await.unwrap();
    assert!(raw.ends_with(b"Second.\r\n"));
    assert!(!second.reused());
    drop(second);
    assert_eq!(connector.opened(), 2);
    // The new, healthy session waits for the next operation.
    assert_eq!(pool.idle_count(), 1);
    assert!(new.remaining().is_empty());
}

#[tokio::test]
async fn a_long_idle_session_that_fails_noop_is_replaced() {
    let old = MockStream::from_transcript(include_str!("../fixtures/pool-session.imap"));
    let new = MockStream::from_transcript(include_str!("../fixtures/pool-fresh.imap"));
    let connector = SeqConnector::new(&[&old, &new]);
    let limits = PoolLimits::default();
    let pool = SessionPool::new(limits);
    let now = Instant::now();

    let mut first = pooled(&connector, &pool, now).await;
    first.fetch_raw(&body(5)).await.unwrap();
    drop(first);
    old.close();

    // The returned session is stamped with the real time; ask later than
    // the check limit from then.
    let later = Instant::now() + limits.check_after + Duration::from_secs(1);
    let mut second = pooled(&connector, &pool, later).await;
    assert!(
        !second.reused(),
        "the NOOP failed, so a new connection was made"
    );
    second.fetch_raw(&body(4)).await.unwrap();
    assert_eq!(connector.opened(), 2);
    assert!(new.remaining().is_empty());
}

#[tokio::test]
async fn a_session_whose_command_failed_is_not_given_back() {
    let server = MockStream::from_transcript(include_str!("../fixtures/pool-session.imap"));
    let connector = SeqConnector::new(&[&server]);
    let pool = SessionPool::new(PoolLimits::default());

    let mut account = pooled(&connector, &pool, Instant::now()).await;
    server.close();
    // A new connection is not repeated for a session that was not reused.
    assert!(matches!(
        account.fetch_raw(&body(5)).await,
        Err(MailError::Network(_))
    ));
    drop(account);
    assert_eq!(pool.idle_count(), 0);
    assert_eq!(connector.opened(), 1);
}

#[tokio::test]
async fn the_pool_keeps_at_most_max_idle_sessions() {
    let limits = PoolLimits {
        max_idle: 2,
        ..PoolLimits::default()
    };
    let pool = SessionPool::new(limits);
    let t0 = Instant::now();
    for _ in 0..2 {
        let (s, _) = session(include_str!("../fixtures/pool-logout.imap")).await;
        assert!(pool.put(s, t0).is_none());
    }
    let (s, _) = session(include_str!("../fixtures/pool-logout.imap")).await;
    assert!(pool.put(s, t0).is_some(), "a third session is handed back");
    assert_eq!(pool.idle_count(), 2);

    let (taken, expired) = pool.take(t0 + Duration::from_secs(1));
    assert!(expired.is_empty());
    assert!(!taken.unwrap().check, "fresh sessions are not checked");
    let (taken, _) = pool.take(t0 + limits.check_after + Duration::from_secs(1));
    assert!(
        taken.unwrap().check,
        "a session that waited long is checked"
    );
    assert_eq!(pool.idle_count(), 0);
}

#[tokio::test]
async fn expired_sessions_are_logged_out() {
    let limits = PoolLimits::default();
    let pool = SessionPool::new(limits);
    let t0 = Instant::now();
    let (a, a_server) = session(include_str!("../fixtures/pool-logout.imap")).await;
    let (b, b_server) = session(include_str!("../fixtures/pool-logout.imap")).await;
    assert!(pool.put(a, t0).is_none());
    let late = t0 + limits.idle_close;
    assert!(pool.put(b, late).is_none());

    // Only the first has waited longer than the limit.
    assert_eq!(pool.close_idle(late + Duration::from_secs(1)).await, 1);
    assert!(a_server.remaining().is_empty());
    assert_eq!(b_server.remaining().len(), 1);
    assert_eq!(pool.idle_count(), 1);

    // Taking from the pool also drops what expired.
    let (taken, expired) = pool.take(late + limits.idle_close + Duration::from_secs(1));
    assert!(taken.is_none());
    assert_eq!(expired.len(), 1);

    let (c, c_server) = session(include_str!("../fixtures/pool-logout.imap")).await;
    assert!(pool.put(c, t0).is_none());
    pool.close_all().await;
    assert!(c_server.remaining().is_empty());
    assert_eq!(pool.idle_count(), 0);
}
