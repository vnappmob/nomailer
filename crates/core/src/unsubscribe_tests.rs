use super::*;
use crate::model::{AccountId, MailboxId};

const DKIM: &str = "DKIM-Signature: v=1; a=rsa-sha256; d=example.test; s=s1;\r\n\th=from:to:subject:list-unsubscribe:\r\n List-Unsubscribe-Post; bh=AAAA; b=BBBB\r\n";

fn message(header: &str) -> Vec<u8> {
    format!(
        "From: List <news@example.test>\r\nTo: reader@example.test\r\nSubject: News\r\n{header}\r\nBody\r\n"
    )
    .into_bytes()
}

fn read(header: &str) -> Option<Unsubscribe> {
    of(&message(header))
}

#[test]
fn one_click_needs_post_field_and_signed_fields() {
    let header = format!(
        "List-Unsubscribe: <https://list.example.test/u/opaque123>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n{DKIM}"
    );
    let found = read(&header).unwrap();
    assert_eq!(
        found.one_click.as_deref(),
        Some("https://list.example.test/u/opaque123")
    );
    assert_eq!(found.page, found.one_click);
    assert_eq!(
        found.action(true),
        Some(UnsubscribeAction::OneClick {
            url: "https://list.example.test/u/opaque123".into()
        })
    );
    // Where the shell cannot POST, the page is offered.
    assert_eq!(
        found.action(false),
        Some(UnsubscribeAction::Page {
            url: "https://list.example.test/u/opaque123".into()
        })
    );
}

#[test]
fn one_click_is_not_offered_without_a_signature_naming_both_fields() {
    let base = "List-Unsubscribe: <https://list.example.test/u/1>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n";
    // No signature at all.
    assert_eq!(read(base).unwrap().one_click, None);
    // A signature that leaves out List-Unsubscribe-Post.
    let partial =
        format!("{base}DKIM-Signature: v=1; d=example.test; h=from:list-unsubscribe; b=x\r\n");
    assert_eq!(read(&partial).unwrap().one_click, None);
    // The page stays available.
    assert!(read(base).unwrap().page.is_some());
}

#[test]
fn one_click_needs_the_exact_post_value_once() {
    let list = "List-Unsubscribe: <https://list.example.test/u/1>\r\n";
    for post in [
        "List-Unsubscribe-Post: List-Unsubscribe=One-Click&evil=1\r\n",
        "List-Unsubscribe-Post: something=else\r\n",
        "List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n",
    ] {
        let found = read(&format!("{list}{post}{DKIM}")).unwrap();
        assert_eq!(found.one_click, None, "{post}");
    }
    // Case and surrounding whitespace do not matter (RFC 5234 strings).
    let found = read(&format!(
        "{list}List-Unsubscribe-Post:  list-unsubscribe=one-click \r\n{DKIM}"
    ))
    .unwrap();
    assert!(found.one_click.is_some());
}

#[test]
fn mail_is_preferred_to_a_page_and_one_click_to_both() {
    let header = format!(
        "List-Unsubscribe: <https://list.example.test/u/1>, <mailto:leave@example.test?subject=unsubscribe%20me>\r\nList-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n{DKIM}"
    );
    let found = read(&header).unwrap();
    assert_eq!(found.action(true).unwrap().kind(), "oneClick");
    let UnsubscribeAction::Mail(mail) = found.action(false).unwrap() else {
        panic!("mail expected");
    };
    assert_eq!(mail.to, "leave@example.test");
    assert_eq!(mail.subject, "unsubscribe me");
    assert_eq!(mail.body, "");
}

