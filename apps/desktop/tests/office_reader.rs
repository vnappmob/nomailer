//! The reader process of Office files as the shell runs it (card ux-142, D120): the app's own
//! binary, started with the reader's argument, asked over its pipes and held to its memory limit.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Cursor, Write};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use tauri::ipc::InvokeResponseBody;

// The shell's side, as it is in the app. The app is a binary, so a test cannot link to it.
#[allow(dead_code)]
#[path = "../src/office/failure.rs"]
mod failure;
#[allow(dead_code)]
#[path = "../src/office/host.rs"]
mod host;
#[path = "../src/office/memory.rs"]
mod memory;
#[allow(dead_code)]
#[path = "../src/office/wire.rs"]
mod wire;

use host::Reader;
use memory::LIMIT;

const W: &str = "http://schemas.openxmlformats.org/wordprocessingml/2006/main";

struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Dir {
        let dir = std::env::temp_dir().join(format!("office-reader-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        Dir(dir)
    }

    fn file(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let file = self.0.join(name);
        std::fs::write(&file, bytes).unwrap();
        file
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A document of plain paragraphs whose text part is about `bytes` long.
fn document(bytes: usize) -> Vec<u8> {
    let mut body = format!(r#"<w:document xmlns:w="{W}"><w:body>"#);
    let mut n = 0;
    while body.len() < bytes {
        n += 1;
        body.push_str(&format!(
            "<w:p><w:r><w:t>Paragraph {n} of a synthetic document about nothing in particular.</w:t></w:r></w:p>"
        ));
    }
    body.push_str("</w:body></w:document>");
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in [
        ("[Content_Types].xml", types),
        ("_rels/.rels", rels),
        ("word/document.xml", &body),
    ] {
        zip.start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(text.as_bytes()).unwrap();
    }
    zip.finish().unwrap().into_inner()
}

fn start(file: &Path, limit: u64) -> Reader {
    let program = Path::new(env!("CARGO_BIN_EXE_nomailer-desktop"));
    Reader::start(program, file, limit, |_| {}).unwrap()
}

fn asked(reader: &Reader, method: &str, args: Value) -> Result<Value, String> {
    let answer = tauri::async_runtime::block_on(reader.ask(method, args));
    match answer {
        Ok(InvokeResponseBody::Json(text)) => Ok(serde_json::from_str(&text).unwrap()),
        Ok(InvokeResponseBody::Raw(bytes)) => Ok(json!(bytes.len())),
        Err(why) => {
            let why: Value = serde_json::from_str(&why).unwrap();
            Err(why["code"].as_str().unwrap().to_owned())
        }
    }
}

fn layout() -> Value {
    json!({ "markup": false, "lines": false })
}

#[cfg(unix)]
fn runs(pid: u32) -> bool {
    let ps = std::process::Command::new("ps")
        .args(["-o", "pid=", "-p", &pid.to_string()])
        .output()
        .unwrap();
    !ps.stdout.is_empty()
}

#[test]
fn a_document_is_read_within_the_limit_and_the_reader_goes_with_its_window() {
    let dir = Dir::new("normal");
    let reader = start(&dir.file("file.docx", &document(20_000)), LIMIT);
    // Nothing is told of a file that was not checked.
    assert_eq!(
        asked(&reader, "wordLayout", layout()).unwrap_err(),
        "not_open"
    );
    let opened = asked(&reader, "open", Value::Null).unwrap();
    assert_eq!(
        opened,
        json!({ "format": "docx", "macros": false, "simplified": false })
    );
    let laid = asked(&reader, "wordLayout", layout()).unwrap();
    assert!(laid["pages"].as_array().is_some_and(|p| p.len() > 1));
    // It has no question that writes.
    assert_eq!(
        asked(&reader, "wordEdit", json!({})).unwrap_err(),
        "bad_question"
    );

    #[cfg(unix)]
    {
        let pid = reader.pid();
        assert!(runs(pid));
        drop(reader);
        assert!(!runs(pid));
    }
}

/// A small limit stands in for a file that would need more than the real one.
#[test]
fn a_reader_above_its_limit_is_ended_and_says_why() {
    let dir = Dir::new("memory");
    let file = dir.file("file.docx", &document(3 << 19));
    let limit = 40 << 20;

    let reader = start(&file, limit);
    let begun = Instant::now();
    let opened = asked(&reader, "open", Value::Null);
    let why = match opened {
        Ok(_) => asked(&reader, "wordLayout", layout()).unwrap_err(),
        Err(why) => why,
    };
    assert_eq!(why, "memory");
    assert!(begun.elapsed() < Duration::from_secs(15));
    // And keeps saying it.
    assert_eq!(asked(&reader, "open", Value::Null).unwrap_err(), "memory");

    // The same file is read under the real limit.
    let reader = start(&file, LIMIT);
    asked(&reader, "open", Value::Null).unwrap();
    asked(&reader, "wordLayout", layout()).unwrap();
}

#[test]
fn a_reader_that_ends_on_its_own_is_noticed() {
    let dir = Dir::new("ended");
    let reader = start(&dir.file("file.docx", &document(20_000)), LIMIT);
    asked(&reader, "open", Value::Null).unwrap();
    #[cfg(unix)]
    {
        let killed = std::process::Command::new("kill")
            .args(["-9", &reader.pid().to_string()])
            .status();
        assert!(killed.unwrap().success());
        assert_eq!(
            asked(&reader, "wordLayout", layout()).unwrap_err(),
            "reader_stopped"
        );
    }
}

/// Opt-in, only when asked: opens every file of `NOMAILER_OFFICE_DIR` as a window does and prints
/// what the reader used at most, how long the first drawing took and how it ended. Numbers of a
/// release build only mean something (`--release`).
#[test]
#[ignore = "opt-in measurement; needs NOMAILER_OFFICE_DIR"]
fn office_peaks() {
    let dir = std::env::var_os("NOMAILER_OFFICE_DIR").expect("NOMAILER_OFFICE_DIR");
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    files.sort();
    for file in files {
        let begun = Instant::now();
        let reader = start(&file, LIMIT);
        let end = shown(&reader).err().unwrap_or_else(|| "shown".into());
        let time = begun.elapsed().as_millis();
        // What the window asks next: the rest of the document, and time for a large sheet.
        let rest = asked(&reader, "wordLayout", layout()).err();
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        let wait = if name.ends_with(".xlsx") { 2000 } else { 300 };
        std::thread::sleep(Duration::from_millis(wait));
        let peak = reader.peak() >> 20;
        let rest = rest.filter(|why| end == "shown" && why == "memory");
        println!(
            "{name:<24} {end:<14} {time:>6} ms  peak {peak:>4} MB  {}",
            rest.unwrap_or_default()
        );
    }
}

/// Asks what a window asks until something can be drawn.
fn shown(reader: &Reader) -> Result<(), String> {
    let opened = asked(reader, "open", Value::Null)?;
    match opened["format"].as_str() {
        Some("docx") => {
            let first = json!({ "markup": false, "lines": false, "firstPages": 2 });
            let laid = asked(reader, "wordLayout", first)?;
            let page = json!({ "page": 0, "version": laid["fileVersion"], "markup": false, "lines": false });
            asked(reader, "wordPage", page)?;
        }
        Some("xlsx") => {
            let tabs = asked(reader, "tabs", Value::Null)?;
            let sheet = &tabs["sheets"][0]["name"];
            asked(reader, "layout", json!({ "sheet": sheet }))?;
            let area = json!({ "row": 0, "col": 0, "rows": 64, "cols": 16 });
            asked(
                reader,
                "tile",
                json!({ "sheet": sheet, "area": area, "locale": "en" }),
            )?;
        }
        _ => {
            let laid = asked(reader, "deckLayout", json!({ "locale": "en" }))?;
            let slide = json!({ "slide": 0, "version": laid["fileVersion"], "locale": "en" });
            asked(reader, "deckSlide", slide)?;
        }
    }
    Ok(())
}
