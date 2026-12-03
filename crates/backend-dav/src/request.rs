//! Requests on the shell's `HttpClient`: redirects to another origin are
//! followed here (the shell follows only within one origin), to `https:`
//! only, and credentials go only to the host the user confirmed and hosts
//! under its parent domain (D83 step 5).

use base64::Engine as _;
use nomailer_core::backend::mail::MailError;
use nomailer_core::shell::HttpClient;
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};

use crate::url::{Url, UrlError, host_allowed};

/// Redirects followed before giving up.
const MAX_REDIRECTS: usize = 5;

/// Codes carried by [`MailError::Rejected`], told apart by [`describe`].
pub mod code {
    /// A 401 that offers no `Basic` scheme (OAuth-only servers).
    pub const OTHER_AUTH: &str = "dav.otherAuth";
    /// A principal, home or redirect on a host credentials may not go to.
    pub const OTHER_SITE: &str = "dav.otherSite";
    /// `http:`, also as a redirect target.
    pub const NOT_SECURE: &str = "dav.notSecure";
    /// Not an `https:` URL.
    pub const INVALID: &str = "dav.invalid";
    /// Signed in, but neither calendars nor contacts were found.
    pub const NOTHING: &str = "dav.nothing";
    /// The server refused a request other than for the credentials.
    pub const FORBIDDEN: &str = "dav.forbidden";
}

/// What the user reads for a failure of a DAV account, or `None` for one
/// described as for any account (network errors, a refused password).
#[must_use]
pub fn describe(e: &MailError) -> Option<&'static str> {
    let MailError::Rejected(c) = e else {
        return None;
    };
    Some(match c.as_str() {
        code::OTHER_AUTH => "This server needs a sign-in NoMailer doesn't offer yet.",
        code::OTHER_SITE => {
            "This server sent your calendars to another site. Add them by hand if you trust it."
        }
        code::NOT_SECURE => "This address is not secure. Use an address that starts with https://.",
        code::INVALID => "Enter a server address that starts with https://.",
        code::NOTHING => "This server offers no calendars or contacts.",
        code::FORBIDDEN => "The server refused to show these calendars or contacts.",
        _ => return None,
    })
}

impl From<UrlError> for MailError {
    fn from(e: UrlError) -> Self {
        Self::Rejected(
            match e {
                UrlError::NotSecure => code::NOT_SECURE,
                UrlError::Invalid => code::INVALID,
            }
            .to_owned(),
        )
    }
}

/// Credentials and the host the user confirmed them for.
#[derive(Clone)]
pub struct Auth {
    header: String,
    pub context: Url,
}

impl std::fmt::Debug for Auth {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Auth")
            .field("context", &self.context.host())
            .finish()
    }
}

impl Auth {
    /// HTTP Basic credentials (RFC 7617) for `context`.
    #[must_use]
    pub fn basic(username: &str, password: &str, context: Url) -> Self {
        let token =
            base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}"));
        Self {
            header: format!("Basic {token}"),
            context,
        }
    }
}

/// A request to send.
pub struct Req<'a> {
    pub method: &'a str,
    pub url: Url,
    pub depth: Option<&'a str>,
    pub body: String,
    pub auth: Option<&'a Auth>,
    pub max_body: usize,
    /// The body's media type; XML when `None`.
    pub content_type: Option<&'a str>,
    /// Further headers (`If-Match`, `Destination`, …).
    pub headers: Vec<(&'static str, String)>,
}

/// A response and the URL that gave it (after redirects this backend
/// followed; the shell's own redirects within an origin are not seen).
pub struct Got {
    pub url: Url,
    pub response: HttpResponse,
}

/// The value of a response header.
#[must_use]
pub fn header<'a>(response: &'a HttpResponse, name: &str) -> Option<&'a str> {
    response
        .headers
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v.as_str())
}

/// Whether a 401 offers the `Basic` scheme (any of its challenges).
fn offers_basic(response: &HttpResponse) -> bool {
    response
        .headers
        .iter()
        .filter(|(k, _)| k.eq_ignore_ascii_case("WWW-Authenticate"))
        .any(|(_, v)| {
            v.split(',')
                .any(|c| c.trim_start().to_ascii_lowercase().starts_with("basic"))
        })
}

/// Sends a request. A 401 with credentials becomes
/// [`MailError::Authentication`] (or [`code::OTHER_AUTH`] when the server
/// offers no `Basic`), 429 and 5xx but 507 become [`MailError::Network`]; any other
/// status is returned for the caller to read.
///
/// # Errors
///
/// As above, and network failures, an unsafe redirect, or a URL credentials
/// may not go to.
pub async fn send<H: HttpClient>(http: &H, req: Req<'_>) -> Result<Got, MailError> {
    let mut url = req.url;
    for _ in 0..=MAX_REDIRECTS {
        let mut headers = vec![(
            "Content-Type".to_owned(),
            req.content_type
                .unwrap_or("application/xml; charset=utf-8")
                .to_owned(),
        )];
        for (k, v) in &req.headers {
            headers.push(((*k).to_owned(), v.clone()));
        }
        if let Some(d) = req.depth {
            headers.push(("Depth".into(), d.into()));
        }
        if let Some(auth) = req.auth {
            if !host_allowed(&auth.context, &url) {
                return Err(MailError::Rejected(code::OTHER_SITE.into()));
            }
            headers.push(("Authorization".into(), auth.header.clone()));
        }
        let response = http
            .send(HttpRequest {
                method: req.method.to_owned(),
                url: url.as_string(),
                headers,
                body: req.body.clone().into_bytes(),
                max_body: Some(req.max_body),
            })
            .await
            .map_err(|e| match e {
                HttpError::Network(detail) => MailError::Network(detail),
                HttpError::Timeout => {
                    MailError::Network("the server did not answer in time".into())
                }
            })?;
        match response.status {
            301 | 302 | 303 | 307 | 308 => {
                let location = header(&response, "Location")
                    .ok_or_else(|| MailError::Protocol("a redirect without a location".into()))?;
                url = url.join(location)?;
            }
            401 if req.auth.is_some() => {
                return Err(if offers_basic(&response) {
                    MailError::Authentication
                } else {
                    MailError::Rejected(code::OTHER_AUTH.into())
                });
            }
            // 507 (no room) is a refusal the caller reads.
            429 | 500..=506 | 508..=599 => {
                return Err(MailError::Network(format!(
                    "the server answered {}",
                    response.status
                )));
            }
            _ => {
                if response.body.len() > req.max_body {
                    return Err(MailError::Protocol(
                        "the server's answer is too large".into(),
                    ));
                }
                return Ok(Got { url, response });
            }
        }
    }
    Err(MailError::Protocol("too many redirects".into()))
}

/// Whether a 401 without credentials asks for a sign-in NoMailer offers.
#[must_use]
pub fn unauthenticated_offers_basic(response: &HttpResponse) -> bool {
    offers_basic(response)
}
