//! Tests of the suspicious-link check (card ux-101). Every host is
//! synthetic: reserved names (`example.com`, `.test`) and documentation
//! addresses (RFC 5737, RFC 3849).

use super::*;

const INBOX: Placement = Placement {
    junk: false,
    own: false,
};
const JUNK: Placement = Placement {
    junk: true,
    own: false,
};
const SENT: Placement = Placement {
    junk: false,
    own: true,
};

fn reasons(address: &str, text: &str, place: Placement) -> Vec<LinkReason> {
    classify(address, &[text], place)
        .map(|l| l.reasons)
        .unwrap_or_default()
}

#[test]
fn a_text_of_what_does_not_show_shows_nothing() {
    for text in [
        "",
        " \t\u{a0}\u{3000}",
        "\u{200b}",
        "\u{ad}\u{2060} ",
        "\u{3164}\u{2800}",
    ] {
        assert!(shows_nothing(text), "{text:?}");
    }
    for text in ["a", " \u{200b}1", ".", "\u{4e00}"] {
        assert!(!shows_nothing(text), "{text:?}");
    }
}

#[test]
fn a_differing_link_text_asks() {
    let link = classify(
        "https://login.harbor-billing.example.net/session?x=1",
        &["billing.harbor.example.com"],
        INBOX,
    )
    .unwrap();
    assert_eq!(link.reasons, [LinkReason::TextMismatch]);
    assert_eq!(
        link.shown_host.as_deref(),
        Some("billing.harbor.example.com")
    );
    assert_eq!(link.registrable.as_deref(), Some("example.net"));
    assert!(link.suspicious());
    assert!(warning_id(&link.href).is_some());
    assert_eq!(
        link.url,
        "https://login.harbor-billing.example.net/session?x=1"
    );
}

#[test]
fn text_forms_of_an_address_are_read() {
    for text in [
        "https://www.example.com/login",
        "HTTP://EXAMPLE.COM",
        "www.example.com",
        "example.com",
        "Example.Com.",
        "(example.com)",
        "Sign in at example.com today",
        "example.com/account",
        "exa\u{200b}mple.com",
        "example\u{ad}.com",
        "exam\u{3002}ple.com",
        "203.0.113.9",
    ] {
        assert_eq!(
            reasons("https://example.org/", text, INBOX),
            [LinkReason::TextMismatch],
            "{text}"
        );
    }
}

#[test]
fn the_same_site_does_not_ask() {
    for (address, text) in [
        ("https://www.example.com/a", "example.com"),
        ("https://billing.example.com/a", "www.example.com"),
        ("https://EXAMPLE.com./a", "example.com"),
        ("https://a.example.co.uk/", "shop.example.co.uk"),
        ("https://203.0.113.9/", "x"),
    ] {
        let r = reasons(address, text, INBOX);
        assert!(
            !r.contains(&LinkReason::TextMismatch),
            "{address} {text}: {r:?}"
        );
    }
    // A public suffix keeps two shops apart.
    assert_eq!(
        reasons("https://other.co.uk/", "shop.co.uk", INBOX),
        [LinkReason::TextMismatch]
    );
}

#[test]
fn text_that_is_not_an_address_does_not_ask() {
    for text in [
        "Click here",
        "Track your delivery",
        "Version 1.2 is out",
        "report.notatld",
        "",
        "   ",
        "...",
        "localhost",
    ] {
        assert!(
            reasons("https://example.org/", text, INBOX).is_empty(),
            "{text}"
        );
    }
}

#[test]
fn a_numeric_host_asks() {
    for address in [
        "http://203.0.113.7/invoice",
        "http://3405803783/",
        "http://0xcb.0x0.0x71.0x7/",
        "https://[2001:db8::1]/",
    ] {
        assert_eq!(
            reasons(address, "Invoice", INBOX),
            [LinkReason::NumericHost],
            "{address}"
        );
    }
    let link = classify("http://3405803783/", &["x"], INBOX).unwrap();
    assert_eq!(link.host, "203.0.113.7");
    assert_eq!(link.registrable, None);
}

