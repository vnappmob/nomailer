//! Session discovery, the request and response envelope (RFC 8620 sections
//! 2 and 3) and blob download, over the shell's [`HttpClient`] (D12).

use std::fmt;

use base64::Engine as _;
use nomailer_core::backend::mail::MailError;
use nomailer_core::shell::HttpClient;
use nomailer_core::shell::http::{HttpError, HttpRequest, HttpResponse};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::url::{Origin, expand, resolve};

pub const CAP_CORE: &str = "urn:ietf:params:jmap:core";
pub const CAP_MAIL: &str = "urn:ietf:params:jmap:mail";
pub const CAP_SUBMISSION: &str = "urn:ietf:params:jmap:submission";
pub const CAP_QUOTA: &str = "urn:ietf:params:jmap:quota";
pub const CAP_VACATION: &str = "urn:ietf:params:jmap:vacationresponse";
pub const CAP_SIEVE: &str = "urn:ietf:params:jmap:sieve";
pub const CAP_CALENDARS: &str = "urn:ietf:params:jmap:calendars";
pub const CAP_CONTACTS: &str = "urn:ietf:params:jmap:contacts";
pub const CAP_PRINCIPALS: &str = "urn:ietf:params:jmap:principals";
pub const CAP_AVAILABILITY: &str = "urn:ietf:params:jmap:principals:availability";
pub const CAP_MAIL_SHARE: &str = "urn:ietf:params:jmap:mail:share";
pub const CAP_PRINCIPALS_OWNER: &str = "urn:ietf:params:jmap:principals:owner";
/// Blob management (RFC 9404): `Blob/get` returns blob contents in a
/// method response (card perf-07, D109).
pub const CAP_BLOB: &str = "urn:ietf:params:jmap:blob";

/// Username and password for HTTP Basic authentication. `Debug` never shows
/// the password.
#[derive(Clone)]
pub struct Credentials {
    pub username: String,
    pub password: String,
}

impl fmt::Debug for Credentials {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Credentials")
            .field("username", &self.username)
            .field("password", &"<redacted>")
            .finish()
    }
}

/// The parts of the session resource the mail backend uses.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// Absolute URL of the session resource that was fetched.
    pub url: String,
    pub api_url: String,
    pub download_url: String,
    pub upload_url: String,
    /// Largest blob the server accepts, in bytes, when it says so
    /// (`maxSizeUpload` of the core capability).
    pub max_size_upload: Option<u64>,
    /// Primary account for mail.
    pub account_id: String,
    /// The server offers JMAP submission (RFC 8621 section 7).
    pub can_submit: bool,
    /// The longest delay, in seconds, the server accepts for a delayed
    /// send: the account's `maxDelayedSend`, when it also lists
    /// `FUTURERELEASE` among its submission extensions; `None` otherwise.
    pub max_delayed_send: Option<u64>,
    /// The account's submission extensions list `DSN` (RFC 8621 section
    /// 1.3.2), so delivery status notifications can be asked for.
    pub can_dsn: bool,
    /// The most attachment bytes one message may carry: the mail account's
    /// `maxSizeAttachmentsPerEmail`, bounded by what fits `maxSizeUpload`
    /// once base64-encoded, when either is stated (card p4-20).
    pub attachment_limit: Option<u64>,
    /// The server and the mail account both offer `Quota` (RFC 9425).
    pub can_quota: bool,
    /// The server and the mail account both offer `VacationResponse`
    /// (RFC 8621 section 1.3.3).
    pub can_auto_reply: bool,
    /// The server and the mail account both offer Sieve scripts (RFC 9661
    /// section 1.2).
    pub can_sieve: bool,
    /// The Sieve extensions the account accepts (`sieveExtensions`).
    pub sieve_extensions: Vec<String>,
    /// Primary account for calendars, when the server offers JMAP for
    /// Calendars (P3).
    pub calendars_account_id: Option<String>,
    /// Primary account for contacts, when the server offers JMAP for
    /// Contacts (P3).
    pub contacts_account_id: Option<String>,
    /// Most objects one `get` may ask for (`maxObjectsInGet` of the core
    /// capability), when the server says so.
    pub max_objects_in_get: Option<u64>,
    /// Most requests the server handles at once for the user
    /// (`maxConcurrentRequests` of the core capability), when it says so.
    pub max_concurrent_requests: Option<u64>,
    /// The server and the mail account both offer blob management
    /// (RFC 9404), so `Blob/get` can return raw messages (card perf-07).
    pub can_blob: bool,
    /// URI template of the push stream (RFC 8620 section 7.3), on the
    /// session's origin; `None` when the server offers no push over
    /// EventSource.
    pub event_source_url: Option<String>,
    /// Account for free/busy lookups, when the server offers
    /// `Principal/getAvailability` (JMAP for Calendars).
    pub availability_account_id: Option<String>,
    /// The user's own principal (`currentUserPrincipalId` of the principals
    /// capability), when the server says so.
    pub current_user_principal_id: Option<String>,
    /// The mail account offers JMAP Mail Sharing (`shareWith` on folders).
    pub can_share_mail: bool,
    /// The server offers principals (RFC 9670) for the mail account: a
    /// directory to search and principals to share with.
    pub can_principals: bool,
    /// Every account the session lists other than the user's own
    /// (`isPersonal: false`), in the session's order (cards p4-16, p4-17).
    pub other_accounts: Vec<OtherAccount>,
    /// The session's primary mail account, also after
    /// [`JmapClient::use_account`] moved `account_id` to a linked one.
    pub primary_account_id: String,
}

