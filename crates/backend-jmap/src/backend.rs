//! The JMAP Mail backend: the D21 trait over the thin JMAP layer.
//!
//! Server ids are JMAP ids, the sync token is the `Email` state (one per
//! account) and page cursors are query positions.

use std::cell::Cell;
use std::collections::{BTreeSet, HashMap, HashSet};

use nomailer_core::backend::mail::{
    ChangeTracking, Changes, ChangesOutcome, EmailAddress, EmailChange, EmailPage, EmailSummary,
    IdCount, IdPage, Keyword, ListedPage, ListedPages, MailBackend, MailCapabilities, MailChanges,
    MailError, MailboxChange, MailboxRole, PageAsk, PageCursor, PageRequest, RawFetch, RawGroup,
    RawGroups, RemoteEmailId, RemoteMailbox, RemoteMailboxId, Removed, ServerBudget, SyncScope,
    SyncScopeKind, SyncToken,
};
use nomailer_core::model::{QuotaStatus, QuotaUsage};
use nomailer_core::shell::HttpClient;
use serde::Deserialize;
use serde_json::{Value, json};

use crate::client::{Credentials, JmapClient, expect_ok, method_error};

/// Properties fetched for the message list.
const EMAIL_PROPERTIES: &[&str] = &[
    "id",
    "mailboxIds",
    "messageId",
    "threadId",
    "subject",
    "from",
    "to",
    "cc",
    "receivedAt",
    "keywords",
    "size",
    "preview",
    "hasAttachment",
    "header:Importance:asText",
    "header:X-Priority:asText",
    "header:Priority:asText",
];

const MAILBOX_PROPERTIES: &[&str] = &[
    "id",
    "name",
    "parentId",
    "role",
    "totalEmails",
    "unreadEmails",
    "myRights",
];

/// Changes requested per `Email/changes` call.
const MAX_CHANGES: u32 = 500;

/// Most ids in one page of [`MailBackend::list_ids`] (D49), lowered to the
/// session's `maxObjectsInGet`, since the page's `Email/get` of
/// `receivedAt` and the engine's `Email/get` of the missing summaries ask
/// for that many objects.
const MAX_ID_PAGE: u32 = 500;

/// Ids each page of [`MailBackend::list_pages`] repeats from the end of the
/// page before it, so that the pages, sent at once, can be checked to
/// follow each other without a gap (card perf-08).
const PAGE_OVERLAP: u32 = 10;

/// Ids in one `Email/get` of summaries when the session states no
/// `maxObjectsInGet`: the minimum RFC 8620 section 2 recommends servers
/// accept (unverified against the text), and what the reference server
/// states.
const DEFAULT_OBJECTS_IN_GET: usize = 500;

/// The `blobId` of each email of an `Email/get` answer, by email id.
fn blob_ids(value: &Value) -> HashMap<&str, &str> {
    value
        .get("list")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|e| Some((e.get("id")?.as_str()?, e.get("blobId")?.as_str()?)))
        .collect()
}

/// Upper bound on `Email/changes` calls in one sync, so a server that keeps
/// reporting more changes cannot loop forever.
const MAX_CHANGE_ROUNDS: usize = 1000;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapMailbox {
    id: String,
    name: String,
    parent_id: Option<String>,
    role: Option<String>,
    total_emails: Option<u32>,
    unread_emails: Option<u32>,
    #[serde(default)]
    my_rights: Option<Value>,
    #[serde(default)]
    share_with: Option<Value>,
}

/// The names of the rights that are true in a JMAP rights object.
pub(crate) fn granted(rights: &Value) -> nomailer_core::share::Rights {
    rights
        .as_object()
        .map(|o| {
            o.iter()
                .filter(|(_, v)| v.as_bool() == Some(true))
                .map(|(k, _)| k.clone())
                .collect()
        })
        .unwrap_or_default()
}

/// A `shareWith` value as the core keeps it; `None` for `null` or absent.
pub(crate) fn share_with(value: Option<&Value>) -> Option<nomailer_core::share::ShareWith> {
    value?
        .as_object()
        .map(|o| o.iter().map(|(p, r)| (p.clone(), granted(r))).collect())
}

/// The patch path of one entry of `shareWith` (RFC 8620 section 5.3): the
/// principal id is escaped as a JSON Pointer token.
pub(crate) fn share_path(principal: &str) -> String {
    format!(
        "shareWith/{}",
        principal.replace('~', "~0").replace('/', "~1")
    )
}

/// The value of a `shareWith` entry: every right of the kind, true when
/// granted; `null` removes the share.
pub(crate) fn rights_patch(all: &[&str], rights: Option<&nomailer_core::share::Rights>) -> Value {
    match rights {
        None => Value::Null,
        Some(r) => Value::Object(
            all.iter()
                .map(|n| ((*n).to_owned(), Value::Bool(r.contains(*n))))
                .collect(),
        ),
    }
}

/// A principal method's answer; a refused directory query (`forbidden`) is
/// a refusal the dialog explains, not a protocol failure.
fn principal_result(result: crate::client::MethodResult) -> Result<Value, MailError> {
    match result {
        Ok(v) => Ok(v),
        Err(e) if e.kind == "forbidden" => Err(MailError::Rejected("forbidden".into())),
        Err(e) => Err(method_error(&e, "Principal")),
    }
}

/// The principal properties the core reads.
const PRINCIPAL_PROPERTIES: [&str; 5] = ["id", "type", "name", "email", "description"];

/// A principal as the core sees it, from a `Principal/get` entry.
fn principal(value: &Value) -> Option<nomailer_core::share::Principal> {
    Some(nomailer_core::share::Principal {
        id: value.get("id")?.as_str()?.to_owned(),
        kind: nomailer_core::share::PrincipalKind::parse(
            value.get("type").and_then(Value::as_str).unwrap_or("other"),
        ),
        name: value
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned(),
        email: value
            .get("email")
            .and_then(Value::as_str)
            .filter(|e| !e.is_empty())
            .map(str::to_owned),
        description: value
            .get("description")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|d| !d.is_empty())
            .map(str::to_owned),
    })
}

