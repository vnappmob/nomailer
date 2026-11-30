//! Rules as Sieve: the script in effect and the queued change (card p2-03).
//!
//! See the architecture document, "P2: rules as Sieve". The table is created
//! when the store opens, outside the numbered migrations.

use nomailer_core::model::{AccountId, OperationKind, RulesScript, RulesState};
use nomailer_core::rules::{
    Condition, DEFAULT_FOLDER_SEPARATOR, Disposition, Field, Rule, RuleSet,
};
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};

use crate::err;

pub const SET: &str = "set_rules";

const PENDING: &str = "pending";
const FAILED: &str = "failed";

const NONE: &str = "none";
const OWN: &str = "own";
const FOREIGN: &str = "foreign";

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS rules (
    account_id      INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    supported       INTEGER NOT NULL,
    extensions_json TEXT NOT NULL DEFAULT '[]',
    kind            TEXT NOT NULL DEFAULT 'none',
    rules_json      TEXT,
    foreign_name    TEXT,
    foreign_text    TEXT,
    folder_separator TEXT NOT NULL DEFAULT '/'
);
";

/// Adds the column a table created before card p5-08 lacks.
pub fn upgrade(conn: &Connection) -> Result<(), StoreError> {
    let present: bool = conn
        .query_row(
            "SELECT COUNT(*) > 0 FROM pragma_table_info('rules') WHERE name = 'folder_separator'",
            [],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !present {
        conn.execute(
            "ALTER TABLE rules ADD COLUMN folder_separator TEXT NOT NULL DEFAULT '/'",
            [],
        )
        .map_err(err)?;
    }
    Ok(())
}

fn condition_json(c: &Condition) -> Value {
    match c {
        Condition::Contains { field, text } => json!({ "field": field.header(), "text": text }),
        Condition::HasAttachment => json!({ "attachment": true }),
    }
}

/// The rule set as stored: the list of rules, or, when senders are blocked
/// (card p4-19), an object with the list, the blocked senders and the junk
/// folder. A list alone is what earlier versions stored.
fn rules_json(set: &RuleSet) -> Value {
    let list = rule_list_json(set);
    if set.blocked.is_empty() {
        list
    } else {
        json!({ "rules": list, "blocked": set.blocked, "junk": set.junk })
    }
}

fn rule_list_json(set: &RuleSet) -> Value {
    Value::Array(
        set.rules
            .iter()
            .map(|r| {
                let then = match &r.disposition {
                    Disposition::Keep => Value::Null,
                    Disposition::MoveTo(f) => json!({ "move": f }),
                    Disposition::Delete(f) => json!({ "delete": f }),
                };
                json!({
                    "name": r.name, "enabled": r.enabled,
                    "if": r.conditions.iter().map(condition_json).collect::<Vec<_>>(),
                    "markRead": r.mark_read, "flag": r.flag, "then": then, "stop": r.stop,
                })
            })
            .collect(),
    )
}

fn parse_condition(v: &Value) -> Option<Condition> {
    if v.get("attachment").is_some() {
        return Some(Condition::HasAttachment);
    }
    let field = match v.get("field")?.as_str()? {
        "from" => Field::From,
        "to" => Field::To,
        "cc" => Field::Cc,
        "subject" => Field::Subject,
        _ => return None,
    };
    Some(Condition::Contains {
        field,
        text: v.get("text")?.as_str()?.to_owned(),
    })
}

fn parse_rules(v: &Value) -> Option<RuleSet> {
    if let Some(object) = v.as_object() {
        let mut set = parse_rules(object.get("rules")?)?;
        set.blocked = object
            .get("blocked")?
            .as_array()?
            .iter()
            .map(|a| a.as_str().map(str::to_owned))
            .collect::<Option<_>>()?;
        set.junk = object.get("junk")?.as_str()?.to_owned();
        return Some(set);
    }
    let rules = v
        .as_array()?
        .iter()
        .map(|r| {
            let then = r.get("then")?;
            let disposition = if then.is_null() {
                Disposition::Keep
            } else if let Some(f) = then.get("move") {
                Disposition::MoveTo(f.as_str()?.to_owned())
            } else {
                Disposition::Delete(then.get("delete")?.as_str()?.to_owned())
            };
            Some(Rule {
                name: r.get("name")?.as_str()?.to_owned(),
                enabled: r.get("enabled")?.as_bool()?,
                conditions: r
                    .get("if")?
                    .as_array()?
                    .iter()
                    .map(parse_condition)
                    .collect::<Option<_>>()?,
                mark_read: r.get("markRead")?.as_bool()?,
                flag: r.get("flag")?.as_bool()?,
                disposition,
                stop: r.get("stop")?.as_bool()?,
            })
        })
        .collect::<Option<_>>()?;
    Some(RuleSet {
        rules,
        ..RuleSet::default()
    })
}

/// The arguments of the operation, as stored in `args_json`.
pub fn operation_args(rules: &RuleSet, replace_foreign: bool) -> Value {
    json!({ "rules": rules_json(rules), "replaceForeign": replace_foreign })
}

/// Reads the arguments written by [`operation_args`].
pub fn parse_operation(args: &Value) -> Option<OperationKind> {
    Some(OperationKind::SetRules {
        rules: parse_rules(args.get("rules")?)?,
        replace_foreign: args.get("replaceForeign")?.as_bool()?,
    })
}

pub fn get(conn: &Connection, account: AccountId) -> Result<Option<RulesState>, StoreError> {
    let row = conn
        .query_row(
            "SELECT supported, extensions_json, kind, rules_json, foreign_name, foreign_text,
                    folder_separator
             FROM rules WHERE account_id = ?1",
            [account.0],
            |r| {
                Ok((
                    r.get::<_, i64>(0)? != 0,
                    r.get::<_, String>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, String>(6)?,
                ))
            },
        )
        .optional()
        .map_err(err)?;
    let Some((supported, extensions, kind, rules, name, text, folder_separator)) = row else {
        return Ok(None);
    };
    let extensions: Vec<String> = serde_json::from_str(&extensions).map_err(err)?;
    let script = match kind.as_str() {
        OWN => RulesScript::Own(
            rules
                .and_then(|j| serde_json::from_str::<Value>(&j).ok())
                .and_then(|v| parse_rules(&v))
                .ok_or_else(|| StoreError("stored rules are unreadable".into()))?,
        ),
        FOREIGN => RulesScript::Foreign {
            name: name.unwrap_or_default(),
            text: text.unwrap_or_default(),
        },
        _ => RulesScript::None,
    };
    Ok(Some(RulesState {
        supported,
        extensions,
        folder_separator,
        script,
    }))
}

pub fn replace(
    conn: &Connection,
    account: AccountId,
    supported: bool,
    extensions: &[String],
    folder_separator: &str,
    script: &RulesScript,
) -> Result<(), StoreError> {
    let (kind, rules, name, text) = match script {
        RulesScript::None => (NONE, None, None, None),
        RulesScript::Own(set) => (OWN, Some(rules_json(set).to_string()), None, None),
        RulesScript::Foreign { name, text } => {
            (FOREIGN, None, Some(name.as_str()), Some(text.as_str()))
        }
    };
    conn.execute(
        "INSERT INTO rules
             (account_id, supported, extensions_json, kind, rules_json, foreign_name, foreign_text,
              folder_separator)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
         ON CONFLICT(account_id) DO UPDATE SET
             supported = excluded.supported, extensions_json = excluded.extensions_json,
             kind = excluded.kind, rules_json = excluded.rules_json,
             foreign_name = excluded.foreign_name, foreign_text = excluded.foreign_text,
             folder_separator = excluded.folder_separator",
        params![
            account.0,
            i64::from(supported),
            serde_json::to_string(extensions).map_err(err)?,
            kind,
            rules,
            name,
            text,
            folder_separator
        ],
    )
    .map_err(err)?;
    Ok(())
}

pub fn queue(
    conn: &mut Connection,
    account: AccountId,
    set: &RuleSet,
    replace_foreign: bool,
    now: i64,
) -> Result<bool, StoreError> {
    let tx = conn.transaction().map_err(err)?;
    let exists: bool = tx
        .query_row("SELECT 1 FROM accounts WHERE id = ?1", [account.0], |_| {
            Ok(())
        })
        .optional()
        .map_err(err)?
        .is_some();
    if !exists {
        return Ok(false);
    }
    let (supported, extensions, separator) = get(&tx, account)?.map_or_else(
        || (true, Vec::new(), DEFAULT_FOLDER_SEPARATOR.to_owned()),
        |s| (s.supported, s.extensions, s.folder_separator),
    );
    replace(
        &tx,
        account,
        supported,
        &extensions,
        &separator,
        &RulesScript::Own(set.clone()),
    )?;
    // The last save wins; an attempt in flight finishes first because the
    // runner handles operations in order.
    tx.execute(
        "DELETE FROM operations WHERE account_id = ?1 AND kind = ?2 AND state IN (?3, ?4)",
        params![account.0, SET, PENDING, FAILED],
    )
    .map_err(err)?;
    tx.execute(
        "INSERT INTO operations (account_id, kind, args_json, state, next_attempt_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            account.0,
            SET,
            operation_args(set, replace_foreign).to_string(),
            PENDING,
            now
        ],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;

    #[test]
    fn a_table_from_before_the_separator_gains_it_with_slash() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE accounts (id INTEGER PRIMARY KEY);
             INSERT INTO accounts (id) VALUES (1);
             CREATE TABLE rules (
                 account_id      INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
                 supported       INTEGER NOT NULL,
                 extensions_json TEXT NOT NULL DEFAULT '[]',
                 kind            TEXT NOT NULL DEFAULT 'none',
                 rules_json      TEXT,
                 foreign_name    TEXT,
                 foreign_text    TEXT
             );
             INSERT INTO rules (account_id, supported) VALUES (1, 1);",
        )
        .unwrap();
        upgrade(&conn).unwrap();
        // Twice is harmless.
        upgrade(&conn).unwrap();
        let state = get(&conn, AccountId(1)).unwrap().unwrap();
        assert_eq!(state.folder_separator, "/");
        replace(&conn, AccountId(1), true, &[], ".", &RulesScript::None).unwrap();
        assert_eq!(
            get(&conn, AccountId(1)).unwrap().unwrap().folder_separator,
            "."
        );
    }
}
