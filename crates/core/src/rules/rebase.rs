//! Applying the user's rule changes again onto a script that changed on the
//! server in the meantime (card p5-09, D72): "Apply my changes again".
//!
//! See the architecture document, "Rules kept in step with webmail",
//! "Changed in webmail". Pure: it only builds text.

use std::collections::BTreeSet;

use super::RuleError;
use super::script::{
    Blocked, Out, Row, RuleBlock, RulesEdit, Script, needs_of, render_rule, same_rule,
};

/// What the user changed, for the notice.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ChangeSummary {
    pub edited: Vec<String>,
    pub added: Vec<String>,
    pub deleted: Vec<String>,
    pub turned_on: Vec<String>,
    pub turned_off: Vec<String>,
    pub moved: bool,
    pub blocked: bool,
    /// Rules the user changed that the server changed too.
    pub overlap: Vec<String>,
}

/// The new script with the user's changes on top.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rebased {
    pub text: String,
    /// Block indices, in [`Script::parse`] of `text`, of rules the server
    /// changed or added.
    pub changed: Vec<usize>,
    pub mine: ChangeSummary,
}

fn display(r: &RuleBlock) -> String {
    r.name.clone().unwrap_or_else(|| "Unnamed rule".into())
}

/// A block's text without the white space before it, so a blank line more
/// or less does not count as a change.
fn norm(text: &str) -> &str {
    text.trim_start()
}

struct Item {
    out: Out,
    changed: bool,
    /// The rule of the new script this item stands for.
    anchor: Option<usize>,
    touched: Option<String>,
}

struct Matcher<'a> {
    new: &'a Script,
    used: BTreeSet<usize>,
}

impl Matcher<'_> {
    fn exact(&mut self, text: &str) -> Option<usize> {
        let found =
            self.new.rules().map(|(i, _)| i).find(|i| {
                !self.used.contains(i) && norm(&self.new.blocks()[*i].text) == norm(text)
            })?;
        self.used.insert(found);
        Some(found)
    }

    fn named(&mut self, name: Option<&String>) -> Option<usize> {
        let name = name?;
        let found = self
            .new
            .rules()
            .find(|(i, r)| !self.used.contains(i) && r.name.as_ref() == Some(name))
            .map(|(i, _)| i)?;
        self.used.insert(found);
        Some(found)
    }
}

/// What the user changed in `edit`, made on `base`.
#[must_use]
pub fn summary(base: &Script, edit: &RulesEdit) -> ChangeSummary {
    let mut s = ChangeSummary::default();
    let mut referenced = Vec::new();
    for row in &edit.rows {
        match row {
            Row::Keep { block, enabled } => {
                let Some(b) = base.rule(*block) else { continue };
                referenced.push(*block);
                if b.enabled != *enabled {
                    if *enabled {
                        &mut s.turned_on
                    } else {
                        &mut s.turned_off
                    }
                    .push(display(b));
                }
            }
            Row::Rule {
                block: Some(block),
                rule,
            } => {
                let Some(b) = base.rule(*block) else { continue };
                referenced.push(*block);
                let mut same = rule.clone();
                same.enabled = b.enabled;
                if b.rule.as_ref().is_some_and(|o| same_rule(o, &same)) {
                    if b.enabled != rule.enabled {
                        if rule.enabled {
                            &mut s.turned_on
                        } else {
                            &mut s.turned_off
                        }
                        .push(display(b));
                    }
                } else {
                    s.edited.push(rule.name.clone());
                }
            }
            Row::Rule { block: None, rule } => s.added.push(rule.name.clone()),
        }
    }
    s.deleted = base
        .rules()
        .filter(|(i, _)| !referenced.contains(i))
        .map(|(_, r)| display(r))
        .collect();
    s.moved = referenced.windows(2).any(|w| w[0] > w[1]);
    s.blocked = edit
        .blocked
        .as_ref()
        .is_some_and(|b| Some(&b.addresses) != base.blocked().as_ref().map(|x| &x.addresses));
    s
}