#[derive(Deserialize)]
struct JmapAddress {
    name: Option<String>,
    email: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapEmail {
    id: String,
    #[serde(default)]
    mailbox_ids: HashMap<String, bool>,
    message_id: Option<Vec<String>>,
    thread_id: Option<String>,
    subject: Option<String>,
    from: Option<Vec<JmapAddress>>,
    to: Option<Vec<JmapAddress>>,
    cc: Option<Vec<JmapAddress>>,
    received_at: Option<String>,
    #[serde(default)]
    keywords: HashMap<String, bool>,
    #[serde(default)]
    size: u64,
    preview: Option<String>,
    #[serde(default)]
    has_attachment: bool,
    // The fields that carry importance (card ux-21, D67); `None` when the
    // message has no such field.
    #[serde(rename = "header:Importance:asText")]
    importance_field: Option<String>,
    #[serde(rename = "header:X-Priority:asText")]
    x_priority_field: Option<String>,
    #[serde(rename = "header:Priority:asText")]
    priority_field: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapChanges {
    new_state: String,
    has_more_changes: bool,
    #[serde(default)]
    created: Vec<String>,
    #[serde(default)]
    updated: Vec<String>,
    #[serde(default)]
    destroyed: Vec<String>,
}

fn parse<T: serde::de::DeserializeOwned>(value: Value, what: &str) -> Result<T, MailError> {
    // The serde message can quote server data, so it is not passed on.
    serde_json::from_value(value)
        .map_err(|_| MailError::Protocol(format!("unexpected shape of {what}")))
}

fn role(name: Option<&str>) -> Option<MailboxRole> {
    Some(match name? {
        "inbox" => MailboxRole::Inbox,
        "sent" => MailboxRole::Sent,
        "drafts" => MailboxRole::Drafts,
        "trash" => MailboxRole::Trash,
        "junk" => MailboxRole::Junk,
        "archive" => MailboxRole::Archive,
        "snoozed" => MailboxRole::Snoozed,
        _ => return None,
    })
}

impl From<JmapEmail> for EmailSummary {
    fn from(e: JmapEmail) -> Self {
        let mut mailboxes: Vec<_> = e
            .mailbox_ids
            .into_iter()
            .filter(|(_, v)| *v)
            .map(|(k, _)| RemoteMailboxId(k))
            .collect();
        mailboxes.sort();
        Self {
            importance: nomailer_core::importance::Importance::from_fields(
                e.importance_field.as_deref(),
                e.x_priority_field.as_deref(),
                e.priority_field.as_deref(),
            ),
            id: RemoteEmailId(e.id),
            mailboxes,
            message_id: e.message_id.and_then(|ids| ids.into_iter().next()),
            thread_id: e.thread_id,
            // The server threads JMAP mail.
            references: Vec::new(),
            subject: e.subject,
            from: addresses(e.from),
            to: addresses(e.to),
            cc: addresses(e.cc),
            received_at: e.received_at.as_deref().and_then(parse_utc_date),
            keywords: e
                .keywords
                .into_iter()
                .filter(|(_, v)| *v)
                .map(|(k, _)| Keyword::new(&k))
                .collect::<BTreeSet<_>>(),
            size: e.size,
            preview: e.preview,
            has_attachment: e.has_attachment,
        }
    }
}

fn addresses(list: Option<Vec<JmapAddress>>) -> Vec<EmailAddress> {
    list.unwrap_or_default()
        .into_iter()
        .filter_map(|a| {
            Some(EmailAddress {
                name: a.name,
                email: a.email?,
            })
        })
        .collect()
}

/// Formats seconds since the Unix epoch as a JMAP `UTCDate`.
#[must_use]
pub fn format_utc_date(seconds: i64) -> String {
    let days = seconds.div_euclid(86_400);
    let secs = seconds.rem_euclid(86_400);
    // Civil date from days (proleptic Gregorian), after H. Hinnant.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        secs / 3_600,
        secs % 3_600 / 60,
        secs % 60
    )
}

/// Parses a JMAP `UTCDate` (`2026-11-20T09:38:55Z`, optionally with
/// fractional seconds) into seconds since the Unix epoch.
#[must_use]
pub fn parse_utc_date(s: &str) -> Option<i64> {
    let s = s.strip_suffix('Z').or_else(|| s.strip_suffix('z'))?;
    let (date, time) = s.split_once(['T', 't'])?;
    let mut d = date.splitn(3, '-').map(str::parse::<i64>);
    let (year, month, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let time = time.split('.').next()?;
    let mut t = time.splitn(3, ':').map(str::parse::<i64>);
    let (hour, minute, second) = (t.next()?.ok()?, t.next()?.ok()?, t.next()?.ok()?);
    if !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
    {
        return None;
    }
    // Days from civil date (proleptic Gregorian), after H. Hinnant.
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + hour * 3_600 + minute * 60 + second)
}

/// The JMAP implementation of the Mail backend.
pub struct JmapMailBackend<H> {
    client: JmapClient<H>,
    caps: MailCapabilities,
    /// Raw messages for the prefetch come through `Blob/get` (card
    /// perf-07, D109): set when the session offers blob management.
    blob_get: bool,
}

impl<H> std::fmt::Debug for JmapMailBackend<H> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JmapMailBackend")
            .field("client", &self.client)
            .finish_non_exhaustive()
    }
}

impl<H: HttpClient> JmapMailBackend<H> {
    /// Discovers the session and returns a backend for its mail account.
    ///
    /// # Errors
    ///
    /// See [`JmapClient::connect`].
    pub async fn connect(
        http: H,
        server: &str,
        credentials: &Credentials,
    ) -> Result<Self, MailError> {
        Ok(Self::new(
            JmapClient::connect(http, server, credentials).await?,
        ))
    }

    /// Like [`Self::connect`], with an OAuth access token.
    ///
    /// # Errors
    ///
    /// See [`JmapClient::connect`].
    pub async fn connect_bearer(
        http: H,
        server: &str,
        access_token: &str,
    ) -> Result<Self, MailError> {
        Ok(Self::new(
            JmapClient::connect_bearer(http, server, access_token).await?,
        ))
    }

    /// A backend for the linked account `remote` reached through this
    /// connection (cards p4-16, p4-17).
    ///
    /// # Errors
    ///
    /// Fails with [`MailError::NotFound`] when the session no longer lists
    /// the account.
    pub fn for_account(mut self, remote: &str) -> Result<Self, MailError> {
        self.client.use_account(remote)?;
        Ok(self)
    }

    /// This backend addresses another user's account (cards p4-16, p4-17).
    pub(crate) fn is_linked(&self) -> bool {
        let session = self.client.session();
        session.account_id != session.primary_account_id
    }

    async fn principal_get(
        &self,
        ids: Option<&[String]>,
    ) -> Result<Vec<nomailer_core::share::Principal>, MailError> {
        let args = json!({
            "accountId": self.client.principals_account(),
            "ids": ids,
            "properties": PRINCIPAL_PROPERTIES,
        });
        let mut results = self
            .client
            .call_using(&[crate::client::CAP_PRINCIPALS], &[("Principal/get", args)])
            .await?;
        let value = principal_result(results.remove(0))?;
        Ok(value
            .get("list")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(principal)
            .collect())
    }