#[test]
fn a_punycode_host_asks_and_shows_both_forms() {
    let link = classify(
        "https://track.xn--hrbor-supplies-vtl.test/parcel",
        &["Track your delivery"],
        INBOX,
    )
    .unwrap();
    assert_eq!(link.reasons, [LinkReason::Punycode]);
    assert_eq!(link.ascii_host, "track.xn--hrbor-supplies-vtl.test");
    assert!(!link.host.contains("xn--"), "{}", link.host);
    // A Unicode host in the message is encoded by the parser, so it asks
    // too.
    assert_eq!(
        reasons("https://h\u{0430}rbor.example.com/", "Open", INBOX),
        [LinkReason::Punycode]
    );
}

#[test]
fn a_user_name_in_the_address_asks() {
    let link = classify(
        "https://billing.example.com@203.0.113.7/verify",
        &["https://billing.example.com/verify"],
        INBOX,
    )
    .unwrap();
    assert_eq!(
        link.reasons,
        [
            LinkReason::UserInfo,
            LinkReason::TextMismatch,
            LinkReason::NumericHost
        ]
    );
    assert_eq!(link.userinfo.as_deref(), Some("billing.example.com"));
    assert_eq!(link.host, "203.0.113.7");
    assert_eq!(
        reasons("https://user:pa%20ss@example.com/", "Open", INBOX),
        [LinkReason::UserInfo]
    );
    assert_eq!(
        classify("https://user:pa%20ss@example.com/", &["x"], INBOX)
            .unwrap()
            .userinfo
            .as_deref(),
        Some("user:pa ss")
    );
}

#[test]
fn junk_asks_for_every_web_link() {
    assert_eq!(
        reasons("https://www.example.com/offers", "Offers", JUNK),
        [LinkReason::Junk]
    );
    assert_eq!(
        reasons("https://203.0.113.7@example.net/", "example.com", JUNK),
        [
            LinkReason::UserInfo,
            LinkReason::TextMismatch,
            LinkReason::Junk
        ]
    );
}

#[test]
fn own_mail_skips_the_text_and_junk_checks() {
    assert!(reasons("https://example.org/", "example.com", SENT).is_empty());
    let both = Placement {
        junk: true,
        own: true,
    };
    assert!(reasons("https://example.org/", "Open", both).is_empty());
    assert_eq!(
        reasons("http://203.0.113.7/", "example.com", SENT),
        [LinkReason::NumericHost]
    );
}

#[test]
fn only_web_addresses_are_classified() {
    assert!(classify("mailto:a@example.com", &["example.org"], JUNK).is_none());
    assert!(classify("#top", &["example.org"], JUNK).is_none());
    assert!(classify("not an address", &["x"], JUNK).is_none());
}

#[test]
fn canonical_hrefs_and_the_reserved_host() {
    assert_eq!(
        canonical_web_href("  HTTPS://Example.COM\\a\\b?q=1#f ").as_deref(),
        Some("https://example.com/a/b?q=1#f")
    );
    assert_eq!(
        canonical_web_href("https://ex\tample.com/").as_deref(),
        Some("https://example.com/")
    );
    for forged in [
        "https://nomailer-link.invalid/0123456789abcdef",
        "HTTPS://NOMAILER-LINK.INVALID/0123456789abcdef",
        "https://nomailer-link.invalid./0123456789abcdef",
        "http://nomailer-link.invalid/0123456789abcdef",
        "https://x@nomailer-link.invalid/0123456789abcdef",
        "https://nomailer-link%2Einvalid/0123456789abcdef",
        "https://nomailer\u{ff0d}link\u{3002}invalid/0123456789abcdef",
    ] {
        assert_eq!(canonical_web_href(forged), None, "{forged}");
    }
    assert_eq!(
        canonical_web_href("https:///nohost"),
        Some("https://nohost/".into())
    );
    assert_eq!(canonical_web_href("javascript:alert(1)"), None);
    assert_eq!(canonical_web_href("http://"), None);
}

#[test]
fn warning_ids_are_exact() {
    let id = "0123456789abcdef";
    assert_eq!(warning_id(&warn_address(id)), Some(id));
    for other in [
        "https://nomailer-link.invalid/0123456789ABCDEF",
        "https://nomailer-link.invalid/0123456789abcde",
        "https://nomailer-link.invalid/0123456789abcdef0",
        "https://nomailer-link.invalid/0123456789abcdef?x",
        "https://nomailer-link.invalid.example.com/0123456789abcdef",
        "https://nomailer-link.invalid:443/0123456789abcdef",
        "http://nomailer-link.invalid/0123456789abcdef",
    ] {
        assert_eq!(warning_id(other), None, "{other}");
    }
}

