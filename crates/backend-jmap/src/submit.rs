//! Drafts and submission over JMAP (RFC 8621 sections 4.6, 6 and 7).
//!
//! See the architecture document, "Mail MVP slice 2". The server builds the
//! MIME message from `bodyStructure` and `bodyValues`. Idempotency rests on
//! the `Email` state: copies created since a checkpoint are listed with
//! `Email/changes` and matched by `Message-ID`, because the reference server
//! does not filter `Email/query` on that header.

use std::collections::HashMap;

use nomailer_core::backend::mail::{EmailAddress, MailError, RemoteEmailId};
use nomailer_core::backend::submit::{
    Earlier, Folders, HeldSend, MailSubmission, OutgoingMessage, OutgoingReport, RemoteIdentity,
    RemoteIdentityId, WriteCheckpoint, WriteOutcome,
};
use nomailer_core::shell::HttpClient;
use serde::Deserialize;
use serde_json::{Map, Value, json};

use crate::backend::JmapMailBackend;
use crate::client::{expect_ok, method_error};

/// Changes requested per `Email/changes` call while looking for copies.
const MAX_CHANGES: u32 = 500;

/// Upper bound on `Email/changes` calls in one search.
const MAX_CHANGE_ROUNDS: usize = 200;

/// Ids per `Email/get` while looking for copies; the reference server
/// accepts 500.
const GET_BATCH: usize = 500;

