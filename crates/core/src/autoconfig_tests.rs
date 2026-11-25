use std::cell::RefCell;
use std::collections::HashMap;
use std::future::Future;
use std::task::{Context, Waker};

use super::*;
use crate::shell::dns::SrvRecord;
use crate::shell::http::HttpResponse;

const EMAIL: &str = "Someone.Else@example.test";

fn file(body: &str) -> ConfigFile {
    parse(body.as_bytes(), EMAIL).unwrap()
}

/// A typical file: IMAP over STARTTLS listed first, then IMAP over TLS,
/// then POP3; SMTP over STARTTLS.
const TYPICAL: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<clientConfig version="1.1">
  <emailProvider id="example.test">
    <domain>example.test</domain>
    <displayName>Example Mail</displayName>
    <incomingServer type="imap">
      <hostname>imap.example.test</hostname>
      <port>143</port>
      <socketType>STARTTLS</socketType>
      <authentication>password-cleartext</authentication>
      <username>%EMAILADDRESS%</username>
    </incomingServer>
    <incomingServer type="imap">
      <hostname>IMAP.%EMAILDOMAIN%</hostname>
      <port>993</port>
      <socketType>SSL</socketType>
      <authentication>OAuth2</authentication>
      <authentication>password-cleartext</authentication>
      <username>%EMAILLOCALPART%</username>
    </incomingServer>
    <incomingServer type="pop3">
      <hostname>pop.example.test</hostname>
      <port>995</port>
      <socketType>SSL</socketType>
      <authentication>password-cleartext</authentication>
      <username>%EMAILADDRESS%</username>
    </incomingServer>
    <outgoingServer type="smtp">
      <hostname>smtp.example.test</hostname>
      <port>587</port>
      <socketType>STARTTLS</socketType>
      <authentication>password-cleartext</authentication>
      <username>%EMAILADDRESS%</username>
    </outgoingServer>
  </emailProvider>
</clientConfig>"#;

#[test]
fn reads_servers_in_order_and_fills_placeholders() {
    let f = file(TYPICAL);
    assert_eq!(f.incoming.len(), 3);
    assert_eq!(f.outgoing.len(), 1);
    let second = &f.incoming[1];
    assert_eq!(second.kind, "imap");
    assert_eq!(second.hostname.as_deref(), Some("IMAP.example.test"));
    assert_eq!(second.port, Some(993));
    assert_eq!(second.socket, SocketType::Tls);
    assert_eq!(second.authentication, ["OAuth2", "password-cleartext"]);
    assert_eq!(second.username.as_deref(), Some("Someone.Else"));
    assert_eq!(f.incoming[0].username.as_deref(), Some(EMAIL));
    assert_eq!(f.incoming[2].kind, "pop3");
}

#[test]
fn chooses_imap_over_tls_and_its_user_name() {
    let s = choose(&file(TYPICAL), EMAIL).unwrap();
    assert_eq!(
        s.incoming,
        Server {
            protocol: Protocol::Imap,
            host: "imap.example.test".into(),
            port: 993,
            security: Security::Tls,
        }
    );
    assert_eq!(s.outgoing.host, "smtp.example.test");
    assert_eq!(
        (s.outgoing.port, s.outgoing.security),
        (587, Security::StartTls)
    );
    assert_eq!(s.username, "Someone.Else");
}

fn one(incoming: &str, outgoing: &str) -> String {
    format!(
        r#"<clientConfig version="1.2"><emailProvider id="example.test">{incoming}{outgoing}</emailProvider></clientConfig>"#
    )
}

fn server(tag: &str, kind: &str, host: &str, port: &str, socket: &str, auth: &[&str]) -> String {
    let auth: String = auth
        .iter()
        .map(|a| format!("<authentication>{a}</authentication>"))
        .collect();
    format!(
        r#"<{tag} type="{kind}"><hostname>{host}</hostname>{port}<socketType>{socket}</socketType>{auth}</{tag}>"#
    )
}

