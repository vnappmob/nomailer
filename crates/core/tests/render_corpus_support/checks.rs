//! The invariants of card ux-104, layer 1, applied to one raw message. Used
//! by the corpus test and by the opt-in comparison of a private folder
//! (layer 2), so both report the same findings.

#![allow(clippy::disallowed_types)] // the time budget needs a real clock; this is test code

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::time::{Duration, Instant};

use mail_parser::{MessageParser, PartKind};
use nomailer_core::message::{MESSAGE_CSP, MESSAGE_CSP_IMAGES, render_with};

use super::visible::{start_tags, visible_text, words};

/// Longest a single render may take. The aim is to catch work that grows
/// faster than the input (a quadratic pass over a long line, deep nesting),
/// not to measure speed: the corpus's slowest message takes a few
/// milliseconds in a release build, and tests run unoptimised on shared CI
/// machines, so the budget is a thousand times that.
pub const TIME_BUDGET: Duration = Duration::from_secs(5);

/// At least this share of the original's visible words (counted with
/// repeats) must survive. Below 1.0 on purpose: the sanitizer legitimately
/// drops the text of what it removes, such as the labels inside a `<form>`'s
/// controls or an `<svg>`. A loss beyond a tenth means content went missing.
pub const MIN_KEPT: f64 = 0.9;

