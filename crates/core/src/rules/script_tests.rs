#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;
use crate::rules::{Condition, Disposition, Field, Rule, RuleError, RuleSet, generate};

/// Every fixture: hand-written, derived from Roundcube's writer, or
/// recorded from the test servers (anonymised).
const FIXTURES: &[(&str, &str)] = &[
    (
        "roundcube-mixed",
        include_str!("fixtures/roundcube-mixed.sieve"),
    ),
    (
        "roundcube-prefix-vacation",
        include_str!("fixtures/roundcube-prefix-vacation.sieve"),
    ),
    ("roundcube-lf", include_str!("fixtures/roundcube-lf.sieve")),
    (
        "nomailer-blocked",
        include_str!("fixtures/nomailer-blocked.sieve"),
    ),
    (
        "dovecot-recorded",
        include_str!("fixtures/dovecot-recorded.sieve"),
    ),
    (
        "jmap-recorded",
        include_str!("fixtures/jmap-recorded.sieve"),
    ),
    (
        "server-vacation",
        include_str!("fixtures/server-vacation.sieve"),
    ),
    (
        "odd-formatting",
        include_str!("fixtures/odd-formatting.sieve"),
    ),
    ("utf8", include_str!("fixtures/utf8.sieve")),
    ("empty", include_str!("fixtures/empty.sieve")),
    (
        "comments-only",
        include_str!("fixtures/comments-only.sieve"),
    ),
];

fn all_exts() -> Vec<String> {
    ["fileinto", "imap4flags", "mime"]
        .map(String::from)
        .to_vec()
}

fn keep_all(s: &Script) -> RulesEdit {
    RulesEdit {
        rows: s
            .rules()
            .map(|(i, r)| Row::Keep {
                block: i,
                enabled: r.enabled,
            })
            .collect(),
        blocked: None,
    }
}

fn rule(name: &str) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        conditions: vec![Condition::Contains {
            field: Field::Subject,
            text: "x".into(),
        }],
        mark_read: false,
        flag: false,
        disposition: Disposition::MoveTo("Test".into()),
        stop: false,
    }
}

fn named<'a>(s: &'a Script, name: &str) -> (usize, &'a RuleBlock) {
    s.rules()
        .find(|(_, r)| r.name.as_deref() == Some(name))
        .unwrap_or_else(|| panic!("no rule {name}"))
}

#[test]
fn every_fixture_round_trips_byte_for_byte() {
    for (name, text) in FIXTURES {
        let s = Script::parse(text).unwrap_or_else(|e| panic!("{name}: {e:?}"));
        assert_eq!(s.text(), *text, "{name}: blocks");
        assert_eq!(
            s.apply(&keep_all(&s), Some(&all_exts())).unwrap(),
            *text,
            "{name}: apply without edits"
        );
        assert_eq!(
            s.apply(&keep_all(&s), None).unwrap(),
            *text,
            "{name}: apply without the extension check"
        );
        // Editable rules sent back unchanged from the editor keep their bytes.
        let as_rules = RulesEdit {
            rows: s
                .rules()
                .map(|(i, r)| match &r.rule {
                    Some(rule) => Row::Rule {
                        block: Some(i),
                        rule: rule.clone(),
                    },
                    None => Row::Keep {
                        block: i,
                        enabled: r.enabled,
                    },
                })
                .collect(),
            blocked: None,
        };
        assert_eq!(s.apply(&as_rules, None).unwrap(), *text, "{name}: rules");
    }
}

#[test]
fn a_switch_changes_only_its_rule() {
    for (name, text) in FIXTURES {
        let s = Script::parse(text).unwrap();
        for (i, r) in s.rules() {
            let Some(_) = &r.toggled else { continue };
            let mut edit = keep_all(&s);
            for row in &mut edit.rows {
                if let Row::Keep { block, enabled } = row
                    && *block == i
                {
                    *enabled = !*enabled;
                }
            }
            let out = s.apply(&edit, None).unwrap();
            let t = Script::parse(&out).unwrap_or_else(|e| panic!("{name} rule {i}: {e:?}"));
            assert_eq!(t.blocks().len(), s.blocks().len(), "{name} rule {i}");
            for (k, (a, b)) in s.blocks().iter().zip(t.blocks()).enumerate() {
                if k == i {
                    let flipped = t.rule(k).unwrap();
                    assert_eq!(flipped.enabled, !r.enabled, "{name} rule {i}");
                    assert_eq!(flipped.name, r.name);
                    assert_eq!(flipped.rule.is_some(), r.rule.is_some(), "{name} rule {i}");
                    // And back again gives a rule equal to the first.
                    let back = flipped.toggled.as_ref().expect("switch back");
                    let again = Script::parse(back).unwrap();
                    let again = again.rules().next().unwrap().1;
                    assert_eq!(again.enabled, r.enabled);
                    assert_eq!(again.summary, r.summary, "{name} rule {i}");
                } else {
                    assert_eq!(a.text, b.text, "{name} block {k}");
                }
            }
        }
    }
}

