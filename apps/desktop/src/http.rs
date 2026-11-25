//! The shell's `HttpClient` on `reqwest`.
//!
//! Timeouts and the redirect policy live here, not in protocol code (D12).
//! Redirects are followed only within the origin of the first request, so
//! the `Authorization` header never reaches another host.

use std::time::Duration;

use nomailer_core::shell::HttpClient;
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use reqwest::redirect::Policy;

const MAX_REDIRECTS: usize = 5;

/// Retries after HTTP 429 (Too Many Requests) before giving up.
const MAX_RETRIES: u32 = 3;

/// Longest wait honoured from a `Retry-After` header.
const MAX_RETRY_AFTER: Duration = Duration::from_secs(15);

/// How long to wait before retry number `attempt` (1-based): the server's
/// `Retry-After` in seconds when given, otherwise 2, 4, 8 seconds.
fn backoff(attempt: u32, retry_after: Option<&str>) -> Duration {
    retry_after
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map_or(Duration::from_secs(1 << attempt.min(6)), |s| {
            Duration::from_secs(s).min(MAX_RETRY_AFTER)
        })
}

#[derive(Clone)]
pub struct ReqwestHttp {
    client: reqwest::Client,
    /// For long-lived streams (push): the same policy without an overall
    /// timeout, which would end every stream after two minutes.
    stream_client: reqwest::Client,
}

fn same_origin(a: &reqwest::Url, b: &reqwest::Url) -> bool {
    a.scheme() == b.scheme()
        && a.host_str() == b.host_str()
        && a.port_or_known_default() == b.port_or_known_default()
}

