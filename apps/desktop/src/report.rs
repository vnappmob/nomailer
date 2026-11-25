//! The problem report: a plain-text file the user can attach to an email.
//!
//! The text is built by the core (`nomailer_core::report`); this module
//! supplies the desktop's log lines, versions and system (see "P2: logs and
//! problem reports").

use nomailer_core::redact::Redactor;
use nomailer_core::report::{self, LOG_LINES, ReportInput};
use nomailer_core::shell::{Clock, Store};

use crate::logging;
use crate::mail::App;
use crate::platform::SystemClock;

/// Reads the store and the log and renders the report.
pub fn build(app: &App) -> Result<String, String> {
    let accounts = app
        .store
        .accounts()
        .map_err(|e| crate::mail::store_error(&e))?;
    let (log_lines, mut redactor) = match logging::get() {
        Some(l) => (l.recent_lines(LOG_LINES), l.redactor()),
        None => (Vec::new(), Redactor::new()),
    };
    report::learn_accounts(&mut redactor, &accounts);
    let input = ReportInput {
        generated_at: SystemClock.now_unix_millis(),
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        core_version: nomailer_core::version().to_owned(),
        os: std::env::consts::OS.to_owned(),
        arch: std::env::consts::ARCH.to_owned(),
        accounts: report::account_summaries(&app.store, &accounts),
        log_lines,
    };
    Ok(report::render(&input, &redactor))
}
