//! Rules as Sieve on the server: what the dialog shows, saving through the
//! queue, and the sync (cards p2-03, p5-08, p5-09; D71, D72).
//!
//! See the architecture document, "P2: rules as Sieve" and "Rules kept in
//! step with webmail". The script edited is the account's active one,
//! whatever its name; a save is written only if the server still holds the
//! text it was made on.

use std::collections::HashMap;

use crate::backend::mail::{
    ArrivalMark, Keyword, MailBackend, MailError, MailboxRole, RemoteEmailId,
};
use crate::backend::sieve::{SieveScriptInfo, SieveScripts};
use crate::model::{
    AccountId, ArrivalState, Mailbox, MailboxId, Operation, OperationKind, OperationState,
    RulesSave, RulesScript, RulesState,
};
use crate::queue::{QueueError, describe};
use crate::rules::local::LOCAL_EXTENSIONS;
use crate::rules::local::{DownloadRules, Headers};
use crate::rules::rebase::{self, ChangeSummary};
use crate::rules::script::{self, Loaded, RuleParts, RulesEdit, Script};
use crate::rules::webmail::{self, WebmailFilter};
use crate::rules::{self, Disposition, Rule};
use crate::shell::persistence::StoreError;
use crate::shell::{Clock, Store};
use crate::sync::SyncReport;

/// The script nomailer creates when no script is active.
pub const RULES_SCRIPT: &str = "nomailer-rules";

/// Why a save was not written: the server's script changed (D72).
pub const RULES_CHANGED: &str = "Rules changed in webmail. The list has been reloaded.";

/// One row of the Rules dialog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleRow {
    /// The block of the shown script this row is.
    pub block: usize,
    pub name: String,
    pub enabled: bool,
    /// The rule, when the editor can change it.
    pub rule: Option<Rule>,
    pub summary: String,
    /// Why it is read-only.
    pub reason: Option<String>,
    pub can_toggle: bool,
    /// Its text is not what nomailer writes: another program wrote it.
    pub webmail: bool,
    /// The server changed or added it while the user was editing.
    pub changed: bool,
    /// For a read-only rule, what its view shows (card ux-68).
    pub parts: Option<RuleParts>,
}

/// "Apply my changes again" (D72): the server's new script with the
/// user's changes on top, not saved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesConflict {
    pub base: String,
    pub expected: Option<String>,
    pub rows: Vec<RuleRow>,
    pub blocked: Vec<String>,
    pub mine: ChangeSummary,
}

/// What the Rules dialog shows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RulesView {
    pub supported: bool,
    /// The name of the script edited, if there is one.
    pub script: Option<String>,
    /// The text the rows index into; sent back with a save.
    pub base: String,
    /// What the server is expected to hold; sent back with a save.
    pub expected: Option<String>,
    pub rows: Vec<RuleRow>,
    pub blocked: Vec<String>,
    /// The server's automatic-reply script is active: its name and text.
    pub reserved: Option<(String, String)>,
    /// The script cannot be read: its name and text, shown read-only.
    pub unreadable: Option<(String, String)>,
    /// A save is queued or being sent.
    pub pending: bool,
    /// Why the last save was refused, unless the script changed.
    pub error: Option<String>,
    /// The last save was refused because the script changed.
    pub conflict: Option<RulesConflict>,
    /// The rules run on this computer and are not synced (card p6-02,
    /// D73).
    pub local: bool,
    /// For local rules: the server's filters that take mail out of the
    /// Inbox, which a POP3 account never downloads; empty when they could
    /// not be read.
    pub webmail_filters: Vec<WebmailFilter>,
    /// Local rules that apply on arrival, through the queue (card p5-14,
    /// D82), rather than while mail is downloaded.
    pub arrival: bool,
    /// Rules kept on this computer that no longer run, because the
    /// account's server now keeps rules (D82); shown read-only.
    pub kept: Vec<RuleRow>,
}

/// The result of [`save_rules`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SaveOutcome {
    Queued,
    /// The script changed since the dialog read it; nothing was queued.
    Changed(Box<RulesConflict>),
}

fn rules_operation<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Option<Operation>, StoreError> {
    Ok(store
        .operations(account)?
        .into_iter()
        .rev()
        .find(|o| matches!(o.kind, OperationKind::SetRules { .. })))
}

fn save_of(op: &Operation) -> Option<&RulesSave> {
    match &op.kind {
        OperationKind::SetRules { save } => Some(save),
        _ => None,
    }
}

/// The script the dialog edits, as the store holds it: its name, text (if
/// it exists), whether it is active, and the reserved script.
struct Target {
    name: String,
    text: Option<String>,
    active: bool,
    reserved: Option<(String, String)>,
}

fn target(script: &RulesScript) -> Target {
    match script {
        // Local rules are not a server script; see `local_view`.
        RulesScript::None | RulesScript::Local { .. } => Target {
            name: RULES_SCRIPT.into(),
            text: None,
            active: false,
            reserved: None,
        },
        RulesScript::Script { name, text, active } => Target {
            name: name.clone(),
            text: Some(text.clone()),
            active: *active,
            reserved: None,
        },
        RulesScript::Reserved { name, text, ours } => Target {
            name: RULES_SCRIPT.into(),
            text: ours.clone(),
            active: false,
            reserved: Some((name.clone(), text.clone())),
        },
    }
}

/// What the server is expected to hold for the edited script: what a
/// waiting save expected, what a save being sent writes, else the stored
/// text.
fn expectation(op: Option<&Operation>, stored: Option<&String>) -> Option<String> {
    match op.and_then(|o| save_of(o).map(|s| (o.state, s))) {
        Some((OperationState::Pending, save)) => save.expected.clone(),
        Some((OperationState::InFlight, save)) => Some(save.text.clone()),
        _ => stored.cloned(),
    }
}

