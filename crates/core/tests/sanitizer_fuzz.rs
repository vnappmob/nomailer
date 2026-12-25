//! Property tests of the HTML sanitizer and the message renderer (card
//! ux-104, layer 3): seeded random and mutated markup, checked against the
//! security invariants in `support/invariants.rs`. Deterministic: a failing
//! case prints its seed and index, and a shrunk input as an escaped string.
//! The longer, coverage-guided run is the `fuzz/` directory ("Fuzzing the
//! sanitizer" in `docs/02-architecture.md`).

// A test, not the portable core: it reads the clock and the environment.
#![allow(
    clippy::expect_used,
    clippy::disallowed_types,
    clippy::disallowed_methods
)]

mod support;

use std::time::{Duration, Instant};

use nomailer_core::css::sanitize_style_sheet_reporting;
use nomailer_core::links;
use nomailer_core::message::{
    RenderOptions, html_document_with, quote_document, render_as, render_with, sanitize_html_with,
};
use support::invariants::{check_document, check_fragment, check_sanitize};

/// xorshift64*; no dependency, same sequence everywhere.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn pick<'a>(&mut self, items: &[&'a str]) -> &'a str {
        items[self.below(items.len())]
    }
    fn chance(&mut self, percent: usize) -> bool {
        self.below(100) < percent
    }
}

const TAGS: &[&str] = &[
    "script",
    "style",
    "title",
    "iframe",
    "object",
    "embed",
    "svg",
    "math",
    "template",
    "noscript",
    "base",
    "meta",
    "link",
    "form",
    "input",
    "button",
    "textarea",
    "select",
    "a",
    "img",
    "image",
    "area",
    "table",
    "td",
    "tr",
    "div",
    "span",
    "p",
    "b",
    "i",
    "pre",
    "code",
    "font",
    "center",
    "body",
    "html",
    "head",
    "frameset",
    "frame",
    "video",
    "audio",
    "source",
    "details",
    "marquee",
    "xmp",
    "plaintext",
    "listing",
    "noembed",
    "noframes",
    "foreignObject",
    "annotation-xml",
    "mglyph",
    "malignmark",
    "mi",
    "mtext",
    "desc",
    "use",
    "animate",
    "set",
    "select",
    "option",
    "caption",
    "col",
    "colgroup",
    "li",
    "ul",
    "ol",
    "blockquote",
    "h1",
    "br",
    "hr",
    "wbr",
];

const SCHEMES: &[&str] = &[
    "javascript:alert(1)",
    "JaVaScRiPt:alert(1)",
    "java\tscript:alert(1)",
    "java\nscript:alert(1)",
    "java\rscript:alert(1)",
    "java&#x09;script:alert(1)",
    "java&#10;script:alert(1)",
    "&#106;avascript:alert(1)",
    "&#x6A;&#x61;vascript&colon;alert(1)",
    "&Tab;javascript:alert(1)",
    " \u{1}javascript:alert(1)",
    "\u{0}javascript:alert(1)",
    "jav\u{0}ascript:alert(1)",
    "vbscript:msgbox(1)",
    "VBScript:x",
    "data:text/html,<script>alert(1)</script>",
    "data:text/html;base64,PHNjcmlwdD5hbGVydCgxKTwvc2NyaXB0Pg==",
    "data:image/svg+xml,<svg onload=alert(1)>",
    "data:image/png;base64,iVBORw0KGgo=",
    "https://tracker.example.test/p.gif",
    "http://tracker.example.test/p.gif",
    "//tracker.example.test/p.gif",
    "HTTPS://tracker.example.test/p.gif",
    "cid:inline@example.test",
    "mailto:a@example.test",
    "\u{202e}javascript:alert(1)",
    "\u{200b}javascript:alert(1)",
    "https://example.test/\"onmouseover=\"alert(1)",
    "'><script>alert(1)</script>",
    "x",
    "",
];

