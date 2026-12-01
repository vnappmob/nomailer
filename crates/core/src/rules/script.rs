//! The account's Sieve script as an ordered list of blocks (card p5-09,
//! D72). See the architecture document, "Rules kept in step with webmail".
//!
//! [`Script::parse`] splits any script into blocks whose texts, joined,
//! are the script byte for byte. A block is one top-level command with the
//! blank lines and comments before it and the rest of its last line. Rules
//! that fit [`Rule`] are editable; every other block is kept verbatim.
//! [`Script::apply`] writes an edited list of rules back: unchanged blocks
//! keep their bytes, edited and new rules are written in the format of
//! Roundcube's managesieve plugin, so webmail reads them by name.

use std::collections::BTreeSet;

use super::sieve::{self, Arg, Command, SyntaxError, Test, Tok, Token};
use super::{Condition, Disposition, Field, Rule, RuleError, RuleSet, check_line, validate};

/// The name Roundcube shows for the blocked-senders rule nomailer writes.
pub const BLOCKED_NAME: &str = "Blocked senders";
/// Most top-level commands the app edits; a longer script is read-only, so
/// matching rules when applying changes again stays quick.
pub const MAX_COMMANDS: usize = 1000;
/// The prefix of the comment line Roundcube reads a rule's name from.
const NAME_PREFIX: &str = "# rule:[";

/// A rule as the dialog shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleBlock {
    /// From the `# rule:[name]` comment before it.
    pub name: Option<String>,
    pub enabled: bool,
    /// The rule, when the editor can represent it.
    pub rule: Option<Rule>,
    /// What it does, in a line.
    pub summary: String,
    /// Why it is read-only.
    pub reason: Option<String>,
    /// The block's text with the switch flipped, when that can be written.
    pub toggled: Option<String>,
    /// Editable, and its text is not what nomailer writes for it: another
    /// program wrote it.
    pub foreign_text: bool,
    /// What the rule does that takes mail out of the Inbox, in a phrase
    /// ("move to Quotes", "delete for good", "forward to …"), whether it
    /// is on or off (card p6-02, D73).
    pub leaves_inbox: Option<String>,
    /// For a read-only rule, what the view shows (card ux-68).
    pub parts: Option<Box<RuleParts>>,
}

/// A read-only rule split for the view (card ux-68): what the editor can
/// show as settings, and the rest as the Sieve text of that part, verbatim.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuleParts {
    /// The conditions and actions the editor can show; empty when none.
    pub rule: Rule,
    /// Tests the editor cannot show, each as written.
    pub other_conditions: Vec<String>,
    /// Actions the editor cannot show, each as written.
    pub other_actions: Vec<String>,
    /// The whole command, when it is not one `if` with one block.
    pub whole: Option<String>,
    /// What a copy leaves out, in phrases ("forwarding to …").
    pub not_copied: Vec<String>,
}

impl RuleParts {
    /// The rule has a condition or an action a copy can keep.
    #[must_use]
    pub fn copyable(&self) -> bool {
        let r = &self.rule;
        !r.conditions.is_empty() || r.mark_read || r.flag || r.disposition != Disposition::Keep
    }
}

/// What a block is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Kind {
    /// `require` with its extensions; `lead` and `tail` are the text before
    /// and after the command.
    Require {
        extensions: BTreeSet<String>,
        lead: String,
        tail: String,
    },
    /// A command that is not a rule (`set`); kept in place.
    Other,
    Rule(RuleBlock),
    /// The blocked senders (card p4-19).
    Blocked {
        addresses: Vec<String>,
        junk: String,
    },
    /// White space and comments after the last command.
    Trailer,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Block {
    pub text: String,
    pub kind: Kind,
}

/// A parsed script.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Script {
    blocks: Vec<Block>,
    eol: &'static str,
}

/// One row of an edited rule list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Row {
    /// An existing rule, verbatim, switched on or off.
    Keep { block: usize, enabled: bool },
    /// A rule from the editor, replacing `block` or new.
    Rule { block: Option<usize>, rule: Rule },
}

/// Blocked senders and the folder their mail goes to.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Blocked {
    pub addresses: Vec<String>,
    pub junk: String,
}

/// The rules in their new order and, when it changed, the blocked list.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct RulesEdit {
    pub rows: Vec<Row>,
    pub blocked: Option<Blocked>,
}

/// What [`Script::write`] emits in the places rules had.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Out {
    /// A block of this script, flipped when `toggle`.
    Block { index: usize, toggle: bool },
    /// Text of a rule written anew, or taken from another script.
    Text(String),
}

/// A script and the text its blocks index into.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Loaded {
    pub script: Script,
    /// The text the blocks were parsed from: the script itself, or for an
    /// earlier `nomailer-rules` script (p2-03) its rules in the new format.
    pub base: String,
    pub legacy: bool,
}

/// Loads a script the server holds, reading the p2-03 format too.
///
/// # Errors
///
/// Fails when the script cannot be read; it is then read-only.
pub fn load(text: &str) -> Result<Loaded, SyntaxError> {
    if let super::Parsed::Own(set) = super::parse(text) {
        let base = from_rule_set(&set);
        return Ok(Loaded {
            script: Script::parse(&base)?,
            base,
            legacy: true,
        });
    }
    Ok(Loaded {
        script: Script::parse(text)?,
        base: text.to_owned(),
        legacy: false,
    })
}

/// A whole rule set in the new format, as a new script.
#[must_use]
pub fn from_rule_set(set: &RuleSet) -> String {
    let empty = Script {
        blocks: vec![Block {
            text: String::new(),
            kind: Kind::Trailer,
        }],
        eol: "\r\n",
    };
    let outs = set
        .rules
        .iter()
        .map(|r| Out::Text(render_rule(r, "\r\n")))
        .collect::<Vec<_>>();
    let blocked = (!set.blocked.is_empty()).then(|| Blocked {
        addresses: set.blocked.clone(),
        junk: set.junk.clone(),
    });
    let needs = needs_of(&set.rules, blocked.as_ref());
    empty.write(&outs, blocked.as_ref(), &needs)
}

fn is_blank(c: u8) -> bool {
    c == b' ' || c == b'\t'
}