#[test]
fn any_prefix_of_a_fixture_parses_or_fails_without_panicking() {
    for (_, text) in FIXTURES {
        for (cut, _) in text.char_indices() {
            let part = &text[..cut];
            if let Ok(s) = Script::parse(part) {
                assert_eq!(s.text(), part);
                let _ = s.apply(&keep_all(&s), None).unwrap();
            }
        }
    }
}

#[test]
fn hostile_scripts_are_refused_or_kept_verbatim() {
    let cases = [
        "if true { if true { if true {".repeat(30),
        "\"".repeat(10),
        format!("require [{}];", "\"a\",".repeat(10_000)),
        "if header :contains \"subject\" \"\u{0}\" { stop; }".into(),
        "# rule:[x]\r\nif false #\r\n{ stop; }".into(),
        "# rule:[x]\r\nif false # if\r\n{ stop; }".into(),
        "# rule:[x]\r\nif false # header :contains \"a\" \"b\" { stop; }".into(),
        "if header :contains \"subject\" text:\r\nmulti\r\n.\r\n { stop; }".into(),
    ];
    for text in &cases {
        if let Ok(s) = Script::parse(text) {
            assert_eq!(s.text(), *text);
            assert_eq!(s.apply(&keep_all(&s), None).unwrap(), *text);
        }
    }
    // A control character in a string keeps the rule read-only.
    let s = Script::parse(&cases[3]).unwrap();
    assert!(s.rules().next().unwrap().1.rule.is_none());
    // `if false #` with no test after it is an ordinary rule that is off.
    let s = Script::parse(&cases[4]).unwrap();
    let r = s.rules().next().unwrap().1;
    assert!(!r.enabled && r.toggled.is_none() && r.rule.is_none());
    // A disabled form whose `{` is inside the comment is not one.
    assert!(Script::parse(&cases[6]).is_err());
    // A multi-line string cannot be switched off on one line.
    let s = Script::parse(&cases[7]).unwrap();
    assert!(s.rules().next().unwrap().1.toggled.is_none());
}

#[test]
fn rules_are_read_as_roundcube_reads_them() {
    let s = Script::parse(FIXTURES[0].1).unwrap();
    let names: Vec<_> = s.rules().map(|(_, r)| r.name.clone().unwrap()).collect();
    assert_eq!(
        names,
        [
            "Harbor Supplies invoices",
            "Forward deliveries to Duc",
            "Pilot Users Group",
            "Customs notices",
            "Contract drafts"
        ]
    );
    let (_, harbor) = named(&s, "Harbor Supplies invoices");
    let r = harbor.rule.as_ref().unwrap();
    assert_eq!(r.conditions.len(), 2);
    assert!(r.flag && !r.mark_read);
    assert_eq!(r.disposition, Disposition::MoveTo("Vendors".into()));
    assert!(!harbor.foreign_text, "written as nomailer writes it");

    let (_, fwd) = named(&s, "Forward deliveries to Duc");
    assert!(fwd.rule.is_none());
    assert_eq!(
        fwd.reason.as_deref(),
        Some("Forwarding is set up in webmail.")
    );
    assert!(
        fwd.summary
            .contains("forward to duc.pham@example.test, keep a copy")
    );
    assert!(fwd.toggled.is_some());

    let (_, pilot) = named(&s, "Pilot Users Group");
    let p = pilot.rule.as_ref().unwrap();
    assert!(
        pilot.foreign_text,
        "allof around one test is not how nomailer writes it"
    );
    assert!(p.mark_read);
    assert_eq!(p.disposition, Disposition::MoveTo("Pilot users".into()));

    let (_, customs) = named(&s, "Customs notices");
    assert_eq!(
        customs.reason.as_deref(),
        Some(
            "It uses \u{201c}any of these conditions\u{201d} and a pattern, which nomailer cannot edit."
        )
    );
    assert!(
        customs
            .summary
            .contains(", or Subject contains \"customs\"")
    );

    let (_, drafts) = named(&s, "Contract drafts");
    let d = drafts.rule.as_ref().unwrap();
    assert!(!drafts.enabled && !d.enabled);
    assert_eq!(d.conditions[1], Condition::HasAttachment);
    assert!(
        drafts
            .toggled
            .as_ref()
            .unwrap()
            .contains("if allof (header")
    );
}