/// Follows redirects only within the origin of the first request.
fn redirect_policy() -> Policy {
    Policy::custom(|attempt| {
        let first = attempt.previous().first().cloned();
        if attempt.previous().len() > MAX_REDIRECTS {
            attempt.error("too many redirects")
        } else if first.is_some_and(|first| same_origin(&first, attempt.url())) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

impl ReqwestHttp {
    /// # Errors
    ///
    /// Fails if the TLS backend cannot be initialised.
    pub fn new() -> Result<Self, String> {
        let builder = || {
            reqwest::Client::builder()
                .redirect(redirect_policy())
                .connect_timeout(Duration::from_secs(15))
                .user_agent(concat!("nomailer/", env!("CARGO_PKG_VERSION")))
        };
        let client = builder()
            .timeout(Duration::from_secs(120))
            .build()
            .map_err(|e| e.without_url().to_string())?;
        let stream_client = builder().build().map_err(|e| e.without_url().to_string())?;
        Ok(Self {
            client,
            stream_client,
        })
    }

    /// Sends `request` and returns the response once its headers arrive;
    /// the caller reads the body as it comes. How long to wait for each
    /// part is the caller's decision.
    ///
    /// # Errors
    ///
    /// Fails if the request could not be sent. Error messages never include
    /// the URL or headers.
    pub async fn open_stream(&self, request: HttpRequest) -> Result<reqwest::Response, HttpError> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| HttpError::Network("invalid HTTP method".into()))?;
        let mut builder = self.stream_client.request(method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        builder
            .send()
            .await
            .map_err(|e| HttpError::Network(root_cause(&e)))
    }
}

/// The innermost cause, which names the actual failure ("Connection
/// refused") where the outer error only says that sending failed. Causes
/// from the network stack carry no URL or header values.
fn root_cause(e: &reqwest::Error) -> String {
    let mut cause: &dyn std::error::Error = e;
    while let Some(next) = cause.source() {
        cause = next;
    }
    if std::ptr::addr_eq(cause, e as &dyn std::error::Error) {
        return "the request could not be sent".into();
    }
    cause.to_string()
}

impl HttpClient for ReqwestHttp {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let mut attempt = 0;
        loop {
            let response = self.send_once(request.clone()).await?;
            if response.status != 429 || attempt >= MAX_RETRIES {
                return Ok(response);
            }
            attempt += 1;
            let retry_after = response
                .headers
                .iter()
                .find(|(k, _)| k.eq_ignore_ascii_case("retry-after"))
                .map(|(_, v)| v.as_str());
            tokio::time::sleep(backoff(attempt, retry_after)).await;
        }
    }
}

impl ReqwestHttp {
    async fn send_once(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let method = reqwest::Method::from_bytes(request.method.as_bytes())
            .map_err(|_| HttpError::Network("invalid HTTP method".into()))?;
        let mut builder = self.client.request(method, &request.url);
        for (name, value) in &request.headers {
            builder = builder.header(name, value);
        }
        if !request.body.is_empty() {
            builder = builder.body(request.body);
        }
        // Error messages never include the URL or headers.
        let fail = |e: reqwest::Error| {
            if e.is_timeout() {
                HttpError::Timeout
            } else {
                HttpError::Network(root_cause(&e))
            }
        };
        let mut response = builder.send().await.map_err(fail)?;
        let status = response.status().as_u16();
        let headers = response
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.as_str().to_owned(), v.to_str().ok()?.to_owned())))
            .collect();
        let body = match request.max_body {
            None => response.bytes().await.map_err(fail)?.to_vec(),
            Some(max) => {
                // Read as it arrives and stop one byte past the limit, so an
                // oversized answer is never held whole (see `HttpRequest`).
                let limit = max.saturating_add(1);
                let mut body = Vec::new();
                while let Some(chunk) = response.chunk().await.map_err(fail)? {
                    let room = limit - body.len();
                    body.extend_from_slice(&chunk[..chunk.len().min(room)]);
                    if body.len() >= limit {
                        break;
                    }
                }
                body
            }
        };
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Serves one answer with a body of `len` bytes on a local port.
    fn serve_once(len: usize) -> String {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request);
            let head =
                format!("HTTP/1.1 200 OK\r\nContent-Length: {len}\r\nConnection: close\r\n\r\n");
            let _ = stream.write_all(head.as_bytes());
            let _ = stream.write_all(&vec![b'x'; len]);
        });
        format!("http://{address}/config-v1.1.xml")
    }

    fn get(url: String, max_body: Option<usize>) -> HttpRequest {
        HttpRequest {
            method: "GET".into(),
            url,
            headers: Vec::new(),
            body: Vec::new(),
            max_body,
        }
    }

    #[test]
    fn a_body_limit_stops_reading_one_byte_past_it() {
        let http = ReqwestHttp::new().unwrap();
        let send =
            |len, max| crate::commands::block_on(http.send(get(serve_once(len), max))).unwrap();
        assert_eq!(send(1 << 20, Some(1000)).body.len(), 1001);
        assert_eq!(send(1000, Some(1000)).body.len(), 1000);
        assert_eq!(send(5000, None).body.len(), 5000);
    }

    #[test]
    fn origins() {
        let a = reqwest::Url::parse("http://127.0.0.1:18080/.well-known/jmap").unwrap();
        let b = reqwest::Url::parse("http://127.0.0.1:18080/jmap/session").unwrap();
        let c = reqwest::Url::parse("http://127.0.0.1:8080/jmap/session").unwrap();
        let d = reqwest::Url::parse("https://127.0.0.1:18080/jmap/session").unwrap();
        let e = reqwest::Url::parse("https://mail.example.com/x").unwrap();
        let f = reqwest::Url::parse("https://mail.example.com:443/y").unwrap();
        assert!(same_origin(&a, &b));
        assert!(!same_origin(&a, &c));
        assert!(!same_origin(&a, &d));
        assert!(same_origin(&e, &f));
    }

    #[test]
    fn backoff_honours_retry_after_within_a_cap() {
        assert_eq!(backoff(1, None), Duration::from_secs(2));
        assert_eq!(backoff(3, None), Duration::from_secs(8));
        assert_eq!(backoff(1, Some(" 5 ")), Duration::from_secs(5));
        assert_eq!(backoff(1, Some("3600")), MAX_RETRY_AFTER);
        // An HTTP date is not parsed; the default applies.
        assert_eq!(
            backoff(2, Some("Fri, 20 Nov 2026 10:00:00 GMT")),
            Duration::from_secs(4)
        );
    }
}