/// The path of the account's Trash, which a rule's Delete files into.
fn trash_path<S: Store>(store: &S, account: AccountId) -> Result<Option<String>, StoreError> {
    Ok(rule_folders(store, account)?
        .into_iter()
        .find(|f| f.role == Some(MailboxRole::Trash))
        .map(|f| f.path))
}

fn rows(script: &Script, trash: Option<&str>, changed: &[usize]) -> Vec<RuleRow> {
    script
        .rules()
        .map(|(i, r)| {
            let rule = r.rule.clone().map(|mut rule| {
                if let Disposition::MoveTo(f) = &rule.disposition
                    && Some(f.as_str()) == trash
                {
                    rule.disposition = Disposition::Delete(f.clone());
                }
                rule
            });
            let parts = r.parts.as_deref().cloned().map(|mut p| {
                if let Disposition::MoveTo(f) = &p.rule.disposition
                    && Some(f.as_str()) == trash
                {
                    p.rule.disposition = Disposition::Delete(f.clone());
                }
                p
            });
            RuleRow {
                block: i,
                name: r.name.clone().unwrap_or_else(|| "Unnamed rule".into()),
                enabled: r.enabled,
                rule,
                summary: r.summary.clone(),
                reason: r.reason.clone(),
                can_toggle: r.toggled.is_some(),
                webmail: r.rule.is_none() || r.foreign_text,
                changed: changed.contains(&i),
                parts,
            }
        })
        .collect()
}

fn blocked_of(script: &Script) -> Vec<String> {
    script.blocked().map(|b| b.addresses).unwrap_or_default()
}

fn invalid(e: impl std::fmt::Display) -> QueueError {
    QueueError::Invalid(e.to_string())
}

fn unreadable_text() -> QueueError {
    QueueError::Invalid(
        "NoMailer cannot read the rules script on the server, so it cannot change it. Change the rules in webmail."
            .into(),
    )
}

/// The conflict view for `edit`, made on `base` while the server was
/// expected to hold `expected`, applied to `current`.
fn conflict(
    base: &str,
    expected: Option<&str>,
    edit: &RulesEdit,
    current: &Loaded,
    now_expected: Option<String>,
    trash: Option<&str>,
) -> Result<RulesConflict, QueueError> {
    let base = Script::parse(base).map_err(|_| unreadable_text())?;
    let expected = expected.and_then(|t| script::load(t).ok());
    let merged = rebase::rebase(
        &base,
        edit,
        expected.as_ref().map(|l| &l.script),
        &current.script,
    )
    .map_err(invalid)?;
    let script = Script::parse(&merged.text).map_err(|_| unreadable_text())?;
    Ok(RulesConflict {
        rows: rows(&script, trash, &merged.changed),
        blocked: blocked_of(&script),
        base: merged.text,
        expected: now_expected,
        mine: merged.mine,
    })
}

/// The account's rules from the store. Accounts the store has not looked at
/// yet are reported as unsupported, so the UI shows nothing until a sync
/// has asked the server.
///
/// # Errors
///
/// Fails if the store fails.
pub fn rules<S: Store>(store: &S, account: AccountId) -> Result<RulesView, QueueError> {
    let state = store.rules(account)?;
    if let Some(RulesState {
        script: RulesScript::Local { server, arrival },
        ..
    }) = &state
    {
        return local_view(store, account, server.as_ref(), *arrival);
    }
    let op = rules_operation(store, account)?;
    let supported = state.as_ref().is_some_and(|s| s.supported);
    let target = target(&state.map(|s| s.script).unwrap_or_default());
    let trash = trash_path(store, account)?;
    let expected = expectation(op.as_ref(), target.text.as_ref());
    let failed = op.as_ref().filter(|o| o.state == OperationState::Failed);
    let mut view = RulesView {
        supported,
        script: target.text.as_ref().map(|_| target.name.clone()),
        base: String::new(),
        expected: expected.clone(),
        rows: Vec::new(),
        blocked: Vec::new(),
        reserved: target.reserved.clone(),
        unreadable: None,
        pending: op
            .as_ref()
            .is_some_and(|o| o.state != OperationState::Failed),
        error: failed.map(|o| {
            o.last_error
                .clone()
                .unwrap_or_else(|| "The server refused the change.".into())
        }),
        conflict: None,
        local: false,
        webmail_filters: Vec::new(),
        arrival: false,
        kept: kept_rows(store, account, trash.as_deref())?,
    };
    let text = target.text.clone().unwrap_or_default();
    let Ok(loaded) = script::load(&text) else {
        view.unreadable = Some((target.name, text));
        return Ok(view);
    };
    view.rows = rows(&loaded.script, trash.as_deref(), &[]);
    view.blocked = blocked_of(&loaded.script);
    view.base.clone_from(&loaded.base);
    if let Some(op) = failed
        && op.last_error.as_deref() == Some(RULES_CHANGED)
        && let Some(save) = save_of(op)
    {
        match conflict(
            &save.base,
            save.expected.as_deref(),
            &save.edit,
            &loaded,
            expected,
            trash.as_deref(),
        ) {
            Ok(c) => {
                view.conflict = Some(c);
                view.error = None;
            }
            Err(e) => view.error = Some(e.to_string()),
        }
    }
    Ok(view)
}

