//! Automatic replies, rules and the problem report for the web bridge (card
//! p4-08). The logic is the core's (`queue`, `rules`, `report`); this module
//! maps the desktop commands' data shapes (`apps/desktop/src/commands.rs`)
//! so the Settings pages work unchanged. A change to a data shape is made in
//! both places, as noted in "P4: web sign-in, calendar and contacts, shared
//! search". See the architecture document, "P4: web parity: Settings,
//! automatic replies, rules and the problem report".

use nomailer_core::backend::mail::MailboxRole;
use nomailer_core::backend::vacation::AutoReplySettings;
use nomailer_core::model::{AccountId, MailboxId};
use nomailer_core::queue::{self, QueueError};
use nomailer_core::report::{self, ReportInput};
use nomailer_core::rules::{Condition, Disposition, Field, Rule};
use nomailer_core::shell::{Clock, Store};
use serde::{Deserialize, Serialize};

use crate::app::{App, queue_error, store_error};
use crate::shell::BrowserClock;

// ---- automatic replies --------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoRepliesDto {
    supported: bool,
    enabled: bool,
    /// Milliseconds since the Unix epoch.
    from: Option<i64>,
    until: Option<i64>,
    subject: String,
    message: String,
    has_html: bool,
    pending: bool,
    error: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AutoRepliesFields {
    enabled: bool,
    from: Option<i64>,
    until: Option<i64>,
    subject: String,
    message: String,
}

pub fn auto_replies(app: &App, account: AccountId) -> Result<AutoRepliesDto, String> {
    let view = queue::auto_replies(&app.store, account).map_err(|e| queue_error(&e))?;
    Ok(AutoRepliesDto {
        supported: view.supported,
        enabled: view.settings.enabled,
        from: view.settings.from,
        until: view.settings.until,
        subject: view.settings.subject.unwrap_or_default(),
        message: view.settings.text.unwrap_or_default(),
        has_html: view.settings.html.is_some(),
        pending: view.pending,
        error: view.error,
    })
}

pub fn save_auto_replies(
    app: &App,
    account: AccountId,
    fields: AutoRepliesFields,
) -> Result<(), QueueError> {
    queue::save_auto_replies(
        &app.store,
        &BrowserClock,
        account,
        AutoReplySettings {
            enabled: fields.enabled,
            from: fields.from,
            until: fields.until,
            subject: Some(fields.subject),
            text: Some(fields.message),
            html: None,
        },
    )
}

// ---- rules ----------------------------------------------------------------------

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConditionDto {
    /// `from`, `to`, `cc`, `subject` or `attachment`.
    kind: String,
    /// The text to look for; empty for `attachment`.
    text: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleDto {
    name: String,
    enabled: bool,
    conditions: Vec<ConditionDto>,
    mark_read: bool,
    flag: bool,
    /// `keep`, `move` or `delete`.
    action: String,
    /// The folder of a `move`; empty for the others.
    folder: String,
    stop: bool,
}

#[derive(Serialize, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuleRunDto {
    matched: u32,
    changed: u32,
    failed: u32,
}

fn rule_from_dto(dto: RuleDto, trash: Option<&str>) -> Result<Rule, String> {
    let condition = |c: ConditionDto| {
        let field = match c.kind.as_str() {
            "attachment" => return Ok(Condition::HasAttachment),
            "from" => Field::From,
            "to" => Field::To,
            "cc" => Field::Cc,
            "subject" => Field::Subject,
            _ => return Err("A rule has a condition NoMailer does not know.".to_owned()),
        };
        Ok(Condition::Contains {
            field,
            text: c.text.trim().to_owned(),
        })
    };
    let disposition = match dto.action.as_str() {
        "keep" => Disposition::Keep,
        "move" => Disposition::MoveTo(dto.folder),
        "delete" => Disposition::Delete(
            trash
                .ok_or("This account has no Trash folder to delete into.")?
                .to_owned(),
        ),
        _ => return Err("A rule has an action NoMailer does not know.".into()),
    };
    Ok(Rule {
        name: dto.name.trim().to_owned(),
        enabled: dto.enabled,
        conditions: dto
            .conditions
            .into_iter()
            .map(condition)
            .collect::<Result<_, _>>()?,
        mark_read: dto.mark_read,
        flag: dto.flag,
        disposition,
        stop: dto.stop,
    })
}