/// Where a block that ends with the token ending at `end` stops: after the
/// rest of its line when that holds only blanks and a hash comment.
fn block_end(text: &str, end: usize) -> usize {
    let b = text.as_bytes();
    let mut j = end;
    while j < b.len() && is_blank(b[j]) {
        j += 1;
    }
    if b.get(j) == Some(&b'#') {
        j = text
            .get(j..)
            .and_then(|r| r.find('\n'))
            .map_or(b.len(), |k| j + k);
    }
    match b.get(j) {
        None => b.len(),
        Some(b'\n') => j + 1,
        Some(b'\r') if b.get(j + 1) == Some(&b'\n') => j + 2,
        Some(_) => end,
    }
}

/// The name from the last `# rule:[name]` line of a block's leading text.
fn rule_name(lead: &str) -> Option<String> {
    lead.lines().rev().find_map(|line| {
        let line = line.trim_start_matches([' ', '\t']).trim_end_matches('\r');
        let rest = line.strip_prefix(NAME_PREFIX)?;
        let close = rest.rfind(']')?;
        Some(rest[..close].to_owned())
    })
}

fn first_eol(text: &str) -> &'static str {
    match text.find('\n') {
        Some(i) if i > 0 && text.as_bytes()[i - 1] == b'\r' => "\r\n",
        Some(_) => "\n",
        None => "\r\n",
    }
}

impl Script {
    /// Splits a script into blocks.
    ///
    /// # Errors
    ///
    /// Fails when the script is too large or not Sieve the parser can read.
    pub fn parse(text: &str) -> Result<Self, SyntaxError> {
        let toks = sieve::lex(text)?;
        let commands = sieve::commands(&toks)?;
        if commands.len() > MAX_COMMANDS {
            return Err(SyntaxError::TooLarge);
        }
        let eol = first_eol(text);
        let mut blocks = Vec::with_capacity(commands.len() + 1);
        let mut at = 0;
        for c in &commands {
            let start = toks[c.first].start;
            let end = block_end(text, toks[c.last].end);
            let block_text = &text[at..end];
            let lead = &text[at..start];
            let kind = classify(text, &toks, c, lead, at, end, eol);
            blocks.push(Block {
                text: block_text.to_owned(),
                kind,
            });
            at = end;
        }
        blocks.push(Block {
            text: text[at..].to_owned(),
            kind: Kind::Trailer,
        });
        Ok(Self { blocks, eol })
    }

    #[must_use]
    pub fn blocks(&self) -> &[Block] {
        &self.blocks
    }

    /// The script's text: the blocks joined.
    #[must_use]
    pub fn text(&self) -> String {
        self.blocks.iter().map(|b| b.text.as_str()).collect()
    }

