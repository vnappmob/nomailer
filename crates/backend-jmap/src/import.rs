//! Importing messages over JMAP: blob upload and `Email/import` (RFC 8621
//! section 4.8), and creating mailboxes with `Mailbox/set`. See the
//! architecture document, "P2: PST import".

use nomailer_core::backend::import::{ImportRequest, ImportResult, MailImport};
use nomailer_core::backend::mail::{MailError, RemoteEmailId, RemoteMailboxId};
use nomailer_core::shell::HttpClient;
use serde_json::{Map, Value, json};

use crate::backend::{JmapMailBackend, format_utc_date};
use crate::client::expect_ok;

/// The `type` of a `SetError`, or `unknown`.
fn set_error_type(error: &Value) -> String {
    error
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("unknown")
        .to_owned()
}

/// A `SetError` that describes a temporary condition of the server.
fn transient(kind: &str) -> bool {
    matches!(kind, "serverFail" | "serverUnavailable" | "rateLimit")
}

impl<H: HttpClient> MailImport for JmapMailBackend<H> {
    fn import_supported(&self) -> bool {
        // `Email/import` and `Mailbox/set` are part of the Mail capability,
        // which every session this backend accepts has.
        true
    }

    async fn create_mailbox(
        &mut self,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<RemoteMailboxId, MailError> {
        let account = self.client().session().account_id.clone();
        let args = json!({
            "accountId": account,
            "create": { "m": { "name": name, "parentId": parent.map(|p| p.0.as_str()) } },
        });
        let mut results = self.client().call(&[("Mailbox/set", args)]).await?;
        let value = expect_ok(results.remove(0), "Mailbox/set")?;
        if let Some(id) = value
            .get("created")
            .and_then(|c| c.get("m"))
            .and_then(|m| m.get("id"))
            .and_then(Value::as_str)
        {
            return Ok(RemoteMailboxId(id.to_owned()));
        }
        match value.get("notCreated").and_then(|n| n.get("m")) {
            Some(error) => {
                let kind = set_error_type(error);
                if transient(&kind) {
                    Err(MailError::Network(
                        "the server could not create the folder for now".into(),
                    ))
                } else {
                    Err(MailError::Rejected(kind))
                }
            }
            None => Err(MailError::Protocol(
                "Mailbox/set answered neither created nor notCreated".into(),
            )),
        }
    }

    async fn import_emails(
        &mut self,
        emails: Vec<ImportRequest>,
    ) -> Result<Vec<ImportResult>, MailError> {
        let account = self.client().session().account_id.clone();
        let mut results: Vec<Option<ImportResult>> = vec![None; emails.len()];
        let mut creates = Map::new();
        for (index, email) in emails.into_iter().enumerate() {
            let blob = match self.client().upload("message/rfc822", email.raw).await {
                Ok(blob) => blob,
                Err(MailError::Rejected(kind)) => {
                    results[index] = Some(ImportResult::Refused(kind));
                    continue;
                }
                Err(e) => return Err(e),
            };
            let keywords: Map<String, Value> = email
                .keywords
                .iter()
                .map(|k| (k.as_str().to_owned(), Value::Bool(true)))
                .collect();
            let mut create = json!({
                "blobId": blob,
                "mailboxIds": { email.mailbox.0: true },
                "keywords": keywords,
            });
            if let Some(at) = email.received_at {
                create["receivedAt"] = Value::String(format_utc_date(at));
            }
            creates.insert(format!("i{index}"), create);
        }
        if !creates.is_empty() {
            let args = json!({ "accountId": account, "emails": creates });
            let mut answer = self.client().call(&[("Email/import", args)]).await?;
            let value = expect_ok(answer.remove(0), "Email/import")?;
            let created = value.get("created").and_then(Value::as_object);
            let not_created = value.get("notCreated").and_then(Value::as_object);
            let mut retry_later = false;
            for (index, slot) in results.iter_mut().enumerate() {
                if slot.is_some() {
                    continue;
                }
                let key = format!("i{index}");
                if let Some(id) = created
                    .and_then(|c| c.get(&key))
                    .and_then(|e| e.get("id"))
                    .and_then(Value::as_str)
                {
                    *slot = Some(ImportResult::Created(RemoteEmailId(id.to_owned())));
                } else if let Some(error) = not_created.and_then(|n| n.get(&key)) {
                    let kind = set_error_type(error);
                    if kind == "alreadyExists"
                        && let Some(existing) = error.get("existingId").and_then(Value::as_str)
                    {
                        *slot = Some(ImportResult::Exists(RemoteEmailId(existing.to_owned())));
                    } else if transient(&kind) {
                        retry_later = true;
                    } else {
                        *slot = Some(ImportResult::Refused(kind));
                    }
                }
            }
            if retry_later {
                // Some were created, others may be later; the caller
                // settles the batch against the mailbox and sends the rest
                // again.
                return Err(MailError::Network(
                    "the server could not import every message for now".into(),
                ));
            }
        }
        // A message the server did not mention is left out of the answer;
        // the caller checks the mailbox for it.
        Ok(results
            .into_iter()
            .map_while(std::convert::identity)
            .collect())
    }
}