const DRAFT: &str = "$draft";
const SEEN: &str = "$seen";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct JmapIdentity {
    id: String,
    name: Option<String>,
    email: String,
    #[serde(default)]
    text_signature: Option<String>,
    #[serde(default)]
    html_signature: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Copy {
    id: String,
    message_id: Option<Vec<String>>,
    #[serde(default)]
    keywords: HashMap<String, bool>,
}

fn address(a: &EmailAddress) -> Value {
    json!({ "name": a.name, "email": a.email })
}

fn addresses(list: &[EmailAddress]) -> Value {
    Value::Array(list.iter().map(address).collect())
}

/// For an iMIP part (`text/calendar` with a `method` parameter), the part's
/// type with its parameters but without `charset`, and the charset. The
/// reference server takes the method in `type` and refuses a
/// `Content-Type` header next to it (checked 2026-11-21).
fn calendar_part(content_type: &str) -> Option<(String, Option<String>)> {
    let mut params = content_type.split(';').map(str::trim);
    if !params.next()?.eq_ignore_ascii_case("text/calendar") {
        return None;
    }
    let mut kept = vec!["text/calendar".to_owned()];
    let mut charset = None;
    let mut method = false;
    for p in params {
        let (name, value) = p.split_once('=')?;
        let name = name.trim().to_ascii_lowercase();
        let value = value.trim().trim_matches('"');
        match name.as_str() {
            "charset" => charset = Some(value.to_owned()),
            "method" => {
                method = true;
                kept.push(format!("method={value}"));
            }
            _ => kept.push(format!("{name}={value}")),
        }
    }
    method.then(|| (kept.join("; "), charset))
}

/// The `Email` object to create for a message, filed in `mailbox` as a
/// draft. `blobs` are the uploaded attachments, in the order of
/// `message.attachments`. Empty optional headers are left out. An iMIP
/// attachment (a reply to an invitation) goes inside the
/// `multipart/alternative` part, where calendar clients look for it.
fn email_object(message: &OutgoingMessage, mailbox: &str, blobs: &[String]) -> Value {
    let mut email = Map::new();
    email.insert("mailboxIds".into(), json!({ mailbox: true }));
    email.insert("keywords".into(), json!({ DRAFT: true, SEEN: true }));
    email.insert("from".into(), json!([address(&message.from)]));
    if let Some(sender) = &message.sender {
        email.insert("sender".into(), json!([address(sender)]));
    }
    for (name, list) in [
        ("to", &message.to),
        ("cc", &message.cc),
        ("bcc", &message.bcc),
    ] {
        if !list.is_empty() {
            email.insert(name.into(), addresses(list));
        }
    }
    email.insert("subject".into(), json!(message.subject));
    email.insert("messageId".into(), json!([message.message_id]));
    if !message.in_reply_to.is_empty() {
        email.insert("inReplyTo".into(), json!(message.in_reply_to));
    }
    if !message.references.is_empty() {
        email.insert("references".into(), json!(message.references));
    }
    // A read receipt is asked of the recipients (RFC 8098 section 2.1).
    if let Some(to) = &message.read_receipt_to {
        email.insert(
            "header:Disposition-Notification-To:asAddresses".into(),
            json!([address(to)]),
        );
    }
    // Importance (card ux-21, D67): nothing for Normal.
    if let Some(x_priority) = message.importance.x_priority() {
        email.insert(
            "header:Importance:asText".into(),
            json!(message.importance.as_str()),
        );
        email.insert("header:X-Priority:asText".into(), json!(x_priority));
    }
    // Sensitivity (card ux-97, D96): nothing for Normal.
    if let Some(value) = message.sensitivity.header_value() {
        email.insert("header:Sensitivity:asText".into(), json!(value));
    }
    // A message written in plain text (card ux-97, D96) has no HTML part.
    let plain = message.html.is_empty();
    let mut alternative = vec![json!({ "partId": "text", "type": "text/plain" })];
    if !plain {
        alternative.push(json!({ "partId": "html", "type": "text/html" }));
    }
    let mut parts = Vec::new();
    let mut related = Vec::new();
    for (a, blob) in message.attachments.iter().zip(blobs) {
        // Without an HTML part nothing shows a picture by `cid:`: it is an
        // ordinary attachment (card ux-97, D96).
        if let Some(cid) = a.content_id.as_ref().filter(|_| !plain) {
            related.push(json!({
                "blobId": blob,
                "type": a.content_type,
                "name": a.name,
                "disposition": "inline",
                "cid": cid,
            }));
            continue;
        }
        match calendar_part(&a.content_type) {
            Some((kind, charset)) => {
                let mut part = json!({ "blobId": blob, "type": kind });
                if let Some(c) = charset {
                    part["charset"] = json!(c);
                }
                alternative.push(part);
            }
            None => parts.push(json!({
                "blobId": blob,
                "type": a.content_type,
                "name": a.name,
                "disposition": "attachment",
            })),
        }
    }
    if !related.is_empty() {
        // Pictures the HTML shows through `cid:` travel with it (card
        // p2-sig-01).
        related.insert(0, alternative[1].take());
        alternative[1] = json!({ "type": "multipart/related", "subParts": related });
    }
    let alternative = if alternative.len() == 1 {
        alternative.remove(0)
    } else {
        json!({ "type": "multipart/alternative", "subParts": alternative })
    };
    let structure = if parts.is_empty() {
        alternative
    } else {
        parts.insert(0, alternative);
        json!({ "type": "multipart/mixed", "subParts": parts })
    };
    email.insert("bodyStructure".into(), structure);
    let values = if plain {
        json!({ "text": { "value": message.text } })
    } else {
        json!({
            "text": { "value": message.text },
            "html": { "value": message.html },
        })
    };
    email.insert("bodyValues".into(), values);
    Value::Object(email)
}

/// The type of the `SetError` for creation id `key`, if creation failed.
fn not_created(result: &Value, key: &str) -> Option<String> {
    let error = result.get("notCreated")?.get(key)?;
    Some(
        error
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or("unknown")
            .to_owned(),
    )
}

fn created_id(result: &Value, key: &str) -> Result<RemoteEmailId, MailError> {
    if let Some(kind) = not_created(result, key) {
        return Err(MailError::Rejected(kind));
    }
    result
        .get("created")
        .and_then(|c| c.get(key))
        .and_then(|c| c.get("id"))
        .and_then(Value::as_str)
        .map(|id| RemoteEmailId(id.to_owned()))
        .ok_or_else(|| MailError::Protocol("Email/set created nothing".into()))
}

/// The envelope of a submission with SMTP parameters (RFC 8621 section 7;
/// values without xtext encoding): `HOLDUNTIL` on the sender for a send the
/// server holds until `release_at` (RFC 4865 section 3), and with `dsn`
/// `RET=HDRS` on the sender and `NOTIFY=SUCCESS,FAILURE` on every recipient
/// (RFC 3461 sections 4.3 and 4.1). `None` when no parameter is needed: the
/// server then derives the envelope from the headers. Given, it names every
/// recipient once.
fn envelope(message: &OutgoingMessage, release_at: Option<i64>, dsn: bool) -> Option<Value> {
    if release_at.is_none() && !dsn {
        return None;
    }
    let mut seen: Vec<String> = Vec::new();
    let mut rcpt = Vec::new();
    for a in message.to.iter().chain(&message.cc).chain(&message.bcc) {
        let key = a.email.to_ascii_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            rcpt.push(if dsn {
                json!({ "email": a.email, "parameters": { "NOTIFY": "SUCCESS,FAILURE" } })
            } else {
                json!({ "email": a.email })
            });
        }
    }
    let mut parameters = Map::new();
    if let Some(at) = release_at {
        parameters.insert(
            "HOLDUNTIL".into(),
            json!(crate::backend::format_utc_date(at)),
        );
    }
    if dsn {
        parameters.insert("RET".into(), json!("HDRS"));
    }
    Some(json!({
        "mailFrom": {
            "email": message.sender.as_ref().unwrap_or(&message.from).email,
            "parameters": parameters,
        },
        "rcptTo": rcpt,
    }))
}

/// The envelope of a report: the null sender (RFC 8098 section 3; RFC 8621
/// section 7 lets a server accept the empty address) and every recipient
/// once.
fn report_envelope(report: &OutgoingReport, null_sender: bool) -> Value {
    let mut seen: Vec<String> = Vec::new();
    let mut rcpt = Vec::new();
    for a in &report.to {
        let key = a.email.to_ascii_lowercase();
        if !seen.contains(&key) {
            seen.push(key);
            rcpt.push(json!({ "email": a.email }));
        }
    }
    let sender = if null_sender { "" } else { &report.from.email };
    json!({ "mailFrom": { "email": sender }, "rcptTo": rcpt })
}

