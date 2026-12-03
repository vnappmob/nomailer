use std::cell::{Cell, RefCell};
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::pin::pin;
use std::task::Poll;

use nomailer_backend_imap::sign_in::MICROSOFT;
use nomailer_core::shell::http::HttpResponse;
use nomailer_core::shell::secrets::SecretError;

use super::*;

fn run<F: Future>(f: F) -> F::Output {
    tauri::async_runtime::block_on(f)
}

/// Polls two futures until both are ready, on one thread.
async fn join<A: Future, B: Future>(a: A, b: B) -> (A::Output, B::Output) {
    let mut a = pin!(a);
    let mut b = pin!(b);
    let (mut ra, mut rb) = (None, None);
    std::future::poll_fn(|cx| {
        if ra.is_none()
            && let Poll::Ready(v) = a.as_mut().poll(cx)
        {
            ra = Some(v);
        }
        if rb.is_none()
            && let Poll::Ready(v) = b.as_mut().poll(cx)
        {
            rb = Some(v);
        }
        if ra.is_some() && rb.is_some() {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    })
    .await;
    (ra.expect("ready"), rb.expect("ready"))
}

// --- The listener ---------------------------------------------------------

/// Sends `request` to the listener and returns the whole answer.
async fn ask(port: u16, request: &[u8]) -> String {
    let mut s = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    // A refused oversized request may close the connection mid-write.
    let _ = s.write_all(request).await;
    let _ = s.shutdown().await;
    let mut answer = Vec::new();
    let _ = s.read_to_end(&mut answer).await;
    String::from_utf8_lossy(&answer).into_owned()
}

fn get(target: &str) -> Vec<u8> {
    format!("GET {target} HTTP/1.1\r\nHost: localhost\r\n\r\n").into_bytes()
}

/// Starts a listener for state `s1` and returns its port, its result and
/// the cancel switch.
async fn listener(
    timeout: Duration,
) -> (
    u16,
    tauri::async_runtime::JoinHandle<Served>,
    oneshot::Sender<()>,
) {
    let l = Loopback::bind().await.unwrap();
    let port = l.port();
    assert_eq!(l.redirect_uri(), format!("http://localhost:{port}"));
    let (cancel, cancelled) = oneshot::channel();
    let served = tauri::async_runtime::spawn(l.serve("s1".into(), timeout, cancelled));
    (port, served, cancel)
}

#[test]
fn the_matching_state_brings_the_code_and_the_done_page() {
    run(async {
        let (port, served, _cancel) = listener(SIGN_IN_TIMEOUT).await;
        let answer = ask(port, &get("/?code=c-1&state=s1&session_state=x")).await;
        assert!(answer.starts_with("HTTP/1.1 200 OK"));
        assert!(answer.contains("You\u{2019}re signed in"));
        assert!(answer.contains("Cache-Control: no-store"));
        assert!(answer.contains("Referrer-Policy: no-referrer"));
        assert!(answer.contains("default-src 'none'"));
        assert!(!answer.contains("<script"));
        assert!(!answer.contains("c-1"));
        assert_eq!(served.await.unwrap(), Served::Code("c-1".into()));
    });
}

#[test]
fn other_requests_get_the_failure_page_and_do_not_end_the_sign_in() {
    run(async {
        let (port, served, _cancel) = listener(SIGN_IN_TIMEOUT).await;
        for request in [
            get("/?code=c-x&state=other"),
            get("/?code=c-x"),
            get("/favicon.ico"),
            get("/callback?code=c-x&state=s1"),
            b"POST /?code=c-x&state=s1 HTTP/1.1\r\n\r\n".to_vec(),
            b"GET /?code=c-x&state=s1 HTTP/1.1\r\nX: ".to_vec(),
        ] {
            let answer = ask(port, &request).await;
            assert!(answer.contains("Sign-in didn\u{2019}t finish"), "{answer}");
        }
        // An oversized request is closed without an answer that counts.
        let mut big = b"GET /?code=c-x&state=s1 HTTP/1.1\r\nX: ".to_vec();
        big.extend(std::iter::repeat_n(b'a', REQUEST_MAX + 10));
        big.extend_from_slice(b"\r\n\r\n");
        let answer = ask(port, &big).await;
        assert!(!answer.contains("200 OK"));
        // The real answer still completes the sign-in.
        ask(port, &get("/?code=c-2&state=s1")).await;
        assert_eq!(served.await.unwrap(), Served::Code("c-2".into()));
    });
}

#[test]
fn the_providers_error_ends_the_sign_in() {
    run(async {
        let (port, served, _cancel) = listener(SIGN_IN_TIMEOUT).await;
        let answer = ask(
            port,
            &get("/?error=access_denied&error_description=AADSTS65004%3A+x&state=s1"),
        )
        .await;
        assert!(answer.starts_with("HTTP/1.1 400"));
        assert!(!answer.contains("AADSTS65004"));
        let Served::Error(e) = served.await.unwrap() else {
            panic!("not an error");
        };
        assert_eq!(e.error, "access_denied");
    });
}

#[test]
fn the_sign_in_times_out_and_can_be_cancelled() {
    run(async {
        let (port, served, _cancel) = listener(Duration::from_millis(200)).await;
        assert_eq!(served.await.unwrap(), Served::TimedOut);
        // The listener is closed afterwards.
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());

        let (_port, served, cancel) = listener(SIGN_IN_TIMEOUT).await;
        cancel.send(()).unwrap();
        assert_eq!(served.await.unwrap(), Served::Cancelled);
    });
}

