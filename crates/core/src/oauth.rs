//! The pure parts of an OAuth 2.0 sign-in from a native app (card ux-62,
//! D84): the authorization code flow with PKCE (RFC 7636) and a loopback
//! redirect (RFC 8252). See "Microsoft 365 sign-in (card ux-62, D84)" in the
//! architecture document.
//!
//! Nothing here opens a socket, reads the clock or draws random bytes by
//! itself (invariant 3): the shell passes its [`Random`] and the current
//! time. The web client's `ui/src/oauth/flow.ts` is the model for the same
//! steps in TypeScript.
//!
//! Tokens are secrets (invariant 8). The types that hold one print nothing
//! of it in their `Debug` output.

use std::fmt;

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::shell::Random;

/// An access token is renewed when it has less than this left, in
/// milliseconds (five minutes, D84).
pub const RENEW_MARGIN_MS: i64 = 5 * 60 * 1000;

/// The lifetime assumed when a token answer names none, in seconds. Short,
/// so a missing value costs a renewal rather than a refused sign-in.
pub const DEFAULT_LIFETIME_S: u64 = 300;

/// The longest lifetime believed, in seconds (one day plus margin; Microsoft
/// issues at most about 28 hours). A larger value is treated as this one.
const MAX_LIFETIME_S: u64 = 30 * 60 * 60;

/// Base64url without padding (RFC 4648 section 5), as PKCE and JWTs use it.
#[must_use]
pub fn base64url(bytes: &[u8]) -> String {
    crate::mime::base64(bytes)
        .trim_end_matches('=')
        .chars()
        .map(|c| match c {
            '+' => '-',
            '/' => '_',
            other => other,
        })
        .collect()
}

/// Decodes base64url with or without padding; `None` when it is not.
#[must_use]
pub fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    let body = text.trim_end_matches('=');
    if body.contains(['+', '/', '=']) {
        return None;
    }
    let mut standard: String = body
        .chars()
        .map(|c| match c {
            '-' => '+',
            '_' => '/',
            other => other,
        })
        .collect();
    while !standard.len().is_multiple_of(4) {
        standard.push('=');
    }
    crate::mime::base64_decode(&standard)
}

/// A PKCE pair (RFC 7636): the verifier stays in the process, the challenge
/// goes into the authorization address.
#[derive(Clone, PartialEq, Eq)]
pub struct Pkce {
    pub verifier: String,
    pub challenge: String,
}

impl fmt::Debug for Pkce {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pkce").finish_non_exhaustive()
    }
}

impl Pkce {
    /// A new verifier of 32 random bytes (43 characters, RFC 7636 section
    /// 4.1) and its `S256` challenge.
    #[must_use]
    pub fn new(random: &impl Random) -> Self {
        let mut bytes = [0u8; 32];
        random.fill_bytes(&mut bytes);
        Self::from_verifier(base64url(&bytes))
    }

    /// The pair for a given verifier.
    #[must_use]
    pub fn from_verifier(verifier: String) -> Self {
        let challenge = challenge_s256(&verifier);
        Self {
            verifier,
            challenge,
        }
    }
}

/// The `S256` challenge of a verifier: base64url(SHA-256(verifier)).
#[must_use]
pub fn challenge_s256(verifier: &str) -> String {
    base64url(&Sha256::digest(verifier.as_bytes()))
}

/// A new `state` value: 128 random bits as base64url (22 characters).
#[must_use]
pub fn new_state(random: &impl Random) -> String {
    let mut bytes = [0u8; 16];
    random.fill_bytes(&mut bytes);
    base64url(&bytes)
}

