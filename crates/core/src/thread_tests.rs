use super::*;

const DAY: i64 = 24 * 60 * 60;

fn msg(email: i64, id: Option<&str>, refs: &[&str], subject: &str, day: i64) -> ThreadInput {
    ThreadInput {
        email: EmailId(email),
        message_id: id.map(|i| format!("{i}@example.test")),
        references: refs.iter().map(|r| format!("{r}@example.test")).collect(),
        subject: Some(subject.to_owned()),
        date: Some(1_800_000_000 + day * DAY),
    }
}

fn threads(inputs: &[ThreadInput]) -> Vec<String> {
    thread(inputs)
}

fn same(t: &[String], a: usize, b: usize) -> bool {
    t[a] == t[b]
}

#[test]
fn base_subject_follows_rfc_5256() {
    let cases = [
        ("Hello", "hello", false),
        ("Re: Hello", "hello", true),
        ("RE:  re:Hello", "hello", true),
        ("Fwd: Hello", "hello", true),
        ("Fw: Hello", "hello", true),
        ("Hello (fwd)", "hello", true),
        ("Hello (FWD) (fwd)  ", "hello", true),
        ("[fwd: Hello]", "hello", true),
        ("[list] Hello", "hello", false),
        ("[list] Re: [list] Hello", "hello", true),
        ("Re[2]: Hello", "hello", true),
        ("Re [list]: Hello", "hello", true),
        ("AW: Hello", "hello", true),
        ("SV: Hello", "hello", true),
        ("  Hello\t\r\n  world ", "hello world", false),
        ("[only a blob]", "[only a blob]", false),
        ("Remarks: on the plan", "remarks: on the plan", false),
        ("Svelte: release", "svelte: release", false),
        ("Rechnung", "rechnung", false),
        ("Re:", "", true),
        ("", "", false),
        ("Ré: Café", "ré: café", false),
    ];
    for (subject, base, reply) in cases {
        assert_eq!(
            base_subject(subject),
            (base.to_owned(), reply),
            "{subject:?}"
        );
    }
}

#[test]
fn references_chain_is_one_thread_named_by_its_root() {
    let t = threads(&[
        msg(1, Some("a"), &[], "Plan", 0),
        msg(2, Some("b"), &["a"], "Re: Plan", 1),
        msg(3, Some("c"), &["a", "b"], "Re: Plan", 2),
    ]);
    assert!(t.iter().all(|x| x == "a@example.test"), "{t:?}");
}

#[test]
fn in_reply_to_to_a_reply_joins_the_thread() {
    // The backend passes In-Reply-To as the only reference when References
    // is missing; the reply names a message that is not the root.
    let t = threads(&[
        msg(1, Some("a"), &[], "Plan", 0),
        msg(2, Some("b"), &["a"], "Re: Plan", 1),
        msg(3, Some("c"), &["b"], "Different words", 2),
    ]);
    assert!(same(&t, 0, 2) && same(&t, 0, 1), "{t:?}");
}

#[test]
fn missing_parents_become_empty_containers() {
    // Two replies to a message that is not stored: one thread, named after
    // the missing parent.
    let t = threads(&[
        msg(1, Some("b"), &["x"], "One", 0),
        msg(2, Some("c"), &["x"], "Two", 1),
    ]);
    assert_eq!(t, ["x@example.test", "x@example.test"]);

    // A missing message in the middle of a chain is pruned and its child
    // moves up.
    let t = threads(&[
        msg(1, Some("a"), &[], "Plan", 0),
        msg(2, Some("c"), &["a", "x"], "Other", 2),
    ]);
    assert_eq!(t, ["a@example.test", "a@example.test"]);

    // One reply to a missing message is a thread of its own, named after
    // itself, as the RFC promotes a lone child to the top.
    let t = threads(&[msg(1, Some("b"), &["x"], "One", 0)]);
    assert_eq!(t, ["b@example.test"]);
}

#[test]
fn an_existing_parent_link_is_kept_but_the_message_own_parent_wins() {
    // c says b's parent is a; d says b's parent is z. The first link stays
    // (step 1.A); b's own References decide in the end (step 1.B).
    let t = threads(&[
        msg(1, Some("a"), &[], "A", 0),
        msg(2, Some("z"), &[], "Z", 0),
        msg(3, Some("c"), &["a", "b"], "Re: B", 2),
        msg(4, Some("d"), &["z", "b"], "Re: B", 3),
        msg(5, Some("b"), &["z"], "B", 4),
    ]);
    // b, c and d hang below z through b's own reference; a is alone.
    assert!(same(&t, 1, 2) && same(&t, 1, 3) && same(&t, 1, 4), "{t:?}");
    assert!(!same(&t, 0, 1), "{t:?}");
}

