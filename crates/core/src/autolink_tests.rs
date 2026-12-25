//! Tests of addresses in text (card ux-140). Every host is synthetic.

use super::*;
use crate::links::{LinkReason, warn_address};
use crate::message::{RenderOptions, render_as, render_in};

const INBOX: Placement = Placement {
    junk: false,
    own: false,
};
const JUNK: Placement = Placement {
    junk: true,
    own: false,
};

/// The addresses of a text as (as written, what it opens).
fn found(text: &str) -> Vec<(&str, String)> {
    find(text)
        .into_iter()
        .map(|a| (&text[a.range], a.href))
        .collect()
}

/// Texts with one address, and what of it is the address.
#[test]
fn addresses_are_recognised() {
    for (text, address, href) in [
        (
            "https://example.test",
            "https://example.test",
            "https://example.test/",
        ),
        (
            "see http://example.test/a.",
            "http://example.test/a",
            "http://example.test/a",
        ),
        (
            "HTTPS://Example.TEST/Path",
            "HTTPS://Example.TEST/Path",
            "https://example.test/Path",
        ),
        (
            "www.example.test/reviews.",
            "www.example.test/reviews",
            "https://www.example.test/reviews",
        ),
        (
            "at WWW.Example.test:8443, or",
            "WWW.Example.test:8443",
            "https://www.example.test:8443/",
        ),
        (
            "http://intranet/wiki",
            "http://intranet/wiki",
            "http://intranet/wiki",
        ),
        // Punctuation of the sentence, and quotes.
        (
            "Is it https://example.test/a?",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "\"https://example.test/a\"",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "'https://example.test/a', then",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "“https://example.test/a”…",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "*https://example.test/a*",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "https://example.test/a...",
            "https://example.test/a",
            "https://example.test/a",
        ),
        // Brackets.
        (
            "(https://example.test/a)",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "(see https://example.test/a_(b)).",
            "https://example.test/a_(b)",
            "https://example.test/a_(b)",
        ),
        (
            "https://example.test/a[1]",
            "https://example.test/a[1]",
            "https://example.test/a[1]",
        ),
        (
            "[https://example.test/a]",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "(https://example.test)",
            "https://example.test",
            "https://example.test/",
        ),
        (
            "<https://example.test/a>",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "<https://example.test/a>.",
            "https://example.test/a",
            "https://example.test/a",
        ),
        // Query and fragment.
        (
            "https://example.test?a=1&b=2#c",
            "https://example.test?a=1&b=2#c",
            "https://example.test/?a=1&b=2#c",
        ),
        (
            "https://example.test/?u=https://b.example.test/",
            "https://example.test/?u=https://b.example.test/",
            "https://example.test/?u=https://b.example.test/",
        ),
        // Text of other scripts right next to it.
        (
            "tại:https://example.test/a",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "请看https://example.test/a。谢谢",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "请看https://example.test谢谢",
            "https://example.test",
            "https://example.test/",
        ),
        (
            "联系ann@example.test谢谢",
            "ann@example.test",
            "mailto:ann@example.test",
        ),
        (
            "https://example.test/Việt_Nam nhé",
            "https://example.test/Việt_Nam",
            "https://example.test/Vi%E1%BB%87t_Nam",
        ),
        (
            "https://example.test/a\u{a0}b",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "https://example.test/a\u{200b}",
            "https://example.test/a",
            "https://example.test/a",
        ),
        (
            "https://bücher.example.test/",
            "https://bücher.example.test/",
            "https://xn--bcher-kva.example.test/",
        ),
        (
            "http://192.0.2.7/a",
            "http://192.0.2.7/a",
            "http://192.0.2.7/a",
        ),
        (
            "http://[2001:db8::1]/a",
            "http://[2001:db8::1]/a",
            "http://[2001:db8::1]/a",
        ),
        // Email addresses.
        (
            "Write to lan.nguyen@example.test.",
            "lan.nguyen@example.test",
            "mailto:lan.nguyen@example.test",
        ),
        (
            "<ann+list@mail.example.test>",
            "ann+list@mail.example.test",
            "mailto:ann+list@mail.example.test",
        ),
        (
            "mailto:ann@example.test?subject=x",
            "ann@example.test",
            "mailto:ann@example.test",
        ),
        (
            "'ann@example.test'",
            "ann@example.test",
            "mailto:ann@example.test",
        ),
        (
            "o'neil@example.test",
            "o'neil@example.test",
            "mailto:o%27neil@example.test",
        ),
        (
            "50%off@example.test",
            "50%off@example.test",
            "mailto:50%25off@example.test",
        ),
        (
            "wait..ann@example.test",
            "ann@example.test",
            "mailto:ann@example.test",
        ),
        (
            "www.example.test@b.example.test",
            "www.example.test@b.example.test",
            "mailto:www.example.test@b.example.test",
        ),
    ] {
        assert_eq!(found(text), [(address, href.to_owned())], "{text}");
    }
}

