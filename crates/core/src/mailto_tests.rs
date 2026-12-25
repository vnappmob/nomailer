use super::*;

fn read(address: &str) -> MailtoFields {
    parse(address).unwrap()
}

#[test]
fn the_four_fields_are_read() {
    assert_eq!(
        read(
            "MAILTO:ann@example.test,bob@example.test?SUBJECT=Hi%20there&body=One%0D%0ATwo%0A%0AThree&cc=cy@example.test&to=dee@example.test"
        ),
        MailtoFields {
            to: vec![
                "ann@example.test".into(),
                "bob@example.test".into(),
                "dee@example.test".into()
            ],
            cc: vec!["cy@example.test".into()],
            subject: "Hi there".into(),
            body: "One\nTwo\n\nThree".into(),
        }
    );
    // A plus is a plus, in an address and in text.
    let plus = read("mailto:ann+list@example.test?subject=1+1");
    assert_eq!(
        (plus.to[0].as_str(), plus.subject.as_str()),
        ("ann+list@example.test", "1+1")
    );
    assert_eq!(read("mailto:?subject=Share").subject, "Share");
    assert!(read("mailto:?subject=Share").to.is_empty());
}

#[test]
fn other_addresses_are_not_read() {
    for other in ["https://example.test/", "ann@example.test", "", "mailto"] {
        assert!(parse(other).is_none(), "{other}");
    }
}

#[test]
fn hidden_recipients_senders_and_files_are_dropped() {
    let fields = read(
        "mailto:a@example.test?attach=/etc/passwd&attachment=x&bcc=b@example.test&%62cc=c@example.test&from=d@example.test&In-Reply-To=x&reply-to=e@example.test",
    );
    assert_eq!(
        fields,
        MailtoFields {
            to: vec!["a@example.test".into()],
            ..MailtoFields::default()
        }
    );
}

#[test]
fn an_encoded_line_break_adds_no_header() {
    let fields = read(
        "mailto:a@example.test%0D%0ABcc:%20b@example.test?subject=Hi%0D%0ABcc:%20c@example.test&cc=d@example.test%0A.evil.example",
    );
    assert_eq!(fields.to, ["a@example.test"]);
    assert_eq!(fields.cc, ["d@example.test"]);
    assert_eq!(fields.subject, "Hi  Bcc: c@example.test");
    // Other separators and controls that some programs read as line ends.
    let subject = read("mailto:?subject=a%E2%80%A8b%C2%85c%00d%0Be").subject;
    assert_eq!(subject, "a b c d e");
}

#[test]
fn a_name_cannot_stand_for_another_address() {
    let fields =
        read("mailto:%22boss@example.test%22%20%3Cother@example.net%3E,%20Doe%20<j@example.test>");
    assert_eq!(fields.to, ["other@example.net", "j@example.test"]);
}

#[test]
fn characters_that_do_not_show_are_removed() {
    let fields = read(
        "mailto:a%E2%80%8Bnn@example.test?subject=%E2%80%AEevil&body=x%E2%81%A6y%07z%E2%80%8D%09!",
    );
    assert_eq!(fields.to, ["ann@example.test"]);
    assert_eq!(fields.subject, "evil");
    assert_eq!(fields.body, "xyz\u{200d}\t!");
}

#[test]
fn what_is_not_valid_is_left_out() {
    let fields = read("mailto:nobody,@,a@b@c,%FF@example.test%zz,ok@example.test?body=%FF%&&=&x");
    assert_eq!(
        fields.to.last().map(String::as_str),
        Some("ok@example.test")
    );
    assert!(!fields.to.iter().any(|a| a == "nobody" || a == "a@b@c"));
    assert_eq!(fields.body, "\u{fffd}%");
    assert_eq!(read("mailto:"), MailtoFields::default());
}

#[test]
fn lengths_and_the_number_of_recipients_are_capped() {
    let many: Vec<String> = (0..500).map(|i| format!("u{i}@example.test")).collect();
    let fields = read(&format!(
        "mailto:{}?cc=x@example.test&subject=skipped",
        many.join(",")
    ));
    assert_eq!(fields.to.len(), MAX_RECIPIENTS);
    assert!(fields.cc.is_empty());
    assert_eq!(
        read("mailto:a@example.test,A@example.test?cc=a@example.test").to,
        ["a@example.test"]
    );
    assert!(
        read(&format!("mailto:{}@example.test", "x".repeat(400)))
            .to
            .is_empty()
    );
    let long = read(&format!(
        "mailto:?subject={}&body={}",
        "é".repeat(5_000),
        "é".repeat(40_000)
    ));
    assert_eq!(long.subject.chars().count(), MAX_SUBJECT);
    assert_eq!(long.body.chars().count(), MAX_BODY);
    // Cut inside a character and an escape: no panic.
    let _ = read(&format!("mailto:?body={}", "é%C3%A9".repeat(100_000)));
}