#[test]
fn loops_in_references_are_ignored() {
    let t = threads(&[
        msg(1, Some("a"), &["b"], "Loop", 0),
        msg(2, Some("b"), &["a"], "Loop", 1),
        msg(3, Some("c"), &["c"], "Self", 2),
    ]);
    assert!(same(&t, 0, 1), "{t:?}");
    assert_eq!(t[2], "c@example.test");
}

#[test]
fn copies_of_one_message_share_its_thread() {
    // The Sent copy and the Inbox copy of a message to oneself.
    let t = threads(&[
        msg(1, Some("a"), &[], "Note", 0),
        msg(2, Some("a"), &[], "Note", 0),
    ]);
    assert_eq!(t, ["a@example.test", "a@example.test"]);
}

#[test]
fn a_message_without_id_is_named_by_its_local_id() {
    let t = threads(&[msg(7, None, &[], "Lonely", 0)]);
    assert_eq!(t, ["local:7"]);
}

#[test]
fn subject_joins_an_orphaned_reply_to_its_original() {
    for prefix in ["Re", "RE", "Fwd", "AW", "SV", "Re[3]"] {
        let t = threads(&[
            msg(1, Some("a"), &[], "Quarterly numbers", 0),
            // A reply whose client sent no References or In-Reply-To.
            msg(
                2,
                Some("b"),
                &[],
                &format!("{prefix}: Quarterly numbers"),
                3,
            ),
        ]);
        assert_eq!(t, ["a@example.test", "a@example.test"], "{prefix}");
    }
}

#[test]
fn subject_grouping_respects_the_time_window() {
    let t = threads(&[
        msg(1, Some("a"), &[], "Quarterly numbers", 0),
        msg(2, Some("b"), &[], "Re: Quarterly numbers", 45),
    ]);
    assert_ne!(t[0], t[1]);
}

#[test]
fn two_originals_with_one_subject_stay_apart() {
    let t = threads(&[
        msg(1, Some("a"), &[], "Hello", 0),
        msg(2, Some("b"), &[], "Hello", 1),
        msg(3, Some("c"), &[], "hello", 2),
    ]);
    assert_ne!(t[0], t[1]);
    assert_ne!(t[1], t[2]);
}

#[test]
fn an_orphaned_reply_joins_the_nearest_earlier_original() {
    let t = threads(&[
        msg(1, Some("a"), &[], "Hello", 0),
        msg(2, Some("b"), &[], "Hello", 10),
        msg(3, Some("c"), &[], "Re: Hello", 12),
        msg(4, Some("d"), &[], "Re: Hello", 5),
    ]);
    assert_eq!(t[2], "b@example.test");
    assert_eq!(t[3], "a@example.test");
}

#[test]
fn orphaned_replies_without_an_original_join_each_other_in_the_window() {
    let t = threads(&[
        msg(1, Some("a"), &["gone1"], "Re: Status", 0),
        msg(2, Some("b"), &["gone2"], "Re: Status", 20),
        msg(3, Some("c"), &["gone3"], "Re: Status", 70),
    ]);
    assert_eq!(t[0], t[1]);
    assert_ne!(t[1], t[2]);
}

#[test]
fn messages_without_subject_are_not_grouped_by_subject() {
    let t = threads(&[
        msg(1, Some("a"), &[], "", 0),
        msg(2, Some("b"), &[], "Re:", 0),
    ]);
    assert_ne!(t[0], t[1]);
}

#[test]
fn the_result_does_not_depend_on_input_order() {
    let mut inputs = vec![
        msg(1, Some("a"), &[], "Plan", 0),
        msg(2, Some("b"), &["a"], "Re: Plan", 1),
        msg(3, Some("c"), &["a", "b"], "Re: Plan", 2),
        msg(4, Some("d"), &[], "Re: Plan", 3),
        msg(5, Some("e"), &["y"], "Other", 4),
        msg(6, Some("f"), &["y"], "Other", 5),
    ];
    let first = threads(&inputs);
    inputs.reverse();
    let mut second = threads(&inputs);
    second.reverse();
    assert_eq!(first, second);
    assert!(
        first[..4].iter().all(|t| t == "a@example.test"),
        "{first:?}"
    );
    assert_eq!(first[4..], ["y@example.test", "y@example.test"]);
}