/// Percent-encodes a form or query value (`application/x-www-form-urlencoded`
/// with `%20` for a space, which every server reads): unreserved characters
/// (RFC 3986 section 2.3) stay, every other byte of the UTF-8 text is
/// escaped.
#[must_use]
pub fn form_encode_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for b in value.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.' | b'_' | b'~') {
            out.push(char::from(b));
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Joins name and value pairs as a form body or query.
#[must_use]
pub fn form_encode(pairs: &[(&str, &str)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{}={}", form_encode_value(k), form_encode_value(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// Decodes one form or query value: `+` is a space, `%XX` a byte. `None`
/// for a broken escape or text that is not UTF-8.
#[must_use]
pub fn form_decode_value(value: &str) -> Option<String> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => {
                let hex = value.get(i + 1..i + 3)?;
                out.push(u8::from_str_radix(hex, 16).ok()?);
                i += 2;
            }
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8(out).ok()
}

/// The pairs of a query (without the leading `?`). A pair that cannot be
/// decoded is left out.
#[must_use]
pub fn parse_query(query: &str) -> Vec<(String, String)> {
    query
        .split('&')
        .filter(|p| !p.is_empty())
        .filter_map(|pair| {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            Some((form_decode_value(k)?, form_decode_value(v)?))
        })
        .collect()
}

/// What the browser is sent to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuthorizationRequest<'a> {
    /// The authorization endpoint, `https:`.
    pub endpoint: &'a str,
    pub client_id: &'a str,
    pub redirect_uri: &'a str,
    pub scopes: &'a [&'a str],
    pub state: &'a str,
    /// The `S256` challenge.
    pub challenge: &'a str,
    /// Pre-fills the sign-in page with the address typed.
    pub login_hint: Option<&'a str>,
    /// Further parameters the provider needs (`response_mode`).
    pub extra: &'a [(&'a str, &'a str)],
}

/// The authorization address for `request`.
#[must_use]
pub fn authorization_url(request: &AuthorizationRequest<'_>) -> String {
    let scope = request.scopes.join(" ");
    let mut pairs: Vec<(&str, &str)> = vec![
        ("client_id", request.client_id),
        ("response_type", "code"),
        ("redirect_uri", request.redirect_uri),
    ];
    pairs.extend_from_slice(request.extra);
    pairs.extend_from_slice(&[
        ("scope", &scope),
        ("state", request.state),
        ("code_challenge", request.challenge),
        ("code_challenge_method", "S256"),
    ]);
    if let Some(hint) = request.login_hint {
        pairs.push(("login_hint", hint));
    }
    let separator = if request.endpoint.contains('?') {
        '&'
    } else {
        '?'
    };
    format!("{}{separator}{}", request.endpoint, form_encode(&pairs))
}

/// The form body that trades an authorization code for tokens (RFC 6749
/// section 4.1.3, RFC 7636 section 4.5). A public client sends no secret.
#[must_use]
pub fn code_exchange_body(
    code: &str,
    client_id: &str,
    redirect_uri: &str,
    verifier: &str,
    scopes: &[&str],
) -> String {
    let scope = scopes.join(" ");
    form_encode(&[
        ("client_id", client_id),
        ("grant_type", "authorization_code"),
        ("code", code),
        ("redirect_uri", redirect_uri),
        ("code_verifier", verifier),
        ("scope", &scope),
    ])
}

/// The form body that renews an access token (RFC 6749 section 6).
#[must_use]
pub fn refresh_body(refresh_token: &str, client_id: &str, scopes: &[&str]) -> String {
    let scope = scopes.join(" ");
    form_encode(&[
        ("client_id", client_id),
        ("grant_type", "refresh_token"),
        ("refresh_token", refresh_token),
        ("scope", &scope),
    ])
}

/// A successful token answer (RFC 6749 section 5.1).
#[derive(Clone, PartialEq, Eq)]
pub struct TokenResponse {
    pub access_token: String,
    /// A new refresh token, when the server rotates it.
    pub refresh_token: Option<String>,
    pub id_token: Option<String>,
    /// Seconds, as the server named them, at most a day and a few hours;
    /// [`DEFAULT_LIFETIME_S`] when it named none.
    pub expires_in: u64,
}

impl fmt::Debug for TokenResponse {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TokenResponse")
            .field("refresh_token", &self.refresh_token.is_some())
            .field("id_token", &self.id_token.is_some())
            .field("expires_in", &self.expires_in)
            .finish_non_exhaustive()
    }
}

