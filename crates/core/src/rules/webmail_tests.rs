#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::*;

fn names(text: &str) -> Vec<(String, String)> {
    leaving_inbox(text)
        .into_iter()
        .map(|f| (f.name, f.summary))
        .collect()
}

#[test]
fn filters_that_take_mail_out_of_the_inbox_are_listed() {
    let found = names(include_str!("fixtures/pop-warning.sieve"));
    assert_eq!(
        found,
        vec![
            (
                "Newsletters".into(),
                "Subject contains \"newsletter\" \u{b7} move to Newsletters".into()
            ),
            (
                "Supplier quotes".into(),
                "Sender contains \"quotes@\" \u{b7} move to Quotes, stop processing more rules"
                    .into()
            ),
            (
                "Drop spam".into(),
                "Filter set up in webmail \u{b7} delete for good".into()
            ),
            (
                "Forward invoices".into(),
                "Filter set up in webmail \u{b7} forward to books@example.test".into()
            ),
            (
                "Branches".into(),
                "Filter set up in webmail \u{b7} move to Other".into()
            ),
        ]
    );
}

#[test]
fn copies_flags_disabled_rules_and_the_inbox_are_not_listed() {
    let found = names(include_str!("fixtures/pop-warning.sieve"));
    for name in [
        "Archive a copy",
        "Flag the boss",
        "Forward and keep",
        "Old filter",
        "Back to inbox",
    ] {
        assert!(!found.iter().any(|(n, _)| n == name), "{name} listed");
    }
}

#[test]
fn the_roundcube_fixture_lists_its_moves_only() {
    let found = names(include_str!("fixtures/roundcube-mixed.sieve"));
    let listed: Vec<&str> = found.iter().map(|(n, _)| n.as_str()).collect();
    // Forwarding with :copy keeps the message; the disabled rule only flags.
    assert_eq!(
        listed,
        [
            "Harbor Supplies invoices",
            "Pilot Users Group",
            "Customs notices"
        ]
    );
}

#[test]
fn keep_beside_a_move_leaves_a_copy_in_the_inbox() {
    let text = "require [\"fileinto\"];\r\n# rule:[Copy away]\r\nif header :contains \"subject\" \"x\"\r\n{\r\n\tfileinto \"A\";\r\n\tkeep;\r\n}\r\n";
    assert!(leaving_inbox(text).is_empty());
}

#[test]
fn blocked_senders_are_listed() {
    let found = names(include_str!("fixtures/nomailer-blocked.sieve"));
    assert!(
        found
            .iter()
            .any(|(n, s)| n == "Blocked senders" && s.contains("move to")),
        "{found:?}"
    );
}

#[test]
fn nothing_is_listed_for_scripts_without_moves_or_unreadable_ones() {
    assert!(leaving_inbox("").is_empty());
    assert!(leaving_inbox("require [\"fileinto\"];\r\nkeep;\r\n").is_empty());
    assert!(leaving_inbox("if header :contains \"subject\" \"x\" { fileinto \"A\"").is_empty());
    // A rule with no `if` files every message.
    assert_eq!(
        names("require [\"fileinto\"];\r\nfileinto \"All\";\r\n"),
        vec![(
            "Unnamed rule".into(),
            "Filter set up in webmail \u{b7} move to All".into()
        )]
    );
}