#[test]
fn a_silent_connection_does_not_hold_the_listener() {
    run(async {
        let (port, served, _cancel) = listener(SIGN_IN_TIMEOUT).await;
        let _idle = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
        ask(port, &get("/?code=c-3&state=s1")).await;
        assert_eq!(served.await.unwrap(), Served::Code("c-3".into()));
    });
}

#[test]
fn a_flood_of_connections_is_bounded() {
    run(async {
        let (port, served, _cancel) = listener(SIGN_IN_TIMEOUT).await;
        let mut idle = Vec::new();
        for _ in 0..CONNECTIONS_MAX {
            idle.push(TcpStream::connect(("127.0.0.1", port)).await.unwrap());
        }
        // Let the listener accept them all.
        tokio::time::sleep(Duration::from_millis(300)).await;
        // One more is closed without an answer.
        assert_eq!(ask(port, &get("/?code=c-9&state=s1")).await, "");
        drop(idle);
        tokio::time::sleep(Duration::from_millis(300)).await;
        // Closed connections free their places.
        assert!(
            ask(port, &get("/?code=c-4&state=s1"))
                .await
                .starts_with("HTTP/1.1 200")
        );
        assert_eq!(served.await.unwrap(), Served::Code("c-4".into()));
    });
}

#[test]
fn request_lines_are_read_strictly() {
    assert_eq!(request_query("GET /?a=1 HTTP/1.1\r\nHost: x"), Some("a=1"));
    assert_eq!(request_query("GET / HTTP/1.1"), Some(""));
    assert_eq!(request_query("GET /x?a=1 HTTP/1.1"), None);
    assert_eq!(request_query("HEAD /?a=1 HTTP/1.1"), None);
    assert_eq!(request_query("GET /?a=1 HTTP/1.1 extra"), None);
    assert_eq!(request_query("GET /?a=1"), None);
}

// --- Fakes ------------------------------------------------------------------

struct FakeRandom(Cell<u8>);

impl Random for FakeRandom {
    fn fill_bytes(&self, buf: &mut [u8]) {
        for b in buf {
            self.0.set(self.0.get().wrapping_add(1));
            *b = self.0.get();
        }
    }
}

struct At(Cell<i64>);

impl Clock for At {
    fn now_unix_millis(&self) -> i64 {
        self.0.get()
    }
    async fn sleep(&self, _duration: Duration) {}
}

#[derive(Default)]
struct Secrets {
    items: RefCell<HashMap<String, String>>,
    refuse_set: bool,
}