/// An account of another user that the session lists (RFC 9670 section 1.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OtherAccount {
    pub id: String,
    pub name: String,
    pub is_read_only: bool,
    /// The capabilities the session lists for the account.
    pub capabilities: Vec<String>,
    /// The owner's principal (`principals:owner`), when the server says.
    pub owner_principal: Option<String>,
    /// The `maxDelayedSend` of the account's submission capability, as for
    /// the primary account.
    pub max_delayed_send: Option<u64>,
}

impl OtherAccount {
    #[must_use]
    pub fn has(&self, capability: &str) -> bool {
        self.capabilities.iter().any(|c| c == capability)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SessionDoc {
    capabilities: serde_json::Map<String, Value>,
    primary_accounts: std::collections::HashMap<String, String>,
    #[serde(default)]
    accounts: std::collections::HashMap<String, AccountDoc>,
    api_url: String,
    download_url: String,
    #[serde(default)]
    event_source_url: Option<String>,
    upload_url: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AccountDoc {
    #[serde(default)]
    account_capabilities: serde_json::Map<String, Value>,
    #[serde(default)]
    name: String,
    #[serde(default = "personal_default")]
    is_personal: bool,
    #[serde(default)]
    is_read_only: bool,
}

/// An account without `isPersonal` is taken as the user's own, so a server
/// that leaves the property out shows no linked accounts.
fn personal_default() -> bool {
    true
}

/// The accounts of other users the session lists, with mail, calendars or
/// contacts.
fn other_accounts(doc: &SessionDoc) -> Vec<OtherAccount> {
    let mut list: Vec<OtherAccount> = doc
        .accounts
        .iter()
        .filter(|(_, a)| !a.is_personal)
        .filter(|(_, a)| {
            [CAP_MAIL, CAP_CALENDARS, CAP_CONTACTS]
                .iter()
                .any(|c| a.account_capabilities.contains_key(*c))
        })
        .map(|(id, a)| OtherAccount {
            id: id.clone(),
            name: a.name.clone(),
            is_read_only: a.is_read_only,
            capabilities: a.account_capabilities.keys().cloned().collect(),
            owner_principal: a
                .account_capabilities
                .get(CAP_PRINCIPALS_OWNER)
                .and_then(|c| c.get("principalId"))
                .and_then(Value::as_str)
                .map(str::to_owned),
            max_delayed_send: a
                .account_capabilities
                .get(CAP_SUBMISSION)
                .and_then(delayed_send_limit),
        })
        .collect();
    // The session's map has no order; ids give a stable one.
    list.sort_by(|a, b| a.id.cmp(&b.id));
    list
}

/// The delayed-send limit of an account's submission capability
/// (RFC 8621 section 1.3.3): `maxDelayedSend` when it is above zero and
/// `FUTURERELEASE` is among the submission extensions.
fn delayed_send_limit(capability: &Value) -> Option<u64> {
    let max = capability
        .get("maxDelayedSend")?
        .as_u64()
        .filter(|m| *m > 0)?;
    capability
        .get("submissionExtensions")?
        .as_object()?
        .keys()
        .any(|k| k.eq_ignore_ascii_case("FUTURERELEASE"))
        .then_some(max)
}

/// True when the submission capability lists `extension` among its
/// `submissionExtensions`, whose keys are EHLO keywords (RFC 8621 section
/// 1.3.2).
fn has_submission_extension(capability: &Value, extension: &str) -> bool {
    capability
        .get("submissionExtensions")
        .and_then(Value::as_object)
        .is_some_and(|e| e.keys().any(|k| k.eq_ignore_ascii_case(extension)))
}

/// The attachment limit of a mail account (card p4-20): its
/// `maxSizeAttachmentsPerEmail` when above zero, bounded by three quarters of
/// `max_size_upload` less 256 KiB, since the message is uploaded base64-encoded
/// with its headers and text.
fn attachment_limit(mail: Option<&Value>, max_size_upload: Option<u64>) -> Option<u64> {
    let stated = mail
        .and_then(|c| c.get("maxSizeAttachmentsPerEmail"))
        .and_then(Value::as_u64)
        .filter(|m| *m > 0);
    let fits = max_size_upload.map(|u| (u / 4 * 3).saturating_sub(256 * 1024));
    match (stated, fits) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (a, b) => a.or(b),
    }
}

/// A method-level error response (RFC 8620 section 3.6.2).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MethodError {
    pub kind: String,
}

/// The arguments of one method response, or its error.
pub type MethodResult = Result<Value, MethodError>;

/// Turns the address a user typed into the URL to fetch the session from:
/// a bare origin gets `/.well-known/jmap` (RFC 8620 section 2.2).
///
/// # Errors
///
/// Refuses anything but `https`, and plain `http` to anything but a loopback
/// address, so a password is never sent unencrypted over a network.
pub fn session_url(input: &str) -> Result<String, MailError> {
    let input = input.trim();
    let origin = Origin::of(input).ok_or_else(|| {
        MailError::InvalidReference("the server address must start with https://".into())
    })?;
    if origin.scheme != "https" && !origin.is_loopback() {
        return Err(MailError::InvalidReference(
            "the server address must use https:// (plain http is allowed only for this computer)"
                .into(),
        ));
    }
    let prefix = origin.as_prefix();
    let rest = input
        .get(prefix.len()..)
        .unwrap_or_default()
        .trim_end_matches('/');
    Ok(if rest.is_empty() {
        format!("{prefix}/.well-known/jmap")
    } else {
        input.to_owned()
    })
}

/// A connection to one JMAP account.
pub struct JmapClient<H> {
    http: H,
    authorization: String,
    session: Session,
}

impl<H> fmt::Debug for JmapClient<H> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("JmapClient")
            .field("session", &self.session)
            .finish_non_exhaustive()
    }
}

