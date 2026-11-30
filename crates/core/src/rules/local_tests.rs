#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeSet;

use super::*;
use crate::backend::mail::{EmailAddress, MailboxRole, RemoteEmailId};
use crate::model::{AccountId, MailboxId};
use crate::rules::script::{Blocked, Row, RulesEdit};

fn exts() -> Vec<String> {
    LOCAL_EXTENSIONS.iter().map(|e| (*e).to_owned()).collect()
}

fn rule(name: &str, conditions: Vec<Condition>, disposition: Disposition) -> Rule {
    Rule {
        name: name.into(),
        enabled: true,
        conditions,
        mark_read: false,
        flag: false,
        disposition,
        stop: false,
    }
}

fn subject(text: &str) -> Condition {
    Condition::Contains {
        field: Field::Subject,
        text: text.into(),
    }
}

/// The text the dialog would save for these rules, through the writer of
/// D72.
fn text(rules: Vec<Rule>, blocked: Option<Blocked>) -> String {
    let edit = RulesEdit {
        rows: rules
            .into_iter()
            .map(|rule| Row::Rule { block: None, rule })
            .collect(),
        blocked,
    };
    Script::parse("")
        .unwrap()
        .apply(&edit, Some(&exts()))
        .unwrap()
}

fn script(rules: Vec<Rule>) -> Script {
    load(&text(rules, None)).unwrap().script
}

fn address(email: &str) -> EmailAddress {
    EmailAddress {
        name: Some("Sender Name".into()),
        email: email.into(),
    }
}

fn message(subject: &str) -> EmailSummary {
    EmailSummary {
        id: RemoteEmailId("u:1".into()),
        mailboxes: vec![RemoteMailboxId("inbox".into())],
        message_id: None,
        thread_id: None,
        references: Vec::new(),
        subject: Some(subject.into()),
        from: vec![address("orders@shop.example.test")],
        to: vec![address("me@example.test")],
        cc: vec![address("team@example.test")],
        received_at: Some(0),
        keywords: BTreeSet::new(),
        size: 100,
        preview: None,
        has_attachment: false,
        importance: crate::importance::Importance::default(),
    }
}