    #[must_use]
    pub fn new(client: JmapClient<H>) -> Self {
        let blob_get = client.session().can_blob;
        Self {
            blob_get,
            client,
            caps: MailCapabilities {
                mailboxes: true,
                email_in_several_mailboxes: true,
                sync_scope: SyncScopeKind::Account,
                change_tracking: ChangeTracking::Exact,
                custom_keywords: true,
                stable_mailbox_ids: true,
                server_preview: true,
                server_threads: true,
                server_search: true,
                list_by_date: true,
                list_ids: true,
            },
        }
    }

    #[must_use]
    pub fn client(&self) -> &JmapClient<H> {
        &self.client
    }

    fn account(&self) -> &str {
        &self.client.session().account_id
    }

    /// Turns the `Blob/get` path of the prefetch off (or back on when the
    /// session offers it), so that a test can compare it with the
    /// downloads one message at a time (card perf-07).
    pub fn set_blob_get(&mut self, on: bool) {
        self.blob_get = on && self.client.session().can_blob;
    }

    /// Most `get` ids in one call.
    fn per_get(&self) -> usize {
        self.client
            .session()
            .max_objects_in_get
            .and_then(|m| usize::try_from(m).ok())
            .unwrap_or(DEFAULT_OBJECTS_IN_GET)
            .max(1)
    }

    /// One group of the prefetch: through `Blob/get` when the server offers
    /// it, otherwise one download per message.
    /// Every request made, the downloads of a fallback included, is
    /// counted in `requests` (D109).
    async fn fetch_group(
        &self,
        ids: &[RemoteEmailId],
        max_bytes: u64,
        requests: &Cell<u32>,
    ) -> RawGroup {
        if self.blob_get {
            self.fetch_raws_by_blob_get(ids, requests).await
        } else {
            self.fetch_raws_by_download(ids, max_bytes, requests).await
        }
    }