fn http_error(e: HttpError) -> MailError {
    match e {
        HttpError::Network(detail) => MailError::Network(detail),
        HttpError::Timeout => MailError::Network("the server did not answer in time".into()),
    }
}

fn check_status(response: &HttpResponse) -> Result<(), MailError> {
    match response.status {
        200..=299 => Ok(()),
        401 | 403 => Err(MailError::Authentication),
        404 => Err(MailError::NotFound),
        429 => Err(MailError::Network(
            "the server is limiting requests; try again later".into(),
        )),
        // Retried by the operation queue; every write is idempotent.
        500..=599 => Err(MailError::Network(format!(
            "the server reported a temporary error, HTTP status {}",
            response.status
        ))),
        status => Err(MailError::Protocol(format!("HTTP status {status}"))),
    }
}

fn json_body<T: serde::de::DeserializeOwned>(response: &HttpResponse) -> Result<T, MailError> {
    serde_json::from_slice(&response.body)
        // The serde message can quote server data, so it is not passed on.
        .map_err(|_| MailError::Protocol("the response is not valid JSON".into()))
}

impl<H: HttpClient> JmapClient<H> {
    /// Fetches the session resource and checks that the account offers mail.
    ///
    /// # Errors
    ///
    /// Fails on a refused address or credentials, a network error, or a
    /// session without a mail account.
    pub async fn connect(
        http: H,
        server: &str,
        credentials: &Credentials,
    ) -> Result<Self, MailError> {
        let token = base64::engine::general_purpose::STANDARD
            .encode(format!("{}:{}", credentials.username, credentials.password));
        Self::connect_authorized(http, server, format!("Basic {token}")).await
    }