const SMTP_OK: &str = r#"<outgoingServer type="smtp"><hostname>smtp.example.test</hostname><port>465</port><socketType>SSL</socketType></outgoingServer>"#;

#[test]
fn plain_servers_are_never_chosen() {
    let body = one(
        &server(
            "incomingServer",
            "imap",
            "imap.example.test",
            "<port>143</port>",
            "plain",
            &[],
        ),
        SMTP_OK,
    );
    assert_eq!(choose(&file(&body), EMAIL), Err(NO_INCOMING));
    let body = one(
        &server(
            "incomingServer",
            "imap",
            "imap.example.test",
            "",
            "SSL",
            &[],
        ),
        &server(
            "outgoingServer",
            "smtp",
            "smtp.example.test",
            "<port>25</port>",
            "plain",
            &["password-cleartext"],
        ),
    );
    assert_eq!(choose(&file(&body), EMAIL), Err(NO_OUTGOING));
}

#[test]
fn servers_without_a_password_method_are_skipped() {
    let body = one(
        &format!(
            "{}{}",
            server(
                "incomingServer",
                "imap",
                "oauth.example.test",
                "",
                "SSL",
                &["OAuth2"]
            ),
            server(
                "incomingServer",
                "pop3",
                "pop.example.test",
                "",
                "STARTTLS",
                &["password-encrypted"]
            ),
        ),
        SMTP_OK,
    );
    let s = choose(&file(&body), EMAIL).unwrap();
    // No usable IMAP server: POP3, with the default port and the address as
    // the user name.
    assert_eq!(s.incoming.protocol, Protocol::Pop3);
    assert_eq!(
        (s.incoming.port, s.incoming.security),
        (110, Security::StartTls)
    );
    assert_eq!(s.username, EMAIL);
}

#[test]
fn unknown_types_and_elements_are_ignored_and_tls_wins_over_order() {
    let body = one(
        &format!(
            r#"<incomingServer type="jmap"><url>https://jmap.example.test</url></incomingServer>{}{}<documentation url="https://example.test/help"/>"#,
            server(
                "incomingServer",
                "imap",
                "first.example.test",
                "",
                "STARTTLS",
                &[]
            ),
            server(
                "incomingServer",
                "imap",
                "second.example.test",
                "<port>10993</port>",
                "SSL",
                &[]
            ),
        ),
        SMTP_OK,
    );
    let s = choose(&file(&body), EMAIL).unwrap();
    assert_eq!(s.incoming.host, "second.example.test");
    assert_eq!(s.incoming.port, 10993);
}

#[test]
fn bad_host_names_and_ports_are_refused() {
    let body = one(
        &server(
            "incomingServer",
            "imap",
            "imap.example.test/evil",
            "<port>99999</port>",
            "SSL",
            &[],
        ),
        SMTP_OK,
    );
    let f = file(&body);
    assert_eq!(f.incoming[0].port, None);
    assert_eq!(choose(&f, EMAIL), Err(NO_INCOMING));
}

#[test]
fn entities_cdata_and_namespaces_are_read() {
    let body = r#"<?xml version="1.0"?>
<a:clientConfig xmlns:a="urn:example">
<a:emailProvider id="x">
<a:incomingServer type="IMAP"><a:hostname>imap.example.test</a:hostname><a:socketType>SSL</a:socketType><a:username><![CDATA[%EMAILLOCALPART%]]>&amp;x&#46;y</a:username></a:incomingServer>
</a:emailProvider></a:clientConfig>"#;
    let f = file(body);
    assert_eq!(f.incoming[0].kind, "imap");
    assert_eq!(f.incoming[0].username.as_deref(), Some("Someone.Else&x.y"));
}

#[test]
fn servers_outside_email_provider_are_ignored() {
    let body = format!(
        "<clientConfig>{}<emailProvider/></clientConfig>",
        server(
            "incomingServer",
            "imap",
            "imap.example.test",
            "",
            "SSL",
            &[]
        )
    );
    assert_eq!(file(&body), ConfigFile::default());
}