#[test]
fn rfc_2369_examples_are_read() {
    // RFC 2369 section 3.2, with the example hosts made synthetic.
    let found =
        read("List-Unsubscribe: (Use this command to get off the list)\r\n     <mailto:list-manager@example.test?body=unsubscribe%20list>\r\n")
            .unwrap();
    let mail = found.mail.unwrap();
    assert_eq!(mail.to, "list-manager@example.test");
    assert_eq!(mail.subject, "unsubscribe");
    assert_eq!(mail.body, "unsubscribe list");

    let found = read("List-Unsubscribe: <mailto:list-off@example.test>\r\n").unwrap();
    assert_eq!(found.mail.unwrap().to, "list-off@example.test");

    // The http address of the last example is never kept; the mailto is.
    let found = read(
        "List-Unsubscribe: <http://www.example.test/list.cgi?cmd=unsub&lst=list>,\r\n    <mailto:list-request@example.test?subject=unsubscribe>\r\n",
    )
    .unwrap();
    assert_eq!(found.page, None);
    assert_eq!(found.mail.unwrap().to, "list-request@example.test");
}

#[test]
fn http_and_other_schemes_are_never_kept() {
    for uri in [
        "http://list.example.test/u",
        "ftp://list.example.test/u",
        "file:///etc/hosts",
        "javascript:alert(1)",
        "data:text/html,x",
    ] {
        assert_eq!(
            read(&format!("List-Unsubscribe: <{uri}>\r\n")),
            None,
            "{uri}"
        );
    }
}

#[test]
fn rules_of_rfc_2369_section_2_are_followed() {
    // Rule 1: a field not starting with '<' is ignored.
    assert_eq!(
        read("List-Unsubscribe: mailto:leave@example.test\r\n"),
        None
    );
    // Rule 2: text after an address without a comma ends the list.
    let found =
        read("List-Unsubscribe: <http://x.example.test/> junk <mailto:leave@example.test>\r\n");
    assert_eq!(found, None);
    // Rule 3: a sub-item that is not an address ends the list.
    let found =
        read("List-Unsubscribe: <http://x.example.test/>, junk, <mailto:leave@example.test>\r\n");
    assert_eq!(found, None);
    // Whitespace inside the brackets is ignored.
    let found = read("List-Unsubscribe: <https://list.example.test/u/\r\n ab cd>\r\n").unwrap();
    assert_eq!(
        found.page.as_deref(),
        Some("https://list.example.test/u/abcd")
    );
}

#[test]
fn two_fields_are_ignored() {
    let header = "List-Unsubscribe: <mailto:a@example.test>\r\nList-Unsubscribe: <mailto:b@example.test>\r\n";
    assert_eq!(read(header), None);
}

#[test]
fn unsafe_web_addresses_are_refused() {
    for uri in [
        "https://user:pass@list.example.test/u",
        "https://list.example.test@evil.example.test/u",
        "https://127.0.0.1/u",
        "https://[::1]/u",
        "https://10.0.0.1/u",
        "https://localhost/u",
        "https://printer.local/u",
        "https://intranet/u",
        "https://list.example.test:8080/u",
        "https://list.example.test/u\"x",
        "https://list.example.test/%zz",
        "https://list.example.test/<x>",
        "https://xn--/u",
        "https://-bad.example.test/u",
        "https://1.2.3.4.5/u",
        "https://127.0.0.0x1/u",
        "https://1.2.3.0x4/u",
        "https://foo.0x7f/u",
        "https://a.0x1/u",
        "https:list.example.test/u",
    ] {
        let found = read(&format!("List-Unsubscribe: <{uri}>\r\n"));
        assert_eq!(found, None, "{uri}");
    }
    // Port 443 written out, an upper-case scheme and host, a fragment.
    let found = read("List-Unsubscribe: <HTTPS://List.Example.Test:443/u?id=1#top>\r\n").unwrap();
    assert_eq!(
        found.page.as_deref(),
        Some("https://list.example.test/u?id=1")
    );
}