/// The view of rules that run on this computer (card p6-02, D73): the
/// stored text, with the server's filters that move mail out of the Inbox.
fn local_view<S: Store>(
    store: &S,
    account: AccountId,
    server: Option<&(String, String)>,
    arrival: bool,
) -> Result<RulesView, QueueError> {
    let text = store.local_rules(account)?;
    let trash = trash_path(store, account)?;
    let mut view = RulesView {
        supported: true,
        script: None,
        base: String::new(),
        expected: text.clone(),
        rows: Vec::new(),
        blocked: Vec::new(),
        reserved: None,
        unreadable: None,
        pending: false,
        error: None,
        conflict: None,
        local: true,
        webmail_filters: server
            .map(|(_, t)| webmail::leaving_inbox(t))
            .unwrap_or_default(),
        arrival,
        kept: Vec::new(),
    };
    let text = text.unwrap_or_default();
    let Ok(loaded) = script::load(&text) else {
        // Only nomailer writes this text; keep it visible rather than lose it.
        view.unreadable = Some(("On this computer".into(), text));
        return Ok(view);
    };
    view.rows = rows(&loaded.script, trash.as_deref(), &[]);
    view.blocked = blocked_of(&loaded.script);
    view.base = loaded.base;
    Ok(view)
}

/// The rules kept on this computer while the account's rules are the
/// server's (D73, D82): read-only rows of the stored local text.
fn kept_rows<S: Store>(
    store: &S,
    account: AccountId,
    trash: Option<&str>,
) -> Result<Vec<RuleRow>, QueueError> {
    let Some(text) = store.local_rules(account)? else {
        return Ok(Vec::new());
    };
    let Ok(loaded) = script::load(&text) else {
        return Ok(Vec::new());
    };
    Ok(rows(&loaded.script, trash, &[]))
}

/// Deletes the rules kept on this computer (D82, "Delete these rules").
///
/// # Errors
///
/// Fails if the account's rules run on this computer (they are not kept
/// then, they are in use), the account is gone or the store fails.
pub fn delete_local_rules<S: Store>(store: &S, account: AccountId) -> Result<(), QueueError> {
    if store
        .rules(account)?
        .is_some_and(|s| matches!(s.script, RulesScript::Local { .. }))
    {
        return Err(QueueError::Invalid(
            "These rules are in use on this computer; delete them in Edit rules.".into(),
        ));
    }
    if store.local_rules(account)?.is_none() {
        return Ok(());
    }
    if store.set_local_rules(account, "")? {
        Ok(())
    } else {
        Err(QueueError::NotFound)
    }
}

/// Refuses a rule from the editor whose folder is not one of the account's
/// (rules the user did not change keep theirs).
fn check_folders<S: Store>(
    store: &S,
    account: AccountId,
    on: &Script,
    edit: &RulesEdit,
) -> Result<(), QueueError> {
    let folders = rule_folders(store, account)?;
    for row in &edit.rows {
        if let script::Row::Rule { block, rule } = row
            && let Disposition::MoveTo(f) = &rule.disposition
            && !folders.iter().any(|p| p.path == *f)
        {
            let unchanged = block
                .and_then(|b| on.rule(b))
                .and_then(|r| r.rule.as_ref())
                .is_some_and(|o| script::same_rule(o, rule));
            if !unchanged {
                return Err(QueueError::Invalid(format!(
                    "The folder of the rule \"{}\" does not exist on this account.",
                    rule.name
                )));
            }
        }
    }
    Ok(())
}

/// Saves local rules: the text is built on `base` as for a server script
/// and stored at once. Nothing is queued: no server holds these rules. The
/// last save wins.
fn save_local<S: Store>(
    store: &S,
    account: AccountId,
    base: &str,
    edit: &RulesEdit,
) -> Result<SaveOutcome, QueueError> {
    let on = Script::parse(base).map_err(|_| unreadable_text())?;
    check_folders(store, account, &on, edit)?;
    let extensions: Vec<String> = LOCAL_EXTENSIONS.iter().map(|e| (*e).to_owned()).collect();
    let text = on.apply(edit, Some(&extensions)).map_err(invalid)?;
    if store.set_local_rules(account, &text)? {
        Ok(SaveOutcome::Queued)
    } else {
        Err(QueueError::NotFound)
    }
}

/// Saves the rules the dialog edited: `edit` was made on `base` while the
/// server was expected to hold `expected` (both from [`rules`] or a
/// conflict). The new text is stored and queued; the UI can close the
/// dialog at once. If the script changed since, nothing is queued and the
/// answer says how applying the edit again would look.
///
/// `replace_reserved` is the user's agreement to replace the server's
/// active automatic-reply script.
///
/// # Errors
///
/// Fails if the account does not offer rules, the script cannot be read, a
/// row or rule is not usable or needs an extension the server lacks, the
/// reserved script is active and replacing it was not agreed, the account
/// is gone, or the store fails.
pub fn save_rules<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    base: &str,
    expected: Option<&str>,
    edit: &RulesEdit,
    replace_reserved: bool,
) -> Result<SaveOutcome, QueueError> {
    let Some(state) = store.rules(account)?.filter(|s| s.supported) else {
        return Err(QueueError::Invalid(
            "this account does not offer rules".into(),
        ));
    };
    if matches!(state.script, RulesScript::Local { .. }) {
        return save_local(store, account, base, edit);
    }
    let target = target(&state.script);
    if target.reserved.is_some() && !replace_reserved {
        return Err(QueueError::Invalid(
            "the server's automatic-reply script is active; agree to replace it first".into(),
        ));
    }
    let op = rules_operation(store, account)?;
    let now_expected = expectation(op.as_ref(), target.text.as_ref());
    let current =
        script::load(target.text.as_deref().unwrap_or_default()).map_err(|_| unreadable_text())?;
    // A save waiting to be sent changed the stored script: the dialog must
    // have been opened on it. Otherwise only the server matters; a dialog
    // that applied a refused save again holds a base the store never had.
    let waiting = op
        .as_ref()
        .is_some_and(|o| o.state != OperationState::Failed);
    if expected != now_expected.as_deref() || (waiting && base != current.base) {
        let trash = trash_path(store, account)?;
        let c = conflict(
            base,
            expected,
            edit,
            &current,
            now_expected,
            trash.as_deref(),
        )?;
        return Ok(SaveOutcome::Changed(Box::new(c)));
    }
    let parsed;
    let on = if base == current.base {
        &current.script
    } else {
        parsed = Script::parse(base).map_err(|_| unreadable_text())?;
        &parsed
    };
    check_folders(store, account, on, edit)?;
    let text = on.apply(edit, Some(&state.extensions)).map_err(invalid)?;
    // The store shows a save that is waiting as the active script; what the
    // server must hold is what that save expected.
    let earlier = op
        .as_ref()
        .and_then(|o| save_of(o).map(|s| (o.state, s)))
        .filter(|(state, s)| *state != OperationState::Failed && s.legacy.is_none());
    let (script, activate, active_before) = match earlier {
        Some((OperationState::Pending, s)) => {
            (s.script.clone(), s.activate, s.active_before.clone())
        }
        Some((_, s)) => (
            s.script.clone(),
            false,
            if s.activate {
                Some(s.script.clone())
            } else {
                s.active_before.clone()
            },
        ),
        None => (
            target.name.clone(),
            !target.active,
            match (&target.reserved, target.active) {
                (Some((name, _)), _) => Some(name.clone()),
                (None, true) => Some(target.name.clone()),
                (None, false) => None,
            },
        ),
    };
    let save = RulesSave {
        script,
        activate,
        active_before,
        expected: now_expected,
        base: base.to_owned(),
        edit: edit.clone(),
        text,
        legacy: None,
    };
    if store.queue_rules(account, &save, clock.now_unix_millis())? {
        Ok(SaveOutcome::Queued)
    } else {
        Err(QueueError::NotFound)
    }
}