#[test]
fn other_commands_and_actions_are_read_only_with_reasons() {
    let s = Script::parse(FIXTURES[1].1).unwrap();
    assert_eq!(s.required().len(), 6);
    assert!(
        s.blocks()
            .iter()
            .filter(|b| matches!(b.kind, Kind::Other))
            .count()
            == 2
    );
    let (_, away) = named(&s, "Away in December");
    assert!(away.reason.as_ref().unwrap().contains("dates"));
    assert!(away.reason.as_ref().unwrap().contains("an automatic reply"));
    let (_, all) = named(&s, "Everything to Archive");
    assert!(all.rule.is_none() && all.toggled.is_none());
    assert_eq!(all.summary, "Move to Archive");
    let (_, receipts) = named(&s, "Read receipts");
    assert!(receipts.reason.as_ref().unwrap().contains("an exact match"));
    let (_, big) = named(&s, "Big mail");
    assert!(big.reason.as_ref().unwrap().contains("the message size"));
    assert!(
        big.reason
            .as_ref()
            .unwrap()
            .contains("deleting mail for good")
    );

    let odd = Script::parse(FIXTURES[7].1).unwrap();
    let (_, quoted) = named(&odd, "Name with ] bracket and \"quotes\"");
    let q = quoted.rule.as_ref().unwrap();
    assert_eq!(
        q.conditions[0],
        Condition::Contains {
            field: Field::Subject,
            text: "a \" quote and \\ backslash".into()
        }
    );
    let rows: Vec<_> = odd.rules().collect();
    // The elsif/else chain is one read-only rule that cannot be switched.
    let chain = rows
        .iter()
        .find(|(_, r)| r.summary.contains("otherwise"))
        .unwrap()
        .1;
    assert!(chain.toggled.is_none());
    assert!(chain.reason.as_ref().unwrap().contains("otherwise"));
    // A test over two lines is switched off on one.
    let (i, multi) = named(&odd, "Multi-line test");
    assert!(multi.rule.is_some());
    let off = multi.toggled.as_ref().unwrap();
    assert!(off.contains(
        "if false # allof (header :contains \"from\" \"a\", header :contains \"to\" \"b\")\r\n{"
    ));
    assert!(i > 0);
}

#[test]
fn the_server_vacation_script_is_one_read_only_rule() {
    let s = Script::parse(FIXTURES[6].1).unwrap();
    let rows: Vec<_> = s.rules().collect();
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].1.reason.as_deref(),
        Some("It uses an automatic reply, which nomailer cannot edit.")
    );
}

#[test]
fn nomailer_writes_roundcube_s_format() {
    let mut r = rule("Projects");
    r.conditions = vec![
        Condition::Contains {
            field: Field::From,
            text: "a@example.test".into(),
        },
        Condition::HasAttachment,
    ];
    r.mark_read = true;
    r.flag = true;
    r.stop = true;
    assert_eq!(
        render_rule(&r, "\r\n"),
        "# rule:[Projects]\r\nif allof (header :contains \"from\" \"a@example.test\", header :mime :anychild :contains \"content-disposition\" \"attachment\")\r\n{\r\n\taddflag \"\\\\Seen\";\r\n\taddflag \"\\\\Flagged\";\r\n\tfileinto \"Test\";\r\n\tstop;\r\n}\r\n"
    );
    r.enabled = false;
    r.conditions.truncate(1);
    assert!(render_rule(&r, "\n").starts_with(
        "# rule:[Projects]\nif false # header :contains \"from\" \"a@example.test\"\n{\n"
    ));
    r.conditions.clear();
    assert!(render_rule(&r, "\n").contains("if false # true\n{"));
    // What nomailer writes reads back as the same rule, not marked foreign.
    for enabled in [true, false] {
        r.enabled = enabled;
        let s = Script::parse(&render_rule(&r, "\r\n")).unwrap();
        let (_, back) = s.rules().next().unwrap();
        assert_eq!(back.rule.as_ref(), Some(&r));
        assert!(!back.foreign_text);
    }
}

