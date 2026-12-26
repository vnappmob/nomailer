//! What is refused before a file is parsed.

use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use amba_office::preview::{self, Format};
use amba_office::text::FontLibrary;
use amba_office::zip_limits;
use serde::Serialize;

use super::failure::Failure;

/// The largest file that is read at all.
pub const MAX_FILE_BYTES: u64 = 50 << 20;
/// What the parts of a package may inflate to: one part, one sheet, all together.
const MAX_PART_BYTES: u64 = 64 << 20;
const MAX_SHEET_BYTES: u64 = 256 << 20;
const MAX_TOTAL_BYTES: u64 = 384 << 20;
/// What one XML part may inflate to where the reader keeps it as a tree, which takes more memory
/// than the part itself. The text of a Word document of 1,900 pages stays below the first.
const MAX_TREE_BYTES: u64 = 8 << 20;
/// Slides are drawn whole, and slower than linearly in what is on them.
const MAX_SLIDE_BYTES: u64 = 4 << 20;
/// All such parts of a package together: a deck of 4,000 slides stays below it.
const MAX_TREES_BYTES: u64 = 16 << 20;
/// How long the check of a package may take. The shell's own deadline is longer.
const CHECK_TIME: Duration = Duration::from_secs(8);

impl From<preview::Error> for Failure {
    fn from(e: preview::Error) -> Failure {
        let message = e.to_string();
        let code = match e {
            preview::Error::Encrypted => "password",
            preview::Error::Unsupported(_) => "unsupported",
            preview::Error::TooLarge(_) => "too_large",
            preview::Error::Timeout => "timeout",
            preview::Error::Cancelled => "cancelled",
            _ => "corrupt",
        };
        Failure::failed(code, message)
    }
}

/// What a file that can be shown is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct Checked {
    /// The ending of its format without macros.
    pub format: &'static str,
    pub macros: bool,
    /// It holds something that is left out or drawn as a stand-in.
    pub simplified: bool,
}

/// Reads the file at `path` once and refuses what is too large, damaged, protected or of
/// another format, before the session (which has none of these limits) sees it.
pub fn check(path: &Path) -> Result<Checked, Failure> {
    let unreadable = |e: io::Error| Failure::failed("not_found", e.to_string());
    let size = std::fs::metadata(path).map_err(unreadable)?.len();
    if size > MAX_FILE_BYTES {
        return Err(Failure::failed("too_large", "the file is too large"));
    }
    let bytes = std::fs::read(path).map_err(unreadable)?;
    let zip = zip_limits::Limits::VIEW
        .with_max_part_bytes(MAX_PART_BYTES)
        .with_max_worksheet_bytes(Some(MAX_SHEET_BYTES))
        .with_max_total_bytes(MAX_TOTAL_BYTES);
    let limits = preview::Limits::page()
        .with_max_input_bytes(MAX_FILE_BYTES)
        .with_zip(zip)
        .with_timeout(CHECK_TIME);
    let name = path.file_name().and_then(|n| n.to_str());
    // No fonts: nothing is drawn here.
    let fonts = Arc::new(FontLibrary::new());
    let opened = preview::Document::open_with_fonts(&bytes, name, &limits, fonts)?;
    // Nothing was parsed so far: a package is only looked into when it is asked something.
    let (format, one) = match opened.format() {
        Format::Xlsx => ("xlsx", MAX_TREE_BYTES),
        Format::Docx => ("docx", MAX_TREE_BYTES),
        Format::Pptx => ("pptx", MAX_SLIDE_BYTES),
        other => {
            let why = format!("{other:?} is not shown");
            return Err(Failure::failed("unsupported", why));
        }
    };
    check_trees(&bytes, format == "xlsx", one)?;
    let (macros, simplified) = named(&bytes, format);
    Ok(Checked {
        format,
        macros,
        simplified,
    })
}

/// Whether a package holds macros, and whether it holds what the views leave out or draw as a
/// box, told by the names Office gives such parts. Only for the notice under the commands: a
/// file with other names is shown the same way, without the notice.
fn named(bytes: &[u8], format: &str) -> (bool, bool) {
    let Ok(zip) = zip::ZipArchive::new(io::Cursor::new(bytes)) else {
        return (false, false);
    };
    let (mut macros, mut simplified) = (false, false);
    for name in zip.file_names().filter_map(Result::ok) {
        let name = name.to_ascii_lowercase();
        macros |= name.ends_with("vbaproject.bin");
        let film = name.contains("/media/") && FILMS.iter().any(|e| name.ends_with(e));
        simplified |= film
            || name.contains("/diagrams/")
            || name.contains("/embeddings/oleobject")
            || (format == "docx" && name.contains("/charts/"));
    }
    (macros, simplified)
}