/// Removes a refused save from the dialog ("Keep the webmail version").
///
/// # Errors
///
/// Fails if the store fails.
pub fn dismiss_rules_failure<S: Store>(store: &S, account: AccountId) -> Result<(), QueueError> {
    if let Some(op) = rules_operation(store, account)?
        && op.state == OperationState::Failed
    {
        store.finish_operation(op.id)?;
    }
    Ok(())
}

/// The edit that keeps every rule and sets the blocked senders, for Block
/// sender and Unblock (card p4-19).
///
/// # Errors
///
/// Fails if the account does not offer rules, the script cannot be read,
/// the list is not usable, or the store fails.
pub fn save_blocked<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    change: impl FnOnce(&mut script::Blocked) -> Result<bool, QueueError>,
) -> Result<(), QueueError> {
    let view = rules(store, account)?;
    if !view.supported {
        return Err(QueueError::Invalid(
            "This account cannot block senders.".into(),
        ));
    }
    if view.unreadable.is_some() {
        return Err(unreadable_text());
    }
    let loaded = script::load(&view.base).map_err(|_| unreadable_text())?;
    let mut blocked = loaded.script.blocked().unwrap_or_default();
    if !change(&mut blocked)? {
        return Ok(());
    }
    let edit = RulesEdit {
        rows: view
            .rows
            .iter()
            .map(|r| script::Row::Keep {
                block: r.block,
                enabled: r.enabled,
            })
            .collect(),
        blocked: Some(blocked),
    };
    match save_rules(
        store,
        clock,
        account,
        &view.base,
        view.expected.as_deref(),
        &edit,
        view.reserved.is_none(),
    )? {
        SaveOutcome::Queued => Ok(()),
        SaveOutcome::Changed(_) => Err(QueueError::Invalid(
            "The rules changed on the server. Try again.".into(),
        )),
    }
}

/// What separates nested folder names in the account's rules, as stored at
/// the last sync (card p5-08).
///
/// # Errors
///
/// Fails if the store fails.
pub fn rule_folder_separator<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<String, StoreError> {
    Ok(store.rules(account)?.map_or_else(
        || rules::DEFAULT_FOLDER_SEPARATOR.to_owned(),
        |s| s.folder_separator,
    ))
}

/// The account's folders as its rules name them. Folders only on this
/// computer (card ux-41) are left out: no server rule can file into them,
/// and mail cannot move between them and a POP3 account's own folders.
///
/// # Errors
///
/// Fails if the store fails.
pub fn rule_folders<S: Store>(
    store: &S,
    account: AccountId,
) -> Result<Vec<rules::FolderPath>, StoreError> {
    let separator = rule_folder_separator(store, account)?;
    let mailboxes = store.mailboxes(account)?;
    Ok(rules::folder_paths(&mailboxes, &separator)
        .into_iter()
        .zip(&mailboxes)
        .filter(|(_, m)| !crate::model::on_computer(&m.remote_id.0))
        .map(|(p, _)| p)
        .collect())
}

/// The separator the backend reports, else the stored one.
fn backend_folder_separator<B: SieveScripts, S: Store>(
    backend: &B,
    store: &S,
    account: AccountId,
) -> Result<String, StoreError> {
    match backend.sieve_folder_separator() {
        Some(separator) if !separator.is_empty() => Ok(separator),
        _ => rule_folder_separator(store, account),
    }
}

/// The scripts on the server and the one the dialog edits.
struct OnServer {
    active: Option<SieveScriptInfo>,
    /// The edited script, if it exists, with its text.
    target: Option<(SieveScriptInfo, String)>,
    script: RulesScript,
}