/// True when a submission was refused for its envelope, as a server that
/// does not allow the empty sender address answers (RFC 8621 section 7
/// leaves that to the server).
fn envelope_refused(submitted: &Result<Value, crate::client::MethodError>) -> bool {
    let Ok(result) = submitted else {
        return false;
    };
    let Some(error) = result.get("notCreated").and_then(|n| n.get("submission")) else {
        return false;
    };
    error.get("type").and_then(Value::as_str) == Some("invalidProperties")
        && error
            .get("properties")
            .and_then(Value::as_array)
            .is_some_and(|p| p.iter().any(|p| p.as_str() == Some("envelope")))
}

/// The submission's result: an error for a refused submission.
fn submission_created(
    submitted: Result<Value, crate::client::MethodError>,
) -> Result<Value, MailError> {
    let submitted = submitted.map_err(|e| match method_error(&e, "EmailSubmission/set") {
        MailError::Protocol(_) => MailError::Rejected(e.kind),
        transient => transient,
    })?;
    if let Some(kind) = not_created(&submitted, "submission") {
        return Err(MailError::Rejected(kind));
    }
    submitted
        .get("created")
        .and_then(|c| c.get("submission"))
        .cloned()
        .ok_or_else(|| MailError::Protocol("EmailSubmission/set created nothing".into()))
}

fn new_state(result: &Value) -> Result<WriteCheckpoint, MailError> {
    result
        .get("newState")
        .and_then(Value::as_str)
        .map(|s| WriteCheckpoint(s.to_owned()))
        .ok_or_else(|| MailError::Protocol("Email/set without newState".into()))
}

impl<H: HttpClient> JmapMailBackend<H> {
    fn account_id(&self) -> &str {
        &self.client().session().account_id
    }