#[test]
fn malformed_answers_are_not_autoconfig_files() {
    assert_eq!(
        parse(b"<html><body>Not here</body></html>", EMAIL),
        Err(ParseError::NotAutoconfig)
    );
    assert_eq!(
        parse(b"<clientConfig><emailProvider>", EMAIL).err(),
        Some(ParseError::NotXml)
    );
    assert_eq!(parse(b"\xff\xfe", EMAIL), Err(ParseError::NotXml));
    assert_eq!(parse(b"", EMAIL), Err(ParseError::NotAutoconfig));
    assert_eq!(
        parse(&vec![b' '; MAX_FILE_BYTES + 1], EMAIL),
        Err(ParseError::TooLarge)
    );
    assert_eq!(parse(b"<clientConfig/>", EMAIL), Ok(ConfigFile::default()));
}

#[test]
fn mx_domain_drops_the_first_label_of_the_best_host() {
    let mx = |preference, exchange: &str| MxRecord {
        preference,
        exchange: exchange.into(),
    };
    assert_eq!(
        mx_domain(
            &[
                mx(20, "backup.other.example"),
                mx(10, "MX1.Mail.Provider.Example.")
            ],
            "example.test"
        ),
        Some("mail.provider.example".into())
    );
    // The email domain itself, or a single label, is not looked up again.
    assert_eq!(mx_domain(&[mx(0, "mx.example.test")], "example.test"), None);
    assert_eq!(mx_domain(&[mx(0, "mx.example")], "example.test"), None);
    assert_eq!(mx_domain(&[mx(0, ".")], "example.test"), None);
    assert_eq!(mx_domain(&[], "example.test"), None);
}

#[test]
fn urls_are_https_only_and_carry_no_address() {
    let list = urls("example.test", Via::Domain);
    assert_eq!(
        list,
        [
            "https://autoconfig.example.test/.well-known/client-autoconfig.xml",
            "https://autoconfig.example.test/mail/config-v1.1.xml",
            "https://example.test/.well-known/autoconfig/mail/config-v1.1.xml",
        ]
    );
    assert_eq!(urls("provider.example", Via::MxDomain).len(), 2);
}

// The lookup order, with a fake HTTP client, DNS and clock.

#[derive(Clone)]
enum Answer {
    Status(u16),
    Redirect(&'static str),
    File(String),
    Never,
}

#[derive(Default)]
struct FakeHttp {
    answers: HashMap<String, Answer>,
    requests: RefCell<Vec<HttpRequest>>,
}

impl FakeHttp {
    fn with(answers: &[(&str, Answer)]) -> Self {
        Self {
            answers: answers
                .iter()
                .map(|(u, a)| ((*u).to_owned(), a.clone()))
                .collect(),
            requests: RefCell::default(),
        }
    }

    fn urls(&self) -> Vec<String> {
        self.requests
            .borrow()
            .iter()
            .map(|r| r.url.clone())
            .collect()
    }
}

impl HttpClient for FakeHttp {
    fn send(&self, request: HttpRequest) -> impl Future<Output = Result<HttpResponse, HttpError>> {
        let answer = self.answers.get(&request.url).cloned();
        self.requests.borrow_mut().push(request);
        async move {
            let (status, headers, body) = match answer {
                None => return Err(HttpError::Network("name not found".into())),
                Some(Answer::Never) => std::future::pending().await,
                Some(Answer::Status(s)) => (s, vec![], vec![]),
                Some(Answer::Redirect(to)) => (302, vec![("Location".into(), to.into())], vec![]),
                Some(Answer::File(body)) => (200, vec![], body.into_bytes()),
            };
            Ok(HttpResponse {
                status,
                headers,
                body,
            })
        }
    }
}

struct FakeDns(Result<Vec<MxRecord>, DnsError>);

impl Dns for FakeDns {
    async fn srv(&self, _name: &str) -> Result<Vec<SrvRecord>, DnsError> {
        Err(DnsError::NotFound)
    }