    /// Like [`Self::connect`], with an OAuth access token sent as a Bearer
    /// credential.
    ///
    /// # Errors
    ///
    /// See [`Self::connect`].
    pub async fn connect_bearer(
        http: H,
        server: &str,
        access_token: &str,
    ) -> Result<Self, MailError> {
        Self::connect_authorized(http, server, format!("Bearer {access_token}")).await
    }

    async fn connect_authorized(
        http: H,
        server: &str,
        authorization: String,
    ) -> Result<Self, MailError> {
        let url = session_url(server)?;
        let response = http
            .send(HttpRequest {
                method: "GET".into(),
                url: url.clone(),
                headers: vec![
                    ("Authorization".into(), authorization.clone()),
                    ("Accept".into(), "application/json".into()),
                ],
                body: Vec::new(),
                max_body: None,
            })
            .await
            .map_err(http_error)?;
        check_status(&response)?;
        let doc: SessionDoc = json_body(&response)?;
        if !doc.capabilities.contains_key(CAP_MAIL) {
            return Err(MailError::Unsupported(
                "the server does not offer JMAP mail",
            ));
        }
        let account_id = doc
            .primary_accounts
            .get(CAP_MAIL)
            .cloned()
            .ok_or(MailError::Unsupported("the account has no mail"))?;
        let can_auto_reply = doc.capabilities.contains_key(CAP_VACATION)
            && doc
                .accounts
                .get(&account_id)
                .is_some_and(|a| a.account_capabilities.contains_key(CAP_VACATION));
        let sieve = doc
            .accounts
            .get(&account_id)
            .and_then(|a| a.account_capabilities.get(CAP_SIEVE))
            .filter(|_| doc.capabilities.contains_key(CAP_SIEVE));
        let primary = |cap: &str| {
            doc.capabilities
                .contains_key(cap)
                .then(|| doc.primary_accounts.get(cap).cloned())
                .flatten()
        };
        let availability_account_id =
            primary(CAP_AVAILABILITY).filter(|_| doc.capabilities.contains_key(CAP_PRINCIPALS));
        let current_user_principal_id = availability_account_id
            .as_ref()
            .and_then(|a| doc.accounts.get(a))
            .and_then(|a| a.account_capabilities.get(CAP_PRINCIPALS))
            .and_then(|c| c.get("currentUserPrincipalId"))
            .and_then(Value::as_str)
            .map(str::to_owned);
        let max_size_upload = doc
            .capabilities
            .get(CAP_CORE)
            .and_then(|c| c.get("maxSizeUpload"))
            .and_then(Value::as_u64);
        let session = Session {
            attachment_limit: attachment_limit(
                doc.accounts
                    .get(&account_id)
                    .and_then(|a| a.account_capabilities.get(CAP_MAIL)),
                max_size_upload,
            ),
            availability_account_id,
            current_user_principal_id,
            calendars_account_id: primary(CAP_CALENDARS),
            contacts_account_id: primary(CAP_CONTACTS),
            max_objects_in_get: doc
                .capabilities
                .get(CAP_CORE)
                .and_then(|c| c.get("maxObjectsInGet"))
                .and_then(Value::as_u64),
            max_concurrent_requests: doc
                .capabilities
                .get(CAP_CORE)
                .and_then(|c| c.get("maxConcurrentRequests"))
                .and_then(Value::as_u64),
            can_blob: doc.capabilities.contains_key(CAP_BLOB)
                && doc
                    .accounts
                    .get(&account_id)
                    .is_some_and(|a| a.account_capabilities.contains_key(CAP_BLOB)),
            can_sieve: sieve.is_some(),
            sieve_extensions: sieve
                .and_then(|c| c.get("sieveExtensions"))
                .and_then(Value::as_array)
                .map(|list| {
                    list.iter()
                        .filter_map(|e| e.as_str().map(str::to_owned))
                        .collect()
                })
                .unwrap_or_default(),
            can_submit: doc.capabilities.contains_key(CAP_SUBMISSION),
            max_delayed_send: doc
                .accounts
                .get(&account_id)
                .and_then(|a| a.account_capabilities.get(CAP_SUBMISSION))
                .and_then(delayed_send_limit),
            can_dsn: doc
                .accounts
                .get(&account_id)
                .and_then(|a| a.account_capabilities.get(CAP_SUBMISSION))
                .is_some_and(|c| has_submission_extension(c, "DSN")),
            can_quota: doc.capabilities.contains_key(CAP_QUOTA)
                && doc
                    .accounts
                    .get(&account_id)
                    .is_some_and(|a| a.account_capabilities.contains_key(CAP_QUOTA)),
            can_auto_reply,
            api_url: same_origin(&url, &doc.api_url)?,
            download_url: same_origin(&url, &doc.download_url)?,
            event_source_url: match doc.event_source_url.as_deref() {
                Some(template) => Some(same_origin(&url, template)?),
                None => None,
            },
            upload_url: same_origin(&url, &doc.upload_url)?,
            max_size_upload,
            can_share_mail: doc.capabilities.contains_key(CAP_MAIL)
                && doc
                    .accounts
                    .get(&account_id)
                    .is_some_and(|a| a.account_capabilities.contains_key(CAP_MAIL_SHARE)),
            can_principals: doc.capabilities.contains_key(CAP_PRINCIPALS)
                && doc
                    .accounts
                    .get(&account_id)
                    .is_some_and(|a| a.account_capabilities.contains_key(CAP_PRINCIPALS)),
            other_accounts: other_accounts(&doc),
            primary_account_id: account_id.clone(),
            url,
            account_id,
        };
        Ok(Self {
            http,
            authorization,
            session,
        })
    }

