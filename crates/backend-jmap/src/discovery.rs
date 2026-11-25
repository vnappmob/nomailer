//! Finding the JMAP server for an email address (P2, "Automatic account
//! setup" in the architecture document).
//!
//! Discovery never sends the password: every candidate gets an unauthenticated
//! `GET` that must answer like a JMAP server that wants credentials. The
//! caller shows the user the server found and only then connects with the
//! password, which is the check that the server really offers JMAP mail.

use nomailer_core::shell::dns::{Dns, DnsError, SrvRecord};
use nomailer_core::shell::http::{HttpClient, HttpRequest};
use nomailer_core::shell::time::Clock;
use std::future::{Future, poll_fn};
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use crate::url::{Origin, resolve};

/// Redirects followed for one candidate (RFC 8620 section 2.2 says to follow
/// them; the bound stops loops).
const MAX_REDIRECTS: usize = 4;

/// At most this many SRV targets are tried, best first.
const MAX_SRV_TARGETS: usize = 3;

/// How a server was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Via {
    /// A `_jmap._tcp` SRV record of the email domain.
    Srv,
    /// `/.well-known/jmap` on the email domain itself.
    Domain,
    /// `/.well-known/jmap` on a conventional host name (`jmap.` or `mail.`
    /// followed by the email domain).
    CommonHost,
}

impl Via {
    /// A short phrase for the user: "found through …".
    #[must_use]
    pub fn describe(self) -> &'static str {
        match self {
            Self::Srv => "a DNS SRV record of your email domain",
            Self::Domain => "the well-known address of your email domain",
            Self::CommonHost => "a common server name for your email domain",
        }
    }
}

/// A server that answered like a JMAP server asking for credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    /// Where to fetch the JMAP session, after redirects. Always `https`.
    pub session_url: String,
    pub host: String,
    pub via: Via,
}

/// One address tried, and what came of it. Never contains credentials.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Attempt {
    pub url: String,
    pub result: String,
}

/// The outcome of a discovery run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Discovery {
    Found {
        candidate: Candidate,
        tried: Vec<Attempt>,
    },
    NotFound {
        tried: Vec<Attempt>,
    },
}

/// Why discovery could not start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DiscoveryError {
    InvalidAddress,
}

/// The domain of an email address, lower case, if it is a plain ASCII host
/// name. Internationalised names are refused rather than guessed at: the
/// user can type the server address instead.
#[must_use]
pub fn email_domain(email: &str) -> Option<String> {
    let (local, domain) = email.trim().rsplit_once('@')?;
    if local.is_empty() {
        return None;
    }
    host_name(domain)
}

/// Lower-cases and validates a host name (letters, digits, hyphens, dots).
fn host_name(name: &str) -> Option<String> {
    let name = name.trim_end_matches('.').to_ascii_lowercase();
    let valid = !name.is_empty()
        && name.len() <= 253
        && name.split('.').all(|label| {
            !label.is_empty()
                && label.len() <= 63
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        });
    valid.then_some(name)
}

/// SRV targets worth trying, best first: lowest priority, then highest
/// weight. RFC 2782 picks among equal priorities at random by weight; a
/// fixed order is used so that results are repeatable.
fn srv_urls(mut records: Vec<SrvRecord>) -> Vec<String> {
    records.sort_by(|a, b| a.priority.cmp(&b.priority).then(b.weight.cmp(&a.weight)));
    records
        .into_iter()
        .filter(|r| r.port != 0)
        .filter_map(|r| {
            let host = host_name(&r.target)?;
            Some(if r.port == 443 {
                format!("https://{host}/.well-known/jmap")
            } else {
                format!("https://{host}:{}/.well-known/jmap", r.port)
            })
        })
        .take(MAX_SRV_TARGETS)
        .collect()
}

fn header<'a>(headers: &'a [(String, String)], name: &str) -> Option<&'a str> {
    headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Asks one address, without credentials, whether a JMAP server is there.