const ATTRS: &[&str] = &[
    "href",
    "src",
    "srcset",
    "background",
    "poster",
    "action",
    "formaction",
    "xlink:href",
    "data",
    "cite",
    "style",
    "class",
    "id",
    "name",
    "onclick",
    "onerror",
    "onload",
    "OnMouseOver",
    "onfocus",
    "autofocus",
    "srcdoc",
    "is",
    "xmlns",
    "xmlns:xlink",
    "http-equiv",
    "content",
    "charset",
    "rel",
    "target",
    "ping",
    "type",
    "width",
    "height",
    "bgcolor",
    "align",
    "dir",
    "lang",
    "title",
    "alt",
    "usemap",
    "contenteditable",
    "tabindex",
    "role",
    "slot",
    "nonce",
];

const CSS: &[&str] = &[
    "color:red",
    "background:url(https://tracker.example.test/a.png)",
    "background:url( 'http://tracker.example.test/a.png' )",
    "background-image:url(//tracker.example.test/a.png)",
    "background:u\\72l(https://tracker.example.test/a.png)",
    "background:\\75 rl(https://tracker.example.test/a.png)",
    "background:url(data:image/png;base64,iVBORw0KGgo=)",
    "background:url(data:text/html,<script>alert(1)</script>)",
    "width:expression(alert(1))",
    "width:expr/**/ession(alert(1))",
    "width:\\65 xpression(alert(1))",
    "width:\\000065xpression(alert(1))",
    "background:\\75\\72\\6c(https://tracker.example.test/a.png)",
    "background:ur\\6c(javascript:alert(1))",
    "background:url(javascript:alert(1))",
    "background:url(\"java\\73cript:alert(1)\")",
    "@\\69mport 'https://tracker.example.test/x.css'",
    "behavior:url(x.htc)",
    "-moz-binding:url(https://tracker.example.test/x.xml#x)",
    "@import url(https://tracker.example.test/x.css)",
    "@import 'https://tracker.example.test/x.css'",
    "@font-face{src:url(https://tracker.example.test/f.woff)}",
    "@media screen{a{background:url(https://tracker.example.test/a.png)}}",
    "a{content:\"</style><script>alert(1)</script>\"}",
    "a{content:'</style><img src=x onerror=alert(1)>'}",
    "a{background:url(\"</style><script>alert(1)</script>\")}",
    "/* unterminated comment",
    "a{b:c} /* </style><script>alert(1)</script> */",
    "list-style:url(https://tracker.example.test/a.png)",
    "cursor:url(https://tracker.example.test/a.cur),auto",
    "filter:url(https://tracker.example.test/a.svg#f)",
    "position:fixed;top:0;left:0;width:100%;height:100%",
    "a{{{{{{{",
    "}}}}}}",
    "\\",
    "u\\0072l(https://tracker.example.test/x)",
    "background:URL(https://tracker.example.test/x)",
    "background:url(  https://tracker.example.test/x  )",
    // `&` in the address of a `url()` (card ux-110), and entity tricks
    // around it.
    "background:url(https://tracker.example.test/p.jpg?a=1&b=2) no-repeat center / cover",
    "background:url(https://tracker.example.test/p.jpg?a=1&amp;b=2)",
    "background-image:url('https://tracker.example.test/p?a&amp;b')",
    "background:url(\"https://tracker.example.test/p?a&#38;b\")",
    "background:url(https://tracker.example.test/p?&lt;/style&gt;&lt;script&gt;alert(1)&lt;/script&gt;)",
    "background:url(https://tracker.example.test/p?&#60;/style&#62;)",
    "background:url(https://tracker.example.test/p?&amp;lt;/style&amp;gt;)",
    "background:url(https://tracker.example.test/p?a&</style><script>alert(1)</script>)",
    "background:url(https://tracker.example.test/p?a&quot;);color:red",
    "background:url(https://tracker.example.test/p) &lt;",
    "background:url(https://u1.ct.sendgrid.net/wf/open?upn=a&amp;b=c)",
    "font-family:\"A&amp;B\"",
    "background:url(http://&#60/style)",
    "background:url(https://tracker.example.test/p?&lt/style)",
    // The same inside a rule, so a `<style>` block keeps them as
    // declarations (qa review of card ux-110).
    "p{background:url(https://tracker.example.test/p?a=1&b=2)}",
    "p{background:url(https://tracker.example.test/p?&lt;/style&gt;)}",
    "p{background:url(https://tracker.example.test/p?&#60;/style&#62;)}",
    "p{background:url(http://&#60/style)}",
    "p{background:url(https://tracker.example.test/p?&amplt/style)}",
    "p{background:url(https://tracker.example.test/p?&amp;lt;/style)}",
];

