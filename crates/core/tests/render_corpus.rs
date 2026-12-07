//! Rendering fidelity, layers 1 and 2 of card ux-104 (D100; "Rendering
//! fidelity tests" in `docs/02-architecture.md`).
//!
//! Layer 1 renders every message of `tests/render-corpus/` through the core
//! and checks the invariants in `render_corpus_support/checks.rs`; it runs in
//! `cargo test` and so in `scripts/ci.sh`. Layer 2 is the opt-in test
//! `render_folder_dump` that `scripts/render-compare.sh` runs on a private
//! folder; it never runs in CI and writes nothing into the repository.

#![allow(clippy::unwrap_used, clippy::expect_used, clippy::disallowed_methods)] // tests read the corpus from disk

#[path = "render_corpus_support/checks.rs"]
mod checks;
#[path = "render_corpus_support/visible.rs"]
mod visible;

use std::path::{Path, PathBuf};

/// Messages that fail an invariant because of a sanitizer bug that is not
/// fixed yet: (file, invariant id, reason). A listed failure is tolerated;
/// the test fails when a listed pair stops failing, so the list cannot go
/// stale. Fix the bug, then delete the line.
const KNOWN_FAILURES: &[(&str, &str, &str)] = &[
    (
        "syn-center-font.eml",
        "new-words",
        "removing the unknown elements marquee and blink glues the text on either side into one word",
    ),
    (
        "syn-center-font.eml",
        "kept-words",
        "same cause: the glued word is not the original's",
    ),
    (
        "syn-forms.eml",
        "new-words",
        "removing select, option and textarea leaves their text glued together",
    ),
    (
        "syn-forms.eml",
        "kept-words",
        "same cause: the glued words are not the original's",
    ),
    (
        "syn-hidden-preheader.eml",
        "new-words",
        "the hidden attribute is dropped, so content the message hides becomes visible",
    ),
    (
        "syn-noscript-template.eml",
        "new-words",
        "the content of noscript is shown as escaped markup (the parser reads it as text), so a tracking pixel inside noscript appears as source code",
    ),
];

fn corpus_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/render-corpus")
}

fn emls(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|e| e == "eml"))
        .collect();
    files.sort();
    files
}

#[test]
fn the_corpus_renders_within_the_invariants() {
    let files = emls(&corpus_dir());
    assert!(
        files.len() >= 30,
        "the corpus has shrunk to {} files",
        files.len()
    );
    let mut unexpected = Vec::new();
    let mut seen_known = Vec::new();
    for file in &files {
        let name = file.file_name().unwrap().to_string_lossy().into_owned();
        let outcome = checks::check(&std::fs::read(file).unwrap());
        for (id, what) in &outcome.failures {
            if KNOWN_FAILURES.iter().any(|(f, i, _)| *f == name && i == id) {
                seen_known.push((name.clone(), *id));
            } else {
                let words = if *id == "new-words" {
                    format!(" {:?}", outcome.new_words)
                } else {
                    String::new()
                };
                unexpected.push(format!("{name}: [{id}] {what}{words}"));
            }
        }
    }
    for (f, i, reason) in KNOWN_FAILURES {
        assert!(
            seen_known.iter().any(|(n, id)| n == f && id == i),
            "{f} no longer fails [{i}] ({reason}); remove it from KNOWN_FAILURES"
        );
    }
    assert!(
        unexpected.is_empty(),
        "invariants broken:\n{}",
        unexpected.join("\n")
    );
}

/// The title of a full document is not text of the message: the regression
/// that started card ux-104, checked here on the whole corpus pattern.
#[test]
fn a_documents_title_words_do_not_appear_in_the_result() {
    let raw = std::fs::read(corpus_dir().join("syn-full-document.eml")).unwrap();
    let html = nomailer_core::message::render_with(&raw, false)
        .html
        .unwrap();
    assert!(
        !html.contains("zebra"),
        "the <title> text leaked into the document"
    );
}

