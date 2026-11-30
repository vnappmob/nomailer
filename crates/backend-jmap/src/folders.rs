//! Folder changes over JMAP (card p4-19): `Mailbox/set` for rename, move
//! and delete, and `Email/query` with `Email/set` in rounds for marking a
//! folder read and emptying it. See the architecture document, "P4: folder
//! and list housekeeping".

use nomailer_core::backend::mail::{MailError, MailboxChange, RemoteMailboxId};
use nomailer_core::shell::HttpClient;
use serde_json::{Map, Value, json};

use crate::backend::{JmapMailBackend, format_utc_date, pointer};
use crate::client::{MethodResult, expect_ok};

/// Most emails changed by one round.
const CHUNK: u64 = 500;

/// Most rounds of one operation: 200,000 messages. A folder larger than
/// that is finished by the next attempt.
const MAX_ROUNDS: usize = 400;

/// A `SetError` that describes a temporary condition of the server.
fn transient(kind: &str) -> bool {
    matches!(kind, "serverFail" | "serverUnavailable" | "rateLimit")
}

/// The error for the first refusal under `key` (`notUpdated`,
/// `notDestroyed`) of a `/set` answer, ignoring objects that are gone.
fn refusal(value: &Value, keys: &[&str]) -> Result<(), MailError> {
    for key in keys {
        let Some(map) = value.get(key).and_then(Value::as_object) else {
            continue;
        };
        for error in map.values() {
            let kind = error
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or("unknown");
            if kind == "notFound" {
                continue;
            }
            if transient(kind) {
                return Err(MailError::Network(
                    "the server could not make the change for now".into(),
                ));
            }
            return Err(MailError::Rejected(kind.to_owned()));
        }
    }
    Ok(())
}

/// HTTP 404 from the API endpoint is not the object being gone.
fn api_missing(e: MailError) -> MailError {
    match e {
        MailError::NotFound => MailError::Network("the server's API address was not found".into()),
        other => other,
    }
}

impl<H: HttpClient> JmapMailBackend<H> {
    fn chunk(&self) -> u64 {
        self.client()
            .session()
            .max_objects_in_get
            .map_or(CHUNK, |m| m.clamp(1, CHUNK))
    }

    async fn one(&self, method: &str, args: Value) -> Result<Value, MailError> {
        let mut results: Vec<MethodResult> = self
            .client()
            .call(&[(method, args)])
            .await
            .map_err(api_missing)?;
        expect_ok(results.remove(0), method)
    }

    async fn update_mailbox(
        &self,
        mailbox: &RemoteMailboxId,
        name: &str,
        parent: Option<&RemoteMailboxId>,
    ) -> Result<(), MailError> {
        let account = self.client().session().account_id.clone();
        let value = self
            .one(
                "Mailbox/set",
                json!({
                    "accountId": account,
                    "update": { &mailbox.0: { "name": name, "parentId": parent.map(|p| &p.0) } },
                }),
            )
            .await?;
        if value
            .get("notUpdated")
            .and_then(|n| n.get(&mailbox.0))
            .and_then(|e| e.get("type"))
            .and_then(Value::as_str)
            == Some("notFound")
        {
            return Err(MailError::NotFound);
        }
        refusal(&value, &["notUpdated"])
    }

    async fn destroy_mailboxes(&self, mailboxes: &[RemoteMailboxId]) -> Result<(), MailError> {
        let account = self.client().session().account_id.clone();
        // One folder per call, deepest first: a folder with children cannot
        // be destroyed, and the order within one call is not promised.
        for mailbox in mailboxes {
            let value = self
                .one(
                    "Mailbox/set",
                    json!({
                        "accountId": account,
                        "destroy": [&mailbox.0],
                        "onDestroyRemoveEmails": true,
                    }),
                )
                .await?;
            refusal(&value, &["notDestroyed"])?;
        }
        Ok(())
    }

    async fn mark_read(&self, mailbox: &RemoteMailboxId, before: i64) -> Result<(), MailError> {
        let account = self.client().session().account_id.clone();
        let mut previous: Vec<String> = Vec::new();
        for _ in 0..MAX_ROUNDS {
            let queried = self
                .one(
                    "Email/query",
                    json!({
                        "accountId": account,
                        "filter": {
                            "inMailbox": mailbox.0,
                            "notKeyword": "$seen",
                            "before": format_utc_date(before),
                        },
                        "limit": self.chunk(),
                    }),
                )
                .await?;
            let ids = id_list(&queried);
            if ids.is_empty() {
                return Ok(());
            }
            if ids == previous {
                return Err(MailError::Protocol(
                    "the server did not mark the messages as read".into(),
                ));
            }
            let update: Map<String, Value> = ids
                .iter()
                .map(|id| (id.clone(), json!({ "keywords/$seen": true })))
                .collect();
            let value = self
                .one(
                    "Email/set",
                    json!({ "accountId": account, "update": update }),
                )
                .await?;
            refusal(&value, &["notUpdated"])?;
            previous = ids;
        }
        Ok(())
    }