const FRAGMENTS: &[&str] = &[
    "<!--",
    "-->",
    "<!-- unclosed comment <script>alert(1)</script>",
    "<!--[if IE]><script>alert(1)</script><![endif]-->",
    "<!--[if !mso]><!--><img src=x onerror=alert(1)><!--<![endif]-->",
    "<![CDATA[<script>alert(1)</script>]]>",
    "<![CDATA[",
    "]]>",
    "<?xml version=\"1.0\"?>",
    "<!DOCTYPE html>",
    "<!ENTITY x \"y\">",
    "</style>",
    "</script>",
    "</title>",
    "</textarea>",
    "</noscript>",
    "</template>",
    "</svg>",
    "</math>",
    "</select>",
    "</table>",
    "</p>",
    "</br>",
    "<",
    ">",
    "\"",
    "'",
    "=",
    "&",
    "&lt;script&gt;",
    "&#60;script&#62;",
    "&amp;lt;script&amp;gt;",
    "&#0;",
    "&#x110000;",
    "&notanentity;",
    "\u{0}",
    "\u{202e}",
    "\u{2066}",
    "\u{feff}",
    "\u{ad}",
    "\r\n",
    "\u{85}",
    "\u{2028}",
    "<svg><style><img src=x onerror=alert(1)></style></svg>",
    "<math><mtext><table><mglyph><style><!--</style><img title=\"--&gt;&lt;img src=1 onerror=alert(1)&gt;\">",
    "<noscript><p title=\"</noscript><img src=x onerror=alert(1)>\">",
    "<template><script>alert(1)</script></template>",
    "<form><math><mtext></form><form><mglyph><style></math><img src onerror=alert(1)>",
    "<select><template><option></option></template></select>",
    "<table><td><style><img src=x onerror=alert(1)></style>",
    "<a href=\"javascript:alert(1)\">x</a>",
    "<img src=\"https://tracker.example.test/p.gif\" width=1 height=1>",
    "<base href=\"https://tracker.example.test/\">",
    "<meta http-equiv=\"refresh\" content=\"0;url=https://tracker.example.test/\">",
    "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src *\">",
    "<link rel=stylesheet href=\"https://tracker.example.test/a.css\">",
    "<style>@import url(https://tracker.example.test/a.css);</style>",
    "<style>a{content:\"</style><script>alert(1)</script>\"}</style>",
    "<iframe srcdoc=\"<script>alert(1)</script>\"></iframe>",
    "<object data=\"javascript:alert(1)\"></object>",
    "<embed src=\"javascript:alert(1)\">",
    "<xmp><script>alert(1)</script></xmp>",
    "<plaintext>",
    "<title><script>alert(1)</script></title>",
    "<textarea><script>alert(1)</script></textarea>",
];

fn text(rng: &mut Rng) -> String {
    let n = rng.below(12);
    (0..n)
        .map(|_| match rng.below(12) {
            0 => ' ',
            1 => '\n',
            2 => '\u{e9}',
            3 => '\u{0}',
            4 => '\u{202e}',
            5 => '\u{4e2d}',
            _ => (b'a' + rng.below(26) as u8) as char,
        })
        .collect()
}

fn attribute(rng: &mut Rng) -> String {
    let name = rng.pick(ATTRS);
    let value = if rng.chance(30) {
        rng.pick(CSS).to_owned()
    } else {
        rng.pick(SCHEMES).to_owned()
    };
    // Quoting is part of the tag soup: double, single, none, broken.
    match rng.below(7) {
        0 => format!(" {name}='{value}'"),
        1 => format!(" {name}={value}"),
        2 => format!(" {name}=\"{value}"),
        3 => format!(" {name}"),
        4 => format!("/{name}=\"{value}\""),
        _ => format!(" {name}=\"{value}\""),
    }
}

