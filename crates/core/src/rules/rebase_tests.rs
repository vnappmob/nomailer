#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::rules::script::render_rule;
use crate::rules::{Condition, Disposition, Field, Rule};

fn rule(name: &str, folder: &str) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        conditions: vec![Condition::Contains {
            field: Field::Subject,
            text: name.to_lowercase(),
        }],
        mark_read: false,
        flag: false,
        disposition: Disposition::MoveTo(folder.into()),
        stop: false,
    }
}

const FORWARD: &str = "# rule:[Forward]\r\nif header :contains \"subject\" \"delivery\"\r\n{\r\n\tredirect \"duc@example.test\";\r\n}\r\n";

fn script(rules: &[&Rule], extra: &str) -> String {
    let mut s = "require [\"fileinto\"];\r\n".to_owned();
    for r in rules {
        s.push_str(&render_rule(r, "\r\n"));
    }
    s.push_str(extra);
    s
}

fn parse(text: &str) -> Script {
    Script::parse(text).unwrap()
}

fn keep_all(s: &Script) -> Vec<Row> {
    s.rules()
        .map(|(i, r)| Row::Keep {
            block: i,
            enabled: r.enabled,
        })
        .collect()
}

fn index(s: &Script, name: &str) -> usize {
    s.rules()
        .find(|(_, r)| r.name.as_deref() == Some(name))
        .unwrap()
        .0
}

fn names(text: &str) -> Vec<String> {
    parse(text)
        .rules()
        .map(|(_, r)| r.name.clone().unwrap())
        .collect()
}

fn changed_names(r: &Rebased) -> Vec<String> {
    let s = parse(&r.text);
    r.changed
        .iter()
        .map(|i| s.rule(*i).unwrap().name.clone().unwrap())
        .collect()
}

#[test]
fn my_edit_and_a_webmail_edit_of_another_rule_both_stay() {
    let (a, b, c) = (rule("A", "One"), rule("B", "Two"), rule("C", "Three"));
    let base = parse(&script(&[&a, &b, &c], FORWARD));
    let mut b2 = b.clone();
    b2.disposition = Disposition::MoveTo("Elsewhere".into());
    let new = parse(&script(&[&a, &b2, &c], FORWARD));
    let mut mine = a.clone();
    mine.flag = true;
    let mut rows = keep_all(&base);
    rows[0] = Row::Rule {
        block: Some(index(&base, "A")),
        rule: mine.clone(),
    };
    let edit = RulesEdit {
        rows,
        blocked: None,
    };
    let out = rebase(&base, &edit, Some(&base), &new).unwrap();
    assert!(out.text.contains(&render_rule(&mine, "\r\n")));
    assert!(out.text.contains("fileinto \"Elsewhere\""));
    assert!(
        out.text.contains(FORWARD),
        "the read-only rule is kept verbatim"
    );
    assert_eq!(names(&out.text), ["A", "B", "C", "Forward"]);
    assert_eq!(changed_names(&out), ["B"]);
    assert_eq!(out.mine.edited, ["A"]);
    assert!(out.mine.overlap.is_empty());
}

#[test]
fn my_version_wins_over_a_webmail_edit_of_the_same_rule() {
    let a = rule("A", "One");
    let base = parse(&script(&[&a], ""));
    let mut theirs = a.clone();
    theirs.mark_read = true;
    let new = parse(&script(&[&theirs], ""));
    let mut mine = a.clone();
    mine.stop = true;
    let edit = RulesEdit {
        rows: vec![Row::Rule {
            block: Some(index(&base, "A")),
            rule: mine.clone(),
        }],
        blocked: None,
    };
    let out = rebase(&base, &edit, Some(&base), &new).unwrap();
    assert!(out.text.contains(&render_rule(&mine, "\r\n")));
    assert!(!out.text.contains("Seen"));
    assert_eq!(changed_names(&out), ["A"]);
    assert_eq!(out.mine.overlap, ["A"]);
}

#[test]
fn deletions_follow_who_changed_what() {
    let (a, b, c) = (rule("A", "One"), rule("B", "Two"), rule("C", "Three"));
    let base = parse(&script(&[&a, &b, &c], ""));
    // I delete B and C; webmail changed C.
    let mut c2 = c.clone();
    c2.flag = true;
    let new = parse(&script(&[&a, &b, &c2], ""));
    let edit = RulesEdit {
        rows: vec![Row::Keep {
            block: index(&base, "A"),
            enabled: true,
        }],
        blocked: None,
    };
    let out = rebase(&base, &edit, Some(&base), &new).unwrap();
    assert_eq!(
        names(&out.text),
        ["A", "C"],
        "a rule changed in webmail is never lost"
    );
    assert_eq!(changed_names(&out), ["C"]);
    assert_eq!(out.mine.deleted, ["B", "C"]);
}

