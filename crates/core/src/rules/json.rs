//! The rules as JSON: what the desktop and web shells send to the UI and
//! read from it, and how the SQLite store keeps a queued save (card p5-09).
//! One place, so both shells and the store agree.

use serde_json::{Value, json};

use super::rebase::ChangeSummary;
use super::script::{Blocked, Row, RuleParts, RulesEdit};
use super::{Condition, Disposition, Field, Rule};
use crate::model::RulesSave;
use crate::rules_sync::{RuleRow, RulesConflict, RulesView};

/// A rule as the UI's `Rule` type has it. `folder` is the path of a move,
/// or of the Trash a delete files into.
#[must_use]
pub fn rule_json(rule: &Rule) -> Value {
    let (action, folder) = match &rule.disposition {
        Disposition::Keep => ("keep", ""),
        Disposition::MoveTo(f) => ("move", f.as_str()),
        Disposition::Delete(f) => ("delete", f.as_str()),
    };
    let conditions: Vec<Value> = rule
        .conditions
        .iter()
        .map(|c| match c {
            Condition::Contains { field, text } => json!({ "kind": field.header(), "text": text }),
            Condition::HasAttachment => json!({ "kind": "attachment", "text": "" }),
        })
        .collect();
    json!({
        "name": rule.name, "enabled": rule.enabled, "conditions": conditions,
        "markRead": rule.mark_read, "flag": rule.flag, "action": action, "folder": folder,
        "stop": rule.stop,
    })
}

fn bool_of(v: &Value, key: &str) -> Result<bool, String> {
    v.get(key)
        .and_then(Value::as_bool)
        .ok_or_else(|| format!("A rule has no \"{key}\"."))
}

fn str_of<'a>(v: &'a Value, key: &str) -> Result<&'a str, String> {
    v.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("A rule has no \"{key}\"."))
}