    #[must_use]
    pub fn session(&self) -> &Session {
        &self.session
    }

    /// Makes every later call address the linked account `id` instead of
    /// the primary one (cards p4-16, p4-17): mail, calendars and contacts
    /// where that account offers them, and only the features it lists
    /// (on the reference server, no submission, quota, rules or automatic
    /// replies).
    ///
    /// # Errors
    ///
    /// Fails with [`MailError::NotFound`] when the session no longer lists
    /// the account, which means access was withdrawn.
    pub fn use_account(&mut self, id: &str) -> Result<(), MailError> {
        let other = self
            .session
            .other_accounts
            .iter()
            .find(|a| a.id == id)
            .cloned()
            .ok_or(MailError::NotFound)?;
        let s = &mut self.session;
        s.account_id = other.id.clone();
        s.can_submit = other.has(CAP_SUBMISSION);
        s.max_delayed_send = other.max_delayed_send;
        s.can_quota = s.can_quota && other.has(CAP_QUOTA);
        s.can_auto_reply = s.can_auto_reply && other.has(CAP_VACATION);
        s.can_sieve = s.can_sieve && other.has(CAP_SIEVE);
        s.calendars_account_id = other.has(CAP_CALENDARS).then(|| other.id.clone());
        s.contacts_account_id = other.has(CAP_CONTACTS).then(|| other.id.clone());
        s.can_share_mail = other.has(CAP_MAIL_SHARE);
        s.can_principals = s.can_principals && other.has(CAP_PRINCIPALS);
        s.can_blob = s.can_blob && other.has(CAP_BLOB);
        Ok(())
    }

