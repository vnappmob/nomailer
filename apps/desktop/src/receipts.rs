//! Read and delivery receipts (card p4-14): the commands behind the
//! reading pane's read-receipt bar, the report summary of a received report
//! and the composer's delivery-receipt option. Each is listed in `build.rs`
//! and granted in `capabilities/`. They read the local store; answering a
//! request goes through the operation queue (invariant 2).

use std::sync::Arc;

use nomailer_core::model::{AccountId, EmailId};
use nomailer_core::queue;
use nomailer_core::receipts::{self, Decision, ReceiptPolicy, ReportKind, ReportStatus};
use nomailer_core::shell::Store;
use serde::Serialize;
use tauri::State;

use crate::mail::{App, queue_error, store_error};
use crate::platform::{OsRandom, SystemClock};

type AppState<'a> = State<'a, Arc<App>>;

/// The user's choice in Settings, Mail, "Read receipts", as the UI sends it.
pub fn policy_of(name: &str, outside_domain: bool) -> Result<ReceiptPolicy, String> {
    match name {
        "ask" => Ok(ReceiptPolicy::Ask),
        "never" => Ok(ReceiptPolicy::Never),
        "always" => Ok(ReceiptPolicy::Always { outside_domain }),
        other => Err(format!("unknown read receipt policy {other:?}")),
    }
}

/// The account's own addresses: its identities and its user name.
fn own_addresses(app: &App, account: AccountId) -> Result<Vec<String>, String> {
    let mut list: Vec<String> = app
        .store
        .identities(account)
        .map_err(|e| store_error(&e))?
        .into_iter()
        .map(|i| i.email)
        .collect();
    if let Some(a) = app.store.account(account).map_err(|e| store_error(&e))? {
        list.push(a.username);
    }
    Ok(list)
}

/// What the reading pane does about a message's read-receipt request under
/// `policy`: `none` (no request, or it was answered), `ask` (show the bar),
/// `sent` (sent without asking) or `ignored` (marked answered without
/// sending). Called after the message was opened, so its body is stored.
/// What became of a read-receipt request when the message was opened; for
/// `ask`, also where the receipt would go and whether that is not the
/// sender, for the bar.
#[derive(Debug, Serialize, PartialEq, Eq)]
pub struct ReceiptStateDto {
    pub state: &'static str,
    pub to: Vec<String>,
    pub elsewhere: bool,
}

impl ReceiptStateDto {
    fn plain(state: &'static str) -> Self {
        Self {
            state,
            to: Vec::new(),
            elsewhere: false,
        }
    }
}

pub fn receipt_state_of(
    app: &App,
    email: EmailId,
    policy: ReceiptPolicy,
) -> Result<ReceiptStateDto, String> {
    let none = || Ok(ReceiptStateDto::plain("none"));
    let Some(raw) = app.store.raw_body(email).map_err(|e| store_error(&e))? else {
        return none();
    };
    let Some(item) = app.store.email(email).map_err(|e| store_error(&e))? else {
        return none();
    };
    let Some(mut request) = receipts::request_of(&raw, &item.keywords) else {
        return none();
    };
    let Some(locator) = app
        .store
        .email_locator(email)
        .map_err(|e| store_error(&e))?
    else {
        return none();
    };
    // Mail in Junk or Deleted Items is never answered without asking.
    let held = app
        .store
        .email_mailboxes(email)
        .map_err(|e| store_error(&e))?;
    let mailboxes = app
        .store
        .mailboxes(locator.account)
        .map_err(|e| store_error(&e))?;
    request.unsolicited |= receipts::in_junk_or_trash(&held, &mailboxes);
    let addresses = own_addresses(app, locator.account)?;
    let (send, answer) = match receipts::decide(policy, &request, &addresses) {
        Decision::Ask => {
            return Ok(ReceiptStateDto {
                state: "ask",
                to: request.notify_addresses(),
                elsewhere: request.goes_elsewhere(),
            });
        }
        Decision::Send => (true, "sent"),
        Decision::Ignore => (false, "ignored"),
    };
    queue::answer_receipt(&app.store, &OsRandom, &SystemClock, email, send, true)
        .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(ReceiptStateDto::plain(answer))
}