#[test]
fn the_same_link_gets_the_same_id() {
    let a = classify("http://203.0.113.7/", &["x"], INBOX).unwrap();
    let b = classify("http://203.0.113.7/", &["y"], INBOX).unwrap();
    let c = classify("http://203.0.113.8/", &["x"], INBOX).unwrap();
    assert_eq!(a.href, b.href);
    assert_ne!(a.href, c.href);
}

// ---- the document pass -------------------------------------------------------

#[test]
fn rewrite_replaces_only_suspicious_hrefs() {
    let body = "<p>Sign in at <a href=\"https://login.example.net/s?a=1&amp;b=2\" rel=\"noopener noreferrer\">billing.example.com</a> \
        or read <a href=\"https://example.com/news\">the news</a>.</p>";
    let (out, links) = rewrite(body, INBOX);
    assert_eq!(links.len(), 2);
    let bad = &links[0];
    assert_eq!(bad.url, "https://login.example.net/s?a=1&b=2");
    assert_eq!(bad.reasons, [LinkReason::TextMismatch]);
    assert!(out.contains(&format!("href=\"{}\"", bad.href)), "{out}");
    assert!(!out.contains("login.example.net"), "{out}");
    assert!(out.contains("href=\"https://example.com/news\""), "{out}");
    assert!(!links[1].suspicious());
    assert_eq!(links[1].href, "https://example.com/news");
}

#[test]
fn rewrite_reads_text_across_inline_and_hidden_markup() {
    for inner in [
        "pay<span>pal</span>.example.com",
        "<b>paypal.example.com</b><span style=\"display:none\"> pay now</span>",
        "<div style=\"display:inline\">paypal.example</div><div style=\"display:inline\">.com</div>",
        "paypal\u{200b}.example.com",
        "<img alt=\"logo\" src=\"data:image/png;base64,AA==\"> paypal.example.com",
    ] {
        let body = format!("<a href=\"https://evil.example.net/\">{inner}</a>");
        let (out, links) = rewrite(&body, INBOX);
        assert_eq!(links.len(), 1, "{inner}");
        assert_eq!(links[0].reasons, [LinkReason::TextMismatch], "{inner}");
        assert!(!out.contains("evil.example.net"), "{inner}: {out}");
    }
}

#[test]
fn rewrite_handles_area_nesting_and_attributes_with_markup() {
    let body = "<map><area href=\"http://203.0.113.7/\" alt=\"example.com\"></map>\
        <a title=\"a > b\" href=\"https://example.com/\">x</a>\
        <a>no address</a><a href=\"#top\">top</a><a href=\"mailto:a@example.com\">example.org</a>";
    let (out, links) = rewrite(body, INBOX);
    assert_eq!(links.len(), 2, "{links:?}");
    assert_eq!(
        links[0].reasons,
        [LinkReason::TextMismatch, LinkReason::NumericHost]
    );
    assert!(!out.contains("203.0.113.7"), "{out}");
    assert!(
        out.contains("title=\"a > b\" href=\"https://example.com/\""),
        "{out}"
    );
    assert!(out.contains("href=\"#top\"") && out.contains("href=\"mailto:a@example.com\""));
}

#[test]
fn rewrite_lists_each_link_once_and_caps_plain_ones() {
    let mut body = String::new();
    for i in 0..(MAX_LISTED + 10) {
        body.push_str(&format!("<a href=\"https://example.com/{i}\">x</a>"));
    }
    body.push_str("<a href=\"http://203.0.113.7/\">x</a><a href=\"http://203.0.113.7/\">y</a>");
    let (_, links) = rewrite(&body, INBOX);
    assert_eq!(links.len(), MAX_LISTED + 1);
    assert!(links.last().unwrap().suspicious());
}

#[test]
fn rewrite_leaves_a_body_without_links_unchanged() {
    let body = "<p>Hello &amp; welcome &lt;friend&gt;</p><br><table><tr><td>x</td></tr></table>";
    let (out, links) = rewrite(body, JUNK);
    assert_eq!(out, body);
    assert!(links.is_empty());
}