fn tag(rng: &mut Rng) -> String {
    let name = rng.pick(TAGS);
    let name = if rng.chance(20) {
        name.to_uppercase()
    } else {
        name.to_owned()
    };
    if rng.chance(25) {
        return format!("</{name}>");
    }
    let mut out = format!("<{name}");
    for _ in 0..rng.below(4) {
        out.push_str(&attribute(rng));
    }
    if rng.chance(10) {
        out.push('/');
    }
    if !rng.chance(5) {
        out.push('>');
    }
    out
}

/// Tag soup: a run of tags, text, fragments and style text.
fn soup(rng: &mut Rng) -> String {
    let mut out = String::new();
    for _ in 0..1 + rng.below(30) {
        match rng.below(10) {
            0..=4 => out.push_str(&tag(rng)),
            5 | 6 => out.push_str(&text(rng)),
            7 => out.push_str(rng.pick(FRAGMENTS)),
            8 => {
                out.push_str("<style>");
                for _ in 0..1 + rng.below(4) {
                    out.push_str(rng.pick(CSS));
                    out.push_str(rng.pick(&[";", "}", "{", " ", ""]));
                }
                if rng.chance(70) {
                    out.push_str("</style>");
                }
            }
            _ => out.push_str(rng.pick(SCHEMES)),
        }
    }
    out
}

/// A seed document, then random edits at the byte level, keeping UTF-8.
fn mutate(rng: &mut Rng, seeds: &[String]) -> String {
    let mut s = seeds[rng.below(seeds.len())].clone();
    for _ in 0..1 + rng.below(6) {
        let at = floor_boundary(&s, rng.below(s.len() + 1));
        match rng.below(5) {
            0 => s.insert_str(at, rng.pick(FRAGMENTS)),
            1 => s.insert_str(at, &tag(rng)),
            2 => {
                let end = floor_boundary(&s, (at + rng.below(20)).min(s.len()));
                s.replace_range(at..end, "");
            }
            3 => {
                let end = floor_boundary(&s, (at + rng.below(30)).min(s.len()));
                let copy = s[at..end].to_owned();
                s.insert_str(at, &copy);
            }
            _ => s.insert_str(at, rng.pick(SCHEMES)),
        }
    }
    s
}

fn floor_boundary(s: &str, mut at: usize) -> usize {
    while !s.is_char_boundary(at) {
        at -= 1;
    }
    at
}

fn seeds() -> Vec<String> {
    let mut seeds: Vec<String> = FRAGMENTS.iter().map(|s| (*s).to_owned()).collect();
    seeds.push(
        "<html><head><title>t</title><style>a{color:red}</style></head><body>\
         <table><tr><td style=\"background:url(https://tracker.example.test/a.png)\">\
         <a href=\"https://example.test/\">link</a><img src=\"cid:x@example.test\"></td></tr></table>\
         </body></html>"
            .to_owned(),
    );
    seeds.push(
        "<div><p>Hello <b>there</b></p><blockquote><p>quoted</p></blockquote>\
         <img src=\"https://example.test/p.png\" alt=\"p\"></div>"
            .to_owned(),
    );
    seeds
}

/// Escapes non-printing and non-ASCII characters so a failing input can be
/// pasted into a test.
fn escaped(s: &str) -> String {
    s.escape_default().to_string()
}

/// Delta debugging on characters: removes chunks while `fails` still holds.
fn shrink(input: &str, fails: &dyn Fn(&str) -> bool) -> String {
    let mut chars: Vec<char> = input.chars().collect();
    let mut chunk = chars.len().div_ceil(2).max(1);
    let started = Instant::now();
    while chunk >= 1 && started.elapsed() < Duration::from_secs(20) {
        let mut at = 0;
        let mut removed = false;
        while at < chars.len() {
            let end = (at + chunk).min(chars.len());
            let mut candidate = chars.clone();
            candidate.drain(at..end);
            let s: String = candidate.iter().collect();
            if fails(&s) {
                chars = candidate;
                removed = true;
            } else {
                at = end;
            }
        }
        if !removed {
            if chunk == 1 {
                break;
            }
            chunk = chunk.div_ceil(2);
        }
    }
    chars.into_iter().collect()
}

