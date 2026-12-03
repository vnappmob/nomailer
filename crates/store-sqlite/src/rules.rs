//! Rules as Sieve: the script in effect and the queued change (cards p2-03,
//! p5-09).
//!
//! See the architecture document, "P2: rules as Sieve" and "Rules kept in
//! step with webmail". The table is created when the store opens, outside
//! the numbered migrations. Rows and queued saves written before D72 are
//! still read.

use nomailer_core::model::{
    AccountId, ArrivalState, OperationKind, RulesSave, RulesScript, RulesState,
};
use nomailer_core::rules::script::{Blocked, Row, RulesEdit, from_rule_set};
use nomailer_core::rules::{
    Condition, DEFAULT_FOLDER_SEPARATOR, Disposition, Field, Rule, RuleSet, legacy_text,
};
use nomailer_core::rules_sync::RULES_SCRIPT;
use nomailer_core::shell::persistence::StoreError;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::Value;

use crate::err;

pub const SET: &str = "set_rules";

const PENDING: &str = "pending";
const FAILED: &str = "failed";

const NONE: &str = "none";
/// Before D72: nomailer's own script, kept as its rule set.
const OWN: &str = "own";
/// Before D72: another program's active script.
const FOREIGN: &str = "foreign";
const SCRIPT: &str = "script";
const RESERVED: &str = "reserved";
/// Rules that run on this computer (card p6-02, D73); `foreign_name` and
/// `foreign_text` hold the server's active script when it could be read.
const LOCAL: &str = "local";
/// Local rules that apply on arrival, through the queue (card p5-14, D82).
const LOCAL_ARRIVAL: &str = "local-arrival";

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
CREATE TABLE IF NOT EXISTS local_rules (
    account_id INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    text       TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS rules_arrival (
    account_id INTEGER PRIMARY KEY REFERENCES accounts(id) ON DELETE CASCADE,
    epoch      TEXT NOT NULL,
    mark       INTEGER NOT NULL,
    at         INTEGER NOT NULL
);
";

/// Adds the columns a table created before cards p5-08 and p5-09 lacks.
pub fn upgrade(conn: &Connection) -> Result<(), StoreError> {
    for (column, definition) in [
        ("folder_separator", "TEXT NOT NULL DEFAULT '/'"),
        ("active", "INTEGER NOT NULL DEFAULT 1"),
        ("ours_text", "TEXT"),
    ] {
        let present: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM pragma_table_info('rules') WHERE name = ?1",
                [column],
                |r| r.get(0),
            )
            .map_err(err)?;
        if !present {
            conn.execute(
                &format!("ALTER TABLE rules ADD COLUMN {column} {definition}"),
                [],
            )
            .map_err(err)?;
        }
    }
    Ok(())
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
pub fn operation_args(save: &RulesSave) -> Value {
    nomailer_core::rules::json::save_json(save)
}

/// Reads the arguments written by [`operation_args`], or by p2-03 (the rule
/// set and the agreement to replace another script), which become a save
/// with p2-03's rule.
pub fn parse_operation(args: &Value) -> Option<OperationKind> {
    if let Some(save) = nomailer_core::rules::json::save_from_json(args) {
        return Some(OperationKind::SetRules {
            save: Box::new(save),
        });
    }
    let set = parse_rules(args.get("rules")?)?;
    let replace = args.get("replaceForeign")?.as_bool()?;
    let save = RulesSave {
        script: RULES_SCRIPT.into(),
        active_before: None,
        activate: true,
        expected: None,
        base: String::new(),
        edit: RulesEdit {
            rows: set
                .rules
                .iter()
                .map(|r| Row::Rule {
                    block: None,
                    rule: r.clone(),
                })
                .collect(),
            blocked: (!set.blocked.is_empty()).then(|| Blocked {
                addresses: set.blocked.clone(),
                junk: set.junk.clone(),
            }),
        },
        text: from_rule_set(&set),
        legacy: Some(replace),
    };
    Some(OperationKind::SetRules {
        save: Box::new(save),
    })
}

pub fn get(conn: &Connection, account: AccountId) -> Result<Option<RulesState>, StoreError> {
    let row = conn
        .query_row(
            "SELECT supported, extensions_json, kind, rules_json, foreign_name, foreign_text,
                    folder_separator, active, ours_text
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
                    r.get::<_, i64>(7)? != 0,
                    r.get::<_, Option<String>>(8)?,
                ))
            },
        )
        .optional()
        .map_err(err)?;
    let Some((supported, extensions, kind, rules, name, text, folder_separator, active, ours)) =
        row
    else {
        return Ok(None);
    };
    let extensions: Vec<String> = serde_json::from_str(&extensions).map_err(err)?;
    let script = match kind.as_str() {
        OWN => RulesScript::Script {
            name: RULES_SCRIPT.into(),
            text: legacy_text(
                &rules
                    .and_then(|j| serde_json::from_str::<Value>(&j).ok())
                    .and_then(|v| parse_rules(&v))
                    .ok_or_else(|| StoreError("stored rules are unreadable".into()))?,
            ),
            active: true,
        },
        FOREIGN => RulesScript::Script {
            name: name.unwrap_or_default(),
            text: text.unwrap_or_default(),
            active: true,
        },
        SCRIPT => RulesScript::Script {
            name: name.unwrap_or_default(),
            text: text.unwrap_or_default(),
            active,
        },
        RESERVED => RulesScript::Reserved {
            name: name.unwrap_or_default(),
            text: text.unwrap_or_default(),
            ours,
        },
        LOCAL | LOCAL_ARRIVAL => RulesScript::Local {
            server: name.zip(text),
            arrival: kind == LOCAL_ARRIVAL,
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
    let (kind, name, text, active, ours) = match script {
        RulesScript::None => (NONE, None, None, false, None),
        RulesScript::Script { name, text, active } => (
            SCRIPT,
            Some(name.as_str()),
            Some(text.as_str()),
            *active,
            None,
        ),
        RulesScript::Reserved { name, text, ours } => (
            RESERVED,
            Some(name.as_str()),
            Some(text.as_str()),
            true,
            ours.as_deref(),
        ),
        RulesScript::Local { server, arrival } => (
            if *arrival { LOCAL_ARRIVAL } else { LOCAL },
            server.as_ref().map(|(n, _)| n.as_str()),
            server.as_ref().map(|(_, t)| t.as_str()),
            true,
            None,
        ),
    };
    conn.execute(
        "INSERT INTO rules
             (account_id, supported, extensions_json, kind, rules_json, foreign_name, foreign_text,
              folder_separator, active, ours_text)
         VALUES (?1, ?2, ?3, ?4, NULL, ?5, ?6, ?7, ?8, ?9)
         ON CONFLICT(account_id) DO UPDATE SET
             supported = excluded.supported, extensions_json = excluded.extensions_json,
             kind = excluded.kind, rules_json = NULL,
             foreign_name = excluded.foreign_name, foreign_text = excluded.foreign_text,
             folder_separator = excluded.folder_separator, active = excluded.active,
             ours_text = excluded.ours_text",
        params![
            account.0,
            i64::from(supported),
            serde_json::to_string(extensions).map_err(err)?,
            kind,
            name,
            text,
            folder_separator,
            i64::from(active),
            ours
        ],
    )
    .map_err(err)?;
    Ok(())
}

pub fn queue(
    conn: &mut Connection,
    account: AccountId,
    save: &RulesSave,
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
        &RulesScript::Script {
            name: save.script.clone(),
            text: save.text.clone(),
            active: true,
        },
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
            operation_args(save).to_string(),
            PENDING,
            now
        ],
    )
    .map_err(err)?;
    tx.commit().map_err(err)?;
    Ok(true)
}