// ---- QA review of card ux-101 ---------------------------------------------------

#[test]
fn format_controls_and_lookalike_dots_do_not_hide_an_address() {
    for text in [
        "paypal\u{200e}.com",
        "paypal\u{200f}.com",
        "\u{202e}paypal.com",
        "pay\u{202a}pal.com\u{202c}",
        "\u{2066}paypal.com\u{2069}",
        "paypal\u{2024}com",
        "paypal\u{ff0e}com",
        "paypal\u{fe52}com",
        "pay\u{34f}pal.com",
    ] {
        assert_eq!(
            reasons("https://evil.example.net/", text, INBOX),
            [LinkReason::TextMismatch],
            "{text:?}"
        );
    }
}

#[test]
fn a_dotted_word_that_does_not_parse_still_counts() {
    // `%` cannot be in a host, but the reader sees an address.
    assert_eq!(
        reasons("https://evil.example.net/", "paypal.com%", INBOX),
        [LinkReason::TextMismatch]
    );
}

#[test]
fn an_at_sign_does_not_hide_an_address() {
    let link = classify("https://evil.example.net/", &["pay@pal.com"], INBOX).unwrap();
    assert_eq!(link.reasons, [LinkReason::TextMismatch]);
    assert_eq!(link.shown_host.as_deref(), Some("pal.com"));
    // The same site after the @ does not ask.
    assert!(reasons("https://example.com/", "support@example.com", INBOX).is_empty());
}

#[test]
fn punctuation_inside_a_word_does_not_hide_an_address() {
    for text in [
        "Login:paypal.com",
        "Account;paypal.com",
        "(paypal.com)/help",
        "»paypal.com«",
    ] {
        assert_eq!(
            reasons("https://evil.example.net/", text, INBOX),
            [LinkReason::TextMismatch],
            "{text}"
        );
    }
}

#[test]
fn link_text_with_a_user_name_shows_that_name() {
    let link = classify(
        "https://evil.example.net/",
        &["https://paypal.com@evil.example.net/"],
        INBOX,
    )
    .unwrap();
    assert_eq!(link.reasons, [LinkReason::TextMismatch]);
    assert_eq!(link.shown_host.as_deref(), Some("paypal.com"));
}

#[test]
fn the_user_name_shown_has_no_format_controls() {
    let link = classify(
        "https://pay%E2%80%AEmoc.lap@evil.example.net/",
        &["x"],
        INBOX,
    )
    .unwrap();
    assert_eq!(link.userinfo.as_deref(), Some("paymoc.lap"));
}

#[test]
fn picture_alt_text_inside_a_link_is_read() {
    let body = "<a href=\"https://evil.example.net/\"><img alt=\"paypal.com\" src=\"data:image/png;base64,AA==\"></a>";
    let (out, links) = rewrite(body, INBOX);
    assert_eq!(links[0].reasons, [LinkReason::TextMismatch]);
    assert!(!out.contains("evil.example.net"), "{out}");
}

#[test]
// A test's own timing; the core itself never reads the clock.
#[allow(clippy::disallowed_types)]
fn many_links_are_listed_quickly() {
    let mut body = String::new();
    for i in 0..30_000 {
        body.push_str(&format!("<a href=\"https://example.com/{i}\">x</a>"));
    }
    let started = std::time::Instant::now();
    let (_, links) = rewrite(&body, JUNK);
    assert_eq!(links.len(), 30_000);
    assert!(
        started.elapsed().as_secs_f64() < 2.0,
        "{:?}",
        started.elapsed()
    );
}

#[test]
fn inert_removes_every_link_address() {
    let body = "<p><a href=\"https://example.com/a\" title=\"x > y\">a</a> \
        <a href=\"mailto:a@example.com\">m</a><map><area href=\"http://203.0.113.7/\" alt=\"z\"></map>\
        <a href=\"#top\">t</a></p>";
    let out = inert(body);
    assert!(!out.contains("href"), "{out}");
    assert!(
        out.contains("title=\"x > y\"") && out.contains(">a</a>"),
        "{out}"
    );
}
