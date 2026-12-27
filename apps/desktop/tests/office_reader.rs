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

/// A workbook of one sheet with `rows` rows of texts.
fn workbook(rows: usize) -> Vec<u8> {
    let mut sheet = String::from("<worksheet><sheetData>");
    for n in 1..=rows {
        sheet.push_str("<row>");
        for c in 0..8 {
            sheet.push_str(&format!(
                r#"<c t="inlineStr"><is><t>Delivery {n} of round {c}, on time</t></is></c>"#
            ));
        }
        sheet.push_str("</row>");
    }
    sheet.push_str("</sheetData></worksheet>");
    let kind = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
    let rels = |target: &str, what: &str| {
        format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="{kind}/{what}" Target="{target}"/></Relationships>"#
        )
    };
    let book = format!(
        r#"<workbook xmlns:r="{kind}"><sheets><sheet name="A" sheetId="1" r:id="r"/></sheets></workbook>"#
    );
    stored(&[
        ("_rels/.rels", &rels("xl/workbook.xml", "officeDocument")),
        ("xl/workbook.xml", &book),
        (
            "xl/_rels/workbook.xml.rels",
            &rels("sheet.xml", "worksheet"),
        ),
        ("xl/sheet.xml", &sheet),
    ])
}

/// A document of plain paragraphs whose text part is about `bytes` long. `run` begins each text.
fn document(bytes: usize, run: &str) -> Vec<u8> {
    let mut body = format!(r#"<w:document xmlns:w="{W}"><w:body>"#);
    let mut n = 0;
    while body.len() < bytes {
        n += 1;
        body.push_str(&format!(
            "<w:p>{run}<w:t>Paragraph {n} of a synthetic document about nothing in particular.</w:t></w:r></w:p>"
        ));
    }
    body.push_str("</w:body></w:document>");
    let types = r#"<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types"><Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/><Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>"#;
    let rels = r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>"#;
    stored(&[
        ("[Content_Types].xml", types),
        ("_rels/.rels", rels),
        ("word/document.xml", &body),
    ])
}

fn stored(parts: &[(&str, &str)]) -> Vec<u8> {
    let mut zip = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for (name, text) in parts {
        zip.start_file(*name, zip::write::SimpleFileOptions::default())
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
    let reader = start(&dir.file("file.docx", &document(20_000, "<w:r>")), LIMIT);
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

/// The reader takes the memory itself, so that this holds whatever the engine makes of a file. The
/// question exists in debug builds only.
#[cfg(debug_assertions)]
#[test]
fn a_reader_above_its_limit_is_ended_and_says_why() {
    let dir = Dir::new("memory");
    let file = dir.file("file.docx", &document(20_000, "<w:r>"));
    let hold = |megabytes: u64| json!({ "megabytes": megabytes });

    let reader = start(&file, LIMIT);
    asked(&reader, "open", Value::Null).unwrap();
    // Well below the limit nothing happens, and the memory is given back.
    let below = (LIMIT >> 20) / 2;
    assert_eq!(asked(&reader, "hold", hold(below)).unwrap(), json!(below));
    asked(&reader, "wordLayout", layout()).unwrap();

    let begun = Instant::now();
    let above = (LIMIT >> 20) * 4;
    assert_eq!(asked(&reader, "hold", hold(above)).unwrap_err(), "memory");
    assert!(begun.elapsed() < Duration::from_secs(15));
    // And keeps saying it.
    assert_eq!(asked(&reader, "open", Value::Null).unwrap_err(), "memory");

    // The same file is read by the next reader.
    let reader = start(&file, LIMIT);
    asked(&reader, "open", Value::Null).unwrap();
    asked(&reader, "wordLayout", layout()).unwrap();
}

/// The questions of this length exist in debug builds only.
#[cfg(debug_assertions)]
#[test]
fn an_answer_that_is_too_long_is_not_sent() {
    let dir = Dir::new("long");
    let reader = start(&dir.file("file.docx", &document(20_000, "<w:r>")), LIMIT);
    asked(&reader, "open", Value::Null).unwrap();
    let long = |bytes: u32| asked(&reader, "long", json!({ "bytes": bytes }));
    let most = wire::longest("long");
    assert_eq!(long(most).unwrap(), json!(most));
    assert_eq!(long(most + 1).unwrap_err(), "too_large");
    // The reader goes on.
    asked(&reader, "wordLayout", layout()).unwrap();
}

/// macOS only: the other systems have no sandbox for the reader yet. The question exists in debug
/// builds only.
#[cfg(all(debug_assertions, target_os = "macos"))]
#[allow(unsafe_code)]
#[test]
fn a_reader_reaches_nothing_but_its_file() {
    use std::os::fd::AsRawFd;

    let dir = Dir::new("sandbox");
    let other = dir.file("other.txt", b"private");
    let open = std::fs::File::open(&other).unwrap();
    // SAFETY: `open` is open. The copy, unlike what Rust opens, goes to the processes started here.
    let given = unsafe { libc::fcntl(open.as_raw_fd(), libc::F_DUPFD, 200) };
    assert!(given >= 200);
    let reader = start(&dir.file("file.docx", &document(20_000, "<w:r>")), LIMIT);
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let reach = json!({
        "file": other,
        "address": server.local_addr().unwrap(),
        "program": "/usr/bin/true",
        "given": given,
    });
    let can = |reader: &Reader| asked(reader, "reach", reach.clone()).unwrap();
    asked(&reader, "open", Value::Null).unwrap();
    assert_eq!(can(&reader), json!(["read its file"]));
    asked(&reader, "wordLayout", layout()).unwrap();
    assert_eq!(can(&reader), json!(["read its file"]));
    assert_eq!(std::fs::read(&other).unwrap(), b"private");
    assert!(!dir.0.join("other.made").exists());
}

/// The fonts of Office have stand-ins of the same widths in the app. A font nothing is known of is
/// laid out with one of them too, which the page can draw it with.
#[test]
fn a_document_is_laid_out_with_the_fonts_of_the_app() {
    let dir = Dir::new("fonts");
    for (named, used) in [
        ("Calibri", "Carlito"),
        ("Cambria", "Caladea"),
        ("Arial", "Liberation Sans"),
        ("Times New Roman", "Liberation Serif"),
        ("Of No Computer", "Liberation Sans"),
    ] {
        let fonts =
            format!(r#"<w:r><w:rPr><w:rFonts w:ascii="{named}" w:hAnsi="{named}"/></w:rPr>"#);
        let text = document(2_000, &fonts);
        let reader = start(&dir.file(&format!("{named}.docx"), &text), LIMIT);
        asked(&reader, "open", Value::Null).unwrap();
        let seen = asked(&reader, "wordLayout", layout()).unwrap()["seen"].clone();
        let page = json!({ "page": 0, "version": seen, "markup": false, "lines": true });
        let answer = tauri::async_runtime::block_on(reader.ask("wordPage", page)).unwrap();
        let InvokeResponseBody::Raw(page) = answer else {
            panic!("a page is bytes");
        };
        let used = format!("\"{used}\"");
        assert!(
            page.windows(used.len()).any(|w| w == used.as_bytes()),
            "{named} is not laid out with {used}"
        );
    }
}

/// A path that no rule of the sandbox can name.
#[cfg(target_os = "macos")]
#[test]
fn a_reader_that_cannot_be_shut_in_reads_nothing() {
    let dir = Dir::new("no-sandbox");
    let reader = start(&dir.file("a\nb.docx", &document(20_000, "<w:r>")), LIMIT);
    assert_eq!(
        asked(&reader, "open", Value::Null).unwrap_err(),
        "reader_stopped"
    );
}

/// The first cells of a large sheet do not wait for the rest of it.
#[test]
fn the_first_cells_come_before_the_whole_sheet_is_read() {
    let dir = Dir::new("head");
    let file = dir.file("file.xlsx", &workbook(60_000));
    let (tell, told) = std::sync::mpsc::channel();
    let program = Path::new(env!("CARGO_BIN_EXE_nomailer-desktop"));
    let reader = Reader::start(program, &file, LIMIT, move |_| {
        let _ = tell.send(());
    })
    .unwrap();
    asked(&reader, "open", Value::Null).unwrap();
    let layout = asked(&reader, "layout", json!({ "sheet": "A" })).unwrap();
    assert_eq!(layout["complete"], false);
    let area = json!({ "row": 0, "col": 0, "rows": 64, "cols": 16 });
    let tile = json!({ "sheet": "A", "area": area, "locale": "en-US" });
    asked(&reader, "tile", tile).unwrap();
    assert!(told.try_recv().is_err(), "the whole sheet was waited for");
    told.recv_timeout(Duration::from_secs(60)).unwrap();
}

#[test]
fn a_reader_that_ends_on_its_own_is_noticed() {
    let dir = Dir::new("ended");
    let reader = start(&dir.file("file.docx", &document(20_000, "<w:r>")), LIMIT);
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

/// The end-to-end tests of the window answer from recordings (`ui/e2e/office/record.mjs`). The
/// reader must still know every question in them and answer in the same shape; an update of the
/// engine that changes one of them means recording again.
#[test]
fn the_recorded_answers_are_still_those_of_the_reader() {
    fn shape(value: &Value) -> Vec<String> {
        match value {
            Value::Object(fields) => fields.keys().cloned().collect(),
            Value::Array(items) => items.first().map(shape).unwrap_or_default(),
            _ => Vec::new(),
        }
    }
    /// The version of the file as an answer names it: it holds the time the file was written.
    fn version(answers: &serde_json::Map<String, Value>) -> Option<String> {
        let asked = answers.keys().find(|k| k.contains("\"version\":\""))?;
        let rest = asked.split_once("\"version\":\"")?.1;
        Some(rest.split_once('"')?.0.to_owned())
    }
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../ui/e2e/office");
    let mut questions = 0;
    for name in [
        "warehouse-budget-2027.xlsx",
        "contract-draft-v3.docx",
        "q4-vendor-review.pptx",
    ] {
        let text = std::fs::read_to_string(folder.join(format!("{name}.json"))).unwrap();
        let recorded: serde_json::Map<String, Value> = serde_json::from_str(&text).unwrap();
        let reader = start(&folder.join(name), LIMIT);
        asked(&reader, "open", Value::Null).unwrap();
        let mut now: Option<String> = None;
        // What gives the version comes first.
        let mut keys: Vec<&String> = recorded.keys().filter(|k| *k != "open {}").collect();
        keys.sort_by_key(|k| !k.contains("ayout "));
        for key in keys {
            let (method, args) = key.split_once(' ').unwrap();
            let args = match (version(&recorded), &now) {
                (Some(old), Some(new)) => args.replace(&old, new),
                _ => args.to_owned(),
            };
            let args = match args.as_str() {
                "{}" => Value::Null,
                args => serde_json::from_str(args).unwrap(),
            };
            let answer =
                asked(&reader, method, args).unwrap_or_else(|why| panic!("{name}: {key}: {why}"));
            if let Some(v) = answer.get("fileVersion").and_then(Value::as_str) {
                now = Some(v.to_owned());
            }
            if method != "fontFaces" {
                match recorded[key].get("json") {
                    Some(json) => assert_eq!(shape(&answer), shape(json), "{name}: {key}"),
                    None => assert!(answer.as_u64() > Some(0), "{name}: {key}"),
                }
            }
            questions += 1;
        }
    }
    assert!(questions > 40);
}