/// Returns the final session URL, or why not. Public so that a shell test can
/// check one address of a real server.
///
/// # Errors
///
/// Says in words why the address is not a JMAP server.
pub async fn probe<H: HttpClient>(http: &H, start: &str) -> Result<String, String> {
    let mut url = start.to_owned();
    for _ in 0..=MAX_REDIRECTS {
        let response = http
            .send(HttpRequest {
                method: "GET".into(),
                url: url.clone(),
                headers: vec![("Accept".into(), "application/json".into())],
                body: Vec::new(),
                max_body: None,
            })
            .await
            .map_err(|e| match e {
                nomailer_core::shell::http::HttpError::Network(d) => format!("no connection ({d})"),
                nomailer_core::shell::http::HttpError::Timeout => "no answer in time".to_owned(),
            })?;
        match response.status {
            301 | 302 | 303 | 307 | 308 => {
                let target = header(&response.headers, "location")
                    .and_then(|l| resolve(&url, l))
                    .ok_or("redirect without a usable address")?;
                if Origin::of(&target).is_none_or(|o| o.scheme != "https") {
                    return Err("redirected to an address that is not https".into());
                }
                url = target;
            }
            // A JMAP server that wants credentials. RFC 9110 requires the
            // challenge header on a 401.
            401 if header(&response.headers, "www-authenticate").is_some() => return Ok(url),
            // A server that serves the session without credentials.
            200 if looks_like_session(&response.body) => return Ok(url),
            status => return Err(format!("not a JMAP server (HTTP {status})")),
        }
    }
    Err("too many redirects".into())
}

fn looks_like_session(body: &[u8]) -> bool {
    serde_json::from_slice::<serde_json::Value>(body)
        .is_ok_and(|v| v.get("capabilities").is_some() && v.get("apiUrl").is_some())
}

/// Total time discovery may take. The shell's HTTP client times out each
/// connection after its own, longer limit; this keeps a domain with no
/// answering hosts from holding the user up for that long.
pub const DISCOVERY_BUDGET: Duration = Duration::from_secs(10);

type Boxed<'a, T> = Pin<Box<dyn Future<Output = T> + 'a>>;

/// One address being probed. Slots are kept in priority order.
struct Slot<'a> {
    url: String,
    via: Via,
    probe: Option<Boxed<'a, Result<String, String>>>,
    outcome: Option<Result<String, String>>,
    /// The same address as a higher-priority slot: never reported.
    duplicate: bool,
}

impl<'a> Slot<'a> {
    fn new<H: HttpClient>(http: &'a H, url: String, via: Via) -> Self {
        let start = url.clone();
        Self {
            url,
            via,
            probe: Some(Box::pin(async move { probe(http, &start).await })),
            outcome: None,
            duplicate: false,
        }
    }

    fn poll(&mut self, cx: &mut Context<'_>) {
        if self.duplicate {
            return;
        }
        if let Some(fut) = self.probe.as_mut()
            && let Poll::Ready(result) = fut.as_mut().poll(cx)
        {
            self.outcome = Some(result);
            self.probe = None;
        }
    }
}