/// The account's folder paths and the path of its Trash folder.
fn folders(app: &App, account: AccountId) -> Result<(Vec<String>, Option<String>), String> {
    let paths = queue::rule_folders(&app.store, account).map_err(|e| store_error(&e))?;
    let trash = paths
        .iter()
        .find(|f| f.role == Some(MailboxRole::Trash))
        .map(|f| f.path.clone());
    Ok((paths.into_iter().map(|f| f.path).collect(), trash))
}

/// The account's rules as the Rules dialog shows them (D72); the JSON is
/// the core's, shared with the desktop shell.
pub fn rules(app: &App, account: AccountId) -> Result<serde_json::Value, String> {
    let view = queue::rules(&app.store, account).map_err(|e| queue_error(&e))?;
    let (folders, _) = folders(app, account)?;
    Ok(nomailer_core::rules::json::view_json(&view, &folders))
}

/// Saves the rules the dialog edited; answers `{ conflict }`, null when the
/// save was queued.
pub fn save_rules(
    app: &App,
    account: AccountId,
    base: &str,
    expected: Option<&str>,
    edit: &serde_json::Value,
    replace_reserved: bool,
) -> Result<serde_json::Value, String> {
    let (_, trash) = folders(app, account)?;
    let edit = nomailer_core::rules::json::edit_from_json(edit, trash.as_deref())?;
    let outcome = queue::save_rules(
        &app.store,
        &BrowserClock,
        account,
        base,
        expected,
        &edit,
        replace_reserved,
    )
    .map_err(|e| queue_error(&e))?;
    Ok(match outcome {
        queue::SaveOutcome::Queued => serde_json::json!({ "conflict": null }),
        queue::SaveOutcome::Changed(c) => {
            serde_json::json!({ "conflict": nomailer_core::rules::json::conflict_json(&c) })
        }
    })
}

/// Turns the page's rule into the core's, checking the folder and finding Trash.
fn rule_for_run(app: &App, mailbox: MailboxId, dto: RuleDto) -> Result<Rule, String> {
    let account = app
        .store
        .mailbox(mailbox)
        .map_err(|e| store_error(&e))?
        .ok_or("That folder no longer exists.")?
        .account;
    let (paths, trash) = folders(app, account)?;
    if dto.action == "move" && !paths.contains(&dto.folder) {
        return Err("The folder the rule moves to does not exist on this account.".into());
    }
    rule_from_dto(dto, trash.as_deref())
}

/// How many stored messages of a folder a rule matches. Reads the store only.
pub fn count_rule_matches(
    app: &App,
    mailbox: MailboxId,
    rule: RuleDto,
) -> Result<RuleRunDto, String> {
    let rule = rule_for_run(app, mailbox, rule)?;
    let found = queue::rule_matches(&app.store, mailbox, &rule).map_err(|e| queue_error(&e))?;
    Ok(RuleRunDto {
        matched: u32::try_from(found.len()).unwrap_or(u32::MAX),
        changed: 0,
        failed: 0,
    })
}

/// Runs a rule on the stored messages of a folder; every change goes
/// through the operation queue. The caller starts the runner.
pub fn run_rule_now(app: &App, mailbox: MailboxId, rule: RuleDto) -> Result<RuleRunDto, String> {
    let rule = rule_for_run(app, mailbox, rule)?;
    let run =
        queue::run_rule(&app.store, &BrowserClock, mailbox, &rule).map_err(|e| queue_error(&e))?;
    Ok(RuleRunDto {
        matched: run.matched,
        changed: run.changed,
        failed: run.failed,
    })
}