    /// The rules, with their block indices.
    pub fn rules(&self) -> impl Iterator<Item = (usize, &RuleBlock)> {
        self.blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match &b.kind {
                Kind::Rule(r) => Some((i, r)),
                _ => None,
            })
    }

    #[must_use]
    pub fn rule(&self, index: usize) -> Option<&RuleBlock> {
        match &self.blocks.get(index)?.kind {
            Kind::Rule(r) => Some(r),
            _ => None,
        }
    }

    /// The blocked senders, if the script has the block.
    #[must_use]
    pub fn blocked(&self) -> Option<Blocked> {
        self.blocks.iter().find_map(|b| match &b.kind {
            Kind::Blocked { addresses, junk } => Some(Blocked {
                addresses: addresses.clone(),
                junk: junk.clone(),
            }),
            _ => None,
        })
    }

    /// Every extension a `require` of the script names.
    #[must_use]
    pub fn required(&self) -> BTreeSet<String> {
        self.blocks
            .iter()
            .filter_map(|b| match &b.kind {
                Kind::Require { extensions, .. } => Some(extensions.iter().cloned()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[must_use]
    pub fn eol(&self) -> &'static str {
        self.eol
    }

    /// Writes the script with the rules of `edit`. `extensions` are the
    /// server's; `None` skips that check.
    ///
    /// # Errors
    ///
    /// Fails on a row that names no rule of this script or names one twice,
    /// a switch that cannot be written, a rule or blocked list that is not
    /// usable, or an extension the server lacks.
    pub fn apply(
        &self,
        edit: &RulesEdit,
        extensions: Option<&[String]>,
    ) -> Result<String, RuleError> {
        let mut seen = BTreeSet::new();
        let mut outs = Vec::with_capacity(edit.rows.len());
        let mut written = Vec::new();
        for row in &edit.rows {
            match row {
                Row::Keep { block, enabled } => {
                    let rule = self.rule(*block).ok_or_else(missing)?;
                    if !seen.insert(*block) {
                        return Err(missing());
                    }
                    let toggle = rule.enabled != *enabled;
                    if toggle && rule.toggled.is_none() {
                        return Err(RuleError::Invalid(format!(
                            "The rule \"{}\" cannot be switched on or off here. Change it in webmail.",
                            rule.name.as_deref().unwrap_or("Unnamed rule")
                        )));
                    }
                    outs.push(Out::Block {
                        index: *block,
                        toggle,
                    });
                }
                Row::Rule { block, rule } => {
                    if let Some(b) = block {
                        let old = self.rule(*b).ok_or_else(missing)?;
                        if !seen.insert(*b) {
                            return Err(missing());
                        }
                        if old.rule.as_ref().is_some_and(|o| same_rule(o, rule)) {
                            outs.push(Out::Block {
                                index: *b,
                                toggle: false,
                            });
                            continue;
                        }
                    }
                    validate(&RuleSet {
                        rules: vec![rule.clone()],
                        ..RuleSet::default()
                    })?;
                    outs.push(Out::Text(render_rule(rule, self.eol)));
                    written.push(rule.clone());
                }
            }
        }
        if let Some(blocked) = &edit.blocked {
            validate(&RuleSet {
                rules: Vec::new(),
                blocked: blocked.addresses.clone(),
                junk: blocked.junk.clone(),
            })?;
        }
        let needs = needs_of(&written, edit.blocked.as_ref());
        if let Some(server) = extensions {
            let have = self.required();
            for ext in &needs {
                if !have.contains(ext) && !server.iter().any(|e| e == ext) {
                    return Err(RuleError::Unsupported(ext_name(ext)));
                }
            }
        }
        Ok(self.write(&outs, edit.blocked.as_ref(), &needs))
    }

    /// Joins the blocks with `outs` in the places rules had and the blocked
    /// list replaced, adding to `require` what `needs` lacks.
    pub(crate) fn write(
        &self,
        outs: &[Out],
        blocked: Option<&Blocked>,
        needs: &BTreeSet<String>,
    ) -> String {
        let eol = self.eol;
        let slots: Vec<usize> = self
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b.kind, Kind::Rule(_)))
            .map(|(i, _)| i)
            .collect();
        let blocked_at = self
            .blocks
            .iter()
            .position(|b| matches!(b.kind, Kind::Blocked { .. }));
        let blocked_text = blocked
            .filter(|b| !b.addresses.is_empty())
            .map(|b| render_blocked(b, eol));
        // Where a blocked list goes when the script has none: before the
        // first rule, else before the trailer.
        let blocked_before = slots
            .first()
            .copied()
            .unwrap_or(self.blocks.len().saturating_sub(1));

        let missing: BTreeSet<String> = needs.difference(&self.required()).cloned().collect();
        let requires: Vec<usize> = self
            .blocks
            .iter()
            .enumerate()
            .filter(|(_, b)| matches!(b.kind, Kind::Require { .. }))
            .map(|(i, _)| i)
            .collect();

        let mut pieces: Vec<(Option<usize>, String)> = Vec::new();
        if !missing.is_empty() && requires.len() != 1 {
            pieces.push((None, require_line(&missing, eol)));
        }
        let mut next_out = 0;
        let mut emit_rules = |pieces: &mut Vec<(Option<usize>, String)>, all: bool| {
            let take = if all {
                outs.len()
            } else {
                (next_out + 1).min(outs.len())
            };
            while next_out < take {
                pieces.push(match &outs[next_out] {
                    Out::Block { index, toggle } => {
                        let b = &self.blocks[*index];
                        let text = match (&b.kind, toggle) {
                            (Kind::Rule(r), true) => {
                                r.toggled.clone().unwrap_or_else(|| b.text.clone())
                            }
                            _ => b.text.clone(),
                        };
                        (Some(*index), text)
                    }
                    Out::Text(t) => (None, t.clone()),
                });
                next_out += 1;
            }
        };
        for (i, block) in self.blocks.iter().enumerate() {
            if blocked_at.is_none()
                && i == blocked_before
                && let Some(t) = &blocked_text
            {
                pieces.push((None, t.clone()));
            }
            match &block.kind {
                Kind::Rule(_) => {
                    let last = slots.last() == Some(&i);
                    emit_rules(&mut pieces, last);
                }
                // Only the first blocked-senders rule is the list; another
                // one is kept as it is.
                Kind::Blocked { .. } if blocked_at != Some(i) => {
                    pieces.push((Some(i), block.text.clone()));
                }
                Kind::Blocked { .. } => match (&blocked_text, blocked) {
                    (Some(t), _) => pieces.push((None, t.clone())),
                    (None, Some(_)) => {}
                    (None, None) => pieces.push((Some(i), block.text.clone())),
                },
                Kind::Require {
                    extensions,
                    lead,
                    tail,
                } if !missing.is_empty() && requires.len() == 1 => {
                    let all: BTreeSet<String> = extensions.union(&missing).cloned().collect();
                    let line = require_line(&all, "");
                    pieces.push((None, format!("{lead}{line}{tail}")));
                }
                Kind::Trailer => {
                    if slots.is_empty() {
                        emit_rules(&mut pieces, true);
                    }
                    pieces.push((Some(i), block.text.clone()));
                }
                _ => pieces.push((Some(i), block.text.clone())),
            }
        }
        let mut out = String::new();
        let mut prev: Option<Option<usize>> = None;
        for (index, text) in pieces {
            if text.is_empty() {
                continue;
            }
            let adjacent = matches!((prev, index), (Some(Some(p)), Some(n)) if p + 1 == n);
            if !out.is_empty() && !out.ends_with('\n') && !adjacent {
                out.push_str(eol);
            }
            out.push_str(&text);
            prev = Some(index);
        }
        out
    }
}

/// Equal, with Delete and a move to the same folder counted as one: both
/// are written as `fileinto`.
#[must_use]
pub fn same_rule(a: &Rule, b: &Rule) -> bool {
    let plain = |r: &Rule| {
        let mut r = r.clone();
        if let Disposition::Delete(f) = r.disposition {
            r.disposition = Disposition::MoveTo(f);
        }
        r
    };
    plain(a) == plain(b)
}

fn missing() -> RuleError {
    RuleError::Invalid("The rules changed while they were being edited. Open Rules again.".into())
}

fn ext_name(ext: &str) -> &'static str {
    match ext {
        "fileinto" => "fileinto",
        "imap4flags" => "imap4flags",
        "mime" => "mime",
        _ => "sieve",
    }
}

/// The extensions rules written by nomailer need, disabled ones included:
/// a disabled rule's actions are still in the script.
pub(crate) fn needs_of(rules: &[Rule], blocked: Option<&Blocked>) -> BTreeSet<String> {
    let mut need = BTreeSet::new();
    if blocked.is_some_and(|b| !b.addresses.is_empty()) {
        need.insert("fileinto".to_owned());
    }
    for r in rules {
        if r.mark_read || r.flag {
            need.insert("imap4flags".to_owned());
        }
        if !matches!(r.disposition, Disposition::Keep) {
            need.insert("fileinto".to_owned());
        }
        if r.conditions.contains(&Condition::HasAttachment) {
            need.insert("mime".to_owned());
        }
    }
    need
}

/// `require ["a","b"];` as Roundcube writes it: sorted, no spaces.
fn require_line(exts: &BTreeSet<String>, eol: &str) -> String {
    let list: Vec<String> = exts.iter().map(|e| sieve::quote(e)).collect();
    format!("require [{}];{eol}", list.join(","))
}

fn test_text(c: &Condition) -> String {
    match c {
        Condition::Contains { field, text } => format!(
            "header :contains {} {}",
            sieve::quote(field.header()),
            sieve::quote(text)
        ),
        Condition::HasAttachment => {
            r#"header :mime :anychild :contains "content-disposition" "attachment""#.to_owned()
        }
    }
}