#[test]
fn editing_one_rule_keeps_every_other_byte() {
    let text = FIXTURES[0].1;
    let s = Script::parse(text).unwrap();
    let (pilot, block) = named(&s, "Pilot Users Group");
    let mut changed = block.rule.clone().unwrap();
    changed.flag = true;
    let mut edit = keep_all(&s);
    edit.rows[2] = Row::Rule {
        block: Some(pilot),
        rule: changed.clone(),
    };
    let out = s.apply(&edit, Some(&all_exts())).unwrap();
    let t = Script::parse(&out).unwrap();
    for (k, (a, b)) in s.blocks().iter().zip(t.blocks()).enumerate() {
        if k == pilot {
            assert_eq!(b.text, render_rule(&changed, "\r\n"));
        } else {
            assert_eq!(a.text, b.text, "block {k}");
        }
    }
}

#[test]
fn reorder_delete_and_add() {
    let s = Script::parse(FIXTURES[0].1).unwrap();
    let rows: Vec<usize> = s.rules().map(|(i, _)| i).collect();
    // Move "Customs notices" to the top, delete the forward, add a rule.
    let edit = RulesEdit {
        rows: vec![
            Row::Keep {
                block: rows[3],
                enabled: true,
            },
            Row::Keep {
                block: rows[0],
                enabled: true,
            },
            Row::Keep {
                block: rows[2],
                enabled: true,
            },
            Row::Keep {
                block: rows[4],
                enabled: false,
            },
            Row::Rule {
                block: None,
                rule: rule("New"),
            },
        ],
        blocked: None,
    };
    let out = s.apply(&edit, Some(&all_exts())).unwrap();
    let t = Script::parse(&out).unwrap();
    let names: Vec<_> = t.rules().map(|(_, r)| r.name.clone().unwrap()).collect();
    assert_eq!(
        names,
        [
            "Customs notices",
            "Harbor Supplies invoices",
            "Pilot Users Group",
            "Contract drafts",
            "New"
        ]
    );
    assert!(!out.contains("redirect"));
    // Moved rules keep their bytes.
    assert!(out.contains(&s.blocks()[rows[3]].text));
    // Nothing new is required: the extensions stay as they were.
    assert!(
        out.starts_with("require [\"copy\",\"fileinto\",\"imap4flags\",\"mime\",\"regex\"];\r\n")
    );
}

#[test]
fn require_gains_what_new_rules_need() {
    let s = Script::parse(FIXTURES[2].1).unwrap();
    let mut r = rule("Flag attachments");
    r.conditions = vec![Condition::HasAttachment];
    r.flag = true;
    let mut edit = keep_all(&s);
    edit.rows.push(Row::Rule {
        block: None,
        rule: r.clone(),
    });
    let out = s.apply(&edit, Some(&all_exts())).unwrap();
    assert!(out.starts_with("require [\"fileinto\",\"imap4flags\",\"mime\"];\n"));
    assert!(out.ends_with(&render_rule(&r, "\n")));
    // The server must offer what is added.
    assert_eq!(
        s.apply(&edit, Some(&["fileinto".to_owned()])),
        Err(RuleError::Unsupported("imap4flags"))
    );
    // Several require commands: a new one goes first.
    let odd = Script::parse(FIXTURES[7].1).unwrap();
    let mut edit = keep_all(&odd);
    edit.rows.push(Row::Rule {
        block: None,
        rule: r,
    });
    let out = odd.apply(&edit, Some(&all_exts())).unwrap();
    assert!(out.starts_with("require [\"mime\"];\r\n/* A script"));
    // New rules go after the last rule; the trailing comment stays last.
    assert!(out.ends_with("{ fileinto \"x\"; }\r\n# rule:[Flag attachments]\r\nif header :mime :anychild :contains \"content-disposition\" \"attachment\"\r\n{\r\n\taddflag \"\\\\Flagged\";\r\n\tfileinto \"Test\";\r\n}\r\n# A comment at the end, no line end"));
    // A script whose last command has no line end gets one before a new rule.
    let short = Script::parse("require [\"fileinto\"];\nkeep;").unwrap();
    let edit = RulesEdit {
        rows: vec![
            Row::Keep {
                block: 1,
                enabled: true,
            },
            Row::Rule {
                block: None,
                rule: rule("After"),
            },
        ],
        blocked: None,
    };
    let out = short.apply(&edit, None).unwrap();
    assert!(out.starts_with("require [\"fileinto\"];\nkeep;\n# rule:[After]\nif "));
}