/// Reads the scripts: the active one, else `nomailer-rules`; while the
/// server's automatic-reply script is active, `nomailer-rules` as well.
async fn on_server<B: SieveScripts>(backend: &mut B) -> Result<OnServer, MailError> {
    let scripts = backend.sieve_scripts().await?;
    let reserved = backend.sieve_reserved_scripts();
    let active = scripts.iter().find(|s| s.active).cloned();
    let ours = scripts.iter().find(|s| s.name == RULES_SCRIPT).cloned();
    match &active {
        Some(a) if reserved.contains(&a.name) => {
            let text = backend.sieve_content(&a.id).await?;
            let ours_text = match &ours {
                Some(o) => Some(backend.sieve_content(&o.id).await?),
                None => None,
            };
            Ok(OnServer {
                script: RulesScript::Reserved {
                    name: a.name.clone(),
                    text,
                    ours: ours_text.clone(),
                },
                target: ours.zip(ours_text),
                active,
            })
        }
        Some(a) => {
            let text = backend.sieve_content(&a.id).await?;
            Ok(OnServer {
                script: RulesScript::Script {
                    name: a.name.clone(),
                    text: text.clone(),
                    active: true,
                },
                target: Some((a.clone(), text)),
                active,
            })
        }
        None => match ours {
            Some(o) => {
                let text = backend.sieve_content(&o.id).await?;
                Ok(OnServer {
                    script: RulesScript::Script {
                        name: o.name.clone(),
                        text: text.clone(),
                        active: false,
                    },
                    target: Some((o, text)),
                    active: None,
                })
            }
            None => Ok(OnServer {
                script: RulesScript::None,
                target: None,
                active: None,
            }),
        },
    }
}

/// Reads the server's script into the store. If `nomailer-rules` exists
/// and nothing is active, a save of the same text is queued to activate it
/// again (see "P2: rules as Sieve").
pub(crate) async fn read_rules<B: SieveScripts, S: Store>(
    backend: &mut B,
    store: &S,
    now: i64,
    account: AccountId,
) -> Result<(), QueueError> {
    let found = on_server(backend)
        .await
        .map_err(|e| QueueError::Invalid(describe(&e)))?;
    let separator = backend_folder_separator(backend, store, account)?;
    store.replace_rules(
        account,
        true,
        &backend.sieve_extensions(),
        &separator,
        &found.script,
    )?;
    if let RulesScript::Script {
        name,
        text,
        active: false,
    } = &found.script
        && rules_operation(store, account)?.is_none()
    {
        // Activating our own script replaces nothing; it goes through the
        // queue like any save.
        let edit = Script::parse(text).map_or_else(
            |_| RulesEdit::default(),
            |s| RulesEdit {
                rows: s
                    .rules()
                    .map(|(i, r)| script::Row::Keep {
                        block: i,
                        enabled: r.enabled,
                    })
                    .collect(),
                blocked: None,
            },
        );
        let save = RulesSave {
            script: name.clone(),
            active_before: None,
            activate: true,
            expected: Some(text.clone()),
            base: text.clone(),
            edit,
            text: text.clone(),
            legacy: None,
        };
        store.queue_rules(account, &save, now)?;
    }
    Ok(())
}

/// Reads whether the account stores Sieve scripts and, if it does, the
/// script in effect. The server's script replaces the stored one unless a
/// save is waiting, so a sync never undoes a change not yet sent.
///
/// # Errors
///
/// Fails if the backend or the store fails.
pub async fn sync_rules<B: SieveScripts, S: Store, C: Clock>(
    backend: &mut B,
    store: &S,
    clock: &C,
    account: AccountId,
) -> Result<(), QueueError> {
    if backend.rules_run_locally() {
        let arrival = backend.rules_on_arrival();
        return sync_local(backend, store, account, arrival).await;
    }
    if !backend.sieve_supported() {
        let separator = backend_folder_separator(backend, store, account)?;
        store.replace_rules(account, false, &[], &separator, &RulesScript::None)?;
        return Ok(());
    }
    let waiting =
        rules_operation(store, account)?.is_some_and(|o| o.state != OperationState::Failed);
    if waiting {
        let script = store.rules(account)?.map(|s| s.script).unwrap_or_default();
        let separator = backend_folder_separator(backend, store, account)?;
        store.replace_rules(
            account,
            true,
            &backend.sieve_extensions(),
            &separator,
            &script,
        )?;
        return Ok(());
    }
    read_rules(backend, store, clock.now_unix_millis(), account).await
}

/// Records that the account's rules run on this computer, with the
/// server's active script when the backend read it (card p6-02, D73). The
/// local rules themselves are never touched here.
async fn sync_local<B: SieveScripts, S: Store>(
    backend: &mut B,
    store: &S,
    account: AccountId,
    arrival: bool,
) -> Result<(), QueueError> {
    let stored = match store.rules(account)? {
        Some(RulesState {
            script: RulesScript::Local { server, .. },
            ..
        }) => server,
        _ => None,
    };
    // On arrival the server keeps no scripts to read (D82).
    let read = if arrival {
        Ok(None)
    } else {
        active_script(backend).await
    };
    let server = match read {
        Ok(found) => found,
        // Not read this time, or a passing failure (the network, a
        // timeout): the last answer stands.
        Err(MailError::Unsupported(_)) => stored,
        // A refused connection is a definite answer: nothing listens.
        Err(e)
            if e.is_transient()
                && !matches!(&e, MailError::Network(k) if k.contains("refused")) =>
        {
            stored
        }
        // Unreadable: no warning, and no error either.
        Err(_) => None,
    };
    let separator = backend_folder_separator(backend, store, account)?;
    let extensions: Vec<String> = LOCAL_EXTENSIONS.iter().map(|e| (*e).to_owned()).collect();
    store.replace_rules(
        account,
        true,
        &extensions,
        &separator,
        &RulesScript::Local { server, arrival },
    )?;
    Ok(())
}

/// The name and text of the server's active script, if one is active.
async fn active_script<B: SieveScripts>(
    backend: &mut B,
) -> Result<Option<(String, String)>, MailError> {
    let scripts = backend.sieve_scripts().await?;
    let Some(active) = scripts.into_iter().find(|s| s.active) else {
        return Ok(None);
    };
    let text = backend.sieve_content(&active.id).await?;
    Ok(Some((active.name, text)))
}

