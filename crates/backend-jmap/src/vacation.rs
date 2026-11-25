//! Automatic replies over JMAP: the `VacationResponse` singleton (RFC 8621
//! section 8). See the architecture document, "P2: automatic replies".

use nomailer_core::backend::mail::MailError;
use nomailer_core::backend::vacation::{AutoReplies, AutoReplySettings};
use nomailer_core::shell::HttpClient;
use serde_json::{Value, json};

use crate::backend::{JmapMailBackend, format_utc_date, parse_utc_date};
use crate::client::{CAP_VACATION, expect_ok};

/// The only object's id (RFC 8621 section 8).
const SINGLETON: &str = "singleton";

fn text(object: &Value, key: &str) -> Option<String> {
    object.get(key).and_then(Value::as_str).map(str::to_owned)
}

fn date(object: &Value, key: &str) -> Option<i64> {
    object
        .get(key)
        .and_then(Value::as_str)
        .and_then(parse_utc_date)
        .map(|s| s * 1000)
}

fn utc(millis: Option<i64>) -> Value {
    millis.map_or(Value::Null, |m| json!(format_utc_date(m.div_euclid(1000))))
}

impl<H: HttpClient> AutoReplies for JmapMailBackend<H> {
    fn auto_replies_supported(&self) -> bool {
        self.client().session().can_auto_reply
    }

    async fn get_auto_replies(&mut self) -> Result<AutoReplySettings, MailError> {
        if !self.auto_replies_supported() {
            return Err(MailError::Unsupported("automatic replies"));
        }
        let args = json!({ "accountId": self.client().session().account_id, "ids": [SINGLETON] });
        let mut results = self
            .client()
            .call_using(&[CAP_VACATION], &[("VacationResponse/get", args)])
            .await?;
        let value = expect_ok(results.remove(0), "VacationResponse/get")?;
        let object = value
            .get("list")
            .and_then(Value::as_array)
            .and_then(|l| l.first())
            .ok_or_else(|| MailError::Protocol("VacationResponse/get returned no object".into()))?;
        Ok(AutoReplySettings {
            enabled: object
                .get("isEnabled")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            from: date(object, "fromDate"),
            until: date(object, "toDate"),
            subject: text(object, "subject"),
            text: text(object, "textBody"),
            html: text(object, "htmlBody"),
        })
    }

    async fn set_auto_replies(&mut self, settings: &AutoReplySettings) -> Result<(), MailError> {
        if !self.auto_replies_supported() {
            return Err(MailError::Unsupported("automatic replies"));
        }
        let args = json!({
            "accountId": self.client().session().account_id,
            "update": { SINGLETON: {
                "isEnabled": settings.enabled,
                "fromDate": utc(settings.from),
                "toDate": utc(settings.until),
                "subject": settings.subject,
                "textBody": settings.text,
                "htmlBody": settings.html,
            } },
        });
        let mut results = self
            .client()
            .call_using(&[CAP_VACATION], &[("VacationResponse/set", args)])
            .await?;
        let value = expect_ok(results.remove(0), "VacationResponse/set")?;
        match value
            .get("notUpdated")
            .and_then(|m| m.get(SINGLETON))
            .map(|e| e.get("type").and_then(Value::as_str).unwrap_or("unknown"))
        {
            None => Ok(()),
            Some("serverFail" | "serverUnavailable" | "rateLimit") => Err(MailError::Network(
                "the server could not make the change for now".into(),
            )),
            Some(kind) => Err(MailError::Rejected(kind.to_owned())),
        }
    }
}