#[test]
fn a_new_script_is_written_like_roundcube_writes_it() {
    let empty = Script::parse("").unwrap();
    let mut r = rule("Test");
    r.mark_read = true;
    let edit = RulesEdit {
        rows: vec![Row::Rule {
            block: None,
            rule: r.clone(),
        }],
        blocked: Some(Blocked {
            addresses: vec!["spam@example.test".into()],
            junk: "Junk".into(),
        }),
    };
    let out = empty.apply(&edit, Some(&all_exts())).unwrap();
    assert_eq!(
        out,
        format!(
            "require [\"fileinto\",\"imap4flags\"];\r\n# rule:[Blocked senders]\r\nif address :is \"from\" \"spam@example.test\"\r\n{{\r\n\tfileinto \"Junk\";\r\n\tstop;\r\n}}\r\n{}",
            render_rule(&r, "\r\n")
        )
    );
    let back = Script::parse(&out).unwrap();
    assert_eq!(back.blocked().unwrap().addresses, ["spam@example.test"]);
    assert_eq!(back.rules().count(), 1);
}

#[test]
fn blocked_senders_are_edited_in_place() {
    let s = Script::parse(FIXTURES[3].1).unwrap();
    assert_eq!(
        s.blocked().unwrap().addresses,
        ["a@example.org", "b@example.net"]
    );
    assert_eq!(s.rules().count(), 1);
    let mut edit = keep_all(&s);
    edit.blocked = Some(Blocked {
        addresses: vec!["a@example.org".into()],
        junk: "Junk".into(),
    });
    let out = s.apply(&edit, Some(&all_exts())).unwrap();
    assert!(out.contains("if address :is \"from\" \"a@example.org\"\r\n"));
    edit.blocked = Some(Blocked::default());
    let out = s.apply(&edit, Some(&all_exts())).unwrap();
    assert!(!out.contains("Blocked senders"));
    assert!(
        out.starts_with("require [\"fileinto\",\"imap4flags\",\"mime\"];\r\n# rule:[Projects]")
    );
    // A blocked list is checked.
    edit.blocked = Some(Blocked {
        addresses: vec!["Not An Address".into()],
        junk: "Junk".into(),
    });
    assert!(s.apply(&edit, None).is_err());
}

#[test]
fn bad_rows_are_refused() {
    let s = Script::parse(FIXTURES[0].1).unwrap();
    let first = s.rules().next().unwrap().0;
    for rows in [
        vec![Row::Keep {
            block: 0,
            enabled: true,
        }],
        vec![Row::Keep {
            block: 99,
            enabled: true,
        }],
        vec![
            Row::Keep {
                block: first,
                enabled: true,
            },
            Row::Keep {
                block: first,
                enabled: true,
            },
        ],
    ] {
        assert!(
            s.apply(
                &RulesEdit {
                    rows,
                    blocked: None
                },
                None
            )
            .is_err()
        );
    }
    let mut bad = rule("Bad\nname");
    assert!(
        s.apply(
            &RulesEdit {
                rows: vec![Row::Rule {
                    block: None,
                    rule: bad.clone()
                }],
                blocked: None
            },
            None
        )
        .is_err()
    );
    bad.name = "Fine".into();
    bad.disposition = Disposition::MoveTo("a\"b".into());
    // A quote in a folder is escaped, not refused.
    let out = s
        .apply(
            &RulesEdit {
                rows: vec![Row::Rule {
                    block: None,
                    rule: bad,
                }],
                blocked: None,
            },
            None,
        )
        .unwrap();
    assert!(out.contains("fileinto \"a\\\"b\";"));
    // A rule that cannot be switched is refused when switched.
    let prefix = Script::parse(FIXTURES[1].1).unwrap();
    let (archive, _) = named(&prefix, "Everything to Archive");
    let mut edit = keep_all(&prefix);
    for row in &mut edit.rows {
        if let Row::Keep { block, enabled } = row
            && *block == archive
        {
            *enabled = false;
        }
    }
    assert!(prefix.apply(&edit, None).is_err());
}

