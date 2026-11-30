//! Sieve scripts over JMAP (RFC 9661). See the architecture document,
//! "P2: rules as Sieve".

use nomailer_core::backend::mail::MailError;
use nomailer_core::backend::sieve::{SieveScriptInfo, SieveScripts};
use nomailer_core::shell::HttpClient;
use serde_json::{Value, json};

use crate::backend::JmapMailBackend;
use crate::client::{CAP_SIEVE, expect_ok};

/// The media type RFC 9661 uses for script content.
const SIEVE: &str = "application/sieve";

/// A `SetError` of the given object, as a [`MailError`]: the server being
/// unable to act for now is transient, anything else is a refusal.
fn set_error(value: &Value, key: &str, id: &str) -> Result<(), MailError> {
    match value
        .get(key)
        .and_then(|m| m.get(id))
        .map(|e| e.get("type").and_then(Value::as_str).unwrap_or("unknown"))
    {
        None => Ok(()),
        Some("serverFail" | "serverUnavailable" | "rateLimit") => Err(MailError::Network(
            "the server could not make the change for now".into(),
        )),
        Some(kind) => Err(MailError::Rejected(kind.to_owned())),
    }
}

impl<H: HttpClient> JmapMailBackend<H> {
    async fn sieve_call(&self, method: &str, args: Value) -> Result<Value, MailError> {
        if !self.client().session().can_sieve {
            return Err(MailError::Unsupported("sieve scripts"));
        }
        let mut results = self
            .client()
            .call_using(&[CAP_SIEVE], &[(method, args)])
            .await?;
        expect_ok(results.remove(0), method)
    }
}

impl<H: HttpClient> SieveScripts for JmapMailBackend<H> {
    fn sieve_supported(&self) -> bool {
        self.client().session().can_sieve
    }

    fn sieve_extensions(&self) -> Vec<String> {
        self.client().session().sieve_extensions.clone()
    }

    /// The reference server activates a script named `vacation` of its own
    /// for automatic replies (checked 2026-11-21, see "P2: rules as
    /// Sieve"), so it is not edited as rules (D72).
    fn sieve_reserved_scripts(&self) -> Vec<String> {
        if self.client().session().can_auto_reply {
            vec!["vacation".to_owned()]
        } else {
            Vec::new()
        }
    }

    async fn sieve_scripts(&mut self) -> Result<Vec<SieveScriptInfo>, MailError> {
        let account = self.client().session().account_id.clone();
        let value = self
            .sieve_call(
                "SieveScript/get",
                json!({ "accountId": account, "ids": null, "properties": ["name", "isActive"] }),
            )
            .await?;
        let list = value
            .get("list")
            .and_then(Value::as_array)
            .ok_or_else(|| MailError::Protocol("SieveScript/get returned no list".into()))?;
        Ok(list
            .iter()
            .filter_map(|s| {
                Some(SieveScriptInfo {
                    id: s.get("id")?.as_str()?.to_owned(),
                    name: s.get("name")?.as_str()?.to_owned(),
                    active: s.get("isActive")?.as_bool()?,
                })
            })
            .collect())
    }

    async fn sieve_content(&mut self, id: &str) -> Result<String, MailError> {
        let account = self.client().session().account_id.clone();
        let value = self
            .sieve_call(
                "SieveScript/get",
                json!({ "accountId": account, "ids": [id], "properties": ["blobId"] }),
            )
            .await?;
        let blob = value
            .get("list")
            .and_then(Value::as_array)
            .and_then(|l| l.first())
            .and_then(|s| s.get("blobId"))
            .and_then(Value::as_str)
            .ok_or(MailError::NotFound)?
            .to_owned();
        let bytes = self.client().download(&blob, "script.sieve", SIEVE).await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    async fn store_sieve_script(
        &mut self,
        existing: Option<&str>,
        name: &str,
        content: &str,
        activate: bool,
    ) -> Result<(), MailError> {
        let account = self.client().session().account_id.clone();
        if !self.sieve_supported() {
            return Err(MailError::Unsupported("sieve scripts"));
        }
        let blob = self
            .client()
            .upload(SIEVE, content.as_bytes().to_vec())
            .await?;
        let (mut args, key, id, target) = match existing {
            Some(id) => (
                json!({ "accountId": account, "update": { id: { "blobId": blob } } }),
                "notUpdated",
                id,
                id.to_owned(),
            ),
            None => (
                json!({
                    "accountId": account,
                    "create": { "rules": { "name": name, "blobId": blob } },
                }),
                "notCreated",
                "rules",
                "#rules".to_owned(),
            ),
        };
        // Updating a script's blob keeps it active or inactive (checked
        // 2026-11-21); only activating changes which script is active.
        if activate {
            args["onSuccessActivateScript"] = Value::String(target);
        }
        let value = self.sieve_call("SieveScript/set", args).await?;
        set_error(&value, key, id)
    }

    async fn delete_sieve_script(&mut self, id: &str) -> Result<(), MailError> {
        let account = self.client().session().account_id.clone();
        let active = self
            .sieve_scripts()
            .await?
            .into_iter()
            .any(|s| s.id == id && s.active);
        if active {
            // An active script cannot be destroyed (RFC 9661 section 2.4).
            self.sieve_call(
                "SieveScript/set",
                json!({ "accountId": account, "onSuccessDeactivateScript": true }),
            )
            .await?;
        }
        let value = self
            .sieve_call(
                "SieveScript/set",
                json!({ "accountId": account, "destroy": [id] }),
            )
            .await?;
        match value
            .get("notDestroyed")
            .and_then(|m| m.get(id))
            .map(|e| e.get("type").and_then(Value::as_str).unwrap_or("unknown"))
        {
            None | Some("notFound") => Ok(()),
            Some(kind) => Err(MailError::Rejected(kind.to_owned())),
        }
    }
}
