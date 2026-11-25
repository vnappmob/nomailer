//! Diagnostic log supplied by the shell.

/// How serious a log line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Level {
    Error,
    Warn,
    Info,
}

impl Level {
    /// The word written in front of a line.
    #[must_use]
    pub fn label(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
        }
    }
}

/// Where the core writes diagnostic lines.
///
/// `target` names the area (`sync`, `queue`, `push`), `message` is a short
/// sentence. Callers never put message content, subjects, addresses, host
/// names or credentials in either; an implementation must still run every
/// line through [`crate::redact::Redactor`] before it keeps the line, since
/// library errors can carry such text.
pub trait Log {
    fn log(&self, level: Level, target: &str, message: &str);
}

/// A log that keeps nothing, for tests and shells without a log.
pub struct NoLog;

impl Log for NoLog {
    fn log(&self, _level: Level, _target: &str, _message: &str) {}
}