/// Reads a rule written by [`rule_json`] or the UI. A delete files into
/// `trash` when given (the UI's rule), else into the rule's own `folder`
/// (a stored save).
///
/// # Errors
///
/// Fails on a missing field, an unknown condition or action, or a delete
/// without a Trash folder.
pub fn rule_from_json(v: &Value, trash: Option<&str>) -> Result<Rule, String> {
    let conditions = v
        .get("conditions")
        .and_then(Value::as_array)
        .ok_or("A rule has no conditions.")?
        .iter()
        .map(|c| {
            let text = c.get("text").and_then(Value::as_str).unwrap_or_default();
            Ok(match c.get("kind").and_then(Value::as_str) {
                Some("attachment") => Condition::HasAttachment,
                Some(kind) => Condition::Contains {
                    field: Field::from_header(kind)
                        .ok_or("A rule has a condition NoMailer does not know.")?,
                    text: text.trim().to_owned(),
                },
                None => return Err("A rule has a condition NoMailer does not know.".to_owned()),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let folder = str_of(v, "folder")?.to_owned();
    let disposition = match str_of(v, "action")? {
        "keep" => Disposition::Keep,
        "move" => Disposition::MoveTo(folder),
        "delete" => Disposition::Delete(match trash {
            Some(t) => t.to_owned(),
            None if !folder.is_empty() => folder,
            None => return Err("This account has no Trash folder to delete into.".into()),
        }),
        _ => return Err("A rule has an action NoMailer does not know.".into()),
    };
    Ok(Rule {
        name: str_of(v, "name")?.trim().to_owned(),
        enabled: bool_of(v, "enabled")?,
        conditions,
        mark_read: bool_of(v, "markRead")?,
        flag: bool_of(v, "flag")?,
        disposition,
        stop: bool_of(v, "stop")?,
    })
}

/// A read-only rule as the UI's `RuleParts` type has it (card ux-68).
fn parts_json(p: &RuleParts) -> Value {
    json!({
        "rule": rule_json(&p.rule), "otherConditions": p.other_conditions,
        "otherActions": p.other_actions, "whole": p.whole, "notCopied": p.not_copied,
        "copyable": p.copyable(),
    })
}

fn row_json(r: &RuleRow) -> Value {
    json!({
        "block": r.block, "name": r.name, "enabled": r.enabled,
        "rule": r.rule.as_ref().map(rule_json), "summary": r.summary, "reason": r.reason,
        "canToggle": r.can_toggle, "webmail": r.webmail, "changed": r.changed,
        "parts": r.parts.as_ref().map(parts_json),
    })
}

fn summary_json(s: &ChangeSummary) -> Value {
    json!({
        "edited": s.edited, "added": s.added, "deleted": s.deleted,
        "turnedOn": s.turned_on, "turnedOff": s.turned_off, "moved": s.moved,
        "blocked": s.blocked, "overlap": s.overlap,
    })
}

/// A conflict as the UI's `RulesConflict` type has it.
#[must_use]
pub fn conflict_json(c: &RulesConflict) -> Value {
    json!({
        "base": c.base, "expected": c.expected,
        "rows": c.rows.iter().map(row_json).collect::<Vec<_>>(),
        "blocked": c.blocked, "mine": summary_json(&c.mine),
    })
}

/// The view as the UI's `Rules` type has it, with the folder paths a rule
/// can move to.
#[must_use]
pub fn view_json(view: &RulesView, folders: &[String]) -> Value {
    let pair = |p: &Option<(String, String)>| {
        p.as_ref()
            .map(|(name, text)| json!({ "name": name, "text": text }))
    };
    json!({
        "supported": view.supported, "script": view.script, "base": view.base,
        "expected": view.expected,
        "rows": view.rows.iter().map(row_json).collect::<Vec<_>>(),
        "blocked": view.blocked, "reserved": pair(&view.reserved),
        "unreadable": pair(&view.unreadable), "folders": folders,
        "pending": view.pending, "error": view.error,
        "conflict": view.conflict.as_ref().map(conflict_json),
        "local": view.local,
        "webmailFilters": view.webmail_filters.iter()
            .map(|f| json!({ "name": f.name, "summary": f.summary }))
            .collect::<Vec<_>>(),
    })
}

fn usize_of(v: &Value) -> Option<usize> {
    v.as_u64().and_then(|n| usize::try_from(n).ok())
}

/// Reads the rows the UI sends: `{ block, enabled, rule }`, an existing
/// rule kept (switched by `enabled`) when `rule` is null, else the rule
/// from the editor replacing `block` (or new when `block` is null). A
/// delete files into `trash`.
///
/// # Errors
///
/// Fails on a row or rule that cannot be read.
pub fn edit_from_json(v: &Value, trash: Option<&str>) -> Result<RulesEdit, String> {
    let rows = v
        .get("rows")
        .and_then(Value::as_array)
        .ok_or("The rules could not be read.")?
        .iter()
        .map(|row| {
            let block = row.get("block").and_then(usize_of);
            match row.get("rule").filter(|r| !r.is_null()) {
                Some(rule) => Ok(Row::Rule {
                    block,
                    rule: rule_from_json(rule, trash)?,
                }),
                None => Ok(Row::Keep {
                    block: block.ok_or("The rules could not be read.")?,
                    enabled: row
                        .get("enabled")
                        .and_then(Value::as_bool)
                        .ok_or("The rules could not be read.")?,
                }),
            }
        })
        .collect::<Result<_, String>>()?;
    let blocked = match v.get("blocked").filter(|b| !b.is_null()) {
        Some(b) => Some(Blocked {
            addresses: b
                .get("addresses")
                .and_then(Value::as_array)
                .ok_or("The blocked senders could not be read.")?
                .iter()
                .map(|a| {
                    a.as_str()
                        .map(str::to_owned)
                        .ok_or("The blocked senders could not be read.")
                })
                .collect::<Result<_, _>>()?,
            junk: b
                .get("junk")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_owned(),
        }),
        None => None,
    };
    Ok(RulesEdit { rows, blocked })
}

fn edit_json(edit: &RulesEdit) -> Value {
    let rows: Vec<Value> = edit
        .rows
        .iter()
        .map(|r| match r {
            Row::Keep { block, enabled } => {
                json!({ "block": block, "enabled": enabled, "rule": null })
            }
            Row::Rule { block, rule } => {
                json!({ "block": block, "enabled": rule.enabled, "rule": rule_json(rule) })
            }
        })
        .collect();
    json!({
        "rows": rows,
        "blocked": edit.blocked.as_ref().map(|b| json!({ "addresses": b.addresses, "junk": b.junk })),
    })
}

/// A queued save as the SQLite store keeps it.
#[must_use]
pub fn save_json(save: &RulesSave) -> Value {
    json!({
        "v": 2, "script": save.script, "activeBefore": save.active_before,
        "activate": save.activate, "expected": save.expected, "base": save.base,
        "edit": edit_json(&save.edit), "text": save.text, "legacy": save.legacy,
    })
}

/// Reads what [`save_json`] wrote; `None` for anything else.
#[must_use]
pub fn save_from_json(v: &Value) -> Option<RulesSave> {
    if v.get("v")?.as_i64()? != 2 {
        return None;
    }
    let opt_str = |key: &str| -> Option<Option<String>> {
        match v.get(key)? {
            Value::Null => Some(None),
            Value::String(s) => Some(Some(s.clone())),
            _ => None,
        }
    };
    Some(RulesSave {
        script: v.get("script")?.as_str()?.to_owned(),
        active_before: opt_str("activeBefore")?,
        activate: v.get("activate")?.as_bool()?,
        expected: opt_str("expected")?,
        base: v.get("base")?.as_str()?.to_owned(),
        edit: edit_from_json(v.get("edit")?, None).ok()?,
        text: v.get("text")?.as_str()?.to_owned(),
        legacy: match v.get("legacy")? {
            Value::Null => None,
            b => Some(b.as_bool()?),
        },
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    fn rule() -> Rule {
        Rule {
            name: "Bin".into(),
            enabled: false,
            conditions: vec![
                Condition::Contains {
                    field: Field::Cc,
                    text: "x".into(),
                },
                Condition::HasAttachment,
            ],
            mark_read: true,
            flag: false,
            disposition: Disposition::Delete("Deleted Items".into()),
            stop: true,
        }
    }

    #[test]
    fn a_save_round_trips() {
        let save = RulesSave {
            script: "roundcube".into(),
            active_before: Some("roundcube".into()),
            activate: false,
            expected: None,
            base: "keep;\r\n".into(),
            edit: RulesEdit {
                rows: vec![
                    Row::Keep {
                        block: 0,
                        enabled: false,
                    },
                    Row::Rule {
                        block: None,
                        rule: rule(),
                    },
                ],
                blocked: Some(Blocked {
                    addresses: vec!["a@example.test".into()],
                    junk: "Junk".into(),
                }),
            },
            text: "x".into(),
            legacy: Some(true),
        };
        assert_eq!(save_from_json(&save_json(&save)), Some(save));
        assert_eq!(save_from_json(&json!({ "v": 1 })), None);
    }

    #[test]
    fn the_ui_s_delete_files_into_trash() {
        let mut v = rule_json(&rule());
        v["folder"] = json!("");
        assert_eq!(
            rule_from_json(&v, Some("Trash")).unwrap().disposition,
            Disposition::Delete("Trash".into())
        );
        assert!(rule_from_json(&v, None).is_err());
        v["action"] = json!("forward");
        assert!(rule_from_json(&v, Some("Trash")).is_err());
    }

    #[test]
    fn a_read_only_rule_carries_its_parts() {
        let script = crate::rules::script::Script::parse(
            "# rule:[Fwd]\nif header :contains \"subject\" \"x\"\n{\n\tredirect \"a@example.test\";\n}\n",
        )
        .unwrap();
        let (_, r) = script.rules().next().unwrap();
        let row = RuleRow {
            block: 0,
            name: "Fwd".into(),
            enabled: true,
            rule: None,
            summary: String::new(),
            reason: r.reason.clone(),
            can_toggle: false,
            webmail: true,
            changed: false,
            parts: r.parts.as_deref().cloned(),
        };
        let v = row_json(&row);
        let p = &v["parts"];
        assert_eq!(p["rule"]["conditions"][0]["kind"], "subject");
        assert_eq!(p["otherActions"][0], "redirect \"a@example.test\";");
        assert_eq!(p["otherConditions"], json!([]));
        assert_eq!(p["whole"], Value::Null);
        assert_eq!(p["notCopied"][0], "forwarding to a@example.test");
        assert_eq!(p["copyable"], true);
    }
}