/// An error answer of the authorization or token endpoint (RFC 6749
/// sections 4.1.2.1 and 5.2). The description may name the user, the
/// tenant and trace ids, so it is never logged or shown; only `error` and
/// the provider's numeric codes are.
#[derive(Clone, PartialEq, Eq)]
pub struct OAuthError {
    /// The error code, such as `invalid_grant`.
    pub error: String,
    pub description: Option<String>,
    /// Numeric codes the provider lists in `error_codes` (Microsoft).
    pub codes: Vec<u64>,
}

impl fmt::Debug for OAuthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("OAuthError")
            .field("error", &self.error)
            .field("codes", &self.codes)
            .finish_non_exhaustive()
    }
}

/// What an error means for the account, whoever the provider is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorClass {
    /// The grant is no longer good: the user must sign in again in the
    /// browser (`invalid_grant`, `interaction_required`, `login_required`,
    /// `consent_required`).
    SignInAgain,
    /// The user cancelled or declined on the sign-in page.
    Cancelled,
    /// A fault of the server; the same request may work later.
    Temporary,
    /// Anything else: a fault of the app's request or registration.
    Other,
}

impl OAuthError {
    /// The class of this error.
    #[must_use]
    pub fn class(&self) -> ErrorClass {
        match self.error.as_str() {
            "invalid_grant" | "interaction_required" | "login_required" | "consent_required" => {
                ErrorClass::SignInAgain
            }
            "access_denied" => ErrorClass::Cancelled,
            "server_error" | "temporarily_unavailable" => ErrorClass::Temporary,
            _ => ErrorClass::Other,
        }
    }
}

/// Why a token answer could not be used.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TokenError {
    /// The server refused the request.
    Refused(OAuthError),
    /// The answer is not a token answer: the reason, without its content.
    Malformed(&'static str),
}

/// Reads the body of a token endpoint answer. `status` is the HTTP status:
/// a `2xx` answer must hold a bearer token, any other one an error object.
///
/// # Errors
///
/// [`TokenError::Refused`] for an error object, [`TokenError::Malformed`]
/// for anything else that is not a usable token.
pub fn parse_token_response(status: u16, body: &[u8]) -> Result<TokenResponse, TokenError> {
    let value: Value =
        serde_json::from_slice(body).map_err(|_| TokenError::Malformed("not JSON"))?;
    if !(200..300).contains(&status) || value.get("error").is_some() {
        return Err(match error_of(&value) {
            Some(error) => TokenError::Refused(error),
            None => TokenError::Malformed("an error answer without an error code"),
        });
    }
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
    };
    let access_token = text("access_token").ok_or(TokenError::Malformed("no access token"))?;
    if !is_token_text(&access_token) {
        return Err(TokenError::Malformed(
            "an access token with unusable characters",
        ));
    }
    if let Some(kind) = text("token_type")
        && !kind.eq_ignore_ascii_case("bearer")
    {
        return Err(TokenError::Malformed("not a bearer token"));
    }
    let refresh_token = text("refresh_token").filter(|t| is_token_text(t));
    let expires_in = match value.get("expires_in") {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().parse::<u64>().ok(),
        _ => None,
    }
    .filter(|n| *n > 0)
    .map_or(DEFAULT_LIFETIME_S, |n| n.min(MAX_LIFETIME_S));
    Ok(TokenResponse {
        access_token,
        refresh_token,
        id_token: text("id_token"),
        expires_in,
    })
}

/// A token is sent in an `XOAUTH2` string and an HTTP header: printable
/// ASCII without spaces only, so it can never break a line or a field.
fn is_token_text(token: &str) -> bool {
    token.bytes().all(|b| b.is_ascii_graphic())
}

fn error_of(value: &Value) -> Option<OAuthError> {
    let error = value.get("error")?.as_str()?.to_owned();
    if error.is_empty() {
        return None;
    }
    let description = value
        .get("error_description")
        .and_then(Value::as_str)
        .map(str::to_owned);
    let codes = value
        .get("error_codes")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_u64).collect())
        .unwrap_or_default();
    Some(OAuthError {
        error,
        description,
        codes,
    })
}

/// What a request to the loopback redirect brought.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Redirect {
    /// The authorization code.
    Code(String),
    /// The provider's error.
    Error(OAuthError),
    /// Not an answer to this sign-in: no `state`, another `state`, or
    /// neither a code nor an error. It must not end the sign-in.
    NotOurs,
}