// ---- problem report -------------------------------------------------------------

/// The redactor of the log, taught every stored account.
fn redactor(app: &App) -> Result<nomailer_core::redact::Redactor, String> {
    let accounts = app.store.accounts().map_err(|e| store_error(&e))?;
    let mut redactor = app.log.redactor();
    report::learn_accounts(&mut redactor, &accounts);
    Ok(redactor)
}

/// The report as it would be saved, for the user to read first.
pub fn problem_report(app: &App) -> Result<String, String> {
    let accounts = app.store.accounts().map_err(|e| store_error(&e))?;
    let input = ReportInput {
        generated_at: BrowserClock.now_unix_millis(),
        app_version: format!("{} (web)", env!("CARGO_PKG_VERSION")),
        core_version: nomailer_core::version().to_owned(),
        // The browser's name and system would help, but its user agent is
        // a fingerprint; the report says only that it ran in a browser.
        os: "browser".to_owned(),
        arch: "wasm32".to_owned(),
        accounts: report::account_summaries(&app.store, &accounts),
        log_lines: app.log.recent_lines(),
    };
    Ok(report::render(&input, &redactor(app)?))
}

/// The text the user saw, redacted once more, so a changed text cannot carry
/// a forbidden string into the file the page saves.
pub fn final_report(app: &App, text: &str) -> Result<String, String> {
    Ok(redactor(app)?.redact(text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::pim::testutil::{account, message};
    use nomailer_core::backend::mail::{RemoteMailbox, RemoteMailboxId};
    use nomailer_core::model::{OperationKind, RulesScript};
    use nomailer_core::shell::log::{Level, Log};

    fn rule(action: &str, folder: &str) -> RuleDto {
        RuleDto {
            name: " Invitations ".into(),
            enabled: true,
            conditions: vec![ConditionDto {
                kind: "subject".into(),
                text: " invitation ".into(),
            }],
            mark_read: true,
            flag: true,
            action: action.into(),
            folder: folder.into(),
            stop: false,
        }
    }

    /// Inbox and Trash, and a folder "Projects".
    fn folders_of(app: &App, account: AccountId) {
        let mailbox = |id: &str, name: &str, role| RemoteMailbox {
            access: None,
            id: RemoteMailboxId(id.into()),
            name: name.into(),
            parent: None,
            role,
            can_hold_emails: true,
            total_emails: Some(0),
            unread_emails: Some(0),
        };
        let mut list = app.store.mailboxes(account).unwrap();
        let mut remote: Vec<RemoteMailbox> = list
            .drain(..)
            .map(|m| mailbox(&m.remote_id.0, &m.name, m.role))
            .collect();
        remote.push(mailbox("t", "Trash", Some(MailboxRole::Trash)));
        remote.push(mailbox("p", "Projects", None));
        app.store.replace_mailboxes(account, &remote).unwrap();
    }

    #[test]
    fn automatic_replies_are_stored_and_queued() {
        let (app, account) = account();
        app.store.set_auto_replies_support(account, true).unwrap();
        save_auto_replies(
            &app,
            account,
            AutoRepliesFields {
                enabled: true,
                from: None,
                until: Some(1_900_000_000_000),
                subject: "Away".into(),
                message: "Back on Monday.".into(),
            },
        )
        .unwrap();
        let view = auto_replies(&app, account).unwrap();
        assert!(view.supported && view.enabled && view.pending);
        assert_eq!(view.subject, "Away");
        assert_eq!(view.message, "Back on Monday.");
        let ops = app.store.operations(account).unwrap();
        assert_eq!(ops.len(), 1);
        assert!(matches!(ops[0].kind, OperationKind::SetAutoReplies(_)));
    }

    #[test]
    fn rules_are_checked_against_the_folders_and_queued() {
        let (app, account) = account();
        message(&app, account, b"Subject: x\r\n\r\nx");
        folders_of(&app, account);
        app.store
            .replace_rules(
                account,
                true,
                &["fileinto".to_owned(), "imap4flags".to_owned()],
                "/",
                &RulesScript::None,
            )
            .unwrap();
        let edit = |rules: &[serde_json::Value]| serde_json::json!({ "rows": rules.iter().map(|r| serde_json::json!({ "block": null, "enabled": true, "rule": r })).collect::<Vec<_>>() });
        let rule_json =
            |action: &str, folder: &str| serde_json::to_value(rule(action, folder)).unwrap();
        let err = save_rules(
            &app,
            account,
            "",
            None,
            &edit(&[rule_json("move", "Nowhere")]),
            false,
        )
        .unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
        let answer = save_rules(
            &app,
            account,
            "",
            None,
            &edit(&[rule_json("move", "Projects"), rule_json("delete", "")]),
            false,
        )
        .unwrap();
        assert!(answer["conflict"].is_null());
        let view = rules(&app, account).unwrap();
        assert!(view["supported"] == true && view["pending"] == true);
        let rows = view["rows"].as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["name"], "Invitations");
        assert_eq!(rows[0]["rule"]["conditions"][0]["text"], "invitation");
        assert_eq!(rows[1]["rule"]["action"], "delete");
        assert!(
            view["folders"]
                .as_array()
                .unwrap()
                .contains(&serde_json::json!("Projects"))
        );
        // A dialog opened before that save is answered with the conflict.
        let stale = save_rules(&app, account, "", None, &edit(&[]), false).unwrap();
        assert!(
            stale["conflict"]["rows"]
                .as_array()
                .is_some_and(|r| r.len() == 2)
        );
        assert!(matches!(
            app.store.operations(account).unwrap()[0].kind,
            OperationKind::SetRules { .. }
        ));
    }

    #[test]
    fn run_now_counts_and_moves_stored_mail_through_the_queue() {
        let (app, account) = account();
        // The test message's subject is "Invitation".
        message(&app, account, b"Subject: Invitation\r\n\r\nx");
        folders_of(&app, account);
        let inbox = app
            .store
            .mailboxes(account)
            .unwrap()
            .into_iter()
            .find(|m| m.role == Some(MailboxRole::Inbox))
            .unwrap()
            .id;
        let count = count_rule_matches(&app, inbox, rule("move", "Projects")).unwrap();
        assert_eq!((count.matched, count.changed), (1, 0));
        assert!(app.store.operations(account).unwrap().is_empty());
        let run = run_rule_now(&app, inbox, rule("move", "Projects")).unwrap();
        assert_eq!(
            run,
            RuleRunDto {
                matched: 1,
                changed: 1,
                failed: 0
            }
        );
        assert!(!app.store.operations(account).unwrap().is_empty());
        assert_eq!(
            app.store
                .emails_in_mailbox(inbox, nomailer_core::model::ListSort::default(), 0, 10)
                .unwrap()
                .len(),
            0
        );
        let err = run_rule_now(&app, inbox, rule("move", "Nowhere")).unwrap_err();
        assert!(err.contains("does not exist"), "{err}");
    }

    #[test]
    fn the_problem_report_holds_no_identifying_text() {
        let (app, account) = account();
        let stored = app.store.account(account).unwrap().unwrap();
        app.log.learn_account(&stored);
        app.log.log(
            Level::Error,
            "sync",
            "could not reach example.test for me@example.test",
        );
        let text = problem_report(&app).unwrap();
        for part in [
            "== Application ==",
            "(web)",
            "System: browser wasm32",
            "first sync not yet done",
            "ERROR sync could not reach",
        ] {
            assert!(text.contains(part), "missing {part}\n{text}");
        }
        assert!(!text.contains("example"), "{text}");
        // A text changed by hand is redacted again before it is saved.
        let saved = final_report(&app, &format!("{text}\nme@example.test token=abc")).unwrap();
        assert!(
            !saved.contains("example") && !saved.contains("abc"),
            "{saved}"
        );
    }
}