    /// The account principals are looked up in: the primary account's, as
    /// the user's own principal and the directory belong to it.
    #[must_use]
    pub fn principals_account(&self) -> &str {
        &self.session.primary_account_id
    }

    /// The request that opens the account's push stream for `types`, never
    /// closed by the server after an event, with a ping every `ping_seconds`
    /// (RFC 8620 section 7.3). `None` when the server offers no EventSource.
    /// The shell sends it and reads the response as a stream; it carries
    /// the account's credentials.
    #[must_use]
    pub fn event_source_request(&self, types: &[&str], ping_seconds: u32) -> Option<HttpRequest> {
        let template = self.session.event_source_url.as_deref()?;
        let ping = ping_seconds.to_string();
        let types = types.join(",");
        // The template's commas between types must stay literal.
        let url =
            expand(template, &[("closeafter", "no"), ("ping", &ping)]).replace("{types}", &types);
        Some(HttpRequest {
            method: "GET".into(),
            url,
            headers: vec![
                ("Authorization".into(), self.authorization.clone()),
                ("Accept".into(), "text/event-stream".into()),
                ("Cache-Control".into(), "no-cache".into()),
            ],
            body: Vec::new(),
            max_body: None,
        })
    }

    /// Sends method calls in one request and returns their responses in
    /// order, matched by call id.
    ///
    /// # Errors
    ///
    /// Fails on a request-level error (HTTP status, invalid JSON, a missing
    /// response). Method-level errors are returned per call.
    pub async fn call(&self, calls: &[(&str, Value)]) -> Result<Vec<MethodResult>, MailError> {
        self.call_using(&[], calls).await
    }

    /// Like [`Self::call`], naming further capabilities in `using`; only
    /// capabilities the session offers may be named.
    ///
    /// # Errors
    ///
    /// As [`Self::call`].
    pub async fn call_using(
        &self,
        extra: &[&str],
        calls: &[(&str, Value)],
    ) -> Result<Vec<MethodResult>, MailError> {
        let method_calls: Vec<Value> = calls
            .iter()
            .enumerate()
            .map(|(i, (name, args))| json!([name, args, i.to_string()]))
            .collect();
        let mut using = vec![CAP_CORE, CAP_MAIL];
        if self.session.can_submit {
            using.push(CAP_SUBMISSION);
        }
        if self.session.can_share_mail {
            using.push(CAP_MAIL_SHARE);
        }
        using.extend_from_slice(extra);
        let body = json!({ "using": using, "methodCalls": method_calls });
        let response = self
            .http
            .send(HttpRequest {
                method: "POST".into(),
                url: self.session.api_url.clone(),
                headers: vec![
                    ("Authorization".into(), self.authorization.clone()),
                    ("Content-Type".into(), "application/json".into()),
                    ("Accept".into(), "application/json".into()),
                ],
                body: body.to_string().into_bytes(),
                max_body: None,
            })
            .await
            .map_err(http_error)?;
        check_status(&response)?;
        let parsed: Value = json_body(&response)?;
        let responses = parsed
            .get("methodResponses")
            .and_then(Value::as_array)
            .ok_or_else(|| MailError::Protocol("no methodResponses".into()))?;
        (0..calls.len())
            .map(|i| {
                let id = i.to_string();
                // Several responses may share a call id: `onSuccessUpdateEmail`
                // adds an implicit `Email/set` after `EmailSubmission/set`.
                // The answer is the one named after the method, or an error.
                let method = calls[i].0;
                let found = responses
                    .iter()
                    .find(|r| {
                        r.get(2).and_then(Value::as_str) == Some(id.as_str())
                            && matches!(
                                r.get(0).and_then(Value::as_str),
                                Some(name) if name == method || name == "error"
                            )
                    })
                    .ok_or_else(|| MailError::Protocol(format!("no response for call {id}")))?;
                let name = found.get(0).and_then(Value::as_str).unwrap_or_default();
                let args = found.get(1).cloned().unwrap_or(Value::Null);
                Ok(if name == "error" {
                    Err(MethodError {
                        kind: args
                            .get("type")
                            .and_then(Value::as_str)
                            .unwrap_or("unknown")
                            .to_owned(),
                    })
                } else {
                    Ok(args)
                })
            })
            .collect()
    }