#[test]
fn other_text_stays_text() {
    for text in [
        "example.test",
        "report.md and notes.example",
        "www.",
        "www.example",
        "www...",
        "https://",
        "https://.",
        "https://...",
        "xhttps://example.test",
        "awww.example.test",
        "ftp://ann@example.test/a",
        "ann@example",
        "@example.test",
        "ann@",
        "ann@@example.test",
        "a@b.test@c.test",
        "logo@2x.png",
        "ann@example.t",
        "ann@example.123",
        "ann@-example.test",
        // Only a part of the name would be read.
        "josé.ann@例え.test",
        "jösef@example.test",
        "ann@example.testé",
        "https://ex%61mple.test/",
        "https://a例え.test/",
        // Never the internal stand-in address.
        "https://nomailer-link.invalid/0123456789abcdef",
    ] {
        assert_eq!(found(text), [], "{text}");
    }
}

#[test]
fn several_addresses_are_found() {
    assert_eq!(
        found("https://a.test,https://b.test/x,https://c.test/y; ann@d.test,bob@e.test")
            .into_iter()
            .map(|(t, _)| t)
            .collect::<Vec<_>>(),
        [
            "https://a.test",
            "https://b.test/x",
            "https://c.test/y",
            "ann@d.test",
            "bob@e.test"
        ]
    );
}

#[test]
fn a_very_long_address_and_too_many_stay_text() {
    let long = format!(
        "https://example.test/{} ann@example.test",
        "a".repeat(9_000)
    );
    assert_eq!(found(&long).len(), 1);
    assert_eq!(find(&"https://a.test ".repeat(3_000)).len(), MAX_ADDED);
}

#[test]
fn text_is_split_without_loss() {
    let text = "Hi,\r\n\r\n  <https://example.test/a>\n\tann@example.test.\n\n";
    let (parts, links) = segments(text, INBOX).unwrap();
    assert_eq!(
        parts.iter().map(|p| p.text.as_str()).collect::<String>(),
        text
    );
    let hrefs: Vec<_> = parts.iter().filter_map(|p| p.href.as_deref()).collect();
    assert_eq!(hrefs, ["https://example.test/a", "mailto:ann@example.test"]);
    assert_eq!(links.len(), 1);
    assert!(!links[0].suspicious());
    assert!(segments("nothing here", INBOX).is_none());
}

/// The one listed link of a plain text, and the `href` its part carries.
fn checked(text: &str, place: Placement) -> (String, MessageLink) {
    let (parts, mut links) = segments(text, place).unwrap();
    assert_eq!(links.len(), 1, "{text}");
    (
        parts.into_iter().find_map(|p| p.href).unwrap(),
        links.remove(0),
    )
}

#[test]
fn suspicious_addresses_in_text_ask() {
    for (text, place, reason) in [
        ("http://192.0.2.7/login", INBOX, LinkReason::NumericHost),
        ("http://3221225991/login", INBOX, LinkReason::NumericHost),
        (
            "https://xn--bcher-kva.example.test/",
            INBOX,
            LinkReason::Punycode,
        ),
        ("https://bücher.example.test/", INBOX, LinkReason::Punycode),
        (
            "https://bank.example.com@example.test/",
            INBOX,
            LinkReason::UserInfo,
        ),
        ("www.example.test", JUNK, LinkReason::Junk),
    ] {
        let (href, link) = checked(text, place);
        assert_eq!(link.reasons, [reason], "{text}");
        assert_eq!(href, warn_address(link.id().unwrap()), "{text}");
        let html = render(&format!("<p>{text}</p>"), place, true);
        assert_eq!(html.links, [link], "{text}");
        assert!(
            html.html.unwrap().contains(&format!("href=\"{href}\"")),
            "{text}"
        );
    }
    let (href, _) = checked("https://example.test/", INBOX);
    assert_eq!(href, "https://example.test/");
    // An email address does not ask, in Junk either.
    let (parts, links) = segments("ann@example.test", JUNK).unwrap();
    assert_eq!(parts[0].href.as_deref(), Some("mailto:ann@example.test"));
    assert!(links.is_empty());
}

/// The text of an added link is its address: an address or a file name
/// inside it is no other site.
#[test]
fn an_address_within_the_address_does_not_ask() {
    for text in [
        "https://example.com/go?to=https://other.example.net/",
        "https://example.com/get?file=a.zip",
    ] {
        assert!(!checked(text, INBOX).1.suspicious(), "{text}");
        let shown = render(&format!("<p>{text}</p>"), INBOX, true);
        assert!(!shown.links[0].suspicious(), "{text}");
    }
}

fn wrapped(body: &str) -> String {
    wrap(body).replace(" data-nomailer-address=\"\"", "")
}