fn mailbox(id: &str, name: &str, parent: Option<&str>, role: Option<MailboxRole>) -> Mailbox {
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

fn pop_folders() -> Vec<Mailbox> {
    vec![
        mailbox("inbox", "Inbox", None, Some(MailboxRole::Inbox)),
        mailbox("archive", "Archive", None, Some(MailboxRole::Archive)),
        mailbox("junk", "Junk", None, Some(MailboxRole::Junk)),
        mailbox("trash", "Trash", None, Some(MailboxRole::Trash)),
        mailbox("computer:root", "On this computer", None, None),
        mailbox("computer:7", "Old Inbox", Some("computer:root"), None),
    ]
}

#[test]
fn conditions_match_decoded_headers_ignoring_case() {
    let s = script(vec![rule(
        "Orders",
        vec![
            subject("ORDER #"),
            Condition::Contains {
                field: Field::From,
                text: "Shop.Example".into(),
            },
            Condition::Contains {
                field: Field::Cc,
                text: "team@".into(),
            },
        ],
        Disposition::MoveTo("Archive".into()),
    )]);
    let placed = place(&s, &message("Your order #42"), false);
    assert_eq!(placed.folder.as_deref(), Some("Archive"));
    assert_eq!(place(&s, &message("Hello"), false), Placement::default());
}

#[test]
fn the_attachment_condition_uses_the_whole_message() {
    let s = script(vec![rule(
        "Files",
        vec![Condition::HasAttachment],
        Disposition::MoveTo("Archive".into()),
    )]);
    assert_eq!(place(&s, &message("x"), false).folder, None);
    assert_eq!(
        place(&s, &message("x"), true).folder.as_deref(),
        Some("Archive")
    );
}

#[test]
fn the_first_move_wins_and_marks_add_up_until_stop() {
    let mut read = rule("Read", vec![subject("report")], Disposition::Keep);
    read.mark_read = true;
    let first = rule(
        "First",
        vec![subject("report")],
        Disposition::MoveTo("Archive".into()),
    );
    let mut flag = rule(
        "Flag",
        vec![subject("report")],
        Disposition::MoveTo("Junk".into()),
    );
    flag.flag = true;
    flag.stop = true;
    let mut after_stop = rule("After", vec![], Disposition::Keep);
    after_stop.mark_read = false;
    after_stop.flag = false;
    after_stop.disposition = Disposition::Delete("Trash".into());
    let s = script(vec![read, first, flag, after_stop]);
    let placed = place(&s, &message("Weekly report"), false);
    assert_eq!(
        placed,
        Placement {
            folder: Some("Archive".into()),
            mark_read: true,
            flag: true,
        }
    );
}

#[test]
fn disabled_rules_are_skipped_and_a_rule_without_conditions_matches_all() {
    let mut off = rule("Off", vec![], Disposition::MoveTo("Junk".into()));
    off.enabled = false;
    let all = rule("All", vec![], Disposition::Delete("Trash".into()));
    let s = script(vec![off, all]);
    assert_eq!(
        place(&s, &message("anything"), false).folder.as_deref(),
        Some("Trash")
    );
}

#[test]
fn blocked_senders_go_to_their_folder_first() {
    let t = text(
        vec![rule("Keep", vec![], Disposition::MoveTo("Archive".into()))],
        Some(Blocked {
            addresses: vec!["orders@shop.example.test".into()],
            junk: "Junk".into(),
        }),
    );
    let s = load(&t).unwrap().script;
    assert_eq!(
        place(&s, &message("x"), false).folder.as_deref(),
        Some("Junk")
    );
}

#[test]
fn apply_sets_the_folder_and_keywords_of_the_summary() {
    let mut r = rule(
        "Orders",
        vec![subject("order")],
        Disposition::MoveTo("Archive".into()),
    );
    r.mark_read = true;
    r.flag = true;
    let rules = DownloadRules::new(&text(vec![r], None), &pop_folders(), "/").unwrap();
    let mut m = message("New order");
    rules.apply(&mut m, false);
    assert_eq!(m.mailboxes, vec![RemoteMailboxId("archive".into())]);
    assert!(m.keywords.contains(&Keyword::new(Keyword::SEEN)));
    assert!(m.keywords.contains(&Keyword::new(Keyword::FLAGGED)));
}

#[test]
fn an_unknown_or_on_computer_folder_leaves_the_message_in_the_inbox() {
    let gone = rule("Gone", vec![], Disposition::MoveTo("Projects".into()));
    let rules = DownloadRules::new(&text(vec![gone], None), &pop_folders(), "/").unwrap();
    let mut m = message("x");
    rules.apply(&mut m, false);
    assert_eq!(m.mailboxes, vec![RemoteMailboxId("inbox".into())]);

    let local = rule(
        "Local",
        vec![],
        Disposition::MoveTo("On this computer/Old Inbox".into()),
    );
    let rules = DownloadRules::new(&text(vec![local], None), &pop_folders(), "/").unwrap();
    let mut m = message("x");
    rules.apply(&mut m, false);
    assert_eq!(m.mailboxes, vec![RemoteMailboxId("inbox".into())]);
}

#[test]
fn nothing_to_apply_without_rules_or_with_unreadable_text() {
    assert!(DownloadRules::new("", &pop_folders(), "/").is_none());
    assert!(DownloadRules::new("if header {", &pop_folders(), "/").is_none());
}

fn targets(text: &str) -> Vec<String> {
    load(text)
        .unwrap()
        .script
        .rules()
        .map(|(_, r)| match r.rule.as_ref().map(|r| &r.disposition) {
            Some(Disposition::MoveTo(p) | Disposition::Delete(p)) => p.clone(),
            _ => String::new(),
        })
        .collect()
}

#[test]
fn rules_follow_a_renamed_folder_and_the_folders_under_it() {
    let before = text(
        vec![
            rule(
                "orders",
                vec![subject("order")],
                Disposition::MoveTo("Orders".into()),
            ),
            rule(
                "returns",
                vec![subject("return")],
                Disposition::MoveTo("Orders/Returns".into()),
            ),
            rule(
                "similar",
                vec![subject("x")],
                Disposition::MoveTo("Orders2".into()),
            ),
            rule(
                "trash",
                vec![subject("y")],
                Disposition::Delete("Trash".into()),
            ),
        ],
        None,
    );
    let after = follow_folder(&before, "Orders", "Shop/Sales", "/").unwrap();
    assert_eq!(
        targets(&after),
        ["Shop/Sales", "Shop/Sales/Returns", "Orders2", "Trash"]
    );
    // Names, conditions and order are kept.
    let names: Vec<_> = load(&after)
        .unwrap()
        .script
        .rules()
        .map(|(_, r)| r.name.clone().unwrap())
        .collect();
    assert_eq!(names, ["orders", "returns", "similar", "trash"]);
}

#[test]
fn rules_that_do_not_name_the_folder_are_left_alone() {
    let before = text(
        vec![rule(
            "a",
            vec![subject("a")],
            Disposition::MoveTo("Archive".into()),
        )],
        None,
    );
    assert_eq!(follow_folder(&before, "Orders", "Sales", "/"), None);
    assert_eq!(follow_folder(&before, "Archive", "Archive", "/"), None);
    assert_eq!(follow_folder("not sieve {", "Orders", "Sales", "/"), None);
}

#[test]
fn a_rule_the_editor_cannot_represent_is_kept_byte_for_byte() {
    let foreign =
        "# rule:[odd]\r\nif header :matches \"subject\" \"*x*\" { fileinto \"Orders\"; }\r\n";
    let ours = text(
        vec![rule(
            "ours",
            vec![subject("o")],
            Disposition::MoveTo("Orders".into()),
        )],
        None,
    );
    let combined = format!("{ours}{foreign}");
    let odd = load(&combined)
        .unwrap()
        .script
        .rules()
        .filter(|(_, r)| r.rule.is_none())
        .count();
    assert_eq!(odd, 1, "the second rule is read-only");
    let after = follow_folder(&combined, "Orders", "Sales", "/").unwrap();
    assert!(after.ends_with(foreign));
    assert_eq!(targets(&after)[0], "Sales");
    // Only the read-only rule names the folder: nothing to follow.
    assert_eq!(follow_folder(foreign, "Orders", "Sales", "/"), None);
}