    /// Copies of the message `message_id` created since `since`: their ids
    /// and whether each is still a draft.
    async fn copies_since(
        &self,
        since: &WriteCheckpoint,
        message_id: &str,
    ) -> Result<Vec<(RemoteEmailId, bool)>, MailError> {
        let mut state = since.0.clone();
        let mut created: Vec<String> = Vec::new();
        let mut finished = false;
        for _ in 0..MAX_CHANGE_ROUNDS {
            let args = json!({
                "accountId": self.account_id(),
                "sinceState": state,
                "maxChanges": MAX_CHANGES,
            });
            let mut results = self.client().call(&[("Email/changes", args)]).await?;
            // `cannotCalculateChanges` is the standard answer; the reference
            // server answers `invalidArguments` for a state it does not know.
            // Either way the earlier attempt cannot be checked. Other errors
            // are retried with the checkpoint kept.
            let value = match results.remove(0) {
                Ok(value) => value,
                Err(e) if e.kind == "cannotCalculateChanges" || e.kind == "invalidArguments" => {
                    return Err(MailError::Unconfirmed);
                }
                Err(e) => return Err(method_error(&e, "Email/changes")),
            };
            let ids = |key: &str| -> Vec<String> {
                value
                    .get(key)
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_str)
                            .map(str::to_owned)
                            .collect()
                    })
                    .unwrap_or_default()
            };
            created.extend(ids("created"));
            state = value
                .get("newState")
                .and_then(Value::as_str)
                .ok_or_else(|| MailError::Protocol("Email/changes without newState".into()))?
                .to_owned();
            if !value
                .get("hasMoreChanges")
                .and_then(Value::as_bool)
                .unwrap_or(false)
            {
                finished = true;
                break;
            }
        }
        if !finished {
            return Err(MailError::Unconfirmed);
        }
        let mut copies = Vec::new();
        for chunk in created.chunks(GET_BATCH) {
            let args = json!({
                "accountId": self.account_id(),
                "ids": chunk,
                "properties": ["messageId", "keywords"],
            });
            let mut results = self.client().call(&[("Email/get", args)]).await?;
            let mut value = expect_ok(results.remove(0), "Email/get")?;
            let list: Vec<Copy> =
                serde_json::from_value(value.get_mut("list").map(Value::take).unwrap_or_default())
                    .map_err(|_| {
                        MailError::Protocol("unexpected shape of Email/get list".into())
                    })?;
            copies.extend(
                list.into_iter()
                    .filter(|c| {
                        c.message_id
                            .as_ref()
                            .is_some_and(|ids| ids.iter().any(|id| id == message_id))
                    })
                    .map(|c| {
                        let draft = c.keywords.get(DRAFT).copied().unwrap_or(false);
                        (RemoteEmailId(c.id), draft)
                    }),
            );
        }
        Ok(copies)
    }

    /// The draft copies to remove, and whether a sent copy was found.
    async fn earlier_copies(
        &self,
        message_id: &str,
        earlier: Earlier<'_>,
    ) -> Result<(Vec<String>, bool), MailError> {
        let mut drafts: Vec<String> = earlier.known.map(|k| k.0.clone()).into_iter().collect();
        let mut sent = false;
        if let Some(since) = earlier.unconfirmed_since {
            for (id, is_draft) in self.copies_since(since, message_id).await? {
                if is_draft {
                    if !drafts.contains(&id.0) {
                        drafts.push(id.0);
                    }
                } else {
                    sent = true;
                }
            }
        }
        Ok((drafts, sent))
    }

    /// Uploads the attachments of `message` and returns their blob ids in
    /// order. Blobs are uploaded on every attempt: they expire on the
    /// server (how soon is unverified), and a retry is rare.
    async fn upload_attachments(
        &self,
        message: &OutgoingMessage,
    ) -> Result<Vec<String>, MailError> {
        let mut blobs = Vec::with_capacity(message.attachments.len());
        for attachment in &message.attachments {
            blobs.push(
                self.client()
                    .upload(&attachment.content_type, attachment.data.clone())
                    .await?,
            );
        }
        Ok(blobs)
    }

    async fn destroy(&self, ids: &[String]) -> Result<WriteCheckpoint, MailError> {
        let args = json!({ "accountId": self.account_id(), "destroy": ids });
        let mut results = self.client().call(&[("Email/set", args)]).await?;
        // Ids that are already gone are reported in `notDestroyed`; the goal
        // is reached either way.
        new_state(&expect_ok(results.remove(0), "Email/set")?)
    }

    /// Sends `message`, held by the server until `release_at` when that is
    /// set. Returns the outcome and the id of the submission created.
    async fn send_inner(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
        release_at: Option<i64>,
    ) -> Result<(WriteOutcome, Option<String>), MailError> {
        let identity = message
            .identity
            .as_ref()
            .ok_or(MailError::Rejected("forbiddenFrom".into()))?;
        let (destroy, sent) = self.earlier_copies(&message.message_id, earlier).await?;
        if sent {
            // An earlier attempt was submitted; only tidy up its drafts.
            let checkpoint = if destroy.is_empty() {
                self.checkpoint().await?
            } else {
                self.destroy(&destroy).await?
            };
            return Ok((
                WriteOutcome {
                    remote_id: None,
                    checkpoint,
                    already_sent: true,
                },
                None,
            ));
        }
        let blobs = self.upload_attachments(message).await?;
        let mut on_success = Map::new();
        on_success.insert(format!("keywords/{DRAFT}"), Value::Null);
        if let Some(sent) = &folders.sent {
            on_success.insert(format!("mailboxIds/{}", folders.drafts.0), Value::Null);
            on_success.insert(format!("mailboxIds/{}", sent.0), Value::Bool(true));
        }
        let create = json!({
            "accountId": self.account_id(),
            "create": { "message": email_object(message, &folders.drafts.0, &blobs) },
            "destroy": destroy,
        });
        let mut submission = json!({ "identityId": identity.0, "emailId": "#message" });
        let dsn = message.delivery_receipt && self.delivery_receipts();
        if let Some(envelope) = envelope(message, release_at, dsn) {
            submission["envelope"] = envelope;
        }
        let submit = json!({
            "accountId": self.account_id(),
            "create": { "submission": submission },
            "onSuccessUpdateEmail": { "#submission": on_success },
        });
        let mut results = self
            .client()
            .call(&[("Email/set", create), ("EmailSubmission/set", submit)])
            .await?;
        let submitted = results.remove(1);
        let created = expect_ok(results.remove(0), "Email/set")?;
        created_id(&created, "message")?;
        let made = submission_created(submitted)?;
        let submission_id = made.get("id").and_then(Value::as_str).map(str::to_owned);
        Ok((
            WriteOutcome {
                remote_id: None,
                checkpoint: new_state(&created)?,
                already_sent: false,
            },
            submission_id,
        ))
    }

    /// Sends a report: its raw message is uploaded, imported as a draft
    /// copy and submitted with a null sender in one request; the copy loses
    /// its draft keyword when the server accepts the submission, as a sent
    /// message does, so a retry tells a sent report from a stray copy.
    async fn send_report_inner(
        &mut self,
        report: &OutgoingReport,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let identity = report
            .identity
            .as_ref()
            .ok_or(MailError::Rejected("forbiddenFrom".into()))?;
        let (destroy, sent) = self.earlier_copies(&report.message_id, earlier).await?;
        if sent {
            let checkpoint = if destroy.is_empty() {
                self.checkpoint().await?
            } else {
                self.destroy(&destroy).await?
            };
            return Ok(WriteOutcome {
                remote_id: None,
                checkpoint,
                already_sent: true,
            });
        }
        if !destroy.is_empty() {
            self.destroy(&destroy).await?;
        }
        let blob = self
            .client()
            .upload("message/rfc822", report.raw.clone())
            .await?;
        let mailbox = folders.sent.as_ref().unwrap_or(&folders.drafts);
        let import = json!({
            "accountId": self.account_id(),
            "emails": { "report": {
                "blobId": blob,
                "mailboxIds": { mailbox.0.as_str(): true },
                "keywords": { DRAFT: true, SEEN: true },
            } },
        });
        let submit = |email: &str, null_sender: bool| {
            let mut submit = json!({
                "accountId": self.account_id(),
                "create": { "submission": {
                    "identityId": identity.0,
                    "emailId": email,
                    "envelope": report_envelope(report, null_sender),
                } },
            });
            if folders.sent.is_some() {
                submit["onSuccessUpdateEmail"] =
                    json!({ "#submission": { format!("keywords/{DRAFT}"): null } });
            } else {
                // No Sent folder to keep the copy in.
                submit["onSuccessDestroyEmail"] = json!(["#submission"]);
            }
            submit
        };
        let first = submit("#report", true);
        let mut results = self
            .client()
            .call(&[("Email/import", import), ("EmailSubmission/set", first)])
            .await?;
        let mut submitted = results.remove(1);
        let imported = expect_ok(results.remove(0), "Email/import")?;
        let copy = created_id(&imported, "report")?;
        if envelope_refused(&submitted) {
            // The server does not take the null sender: the copy is
            // submitted again with the account's address as the envelope
            // sender, the closest it allows.
            let again = submit(&copy.0, false);
            submitted = self
                .client()
                .call(&[("EmailSubmission/set", again)])
                .await?
                .remove(0);
        }
        submission_created(submitted)?;
        Ok(WriteOutcome {
            remote_id: None,
            checkpoint: new_state(&imported)?,
            already_sent: false,
        })
    }

    /// The pending submission of the message with `message_id`, found by
    /// listing the account's pending submissions and the `Message-ID` of
    /// their emails.
    async fn find_pending_submission(&self, message_id: &str) -> Result<Option<String>, MailError> {
        let calls = [
            (
                "EmailSubmission/query",
                json!({ "accountId": self.account_id(), "filter": { "undoStatus": "pending" } }),
            ),
            (
                "EmailSubmission/get",
                json!({
                    "accountId": self.account_id(),
                    "#ids": { "resultOf": "0", "name": "EmailSubmission/query", "path": "/ids" },
                    "properties": ["emailId"],
                }),
            ),
            (
                "Email/get",
                json!({
                    "accountId": self.account_id(),
                    "#ids": { "resultOf": "1", "name": "EmailSubmission/get", "path": "/list/*/emailId" },
                    "properties": ["messageId"],
                }),
            ),
        ];
        let mut results = self.client().call(&calls).await?;
        let emails = expect_ok(results.remove(2), "Email/get")?;
        let submissions = expect_ok(results.remove(1), "EmailSubmission/get")?;
        let email_id = emails
            .get("list")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|e| {
                e.get("messageId")
                    .and_then(Value::as_array)
                    .is_some_and(|ids| ids.iter().any(|i| i.as_str() == Some(message_id)))
            })
            .and_then(|e| e.get("id").and_then(Value::as_str));
        Ok(submissions
            .get("list")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .find(|s| s.get("emailId").and_then(Value::as_str) == email_id && email_id.is_some())
            .and_then(|s| s.get("id").and_then(Value::as_str))
            .map(str::to_owned))
    }

    /// Cancels a held submission and files its email as a draft again.
    async fn cancel_submission(
        &self,
        submission: &str,
        message_id: &str,
        folders: &Folders,
    ) -> Result<RemoteEmailId, MailError> {
        let id = if submission.is_empty() {
            self.find_pending_submission(message_id)
                .await?
                .ok_or_else(|| MailError::Rejected("cannotUnsend".into()))?
        } else {
            submission.to_owned()
        };
        let args = json!({
            "accountId": self.account_id(),
            "ids": [id],
            "properties": ["emailId", "undoStatus"],
        });
        let mut results = self.client().call(&[("EmailSubmission/get", args)]).await?;
        let value = expect_ok(results.remove(0), "EmailSubmission/get")?;
        let Some(found) = value
            .get("list")
            .and_then(Value::as_array)
            .and_then(|l| l.first())
        else {
            // Gone: the server dropped the record after releasing it.
            return Err(MailError::Rejected("cannotUnsend".into()));
        };
        let email = found
            .get("emailId")
            .and_then(Value::as_str)
            .ok_or_else(|| MailError::Protocol("submission without emailId".into()))?
            .to_owned();
        match found.get("undoStatus").and_then(Value::as_str) {
            // An earlier attempt cancelled it and lost the answer.
            Some("canceled") => {}
            Some("pending") => {
                let args = json!({
                    "accountId": self.account_id(),
                    "update": { id.as_str(): { "undoStatus": "canceled" } },
                });
                let mut results = self.client().call(&[("EmailSubmission/set", args)]).await?;
                let value = expect_ok(results.remove(0), "EmailSubmission/set")?;
                if let Some(error) = value.get("notUpdated").and_then(|m| m.get(id.as_str())) {
                    let kind = error
                        .get("type")
                        .and_then(Value::as_str)
                        .unwrap_or("unknown");
                    return Err(MailError::Rejected(kind.to_owned()));
                }
            }
            _ => return Err(MailError::Rejected("cannotUnsend".into())),
        }
        // The server filed the message in Sent when it accepted the
        // submission; it goes back to Drafts with its draft keyword.
        let args = json!({
            "accountId": self.account_id(),
            "update": { email.as_str(): {
                "mailboxIds": { folders.drafts.0.as_str(): true },
                "keywords/$draft": true,
            } },
        });
        let mut results = self.client().call(&[("Email/set", args)]).await?;
        let value = expect_ok(results.remove(0), "Email/set")?;
        if let Some(error) = value.get("notUpdated").and_then(|m| m.get(email.as_str())) {
            let kind = error
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            return Err(MailError::Rejected(kind.to_owned()));
        }
        Ok(RemoteEmailId(email))
    }
}