#[test]
fn html_text_is_wrapped() {
    for (body, expected) in [
        (
            "<p>See https://example.test/?a=1&amp;b=2.</p>",
            "<p>See <a href=\"https://example.test/?a=1&amp;b=2\">https://example.test/?a=1&amp;b=2</a>.</p>",
        ),
        (
            "&lt;https://example.test/a&gt;&nbsp;www.example.test",
            "&lt;<a href=\"https://example.test/a\">https://example.test/a</a>&gt;&nbsp;<a href=\"https://www.example.test/\">www.example.test</a>",
        ),
        (
            "<b>é &amp; ann@example.test</b>",
            "<b>é &amp; <a href=\"mailto:ann@example.test\">ann@example.test</a></b>",
        ),
        (
            "<div>https://a.test</div><div>b</div>",
            "<div><a href=\"https://a.test/\">https://a.test</a></div><div>b</div>",
        ),
        (
            "https://a.test<br>b",
            "<a href=\"https://a.test/\">https://a.test</a><br>b",
        ),
        (
            "a <i>https://a.test</i>, <i>https://b.test</i>",
            "a <i><a href=\"https://a.test/\">https://a.test</a></i>, <i><a href=\"https://b.test/\">https://b.test</a></i>",
        ),
    ] {
        assert_eq!(wrapped(body), expected);
    }
}

#[test]
fn linked_and_broken_up_text_is_left_alone() {
    for body in [
        "<a href=\"https://b.test/\">https://a.test/</a>",
        "<a href=\"https://b.test/\">see <b>https://a.test/</b> now</a>",
        "<a name=\"x\">https://a.test/</a>",
        // A link on a part would open something else than what is read.
        "https://exam<b>ple.test</b>",
        "https://a.te<wbr>st/x",
        "https://a.te<a href=\"https://b.test/\">st</a>",
        "<img alt=\"https://a.test/\" src=\"data:image/png;base64,AA==\">",
        "<p title=\"https://a.test/ >\">x &amp; y</p>",
    ] {
        assert_eq!(wrap(body), body);
    }
}

fn message(kind: &str, body: &str) -> Vec<u8> {
    format!("Subject: s\r\nContent-Type: text/{kind}; charset=utf-8\r\n\r\n{body}").into_bytes()
}

fn render(html: &str, place: Placement, text_links: bool) -> crate::message::RenderedMessage {
    render_as(
        &message("html", html),
        RenderOptions {
            place,
            text_links,
            ..RenderOptions::default()
        },
    )
}

#[test]
fn a_message_cannot_forge_the_marker() {
    let shown = render(
        "<a data-nomailer-address href=\"https://evil.example.net/\">bank.example.com</a>",
        INBOX,
        true,
    );
    assert_eq!(shown.links[0].reasons, [LinkReason::TextMismatch]);
    assert!(!shown.html.unwrap().contains(MARKER));
}

#[test]
fn links_of_the_sender_stay_as_they_are() {
    let html = "<style>a{color:red}</style><p><a href=\"https://a.example.com/x\" title=\"t\">a.example.com</a> \
        <a href=\"mailto:ann@example.test\">ann@example.test</a> <a href=\"http://192.0.2.7/\">here</a></p>";
    assert_eq!(render(html, INBOX, true), render(html, INBOX, false));
}

#[test]
fn switched_off_nothing_changes() {
    for (kind, body) in [
        ("html", "<p>https://example.test/a, ann@example.test</p>"),
        ("plain", "https://example.test/a, ann@example.test"),
    ] {
        let raw = message(kind, body);
        let off = render_as(&raw, RenderOptions::default());
        assert_eq!(off, render_in(&raw, false, INBOX));
        assert_eq!(off.text_segments, None);
        assert!(off.links.is_empty());
        assert!(!off.html.clone().unwrap_or_default().contains("<a"));
        // Switched on, the text itself stays the same.
        let on = render_as(
            &raw,
            RenderOptions {
                text_links: true,
                ..RenderOptions::default()
            },
        );
        assert_eq!(on.text, off.text);
        assert_eq!(on.links.len(), 1);
        assert_eq!(on.text_segments.is_some(), kind == "plain");
    }
}

/// Texts made to be read again and again.
#[test]
// A test's own timing; the core itself never reads the clock.
#[allow(clippy::disallowed_types)]
fn hostile_text_is_read_in_linear_time() {
    for part in [
        "https://",
        "https://a",
        "https://%",
        "https://a.b)",
        "http://[",
        "www.",
        "www.,",
        "www.é",
        "www.a.b)",
        "www.a.b@",
        "a@",
        "@",
        "a.",
        "a@a.",
        "a@a.bc",
        "((((",
        "https://a.b/(",
        "https://a.b/))))",
        "h",
        "é@",
        "&amp;",
        "<b>www.</b>",
        "<b>a@a.b</b>",
        "<a>https://a.bc)</a>",
    ] {
        let text = part.repeat(400_000 / part.len());
        let started = std::time::Instant::now();
        let _ = find(&text);
        let _ = wrap(&text);
        assert!(
            started.elapsed().as_secs_f64() < 1.0,
            "{part}: {:?}",
            started.elapsed()
        );
    }
}