/// Endings of video and sound.
const FILMS: [&str; 9] = [
    ".mp4", ".mov", ".wmv", ".avi", ".m4v", ".mp3", ".wav", ".m4a", ".wma",
];

/// Workbook parts that are read as a stream or not at all, by their root element.
const STREAMED: [&[u8]; 6] = [
    b"worksheet",
    b"sst",
    b"calcChain",
    b"pivotCacheRecords",
    b"pivotCacheDefinition",
    b"externalLink",
];

/// Refuses a package with an XML part of more than `one` bytes, or too much XML in all.
///
/// Every entry is inflated and counted, up to the limit, whatever the package declares. What is
/// XML is told by its first byte: the main part of a document may have any name, and a
/// relationship may point to any entry, so names prove nothing.
fn check_trees(bytes: &[u8], workbook: bool, one: u64) -> Result<(), Failure> {
    let corrupt = |e: String| Failure::failed("corrupt", e);
    let mut zip =
        zip::ZipArchive::new(io::Cursor::new(bytes)).map_err(|e| corrupt(e.to_string()))?;
    let mut all = 0;
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).map_err(|e| corrupt(e.to_string()))?;
        // An entry that turns out to be damaged counts for what came out of it.
        let mut head = Vec::new();
        let _ = part.by_ref().take(4096).read_to_end(&mut head);
        let Some(xml) = xml_of(&head) else { continue };
        if workbook && root_of(xml).is_some_and(|root| STREAMED.contains(&root)) {
            continue;
        }
        let left = one.min(MAX_TREES_BYTES - all);
        let rest = (left + 1).saturating_sub(head.len() as u64);
        let mut more = 0;
        let mut rest = part.take(rest);
        let mut block = [0; 16 << 10];
        while let Ok(n @ 1..) = rest.read(&mut block) {
            more += n as u64;
        }
        let size = head.len() as u64 + more;
        if size > left {
            let why = "a part of the file inflates to more than is shown";
            return Err(Failure::failed("too_large", why));
        }
        all += size;
    }
    Ok(())
}

/// `head` from its first tag on, when it begins as XML does (in UTF-8 or UTF-16).
fn xml_of(head: &[u8]) -> Option<&[u8]> {
    let skipped =
        |b: &u8| matches!(b, 0 | 0xef | 0xbb | 0xbf | 0xfe | 0xff) || b.is_ascii_whitespace();
    let at = head.iter().position(|b| !skipped(b))?;
    head.get(at..).filter(|rest| rest.starts_with(b"<"))
}