impl<H: HttpClient> MailSubmission for JmapMailBackend<H> {
    fn templates_supported(&self) -> bool {
        // Storing a template is `Email/import` into a mailbox, which needs
        // only the Mail capability.
        true
    }

    async fn add_template(&mut self, raw: &[u8]) -> Result<RemoteEmailId, MailError> {
        use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
        use nomailer_core::backend::mail::{Keyword, MailBackend};
        use nomailer_core::templates;

        let folder = MailBackend::list_mailboxes(self)
            .await?
            .into_iter()
            .find(templates::is_folder);
        let mailbox = match folder {
            Some(folder) => folder.id,
            None => self.create_mailbox(templates::FOLDER_NAME, None).await?,
        };
        let request = ImportRequest {
            raw: raw.to_vec(),
            mailbox,
            keywords: vec![
                Keyword::new(templates::KEYWORD),
                Keyword::new(Keyword::SEEN),
            ],
            received_at: None,
        };
        match self.import_emails(vec![request]).await?.pop() {
            Some(ImportResult::Created(id) | ImportResult::Exists(id)) => Ok(id),
            Some(ImportResult::Refused(kind)) => Err(MailError::Rejected(kind)),
            None => Err(MailError::Protocol(
                "Email/import answered without the message".into(),
            )),
        }
    }