#[test]
fn unsafe_mail_addresses_are_refused() {
    for uri in [
        "mailto:a@example.test,b@example.test",
        "mailto:a@example.test?cc=b@example.test",
        "mailto:a@example.test?bcc=b@example.test",
        "mailto:a@example.test?to=b@example.test",
        "mailto:?to=b@example.test",
        "mailto:a@example.test?subject=x%0D%0ABcc:%20b@example.test",
        "mailto:a@example.test?subject=x%0ABcc:%20b@example.test",
        "mailto:a@localhost",
        "mailto:a@127.0.0.1",
        "mailto:%22a%20b%22@example.test",
        "mailto:a@example.test?body=%00",
        "mailto:a@example.test?subject=%FF",
        "mailto:a%40b@example.test",
        "mailto:a@127.0.0.0x1",
        "mailto:a@example.test?subject=%E2%80%AEevil",
        "mailto:a@example.test?body=%E2%80%8Bhidden",
        "mailto:a@example.test?subject=%EF%BB%BFx",
    ] {
        let found = read(&format!("List-Unsubscribe: <{uri}>\r\n"));
        assert_eq!(found.and_then(|f| f.mail), None, "{uri}");
    }
    // Other fields are dropped; a body keeps its line breaks.
    let found = read(
        "List-Unsubscribe: <mailto:leave@example.test?In-Reply-To=%3Cx%3E&body=line%201%0D%0Aline%202&attach=/etc/passwd>\r\n",
    )
    .unwrap();
    let mail = found.mail.unwrap();
    assert_eq!(mail.body, "line 1\nline 2");
    assert_eq!(mail.subject, "unsubscribe");
}

#[test]
fn lengths_are_capped() {
    let long_path = "a".repeat(MAX_URI_LEN);
    assert_eq!(
        read(&format!(
            "List-Unsubscribe: <https://list.example.test/{long_path}>\r\n"
        )),
        None
    );
    let long_subject = "s".repeat(MAX_SUBJECT_LEN + 1);
    assert_eq!(
        read(&format!(
            "List-Unsubscribe: <mailto:a@example.test?subject={long_subject}>\r\n"
        )),
        None
    );
    let long_body = "b".repeat(MAX_BODY_LEN + 1);
    assert_eq!(
        read(&format!(
            "List-Unsubscribe: <mailto:a@example.test?body={long_body}>\r\n"
        )),
        None
    );
    // A field longer than the cap is ignored as a whole.
    let many = format!("<mailto:a@example.test>, {}", "(c) ".repeat(MAX_FIELD_LEN));
    assert_eq!(read(&format!("List-Unsubscribe: {many}\r\n")), None);
    // Only the first addresses are read.
    let items: Vec<String> = (0..20)
        .map(|i| format!("<http://x{i}.example.test/>"))
        .chain(std::iter::once("<mailto:a@example.test>".to_owned()))
        .collect();
    assert_eq!(
        read(&format!("List-Unsubscribe: {}\r\n", items.join(", "))),
        None
    );
}

#[test]
fn garbage_is_ignored() {
    for value in [
        "",
        "<",
        "<>",
        "<<mailto:a@example.test>>",
        "(unclosed <mailto:a@example.test>",
        "((((((deep)))))) <mailto:a@example.test>",
        "<mailto:a@example.test",
        "<mailtö:a@example.test>",
        "=?utf-8?q?x?= <mailto:a@example.test>",
    ] {
        assert_eq!(
            read(&format!("List-Unsubscribe: {value}\r\n")),
            None,
            "{value}"
        );
    }
    // A long header of other fields is skipped, and their continuation
    // lines are not read into a field of ours.
    let noise = "X-Noise: a\r\n b\r\n".repeat(5000);
    let found = read(&format!(
        "{noise}List-Unsubscribe: <mailto:a@example.test>\r\nX-After: x\r\n <mailto:b@example.test>\r\n"
    ))
    .unwrap();
    assert_eq!(found.mail.unwrap().to, "a@example.test");
    // A field in the body is not a header field.
    let raw = b"From: a@example.test\r\n\r\nList-Unsubscribe: <mailto:a@example.test>\r\n";
    assert_eq!(of(raw), None);
    assert_eq!(of(b""), None);
}

#[test]
fn the_domain_is_the_target_of_the_action() {
    let found = read("List-Unsubscribe: <mailto:Leave@Lists.Example.Test>\r\n").unwrap();
    assert_eq!(found.action(true).unwrap().domain(), "lists.example.test");
    let found = read("List-Unsubscribe: <https://u.example.test/x>\r\n").unwrap();
    assert_eq!(found.action(true).unwrap().domain(), "u.example.test");
}