/// Writes a queued save. Nothing is written unless the server still holds
/// what the save was made on; otherwise it fails with `rulesChanged`. After
/// a write, the server's script is read back into the store unless another
/// save is waiting.
pub(crate) async fn store_rules<B: SieveScripts, S: Store>(
    backend: &mut B,
    store: &S,
    now: i64,
    op: &Operation,
    save: &RulesSave,
) -> Result<(), crate::queue::OpError> {
    if !backend.sieve_supported() {
        return Err(MailError::Rejected("unsupportedExtension".into()).into());
    }
    let found = on_server(backend).await?;
    let (existing, write_as, activate) = if let Some(replace) = save.legacy {
        // Queued before D72: our script, replacing another one only if the
        // user agreed, as p2-03 did.
        if found
            .active
            .as_ref()
            .is_some_and(|a| a.name != RULES_SCRIPT)
            && !replace
        {
            return Err(MailError::Rejected("rulesChanged".into()).into());
        }
        let ours = backend
            .sieve_scripts()
            .await?
            .into_iter()
            .find(|s| s.name == RULES_SCRIPT)
            .map(|s| s.id);
        (ours, RULES_SCRIPT.to_owned(), true)
    } else {
        let active = found.active.as_ref().map(|a| a.name.clone());
        let target_name = match (&found.script, &found.target) {
            (RulesScript::Reserved { .. }, _) | (_, None) => RULES_SCRIPT.to_owned(),
            (_, Some((info, _))) => info.name.clone(),
        };
        let target_text = found.target.as_ref().map(|(_, t)| t.clone());
        let as_expected = active == save.active_before && target_text == save.expected;
        // An earlier attempt of this save was written and its answer lost.
        let already = target_text.as_deref() == Some(save.text.as_str())
            && (active == save.active_before || active.as_deref() == Some(save.script.as_str()));
        if target_name != save.script || !(as_expected || already) {
            return Err(MailError::Rejected("rulesChanged".into()).into());
        }
        (
            found.target.map(|(info, _)| info.id),
            save.script.clone(),
            save.activate,
        )
    };
    backend
        .store_sieve_script(existing.as_deref(), &write_as, &save.text, activate)
        .await?;
    let latest = rules_operation(store, op.account)?;
    if latest.is_none_or(|o| o.id == op.id) {
        let _ = read_rules(backend, store, now, op.account).await;
    }
    Ok(())
}

// ---- rules on arrival (card p5-14, D82) ----------------------------------------------

/// New mail older than this, by its arrival time, is not run on arrival:
/// a catch-up after the app was closed files only the last week's mail.
pub const ARRIVAL_WINDOW_MS: i64 = 7 * 24 * 60 * 60 * 1000;

/// How much earlier than the last rules step a message may have been
/// received and still count as new (card p5-14): clocks of the server and
/// this computer differ.
pub const MOVED_BACK_MARGIN_MS: i64 = 10 * 60 * 1000;

/// A rules step this long after the last one is a catch-up: mail arrived
/// while the app was closed or the computer slept.
pub const CATCH_UP_GAP_MS: i64 = 15 * 60 * 1000;

/// What [`apply_on_arrival`] did.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArrivalRun {
    /// Messages the rules changed (moved, marked or flagged).
    pub changed: usize,
    /// Messages moved, by destination folder, in the order first met.
    pub moved: Vec<(MailboxId, usize)>,
    /// Messages for which a change was refused.
    pub failed: usize,
    /// The step was a catch-up (see [`CATCH_UP_GAP_MS`]).
    pub catch_up: bool,
}

impl ArrivalRun {
    /// Messages moved in all.
    #[must_use]
    pub fn moved_total(&self) -> usize {
        self.moved.iter().map(|(_, n)| n).sum()
    }
}

/// Whether the backend's account runs its rules on arrival: local rules
/// on mail the server holds, each message in one folder.
fn runs_on_arrival<B: MailBackend + SieveScripts>(backend: &B) -> bool {
    backend.rules_run_locally()
        && backend.rules_on_arrival()
        && !backend.downloads_mail()
        && !backend.capabilities().email_in_several_mailboxes
}

/// The epoch most of `marks` share.
fn common_epoch(marks: &[(ArrivalMark, RemoteEmailId)]) -> Option<String> {
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for (m, _) in marks {
        *counts.entry(m.epoch.as_str()).or_default() += 1;
    }
    counts
        .into_iter()
        .max_by(|a, b| a.1.cmp(&b.1).then_with(|| b.0.cmp(a.0)))
        .map(|(e, _)| e.to_owned())
}

/// The mark for the Inbox as stored: the epoch most of its messages share
/// and the highest place in it; an empty epoch when the Inbox is empty, so
/// the first message to arrive sets it.
fn baseline<B: MailBackend, S: Store>(
    backend: &B,
    store: &S,
    inbox: MailboxId,
    now: i64,
) -> Result<ArrivalState, StoreError> {
    let ids: Vec<RemoteEmailId> = store.remote_ids_in_mailbox(inbox)?;
    let mut epochs: HashMap<String, (usize, u64)> = HashMap::new();
    for mark in ids.iter().filter_map(|id| backend.arrival_mark(id)) {
        let e = epochs.entry(mark.epoch).or_insert((0, 0));
        e.0 += 1;
        e.1 = e.1.max(mark.place);
    }
    let best = epochs
        .into_iter()
        .max_by(|a, b| a.1.0.cmp(&b.1.0).then_with(|| b.0.cmp(&a.0)));
    Ok(match best {
        Some((epoch, (_, mark))) => ArrivalState {
            epoch,
            mark,
            at: now,
        },
        None => ArrivalState {
            epoch: String::new(),
            mark: 0,
            at: now,
        },
    })
}

