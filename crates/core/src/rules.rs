//! Mail rules and their Sieve form.
//!
//! See the architecture document, "P2: rules as Sieve". Everything here is a
//! pure function: [`generate`] turns a [`RuleSet`] into a Sieve script (RFC
//! 5228 and the extensions the server advertises), and [`parse`] reads such a
//! script back. The script starts with a machine-readable header holding the
//! rule set; a script counts as ours only if the header parses and the body
//! is exactly what [`generate`] would write from it.

use std::collections::BTreeSet;

pub mod json;
pub mod local;
pub mod rebase;
pub mod script;
pub mod sieve;
pub mod webmail;

use serde_json::{Map, Value, json};

use crate::backend::mail::{EmailAddress, Keyword, MailboxRole};
use crate::model::{EmailId, Mailbox};

/// First line of every script nomailer writes.
const BANNER: &str = "# nomailer-rules: generated; edit the rules in nomailer";
/// Prefix of the line that carries the rule set as one line of JSON.
const HEADER: &str = "# nomailer-rules-json: ";
/// Version of the JSON layout.
const VERSION: i64 = 1;

/// The message header a text condition looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Field {
    From,
    To,
    Cc,
    Subject,
}

impl Field {
    /// The header's name, which is also the name used in the stored JSON.
    #[must_use]
    pub fn header(self) -> &'static str {
        match self {
            Self::From => "from",
            Self::To => "to",
            Self::Cc => "cc",
            Self::Subject => "subject",
        }
    }

    fn from_header(name: &str) -> Option<Self> {
        [Self::From, Self::To, Self::Cc, Self::Subject]
            .into_iter()
            .find(|f| f.header() == name)
    }
}

/// One test on a message. All conditions of a rule must hold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Condition {
    /// The header contains the text, ignoring ASCII case.
    Contains {
        field: Field,
        text: String,
    },
    HasAttachment,
}

/// What happens to the message's place in the mailbox.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Disposition {
    /// Stays where it is.
    Keep,
    /// Moves to the folder, named as the server names it in Sieve.
    MoveTo(String),
    /// Moves to the Trash folder (named here, as the server names it).
    Delete(String),
}

/// One rule. Its actions run in a fixed order: mark as read, flag, move or
/// delete, stop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub name: String,
    pub enabled: bool,
    pub conditions: Vec<Condition>,
    pub mark_read: bool,
    pub flag: bool,
    pub disposition: Disposition,
    /// Later rules do not run on a message this rule matched.
    pub stop: bool,
}

/// The account's rules, in the order they run.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RuleSet {
    pub rules: Vec<Rule>,
    /// Blocked senders (card p4-19): addresses in lower case whose mail is
    /// filed into `junk` before any rule runs.
    pub blocked: Vec<String>,
    /// The path of the folder blocked mail is filed into, as rules name
    /// folders; used only while `blocked` is not empty.
    pub junk: String,
}

/// Most blocked senders.
pub const MAX_BLOCKED: usize = 500;

/// Checks an address for the blocked senders list and returns it in lower
/// case, trimmed.
///
/// # Errors
///
/// Fails when it is not one address: no single `@`, a space, a quote, a
/// backslash or a control character, or longer than 254 characters.
pub fn blocked_address(address: &str) -> Result<String, RuleError> {
    let a = address.trim().to_lowercase();
    let ok = a.len() <= 254
        && a.matches('@').count() == 1
        && !a.starts_with('@')
        && !a.ends_with('@')
        && !a
            .chars()
            .any(|c| c.is_control() || c.is_whitespace() || c == '"' || c == '\\');
    if ok {
        Ok(a)
    } else {
        Err(RuleError::Invalid(format!(
            "\"{}\" is not an email address that can be blocked.",
            address.trim()
        )))
    }
}

/// Why a rule set cannot be turned into a script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuleError {
    /// A rule is not usable; the text says what to fix.
    Invalid(String),
    /// The server does not offer the Sieve extension a rule needs.
    Unsupported(&'static str),
}

impl std::fmt::Display for RuleError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(text) => f.write_str(text),
            Self::Unsupported(ext) => write!(
                f,
                "The server does not support the Sieve extension \"{ext}\" that this rule needs."
            ),
        }
    }
}