    async fn identities(&mut self) -> Result<Vec<RemoteIdentity>, MailError> {
        if !self.client().session().can_submit {
            return Ok(Vec::new());
        }
        let args = json!({ "accountId": self.account_id(), "ids": null });
        let mut results = self.client().call(&[("Identity/get", args)]).await?;
        let mut value = expect_ok(results.remove(0), "Identity/get")?;
        let list: Vec<JmapIdentity> =
            serde_json::from_value(value.get_mut("list").map(Value::take).unwrap_or_default())
                .map_err(|_| MailError::Protocol("unexpected shape of Identity/get".into()))?;
        Ok(list
            .into_iter()
            .map(|i| RemoteIdentity {
                id: RemoteIdentityId(i.id),
                name: i.name.filter(|n| !n.trim().is_empty()),
                email: i.email,
                text_signature: i.text_signature.unwrap_or_default(),
                html_signature: i.html_signature.unwrap_or_default(),
            })
            .collect())
    }

    async fn set_identity_signature(
        &mut self,
        identity: &RemoteIdentityId,
        text: &str,
        html: &str,
    ) -> Result<(), MailError> {
        if !self.client().session().can_submit {
            return Err(MailError::Unsupported("signatures"));
        }
        let args = json!({
            "accountId": self.account_id(),
            "update": { identity.0.as_str(): { "textSignature": text, "htmlSignature": html } },
        });
        let mut results = self.client().call(&[("Identity/set", args)]).await?;
        let value = expect_ok(results.remove(0), "Identity/set")?;
        match value
            .get("notUpdated")
            .and_then(|m| m.get(identity.0.as_str()))
            .map(|e| e.get("type").and_then(Value::as_str).unwrap_or("unknown"))
        {
            None => Ok(()),
            Some("notFound") => Ok(()),
            Some("serverFail" | "serverUnavailable" | "rateLimit") => Err(MailError::Network(
                "the server could not make the change for now".into(),
            )),
            Some(kind) => Err(MailError::Rejected(kind.to_owned())),
        }
    }

    async fn checkpoint(&mut self) -> Result<WriteCheckpoint, MailError> {
        let args = json!({ "accountId": self.account_id(), "ids": [], "properties": ["id"] });
        let mut results = self.client().call(&[("Email/get", args)]).await?;
        let value = expect_ok(results.remove(0), "Email/get")?;
        value
            .get("state")
            .and_then(Value::as_str)
            .map(|s| WriteCheckpoint(s.to_owned()))
            .ok_or_else(|| MailError::Protocol("Email/get without state".into()))
    }

    async fn save_draft(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let (destroy, _) = self.earlier_copies(&message.message_id, earlier).await?;
        let blobs = self.upload_attachments(message).await?;
        let args = json!({
            "accountId": self.account_id(),
            "create": { "draft": email_object(message, &folders.drafts.0, &blobs) },
            "destroy": destroy,
        });
        let mut results = self.client().call(&[("Email/set", args)]).await?;
        let result = expect_ok(results.remove(0), "Email/set")?;
        Ok(WriteOutcome {
            remote_id: Some(created_id(&result, "draft")?),
            checkpoint: new_state(&result)?,
            already_sent: false,
        })
    }