    async fn mx(&self, _name: &str) -> Result<Vec<MxRecord>, DnsError> {
        self.0.clone()
    }
}

/// `sleep` never ends unless the clock is "late", when it ends at once.
struct FakeClock {
    late: bool,
}

impl Clock for FakeClock {
    fn now_unix_millis(&self) -> i64 {
        0
    }

    async fn sleep(&self, _duration: Duration) {
        if !self.late {
            std::future::pending::<()>().await;
        }
    }
}

/// Polls once: every fake answers at once, so a lookup that is not done
/// after one poll is stuck.
fn run<F: Future>(future: F) -> F::Output {
    let mut future = std::pin::pin!(future);
    match future
        .as_mut()
        .poll(&mut Context::from_waker(Waker::noop()))
    {
        Poll::Ready(v) => v,
        Poll::Pending => panic!("the lookup did not finish"),
    }
}

fn smtp_imap_file(imap_host: &str) -> String {
    one(
        &server("incomingServer", "imap", imap_host, "", "SSL", &[]),
        SMTP_OK,
    )
}

const D11: &str = "https://autoconfig.example.test/.well-known/client-autoconfig.xml";
const D12: &str = "https://autoconfig.example.test/mail/config-v1.1.xml";
const D13: &str = "https://example.test/.well-known/autoconfig/mail/config-v1.1.xml";
const M31: &str = "https://autoconfig.provider.example/.well-known/client-autoconfig.xml";
const M33: &str = "https://autoconfig.provider.example/mail/config-v1.1.xml";

fn mx_provider() -> FakeDns {
    FakeDns(Ok(vec![MxRecord {
        preference: 10,
        exchange: "mx.provider.example".into(),
    }]))
}

#[test]
fn the_higher_ranked_domain_file_wins() {
    let http = FakeHttp::with(&[
        (D11, Answer::Status(404)),
        (D12, Answer::File(smtp_imap_file("old-path.example.test"))),
        (D13, Answer::File(smtp_imap_file("well-known.example.test"))),
    ]);
    let Some(Discovery::Found {
        settings,
        url,
        via,
        tried,
    }) = run(discover(
        &http,
        &mx_provider(),
        &FakeClock { late: false },
        EMAIL,
    ))
    else {
        panic!("expected a result");
    };
    assert_eq!(settings.incoming.host, "old-path.example.test");
    assert_eq!((url.as_str(), via), (D12, Via::Domain));
    assert_eq!(
        tried,
        [Attempt {
            url: D11.into(),
            result: "no autoconfig file (HTTP 404)".into()
        }]
    );
    // The MX step was not reached.
    assert!(!http.urls().iter().any(|u| u.contains("provider.example")));
}

#[test]
fn a_higher_ranked_address_that_has_not_answered_holds_the_others_back() {
    let http = FakeHttp::with(&[
        (D11, Answer::Never),
        (D13, Answer::File(smtp_imap_file("imap.example.test"))),
    ]);
    let dns = mx_provider();
    let clock = FakeClock { late: false };
    let mut lookup = std::pin::pin!(discover(&http, &dns, &clock, EMAIL));
    assert!(
        lookup
            .as_mut()
            .poll(&mut Context::from_waker(Waker::noop()))
            .is_pending()
    );
    // Once the time is up, the unanswered address is passed over.
    let found = run(discover(
        &http,
        &mx_provider(),
        &FakeClock { late: true },
        EMAIL,
    ));
    let Some(Discovery::Found { url, tried, .. }) = found else {
        panic!("expected a result");
    };
    assert_eq!(url, D13);
    assert_eq!(tried[0].result, "no answer in time");
}

#[test]
fn the_mx_domain_is_asked_after_the_email_domain() {
    let http = FakeHttp::with(&[
        (D11, Answer::File("<html/>".into())),
        (M31, Answer::Status(404)),
        (M33, Answer::File(smtp_imap_file("imap.provider.example"))),
    ]);
    let Some(Discovery::Found {
        settings,
        via,
        tried,
        ..
    }) = run(discover(
        &http,
        &mx_provider(),
        &FakeClock { late: false },
        EMAIL,
    ))
    else {
        panic!("expected a result");
    };
    assert_eq!(settings.incoming.host, "imap.provider.example");
    assert_eq!(via, Via::MxDomain);
    let urls: Vec<&str> = tried.iter().map(|a| a.url.as_str()).collect();
    assert_eq!(urls, [D11, D12, D13, M31]);
    assert_eq!(tried[0].result, "not an autoconfig file");
    assert_eq!(http.urls(), [D11, D12, D13, M31, M33]);
}

#[test]
fn nothing_found_lists_every_address_and_the_mx_lookup() {
    let http = FakeHttp::default();
    let found = run(discover(
        &http,
        &FakeDns(Err(DnsError::NotFound)),
        &FakeClock { late: false },
        EMAIL,
    ));
    let Some(Discovery::NotFound { tried }) = found else {
        panic!("expected nothing");
    };
    let urls: Vec<&str> = tried.iter().map(|a| a.url.as_str()).collect();
    assert_eq!(urls, [D11, D12, D13, "MX example.test"]);
    assert_eq!(tried[3].result, "no MX record");
    assert_eq!(
        run(discover(
            &http,
            &mx_provider(),
            &FakeClock { late: false },
            "nobody"
        )),
        None
    );
}

#[test]
fn redirects_are_followed_to_https_only() {
    let http = FakeHttp::with(&[
        (
            D11,
            Answer::Redirect("http://autoconfig.example.test/plain.xml"),
        ),
        (
            D12,
            Answer::Redirect("https://config.provider.example/example.test.xml"),
        ),
        (
            "https://config.provider.example/example.test.xml",
            Answer::File(smtp_imap_file("imap.provider.example")),
        ),
    ]);
    let Some(Discovery::Found { url, tried, .. }) = run(discover(
        &http,
        &mx_provider(),
        &FakeClock { late: false },
        EMAIL,
    )) else {
        panic!("expected a result");
    };
    assert_eq!(url, D12);
    assert_eq!(
        tried[0].result,
        "redirected to an address that is not https"
    );
    assert!(http.urls().iter().all(|u| u.starts_with("https://")));
}

#[test]
fn requests_carry_no_credentials_and_no_address() {
    let http = FakeHttp::default();
    run(discover(
        &http,
        &mx_provider(),
        &FakeClock { late: false },
        EMAIL,
    ));
    let requests = http.requests.borrow();
    assert_eq!(requests.len(), 5);
    for r in requests.iter() {
        assert_eq!(r.method, "GET");
        assert!(r.url.starts_with("https://"));
        assert!(!r.url.to_ascii_lowercase().contains("someone"));
        assert!(!r.url.contains('?'));
        assert!(r.body.is_empty());
        assert!(
            r.headers
                .iter()
                .all(|(k, _)| !k.eq_ignore_ascii_case("authorization")
                    && !k.eq_ignore_ascii_case("cookie"))
        );
    }
}

#[test]
fn requests_ask_the_shell_to_stop_reading_past_the_file_limit() {
    let http = FakeHttp::with(&[(D11, Answer::File(smtp_imap_file("imap.example.test")))]);
    let found = run(fetch(&http, D11, EMAIL));
    assert!(found.is_ok());
    let requests = http.requests.borrow();
    assert!(!requests.is_empty());
    assert!(requests.iter().all(|r| r.max_body == Some(MAX_FILE_BYTES)));
}

#[test]
fn a_body_cut_one_byte_past_the_limit_is_too_large() {
    let http = FakeHttp::with(&[(D11, Answer::File(" ".repeat(MAX_FILE_BYTES + 1)))]);
    assert_eq!(
        run(fetch(&http, D11, EMAIL)),
        Err("the answer is too large for an autoconfig file".to_owned())
    );
}