/// Per-input time cap in a debug build. The sanitizer is linear in the input
/// apart from `ammonia`'s own parse; a few KiB takes milliseconds.
const TIME_CAP: Duration = Duration::from_secs(2);

/// Runs `check` on `input`, turning a panic and a slow run into an error.
fn guarded(input: &str, check: &dyn Fn(&str) -> Result<(), String>) -> Result<(), String> {
    let started = Instant::now();
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| check(input)));
    let took = started.elapsed();
    match result {
        Err(_) => Err("panic".into()),
        Ok(Err(e)) => Err(e),
        Ok(Ok(())) if took > TIME_CAP => Err(format!("slow: {took:?}")),
        Ok(Ok(())) => Ok(()),
    }
}

fn run(name: &str, seed: u64, cases: usize, check: &dyn Fn(&str) -> Result<(), String>) {
    let seeds = seeds();
    let mut rng = Rng(seed ^ seed_offset().wrapping_mul(0x9E37_79B9_7F4A_7C15));
    for index in 0..cases {
        let input = if rng.chance(50) {
            soup(&mut rng)
        } else {
            mutate(&mut rng, &seeds)
        };
        if let Err(first) = guarded(&input, check) {
            let small = shrink(&input, &|s| guarded(s, check).is_err());
            let reason = guarded(&small, check).err().unwrap_or(first);
            panic!(
                "{name}: invariant broken (seed {seed:#x}, case {index}): {reason}\n\
                 shrunk input: \"{}\"\nfull input: \"{}\"",
                escaped(&small),
                escaped(&input)
            );
        }
    }
}

/// Cases per test; `NOMAILER_FUZZ_CASES` raises it for a longer run (and
/// `NOMAILER_FUZZ_SEED` moves the sequence). The default keeps the whole file
/// under about ten seconds in a debug build.
fn cases() -> usize {
    std::env::var("NOMAILER_FUZZ_CASES")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(5000)
}