/// Runs the account's local rules on the messages new in its Inbox at the
/// step after a sync (card p5-14, D82), once each: the stored Inbox messages past the
/// stored mark, still in the Inbox and received within
/// [`ARRIVAL_WINDOW_MS`]. Marking read, flagging and moving are queued like
/// the user's changes, so the store shows them at once and the server gets
/// them through the queue. With no mark, after the Inbox was listed from
/// scratch, or when the order's epoch changed, the mark is set to the
/// newest stored message and nothing runs. An account that does not run
/// rules on arrival loses its mark, so coming back starts afresh.
/// `first_in_run` makes the step a catch-up.
///
/// # Errors
///
/// Fails if the store fails; a message that cannot be changed is counted
/// in [`ArrivalRun::failed`].
pub fn apply_on_arrival<B: MailBackend + SieveScripts, S: Store, C: Clock>(
    backend: &B,
    store: &S,
    clock: &C,
    account: AccountId,
    report: &SyncReport,
    first_in_run: bool,
) -> Result<ArrivalRun, QueueError> {
    let mut run = ArrivalRun::default();
    let stored = store.arrival_mark(account)?;
    if !runs_on_arrival(backend) {
        if stored.is_some() {
            store.set_arrival_mark(account, None)?;
        }
        return Ok(run);
    }
    let now = clock.now_unix_millis();
    let mailboxes = store.mailboxes(account)?;
    let Some(inbox) = mailboxes
        .iter()
        .find(|m| m.role == Some(MailboxRole::Inbox))
    else {
        return Ok(run);
    };
    let Some(mut state) = stored.filter(|_| !report.inbox_listed) else {
        let fresh = baseline(backend, store, inbox.id, now)?;
        store.set_arrival_mark(account, Some(&fresh))?;
        return Ok(run);
    };
    run.catch_up =
        first_in_run || now.saturating_sub(state.at) >= CATCH_UP_GAP_MS || now < state.at;
    // Mail the server received before the last step, less a margin for
    // clocks, was in the mailbox already: moved back into the Inbox, it
    // keeps its date and is not new (card p5-14).
    // A clock set back does not hold new mail back.
    let not_before = state.at.min(now).saturating_sub(MOVED_BACK_MARGIN_MS);
    // The stored Inbox, not the sync's report, says what is new, so mail a
    // failed sync stored is still handled at the next step.
    let mut marks: Vec<(ArrivalMark, RemoteEmailId)> = store
        .remote_ids_in_mailbox(inbox.id)?
        .into_iter()
        .filter_map(|id| backend.arrival_mark(&id).map(|m| (m, id)))
        .collect();
    if state.epoch.is_empty() {
        // The Inbox was empty at the baseline: what arrived names the epoch.
        if let Some(epoch) = common_epoch(&marks) {
            state.epoch = epoch;
        }
    }
    // The order broke without a listing from scratch (the newest stored
    // message is of another epoch): start again from what is stored,
    // running nothing.
    let newest = marks
        .iter()
        .filter(|(m, _)| m.epoch != state.epoch)
        .map(|(m, _)| m.place)
        .max();
    let newest_here = marks
        .iter()
        .filter(|(m, _)| m.epoch == state.epoch)
        .map(|(m, _)| m.place)
        .max();
    if newest.is_some() && newest_here.is_none_or(|here| newest > Some(here)) {
        let fresh = baseline(backend, store, inbox.id, now)?;
        store.set_arrival_mark(account, Some(&fresh))?;
        return Ok(run);
    }
    marks.retain(|(m, _)| m.epoch == state.epoch && m.place > state.mark);
    marks.sort_by_key(|(m, _)| m.place);
    let rules = match store.local_rules(account)? {
        Some(text) => {
            DownloadRules::new(&text, &mailboxes, &rule_folder_separator(store, account)?)
        }
        None => None,
    };
    for (mark, remote) in marks {
        state.mark = state.mark.max(mark.place);
        let Some(email) = store.email_by_remote(account, &remote)? else {
            continue;
        };
        // The sync's summary has `Cc`; the store keeps none (card p2-23).
        let summary = report.arrived.iter().find(|s| s.id == remote);
        let stored;
        let (headers, received, keywords) = match summary {
            Some(s) => (Headers::of(s, s.has_attachment), s.received_at, &s.keywords),
            None => {
                let Some(item) = store.email(email)? else {
                    continue;
                };
                stored = item;
                (
                    Headers {
                        from: &stored.from,
                        to: &stored.to,
                        cc: &[],
                        subject: stored.subject.as_deref().unwrap_or_default(),
                        has_attachment: stored.has_attachment,
                    },
                    stored.received_at,
                    &stored.keywords,
                )
            }
        };
        // `received_at` is in seconds.
        if received.is_some_and(|t| {
            let t = t.saturating_mul(1000);
            t < now.saturating_sub(ARRIVAL_WINDOW_MS) || t < not_before
        }) {
            continue;
        }
        let Some(rules) = &rules else {
            continue;
        };
        let decision = rules.decide(&headers, None);
        if !decision.acts() {
            continue;
        }
        // Moved or deleted elsewhere since it arrived: not the rules' to
        // file.
        if !store.email_mailboxes(email)?.contains(&inbox.remote_id) {
            continue;
        }
        let to = decision
            .folder
            .as_ref()
            .and_then(|r| mailboxes.iter().find(|m| &m.remote_id == r))
            .map(|m| m.id)
            .filter(|to| *to != inbox.id);
        match file(store, clock, email, keywords, &decision, inbox.id, to) {
            Ok(()) => {
                run.changed += 1;
                if let Some(to) = to {
                    match run.moved.iter_mut().find(|(m, _)| *m == to) {
                        Some((_, n)) => *n += 1,
                        None => run.moved.push((to, 1)),
                    }
                }
            }
            Err(_) => run.failed += 1,
        }
    }
    state.at = now;
    store.set_arrival_mark(account, Some(&state))?;
    Ok(run)
}