/// The name of the first element without its prefix; `None` when `xml` does not get that far.
fn root_of(mut xml: &[u8]) -> Option<&[u8]> {
    loop {
        let open = xml.iter().position(|b| *b == b'<')?;
        xml = xml.get(open + 1..)?;
        if !xml.starts_with(b"?") && !xml.starts_with(b"!") {
            break;
        }
    }
    let end = xml
        .iter()
        .position(|b| b.is_ascii_whitespace() || matches!(b, b'>' | b'/'))?;
    xml.get(..end)?.rsplit(|b| *b == b':').next()
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    /// A package of these parts, deflated, with the relationship that names its main part.
    fn package(main: &str, parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default();
        let rels = format!(
            r#"<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships"><Relationship Id="r" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="{main}"/></Relationships>"#
        );
        for (name, data) in [("_rels/.rels", rels.as_bytes())].iter().chain(parts) {
            zip.start_file(*name, options).unwrap();
            zip.write_all(data).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// An element `root` that inflates to `bytes`, with text that compresses about 60:1.
    fn swollen(root: &str, bytes: usize) -> Vec<u8> {
        let mut xml = format!(r#"<?xml version="1.0"?><w:{root} xmlns:w="urn:x">"#).into_bytes();
        let mut n = 0u32;
        while xml.len() < bytes {
            n += 1;
            xml.extend_from_slice(format!("<w:p>{n}{}</w:p>", " words".repeat(80)).as_bytes());
        }
        xml.extend_from_slice(format!("</w:{root}>").as_bytes());
        xml
    }

    fn refused(package: &[u8], workbook: bool, one: u64) -> bool {
        match check_trees(package, workbook, one) {
            Ok(()) => false,
            Err(why) => {
                assert_eq!(why.code, "too_large");
                true
            }
        }
    }

    #[test]
    fn a_document_that_swells_is_refused_whatever_its_main_part_is_called() {
        let large = swollen("document", 9 << 20);
        let small = swollen("document", 1 << 20);
        for main in ["word/document.xml", "word/body7.xml", "x/picture.png"] {
            let file = package(main, &[(main, &large)]);
            assert!(file.len() < 1 << 20, "{}", file.len());
            assert!(refused(&file, false, MAX_TREE_BYTES), "{main}");
            assert!(!refused(
                &package(main, &[(main, &small)]),
                false,
                MAX_TREE_BYTES
            ));
        }
        // Next to an innocent part of the usual name.
        let parts: [(&str, &[u8]); 2] = [("word/document.xml", &small), ("word/body7.xml", &large)];
        assert!(refused(
            &package("word/body7.xml", &parts),
            false,
            MAX_TREE_BYTES
        ));
    }

    /// Such a part passes the check, which counts what comes out of it, because nothing more than
    /// it declares ever comes out: the engine cannot read it either.
    #[test]
    fn a_part_that_declares_less_than_it_holds_gives_no_more() {
        let large = swollen("document", 9 << 20);
        let mut file = package("word/document.xml", &[("word/document.xml", &large)]);
        let real = u32::try_from(large.len()).unwrap().to_le_bytes();
        let mut lies = 0;
        for at in 0..file.len() - 4 {
            if file[at..at + 4] == real {
                file[at..at + 4].copy_from_slice(&1000u32.to_le_bytes());
                lies += 1;
            }
        }
        assert!(lies >= 1);
        let mut engine = amba_office::verifier::package::Package::open(file).unwrap();
        assert!(engine.read("word/document.xml").is_err());
    }

    #[test]
    fn parts_count_together_and_pictures_do_not() {
        let slide = swollen("sld", 3 << 20);
        let names: Vec<String> = (0..6).map(|n| format!("ppt/slides/slide{n}.xml")).collect();
        let parts: Vec<(&str, &[u8])> = names.iter().map(|n| (n.as_str(), &slide[..])).collect();
        assert!(!refused(&package("p", &parts[..5]), false, MAX_SLIDE_BYTES));
        assert!(refused(&package("p", &parts), false, MAX_SLIDE_BYTES));
        let picture = vec![7u8; 20 << 20];
        let file = package("p", &[("ppt/media/image1.png", &picture)]);
        assert!(!refused(&file, false, MAX_SLIDE_BYTES));
    }

    #[test]
    fn only_a_workbook_has_parts_that_are_streamed() {
        let sheet = swollen("worksheet", 20 << 20);
        let file = package("xl/workbook.xml", &[("xl/worksheets/sheet1.xml", &sheet)]);
        assert!(!refused(&file, true, MAX_TREE_BYTES));
        assert!(refused(&file, false, MAX_TREE_BYTES));
        let styles = swollen("styleSheet", 9 << 20);
        let file = package("xl/workbook.xml", &[("xl/styles.xml", &styles)]);
        assert!(refused(&file, true, MAX_TREE_BYTES));
    }

    #[test]
    fn macros_and_what_is_simplified_are_told_by_name() {
        let xml: &[u8] = b"<x/>";
        let of = |name: &str, format: &str| named(&package("p", &[(name, xml)]), format);
        assert_eq!(of("word/vbaProject.bin", "docx"), (true, false));
        assert_eq!(of("ppt/diagrams/data1.xml", "pptx"), (false, true));
        assert_eq!(of("ppt/media/media1.MP4", "pptx"), (false, true));
        assert_eq!(of("word/charts/chart1.xml", "docx"), (false, true));
        // Drawn in a workbook and on a slide.
        assert_eq!(of("xl/charts/chart1.xml", "xlsx"), (false, false));
        assert_eq!(of("word/media/image1.png", "docx"), (false, false));
    }

    #[test]
    fn a_file_that_is_no_package_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("nomailer-office-check-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("broken.docx");
        std::fs::write(&file, b"not a package").unwrap();
        let why = check(&file).unwrap_err();
        assert_eq!(why.code, "corrupt");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
