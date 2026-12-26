//! Why a file or a part of it cannot be shown.

use serde::Serialize;

/// Why a question has no answer, in the words the editors read (`kind`, `code`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Failure {
    pub kind: &'static str,
    /// The page chooses its text by this.
    pub code: String,
    /// The reason in English, for developers.
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub current_version: Option<String>,
}

impl Failure {
    pub fn new(kind: &'static str, code: &str, message: impl Into<String>) -> Failure {
        Failure {
            kind,
            code: code.into(),
            message: message.into(),
            current_version: None,
        }
    }

    pub fn invalid(code: &str, message: impl Into<String>) -> Failure {
        Failure::new("invalid", code, message)
    }

    pub fn failed(code: &str, message: impl Into<String>) -> Failure {
        Failure::new("failed", code, message)
    }

    /// As the page gets it.
    pub fn text(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }
}