/// Queues what the rules decided for one message: read, flag, then the
/// move out of `from`.
fn file<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    email: crate::model::EmailId,
    keywords: &std::collections::BTreeSet<Keyword>,
    decision: &rules::local::Decision,
    from: MailboxId,
    to: Option<MailboxId>,
) -> Result<(), QueueError> {
    if decision.mark_read && !keywords.contains(&Keyword::new(Keyword::SEEN)) {
        crate::queue::set_keyword(store, clock, email, Keyword::SEEN, true)?;
    }
    if decision.flag && !keywords.contains(&Keyword::new(Keyword::FLAGGED)) {
        crate::queue::set_keyword(store, clock, email, Keyword::FLAGGED, true)?;
    }
    if let Some(to) = to {
        crate::queue::move_email(store, clock, email, Some(from), to)?;
    }
    Ok(())
}

/// What [`run_local_now`] found or did.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct LocalRun {
    /// Stored messages looked at.
    pub total: u32,
    /// Messages the chosen rules change.
    pub matched: u32,
    /// Messages whose changes were queued (zero for a count).
    pub changed: u32,
    /// Messages a change was refused for.
    pub failed: u32,
}

/// Whether a rule of the account's local rules can be chosen in Run rules
/// now: the editor can represent it, it does not look at `Cc` (stored mail
/// keeps none, card p2-23) and its folder exists.
#[must_use]
pub fn runnable_now(rules: &DownloadRules, block: usize) -> bool {
    let Some(rule) = rules.script().rule(block).and_then(|r| r.rule.as_ref()) else {
        return false;
    };
    if rules::runnable_on_stored(rule).is_err() {
        return false;
    }
    match &rule.disposition {
        Disposition::MoveTo(f) | Disposition::Delete(f) => rules.has_folder(f),
        Disposition::Keep => true,
    }
}

/// Run rules now (card p5-14, `settings-rules-local-run`): the rules of
/// `blocks` of the account's local rules, top to bottom, on the stored
/// mail of the folder at `folder` (a path among [`rule_folders`]; and its
/// subfolders with `subfolders`), at most the
/// newest [`crate::queue::RULE_SCAN_LIMIT`] of each. Without `run` it only
/// counts; with it, the changes are queued as on arrival. Rules that
/// [`runnable_now`] refuses are left out. Only for accounts whose rules run
/// on arrival (decision of 2026-12-03).
///
/// # Errors
///
/// Fails if the account's rules do not run on arrival, the folder is not
/// the account's, or the store fails.
pub fn run_local_now<S: Store, C: Clock>(
    store: &S,
    clock: &C,
    account: AccountId,
    blocks: &[usize],
    folder: &str,
    subfolders: bool,
    run: bool,
) -> Result<LocalRun, QueueError> {
    let arrival = store
        .rules(account)?
        .is_some_and(|s| matches!(s.script, RulesScript::Local { arrival: true, .. }));
    if !arrival {
        return Err(QueueError::Invalid(
            "Run rules now is for accounts whose rules run on this computer.".into(),
        ));
    }
    let mailboxes = store.mailboxes(account)?;
    let separator = rule_folder_separator(store, account)?;
    let Some(start) = rules::folder_paths(&mailboxes, &separator)
        .into_iter()
        .zip(&mailboxes)
        .find(|(p, m)| p.path == folder && !crate::model::on_computer(&m.remote_id.0))
        .map(|(_, m)| m)
    else {
        return Err(QueueError::Invalid(
            "That folder no longer exists on this account.".into(),
        ));
    };
    let mut out = LocalRun::default();
    let Some(rules) = store
        .local_rules(account)?
        .and_then(|text| DownloadRules::new(&text, &mailboxes, &separator))
    else {
        return Ok(out);
    };
    let chosen: Vec<usize> = blocks
        .iter()
        .copied()
        .filter(|b| runnable_now(&rules, *b))
        .collect();
    let folders = if subfolders {
        with_subfolders(&mailboxes, start)
    } else {
        vec![start]
    };
    for f in folders {
        for m in store.rule_candidates(f.id, crate::queue::RULE_SCAN_LIMIT)? {
            out.total += 1;
            if chosen.is_empty() {
                continue;
            }
            let decision = rules.decide(&Headers::stored(&m), Some(&chosen));
            let to = decision
                .folder
                .as_ref()
                .and_then(|r| mailboxes.iter().find(|x| &x.remote_id == r))
                .map(|x| x.id)
                .filter(|to| *to != f.id);
            let read = decision.mark_read && !m.keywords.contains(&Keyword::new(Keyword::SEEN));
            let flag = decision.flag && !m.keywords.contains(&Keyword::new(Keyword::FLAGGED));
            if to.is_none() && !read && !flag {
                continue;
            }
            out.matched += 1;
            if !run {
                continue;
            }
            let apply = || -> Result<(), QueueError> {
                if read {
                    crate::queue::set_keyword(store, clock, m.id, Keyword::SEEN, true)?;
                }
                if flag {
                    crate::queue::set_keyword(store, clock, m.id, Keyword::FLAGGED, true)?;
                }
                if let Some(to) = to {
                    crate::queue::move_email(store, clock, m.id, Some(f.id), to)?;
                }
                Ok(())
            };
            match apply() {
                Ok(()) => out.changed += 1,
                Err(_) => out.failed += 1,
            }
        }
    }
    Ok(out)
}

/// A folder and every folder under it, parents first.
fn with_subfolders<'a>(all: &'a [Mailbox], start: &'a Mailbox) -> Vec<&'a Mailbox> {
    let mut out = vec![start];
    let mut i = 0;
    while let Some(parent) = out
        .get(i)
        .filter(|_| out.len() <= all.len())
        .map(|m| m.remote_id.clone())
    {
        out.extend(
            all.iter()
                .filter(|m| m.parent.as_ref() == Some(&parent) && m.account == start.account),
        );
        i += 1;
    }
    out
}