/// Finds the JMAP server for `email`. The `_jmap._tcp` SRV record,
/// `/.well-known/jmap` on the email domain, and on `jmap.<domain>` and
/// `mail.<domain>` are all asked at the same time, but the answer is chosen
/// by that order: a lower-priority server that answers first is used only
/// once every higher-priority candidate has failed. Discovery returns as soon
/// as the best candidate that can still win has answered, and gives up on
/// unanswered candidates after [`DISCOVERY_BUDGET`].
///
/// # Errors
///
/// Fails only when the address is not a usable email address.
pub async fn discover<H: HttpClient, D: Dns, C: Clock>(
    http: &H,
    dns: &D,
    clock: &C,
    email: &str,
) -> Result<Discovery, DiscoveryError> {
    let domain = email_domain(email).ok_or(DiscoveryError::InvalidAddress)?;
    let srv_name = format!("_jmap._tcp.{domain}");

    let mut lookup: Option<Boxed<'_, Result<Vec<SrvRecord>, DnsError>>> = {
        let name = srv_name.clone();
        Some(Box::pin(async move { dns.srv(&name).await }))
    };
    let mut timer: Option<Boxed<'_, ()>> = Some(Box::pin(clock.sleep(DISCOVERY_BUDGET)));
    let mut timed_out = false;
    let mut srv_note: Option<Attempt> = None;
    let mut srv_slots: Vec<Slot<'_>> = Vec::new();
    let mut fixed: Vec<Slot<'_>> = vec![
        Slot::new(
            http,
            format!("https://{domain}/.well-known/jmap"),
            Via::Domain,
        ),
        Slot::new(
            http,
            format!("https://jmap.{domain}/.well-known/jmap"),
            Via::CommonHost,
        ),
        Slot::new(
            http,
            format!("https://mail.{domain}/.well-known/jmap"),
            Via::CommonHost,
        ),
    ];

    // The index (in srv then fixed order) of the winner, if any, and whether
    // nothing is left to wait for.
    let settled = poll_fn(|cx| {
        if let Some(fut) = lookup.as_mut()
            && let Poll::Ready(result) = fut.as_mut().poll(cx)
        {
            lookup = None;
            let urls = match result {
                Ok(records) if !records.is_empty() && records.iter().all(|r| r.target == ".") => {
                    srv_note = Some(Attempt {
                        url: srv_name.clone(),
                        result: "the domain says it has no JMAP service".into(),
                    });
                    Vec::new()
                }
                Ok(records) => srv_urls(records),
                Err(DnsError::NotFound) => {
                    srv_note = Some(Attempt {
                        url: srv_name.clone(),
                        result: "no SRV record".into(),
                    });
                    Vec::new()
                }
                Err(DnsError::Failed(detail)) => {
                    srv_note = Some(Attempt {
                        url: srv_name.clone(),
                        result: format!("lookup failed ({detail})"),
                    });
                    Vec::new()
                }
            };
            for url in urls {
                if srv_slots.iter().all(|s| s.url != url) {
                    srv_slots.push(Slot::new(http, url, Via::Srv));
                }
            }
            for slot in &mut fixed {
                slot.duplicate = srv_slots.iter().any(|s| s.url == slot.url);
            }
        }
        if let Some(fut) = timer.as_mut()
            && fut.as_mut().poll(cx).is_ready()
        {
            timer = None;
            timed_out = true;
        }
        for slot in srv_slots.iter_mut().chain(fixed.iter_mut()) {
            slot.poll(cx);
        }

        // Walk in priority order: a failure is passed over, an answer wins,
        // and an unanswered candidate (or SRV lookup) holds everything below
        // it back until the time is up.
        if lookup.is_some() && !timed_out {
            return Poll::Pending;
        }
        for (i, slot) in srv_slots.iter().chain(fixed.iter()).enumerate() {
            if slot.duplicate {
                continue;
            }
            match &slot.outcome {
                Some(Ok(_)) => return Poll::Ready(Some(i)),
                Some(Err(_)) => {}
                None if timed_out => {}
                None => return Poll::Pending,
            }
        }
        Poll::Ready(None)
    })
    .await;

    let mut tried: Vec<Attempt> = srv_note.into_iter().collect();
    if lookup.is_some() {
        tried.push(Attempt {
            url: srv_name,
            result: "no answer in time".into(),
        });
    }
    let mut winner = None;
    for (i, slot) in srv_slots.iter().chain(fixed.iter()).enumerate() {
        if slot.duplicate {
            continue;
        }
        let result = match &slot.outcome {
            Some(Ok(_)) => "answers like a JMAP server".to_owned(),
            Some(Err(why)) => why.clone(),
            None => "no answer in time".to_owned(),
        };
        tried.push(Attempt {
            url: slot.url.clone(),
            result,
        });
        if settled == Some(i) {
            winner = Some((slot.via, slot.outcome.clone()));
            break;
        }
    }
    Ok(match winner {
        Some((via, Some(Ok(session_url)))) => {
            let host = Origin::of(&session_url)
                .map(|o| o.authority)
                .unwrap_or_default();
            Discovery::Found {
                candidate: Candidate {
                    session_url,
                    host,
                    via,
                },
                tried,
            }
        }
        _ => Discovery::NotFound { tried },
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use nomailer_core::shell::http::{HttpError, HttpResponse};
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::future::Future;
    use std::pin::pin;
    use std::task::{Context, Poll, Waker};

    fn now<F: Future>(f: F) -> F::Output {
        match pin!(f)
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
        {
            Poll::Ready(o) => o,
            Poll::Pending => panic!("never waits"),
        }
    }

    #[derive(Default)]
    struct FakeHttp {
        answers: HashMap<String, Result<HttpResponse, HttpError>>,
        sent: RefCell<Vec<HttpRequest>>,
        delays: HashMap<String, u32>,
    }

    /// Pending for `n` polls, then ready; wakes itself so a loop can drive it.
    struct Yield(u32);
    impl Future for Yield {
        type Output = ();
        fn poll(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<()> {
            if self.0 == 0 {
                return Poll::Ready(());
            }
            self.0 -= 1;
            cx.waker().wake_by_ref();
            Poll::Pending
        }
    }

    /// A clock whose timer fires after `.0` polls.
    struct Budget(u32);
    impl Clock for Budget {
        fn now_unix_millis(&self) -> i64 {
            0
        }
        async fn sleep(&self, _: Duration) {
            Yield(self.0).await;
            if self.0 == u32::MAX {
                std::future::pending::<()>().await;
            }
        }
    }

    /// Drives a future that may be pending for a while.
    fn drive<F: Future>(f: F) -> F::Output {
        let mut f = pin!(f);
        let mut cx = Context::from_waker(Waker::noop());
        for _ in 0..1000 {
            if let Poll::Ready(o) = f.as_mut().poll(&mut cx) {
                return o;
            }
        }
        panic!("did not finish");
    }

    impl FakeHttp {
        fn on(mut self, url: &str, status: u16, headers: &[(&str, &str)], body: &str) -> Self {
            self.answers.insert(
                url.into(),
                Ok(HttpResponse {
                    status,
                    headers: headers
                        .iter()
                        .map(|(k, v)| ((*k).into(), (*v).into()))
                        .collect(),
                    body: body.as_bytes().to_vec(),
                }),
            );
            self
        }
        fn jmap(self, url: &str) -> Self {
            self.on(url, 401, &[("WWW-Authenticate", "Basic realm=\"x\"")], "")
        }
        /// The answer for `url` arrives only after `polls` polls.
        fn slow(mut self, url: &str, polls: u32) -> Self {
            self.delays.insert(url.into(), polls);
            self
        }
    }

    impl HttpClient for FakeHttp {
        async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
            self.sent.borrow_mut().push(request.clone());
            if let Some(n) = self.delays.get(&request.url) {
                Yield(*n).await;
            }
            self.answers
                .get(&request.url)
                .cloned()
                .unwrap_or_else(|| Err(HttpError::Network("host not found".into())))
        }
    }

    struct FakeDns(Result<Vec<SrvRecord>, DnsError>);
    impl Dns for FakeDns {
        async fn srv(&self, name: &str) -> Result<Vec<SrvRecord>, DnsError> {
            assert_eq!(name, "_jmap._tcp.example.test");
            self.0.clone()
        }
    }

    fn srv(priority: u16, weight: u16, port: u16, target: &str) -> SrvRecord {
        SrvRecord {
            priority,
            weight,
            port,
            target: target.into(),
        }
    }

    fn found(d: Discovery) -> Candidate {
        match d {
            Discovery::Found { candidate, .. } => candidate,
            Discovery::NotFound { tried } => panic!("not found: {tried:?}"),
        }
    }

    #[test]
    fn domains() {
        assert_eq!(
            email_domain("Alice@Example.TEST").as_deref(),
            Some("example.test")
        );
        assert_eq!(
            email_domain("a@b@example.test").as_deref(),
            Some("example.test")
        );
        assert_eq!(email_domain("example.test"), None);
        assert_eq!(email_domain("@example.test"), None);
        assert_eq!(email_domain("a@exa mple.test"), None);
        assert_eq!(email_domain("a@example.test/evil"), None);
        assert_eq!(email_domain("a@évil.test"), None);
        assert_eq!(email_domain("a@-x.test"), None);
        assert_eq!(email_domain("a@"), None);
    }

    #[test]
    fn srv_comes_first_and_orders_by_priority_then_weight() {
        let http = FakeHttp::default()
            .jmap("https://b.example.test:8443/.well-known/jmap")
            .jmap("https://c.example.test/.well-known/jmap")
            .jmap("https://example.test/.well-known/jmap");
        let dns = FakeDns(Ok(vec![
            srv(20, 5, 443, "c.example.test."),
            srv(10, 1, 8443, "b.example.test"),
            srv(10, 9, 443, "a.example.test"), // unreachable, tried first
        ]));
        let d = now(discover(
            &http,
            &dns,
            &Budget(u32::MAX),
            "alice@example.test",
        ))
        .unwrap();
        let Discovery::Found { candidate, tried } = d else {
            panic!("expected a server")
        };
        assert_eq!(candidate.via, Via::Srv);
        assert_eq!(
            candidate.session_url,
            "https://b.example.test:8443/.well-known/jmap"
        );
        assert_eq!(candidate.host, "b.example.test:8443");
        assert_eq!(tried.len(), 2);
        assert_eq!(tried[0].url, "https://a.example.test/.well-known/jmap");
    }

    #[test]
    fn falls_back_to_the_domain_then_common_hosts() {
        let dns = FakeDns(Err(DnsError::NotFound));
        let http = FakeHttp::default().jmap("https://example.test/.well-known/jmap");
        let c = found(now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap());
        assert_eq!((c.via, c.host.as_str()), (Via::Domain, "example.test"));

        let http = FakeHttp::default().jmap("https://mail.example.test/.well-known/jmap");
        let c = found(now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap());
        assert_eq!(
            (c.via, c.host.as_str()),
            (Via::CommonHost, "mail.example.test")
        );
        // jmap. is tried before mail.
        let urls: Vec<_> = http.sent.borrow().iter().map(|r| r.url.clone()).collect();
        assert_eq!(
            urls,
            [
                "https://example.test/.well-known/jmap",
                "https://jmap.example.test/.well-known/jmap",
                "https://mail.example.test/.well-known/jmap"
            ]
        );
    }

    #[test]
    fn a_failed_dns_lookup_does_not_stop_discovery() {
        let dns = FakeDns(Err(DnsError::Failed("timeout".into())));
        let http = FakeHttp::default().jmap("https://example.test/.well-known/jmap");
        let Discovery::Found { tried, .. } =
            now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap()
        else {
            panic!("expected a server")
        };
        assert!(tried[0].result.contains("lookup failed"));
    }

    #[test]
    fn a_service_marked_unavailable_is_skipped() {
        let dns = FakeDns(Ok(vec![srv(0, 0, 0, ".")]));
        let http = FakeHttp::default();
        let Discovery::NotFound { tried } =
            now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap()
        else {
            panic!("expected nothing")
        };
        assert!(tried[0].result.contains("no JMAP service"));
        assert_eq!(http.sent.borrow().len(), 3);
    }

    #[test]
    fn nothing_found_lists_every_attempt() {
        let dns = FakeDns(Err(DnsError::NotFound));
        let http = FakeHttp::default()
            .on("https://example.test/.well-known/jmap", 404, &[], "")
            .on(
                "https://jmap.example.test/.well-known/jmap",
                200,
                &[],
                "<html>",
            )
            // A 401 without a challenge is not a JMAP server.
            .on("https://mail.example.test/.well-known/jmap", 401, &[], "");
        let Discovery::NotFound { tried } =
            now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap()
        else {
            panic!("expected nothing")
        };
        assert_eq!(tried.len(), 4);
        assert!(tried[1].result.contains("404"));
        assert!(tried[2].result.contains("200"));
        assert!(tried[3].result.contains("401"));
    }

    #[test]
    fn redirects_are_followed_but_only_to_https() {
        let dns = FakeDns(Err(DnsError::NotFound));
        let http = FakeHttp::default()
            .on(
                "https://example.test/.well-known/jmap",
                301,
                &[("Location", "https://api.example.test/jmap/session")],
                "",
            )
            .jmap("https://api.example.test/jmap/session");
        let c = found(now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap());
        assert_eq!(c.session_url, "https://api.example.test/jmap/session");
        assert_eq!(c.host, "api.example.test");

        let http = FakeHttp::default().on(
            "https://example.test/.well-known/jmap",
            302,
            &[("Location", "http://evil.example.test/")],
            "",
        );
        let Discovery::NotFound { tried } =
            now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap()
        else {
            panic!("expected nothing")
        };
        assert!(tried[1].result.contains("not https"));
    }

    #[test]
    fn a_relative_redirect_is_resolved_against_the_address() {
        let dns = FakeDns(Err(DnsError::NotFound));
        let http = FakeHttp::default()
            .on(
                "https://example.test/.well-known/jmap",
                307,
                &[("location", "/jmap/session")],
                "",
            )
            .jmap("https://example.test/jmap/session");
        let c = found(now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap());
        assert_eq!(c.session_url, "https://example.test/jmap/session");
    }

    #[test]
    fn a_redirect_loop_ends() {
        let dns = FakeDns(Err(DnsError::NotFound));
        let http = FakeHttp::default().on(
            "https://example.test/.well-known/jmap",
            301,
            &[("Location", "https://example.test/.well-known/jmap")],
            "",
        );
        let Discovery::NotFound { tried } =
            now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap()
        else {
            panic!("expected nothing")
        };
        assert!(tried[1].result.contains("too many redirects"));
    }

    #[test]
    fn an_open_session_resource_counts() {
        let dns = FakeDns(Err(DnsError::NotFound));
        let http = FakeHttp::default().on(
            "https://example.test/.well-known/jmap",
            200,
            &[],
            r#"{"capabilities":{},"apiUrl":"https://example.test/api"}"#,
        );
        found(now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap());
    }

    #[test]
    fn requests_carry_no_credentials_and_only_https_is_used() {
        let dns = FakeDns(Ok(vec![srv(0, 0, 443, "mail.example.test")]));
        let http = FakeHttp::default();
        let _ = now(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap();
        for r in http.sent.borrow().iter() {
            assert!(r.url.starts_with("https://"));
            assert!(
                r.headers
                    .iter()
                    .all(|(k, _)| !k.eq_ignore_ascii_case("authorization"))
            );
        }
        // The SRV target is also the conventional host: asked once.
        assert_eq!(http.sent.borrow().len(), 3);
    }

    #[test]
    fn an_invalid_address_is_refused() {
        let dns = FakeDns(Err(DnsError::NotFound));
        let http = FakeHttp::default();
        assert_eq!(
            now(discover(&http, &dns, &Budget(u32::MAX), "not an address")),
            Err(DiscoveryError::InvalidAddress)
        );
        assert!(http.sent.borrow().is_empty());
    }

    #[test]
    fn a_slower_higher_priority_candidate_still_wins() {
        // The domain answers at once, the SRV target a few polls later: the
        // SRV target is chosen because it has the higher priority.
        let http = FakeHttp::default()
            .jmap("https://a.example.test/.well-known/jmap")
            .slow("https://a.example.test/.well-known/jmap", 5)
            .jmap("https://example.test/.well-known/jmap");
        let dns = FakeDns(Ok(vec![srv(0, 0, 443, "a.example.test")]));
        let d = drive(discover(&http, &dns, &Budget(u32::MAX), "a@example.test")).unwrap();
        assert_eq!(found(d).via, Via::Srv);
    }

    #[test]
    fn a_hung_higher_priority_candidate_is_dropped_when_time_is_up() {
        let http = FakeHttp::default()
            .jmap("https://example.test/.well-known/jmap")
            .jmap("https://mail.example.test/.well-known/jmap")
            .slow("https://example.test/.well-known/jmap", 1000);
        let dns = FakeDns(Err(DnsError::NotFound));
        let d = drive(discover(&http, &dns, &Budget(20), "a@example.test")).unwrap();
        let Discovery::Found { candidate, tried } = d else {
            panic!("expected a server")
        };
        assert_eq!(candidate.host, "mail.example.test");
        assert!(tried.iter().any(|a| a.result == "no answer in time"));
    }

    #[test]
    fn a_domain_with_no_answers_ends_with_the_budget() {
        let http = FakeHttp::default()
            .slow("https://example.test/.well-known/jmap", 1000)
            .slow("https://jmap.example.test/.well-known/jmap", 1000)
            .slow("https://mail.example.test/.well-known/jmap", 1000);
        let dns = FakeDns(Err(DnsError::NotFound));
        let Discovery::NotFound { tried } =
            drive(discover(&http, &dns, &Budget(10), "a@example.test")).unwrap()
        else {
            panic!("expected nothing")
        };
        assert_eq!(tried.len(), 4);
        assert_eq!(http.sent.borrow().len(), 3, "all asked at once");
    }
}