fn seed_offset() -> u64 {
    std::env::var("NOMAILER_FUZZ_SEED")
        .ok()
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

#[test]
fn sanitize_blocking_images_keeps_the_invariants() {
    run("sanitize/blocked", 0x1001, cases(), &|s| {
        check_sanitize(s, false)
    });
}

#[test]
fn sanitize_allowing_images_keeps_the_invariants() {
    run("sanitize/images", 0x1002, cases(), &|s| {
        check_sanitize(s, true)
    });
}

/// A raw message around `html` in the shapes a real one has.
fn wrap(html: &str, shape: usize) -> Vec<u8> {
    match shape % 4 {
        0 => format!("Subject: s\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}").into_bytes(),
        1 => format!(
            "Subject: s\r\nMIME-Version: 1.0\r\nContent-Type: multipart/alternative; boundary=\"b\"\r\n\r\n\
             --b\r\nContent-Type: text/plain\r\n\r\nplain\r\n\
             --b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n--b--\r\n"
        )
        .into_bytes(),
        2 => {
            // Quoted-printable: escape `=` and keep lines short enough.
            let qp = html.replace('=', "=3D").replace("\r\n", "\n").replace('\n', "=0A=\r\n");
            format!(
                "Subject: s\r\nContent-Type: text/html; charset=utf-8\r\n\
                 Content-Transfer-Encoding: quoted-printable\r\n\r\n{qp}"
            )
            .into_bytes()
        }
        _ => format!(
            "Subject: s\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=\"b\"\r\n\r\n\
             --b\r\nContent-Type: text/html; charset=utf-8\r\n\r\n{html}\r\n\
             --b\r\nContent-Type: image/png\r\nContent-ID: <x@example.test>\r\n\
             Content-Transfer-Encoding: base64\r\n\r\niVBORw0KGgo=\r\n--b--\r\n"
        )
        .into_bytes(),
    }
}

#[test]
fn render_keeps_the_invariants() {
    for (n, allow) in [false, true].into_iter().enumerate() {
        run(
            if allow {
                "render/images"
            } else {
                "render/blocked"
            },
            0x2001 + n as u64,
            cases() / 2,
            &|s| {
                for shape in 0..4 {
                    let rendered = render_with(&wrap(s, shape), allow);
                    if let Some(doc) = rendered.html {
                        check_document(&doc, allow).map_err(|e| format!("shape {shape}: {e}"))?;
                    }
                }
                Ok(())
            },
        );
    }
}

/// `html` without the links added around addresses in the text.
fn without_added_links(html: &str) -> String {
    let mut out = String::new();
    let mut rest = html;
    while let Some(at) = rest.find(" data-nomailer-address=\"\">") {
        let start = rest[..at].rfind("<a href=\"").expect("an added link");
        out.push_str(&rest[..start]);
        rest = &rest[at + " data-nomailer-address=\"\">".len()..];
        let end = rest.find("</a>").expect("the end of an added link");
        // Only text is inside.
        assert!(!rest[..end].contains('<'), "{:?}", &rest[..end]);
        out.push_str(&rest[..end]);
        rest = &rest[end + "</a>".len()..];
    }
    out + rest
}

/// Addresses in the text as links (card ux-140): the same invariants, and
/// nothing but the added links differs from the document without them.
#[test]
fn addresses_as_links_keep_the_invariants() {
    run("render/text-links", 0x6001, cases() / 2, &|s| {
        let seeded = s
            .replacen(' ', " https://example.test/?a=1&amp;b=(2) ", 2)
            .replacen('>', ">www.example.test/a, ann@example.test", 3);
        for html in [s, seeded.as_str()] {
            let raw = wrap(html, 0);
            let options = RenderOptions {
                text_links: true,
                ..RenderOptions::default()
            };
            let on = render_as(&raw, options).html.unwrap_or_default();
            let off = render_with(&raw, false).html.unwrap_or_default();
            check_document(&on, false)?;
            if without_added_links(&on) != off {
                return Err("more than the added links changed".into());
            }
            let text = String::from_utf8_lossy(&raw);
            if let Some((parts, _)) = nomailer_core::autolink::segments(&text, options.place)
                && parts.iter().map(|p| p.text.as_str()).collect::<String>() != text
            {
                return Err("the parts are not the text".into());
            }
        }
        Ok(())
    });
}

#[test]
fn documents_and_inert_quotes_keep_the_invariants() {
    run("document/quote", 0x3001, cases(), &|s| {
        // The sanitized body is what the shell frames; `links::inert` and
        // `quote_document` take serialized HTML, so they get the clean one.
        let (clean, _) = sanitize_html_with(s, false);
        let inert = links::inert(&clean);
        check_fragment(&inert, false).map_err(|e| format!("inert: {e}"))?;
        let quote = quote_document(&clean, false);
        let head = html_document_with("", false);
        let head = head.strip_suffix("</body></html>").unwrap_or(&head);
        let body = quote
            .split_once("</style></head><body>")
            .and_then(|(_, rest)| rest.strip_suffix("</body></html>"))
            .ok_or("quote document has an unexpected shape")?;
        if !quote.contains("Content-Security-Policy") || head.is_empty() {
            return Err("quote document without a policy".into());
        }
        check_fragment(body, false).map_err(|e| format!("quote: {e}"))?;
        // The same functions on the raw input, which is not their contract
        // but must never panic.
        let _ = links::inert(s);
        let _ = quote_document(s, false);
        let _ = html_document_with(s, true);
        Ok(())
    });
}

/// The original of a reply or forward (card ux-134, D115): what the editor
/// and the blocked frame get names no remote picture as a source, and what
/// a save lets through is stable and sent only over `https:`.
#[test]
fn originals_keep_the_invariants() {
    use nomailer_core::compose::{
        block_remote_pictures, inline_images, sanitize_composed, sanitize_for_editor,
    };
    run("original", 0x5001, cases() / 2, &|s| {
        let (clean, _) = sanitize_html_with(s, true);
        let editor = sanitize_for_editor(&clean);
        check_fragment(&editor, false).map_err(|e| format!("editor: {e}"))?;
        let saved = sanitize_composed(&editor);
        check_fragment(&saved, false).map_err(|e| format!("saved: {e}"))?;
        if sanitize_composed(&saved) != saved {
            return Err("saving again changes the body".into());
        }
        let (sent, _) = inline_images(&saved, "m@example.test");
        check_fragment(&sent, true).map_err(|e| format!("sent: {e}"))?;
        if sent.contains(" data-original-src=") {
            return Err("a marker is sent".into());
        }
        // The frame's policy stops CSS addresses; pictures are replaced.
        let blocked = block_remote_pictures(&clean);
        check_fragment(&blocked, true).map_err(|e| format!("blocked: {e}"))?;
        // Raw input is not their contract, but they must never panic, and
        // a save takes whatever the editor sends.
        let _ = block_remote_pictures(s);
        let direct = sanitize_composed(s);
        check_fragment(&direct, false).map_err(|e| format!("direct: {e}"))?;
        Ok(())
    });
}

#[test]
fn style_sheets_keep_the_invariants() {
    run("css", 0x4001, cases(), &|s| {
        for allow in [false, true] {
            let (out, _, _) = sanitize_style_sheet_reporting(s, allow);
            // The scoped CSS goes inside a style element: it must hold no
            // `<` and nothing the other checks forbid.
            let probe = format!("<style>{out}</style>");
            check_fragment(&probe, allow).map_err(|e| format!("css (images {allow}): {e}"))?;
        }
        Ok(())
    });
}

#[test]
fn the_checker_catches_what_it_should() {
    // Guards against a checker that passes everything.
    assert!(check_fragment("<script>x</script>", false).is_err());
    assert!(check_fragment("<p onclick=\"x\">", false).is_err());
    assert!(check_fragment("<a href=\"java&#9;script:x\">", false).is_err());
    assert!(check_fragment("<img src=\"https://a.example.test/x\">", false).is_err());
    assert!(check_fragment("<img src=\"https://a.example.test/x\">", true).is_ok());
    assert!(
        check_fragment(
            "<p style=\"background:url(https://a.example.test/x)\">",
            false
        )
        .is_err()
    );
    assert!(check_fragment("<style>a{b:c}</style><p>x &lt; y</p>", false).is_ok());
    assert!(check_fragment("<p>a < b</p>", false).is_err());
    assert!(check_document("<html></html>", false).is_err());
}

/// Finding of card ux-104, layer 3, fixed in card ux-105: `cite` of
/// `blockquote`, `q`, `del` and `ins` goes through the same URL filter as
/// `href`, so `javascript:` and entity-encoded variants do not survive.
#[test]
fn cite_attribute_drops_script_urls() {
    let input = include_str!("../../../fuzz/regressions/cite-script-url.html");
    let (out, _) = sanitize_html_with(input, false);
    assert!(!out.to_ascii_lowercase().contains("javascript:"), "{out}");
}

/// Finding of card sec-02 (coverage-guided run of the `css` target): a `;`
/// inside a `[...]` block of a value belongs to the value (CSS Syntax 3,
/// "consume a simple block"), as the sanitizer reads it, so
/// `aeg:x[a;-moz-binding:u;]` is one declaration of `aeg`. The checker split
/// it there and reported a `-moz-binding` declaration that no browser sees.
#[test]
fn a_semicolon_in_a_bracket_block_stays_in_the_value() {
    let input = include_str!("../../../fuzz/regressions/css-bracket-block.css");
    let (out, _, _) = sanitize_style_sheet_reporting(input, false);
    let probe = format!("<style>{out}</style>");
    assert!(check_fragment(&probe, false).is_ok(), "{probe:?}");
    // A declaration of its own is still caught.
    assert!(check_fragment("<style>a{x:[b];-moz-binding:u}</style>", false).is_err());
}