    /// Uploads a blob (RFC 8620 section 6.1) and returns its id.
    ///
    /// # Errors
    ///
    /// Fails with [`MailError::Rejected`] (`tooLarge`) when the content is
    /// over the server's limit, and on an HTTP or network error.
    pub async fn upload(&self, media_type: &str, data: Vec<u8>) -> Result<String, MailError> {
        let account = self.session.account_id.clone();
        self.upload_to(&account, media_type, data).await
    }

    /// Uploads `data` into the blobs of `account` (another account of the
    /// session, such as the calendars account) and returns the blob id.
    ///
    /// # Errors
    ///
    /// As [`Self::upload`].
    pub async fn upload_to(
        &self,
        account: &str,
        media_type: &str,
        data: Vec<u8>,
    ) -> Result<String, MailError> {
        if self
            .session
            .max_size_upload
            .is_some_and(|max| data.len() as u64 > max)
        {
            return Err(MailError::Rejected("tooLarge".into()));
        }
        let url = expand(&self.session.upload_url, &[("accountId", account)]);
        let response = self
            .http
            .send(HttpRequest {
                method: "POST".into(),
                url,
                headers: vec![
                    ("Authorization".into(), self.authorization.clone()),
                    ("Content-Type".into(), media_type.to_owned()),
                    ("Accept".into(), "application/json".into()),
                ],
                body: data,
                max_body: None,
            })
            .await
            .map_err(http_error)?;
        if response.status == 413 {
            return Err(MailError::Rejected("tooLarge".into()));
        }
        check_status(&response)?;
        let value: Value = json_body(&response)?;
        value
            .get("blobId")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .ok_or_else(|| MailError::Protocol("the upload response has no blobId".into()))
    }

    /// Downloads a blob.
    ///
    /// # Errors
    ///
    /// Fails on an HTTP or network error.
    pub async fn download(
        &self,
        blob_id: &str,
        name: &str,
        media_type: &str,
    ) -> Result<Vec<u8>, MailError> {
        let account = self.session.account_id.clone();
        self.download_from(&account, blob_id, name, media_type)
            .await
    }

    /// Downloads a blob of `account`.
    ///
    /// # Errors
    ///
    /// As [`Self::download`].
    pub async fn download_from(
        &self,
        account: &str,
        blob_id: &str,
        name: &str,
        media_type: &str,
    ) -> Result<Vec<u8>, MailError> {
        let url = expand(
            &self.session.download_url,
            &[
                ("accountId", account),
                ("blobId", blob_id),
                ("name", name),
                ("type", media_type),
            ],
        );
        let response = self
            .http
            .send(HttpRequest {
                method: "GET".into(),
                url,
                headers: vec![("Authorization".into(), self.authorization.clone())],
                body: Vec::new(),
                max_body: None,
            })
            .await
            .map_err(http_error)?;
        check_status(&response)?;
        Ok(response.body)
    }
}

/// Resolves a URL from the session onto the session's origin, so
/// credentials go only where the user pointed.
///
/// A URL on another origin keeps its path and query but is moved to the
/// session's origin. The reference server builds these URLs from its
/// configured host name with `https` and no port, which does not match the
/// address it is reached at behind a proxy or on a development port.
fn same_origin(session_url: &str, reference: &str) -> Result<String, MailError> {
    let invalid = || MailError::Protocol("invalid URL in the session".into());
    let resolved = resolve(session_url, reference).ok_or_else(invalid)?;
    let session_origin = Origin::of(session_url).ok_or_else(invalid)?;
    let origin = Origin::of(&resolved).ok_or_else(invalid)?;
    if origin == session_origin {
        return Ok(resolved);
    }
    let after_scheme = resolved.split_once("://").map_or("", |(_, rest)| rest);
    let path = after_scheme
        .find(['/', '?'])
        .map_or("/", |i| &after_scheme[i..]);
    Ok(format!("{}{path}", session_origin.as_prefix()))
}