/// The text of the account's local rules (card p6-02, D73).
pub fn local(conn: &Connection, account: AccountId) -> Result<Option<String>, StoreError> {
    conn.query_row(
        "SELECT text FROM local_rules WHERE account_id = ?1",
        [account.0],
        |r| r.get(0),
    )
    .optional()
    .map_err(err)
}

/// Stores the text of the account's local rules; false if the account
/// does not exist.
pub fn set_local(conn: &Connection, account: AccountId, text: &str) -> Result<bool, StoreError> {
    let changed = conn
        .execute(
            "INSERT INTO local_rules (account_id, text)
             SELECT id, ?2 FROM accounts WHERE id = ?1
             ON CONFLICT(account_id) DO UPDATE SET text = excluded.text",
            params![account.0, text],
        )
        .map_err(err)?;
    Ok(changed > 0)
}

/// The account's arrival mark (card p5-14, D82).
pub fn arrival(conn: &Connection, account: AccountId) -> Result<Option<ArrivalState>, StoreError> {
    conn.query_row(
        "SELECT epoch, mark, at FROM rules_arrival WHERE account_id = ?1",
        [account.0],
        |r| {
            Ok(ArrivalState {
                epoch: r.get(0)?,
                mark: u64::try_from(r.get::<_, i64>(1)?).unwrap_or(0),
                at: r.get(2)?,
            })
        },
    )
    .optional()
    .map_err(err)
}

/// Records or drops the account's arrival mark; false if the account does
/// not exist.
pub fn set_arrival(
    conn: &Connection,
    account: AccountId,
    state: Option<&ArrivalState>,
) -> Result<bool, StoreError> {
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM accounts WHERE id = ?1)",
            [account.0],
            |r| r.get(0),
        )
        .map_err(err)?;
    if !exists {
        return Ok(false);
    }
    match state {
        Some(state) => conn.execute(
            "INSERT INTO rules_arrival (account_id, epoch, mark, at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(account_id) DO UPDATE SET
                 epoch = excluded.epoch, mark = excluded.mark, at = excluded.at",
            params![
                account.0,
                state.epoch,
                i64::try_from(state.mark).unwrap_or(i64::MAX),
                state.at
            ],
        ),
        None => conn.execute(
            "DELETE FROM rules_arrival WHERE account_id = ?1",
            [account.0],
        ),
    }
    .map_err(err)?;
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