/// Layer 2, step one: for each `.eml` in `NOMAILER_RENDER_DIR`, writes the
/// original HTML part, the rendered document (images allowed, so the comparison can treat pictures alike) and the
/// results of the invariants into `NOMAILER_RENDER_OUT`, named by index.
/// Prints counts only. Run through `scripts/render-compare.sh`.
#[test]
#[ignore = "layer 2 of card ux-104: opt-in, reads a private folder"]
fn render_folder_dump() {
    let (Ok(dir), Ok(out)) = (
        std::env::var("NOMAILER_RENDER_DIR"),
        std::env::var("NOMAILER_RENDER_OUT"),
    ) else {
        panic!("set NOMAILER_RENDER_DIR and NOMAILER_RENDER_OUT (use scripts/render-compare.sh)");
    };
    let out = PathBuf::from(out);
    std::fs::create_dir_all(&out).unwrap();
    let mut results = Vec::new();
    let (mut html, mut failing) = (0usize, 0usize);
    for (i, file) in emls(Path::new(&dir)).iter().enumerate() {
        let outcome = checks::check(&std::fs::read(file).unwrap());
        let index = format!("{i:04}");
        let mut files = serde_json::Map::new();
        if let (Some(o), Some(r)) = (&outcome.original_html, &outcome.rendered_images_html) {
            html += 1;
            std::fs::write(out.join(format!("{index}-original.html")), o).unwrap();
            std::fs::write(out.join(format!("{index}-rendered.html")), r).unwrap();
            files.insert("html".into(), true.into());
        }
        if !outcome.failures.is_empty() {
            failing += 1;
        }
        results.push(serde_json::json!({
            "index": index,
            "file": file.file_name().unwrap().to_string_lossy(),
            "html": files.contains_key("html"),
            "words": outcome.original_words,
            "kept": outcome.kept,
            "newWords": outcome.new_words,
            "failures": outcome.failures.iter().map(|(id, what)| serde_json::json!({"id": id, "what": what})).collect::<Vec<_>>(),
        }));
    }
    std::fs::write(
        out.join("results.json"),
        serde_json::to_vec_pretty(&results).unwrap(),
    )
    .unwrap();
    println!(
        "messages: {}, with HTML: {html}, failing an invariant: {failing}",
        results.len()
    );
}

/// The invariants compare the result with the same parser's reading of the
/// message, so a wrong charset would pass them. These check the words
/// themselves: (file, expected text, known failure). A known failure follows
/// the policy of `KNOWN_FAILURES`.
#[test]
fn legacy_charsets_are_decoded() {
    let cases: [(&str, &str, Option<&str>); 10] = [
        ("syn-charset-windows-1252.eml", "caf\u{e9}", None),
        (
            "syn-charset-windows-1252.eml",
            "\u{201c}quoted\u{201d}",
            None,
        ),
        (
            "syn-charset-iso-2022-jp.eml",
            "\u{3053}\u{3093}\u{306b}\u{3061}\u{306f}",
            None,
        ),
        ("syn-charset-gb18030.eml", "\u{4f60}\u{597d}", None),
        ("syn-charset-missing.eml", "caf\u{e9}", None),
        (
            "syn-charset-wrong.eml",
            "caf\u{e9}",
            Some("UTF-8 bytes under a declared us-ascii charset are not decoded as UTF-8"),
        ),
        (
            "syn-charset-meta-only.eml",
            "caf\u{e9}",
            Some("a charset declared only in a <meta> element is not used"),
        ),
        ("syn-base64-body.eml", "gr\u{f6}\u{df}er", None),
        ("syn-alternative-both.eml", "caf\u{e9}", None),
        ("syn-bidi.eml", "\u{5e9}\u{5dc}\u{5d5}\u{5dd}", None),
    ];
    let mut problems = Vec::new();
    for (file, expected, known) in cases {
        let raw = std::fs::read(corpus_dir().join(file)).unwrap();
        let html = nomailer_core::message::render_with(&raw, false)
            .html
            .unwrap_or_default();
        match (html.contains(expected), known) {
            (false, None) => {
                problems.push(format!("{file}: {expected:?} missing from the document"))
            }
            (true, Some(reason)) => {
                problems.push(format!(
                    "{file} no longer fails ({reason}); remove the known failure"
                ));
            }
            _ => {}
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