impl SecretStore for Secrets {
    async fn get(&self, key: &str) -> Result<Option<String>, SecretError> {
        Ok(self.items.borrow().get(key).cloned())
    }
    async fn set(&self, key: &str, secret: &str) -> Result<(), SecretError> {
        if self.refuse_set {
            return Err(SecretError::Unavailable("denied".into()));
        }
        self.items.borrow_mut().insert(key.into(), secret.into());
        Ok(())
    }
    async fn delete(&self, key: &str) -> Result<(), SecretError> {
        self.items.borrow_mut().remove(key);
        Ok(())
    }
}

/// A token endpoint with scripted answers; records the request bodies.
#[derive(Default)]
struct Endpoint {
    answers: RefCell<VecDeque<Result<(u16, String), HttpError>>>,
    bodies: RefCell<Vec<String>>,
}

impl Endpoint {
    fn with(answers: Vec<Result<(u16, &str), HttpError>>) -> Self {
        Self {
            answers: RefCell::new(
                answers
                    .into_iter()
                    .map(|a| a.map(|(s, b)| (s, b.to_owned())))
                    .collect(),
            ),
            bodies: RefCell::default(),
        }
    }
}

impl HttpClient for Endpoint {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        assert_eq!(request.method, "POST");
        assert_eq!(request.url, "https://login.example.test/token");
        self.bodies
            .borrow_mut()
            .push(String::from_utf8(request.body).unwrap());
        // Lets a second caller run while this one waits for the answer.
        tokio::task::yield_now().await;
        let (status, body) = self.answers.borrow_mut().pop_front().expect("an answer")?;
        Ok(HttpResponse {
            status,
            headers: vec![],
            body: body.into_bytes(),
        })
    }
}

fn client() -> Client<'static> {
    Client {
        provider: &MICROSOFT,
        client_id: "client-1",
        token_url: "https://login.example.test/token",
    }
}

const KEY: &str = "account-7";