    /// One `Email/get` of the blob ids for every `maxObjectsInGet` ids,
    /// then one download per message (card ux-35).
    async fn fetch_raws_by_download(
        &self,
        ids: &[RemoteEmailId],
        max_bytes: u64,
        requests: &Cell<u32>,
    ) -> Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError> {
        let mut out = Vec::with_capacity(ids.len());
        let mut received: u64 = 0;
        for chunk in ids.chunks(self.per_get()) {
            if received >= max_bytes {
                break;
            }
            let asked: Vec<&str> = chunk.iter().map(|i| i.0.as_str()).collect();
            let args =
                json!({ "accountId": self.account(), "ids": asked, "properties": ["blobId"] });
            count(requests);
            let mut results = self.client.call(&[("Email/get", args)]).await?;
            let value = expect_ok(results.remove(0), "Email/get")?;
            let blobs = blob_ids(&value);
            // In the order asked, which is the caller's (newest first).
            for id in chunk {
                if received >= max_bytes {
                    break;
                }
                let Some(blob) = blobs.get(id.0.as_str()) else {
                    continue;
                };
                count(requests);
                match self.download_raw(blob).await {
                    Ok(raw) => {
                        received = received.saturating_add(raw.len() as u64);
                        out.push((id.clone(), raw));
                    }
                    Err(MailError::NotFound) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        Ok(out)
    }

    async fn download_raw(&self, blob: &str) -> Result<Vec<u8>, MailError> {
        self.client
            .download(blob, "message.eml", "message/rfc822")
            .await
    }

    /// One request for every `maxObjectsInGet` ids (card perf-07, D109):
    /// `Email/get` of their blob ids, and `Blob/get` of those blobs'
    /// contents by a result reference (RFC 8620 section 3.7, RFC 9404).
    /// A blob the server returns truncated, or that cannot be decoded, is
    /// downloaded on its own; when the server refuses `Blob/get` itself, the
    /// group is downloaded one message at a time from the blob ids it gave.
    async fn fetch_raws_by_blob_get(
        &self,
        ids: &[RemoteEmailId],
        requests: &Cell<u32>,
    ) -> Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError> {
        use base64::Engine as _;
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(self.per_get()) {
            let asked: Vec<&str> = chunk.iter().map(|i| i.0.as_str()).collect();
            let account = self.account();
            let calls = [
                (
                    "Email/get",
                    json!({ "accountId": account, "ids": asked, "properties": ["blobId"] }),
                ),
                (
                    "Blob/get",
                    json!({
                        "accountId": account,
                        "#ids": { "resultOf": "0", "name": "Email/get", "path": "/list/*/blobId" },
                        "properties": ["data:asBase64", "size"],
                    }),
                ),
            ];
            count(requests);
            let mut results = self
                .client
                .call_using(&[crate::client::CAP_BLOB], &calls)
                .await?;
            let blob_result = results.pop();
            let value = expect_ok(results.remove(0), "Email/get")?;
            let blobs = blob_ids(&value);
            let contents: HashMap<&str, &Value> = match &blob_result {
                Some(Ok(v)) => v
                    .get("list")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|b| Some((b.get("id")?.as_str()?, b)))
                    .collect(),
                // Refused: every blob is downloaded instead.
                _ => HashMap::new(),
            };
            let refused = !matches!(blob_result, Some(Ok(_)));
            for id in chunk {
                let Some(blob) = blobs.get(id.0.as_str()) else {
                    continue;
                };
                let data = contents.get(blob).and_then(|b| {
                    let flag = |name: &str| b.get(name).and_then(Value::as_bool) == Some(true);
                    if flag("isTruncated") || flag("isEncodingProblem") {
                        return None;
                    }
                    let text = b.get("data:asBase64").and_then(Value::as_str)?;
                    base64::engine::general_purpose::STANDARD.decode(text).ok()
                });
                match data {
                    Some(raw) => out.push((id.clone(), raw)),
                    // Not returned at all: gone from the server.
                    None if !refused && !contents.contains_key(blob) => {}
                    None => {
                        count(requests);
                        match self.download_raw(blob).await {
                            Ok(raw) => out.push((id.clone(), raw)),
                            Err(MailError::NotFound) => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
            }
        }
        Ok(out)
    }

    async fn email_get(
        &self,
        ids: &[&str],
        properties: &[&str],
    ) -> Result<(Vec<JmapEmail>, String), MailError> {
        let args = json!({ "accountId": self.account(), "ids": ids, "properties": properties });
        let mut results = self.client.call(&[("Email/get", args)]).await?;
        let value = expect_ok(results.remove(0), "Email/get")?;
        email_get_result(value)
    }
}

impl<H: HttpClient> JmapMailBackend<H> {
    /// One `Email/query`, newest first, and `Email/get` of its ids in the
    /// same request. Returns the summaries in query order and the total.
    async fn query_and_get(
        &self,
        filter: Value,
        position: u64,
        limit: u32,
    ) -> Result<(Vec<EmailSummary>, usize, Option<u64>), MailError> {
        let listed = self.query_ids_and_get(filter, position, limit).await?;
        Ok((listed.emails, listed.ids.len(), listed.total))
    }

    /// As [`Self::query_and_get`], with the ids the query listed (an id
    /// removed before the get has no summary) and the limit the server
    /// used.
    async fn query_ids_and_get(
        &self,
        filter: Value,
        position: u64,
        limit: u32,
    ) -> Result<Queried, MailError> {
        let query = json!({
            "accountId": self.account(),
            "filter": filter,
            "sort": [{ "property": "receivedAt", "isAscending": false }],
            "position": position,
            "limit": limit,
            "calculateTotal": true,
        });
        let get = json!({
            "accountId": self.account(),
            "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
            "properties": EMAIL_PROPERTIES,
        });
        let mut results = self
            .client
            .call(&[("Email/query", query), ("Email/get", get)])
            .await?;
        let got = expect_ok(results.remove(1), "Email/get")?;
        let queried = expect_ok(results.remove(0), "Email/query")?;
        let ids: Vec<String> = parse(
            queried.get("ids").cloned().unwrap_or_default(),
            "Email/query ids",
        )?;
        let total = queried.get("total").and_then(Value::as_u64);
        // A server may lower the limit and says so in its answer.
        let asked = queried
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(u64::from(limit));
        let (list, _) = email_get_result(got)?;
        // Email/get does not promise the query's order.
        let mut by_id: HashMap<String, JmapEmail> =
            list.into_iter().map(|e| (e.id.clone(), e)).collect();
        let emails = ids
            .iter()
            .filter_map(|id| by_id.remove(id))
            .map(EmailSummary::from)
            .collect();
        Ok(Queried {
            ids,
            emails,
            total,
            asked,
        })
    }

    /// The pages of one mailbox for [`MailBackend::list_pages`] (card
    /// perf-08): every page is one `Email/query` with the summaries in the
    /// same request, all sent at once from the same cursor at positions
    /// [`PAGE_OVERLAP`] ids apart from each other's ends. A page is kept
    /// only when it holds the last id of the page before it, so a message
    /// removed or added between the requests never leaves a gap; the ids
    /// it repeats are dropped.
    async fn summary_pages(
        &self,
        ask: &PageAsk,
        limit: u32,
        requests: &Cell<u32>,
    ) -> Result<Vec<ListedPage>, MailError> {
        let at = ask.cursor.as_ref().map(IdCursor::parse).transpose()?;
        let limit = limit.clamp(
            1,
            u32::try_from(self.per_get())
                .unwrap_or(u32::MAX)
                .min(MAX_ID_PAGE),
        );
        let pages = if limit > 2 * PAGE_OVERLAP {
            ask.pages.max(1)
        } else {
            1
        };
        let stride = u64::from(limit - if pages > 1 { PAGE_OVERLAP } else { 0 });
        let filter = match at {
            Some(c) => {
                json!({ "inMailbox": ask.mailbox.0, "before": format_utc_date(c.second.saturating_add(1)) })
            }
            None => json!({ "inMailbox": ask.mailbox.0 }),
        };
        let base = u64::from(at.map_or(0, |c| c.skip));
        let running: Vec<_> = (0..u64::from(pages))
            .map(|k| {
                count(requests);
                self.query_ids_and_get(filter.clone(), base + k * stride, limit)
            })
            .collect();
        let answers = nomailer_core::join::join_all(running).await;
        let mut out: Vec<ListedPage> = Vec::new();
        // Every id listed so far, and the receivedAt of those with a summary.
        let mut listed: Vec<String> = Vec::new();
        let mut received: HashMap<String, i64> = HashMap::new();
        let mut last: Option<String> = None;
        for (k, answer) in (0_u64..).zip(answers) {
            let queried = match answer {
                Ok(q) => q,
                // The pages before it stand; the next step asks again.
                Err(_) if k > 0 => break,
                Err(e) => return Err(e),
            };
            let position = base + k * stride;
            let fresh: Vec<String> = match &last {
                None => queried.ids.clone(),
                Some(prev) => match queried.ids.iter().position(|id| id == prev) {
                    Some(i) => queried.ids[i + 1..].to_vec(),
                    // A gap could hide a message: stop here.
                    None => break,
                },
            };
            for e in &queried.emails {
                if let Some(t) = e.received_at {
                    received.insert(e.id.0.clone(), t);
                }
            }
            listed.extend(fresh.iter().cloned());
            let len = queried.ids.len() as u64;
            let end = queried.ids.is_empty()
                || match queried.total {
                    Some(total) => position + len >= total,
                    None => len < queried.asked,
                };
            let next = if end {
                None
            } else {
                Some(next_cursor(at, &listed, &received, position + len)?)
            };
            let keep: HashSet<&str> = fresh.iter().map(String::as_str).collect();
            let summaries = queried
                .emails
                .into_iter()
                .filter(|e| keep.contains(e.id.0.as_str()))
                .collect();
            last = queried.ids.last().cloned();
            out.push(ListedPage {
                page: IdPage {
                    ids: fresh.into_iter().map(RemoteEmailId).collect(),
                    next,
                    total: queried
                        .total
                        .map(|t| t.saturating_sub(position))
                        .and_then(|t| u32::try_from(t).ok()),
                },
                summaries: Some(summaries),
            });
            if end {
                break;
            }
        }
        Ok(out)
    }
}

/// What [`JmapMailBackend::query_ids_and_get`] returns.
struct Queried {
    ids: Vec<String>,
    emails: Vec<EmailSummary>,
    total: Option<u64>,
    asked: u64,
}

/// The cursor after the ids `listed` from cursor `at` on, which end at
/// `end` positions after the cursor's start, as [`MailBackend::list_ids`]
/// writes it: the oldest listed second and how many of its ids were
/// listed. If the oldest id was removed between the query and the get, an
/// earlier one names the second, and the next page repeats a few ids,
/// which the engine finds stored and skips.
fn next_cursor(
    at: Option<IdCursor>,
    listed: &[String],
    received: &HashMap<String, i64>,
    end: u64,
) -> Result<PageCursor, MailError> {
    let oldest = listed
        .iter()
        .rev()
        .find_map(|id| received.get(id).copied())
        .ok_or_else(|| MailError::Protocol("Email/get without receivedAt".into()))?;
    let skip = match at {
        // Everything from the cursor's start on is in its second.
        Some(c) if c.second == oldest => u32::try_from(end).unwrap_or(u32::MAX),
        _ => u32::try_from(
            listed
                .iter()
                .filter(|id| received.get(*id) == Some(&oldest))
                .count(),
        )
        .unwrap_or(u32::MAX),
    };
    Ok(IdCursor {
        second: oldest,
        skip,
    }
    .page())
}

/// Counts one request of the prefetch (D109).
fn count(requests: &Cell<u32>) {
    requests.set(requests.get().saturating_add(1));
}

/// The `Email/set` arguments for a change to one email.
fn change_args(account: &str, email: &str, change: &EmailChange) -> Value {
    match change {
        EmailChange::Keyword { keyword, set } => {
            let value = if *set { Value::Bool(true) } else { Value::Null };
            let mut patch = serde_json::Map::new();
            patch.insert(format!("keywords/{}", pointer(keyword.as_str())), value);
            json!({ "accountId": account, "update": { email: patch } })
        }
        EmailChange::Mailboxes {
            remove,
            add,
            replace,
        } => {
            let mut patch = serde_json::Map::new();
            if *replace {
                patch.insert("mailboxIds".into(), json!({ add.0.as_str(): true }));
            } else {
                for m in remove.iter().filter(|m| *m != add) {
                    patch.insert(format!("mailboxIds/{}", pointer(&m.0)), Value::Null);
                }
                patch.insert(format!("mailboxIds/{}", pointer(&add.0)), Value::Bool(true));
            }
            json!({ "accountId": account, "update": { email: patch } })
        }
        EmailChange::Destroy => json!({ "accountId": account, "destroy": [email] }),
    }
}

/// Where a [`MailBackend::list_ids`] listing continues: the oldest second
/// listed so far and how many ids of that second were listed. Written as
/// `<second>:<skip>`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct IdCursor {
    second: i64,
    skip: u32,
}

impl IdCursor {
    fn parse(cursor: &PageCursor) -> Result<Self, MailError> {
        let bad = || MailError::InvalidReference("id listing cursor".into());
        let (second, skip) = cursor.0.split_once(':').ok_or_else(bad)?;
        Ok(Self {
            second: second.parse().map_err(|_| bad())?,
            skip: skip.parse().map_err(|_| bad())?,
        })
    }

    fn page(self) -> PageCursor {
        PageCursor(format!("{}:{}", self.second, self.skip))
    }
}

/// Escapes a key for a JSON Pointer patch path (RFC 6901).
pub(crate) fn pointer(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

fn email_get_result(mut value: Value) -> Result<(Vec<JmapEmail>, String), MailError> {
    let state = value
        .get("state")
        .and_then(Value::as_str)
        .ok_or_else(|| MailError::Protocol("Email/get without state".into()))?
        .to_owned();
    let list = parse(
        value.get_mut("list").map(Value::take).unwrap_or_default(),
        "Email/get list",
    )?;
    Ok((list, state))
}

/// The quota to show from the answer of `Quota/get` (RFC 9425 section 4):
/// of the quotas that count bytes (`octets`) of mail (`types` lists `Email`
/// or is absent), the one with the least room left, since that is the one
/// that will refuse mail first.
#[must_use]
pub fn pick_quota(list: &[Value]) -> Option<QuotaUsage> {
    list.iter()
        .filter(|q| q.get("resourceType").and_then(Value::as_str) == Some("octets"))
        .filter(|q| {
            q.get("types")
                .and_then(Value::as_array)
                .is_none_or(|t| t.iter().any(|t| t.as_str() == Some("Email")))
        })
        .filter_map(|q| {
            Some(QuotaUsage {
                used: q.get("used")?.as_u64()?,
                hard_limit: q.get("hardLimit")?.as_u64()?,
                soft_limit: q.get("softLimit").and_then(Value::as_u64),
                warn_limit: q.get("warnLimit").and_then(Value::as_u64),
            })
        })
        .min_by_key(|q| q.hard_limit.saturating_sub(q.used))
}

impl<H: HttpClient> MailBackend for JmapMailBackend<H> {
    fn capabilities(&self) -> &MailCapabilities {
        &self.caps
    }

    fn shared_accounts(&self) -> Vec<nomailer_core::share::SharedAccount> {
        // A linked account's own session lists the parent; only the
        // primary connection reports linked accounts.
        let session = self.client.session();
        if session.account_id != session.primary_account_id {
            return Vec::new();
        }
        session
            .other_accounts
            .iter()
            .map(|a| nomailer_core::share::SharedAccount {
                remote_id: a.id.clone(),
                name: a.name.clone(),
                owner_principal: a.owner_principal.clone(),
                owner_email: a.name.contains('@').then(|| a.name.clone()),
                owner_name: None,
            })
            .collect()
    }

    fn sharing_supported(&self) -> bool {
        self.client.session().can_principals
    }

    async fn search_principals(
        &mut self,
        text: &str,
        limit: u32,
    ) -> Result<Vec<nomailer_core::share::Principal>, MailError> {
        if !self.sharing_supported() {
            return Err(MailError::Unsupported("searching the directory"));
        }
        // An address is looked up by `email`, which a server may answer
        // even when free searches are refused.
        let filter = if text.contains('@') {
            json!({ "email": text })
        } else {
            json!({ "text": text })
        };
        let args = json!({
            "accountId": self.client.principals_account(),
            "filter": filter,
            "limit": limit,
        });
        let mut results = self
            .client
            .call_using(
                &[crate::client::CAP_PRINCIPALS],
                &[("Principal/query", args)],
            )
            .await?;
        let value = principal_result(results.remove(0))?;
        let ids: Vec<String> = value
            .get("ids")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|v| v.as_str().map(str::to_owned))
            .collect();
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        self.principal_get(Some(&ids)).await
    }

    async fn list_directory(
        &mut self,
        limit: u32,
    ) -> Result<(Vec<nomailer_core::share::Principal>, bool), MailError> {
        if !self.sharing_supported() {
            return Err(MailError::Unsupported("listing the directory"));
        }
        let account = self.client.principals_account().to_owned();
        let calls = [
            (
                "Principal/query",
                json!({ "accountId": account, "calculateTotal": true, "limit": limit }),
            ),
            (
                "Principal/get",
                json!({
                    "accountId": account,
                    "#ids": { "resultOf": "0", "name": "Principal/query", "path": "/ids" },
                    "properties": PRINCIPAL_PROPERTIES,
                }),
            ),
        ];
        let mut results = self
            .client
            .call_using(&[crate::client::CAP_PRINCIPALS], &calls)
            .await?;
        // The query's refusal is the one that says why; the get only
        // fails because its reference does.
        let got = results.remove(1);
        let query = principal_result(results.remove(0))?;
        let got = principal_result(got)?;
        let listed: Vec<_> = got
            .get("list")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(principal)
            .collect();
        let ids = query
            .get("ids")
            .and_then(Value::as_array)
            .map_or(0, Vec::len);
        // Without a total, a full page may have been cut short.
        let complete = match query.get("total").and_then(Value::as_u64) {
            Some(total) => usize::try_from(total).is_ok_and(|t| t <= ids),
            None => u32::try_from(ids).is_ok_and(|n| n < limit),
        };
        Ok((listed, complete))
    }

    async fn get_principals(
        &mut self,
        ids: &[String],
    ) -> Result<Vec<nomailer_core::share::Principal>, MailError> {
        if !self.sharing_supported() || ids.is_empty() {
            return Ok(Vec::new());
        }
        self.principal_get(Some(ids)).await
    }

    async fn fingerprint(&mut self) -> Result<Option<String>, MailError> {
        // The mail account id names the mailbox every stored id belongs to
        // (card ux-41, D51).
        Ok(Some(format!(
            "jmap1:{}",
            self.client().session().account_id
        )))
    }

    async fn quota(&mut self) -> Result<QuotaStatus, MailError> {
        if !self.client().session().can_quota {
            return Ok(QuotaStatus::Unsupported);
        }
        let args = json!({ "accountId": self.client().session().account_id, "ids": null });
        let mut results = self
            .client()
            .call_using(&[crate::client::CAP_QUOTA], &[("Quota/get", args)])
            .await?;
        let value = expect_ok(results.remove(0), "Quota/get")?;
        let list = value
            .get("list")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        // The server offers quota; no object that counts mail bytes means
        // no limit on this mailbox (card p5-11, D77).
        Ok(pick_quota(&list).map_or(QuotaStatus::Unlimited, QuotaStatus::Limited))
    }

    async fn list_mailboxes(&mut self) -> Result<Vec<RemoteMailbox>, MailError> {
        let mut properties = MAILBOX_PROPERTIES.to_vec();
        if self.client.session().can_share_mail {
            properties.push("shareWith");
        }
        let args = json!({ "accountId": self.account(), "ids": null, "properties": properties });
        let mut results = self.client.call(&[("Mailbox/get", args)]).await?;
        let mut value = expect_ok(results.remove(0), "Mailbox/get")?;
        let list: Vec<JmapMailbox> = parse(
            value.get_mut("list").map(Value::take).unwrap_or_default(),
            "Mailbox/get list",
        )?;
        Ok(list
            .into_iter()
            .map(|m| RemoteMailbox {
                access: m
                    .my_rights
                    .as_ref()
                    .map(|r| nomailer_core::share::MailboxAccess {
                        rights: granted(r),
                        share_with: share_with(m.share_with.as_ref()),
                    }),
                id: RemoteMailboxId(m.id),
                name: m.name,
                parent: m.parent_id.map(RemoteMailboxId),
                role: role(m.role.as_deref()),
                can_hold_emails: true,
                total_emails: m.total_emails,
                unread_emails: m.unread_emails,
            })
            .collect())
    }

    async fn list_emails(
        &mut self,
        mailbox: &RemoteMailboxId,
        page: &PageRequest,
    ) -> Result<EmailPage, MailError> {
        let position: u64 = match &page.after {
            None => 0,
            Some(cursor) => cursor
                .0
                .parse()
                .map_err(|_| MailError::InvalidReference("page cursor".into()))?,
        };
        let (emails, listed, total) = self
            .query_and_get(json!({ "inMailbox": mailbox.0 }), position, page.limit)
            .await?;
        let end = position + listed as u64;
        let next = match total {
            Some(total) if end < total && listed > 0 => Some(PageCursor(end.to_string())),
            _ => None,
        };
        Ok(EmailPage {
            emails,
            next,
            total: total.and_then(|t| u32::try_from(t).ok()),
        })
    }

    /// One `Email/get` for every `maxObjectsInGet` ids (card ux-39), so a
    /// long list, such as the unlisted ids at the end of a repair, is not
    /// refused as one request too large.
    async fn get_emails(&mut self, ids: &[RemoteEmailId]) -> Result<Vec<EmailSummary>, MailError> {
        let per_get = self
            .client
            .session()
            .max_objects_in_get
            .and_then(|m| usize::try_from(m).ok())
            .unwrap_or(DEFAULT_OBJECTS_IN_GET)
            .max(1);
        let mut out = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(per_get) {
            let asked: Vec<&str> = chunk.iter().map(|i| i.0.as_str()).collect();
            let (list, _) = self.email_get(&asked, EMAIL_PROPERTIES).await?;
            out.extend(list.into_iter().map(EmailSummary::from));
        }
        Ok(out)
    }

    async fn fetch_raw(&mut self, id: &RemoteEmailId) -> Result<Vec<u8>, MailError> {
        let args = json!({ "accountId": self.account(), "ids": [id.0], "properties": ["blobId"] });
        let mut results = self.client.call(&[("Email/get", args)]).await?;
        let value = expect_ok(results.remove(0), "Email/get")?;
        let blob = value
            .get("list")
            .and_then(|l| l.get(0))
            .and_then(|e| e.get("blobId"))
            .and_then(Value::as_str)
            .ok_or(MailError::NotFound)?
            .to_owned();
        self.client
            .download(&blob, "message.eml", "message/rfc822")
            .await
    }

    async fn fetch_raws(
        &mut self,
        ids: &[RemoteEmailId],
        max_bytes: u64,
    ) -> Result<Vec<(RemoteEmailId, Vec<u8>)>, MailError> {
        self.fetch_group(ids, max_bytes, &Cell::new(0)).await
    }

    /// `Blob/get` makes a group one request when the server offers it; the
    /// groups run at once up to the server's `maxConcurrentRequests` (4
    /// when it says nothing) (card perf-07, D109).
    fn raw_fetch(&self) -> RawFetch {
        RawFetch {
            batched: self.blob_get,
            max_parallel: self
                .client
                .session()
                .max_concurrent_requests
                .and_then(|n| u32::try_from(n).ok())
                .unwrap_or(4)
                .max(1),
            // Measured against the reference server (D109).
            budget: ServerBudget::Measured,
        }
    }

    async fn fetch_raw_groups(
        &mut self,
        groups: &[Vec<RemoteEmailId>],
        max_bytes: u64,
    ) -> RawGroups {
        let at_once = usize::try_from(self.raw_fetch().max_parallel).unwrap_or(1);
        let mut out = Vec::with_capacity(groups.len());
        let requests = Cell::new(0);
        for wave in groups.chunks(at_once) {
            let this = &*self;
            let running: Vec<_> = wave
                .iter()
                .map(|g| this.fetch_group(g, max_bytes, &requests))
                .collect();
            out.extend(nomailer_core::join::join_all(running).await);
        }
        RawGroups {
            groups: out,
            requests: requests.get(),
        }
    }

    async fn current_state(&mut self, scope: &SyncScope) -> Result<SyncToken, MailError> {
        if *scope != SyncScope::Account {
            return Err(MailError::Unsupported("per-mailbox sync state"));
        }
        let (_, state) = self.email_get(&[], &["id"]).await?;
        Ok(SyncToken(state))
    }

    async fn changes(
        &mut self,
        scope: &SyncScope,
        since: &SyncToken,
    ) -> Result<ChangesOutcome, MailError> {
        if *scope != SyncScope::Account {
            return Err(MailError::Unsupported("per-mailbox sync state"));
        }
        let mut state = since.0.clone();
        let mut created: Vec<String> = Vec::new();
        let mut updated: Vec<String> = Vec::new();
        let mut destroyed: HashSet<String> = HashSet::new();
        for _ in 0..MAX_CHANGE_ROUNDS {
            let args = json!({ "accountId": self.account(), "sinceState": state, "maxChanges": MAX_CHANGES });
            let mut results = self.client.call(&[("Email/changes", args)]).await?;
            let value = match results.remove(0) {
                Ok(value) => value,
                Err(e) if e.kind == "cannotCalculateChanges" => {
                    let new_state = self.current_state(scope).await?;
                    return Ok(ChangesOutcome::Reset { new_state });
                }
                Err(e) => {
                    return Err(MailError::Protocol(format!(
                        "Email/changes failed: {}",
                        e.kind
                    )));
                }
            };
            let page: JmapChanges = parse(value, "Email/changes")?;
            for id in page.destroyed {
                created.retain(|c| *c != id);
                updated.retain(|u| *u != id);
                destroyed.insert(id);
            }
            created.extend(page.created);
            updated.extend(page.updated);
            state = page.new_state;
            if !page.has_more_changes {
                let created_set: HashSet<&String> = created.iter().collect();
                let mut seen = HashSet::new();
                updated.retain(|u| !created_set.contains(u) && seen.insert(u.clone()));
                let mut destroyed: Vec<_> = destroyed.into_iter().map(RemoteEmailId).collect();
                destroyed.sort();
                return Ok(ChangesOutcome::Changes(Changes {
                    created: created.into_iter().map(RemoteEmailId).collect(),
                    updated: updated.into_iter().map(RemoteEmailId).collect(),
                    removed: Removed::Listed(destroyed),
                    new_state: SyncToken(state),
                }));
            }
        }
        Err(MailError::Protocol("Email/changes did not finish".into()))
    }

    async fn list_before(
        &mut self,
        mailbox: &RemoteMailboxId,
        before: Option<i64>,
        limit: u32,
    ) -> Result<Vec<EmailSummary>, MailError> {
        // `before` is exclusive (RFC 8621 section 4.4.1); one second more
        // includes the emails of the oldest second already listed, so none
        // received in that second is skipped.
        let filter = match before {
            Some(t) => json!({
                "inMailbox": mailbox.0,
                "before": format_utc_date(t.saturating_add(1)),
            }),
            None => json!({ "inMailbox": mailbox.0 }),
        };
        Ok(self.query_and_get(filter, 0, limit).await?.0)
    }

    async fn list_ids(
        &mut self,
        mailbox: &RemoteMailboxId,
        cursor: Option<&PageCursor>,
        limit: u32,
    ) -> Result<IdPage, MailError> {
        let at = cursor.map(IdCursor::parse).transpose()?;
        let max = self
            .client
            .session()
            .max_objects_in_get
            .and_then(|m| u32::try_from(m).ok())
            .map_or(MAX_ID_PAGE, |m| m.min(MAX_ID_PAGE));
        let limit = limit.clamp(1, max.max(1));
        // `before` is exclusive (RFC 8621 section 4.4.1, as `list_before`
        // reads it); one second more includes the second the cursor stopped
        // in, and `position` skips the ids of that second already listed.
        let filter = match at {
            Some(c) => {
                json!({ "inMailbox": mailbox.0, "before": format_utc_date(c.second.saturating_add(1)) })
            }
            None => json!({ "inMailbox": mailbox.0 }),
        };
        let position = at.map_or(0, |c| c.skip);
        let query = json!({
            "accountId": self.account(),
            "filter": filter,
            "sort": [{ "property": "receivedAt", "isAscending": false }],
            "position": position,
            "limit": limit,
            "calculateTotal": true,
        });
        let get = json!({
            "accountId": self.account(),
            "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
            "properties": ["id", "receivedAt"],
        });
        let mut results = self
            .client
            .call(&[("Email/query", query), ("Email/get", get)])
            .await?;
        let got = expect_ok(results.remove(1), "Email/get")?;
        let queried = expect_ok(results.remove(0), "Email/query")?;
        let ids: Vec<String> = parse(
            queried.get("ids").cloned().unwrap_or_default(),
            "Email/query ids",
        )?;
        let total = queried.get("total").and_then(Value::as_u64);
        // A server may lower the limit and says so in its answer.
        let asked = queried
            .get("limit")
            .and_then(Value::as_u64)
            .unwrap_or(u64::from(limit));
        let received: HashMap<String, i64> = got
            .get("list")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|e| {
                Some((
                    e.get("id")?.as_str()?.to_owned(),
                    parse_utc_date(e.get("receivedAt")?.as_str()?)?,
                ))
            })
            .collect();
        let listed = ids.len() as u64;
        let end = ids.is_empty()
            || match total {
                Some(total) => u64::from(position) + listed >= total,
                None => listed < asked,
            };
        let next = if end {
            None
        } else {
            // The oldest id of the page names the second to continue in.
            // If it was removed between the query and the get, an earlier
            // one does, and the next page repeats a few ids, which the
            // engine finds stored and skips.
            let oldest = ids
                .iter()
                .rev()
                .find_map(|id| received.get(id).copied())
                .ok_or_else(|| MailError::Protocol("Email/get without receivedAt".into()))?;
            let in_second = u32::try_from(
                ids.iter()
                    .filter(|id| received.get(*id) == Some(&oldest))
                    .count(),
            )
            .unwrap_or(u32::MAX);
            let skip = match at {
                Some(c) if c.second == oldest => c.skip.saturating_add(in_second),
                _ => in_second,
            };
            Some(
                IdCursor {
                    second: oldest,
                    skip,
                }
                .page(),
            )
        };
        Ok(IdPage {
            ids: ids.into_iter().map(RemoteEmailId).collect(),
            next,
            total: total.and_then(|t| u32::try_from(t).ok()),
        })
    }

    fn lists_pages_at_once(&self) -> bool {
        true
    }

    /// Every page of every mailbox at once, each one request with its
    /// summaries (card perf-08); the engine asks for no more pages than
    /// the requests background work may run at once.
    async fn list_pages(&mut self, asks: &[PageAsk], limit: u32) -> ListedPages {
        let requests = Cell::new(0);
        let this = &*self;
        let running: Vec<_> = asks
            .iter()
            .map(|ask| this.summary_pages(ask, limit, &requests))
            .collect();
        let mailboxes = nomailer_core::join::join_all(running).await;
        ListedPages {
            mailboxes,
            requests: requests.get(),
        }
    }

    async fn count_ids(&mut self, mailbox: &RemoteMailboxId) -> Result<IdCount, MailError> {
        // The count and the Email state in one request, so the count is
        // known to belong to that state (`Email/get` with no ids returns
        // the state only).
        let query = json!({
            "accountId": self.account(),
            "filter": { "inMailbox": mailbox.0 },
            "position": 0,
            "limit": 1,
            "calculateTotal": true,
        });
        let get = json!({
            "accountId": self.account(),
            "ids": [],
            "properties": ["id"],
        });
        let mut results = self
            .client
            .call(&[("Email/query", query), ("Email/get", get)])
            .await?;
        let got = expect_ok(results.remove(1), "Email/get")?;
        let queried = expect_ok(results.remove(0), "Email/query")?;
        let count = queried
            .get("total")
            .and_then(Value::as_u64)
            .ok_or_else(|| MailError::Protocol("Email/query without total".into()))?;
        let state = got
            .get("state")
            .and_then(Value::as_str)
            .map(|s| SyncToken(s.to_owned()));
        Ok(IdCount {
            count: u32::try_from(count).unwrap_or(u32::MAX),
            state,
        })
    }

    async fn search(&mut self, text: &str, limit: u32) -> Result<Vec<EmailSummary>, MailError> {
        Ok(self
            .query_and_get(json!({ "text": text }), 0, limit)
            .await?
            .0)
    }
}

impl<H: HttpClient> MailChanges for JmapMailBackend<H> {
    async fn change_email(
        &mut self,
        email: &RemoteEmailId,
        change: &EmailChange,
    ) -> Result<(), MailError> {
        let args = change_args(self.account(), &email.0, change);
        // HTTP 404 from the API endpoint is not the email being gone; only
        // the `notFound` SetError below is.
        let mut results = self
            .client
            .call(&[("Email/set", args)])
            .await
            .map_err(|e| match e {
                MailError::NotFound => {
                    MailError::Network("the server's API address was not found".into())
                }
                other => other,
            })?;
        let value = results
            .remove(0)
            .map_err(|e| method_error(&e, "Email/set"))?;
        let refused = ["notUpdated", "notDestroyed"].iter().find_map(|key| {
            value
                .get(key)
                .and_then(|m| m.get(&email.0))
                .map(|e| e.get("type").and_then(Value::as_str).unwrap_or("unknown"))
        });
        match refused {
            None => Ok(()),
            Some("notFound") => Err(MailError::NotFound),
            Some("serverFail" | "serverUnavailable" | "rateLimit") => Err(MailError::Network(
                "the server could not make the change for now".into(),
            )),
            Some(kind) => Err(MailError::Rejected(kind.to_owned())),
        }
    }

    async fn create_folder(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailbox, MailError> {
        // The same Mailbox/set call serves mail import.
        let id =
            nomailer_core::backend::import::MailImport::create_mailbox(self, name, parent).await?;
        Ok(RemoteMailbox {
            access: None,
            id,
            name: name.to_owned(),
            parent: parent.cloned(),
            role: None,
            can_hold_emails: true,
            total_emails: Some(0),
            unread_emails: Some(0),
        })
    }

    async fn change_folder(&mut self, change: &MailboxChange) -> Result<(), MailError> {
        self.send_folder_change(change).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_snoozed_role_is_read() {
        // RFC 9979 registers `Snoozed`; JMAP roles use the same registry.
        assert_eq!(role(Some("snoozed")), Some(MailboxRole::Snoozed));
        assert_eq!(role(Some("scheduled")), None);
    }

    #[test]
    fn utc_dates_round_trip() {
        for t in [0, 951_827_696, 1_795_165_200, 4_102_444_799] {
            assert_eq!(parse_utc_date(&format_utc_date(t)), Some(t));
        }
        assert_eq!(format_utc_date(1_795_165_200), "2026-11-20T09:00:00Z");
    }

    #[test]
    fn change_patches() {
        let flag = EmailChange::Keyword {
            keyword: Keyword::new("$flagged"),
            set: false,
        };
        assert_eq!(
            change_args("a", "e1", &flag),
            json!({ "accountId": "a", "update": { "e1": { "keywords/$flagged": null } } })
        );
        let r = |id: &str| RemoteMailboxId(id.into());
        let moved = EmailChange::Mailboxes {
            remove: vec![r("in/box")],
            add: r("arch~ive"),
            replace: false,
        };
        assert_eq!(
            change_args("a", "e1", &moved),
            json!({ "accountId": "a", "update": { "e1": {
                "mailboxIds/in~1box": null, "mailboxIds/arch~0ive": true } } })
        );
        let trash = EmailChange::Mailboxes {
            remove: vec![r("x"), r("y")],
            add: r("t"),
            replace: true,
        };
        assert_eq!(
            change_args("a", "e1", &trash),
            json!({ "accountId": "a", "update": { "e1": { "mailboxIds": { "t": true } } } })
        );
        assert_eq!(
            change_args("a", "e1", &EmailChange::Destroy),
            json!({ "accountId": "a", "destroy": ["e1"] })
        );
    }

    #[test]
    fn utc_dates() {
        assert_eq!(parse_utc_date("1970-01-01T00:00:00Z"), Some(0));
        assert_eq!(parse_utc_date("2026-11-20T09:00:00Z"), Some(1_795_165_200));
        assert_eq!(
            parse_utc_date("2000-02-29T12:34:56.789Z"),
            Some(951_827_696)
        );
        assert_eq!(parse_utc_date("2026-11-20T09:00:00+01:00"), None);
        assert_eq!(parse_utc_date("2026-13-20T09:00:00Z"), None);
        assert_eq!(parse_utc_date("garbage"), None);
    }
}
