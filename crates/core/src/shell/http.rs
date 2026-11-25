//! HTTP access supplied by the shell.
//!
//! Timeouts, retries, TLS and redirect policy belong to the shell's
//! implementation (decision D12).

use std::future::Future;

/// An HTTP request built by protocol code.
///
/// `Debug` shows header names only: header values carry credentials.
#[derive(Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
    /// The most response body the caller wants, or `None` for no limit.
    /// A shell stops reading one byte past it, so a longer answer reaches
    /// the caller cut to `max_body + 1` bytes and is still seen to be too
    /// long, without the whole of it held in memory.
    pub max_body: Option<usize>,
}

impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let names: Vec<&str> = self.headers.iter().map(|(k, _)| k.as_str()).collect();
        f.debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("headers", &names)
            .field("body_len", &self.body.len())
            .finish()
    }
}

/// An HTTP response returned by the shell.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Why a request produced no response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HttpError {
    /// The request could not be sent or the connection failed.
    Network(String),
    /// The shell gave up waiting for a response.
    Timeout,
}

/// Sends HTTP requests on behalf of the core.
pub trait HttpClient {
    /// Sends a request and resolves to the full response.
    fn send(&self, request: HttpRequest) -> impl Future<Output = Result<HttpResponse, HttpError>>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn request_debug_hides_header_values_and_body() {
        let request = HttpRequest {
            method: "POST".into(),
            url: "https://mail.example.test/jmap/".into(),
            headers: vec![("Authorization".into(), "Basic c2VjcmV0".into())],
            body: b"message content".to_vec(),
            max_body: None,
        };
        let shown = format!("{request:?}");
        assert!(shown.contains("Authorization"));
        assert!(!shown.contains("c2VjcmV0") && !shown.contains("message content"));
    }
}