#[test]
fn webmail_additions_and_deletions_are_kept() {
    let (a, b, c) = (rule("A", "One"), rule("B", "Two"), rule("C", "Three"));
    let d = rule("D", "Four");
    let base = parse(&script(&[&a, &b, &c], ""));
    // Webmail deleted B and added D after C.
    let new = parse(&script(&[&a, &c, &d], ""));
    // I left B alone, switched C off and moved it to the top.
    let rows = vec![
        Row::Keep {
            block: index(&base, "C"),
            enabled: false,
        },
        Row::Keep {
            block: index(&base, "A"),
            enabled: true,
        },
        Row::Keep {
            block: index(&base, "B"),
            enabled: true,
        },
    ];
    let edit = RulesEdit {
        rows,
        blocked: None,
    };
    let out = rebase(&base, &edit, Some(&base), &new).unwrap();
    assert_eq!(names(&out.text), ["C", "D", "A"]);
    let s = parse(&out.text);
    assert!(!s.rule(index(&s, "C")).unwrap().enabled);
    assert_eq!(changed_names(&out), ["D"]);
    assert_eq!(out.mine.turned_off, ["C"]);
    assert!(out.mine.moved);

    // A rule webmail deleted that I edited comes back as mine.
    let mut b2 = b.clone();
    b2.flag = true;
    let edit = RulesEdit {
        rows: vec![Row::Rule {
            block: Some(index(&base, "B")),
            rule: b2.clone(),
        }],
        blocked: None,
    };
    let out = rebase(&base, &edit, Some(&base), &new).unwrap();
    assert!(out.text.contains(&render_rule(&b2, "\r\n")));
    assert!(names(&out.text).contains(&"B".to_owned()));
    assert!(changed_names(&out).contains(&"B".to_owned()));
}

#[test]
fn my_switch_carries_onto_a_rule_webmail_changed() {
    let base = parse(&script(&[&rule("A", "One")], FORWARD));
    let changed = FORWARD.replace("duc@", "an@");
    let new = parse(&script(&[&rule("A", "One")], &changed));
    let mut rows = keep_all(&base);
    rows[1] = Row::Keep {
        block: index(&base, "Forward"),
        enabled: false,
    };
    let out = rebase(
        &base,
        &RulesEdit {
            rows,
            blocked: None,
        },
        Some(&base),
        &new,
    )
    .unwrap();
    let s = parse(&out.text);
    let fwd = s.rule(index(&s, "Forward")).unwrap();
    assert!(!fwd.enabled);
    assert!(out.text.contains("if false # header :contains \"subject\" \"delivery\"\r\n{\r\n\tredirect \"an@example.test\";"));
    assert_eq!(out.mine.overlap, ["Forward"]);
}

#[test]
fn changes_not_sent_yet_are_mine() {
    let a = rule("A", "One");
    let pending = rule("Pending", "Later");
    // The server held only A; an earlier save added Pending locally.
    let expected = parse(&script(&[&a], ""));
    let base = parse(&script(&[&a, &pending], ""));
    let mut a2 = a.clone();
    a2.mark_read = true;
    let new = parse(&script(&[&a2], ""));
    let out = rebase(
        &base,
        &RulesEdit {
            rows: keep_all(&base),
            blocked: None,
        },
        Some(&expected),
        &new,
    )
    .unwrap();
    assert_eq!(names(&out.text), ["A", "Pending"]);
    assert!(out.text.contains("Seen"), "webmail's change to A is kept");
    assert_eq!(changed_names(&out), ["A"]);
}

#[test]
fn blocked_senders_merge_by_difference() {
    let base_text = format!(
        "require [\"fileinto\"];\r\n# rule:[Blocked senders]\r\nif address :is \"from\" [\"a@x.test\",\"b@x.test\"]\r\n{{\r\n\tfileinto \"Junk\";\r\n\tstop;\r\n}}\r\n{}",
        render_rule(&rule("A", "One"), "\r\n")
    );
    let base = parse(&base_text);
    let new = parse(&base_text.replace("\"b@x.test\"]", "\"b@x.test\",\"c@x.test\"]"));
    let edit = RulesEdit {
        rows: keep_all(&base),
        blocked: Some(Blocked {
            addresses: vec!["b@x.test".into(), "d@x.test".into()],
            junk: "Junk".into(),
        }),
    };
    let out = rebase(&base, &edit, Some(&base), &new).unwrap();
    let blocked = parse(&out.text).blocked().unwrap();
    assert_eq!(blocked.addresses, ["b@x.test", "c@x.test", "d@x.test"]);
    assert!(out.mine.blocked);
}

#[test]
fn nothing_changed_anywhere_gives_the_new_script() {
    let a = rule("A", "One");
    let text = script(&[&a], FORWARD);
    let base = parse(&text);
    let new = parse(&format!("# webmail comment\r\n{text}"));
    let out = rebase(
        &base,
        &RulesEdit {
            rows: keep_all(&base),
            blocked: None,
        },
        Some(&base),
        &new,
    )
    .unwrap();
    assert_eq!(out.text, new.text());
    assert!(out.changed.is_empty());
    assert_eq!(out.mine, ChangeSummary::default());
}