/// A rule in Roundcube's format (see the module documentation).
#[must_use]
pub fn render_rule(rule: &Rule, eol: &str) -> String {
    let tests = match rule.conditions.as_slice() {
        [] => "true".to_owned(),
        [one] => test_text(one),
        many => format!(
            "allof ({})",
            many.iter().map(test_text).collect::<Vec<_>>().join(", ")
        ),
    };
    let mut out = format!(
        "{NAME_PREFIX}{}]{eol}",
        rule.name.replace(['\r', '\n'], " ")
    );
    out.push_str("if ");
    if !rule.enabled {
        out.push_str("false # ");
    }
    out.push_str(&tests);
    out.push_str(eol);
    out.push('{');
    out.push_str(eol);
    let mut action = |a: &str| {
        out.push('\t');
        out.push_str(a);
        out.push(';');
        out.push_str(eol);
    };
    if rule.mark_read {
        action(r#"addflag "\\Seen""#);
    }
    if rule.flag {
        action(r#"addflag "\\Flagged""#);
    }
    if let Disposition::MoveTo(f) | Disposition::Delete(f) = &rule.disposition {
        action(&format!("fileinto {}", sieve::quote(f)));
    }
    if rule.stop {
        action("stop");
    }
    out.push('}');
    out.push_str(eol);
    out
}

fn render_blocked(b: &Blocked, eol: &str) -> String {
    let list = match b.addresses.as_slice() {
        [one] => sieve::quote(one),
        many => format!(
            "[{}]",
            many.iter()
                .map(|a| sieve::quote(a))
                .collect::<Vec<_>>()
                .join(",")
        ),
    };
    format!(
        "{NAME_PREFIX}{BLOCKED_NAME}]{eol}if address :is \"from\" {list}{eol}{{{eol}\tfileinto {};{eol}\tstop;{eol}}}{eol}",
        sieve::quote(&b.junk)
    )
}

// ---- reading a block ---------------------------------------------------------

/// Something a rule uses that the editor cannot represent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Feature {
    Forwarding,
    AnyOf,
    Pattern,
    Exact,
    Not,
    OtherHeader,
    Address,
    Several,
    Size,
    Body,
    Exists,
    Date,
    AutoReply,
    Discard,
    Reject,
    Branches,
    Order,
    Copy,
    NoAction,
    Other,
}

impl Feature {
    fn phrase(self) -> &'static str {
        match self {
            Self::Forwarding => "forwarding",
            Self::AnyOf => "\u{201c}any of these conditions\u{201d}",
            Self::Pattern => "a pattern",
            Self::Exact => "an exact match",
            Self::Not => "\u{201c}does not\u{201d}",
            Self::OtherHeader => "a header NoMailer does not offer",
            Self::Address => "a part of an address",
            Self::Several => "several values in one condition",
            Self::Size => "the message size",
            Self::Body => "the message text",
            Self::Exists => "whether a header exists",
            Self::Date => "dates",
            Self::AutoReply => "an automatic reply",
            Self::Discard => "deleting mail for good",
            Self::Reject => "rejecting mail",
            Self::Branches => "\u{201c}otherwise\u{201d} branches",
            Self::Order => "actions in an order NoMailer does not use",
            Self::Copy => "copying mail to a folder",
            Self::NoAction => "a rule without actions",
            Self::Other => "Sieve commands NoMailer does not edit",
        }
    }
}