impl std::error::Error for RuleError {}

/// What [`parse`] found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Parsed {
    /// Written by nomailer and not edited since.
    Own(RuleSet),
    /// Anything else: another program's script, or ours edited by hand.
    Foreign,
}

fn bad_text(text: &str) -> bool {
    text.chars().any(char::is_control)
}

fn check_line(what: &str, text: &str) -> Result<(), RuleError> {
    if text.trim().is_empty() {
        return Err(RuleError::Invalid(format!("{what} must not be empty.")));
    }
    if bad_text(text) {
        return Err(RuleError::Invalid(format!(
            "{what} must not contain line breaks or control characters."
        )));
    }
    Ok(())
}

/// Checks that every rule can be written as a script.
///
/// # Errors
///
/// Fails on an empty or multi-line name, text or folder, and on a rule that
/// does nothing.
pub fn validate(set: &RuleSet) -> Result<(), RuleError> {
    if set.blocked.len() > MAX_BLOCKED {
        return Err(RuleError::Invalid(format!(
            "At most {MAX_BLOCKED} senders can be blocked."
        )));
    }
    for a in &set.blocked {
        if blocked_address(a)? != *a {
            return Err(RuleError::Invalid(
                "A blocked address must be in lower case.".into(),
            ));
        }
    }
    if !set.blocked.is_empty() {
        check_line("The folder for blocked senders", &set.junk)?;
    }
    for rule in &set.rules {
        check_line("A rule name", &rule.name)?;
        let name = &rule.name;
        for condition in &rule.conditions {
            if let Condition::Contains { text, .. } = condition {
                check_line(&format!("A condition of the rule \"{name}\""), text)?;
            }
        }
        if let Disposition::MoveTo(folder) | Disposition::Delete(folder) = &rule.disposition {
            check_line(&format!("The folder of the rule \"{name}\""), folder)?;
        }
        if !rule.mark_read && !rule.flag && rule.disposition == Disposition::Keep && !rule.stop {
            return Err(RuleError::Invalid(format!(
                "The rule \"{name}\" does nothing. Choose at least one action."
            )));
        }
    }
    Ok(())
}

/// The Sieve extensions the enabled rules need, without duplicates.
#[must_use]
pub fn required_extensions(set: &RuleSet) -> Vec<&'static str> {
    let mut need = Vec::new();
    let mut add = |ext: &'static str| {
        if !need.contains(&ext) {
            need.push(ext);
        }
    };
    if !set.blocked.is_empty() {
        add("fileinto");
    }
    for rule in set.rules.iter().filter(|r| r.enabled) {
        if rule.mark_read || rule.flag {
            add("imap4flags");
        }
        if matches!(
            rule.disposition,
            Disposition::MoveTo(_) | Disposition::Delete(_)
        ) {
            add("fileinto");
        }
        if rule.conditions.contains(&Condition::HasAttachment) {
            add("mime");
        }
    }
    need
}