/// Applies `edit`, made on `base`, to `new`, the script the server holds
/// now. `expected` is what the server held when the user started; a block
/// of `base` that is not in it is a change of the user's not yet sent.
///
/// # Errors
///
/// Fails when the result cannot be read back, which would be a bug.
pub fn rebase(
    base: &Script,
    edit: &RulesEdit,
    expected: Option<&Script>,
    new: &Script,
) -> Result<Rebased, RuleError> {
    let on_server: BTreeSet<&str> = expected
        .map(|x| x.rules().map(|(i, _)| norm(&x.blocks()[i].text)).collect())
        .unwrap_or_default();
    let mut m = Matcher {
        new,
        used: BTreeSet::new(),
    };
    let mut items: Vec<Item> = Vec::new();
    let mut referenced = BTreeSet::new();
    let mut local_text = false;
    let mut rendered = Vec::new();
    let eol = new.eol();

    for row in &edit.rows {
        let (block, enabled, edited) = match row {
            Row::Keep { block, enabled } => (Some(*block), *enabled, None),
            Row::Rule { block, rule } => {
                let unchanged = block.and_then(|b| base.rule(b)).is_some_and(|b| {
                    let mut same = rule.clone();
                    same.enabled = b.enabled;
                    b.rule.as_ref().is_some_and(|o| same_rule(o, &same))
                });
                if unchanged {
                    (*block, rule.enabled, None)
                } else {
                    (*block, rule.enabled, Some(rule))
                }
            }
        };
        let old = block.and_then(|b| base.rule(b).map(|r| (b, r)));
        if let Some((b, _)) = old {
            referenced.insert(b);
        }
        if let Some(rule) = edited {
            let text = render_rule(rule, eol);
            let mut item = Item {
                out: Out::Text(text.clone()),
                changed: false,
                anchor: None,
                touched: Some(rule.name.clone()),
            };
            rendered.push(rule.clone());
            if let Some(i) = m.exact(&text) {
                // The server already holds the same rule (an earlier attempt
                // of this save, or the same change made there).
                item.out = Out::Block {
                    index: i,
                    toggle: false,
                };
                item.anchor = Some(i);
                if let Some((b, _)) = old {
                    let _ = m.exact(&base.blocks()[b].text);
                }
            } else if let Some((b, r)) = old {
                let text = &base.blocks()[b].text;
                if let Some(i) = m.exact(text) {
                    item.anchor = Some(i);
                } else if let Some(i) = m.named(r.name.as_ref()) {
                    item.anchor = Some(i);
                    item.changed = true;
                } else if on_server.contains(norm(text)) {
                    // Deleted in webmail, edited here: the user's version.
                    item.changed = true;
                }
            }
            items.push(item);
            continue;
        }
        let Some((b, r)) = old else { continue };
        let text = &base.blocks()[b].text;
        let toggled = r.enabled != enabled;
        let touched = toggled.then(|| display(r));
        if let Some(i) = m.exact(text) {
            let can = new.rule(i).is_some_and(|x| x.toggled.is_some());
            items.push(Item {
                out: Out::Block {
                    index: i,
                    toggle: toggled && can,
                },
                changed: false,
                anchor: Some(i),
                touched,
            });
        } else if on_server.contains(norm(text)) {
            // Left alone or only switched here, changed or deleted there:
            // the server's version, switched as the user switched it.
            if let Some(i) = m.named(r.name.as_ref()) {
                let theirs = new.rule(i);
                let toggle =
                    toggled && theirs.is_some_and(|x| x.enabled != enabled && x.toggled.is_some());
                items.push(Item {
                    out: Out::Block { index: i, toggle },
                    changed: true,
                    anchor: Some(i),
                    touched,
                });
            }
        } else {
            // The user's own change, not sent yet.
            local_text = true;
            if let Some(rule) = &r.rule {
                rendered.push(rule.clone());
            }
            let own = if toggled {
                r.toggled.clone().unwrap_or_else(|| text.clone())
            } else {
                text.clone()
            };
            let anchor = m.named(r.name.as_ref());
            items.push(Item {
                out: Out::Text(own),
                changed: anchor.is_some(),
                anchor,
                touched: Some(display(r)),
            });
        }
    }

    // Rules the user deleted: gone, unless the server changed them.
    let mut extra: Vec<usize> = Vec::new();
    for (b, r) in base.rules() {
        if referenced.contains(&b) {
            continue;
        }
        let text = &base.blocks()[b].text;
        if m.exact(text).is_some() {
            continue;
        }
        if on_server.contains(norm(text))
            && let Some(i) = m.named(r.name.as_ref())
        {
            extra.push(i);
        }
    }
    // Rules only the server has.
    extra.extend(new.rules().map(|(i, _)| i).filter(|i| !m.used.contains(i)));
    extra.sort_unstable();
    for i in extra {
        let at = items
            .iter()
            .enumerate()
            .filter(|(_, it)| it.anchor.is_some_and(|a| a < i))
            .max_by_key(|(_, it)| it.anchor)
            .map_or(0, |(k, _)| k + 1);
        items.insert(
            at,
            Item {
                out: Out::Block {
                    index: i,
                    toggle: false,
                },
                changed: true,
                anchor: Some(i),
                touched: None,
            },
        );
    }

    let blocked = edit.blocked.as_ref().map(|mine| {
        let before: BTreeSet<String> = base
            .blocked()
            .map(|b| b.addresses.into_iter().collect())
            .unwrap_or_default();
        let wanted: BTreeSet<String> = mine.addresses.iter().cloned().collect();
        let theirs = new.blocked().unwrap_or_default();
        let mut result: BTreeSet<String> = theirs.addresses.into_iter().collect();
        result.extend(wanted.difference(&before).cloned());
        for gone in before.difference(&wanted) {
            result.remove(gone);
        }
        Blocked {
            addresses: result.into_iter().collect(),
            junk: if mine.junk.is_empty() {
                theirs.junk
            } else {
                mine.junk.clone()
            },
        }
    });

    let mut needs = needs_of(&rendered, blocked.as_ref());
    if local_text {
        needs.extend(base.required());
    }
    let outs: Vec<Out> = items.iter().map(|it| it.out.clone()).collect();
    let text = new.write(&outs, blocked.as_ref(), &needs);
    let merged = Script::parse(&text).map_err(|_| {
        RuleError::Invalid("The rules could not be combined. Keep the webmail version.".into())
    })?;
    let rows: Vec<usize> = merged.rules().map(|(i, _)| i).collect();
    let changed = rows
        .iter()
        .zip(&items)
        .filter(|(_, it)| it.changed)
        .map(|(i, _)| *i)
        .collect();
    let mut mine = summary(base, edit);
    mine.overlap = items
        .iter()
        .filter(|it| it.changed)
        .filter_map(|it| it.touched.clone())
        .collect();
    Ok(Rebased {
        text,
        changed,
        mine,
    })
}

#[cfg(test)]
#[path = "rebase_tests.rs"]
mod tests;