pub struct Outcome {
    pub original_html: Option<String>,
    /// The document rendered with images blocked.
    pub rendered_html: Option<String>,
    /// The document rendered with images allowed, for the visual comparison
    /// of layer 2 (which swaps every picture for one placeholder).
    pub rendered_images_html: Option<String>,
    /// (invariant id, what was seen); never message text beyond counts and
    /// a few words that the invariant is about.
    pub failures: Vec<(&'static str, String)>,
    pub kept: f64,
    pub original_words: usize,
    pub new_words: Vec<String>,
}

/// The original HTML part, decoded by the core's charset rules (card
/// ux-105), so the invariants compare words, not decodings; the corpus
/// test `legacy_charsets_are_decoded` checks the decoding itself.
fn original_html(raw: &[u8]) -> Option<String> {
    let message = MessageParser::default().parse(raw)?;
    let html = message.html_body().next()?;
    if !matches!(html.kind(), PartKind::Html) {
        return None;
    }
    nomailer_core::charset::html_body(&message).map(|h| h.into_owned())
}

fn counts(words: &[String]) -> BTreeMap<&str, usize> {
    let mut map = BTreeMap::new();
    for w in words {
        *map.entry(w.as_str()).or_insert(0) += 1;
    }
    map
}

pub fn check(raw: &[u8]) -> Outcome {
    let mut out = Outcome {
        original_html: original_html(raw),
        rendered_html: None,
        rendered_images_html: None,
        failures: Vec::new(),
        kept: 1.0,
        original_words: 0,
        new_words: Vec::new(),
    };
    for allow in [false, true] {
        let started = Instant::now();
        let Ok(rendered) = catch_unwind(AssertUnwindSafe(|| render_with(raw, allow))) else {
            out.failures
                .push(("panic", format!("render panicked (images {allow})")));
            continue;
        };
        let elapsed = started.elapsed();
        if elapsed > TIME_BUDGET {
            out.failures.push((
                "time",
                format!("{} ms with images {allow}", elapsed.as_millis()),
            ));
        }
        let Some(doc) = rendered.html else {
            if out.original_html.is_some() {
                out.failures.push((
                    "no-html",
                    "the message has HTML but the result has none".into(),
                ));
            }
            continue;
        };
        if allow {
            out.rendered_images_html = Some(doc.clone());
        } else {
            out.rendered_html = Some(doc.clone());
        }
        let Some(original) = out.original_html.clone() else {
            continue;
        };
        security(&doc, allow, &mut out.failures);
        remote(&doc, allow, &mut out.failures);
        let (o_text, r_text) = (words(&visible_text(&original)), words(&visible_text(&doc)));
        if !allow {
            out.original_words = o_text.len();
            let o = counts(&o_text);
            let r = counts(&r_text);
            let mut new: Vec<String> = r
                .keys()
                .filter(|w| !o.contains_key(*w))
                .map(|w| (*w).to_owned())
                .collect();
            new.dedup();
            if !new.is_empty() {
                out.failures.push((
                    "new-words",
                    format!("{} word(s) the original does not show", new.len()),
                ));
            }
            out.new_words = new;
            if !o_text.is_empty() {
                let kept: usize = o
                    .iter()
                    .map(|(w, n)| (*n).min(*r.get(w).unwrap_or(&0)))
                    .sum();
                out.kept = kept as f64 / o_text.len() as f64;
                if out.kept < MIN_KEPT {
                    out.failures.push((
                        "kept-words",
                        format!(
                            "{:.0}% of {} visible words kept",
                            out.kept * 100.0,
                            o_text.len()
                        ),
                    ));
                }
            }
        }
        let (ot, rt) = (start_tags(&original), start_tags(&doc));
        let count = |tags: &[super::visible::Tag], name: &str, href: bool| {
            tags.iter()
                .filter(|t| t.name == name && (!href || t.attrs.iter().any(|(n, _)| n == "href")))
                .count()
        };
        if count(&rt, "a", true) > count(&ot, "a", true) {
            out.failures
                .push(("links", "more links than the original".into()));
        }
        if count(&rt, "img", false) > count(&ot, "img", false) {
            out.failures
                .push(("images", "more images than the original".into()));
        }
    }
    out
}

/// The document keeps its own policy and nothing that runs or leaves.
fn security(doc: &str, allow: bool, failures: &mut Vec<(&'static str, String)>) {
    let csp = if allow {
        MESSAGE_CSP_IMAGES
    } else {
        MESSAGE_CSP
    };
    let policy = format!("http-equiv=\"Content-Security-Policy\" content=\"{csp}\"");
    if !doc.starts_with("<!doctype html><html><head>") || doc.matches(&policy).count() != 1 {
        failures.push((
            "security",
            "the document's Content-Security-Policy is missing or changed".into(),
        ));
    }
    let lower = doc.to_ascii_lowercase();
    if lower.contains("javascript:") || lower.contains("vbscript:") {
        failures.push(("security", "a script URL is present".into()));
    }
    let mut metas = 0;
    for tag in start_tags(doc) {
        if matches!(
            tag.name.as_str(),
            "script"
                | "iframe"
                | "frame"
                | "object"
                | "embed"
                | "applet"
                | "base"
                | "link"
                | "form"
                | "svg"
                | "math"
                | "noscript"
                | "template"
        ) {
            failures.push(("security", format!("a <{}> element is present", tag.name)));
        }
        if tag.name == "meta" {
            metas += 1;
        }
        if tag.attrs.iter().any(|(n, _)| n.starts_with("on")) {
            failures.push(("security", format!("an event handler on <{}>", tag.name)));
        }
    }
    if metas != 4 {
        failures.push((
            "security",
            format!("{metas} <meta> elements, expected the frame's four"),
        ));
    }
}

/// Nothing is fetched without the reader's decision: blocked images leave no
/// address in an attribute that loads one, nor in a `url()`.
fn remote(doc: &str, allow: bool, failures: &mut Vec<(&'static str, String)>) {
    let loads = [
        "src",
        "srcset",
        "background",
        "poster",
        "data",
        "action",
        "formaction",
        "href",
    ];
    for tag in start_tags(doc) {
        if matches!(tag.name.as_str(), "a" | "area") {
            continue;
        }
        for (n, v) in &tag.attrs {
            let v = v.trim().to_ascii_lowercase();
            if loads.contains(&n.as_str()) {
                let remote = v.starts_with("http:")
                    || v.starts_with("//")
                    || (v.starts_with("https:") && !allow);
                if remote {
                    failures.push((
                        "remote",
                        format!("<{}> {n} holds a remote address", tag.name),
                    ));
                }
            }
        }
    }
    let lower = doc.to_ascii_lowercase();
    if lower.contains("@import") {
        failures.push(("remote", "an @import is present".into()));
    }
    let mut rest = lower.as_str();
    while let Some(i) = rest.find("url(") {
        rest = &rest[i + 4..];
        let arg = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '"' || c == '\'');
        if !(arg.starts_with("data:") || (allow && arg.starts_with("https:"))) {
            failures.push(("remote", "a url() that is not a data: address".into()));
        }
    }
}