fn tokens(access: &str, refresh: Option<&str>) -> String {
    match refresh {
        Some(r) => format!(
            r#"{{"token_type":"Bearer","access_token":"{access}","refresh_token":"{r}","expires_in":3600}}"#
        ),
        None => format!(r#"{{"token_type":"Bearer","access_token":"{access}","expires_in":3600}}"#),
    }
}

fn secrets_with(refresh: &str) -> Secrets {
    let s = Secrets::default();
    s.items.borrow_mut().insert(KEY.into(), refresh.into());
    s
}

// --- The code exchange --------------------------------------------------------

#[test]
fn the_code_exchange_sends_the_verifier_and_reads_the_tokens() {
    let http = Endpoint::with(vec![Ok((200, &tokens("a-1", Some("r-1"))))]);
    let t = run(exchange_code(
        &http,
        &client(),
        "code-1",
        "http://localhost:4000",
        "verifier-1",
    ))
    .unwrap();
    assert_eq!(t.access_token, "a-1");
    assert_eq!(t.refresh_token.as_deref(), Some("r-1"));
    let body = &http.bodies.borrow()[0];
    assert!(body.contains("grant_type=authorization_code"));
    assert!(body.contains("code=code-1"));
    assert!(body.contains("code_verifier=verifier-1"));
    assert!(body.contains("client_id=client-1"));
    assert!(body.contains("redirect_uri=http%3A%2F%2Flocalhost%3A4000"));
    assert!(!body.contains("client_secret"));
}

// --- The token cache ----------------------------------------------------------

#[test]
fn a_fresh_token_is_reused_and_a_near_expiry_one_renewed() {
    let cache = TokenCache::default();
    let clock = At(Cell::new(1_000_000));
    let secrets = secrets_with("r-0");
    let http = Endpoint::with(vec![
        Ok((200, &tokens("a-1", None))),
        Ok((200, &tokens("a-2", None))),
        Ok((200, &tokens("a-3", None))),
    ]);
    let get = || run(cache.access_token(7, KEY, &secrets, &http, &clock, &client(), None));
    assert_eq!(get().unwrap(), "a-1");
    assert_eq!(get().unwrap(), "a-1");
    assert_eq!(http.bodies.borrow().len(), 1);
    assert!(http.bodies.borrow()[0].contains("grant_type=refresh_token"));
    assert!(http.bodies.borrow()[0].contains("refresh_token=r-0"));
    // Inside the last five minutes of the hour.
    clock.0.set(1_000_000 + 56 * 60 * 1000);
    assert_eq!(get().unwrap(), "a-2");
    assert_eq!(http.bodies.borrow().len(), 2);
    // Forgetting drops it.
    cache.forget(7);
    assert_eq!(get().unwrap(), "a-3");
}

#[test]
fn a_rotated_refresh_token_is_stored_and_a_refused_write_keeps_the_old() {
    let clock = At(Cell::new(0));
    let secrets = secrets_with("r-0");
    let http = Endpoint::with(vec![Ok((200, &tokens("a-1", Some("r-1"))))]);
    run(TokenCache::default().access_token(7, KEY, &secrets, &http, &clock, &client(), None))
        .unwrap();
    assert_eq!(secrets.items.borrow()[KEY], "r-1");

    let mut secrets = secrets_with("r-0");
    secrets.refuse_set = true;
    let http = Endpoint::with(vec![Ok((200, &tokens("a-2", Some("r-2"))))]);
    let token =
        run(TokenCache::default().access_token(7, KEY, &secrets, &http, &clock, &client(), None));
    assert_eq!(token.unwrap(), "a-2", "the access token is still usable");
    assert_eq!(secrets.items.borrow()[KEY], "r-0");
}

#[test]
fn concurrent_callers_share_one_renewal() {
    let cache = TokenCache::default();
    let clock = At(Cell::new(0));
    let secrets = secrets_with("r-0");
    let http = Endpoint::with(vec![Ok((200, &tokens("a-1", Some("r-1"))))]);
    let (a, b) = run(join(
        cache.access_token(7, KEY, &secrets, &http, &clock, &client(), None),
        cache.access_token(7, KEY, &secrets, &http, &clock, &client(), None),
    ));
    assert_eq!((a.unwrap(), b.unwrap()), ("a-1".into(), "a-1".into()));
    assert_eq!(http.bodies.borrow().len(), 1);
}

#[test]
fn a_refused_token_is_renewed_once_even_before_expiry() {
    let cache = TokenCache::default();
    let clock = At(Cell::new(0));
    let secrets = secrets_with("r-0");
    let http = Endpoint::with(vec![
        Ok((200, &tokens("a-1", None))),
        Ok((200, &tokens("a-2", None))),
    ]);
    let t1 = run(cache.access_token(7, KEY, &secrets, &http, &clock, &client(), None)).unwrap();
    let t2 =
        run(cache.access_token(7, KEY, &secrets, &http, &clock, &client(), Some(&t1))).unwrap();
    assert_eq!(t2, "a-2");
    // A second caller that saw the same refusal gets the renewed token
    // without another request.
    let t3 =
        run(cache.access_token(7, KEY, &secrets, &http, &clock, &client(), Some(&t1))).unwrap();
    assert_eq!(t3, "a-2");
    assert_eq!(http.bodies.borrow().len(), 2);
}

#[test]
fn renewal_failures_map_to_sign_in_again_or_network() {
    let clock = At(Cell::new(0));
    let secrets = secrets_with("r-0");
    let fail = |answer: Result<(u16, &str), HttpError>| {
        let http = Endpoint::with(vec![answer]);
        run(TokenCache::default().access_token(7, KEY, &secrets, &http, &clock, &client(), None))
            .unwrap_err()
    };
    assert_eq!(
        fail(Ok((
            400,
            r#"{"error":"invalid_grant","error_description":"AADSTS70008: expired","error_codes":[70008]}"#
        ))),
        MailError::Authentication
    );
    assert_eq!(
        fail(Ok((
            400,
            r#"{"error":"interaction_required","error_codes":[50076]}"#
        ))),
        MailError::Authentication
    );
    assert!(matches!(fail(Ok((503, "busy"))), MailError::Network(_)));
    assert!(matches!(
        fail(Err(HttpError::Network("connect".into()))),
        MailError::Network(_)
    ));
    assert!(matches!(
        fail(Err(HttpError::Timeout)),
        MailError::Network(_)
    ));
    assert!(matches!(
        fail(Ok((400, r#"{"error":"temporarily_unavailable"}"#))),
        MailError::Network(_)
    ));
    // No refresh token at all.
    let http = Endpoint::default();
    assert_eq!(
        run(TokenCache::default().access_token(
            7,
            KEY,
            &Secrets::default(),
            &http,
            &clock,
            &client(),
            None
        ))
        .unwrap_err(),
        MailError::Authentication
    );
}

// --- One sign-in at a time ------------------------------------------------------

#[test]
fn a_second_sign_in_cancels_the_first() {
    run(async {
        let sign_ins = SignIns::default();
        let random = FakeRandom(Cell::new(0));
        let add = |email: &str| Purpose::Add {
            server: "imaps://imap.example.test:993".into(),
            email: email.into(),
        };
        let url = sign_ins
            .start(
                add("a@example.test"),
                &MICROSOFT,
                "client-1",
                &random,
                SIGN_IN_TIMEOUT,
            )
            .await
            .unwrap();
        assert!(url.contains("code_challenge_method=S256"));
        assert!(url.contains("login_hint=a%40example.test"));
        assert!(url.contains("redirect_uri=http%3A%2F%2Flocalhost%3A"));
        assert_eq!(sign_ins.url().await.as_deref(), Some(url.as_str()));
        let (first, served) = sign_ins.take_served().await.unwrap();
        assert!(sign_ins.take_served().await.is_none(), "one waiter");

        sign_ins
            .start(
                add("b@example.test"),
                &MICROSOFT,
                "client-1",
                &random,
                SIGN_IN_TIMEOUT,
            )
            .await
            .unwrap();
        assert_eq!(served.await.unwrap(), Served::Cancelled);
        assert!(sign_ins.with(first, |_| ()).await.is_none());
        let running = sign_ins.take().await.unwrap();
        assert_eq!(running.purpose.email(), "b@example.test");
        assert_ne!(running.id, first);
    });
}

#[test]
fn an_old_sign_in_failing_does_not_end_a_newer_one() {
    run(async {
        let sign_ins = SignIns::default();
        let random = FakeRandom(Cell::new(0));
        let add = |email: &str| Purpose::Add {
            server: "imaps://imap.example.test:993".into(),
            email: email.into(),
        };
        sign_ins
            .start(
                add("a@example.test"),
                &MICROSOFT,
                "c",
                &random,
                SIGN_IN_TIMEOUT,
            )
            .await
            .unwrap();
        let old = sign_ins.with_running_id().await;
        sign_ins
            .start(
                add("b@example.test"),
                &MICROSOFT,
                "c",
                &random,
                SIGN_IN_TIMEOUT,
            )
            .await
            .unwrap();
        sign_ins.cancel_id(old).await;
        assert_eq!(
            sign_ins.take().await.unwrap().purpose.email(),
            "b@example.test",
            "the newer sign-in survives"
        );
        // Its own id ends it.
        sign_ins
            .start(
                add("c@example.test"),
                &MICROSOFT,
                "c",
                &random,
                SIGN_IN_TIMEOUT,
            )
            .await
            .unwrap();
        let id = sign_ins.with_running_id().await;
        sign_ins.cancel_id(id).await;
        assert!(sign_ins.take().await.is_none());
    });
}

#[test]
fn the_admin_note_follows_the_address() {
    let s = SignIns::default();
    s.note_admin("A@example.test", true);
    assert!(s.was_admin("a@example.test"));
    assert!(!s.was_admin("b@example.test"));
    s.note_admin("a@example.test", false);
    assert!(!s.was_admin("a@example.test"));
}

#[test]
fn the_pages_are_fixed() {
    for done in [true, false] {
        let p = page(done);
        assert!(!p.contains("<script") && !p.contains("http"));
        assert!(p.contains("prefers-color-scheme:dark"));
    }
    assert!(page(true).contains("<title>NoMailer \u{b7} Signed in</title>"));
    assert!(page(false).contains("<title>NoMailer \u{b7} Sign-in didn\u{2019}t finish</title>"));
}