/// Takes the arguments of a method response, turning a method error into a
/// [`MailError`].
///
/// # Errors
///
/// Fails if the method returned an error.
pub fn expect_ok(result: MethodResult, method: &str) -> Result<Value, MailError> {
    result.map_err(|e| method_error(&e, method))
}

/// Method error types (RFC 8620 section 3.6.2) that describe a temporary
/// condition of the server, so the same call may succeed later.
const TRANSIENT_METHOD_ERRORS: &[&str] = &["serverFail", "serverUnavailable", "rateLimit"];

/// A method error as a [`MailError`]: transient kinds become network-class
/// errors, which the operation queue retries with backoff.
#[must_use]
pub fn method_error(e: &MethodError, method: &str) -> MailError {
    if TRANSIENT_METHOD_ERRORS.contains(&e.kind.as_str()) {
        MailError::Network(format!("the server could not answer {method} for now"))
    } else {
        MailError::Protocol(format!("{method} failed: {}", e.kind))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_attachment_limit_is_the_smaller_of_the_account_and_the_upload() {
        let mail = serde_json::json!({"maxSizeAttachmentsPerEmail": 50_000_000});
        // The reference server: 50 MB of attachments, 50 MB upload.
        assert_eq!(
            attachment_limit(Some(&mail), Some(50_000_000)),
            Some(50_000_000 / 4 * 3 - 256 * 1024)
        );
        // A small account limit wins.
        let small = serde_json::json!({"maxSizeAttachmentsPerEmail": 10_000_000});
        assert_eq!(
            attachment_limit(Some(&small), Some(50_000_000)),
            Some(10_000_000)
        );
        // Only one of them stated.
        assert_eq!(attachment_limit(Some(&small), None), Some(10_000_000));
        assert_eq!(
            attachment_limit(None, Some(8_000_000)),
            Some(6_000_000 - 256 * 1024)
        );
        // Neither, or zero: nothing is stated.
        assert_eq!(attachment_limit(None, None), None);
        let zero = serde_json::json!({"maxSizeAttachmentsPerEmail": 0});
        assert_eq!(attachment_limit(Some(&zero), None), None);
    }

    #[test]
    fn session_urls() {
        assert_eq!(
            session_url("http://127.0.0.1:18080").unwrap(),
            "http://127.0.0.1:18080/.well-known/jmap"
        );
        assert_eq!(
            session_url(" https://mail.example.com/ ").unwrap(),
            "https://mail.example.com/.well-known/jmap"
        );
        assert_eq!(
            session_url("https://mail.example.com/jmap/session").unwrap(),
            "https://mail.example.com/jmap/session"
        );
        assert!(session_url("http://mail.example.com").is_err());
        assert!(session_url("mail.example.com").is_err());
    }

    #[test]
    fn session_urls_stay_on_the_session_origin() {
        let base = "http://127.0.0.1:18080/jmap/session";
        assert_eq!(
            same_origin(base, "/jmap/").unwrap(),
            "http://127.0.0.1:18080/jmap/"
        );
        assert_eq!(
            same_origin(
                base,
                "https://mail.example.test/jmap/download/{accountId}?accept={type}"
            )
            .unwrap(),
            "http://127.0.0.1:18080/jmap/download/{accountId}?accept={type}"
        );
        assert_eq!(
            same_origin(base, "https://elsewhere.example.net").unwrap(),
            "http://127.0.0.1:18080/"
        );
    }

    #[test]
    fn credentials_debug_hides_the_password() {
        let c = Credentials {
            username: "alice@example.test".into(),
            password: "hunter2".into(),
        };
        assert!(!format!("{c:?}").contains("hunter2"));
    }
}