    async fn empty(
        &self,
        mailbox: &RemoteMailboxId,
        before: i64,
        children: &[RemoteMailboxId],
    ) -> Result<(), MailError> {
        let account = self.client().session().account_id.clone();
        let mut previous: Vec<String> = Vec::new();
        for _ in 0..MAX_ROUNDS {
            let query = json!({
                "accountId": account,
                "filter": { "inMailbox": mailbox.0, "before": format_utc_date(before) },
                "limit": self.chunk(),
            });
            let get = json!({
                "accountId": account,
                "#ids": { "resultOf": "0", "name": "Email/query", "path": "/ids" },
                "properties": ["id", "mailboxIds"],
            });
            let mut results = self
                .client()
                .call(&[("Email/query", query), ("Email/get", get)])
                .await
                .map_err(api_missing)?;
            let got = expect_ok(results.remove(1), "Email/get")?;
            let queried = expect_ok(results.remove(0), "Email/query")?;
            let ids = id_list(&queried);
            if ids.is_empty() {
                break;
            }
            if ids == previous {
                return Err(MailError::Protocol(
                    "the server did not remove the messages".into(),
                ));
            }
            let mut destroy: Vec<String> = Vec::new();
            let mut update = Map::new();
            for email in got
                .get("list")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
            {
                let Some(id) = email.get("id").and_then(Value::as_str) else {
                    continue;
                };
                let elsewhere = email
                    .get("mailboxIds")
                    .and_then(Value::as_object)
                    .is_some_and(|m| m.keys().any(|k| *k != mailbox.0));
                if elsewhere {
                    // Invariant 6: it only leaves this folder.
                    let mut patch = Map::new();
                    patch.insert(format!("mailboxIds/{}", pointer(&mailbox.0)), Value::Null);
                    update.insert(id.to_owned(), Value::Object(patch));
                } else {
                    destroy.push(id.to_owned());
                }
            }
            let value = self
                .one(
                    "Email/set",
                    json!({ "accountId": account, "update": update, "destroy": destroy }),
                )
                .await?;
            refusal(&value, &["notUpdated", "notDestroyed"])?;
            previous = ids;
        }
        self.destroy_mailboxes(children).await
    }

    /// Sends a folder change; see [`MailboxChange`].
    pub(crate) async fn send_folder_change(&self, change: &MailboxChange) -> Result<(), MailError> {
        match change {
            MailboxChange::Update {
                mailbox,
                name,
                parent,
            } => self.update_mailbox(mailbox, name, parent.as_ref()).await,
            MailboxChange::Destroy { mailboxes, .. } => self.destroy_mailboxes(mailboxes).await,
            MailboxChange::MarkRead { mailbox, before } => self.mark_read(mailbox, *before).await,
            MailboxChange::Empty {
                mailbox,
                before,
                children,
                ..
            } => self.empty(mailbox, *before, children).await,
            MailboxChange::Share {
                mailbox,
                principal,
                rights,
            } => {
                self.share_mailbox(mailbox, principal, rights.as_ref())
                    .await
            }
        }
    }

    /// Sets one entry of the folder's `shareWith` (JMAP Mail Sharing): a
    /// patch of `shareWith/<principal>`, so the other entries stay and a
    /// repeat sets the same value.
    async fn share_mailbox(
        &self,
        mailbox: &RemoteMailboxId,
        principal: &str,
        rights: Option<&nomailer_core::share::Rights>,
    ) -> Result<(), MailError> {
        let account = self.client().session().account_id.clone();
        let value = self
            .one(
                "Mailbox/set",
                json!({
                    "accountId": account,
                    "update": { &mailbox.0: {
                        crate::backend::share_path(principal): crate::backend::rights_patch(
                            &nomailer_core::share::mailbox::ALL,
                            rights,
                        ),
                    } },
                }),
            )
            .await?;
        if value
            .get("notUpdated")
            .and_then(|n| n.get(&mailbox.0))
            .and_then(|e| e.get("type"))
            .and_then(Value::as_str)
            == Some("notFound")
        {
            return Err(MailError::NotFound);
        }
        refusal(&value, &["notUpdated"])
    }
}

fn id_list(queried: &Value) -> Vec<String> {
    queried
        .get("ids")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|v| v.as_str().map(str::to_owned))
        .collect()
}