    fn delayed_send_limit(&self) -> Option<u64> {
        self.client().session().max_delayed_send
    }

    fn delivery_receipts(&self) -> bool {
        let session = self.client().session();
        session.can_submit && session.can_dsn
    }

    async fn send_report(
        &mut self,
        report: &OutgoingReport,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        if !self.client().session().can_submit {
            return Err(MailError::Unsupported("read receipts"));
        }
        self.send_report_inner(report, folders, earlier).await
    }

    fn attachment_limit(&self) -> Option<u64> {
        self.client().session().attachment_limit
    }

    async fn send(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
    ) -> Result<WriteOutcome, MailError> {
        let (outcome, _) = self.send_inner(message, folders, earlier, None).await?;
        Ok(outcome)
    }

    async fn send_held(
        &mut self,
        message: &OutgoingMessage,
        folders: &Folders,
        earlier: Earlier<'_>,
        release_at: i64,
    ) -> Result<HeldSend, MailError> {
        if self.delayed_send_limit().is_none() {
            return Err(MailError::Unsupported("sending later"));
        }
        let (outcome, submission) = self
            .send_inner(message, folders, earlier, Some(release_at))
            .await?;
        Ok(HeldSend {
            submission: submission.unwrap_or_default(),
            checkpoint: outcome.checkpoint,
        })
    }

    async fn cancel_held(
        &mut self,
        submission: &str,
        message_id: &str,
        folders: &Folders,
    ) -> Result<RemoteEmailId, MailError> {
        self.cancel_submission(submission, message_id, folders)
            .await
    }