#[tauri::command]
pub fn receipt_state(
    app: AppState<'_>,
    email_id: i64,
    policy: String,
    outside_domain: bool,
) -> Result<ReceiptStateDto, String> {
    receipt_state_of(&app, EmailId(email_id), policy_of(&policy, outside_domain)?)
}

/// The read-receipt bar's Send receipt (`send`) or Don't send.
#[tauri::command]
pub fn answer_receipt(app: AppState<'_>, email_id: i64, send: bool) -> Result<(), String> {
    queue::answer_receipt(
        &app.store,
        &OsRandom,
        &SystemClock,
        EmailId(email_id),
        send,
        false,
    )
    .map_err(|e| queue_error(&e))?;
    app.wake_queue();
    Ok(())
}

/// One line of a report summary.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct ReportLineDto {
    /// `delivered`, `failed`, `delayed`, `relayed`, `read`, `deleted` or
    /// `processed`.
    status: &'static str,
    /// The line in English, without the time of a read receipt.
    text: String,
    /// For a read receipt, the report's date in seconds since the epoch.
    at: Option<i64>,
}

/// What a received delivery or read report says.
#[derive(Serialize, Debug, PartialEq, Eq)]
pub struct ReportSummaryDto {
    /// `delivery` or `read`.
    kind: &'static str,
    lines: Vec<ReportLineDto>,
}

pub fn summary_dto(summary: receipts::ReportSummary) -> ReportSummaryDto {
    ReportSummaryDto {
        kind: match summary.kind {
            ReportKind::Delivery => "delivery",
            ReportKind::Read => "read",
        },
        lines: summary
            .lines
            .into_iter()
            .map(|l| ReportLineDto {
                status: match l.status {
                    ReportStatus::Delivered => "delivered",
                    ReportStatus::Failed(_) => "failed",
                    ReportStatus::Delayed => "delayed",
                    ReportStatus::Relayed | ReportStatus::Expanded => "relayed",
                    ReportStatus::Read => "read",
                    ReportStatus::Deleted => "deleted",
                    ReportStatus::Processed => "processed",
                },
                text: l.text(),
                at: l.at,
            })
            .collect(),
    }
}

/// The summary of a received report, or `None` for any other message or
/// one whose body is not stored yet.
#[tauri::command]
pub fn report_summary(
    app: AppState<'_>,
    email_id: i64,
) -> Result<Option<ReportSummaryDto>, String> {
    let raw = app
        .store
        .raw_body(EmailId(email_id))
        .map_err(|e| store_error(&e))?;
    Ok(raw
        .as_deref()
        .and_then(receipts::report_summary)
        .map(summary_dto))
}

/// Whether the account's server returns delivery receipts, as the last sync
/// found; `false` before it is known.
#[tauri::command]
pub fn delivery_receipts(app: AppState<'_>, account_id: i64) -> bool {
    app.settings
        .get()
        .delivery_receipts
        .get(&account_id.to_string())
        .copied()
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn policies_are_read_by_name() {
        assert_eq!(policy_of("ask", true).unwrap(), ReceiptPolicy::Ask);
        assert_eq!(policy_of("never", false).unwrap(), ReceiptPolicy::Never);
        assert_eq!(
            policy_of("always", true).unwrap(),
            ReceiptPolicy::Always {
                outside_domain: true
            }
        );
        assert!(policy_of("sometimes", false).is_err());
    }

    #[test]
    fn a_summary_names_each_status() {
        let summary = receipts::ReportSummary {
            kind: ReportKind::Delivery,
            lines: vec![
                receipts::ReportLine {
                    status: ReportStatus::Failed("5.1.1".into()),
                    recipient: "avery@example.test".into(),
                    at: None,
                },
                receipts::ReportLine {
                    status: ReportStatus::Delivered,
                    recipient: "blake@example.test".into(),
                    at: None,
                },
            ],
        };
        let dto = summary_dto(summary);
        assert_eq!(dto.kind, "delivery");
        assert_eq!(dto.lines[0].status, "failed");
        assert_eq!(
            dto.lines[0].text,
            "Delivery to avery@example.test failed (5.1.1)"
        );
        assert_eq!(dto.lines[1].status, "delivered");
    }
}