#[test]
fn the_one_click_request_has_the_rfc_8058_shape() {
    let request = one_click_request("https://list.example.test/u/1");
    assert_eq!(request.method, "POST");
    assert_eq!(request.url, "https://list.example.test/u/1");
    assert_eq!(request.body, b"List-Unsubscribe=One-Click");
    assert_eq!(
        request.headers,
        vec![(
            "Content-Type".to_owned(),
            "application/x-www-form-urlencoded".to_owned()
        )]
    );
    // No cookie, no authorization, nothing else (RFC 8058 section 3.1).
    assert!(!request.headers.iter().any(|(k, _)| {
        k.eq_ignore_ascii_case("cookie") || k.eq_ignore_ascii_case("authorization")
    }));
    assert_eq!(request.max_body, Some(ONE_CLICK_MAX_BODY));
}

#[test]
fn one_click_outcomes_read_plainly() {
    let answer = |status| {
        Ok(HttpResponse {
            status,
            headers: Vec::new(),
            body: Vec::new(),
        })
    };
    assert_eq!(one_click_outcome(answer(200)), Ok(()));
    assert_eq!(one_click_outcome(answer(204)), Ok(()));
    assert!(
        one_click_outcome(answer(302))
            .unwrap_err()
            .contains("redirect")
    );
    assert!(
        one_click_outcome(answer(404))
            .unwrap_err()
            .contains("HTTP 404")
    );
    assert!(
        one_click_outcome(Err(HttpError::Timeout))
            .unwrap_err()
            .contains("in time")
    );
    let refused = one_click_outcome(Err(HttpError::Network("refused".into()))).unwrap_err();
    assert!(refused.contains("could not be reached") && !refused.contains("refused"));
}

fn mailbox(remote: &str, role: Option<MailboxRole>) -> Mailbox {
    Mailbox {
        id: MailboxId(1),
        account: AccountId(1),
        remote_id: RemoteMailboxId(remote.into()),
        name: remote.into(),
        parent: None,
        role,
        total: None,
        unread: None,
        list_before: None,
        list_complete: false,
        backfill_cursor: None,
        backfill_done: false,
        access: None,
        local: false,
        local_role: None,
    }
}

#[test]
fn never_offered_for_junk() {
    let boxes = vec![
        mailbox("inbox", Some(MailboxRole::Inbox)),
        mailbox("junk", Some(MailboxRole::Junk)),
    ];
    let none = BTreeSet::new();
    let inbox = [RemoteMailboxId("inbox".into())];
    let junk = [RemoteMailboxId("junk".into())];
    assert!(may_offer(&none, &inbox, &boxes));
    assert!(!may_offer(&none, &junk, &boxes));
    let trash_boxes = vec![mailbox("trash", Some(MailboxRole::Trash))];
    assert!(!may_offer(
        &none,
        &[RemoteMailboxId("trash".into())],
        &trash_boxes
    ));
    let marked: BTreeSet<Keyword> = [Keyword::new("$Junk")].into_iter().collect();
    assert!(!may_offer(&marked, &inbox, &boxes));
    let mut local = mailbox("computer:junk", None);
    local.local_role = Some(MailboxRole::Junk);
    assert!(!may_offer(
        &none,
        &[RemoteMailboxId("computer:junk".into())],
        &[local]
    ));
}

#[test]
fn public_host_names() {
    for good in ["example.test", "list.example.test", "a-b.example.test."] {
        assert!(is_public_host_name(good), "{good}");
    }
    for bad in [
        "",
        "localhost",
        "a.localhost",
        "intranet",
        "printer.local",
        "svc.internal",
        "router.home.arpa",
        "1.0.0.127.in-addr.arpa",
        "127.0.0.0x1",
        "example.1test",
        "127.0.0.1",
        "[::1]",
        "a_b.example.test",
        "-a.example.test",
    ] {
        assert!(!is_public_host_name(bad), "{bad}");
    }
}