    async fn discard_draft(
        &mut self,
        message_id: &str,
        earlier: Earlier<'_>,
    ) -> Result<(), MailError> {
        let (destroy, _) = self.earlier_copies(message_id, earlier).await?;
        if !destroy.is_empty() {
            self.destroy(&destroy).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn email_object_leaves_out_empty_headers() {
        let message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "abc@example.test".into(),
            identity: None,
            from: EmailAddress {
                name: Some("Alice".into()),
                email: "alice@example.test".into(),
            },
            to: vec![EmailAddress {
                name: None,
                email: "bob@example.test".into(),
            }],
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Hi".into(),
            html: "<p>x</p>".into(),
            text: "x".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: Vec::new(),
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let object = email_object(&message, "d", &[]);
        assert_eq!(object["mailboxIds"], json!({ "d": true }));
        assert_eq!(object["keywords"], json!({ "$draft": true, "$seen": true }));
        assert_eq!(object["messageId"], json!(["abc@example.test"]));
        for absent in ["cc", "bcc", "inReplyTo", "references"] {
            assert!(object.get(absent).is_none(), "{absent}");
        }
        assert_eq!(object["bodyValues"]["text"]["value"], "x");
        assert_eq!(object["bodyStructure"]["type"], "multipart/alternative");
    }

    #[test]
    fn a_plain_text_message_has_only_a_text_part() {
        let message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "abc@example.test".into(),
            identity: None,
            from: EmailAddress {
                name: None,
                email: "alice@example.test".into(),
            },
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Hi".into(),
            html: String::new(),
            text: "x".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: Vec::new(),
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let object = email_object(&message, "d", &[]);
        assert_eq!(
            object["bodyStructure"],
            json!({ "partId": "text", "type": "text/plain" })
        );
        assert_eq!(object["bodyValues"], json!({ "text": { "value": "x" } }));
    }

    #[test]
    fn a_plain_text_message_keeps_inline_pictures_as_attachments() {
        let message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "abc@example.test".into(),
            identity: None,
            from: EmailAddress {
                name: None,
                email: "alice@example.test".into(),
            },
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Hi".into(),
            html: String::new(),
            text: "x".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: vec![nomailer_core::backend::submit::OutgoingAttachment {
                name: "logo.png".into(),
                content_type: "image/png".into(),
                data: vec![1],
                content_id: Some("c1@example.test".into()),
            }],
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let object = email_object(&message, "d", &["b1".to_owned()]);
        let parts = object["bodyStructure"]["subParts"].as_array().unwrap();
        assert_eq!(parts[0], json!({ "partId": "text", "type": "text/plain" }));
        assert_eq!(parts[1]["blobId"], "b1");
        assert_eq!(parts[1]["disposition"], "attachment");
    }

    #[test]
    fn importance_is_written_only_when_it_is_not_normal() {
        use nomailer_core::importance::Importance;
        let mut message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "abc@example.test".into(),
            identity: None,
            from: EmailAddress {
                name: None,
                email: "alice@example.test".into(),
            },
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Hi".into(),
            html: "<p>x</p>".into(),
            text: "x".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: Vec::new(),
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let normal = email_object(&message, "d", &[]);
        assert!(normal.get("header:Importance:asText").is_none());
        assert!(normal.get("header:X-Priority:asText").is_none());
        message.importance = Importance::High;
        let high = email_object(&message, "d", &[]);
        assert_eq!(high["header:Importance:asText"], "high");
        assert_eq!(high["header:X-Priority:asText"], "1");
        message.importance = Importance::Low;
        let low = email_object(&message, "d", &[]);
        assert_eq!(low["header:Importance:asText"], "low");
        assert_eq!(low["header:X-Priority:asText"], "5");
    }

    #[test]
    fn sensitivity_is_written_only_when_it_is_not_normal() {
        use nomailer_core::sensitivity::Sensitivity;
        let mut message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "abc@example.test".into(),
            identity: None,
            from: EmailAddress {
                name: None,
                email: "alice@example.test".into(),
            },
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Hi".into(),
            html: "<p>x</p>".into(),
            text: "x".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: Vec::new(),
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let normal = email_object(&message, "d", &[]);
        assert!(normal.get("header:Sensitivity:asText").is_none());
        message.sensitivity = Sensitivity::Confidential;
        let set = email_object(&message, "d", &[]);
        assert_eq!(set["header:Sensitivity:asText"], "Company-Confidential");
    }

    #[test]
    fn attachments_make_a_mixed_message_of_uploaded_blobs() {
        let message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "abc@example.test".into(),
            identity: None,
            from: EmailAddress {
                name: None,
                email: "alice@example.test".into(),
            },
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Hi".into(),
            html: "<p>x</p>".into(),
            text: "x".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: vec![nomailer_core::backend::submit::OutgoingAttachment {
                name: "report.pdf".into(),
                content_type: "application/pdf".into(),
                data: b"%PDF".to_vec(),
                content_id: None,
            }],
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let object = email_object(&message, "d", &["blob1".to_owned()]);
        let structure = &object["bodyStructure"];
        assert_eq!(structure["type"], "multipart/mixed");
        assert_eq!(structure["subParts"][0]["type"], "multipart/alternative");
        assert_eq!(
            structure["subParts"][1],
            json!({
                "blobId": "blob1",
                "type": "application/pdf",
                "name": "report.pdf",
                "disposition": "attachment",
            })
        );
        // The text and HTML bodies are still given as values.
        assert_eq!(object["bodyValues"]["html"]["value"], "<p>x</p>");
    }

    #[test]
    fn inline_pictures_go_into_a_related_part_with_the_html() {
        let message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "abc@example.test".into(),
            identity: None,
            from: EmailAddress {
                name: None,
                email: "alice@example.test".into(),
            },
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Hi".into(),
            html: "<p><img src=\"cid:image1.abc@example.test\"></p>".into(),
            text: "x".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: vec![nomailer_core::backend::submit::OutgoingAttachment {
                name: "image1.png".into(),
                content_type: "image/png".into(),
                data: b"\x89PNG".to_vec(),
                content_id: Some("image1.abc@example.test".into()),
            }],
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let object = email_object(&message, "d", &["blob1".to_owned()]);
        let structure = &object["bodyStructure"];
        assert_eq!(structure["type"], "multipart/alternative");
        assert_eq!(structure["subParts"][0]["partId"], "text");
        let related = &structure["subParts"][1];
        assert_eq!(related["type"], "multipart/related");
        assert_eq!(
            related["subParts"][0],
            json!({ "partId": "html", "type": "text/html" })
        );
        assert_eq!(
            related["subParts"][1],
            json!({
                "blobId": "blob1",
                "type": "image/png",
                "name": "image1.png",
                "disposition": "inline",
                "cid": "image1.abc@example.test",
            })
        );
    }

    #[test]
    fn an_imip_reply_goes_inside_the_alternative_part() {
        let message = OutgoingMessage {
            importance: Default::default(),
            sensitivity: Default::default(),
            sender: None,
            message_id: "abc@example.test".into(),
            identity: None,
            from: EmailAddress {
                name: None,
                email: "alice@example.test".into(),
            },
            to: Vec::new(),
            cc: Vec::new(),
            bcc: Vec::new(),
            subject: "Accepted: Review".into(),
            html: "<p>x</p>".into(),
            text: "x".into(),
            in_reply_to: Vec::new(),
            references: Vec::new(),
            attachments: vec![nomailer_core::backend::submit::OutgoingAttachment {
                name: "invite.ics".into(),
                content_type: "text/calendar; method=REPLY; charset=utf-8".into(),
                data: b"BEGIN:VCALENDAR".to_vec(),
                content_id: None,
            }],
            read_receipt_to: None,
            delivery_receipt: false,
        };
        let object = email_object(&message, "d", &["blob1".to_owned()]);
        let structure = &object["bodyStructure"];
        assert_eq!(structure["type"], "multipart/alternative");
        assert_eq!(
            structure["subParts"][2],
            json!({ "blobId": "blob1", "type": "text/calendar; method=REPLY", "charset": "utf-8" })
        );
        // A plain .ics file without a method stays an attachment.
        assert_eq!(calendar_part("text/calendar; charset=utf-8"), None);
        assert_eq!(calendar_part("application/pdf"), None);
        assert_eq!(
            calendar_part("TEXT/CALENDAR; METHOD=\"COUNTER\""),
            Some(("text/calendar; method=COUNTER".to_owned(), None))
        );
    }
}