/// A Sieve quoted string (RFC 5228 section 2.4.2). Only `\` and `"` need
/// escaping; [`validate`] has already rejected line breaks.
fn quoted(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

fn test(condition: &Condition) -> String {
    match condition {
        Condition::Contains { field, text } => {
            format!(
                "header :contains {} {}",
                quoted(field.header()),
                quoted(text)
            )
        }
        Condition::HasAttachment => {
            r#"header :mime :anychild :contains "content-disposition" "attachment""#.to_owned()
        }
    }
}

fn header_json(set: &RuleSet) -> String {
    let rules: Vec<Value> = set
        .rules
        .iter()
        .map(|r| {
            let conditions: Vec<Value> = r
                .conditions
                .iter()
                .map(|c| match c {
                    Condition::Contains { field, text } => {
                        json!({ "type": field.header(), "text": text })
                    }
                    Condition::HasAttachment => json!({ "type": "attachment" }),
                })
                .collect();
            let then = match &r.disposition {
                Disposition::Keep => Value::Null,
                Disposition::MoveTo(f) => json!({ "move": f }),
                Disposition::Delete(f) => json!({ "delete": f }),
            };
            json!({
                "name": r.name, "enabled": r.enabled, "if": conditions,
                "markRead": r.mark_read, "flag": r.flag, "then": then, "stop": r.stop,
            })
        })
        .collect();
    if set.blocked.is_empty() {
        // Exactly what earlier versions wrote.
        json!({ "v": VERSION, "rules": rules }).to_string()
    } else {
        json!({ "v": VERSION, "rules": rules, "blocked": set.blocked, "junk": set.junk })
            .to_string()
    }
}

/// The script text without checking the server's extensions.
fn render(set: &RuleSet) -> String {
    let mut out = String::new();
    let mut line = |text: &str| {
        out.push_str(text);
        out.push_str("\r\n");
    };
    line(BANNER);
    line(&format!("{HEADER}{}", header_json(set)));
    let need = required_extensions(set);
    if !need.is_empty() {
        let list: Vec<String> = need.iter().map(|e| quoted(e)).collect();
        line(&format!("require [{}];", list.join(", ")));
    }
    if !set.blocked.is_empty() {
        let list: Vec<String> = set.blocked.iter().map(|a| quoted(a)).collect();
        line("");
        line("# blocked senders");
        line(&format!(
            "if address :all :is \"from\" [{}] {{",
            list.join(", ")
        ));
        line(&format!("    fileinto {};", quoted(&set.junk)));
        line("    stop;");
        line("}");
    }
    for rule in set.rules.iter().filter(|r| r.enabled) {
        line("");
        line(&format!("# rule: {}", rule.name));
        let opening = match rule.conditions.as_slice() {
            [] => "if true {".to_owned(),
            [one] => format!("if {} {{", test(one)),
            many => {
                let tests: Vec<String> = many.iter().map(test).collect();
                format!("if allof ({}) {{", tests.join(", "))
            }
        };
        line(&opening);
        if rule.mark_read {
            line(r#"    addflag "\\Seen";"#);
        }
        if rule.flag {
            line(r#"    addflag "\\Flagged";"#);
        }
        match &rule.disposition {
            Disposition::Keep => {}
            Disposition::MoveTo(f) | Disposition::Delete(f) => {
                line(&format!("    fileinto {};", quoted(f)));
            }
        }
        if rule.stop {
            line("    stop;");
        }
        line("}");
    }
    out
}

/// The script p2-03 wrote for a rule set, without checks: how an earlier
/// store row is turned back into the script it described (D72).
#[must_use]
pub fn legacy_text(set: &RuleSet) -> String {
    render(set)
}

/// Writes the rule set as a Sieve script, with CRLF line ends.
///
/// `extensions` are the extensions the server advertises (RFC 9661
/// `sieveExtensions`).
///
/// # Errors
///
/// Fails if a rule is not usable ([`validate`]) or needs an extension the
/// server does not list.
pub fn generate(set: &RuleSet, extensions: &[String]) -> Result<String, RuleError> {
    validate(set)?;
    for ext in required_extensions(set) {
        if !extensions.iter().any(|e| e == ext) {
            return Err(RuleError::Unsupported(ext));
        }
    }
    Ok(render(set))
}

/// What separates folder names in a rule's path when the server does not
/// say: the name the JMAP reference server uses in Sieve.
pub const DEFAULT_FOLDER_SEPARATOR: &str = "/";

/// A folder as a rule names it: the folder names from the top of the tree
/// down, joined by the server's separator, with the folder's role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderPath {
    pub path: String,
    pub role: Option<MailboxRole>,
}

/// The path of every folder, in the order given, with `separator` between
/// the names of nested folders: an IMAP server's hierarchy delimiter, which
/// makes the path the folder's full mailbox name (card p5-08), or
/// [`DEFAULT_FOLDER_SEPARATOR`]. Whether a JMAP server writes a nested
/// folder in Sieve with `/` is unverified; top-level folders are the same
/// everywhere.
#[must_use]
pub fn folder_paths(mailboxes: &[Mailbox], separator: &str) -> Vec<FolderPath> {
    mailboxes
        .iter()
        .map(|m| {
            let mut names = vec![m.name.as_str()];
            let mut parent = m.parent.as_ref();
            // The depth bound guards against a server that sent a cycle.
            while let Some(id) = parent.filter(|_| names.len() < 32) {
                let Some(p) = mailboxes.iter().find(|x| &x.remote_id == id) else {
                    break;
                };
                names.push(p.name.as_str());
                parent = p.parent.as_ref();
            }
            names.reverse();
            FolderPath {
                path: names.join(separator),
                role: m.role,
            }
        })
        .collect()
}

fn parse_condition(value: &Value) -> Option<Condition> {
    let kind = value.get("type")?.as_str()?;
    if kind == "attachment" {
        return Some(Condition::HasAttachment);
    }
    Some(Condition::Contains {
        field: Field::from_header(kind)?,
        text: value.get("text")?.as_str()?.to_owned(),
    })
}

fn parse_rule(value: &Value) -> Option<Rule> {
    let then = value.get("then")?;
    let disposition = if then.is_null() {
        Disposition::Keep
    } else if let Some(f) = then.get("move") {
        Disposition::MoveTo(f.as_str()?.to_owned())
    } else {
        Disposition::Delete(then.get("delete")?.as_str()?.to_owned())
    };
    Some(Rule {
        name: value.get("name")?.as_str()?.to_owned(),
        enabled: value.get("enabled")?.as_bool()?,
        conditions: value
            .get("if")?
            .as_array()?
            .iter()
            .map(parse_condition)
            .collect::<Option<_>>()?,
        mark_read: value.get("markRead")?.as_bool()?,
        flag: value.get("flag")?.as_bool()?,
        disposition,
        stop: value.get("stop")?.as_bool()?,
    })
}

fn parse_header(json: &str) -> Option<RuleSet> {
    let value: Value = serde_json::from_str(json).ok()?;
    let object: &Map<String, Value> = value.as_object()?;
    if object.get("v")?.as_i64()? != VERSION {
        return None;
    }
    let rules = object
        .get("rules")?
        .as_array()?
        .iter()
        .map(parse_rule)
        .collect::<Option<_>>()?;
    let blocked = match object.get("blocked") {
        Some(list) => list
            .as_array()?
            .iter()
            .map(|a| a.as_str().map(str::to_owned))
            .collect::<Option<_>>()?,
        None => Vec::new(),
    };
    let junk = match object.get("junk") {
        Some(j) => j.as_str()?.to_owned(),
        None => String::new(),
    };
    Some(RuleSet {
        rules,
        blocked,
        junk,
    })
}

/// The script with LF line ends and without the JSON line, so the
/// comparison does not depend on how a JSON library orders keys.
fn body(text: &str) -> String {
    text.replace("\r\n", "\n")
        .lines()
        .filter(|l| !l.starts_with(HEADER))
        .collect::<Vec<_>>()
        .join("\n")
        .trim_end()
        .to_owned()
}

/// Reads a script the server holds. It is [`Parsed::Own`] only when the
/// header parses and the rest of the script is what [`generate`] writes for
/// that rule set, so a script someone edited is never mistaken for ours and
/// overwritten silently.
#[must_use]
pub fn parse(script: &str) -> Parsed {
    let normalized = script.replace("\r\n", "\n");
    let Some(json) = normalized.lines().find_map(|l| l.strip_prefix(HEADER)) else {
        return Parsed::Foreign;
    };
    match parse_header(json) {
        Some(set) if validate(&set).is_ok() && body(&render(&set)) == body(script) => {
            Parsed::Own(set)
        }
        _ => Parsed::Foreign,
    }
}

// ---- running a rule on stored mail (card p2-23) ---------------------------------

/// What a rule can look at on a message that is already in the store. The
/// store keeps no `Cc` header, so a rule with a `Cc` condition cannot be run
/// on stored mail (see [`runnable_on_stored`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Candidate {
    pub id: EmailId,
    pub from: Vec<EmailAddress>,
    pub to: Vec<EmailAddress>,
    pub subject: String,
    pub has_attachment: bool,
    pub keywords: BTreeSet<Keyword>,
}

/// Whether the rule can be tested against stored mail; the error says why not.
///
/// # Errors
///
/// Fails when a condition looks at a header the store does not keep.
pub fn runnable_on_stored(rule: &Rule) -> Result<(), String> {
    if rule.conditions.iter().any(|c| {
        matches!(
            c,
            Condition::Contains {
                field: Field::Cc,
                ..
            }
        )
    }) {
        return Err(
            "This rule looks at Cc, which NoMailer does not keep with stored messages, so it cannot be run on them. The server still applies it to new mail."
                .into(),
        );
    }
    Ok(())
}

pub(crate) fn address_header(list: &[EmailAddress]) -> String {
    list.iter()
        .map(|a| match a.name.as_deref().filter(|n| !n.is_empty()) {
            Some(name) => format!("{name} <{}>", a.email),
            None => a.email.clone(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// True when every condition holds, as the server's script would decide it:
/// a header contains the text ignoring ASCII case. A rule that is off, or one
/// that looks at `Cc`, matches nothing.
#[must_use]
pub fn matches(rule: &Rule, message: &Candidate) -> bool {
    if !rule.enabled || runnable_on_stored(rule).is_err() {
        return false;
    }
    rule.conditions.iter().all(|c| match c {
        Condition::HasAttachment => message.has_attachment,
        Condition::Contains { field, text } => {
            let value = match field {
                Field::From => address_header(&message.from),
                Field::To => address_header(&message.to),
                Field::Subject => message.subject.clone(),
                Field::Cc => return false,
            };
            value
                .to_ascii_lowercase()
                .contains(&text.to_ascii_lowercase())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn exts(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    fn all() -> Vec<String> {
        exts(&["fileinto", "imap4flags", "mime"])
    }

    fn rule(name: &str) -> Rule {
        Rule {
            name: name.into(),
            enabled: true,
            conditions: vec![Condition::Contains {
                field: Field::Subject,
                text: "[rule-test]".into(),
            }],
            mark_read: false,
            flag: false,
            disposition: Disposition::MoveTo("Test".into()),
            stop: false,
        }
    }

    fn set(rules: Vec<Rule>) -> RuleSet {
        RuleSet {
            rules,
            ..RuleSet::default()
        }
    }

    #[test]
    fn a_move_rule_becomes_fileinto() {
        let script = generate(&set(vec![rule("Test")]), &all()).unwrap();
        let expected = [
            BANNER,
            &format!("{HEADER}{}", header_json(&set(vec![rule("Test")]))),
            "require [\"fileinto\"];",
            "",
            "# rule: Test",
            "if header :contains \"subject\" \"[rule-test]\" {",
            "    fileinto \"Test\";",
            "}",
            "",
        ]
        .join("\r\n");
        assert_eq!(script, expected);
    }

    #[test]
    fn every_condition_and_action_is_written_in_order() {
        let mut r = rule("All");
        r.conditions = vec![
            Condition::Contains {
                field: Field::From,
                text: "a@example.test".into(),
            },
            Condition::Contains {
                field: Field::To,
                text: "b".into(),
            },
            Condition::Contains {
                field: Field::Cc,
                text: "c".into(),
            },
            Condition::HasAttachment,
        ];
        r.mark_read = true;
        r.flag = true;
        r.stop = true;
        let script = generate(&set(vec![r]), &all()).unwrap();
        assert!(script.contains("require [\"imap4flags\", \"fileinto\", \"mime\"];"));
        assert!(script.contains(
            "if allof (header :contains \"from\" \"a@example.test\", \
             header :contains \"to\" \"b\", header :contains \"cc\" \"c\", \
             header :mime :anychild :contains \"content-disposition\" \"attachment\") {"
        ));
        let body = script.split("allof").nth(1).unwrap();
        let order: Vec<usize> = ["\\\\Seen", "\\\\Flagged", "fileinto", "stop;"]
            .iter()
            .map(|n| body.find(n).unwrap())
            .collect();
        assert!(order.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn delete_files_into_the_named_trash() {
        let mut r = rule("Bin");
        r.disposition = Disposition::Delete("Deleted Items".into());
        let script = generate(&set(vec![r]), &all()).unwrap();
        assert!(script.contains("    fileinto \"Deleted Items\";"));
    }

    #[test]
    fn no_condition_matches_every_message() {
        let mut r = rule("Everything");
        r.conditions.clear();
        let script = generate(&set(vec![r]), &all()).unwrap();
        assert!(script.contains("if true {"));
    }

    #[test]
    fn disabled_rules_stay_in_the_header_but_not_in_the_body() {
        let mut off = rule("Off");
        off.enabled = false;
        off.conditions = vec![Condition::HasAttachment];
        let rules = set(vec![off, rule("On")]);
        let script = generate(&rules, &exts(&["fileinto"])).unwrap();
        assert!(!script.contains("# rule: Off"));
        assert!(!script.contains("mime"));
        assert!(script.contains("# rule: On"));
        assert_eq!(parse(&script), Parsed::Own(rules));
    }

    #[test]
    fn an_empty_set_is_a_valid_script() {
        let script = generate(&RuleSet::default(), &[]).unwrap();
        assert!(!script.contains("require"));
        assert_eq!(parse(&script), Parsed::Own(RuleSet::default()));
    }

    #[test]
    fn text_cannot_leave_its_string() {
        let mut r = rule("Quote");
        r.conditions = vec![Condition::Contains {
            field: Field::Subject,
            text: r#"x" ) { discard; } if header :is "a" "b\"#.into(),
        }];
        let script = generate(&set(vec![r]), &all()).unwrap();
        assert!(script.contains(
            r#"header :contains "subject" "x\" ) { discard; } if header :is \"a\" \"b\\""#
        ));
        assert_eq!(script.matches("discard").count(), 2); // body and header only
    }

    #[test]
    fn line_breaks_are_refused() {
        let mut r = rule("Break");
        r.conditions = vec![Condition::Contains {
            field: Field::From,
            text: "a\r\nstop;".into(),
        }];
        assert!(matches!(
            generate(&set(vec![r]), &all()),
            Err(RuleError::Invalid(_))
        ));
        let mut r = rule("Name\nwith break");
        assert!(validate(&set(vec![r.clone()])).is_err());
        r.name = "ok".into();
        r.disposition = Disposition::MoveTo("a\nb".into());
        assert!(validate(&set(vec![r])).is_err());
    }

    #[test]
    fn empty_text_and_idle_rules_are_refused() {
        let mut r = rule("Empty");
        r.conditions = vec![Condition::Contains {
            field: Field::From,
            text: "  ".into(),
        }];
        assert!(validate(&set(vec![r])).is_err());
        let mut idle = rule("Idle");
        idle.disposition = Disposition::Keep;
        assert!(validate(&set(vec![idle.clone()])).is_err());
        idle.stop = true;
        assert!(validate(&set(vec![idle])).is_ok());
    }

    #[test]
    fn a_missing_extension_is_named() {
        let mut r = rule("Att");
        r.conditions = vec![Condition::HasAttachment];
        assert_eq!(
            generate(&set(vec![r]), &exts(&["fileinto"])),
            Err(RuleError::Unsupported("mime"))
        );
        assert_eq!(
            generate(&set(vec![rule("x")]), &[]),
            Err(RuleError::Unsupported("fileinto"))
        );
    }

    #[test]
    fn blocked_senders_come_first_and_round_trip() {
        let mut rules = set(vec![rule("One")]);
        let plain = generate(&rules, &all()).unwrap();
        assert!(!plain.contains("blocked"));
        rules.blocked = vec!["a@example.org".into(), "b\u{e9}@example.net".into()];
        rules.junk = "Junk Email".into();
        let script = generate(&rules, &all()).unwrap();
        let block = script.find("# blocked senders").unwrap();
        assert!(block < script.find("# rule: One").unwrap());
        assert!(script.contains(
            "if address :all :is \"from\" [\"a@example.org\", \"b\u{e9}@example.net\"] {\r\n    fileinto \"Junk Email\";\r\n    stop;\r\n}"
        ));
        assert_eq!(parse(&script), Parsed::Own(rules.clone()));
        // A list needs fileinto even without rules.
        let only = RuleSet {
            rules: Vec::new(),
            ..rules
        };
        assert_eq!(
            generate(&only, &exts(&[])),
            Err(RuleError::Unsupported("fileinto"))
        );
    }

    #[test]
    fn blocked_addresses_are_checked() {
        assert_eq!(blocked_address(" A@Example.ORG ").unwrap(), "a@example.org");
        for bad in [
            "", "a", "@x", "a@", "a@b@c", "a b@c", "a\"@b", "a\\@b", "a\n@b",
        ] {
            assert!(blocked_address(bad).is_err(), "{bad:?}");
        }
        let mut s = set(Vec::new());
        s.blocked = vec!["Upper@example.org".into()];
        s.junk = "Junk".into();
        assert!(validate(&s).is_err());
        s.blocked = vec!["a@example.org".into()];
        s.junk = String::new();
        assert!(validate(&s).is_err());
    }

    #[test]
    fn rules_round_trip_through_the_script() {
        let mut a = rule("Größe \"quoted\" \\ rule");
        a.mark_read = true;
        a.flag = true;
        a.stop = true;
        a.conditions.push(Condition::HasAttachment);
        let mut b = rule("Second");
        b.disposition = Disposition::Delete("Trash".into());
        b.conditions.clear();
        let mut c = rule("Third");
        c.disposition = Disposition::Keep;
        c.flag = true;
        c.enabled = false;
        let rules = set(vec![a, b, c]);
        let script = generate(&rules, &all()).unwrap();
        assert_eq!(parse(&script), Parsed::Own(rules.clone()));
        // The server may hand back LF line ends or an extra final newline.
        assert_eq!(
            parse(&script.replace("\r\n", "\n")),
            Parsed::Own(rules.clone())
        );
        assert_eq!(parse(&format!("{script}\r\n\r\n")), Parsed::Own(rules));
    }

    #[test]
    fn a_hand_edited_script_is_foreign() {
        let script = generate(&set(vec![rule("Test")]), &all()).unwrap();
        let edited = script.replace("fileinto \"Test\"", "discard");
        assert_eq!(parse(&edited), Parsed::Foreign);
        let extra = format!("{script}keep;\r\n");
        assert_eq!(parse(&extra), Parsed::Foreign);
    }

    #[test]
    fn other_scripts_are_foreign() {
        assert_eq!(parse(""), Parsed::Foreign);
        assert_eq!(
            parse("require [\"fileinto\"];\r\nfileinto \"x\";\r\n"),
            Parsed::Foreign
        );
        assert_eq!(
            parse(&format!("{BANNER}\r\n{HEADER}not json\r\n")),
            Parsed::Foreign
        );
        assert_eq!(
            parse(&format!("{HEADER}{{\"v\":2,\"rules\":[]}}\r\n")),
            Parsed::Foreign
        );
        assert_eq!(parse(&format!("{HEADER}{{\"v\":1}}\r\n")), Parsed::Foreign);
    }

    fn mailbox(id: &str, name: &str, parent: Option<&str>, role: Option<MailboxRole>) -> Mailbox {
        use crate::backend::mail::RemoteMailboxId;
        use crate::model::{AccountId, MailboxId};
        Mailbox {
            access: None,
            id: MailboxId(1),
            account: AccountId(1),
            remote_id: RemoteMailboxId(id.into()),
            name: name.into(),
            parent: parent.map(|p| RemoteMailboxId(p.into())),
            role,
            total: None,
            unread: None,
            list_before: None,
            list_complete: false,
            backfill_cursor: None,
            backfill_done: false,
            local: false,
            local_role: None,
        }
    }

    #[test]
    fn folder_paths_follow_the_tree() {
        let boxes = [
            mailbox("a", "Inbox", None, Some(MailboxRole::Inbox)),
            mailbox("b", "Projects", None, None),
            mailbox("c", "2027", Some("b"), None),
            mailbox("d", "Trash", None, Some(MailboxRole::Trash)),
            // A cycle from a faulty server must not hang.
            mailbox("x", "X", Some("y"), None),
            mailbox("y", "Y", Some("x"), None),
        ];
        let paths = folder_paths(&boxes, DEFAULT_FOLDER_SEPARATOR);
        assert_eq!(paths[2].path, "Projects/2027");
        assert_eq!(paths[3].role, Some(MailboxRole::Trash));
        assert_eq!(paths[1].path, "Projects");
        assert!(paths[4].path.ends_with("/X"));
        // An IMAP server's delimiter makes the path the full mailbox name.
        let dotted = folder_paths(&boxes, ".");
        assert_eq!(dotted[2].path, "Projects.2027");
        assert_eq!(dotted[1].path, "Projects");
    }

    #[test]
    fn the_server_vacation_script_is_foreign() {
        let script = "require [\"vacation\", \"relational\", \"date\"];\r\n\r\n\
                      vacation :mime \"Content-Type: text/plain\r\n\r\nI am away.\";\r\n";
        assert_eq!(parse(script), Parsed::Foreign);
    }
}