fn reason(features: &BTreeSet<Feature>) -> String {
    if features.len() == 1 && features.contains(&Feature::Forwarding) {
        return "Forwarding is set up in webmail.".into();
    }
    let phrases: Vec<&str> = features.iter().map(|f| f.phrase()).collect();
    let list = match phrases.as_slice() {
        [] => "Sieve commands NoMailer does not edit".to_owned(),
        [one] => (*one).to_owned(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    };
    format!("It uses {list}, which NoMailer cannot edit.")
}

/// The single strings of a test's positional arguments; `Several` when one
/// is a list of more than one.
fn strings(args: &[Arg], feats: &mut BTreeSet<Feature>) -> Vec<String> {
    args.iter()
        .filter_map(|a| match a {
            Arg::Str(s) => Some(s.clone()),
            Arg::List(l) if l.len() == 1 => Some(l[0].clone()),
            Arg::List(l) => {
                feats.insert(Feature::Several);
                Some(l.join(", "))
            }
            Arg::Multi(_) => {
                feats.insert(Feature::Other);
                None
            }
            _ => None,
        })
        .collect()
}

fn tags(args: &[Arg]) -> BTreeSet<&str> {
    args.iter()
        .filter_map(|a| match a {
            Arg::Tag(t) => Some(t.as_str()),
            _ => None,
        })
        .collect()
}

const MATCH_TYPES: [&str; 6] = [":is", ":contains", ":matches", ":regex", ":value", ":count"];

/// A condition of the editor, or the features that keep it out.
fn condition(t: &Test, feats: &mut BTreeSet<Feature>) -> Option<Condition> {
    match t.name.as_str() {
        "header" => {
            let tags = tags(&t.args);
            let mut local = BTreeSet::new();
            let values = strings(&t.args, &mut local);
            let several = !local.is_empty();
            feats.append(&mut local);
            if several {
                return None;
            }
            if values.len() != 2 || t.args.iter().any(|a| matches!(a, Arg::Number(_))) {
                feats.insert(Feature::Other);
                return None;
            }
            let (name, key) = (values[0].to_ascii_lowercase(), &values[1]);
            if tags == BTreeSet::from([":mime", ":anychild", ":contains"])
                && name == "content-disposition"
                && key.eq_ignore_ascii_case("attachment")
            {
                return Some(Condition::HasAttachment);
            }
            match_features(&tags, feats);
            if tags != BTreeSet::from([":contains"]) {
                return None;
            }
            let Some(field) = Field::from_header(&name) else {
                feats.insert(Feature::OtherHeader);
                return None;
            };
            if check_line("text", key).is_err() {
                feats.insert(Feature::Other);
                return None;
            }
            Some(Condition::Contains {
                field,
                text: key.clone(),
            })
        }
        other => {
            test_features(other, t, feats);
            None
        }
    }
}

fn match_features(tags: &BTreeSet<&str>, feats: &mut BTreeSet<Feature>) {
    if tags.contains(":matches") || tags.contains(":regex") {
        feats.insert(Feature::Pattern);
    } else if !tags.iter().any(|t| MATCH_TYPES.contains(t)) || tags.contains(":is") {
        feats.insert(Feature::Exact);
    } else if tags.contains(":value") || tags.contains(":count") {
        feats.insert(Feature::Other);
    }
    if tags.iter().any(|t| !MATCH_TYPES.contains(t)) {
        feats.insert(Feature::Other);
    }
}

fn test_features(name: &str, t: &Test, feats: &mut BTreeSet<Feature>) {
    match name {
        "address" | "envelope" => {
            feats.insert(Feature::Address);
            let _ = strings(&t.args, feats);
            match_features(
                &tags(&t.args)
                    .into_iter()
                    .filter(|x| {
                        !matches!(*x, ":all" | ":localpart" | ":domain" | ":user" | ":detail")
                    })
                    .collect(),
                feats,
            );
        }
        "size" => {
            feats.insert(Feature::Size);
        }
        "body" => {
            feats.insert(Feature::Body);
        }
        "exists" => {
            feats.insert(Feature::Exists);
        }
        "date" | "currentdate" => {
            feats.insert(Feature::Date);
        }
        "not" => {
            feats.insert(Feature::Not);
            for inner in &t.tests {
                let _ = condition(inner, feats);
            }
        }
        "anyof" | "allof" => {
            if name == "anyof" {
                feats.insert(Feature::AnyOf);
            } else {
                feats.insert(Feature::Other);
            }
            for inner in &t.tests {
                let _ = condition(inner, feats);
            }
        }
        _ => {
            feats.insert(Feature::Other);
        }
    }
}

/// The conditions of a rule's test.
fn conditions(t: &Test, feats: &mut BTreeSet<Feature>) -> Option<Vec<Condition>> {
    match t.name.as_str() {
        "true" if t.args.is_empty() && t.tests.is_empty() => Some(Vec::new()),
        "allof" if t.args.is_empty() => {
            if let [only] = t.tests.as_slice()
                && only.name == "true"
                && only.args.is_empty()
            {
                return Some(Vec::new());
            }
            let found: Vec<Option<Condition>> =
                t.tests.iter().map(|x| condition(x, feats)).collect();
            found.into_iter().collect()
        }
        _ => condition(t, feats).map(|c| vec![c]),
    }
}

/// The actions of a rule, in the editor's order, or the features that keep
/// them out.
fn actions(
    block: &[Command],
    feats: &mut BTreeSet<Feature>,
) -> Option<(bool, bool, Option<String>, bool)> {
    let (mut read, mut flag, mut folder, mut stop) = (false, false, None, false);
    // 0: flags, 1: after fileinto, 2: after stop.
    let mut phase = 0;
    let mut ok = true;
    for c in block {
        let simple = c.test.is_none() && c.block.is_none();
        match c.name.as_str() {
            "addflag" if simple && phase == 0 => {
                let mut fine = c.args.len() == 1;
                for f in c.args.first().and_then(Arg::strings).unwrap_or_default() {
                    let slot = if f.eq_ignore_ascii_case("\\seen") {
                        &mut read
                    } else if f.eq_ignore_ascii_case("\\flagged") {
                        &mut flag
                    } else {
                        fine = false;
                        continue;
                    };
                    fine &= !*slot;
                    *slot = true;
                }
                if !fine {
                    feats.insert(Feature::Other);
                    ok = false;
                }
            }
            "fileinto" if simple && phase < 1 => match c.args.as_slice() {
                [Arg::Str(f)] if check_line("folder", f).is_ok() => {
                    folder = Some(f.clone());
                    phase = 1;
                }
                args if args.iter().any(|a| matches!(a, Arg::Tag(_))) => {
                    feats.insert(Feature::Copy);
                    ok = false;
                }
                _ => {
                    feats.insert(Feature::Other);
                    ok = false;
                }
            },
            "stop" if simple && c.args.is_empty() && phase < 2 => {
                stop = true;
                phase = 2;
            }
            "addflag" | "fileinto" | "stop" => {
                feats.insert(Feature::Order);
                ok = false;
            }
            "redirect" => {
                feats.insert(Feature::Forwarding);
                ok = false;
            }
            "vacation" => {
                feats.insert(Feature::AutoReply);
                ok = false;
            }
            "discard" => {
                feats.insert(Feature::Discard);
                ok = false;
            }
            "reject" | "ereject" => {
                feats.insert(Feature::Reject);
                ok = false;
            }
            "if" => {
                feats.insert(Feature::Branches);
                ok = false;
            }
            _ => {
                feats.insert(Feature::Other);
                ok = false;
            }
        }
    }
    if !read && !flag && folder.is_none() && !stop && ok {
        feats.insert(Feature::NoAction);
        ok = false;
    }
    ok.then_some((read, flag, folder, stop))
}

/// Text of the tokens `first..=last` on one line, or `None` when a string
/// spans lines.
fn one_line(text: &str, toks: &[Token], first: usize, last: usize) -> Option<String> {
    let mut out = String::new();
    for k in first..=last {
        let t = &toks[k];
        let raw = &text[t.start..t.end];
        if matches!(t.tok, Tok::Multi(_)) || raw.contains(['\r', '\n']) {
            return None;
        }
        out.push_str(raw);
        if k < last && toks[k + 1].start > t.end {
            out.push(' ');
        }
    }
    Some(out)
}

/// For an `if` whose test is `false`: Roundcube's disabled form, `false #
/// <test>` with `{` on a later line. Returns the inner test, its text and
/// where the comment's line ends.
/// Every test of `t` is one RFC 5228 or a common extension defines.
fn known_test(t: &Test) -> bool {
    const KNOWN: [&str; 20] = [
        "address",
        "allof",
        "anyof",
        "body",
        "currentdate",
        "date",
        "duplicate",
        "envelope",
        "exists",
        "false",
        "hasflag",
        "header",
        "ihave",
        "mailboxexists",
        "not",
        "size",
        "spamtest",
        "string",
        "true",
        "virustest",
    ];
    KNOWN.contains(&t.name.as_str()) && t.tests.iter().all(known_test)
}

fn disabled_form(text: &str, toks: &[Token], c: &Command) -> Option<(Test, String, usize)> {
    let t = c.test.as_ref()?;
    if t.name != "false" || !t.args.is_empty() || !t.tests.is_empty() {
        return None;
    }
    let open = toks[c.open?].start;
    let after = toks[t.last].end;
    let gap = &text[after..open];
    let hash = gap.find('#')?;
    if !gap[..hash].bytes().all(is_blank) {
        return None;
    }
    let line_end = gap[hash..].find('\n').map(|k| hash + k)?;
    if !gap[line_end..].bytes().all(|b| b.is_ascii_whitespace()) {
        return None;
    }
    let comment = gap[hash + 1..line_end]
        .trim_end_matches('\r')
        .trim_matches([' ', '\t']);
    let inner_toks = sieve::lex(comment).ok()?;
    let inner = sieve::single_test(&inner_toks).ok()?;
    // A note after `#` that happens to parse is not a test: every name in
    // it must be a Sieve test.
    if !known_test(&inner) {
        return None;
    }
    let comment_end = after
        + hash
        + 1
        + gap[hash + 1..line_end]
            .trim_end_matches('\r')
            .trim_end_matches([' ', '\t'])
            .len();
    Some((inner, comment.to_owned(), comment_end))
}

fn classify(
    text: &str,
    toks: &[Token],
    c: &Command,
    lead: &str,
    block_start: usize,
    block_end: usize,
    eol: &str,
) -> Kind {
    match c.name.as_str() {
        "require" if c.test.is_none() && c.block.is_none() => {
            let extensions = c
                .args
                .iter()
                .filter_map(Arg::strings)
                .flatten()
                .map(str::to_ascii_lowercase)
                .collect();
            let start = toks[c.first].start;
            let end = toks[c.last].end;
            return Kind::Require {
                extensions,
                lead: text[block_start..start].to_owned(),
                tail: text[end..block_end].to_owned(),
            };
        }
        "set" if c.block.is_none() => return Kind::Other,
        _ => {}
    }
    let name = rule_name(lead);
    if name.as_deref() == Some(BLOCKED_NAME)
        && let Some(kind) = blocked_block(c)
    {
        return kind;
    }
    let local = |at: usize| at - block_start;
    let block_text = &text[block_start..block_end];
    let mut feats = BTreeSet::new();
    let single_if = c.name == "if" && c.branches.is_empty() && c.block.is_some();
    let disabled = if single_if {
        disabled_form(text, toks, c)
    } else {
        None
    };
    let (enabled, toggled, test) = if let Some((inner, comment, comment_end)) = &disabled {
        let if_end = toks[c.first].end;
        let on = format!(
            "{} {comment}{}",
            &block_text[..local(if_end)],
            &block_text[local(*comment_end)..]
        );
        (false, Some(on), Some(inner.clone()))
    } else if single_if {
        let t = c.test.as_ref();
        let is_false =
            t.is_some_and(|t| t.name == "false" && t.args.is_empty() && t.tests.is_empty());
        let off = t.filter(|_| !is_false).and_then(|t| {
            let line = one_line(text, toks, t.first, t.last)?;
            let if_end = toks[c.first].end;
            let open = toks[c.open?].start;
            Some(format!(
                "{} false # {line}{eol}{}",
                &block_text[..local(if_end)],
                &block_text[local(open)..]
            ))
        });
        (!is_false, off, t.cloned())
    } else {
        (true, None, c.test.clone())
    };
    if !c.branches.is_empty() {
        feats.insert(Feature::Branches);
    }
    let mut rule = None;
    if single_if && let Some(t) = &test {
        let conds = conditions(t, &mut feats);
        let acts = actions(c.block.as_deref().unwrap_or_default(), &mut feats);
        if let (Some(conditions), Some((mark_read, flag, folder, stop))) = (conds, acts)
            && feats.is_empty()
        {
            rule = Some(Rule {
                name: name.clone().unwrap_or_default(),
                enabled,
                conditions,
                mark_read,
                flag,
                disposition: folder.map_or(Disposition::Keep, Disposition::MoveTo),
                stop,
            });
        }
    } else {
        if let Some(t) = &test {
            let _ = conditions(t, &mut feats);
        }
        if c.name == "if" {
            let _ = actions(c.block.as_deref().unwrap_or_default(), &mut feats);
            for b in &c.branches {
                let _ = actions(b.block.as_deref().unwrap_or_default(), &mut feats);
            }
        } else {
            let _ = actions(std::slice::from_ref(c), &mut feats);
        }
        if feats.is_empty() {
            feats.insert(Feature::Other);
        }
    }
    let summary = summary(c, test.as_ref());
    let foreign_text = rule
        .as_ref()
        .is_some_and(|r| block_text.trim_start() != render_rule(r, eol).trim_start());
    let reason = rule.is_none().then(|| reason(&feats));
    let parts = rule.is_none().then(|| {
        if !single_if {
            let whole = text[toks[c.first].start..block_end].trim_end().to_owned();
            let mut f = BTreeSet::new();
            if let Some(t) = &test {
                let _ = conditions(t, &mut f);
            }
            let _ = actions(std::slice::from_ref(c), &mut f);
            for b in &c.branches {
                let _ = actions(b.block.as_deref().unwrap_or_default(), &mut f);
            }
            f.extend(feats.iter().copied());
            return RuleParts {
                rule: empty_rule(name.clone(), enabled),
                other_conditions: Vec::new(),
                other_actions: Vec::new(),
                whole: Some(whole),
                not_copied: f.iter().map(|x| x.phrase().to_owned()).collect(),
            };
        }
        let (src, src_toks) = match &disabled {
            Some((_, comment, _)) => (comment.as_str(), sieve::lex(comment).unwrap_or_default()),
            None => (text, toks.to_vec()),
        };
        split_parts(
            name.clone(),
            enabled,
            test.as_ref(),
            src,
            &src_toks,
            c.block.as_deref().unwrap_or_default(),
            text,
            toks,
        )
    });
    Kind::Rule(RuleBlock {
        name,
        enabled,
        rule,
        summary,
        reason,
        toggled,
        foreign_text,
        leaves_inbox: leaves_inbox(std::slice::from_ref(c)),
        parts: parts.map(Box::new),
    })
}

fn empty_rule(name: Option<String>, enabled: bool) -> Rule {
    Rule {
        name: name.unwrap_or_default(),
        enabled,
        conditions: Vec::new(),
        mark_read: false,
        flag: false,
        disposition: Disposition::Keep,
        stop: false,
    }
}

/// The source text of tokens `first..=last`; empty when out of range (a
/// test read from a comment that did not lex the same).
fn source(src: &str, toks: &[Token], first: usize, last: usize) -> String {
    match (toks.get(first), toks.get(last)) {
        (Some(a), Some(b)) => src.get(a.start..b.end).unwrap_or_default().to_owned(),
        _ => String::new(),
    }
}

/// Splits one `if` rule the editor cannot represent into what it can show
/// and the Sieve text of the rest. `src`/`src_toks` hold the test (the
/// comment of a rule switched off), `text`/`toks` the block.
#[allow(clippy::too_many_arguments)]
fn split_parts(
    name: Option<String>,
    enabled: bool,
    test: Option<&Test>,
    src: &str,
    src_toks: &[Token],
    block: &[Command],
    text: &str,
    toks: &[Token],
) -> RuleParts {
    let mut rule = empty_rule(name, enabled);
    let (mut other_conditions, mut other_actions) = (Vec::new(), Vec::new());
    let mut missing = BTreeSet::new();
    let mut phrases = Vec::new();
    let mut other_test = |t: &Test, missing: &mut BTreeSet<Feature>| {
        let mut f = BTreeSet::new();
        if condition(t, &mut f).is_none() && f.is_empty() {
            f.insert(Feature::Other);
        }
        missing.extend(f);
        other_conditions.push(source(src, src_toks, t.first, t.last));
    };
    if let Some(t) = test {
        let trivial = |t: &Test| t.name == "true" && t.args.is_empty() && t.tests.is_empty();
        if t.name == "allof" && t.args.is_empty() {
            for x in t.tests.iter().filter(|x| !trivial(x)) {
                match condition(x, &mut BTreeSet::new()) {
                    Some(cond) => rule.conditions.push(cond),
                    None => other_test(x, &mut missing),
                }
            }
        } else if !trivial(t) {
            match condition(t, &mut BTreeSet::new()) {
                Some(cond) => rule.conditions.push(cond),
                None => other_test(t, &mut missing),
            }
        }
    }
    for c in block {
        let simple = c.test.is_none() && c.block.is_none();
        let shown = match c.name.as_str() {
            "addflag" if simple && c.args.len() == 1 => {
                let flags = c.args[0].strings().unwrap_or_default();
                let known = |f: &&str| {
                    f.eq_ignore_ascii_case("\\seen") || f.eq_ignore_ascii_case("\\flagged")
                };
                let ok = !flags.is_empty() && flags.iter().all(known);
                if ok {
                    rule.mark_read |= flags.iter().any(|f| f.eq_ignore_ascii_case("\\seen"));
                    rule.flag |= flags.iter().any(|f| f.eq_ignore_ascii_case("\\flagged"));
                }
                ok
            }
            "fileinto" if simple && rule.disposition == Disposition::Keep => {
                match c.args.as_slice() {
                    [Arg::Str(f)] if check_line("folder", f).is_ok() => {
                        rule.disposition = Disposition::MoveTo(f.clone());
                        true
                    }
                    _ => false,
                }
            }
            "stop" if simple && c.args.is_empty() => {
                rule.stop = true;
                true
            }
            _ => false,
        };
        if shown {
            continue;
        }
        other_actions.push(source(text, toks, c.first, c.last));
        match (
            c.name.as_str(),
            c.args.iter().rev().find_map(|a| match a {
                Arg::Str(s) => Some(s),
                _ => None,
            }),
        ) {
            ("redirect", Some(to)) => phrases.push(format!("forwarding to {to}")),
            _ => {
                let mut f = BTreeSet::new();
                let _ = actions(std::slice::from_ref(c), &mut f);
                f.remove(&Feature::NoAction);
                if f.is_empty() {
                    f.insert(Feature::Other);
                }
                missing.extend(f);
            }
        }
    }
    phrases.extend(missing.iter().map(|f| f.phrase().to_owned()));
    phrases.dedup();
    RuleParts {
        rule,
        other_conditions,
        other_actions,
        whole: None,
        not_copied: phrases,
    }
}

/// The blocked-senders rule nomailer writes, in any of the forms it or
/// Roundcube give it.
fn blocked_block(c: &Command) -> Option<Kind> {
    if c.name != "if" || !c.branches.is_empty() {
        return None;
    }
    let t = c.test.as_ref()?;
    let tags = tags(&t.args);
    if t.name != "address"
        || !t.tests.is_empty()
        || !(tags == BTreeSet::from([":is"]) || tags == BTreeSet::from([":all", ":is"]))
    {
        return None;
    }
    let values: Vec<&Arg> = t
        .args
        .iter()
        .filter(|a| !matches!(a, Arg::Tag(_)))
        .collect();
    let [header, keys] = values.as_slice() else {
        return None;
    };
    let header_ok = match header {
        Arg::Str(h) => h.eq_ignore_ascii_case("from"),
        Arg::List(l) => l.len() == 1 && l[0].eq_ignore_ascii_case("from"),
        _ => false,
    };
    if !header_ok || !matches!(keys, Arg::Str(_) | Arg::List(_)) {
        return None;
    }
    let addresses: Vec<String> = keys.strings()?.into_iter().map(str::to_owned).collect();
    match c.block.as_deref()? {
        [f, s] if f.name == "fileinto" && s.name == "stop" && s.args.is_empty() => {
            match f.args.as_slice() {
                [Arg::Str(junk)] => Some(Kind::Blocked {
                    addresses,
                    junk: junk.clone(),
                }),
                _ => None,
            }
        }
        _ => None,
    }
}

// ---- describing a rule -------------------------------------------------------

fn field_label(name: &str) -> String {
    match name.to_ascii_lowercase().as_str() {
        "from" => "Sender".into(),
        "to" => "To".into(),
        "cc" => "Cc".into(),
        "subject" => "Subject".into(),
        other => format!("Header \u{201c}{other}\u{201d}"),
    }
}

fn values_text(arg: Option<&Arg>) -> String {
    arg.and_then(Arg::strings)
        .map(|v| {
            v.iter()
                .map(|s| format!("\"{}\"", s.chars().take(80).collect::<String>()))
                .collect::<Vec<_>>()
                .join(" or ")
        })
        .unwrap_or_default()
}

fn describe_test(t: &Test, negate: bool) -> String {
    let not = if negate { "not " } else { "" };
    match t.name.as_str() {
        "true" => if negate { "Never" } else { "Every message" }.into(),
        "false" => if negate { "Every message" } else { "Never" }.into(),
        "not" => t
            .tests
            .first()
            .map_or_else(String::new, |x| describe_test(x, !negate)),
        "allof" | "anyof" => {
            let sep = if (t.name == "anyof") != negate {
                ", or "
            } else {
                ", "
            };
            t.tests
                .iter()
                .map(|x| describe_test(x, negate))
                .collect::<Vec<_>>()
                .join(sep)
        }
        "header" | "address" | "envelope" => {
            let tags = tags(&t.args);
            let vals: Vec<&Arg> = t
                .args
                .iter()
                .filter(|a| !matches!(a, Arg::Tag(_) | Arg::Number(_)))
                .collect();
            if t.name == "header" && tags.contains(":mime") && tags.contains(":anychild") {
                return format!(
                    "{}as an attachment",
                    if negate { "Does not h" } else { "H" }
                );
            }
            let names = vals
                .first()
                .and_then(|a| a.strings())
                .map(|v| {
                    v.iter()
                        .map(|n| field_label(n))
                        .collect::<Vec<_>>()
                        .join(" or ")
                })
                .unwrap_or_default();
            let verb = if tags.contains(":contains") {
                if negate {
                    "does not contain"
                } else {
                    "contains"
                }
            } else if tags.contains(":matches") || tags.contains(":regex") {
                if negate {
                    "does not match a pattern"
                } else {
                    "matches a pattern"
                }
            } else if tags.contains(":value") || tags.contains(":count") {
                "is compared with"
            } else if negate {
                "is not"
            } else {
                "is"
            };
            format!("{names} {verb} {}", values_text(vals.get(1).copied()))
        }
        "size" => {
            let n = t.args.iter().find_map(|a| match a {
                Arg::Number(n) => Some(n.as_str()),
                _ => None,
            });
            let over = tags(&t.args).contains(":over");
            format!(
                "{not}Size {} {}",
                if over { "over" } else { "under" },
                n.unwrap_or("")
            )
        }
        "exists" => format!(
            "{} {}exists",
            values_text(t.args.iter().find(|a| !matches!(a, Arg::Tag(_)))),
            not
        ),
        "body" => format!(
            "{not}Message text contains {}",
            values_text(t.args.iter().rfind(|a| !matches!(a, Arg::Tag(_))))
        ),
        other => format!("{not}A \u{201c}{other}\u{201d} condition"),
    }
}

fn describe_action(c: &Command) -> String {
    let first = || values_text(c.args.iter().rfind(|a| !matches!(a, Arg::Tag(_))));
    let copy = c.args.contains(&Arg::Tag(":copy".into()));
    match c.name.as_str() {
        "addflag" | "setflag" => c
            .args
            .iter()
            .filter_map(Arg::strings)
            .flatten()
            .map(|f| match f.to_ascii_lowercase().as_str() {
                "\\seen" => "mark as read".to_owned(),
                "\\flagged" => "flag".to_owned(),
                other => format!("add the flag \"{other}\""),
            })
            .collect::<Vec<_>>()
            .join(", "),
        "removeflag" => "remove flags".into(),
        "fileinto" => format!(
            "{} to {}",
            if copy { "copy" } else { "move" },
            first().trim_matches('"')
        ),
        "redirect" => format!(
            "forward to {}{}",
            first().trim_matches('"'),
            if copy { ", keep a copy" } else { "" }
        ),
        "discard" => "delete for good".into(),
        "keep" => "keep in the Inbox".into(),
        "stop" => "stop processing more rules".into(),
        "vacation" => "reply automatically".into(),
        "reject" | "ereject" => "reject".into(),
        "set" => "set a variable".into(),
        "notify" => "send a notification".into(),
        "if" => "more conditions".into(),
        other => format!("\u{201c}{other}\u{201d}"),
    }
}

/// The first action of `cmds` that takes the message out of the Inbox
/// (card p6-02, D73): `fileinto` without `:copy` to another folder,
/// `discard`, or `redirect` without `:copy`, in a block without `keep`
/// (which keeps a copy in the Inbox); nested `if`, `elsif` and `else`
/// blocks included.
fn leaves_inbox(cmds: &[Command]) -> Option<String> {
    let copy = |c: &Command| c.args.contains(&Arg::Tag(":copy".into()));
    let keep = cmds.iter().any(|c| c.name == "keep");
    for c in cmds {
        let found = match c.name.as_str() {
            "fileinto" | "discard" | "redirect" if keep => None,
            "fileinto" if !copy(c) => {
                let inbox = c
                    .args
                    .iter()
                    .rfind(|a| !matches!(a, Arg::Tag(_)))
                    .and_then(Arg::strings)
                    .is_some_and(|f| f.iter().all(|f| f.eq_ignore_ascii_case("inbox")));
                (!inbox).then(|| describe_action(c))
            }
            "discard" => Some(describe_action(c)),
            "redirect" if !copy(c) => Some(describe_action(c)),
            "if" => leaves_inbox(c.block.as_deref().unwrap_or_default()).or_else(|| {
                c.branches
                    .iter()
                    .find_map(|b| leaves_inbox(b.block.as_deref().unwrap_or_default()))
            }),
            _ => None,
        };
        if found.is_some() {
            return found;
        }
    }
    None
}

fn capitalised(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

fn summary(c: &Command, test: Option<&Test>) -> String {
    let actions = |cmds: &[Command]| {
        cmds.iter()
            .map(describe_action)
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join(", ")
    };
    let text = match (c.name.as_str(), test) {
        ("if", Some(t)) => {
            let mut s = format!(
                "{} \u{b7} {}",
                describe_test(t, false),
                actions(c.block.as_deref().unwrap_or_default())
            );
            if !c.branches.is_empty() {
                s.push_str(" \u{b7} otherwise \u{2026}");
            }
            s
        }
        _ => capitalised(&describe_action(c)),
    };
    let mut out: String = text.chars().take(300).collect();
    if out.len() < text.len() {
        out.push('\u{2026}');
    }
    out
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;