#[test]
fn an_earlier_nomailer_script_loads_and_migrates() {
    let mut off = rule("Off");
    off.enabled = false;
    off.flag = true;
    off.disposition = Disposition::Keep;
    let mut bin = rule("Bin");
    bin.disposition = Disposition::Delete("Trash".into());
    let set = RuleSet {
        rules: vec![rule("On"), off.clone(), bin],
        blocked: vec!["x@example.test".into()],
        junk: "Junk".into(),
    };
    let old = generate(&set, &all_exts()).unwrap();
    let loaded = load(&old).unwrap();
    assert!(loaded.legacy);
    assert_ne!(loaded.base, old);
    let rules: Vec<_> = loaded
        .script
        .rules()
        .map(|(_, r)| r.rule.clone().unwrap())
        .collect();
    assert_eq!(rules.len(), 3);
    assert_eq!(rules[1], off);
    // Delete reads back as a move to the same folder; the view maps it.
    assert!(same_rule(&rules[2], &set.rules[2]));
    assert_eq!(
        loaded.script.blocked().unwrap().addresses,
        ["x@example.test"]
    );
    // Saving without edits writes the new format.
    let out = loaded
        .script
        .apply(&keep_all(&loaded.script), None)
        .unwrap();
    assert_eq!(out, loaded.base);
    assert!(!out.contains("nomailer-rules-json"));
    // Any other script loads as itself.
    let plain = load(FIXTURES[0].1).unwrap();
    assert!(!plain.legacy);
    assert_eq!(plain.base, FIXTURES[0].1);
}

// ---- QA findings (card p5-09 review) --------------------------------------

const BLOCKED_BLOCK: &str = "# rule:[Blocked senders]\r\nif address :is \"from\" \"ADDR\"\r\n{\r\n\tfileinto \"Junk\";\r\n\tstop;\r\n}\r\n";

/// Two blocks named "Blocked senders" (webmail lets a user create the
/// name twice). `Script::blocked()` shows only the first; replacing the
/// blocked list must not duplicate the first one's text over the second
/// or drop the second one's senders.
#[test]
fn qa_a_second_blocked_senders_block_keeps_its_senders() {
    let text = format!(
        "require [\"fileinto\"];\r\n{}{}",
        BLOCKED_BLOCK.replace("ADDR", "a@x.test"),
        BLOCKED_BLOCK.replace("ADDR", "b@x.test")
    );
    let s = Script::parse(&text).unwrap();
    let mut edit = keep_all(&s);
    edit.blocked = Some(Blocked {
        addresses: vec!["a@x.test".into(), "c@x.test".into()],
        junk: "Junk".into(),
    });
    let out = s.apply(&edit, None).unwrap();
    assert!(
        out.contains("b@x.test"),
        "the second block's sender was lost: {out:?}"
    );
    assert_eq!(
        out.matches("# rule:[Blocked senders]").count(),
        2,
        "the first block's text was written twice or one block vanished: {out:?}"
    );
}

/// A plain comment after `if false #` is not a disabled test. Switching
/// the rule on must not write that comment as a test (the server would
/// refuse the script, or a word that happens to be a test name would change
/// what the rule matches).
#[test]
fn qa_a_comment_after_if_false_is_not_a_switchable_test() {
    let text = "# rule:[x]\r\nif false # note to self\r\n{\r\n\tstop;\r\n}\r\n";
    let s = Script::parse(text).unwrap();
    let (_, r) = s.rules().next().unwrap();
    assert!(
        r.toggled.is_none(),
        "switching on would write: {:?}",
        r.toggled
    );
}

#[test]
fn a_script_with_too_many_commands_is_read_only() {
    let at_limit = "keep;\n".repeat(MAX_COMMANDS);
    assert!(Script::parse(&at_limit).is_ok());
    let over = "keep;\n".repeat(MAX_COMMANDS + 1);
    assert_eq!(Script::parse(&over), Err(SyntaxError::TooLarge));
}