/// Reads the query of a request to the redirect address. Only an answer
/// whose `state` equals `expected_state` counts (RFC 6749 section 10.12),
/// compared in constant time.
#[must_use]
pub fn parse_redirect(query: &str, expected_state: &str) -> Redirect {
    let pairs = parse_query(query);
    let get = |key: &str| {
        let mut found = pairs.iter().filter(|(k, _)| k == key);
        match (found.next(), found.next()) {
            (Some((_, v)), None) => Some(v.as_str()),
            // A repeated parameter is not an answer.
            _ => None,
        }
    };
    let Some(state) = get("state") else {
        return Redirect::NotOurs;
    };
    if !constant_time_eq(state.as_bytes(), expected_state.as_bytes()) {
        return Redirect::NotOurs;
    }
    if let Some(error) = get("error").filter(|e| !e.is_empty()) {
        return Redirect::Error(OAuthError {
            error: error.to_owned(),
            description: get("error_description").map(str::to_owned),
            codes: Vec::new(),
        });
    }
    match get("code").filter(|c| !c.is_empty()) {
        Some(code) => Redirect::Code(code.to_owned()),
        None => Redirect::NotOurs,
    }
}

/// Equality that takes as long for every pair of the same length.
#[must_use]
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// The claims of an ID token that the sign-in reads.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct IdClaims {
    pub email: Option<String>,
    pub preferred_username: Option<String>,
    /// The tenant (Microsoft).
    pub tid: Option<String>,
}

impl fmt::Debug for IdClaims {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Addresses stay out of logs.
        f.debug_struct("IdClaims").finish_non_exhaustive()
    }
}

/// Reads the claims of an ID token without checking its signature: it came
/// straight from the token endpoint over TLS (OpenID Connect Core section
/// 3.1.3.7, which allows this for the code flow). `None` when it is not a
/// JWT with a JSON payload.
#[must_use]
pub fn id_claims(id_token: &str) -> Option<IdClaims> {
    let mut parts = id_token.split('.');
    let (_, payload, _) = (parts.next()?, parts.next()?, parts.next()?);
    let value: Value = serde_json::from_slice(&base64url_decode(payload)?).ok()?;
    let text = |key: &str| {
        value
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
            .map(|s| s.trim().to_owned())
    };
    Some(IdClaims {
        email: text("email"),
        preferred_username: text("preferred_username"),
        tid: text("tid"),
    })
}

impl IdClaims {
    /// Whether the user signed in as `address`: it equals `email` or
    /// `preferred_username`, ignoring case. A guard against signing in as
    /// the wrong account, not an authorization.
    #[must_use]
    pub fn is_address(&self, address: &str) -> bool {
        let address = address.trim();
        [&self.email, &self.preferred_username]
            .into_iter()
            .flatten()
            .any(|a| a.eq_ignore_ascii_case(address))
    }

    /// The address the user signed in as, for "You signed in as …":
    /// `email`, else `preferred_username` when it looks like an address.
    #[must_use]
    pub fn signed_in_as(&self) -> Option<&str> {
        self.email.as_deref().or_else(|| {
            self.preferred_username
                .as_deref()
                .filter(|name| name.contains('@'))
        })
    }
}

/// When a token received at `now_ms` with `expires_in` seconds stops
/// working, in milliseconds since the epoch.
#[must_use]
pub fn expires_at(now_ms: i64, expires_in: u64) -> i64 {
    let ms = i64::try_from(expires_in.min(MAX_LIFETIME_S)).unwrap_or(0) * 1000;
    now_ms.saturating_add(ms)
}

/// Whether a token that stops working at `expires_at_ms` must be renewed
/// before it is used at `now_ms`: less than [`RENEW_MARGIN_MS`] is left.
#[must_use]
pub fn needs_renewal(now_ms: i64, expires_at_ms: i64) -> bool {
    now_ms >= expires_at_ms.saturating_sub(RENEW_MARGIN_MS)
}

#[cfg(test)]
#[path = "oauth_tests.rs"]
mod tests;