#[test]
fn a_read_only_rule_is_split_into_settings_and_its_sieve_text() {
    let s = Script::parse(FIXTURES[0].1).unwrap();

    let (_, fwd) = named(&s, "Forward deliveries to Duc");
    let p = fwd.parts.as_ref().unwrap();
    assert_eq!(
        p.rule.conditions,
        [Condition::Contains {
            field: Field::Subject,
            text: "delivery".into()
        }]
    );
    assert_eq!(p.rule.disposition, Disposition::Keep);
    assert!(p.other_conditions.is_empty());
    assert_eq!(
        p.other_actions,
        ["redirect :copy \"duc.pham@example.test\";"]
    );
    assert!(p.whole.is_none());
    assert_eq!(p.not_copied, ["forwarding to duc.pham@example.test"]);
    assert!(p.copyable());

    let (_, customs) = named(&s, "Customs notices");
    let p = customs.parts.as_ref().unwrap();
    assert!(
        p.rule.conditions.is_empty(),
        "any of: no condition is shown as a setting"
    );
    assert_eq!(p.other_conditions.len(), 1);
    assert!(p.other_conditions[0].starts_with("anyof (header :regex"));
    assert_eq!(p.rule.disposition, Disposition::MoveTo("Warehouse".into()));
    assert!(p.other_actions.is_empty());
    assert!(p.copyable(), "the move can be copied");

    let (_, harbor) = named(&s, "Harbor Supplies invoices");
    assert!(harbor.parts.is_none(), "editable rules have no parts");
}

#[test]
fn other_parts_keep_their_sieve_text_verbatim() {
    let s = Script::parse(FIXTURES[1].1).unwrap();
    let (_, big) = named(&s, "Big mail");
    let p = big.parts.as_ref().unwrap();
    assert_eq!(p.other_conditions, ["size :over 10M"]);
    assert_eq!(p.other_actions, ["discard;"]);
    assert!(p.rule.stop);
    assert!(!p.copyable(), "stop alone is not worth a copy");
    assert!(p.not_copied.iter().any(|x| x.contains("message size")));

    let (_, away) = named(&s, "Away in December");
    let p = away.parts.as_ref().unwrap();
    assert_eq!(p.other_conditions.len(), 2);
    assert!(p.other_conditions[0].starts_with("currentdate"));
    assert_eq!(p.other_actions.len(), 1);
    assert!(p.other_actions[0].starts_with("vacation :days 1"));
    assert!(p.other_actions[0].contains("..A line that starts with a dot."));
    assert!(p.other_actions[0].ends_with(';'));
    assert!(!p.copyable());

    let (_, all) = named(&s, "Everything to Archive");
    let p = all.parts.as_ref().unwrap();
    assert_eq!(p.whole.as_deref(), Some("fileinto \"Archive\";"));
    assert!(!p.copyable());
}

#[test]
fn the_sieve_text_of_a_switched_off_rule_comes_from_its_comment() {
    let text = "require [\"copy\"];\n# rule:[Off]\nif false # anyof (size :over 1M, header :contains \"subject\" \"x\")\n{\n\tredirect :copy \"a@example.test\";\n}\n";
    let s = Script::parse(text).unwrap();
    let (_, off) = named(&s, "Off");
    assert!(!off.enabled);
    let p = off.parts.as_ref().unwrap();
    assert_eq!(
        p.other_conditions,
        ["anyof (size :over 1M, header :contains \"subject\" \"x\")"]
    );
    assert_eq!(p.other_actions, ["redirect :copy \"a@example.test\";"]);
    assert!(!p.copyable());
}

#[test]
fn an_if_with_otherwise_branches_is_shown_whole() {
    let text = "# rule:[Branches]\nif header :contains \"subject\" \"a\" {\n  fileinto \"A\";\n} else {\n  fileinto \"B\";\n}\n";
    let s = Script::parse(text).unwrap();
    let (_, r) = named(&s, "Branches");
    let p = r.parts.as_ref().unwrap();
    let whole = p.whole.as_deref().unwrap();
    assert!(whole.starts_with("if header") && whole.ends_with('}'));
    assert!(whole.contains("else"));
    assert!(!p.copyable());
}
