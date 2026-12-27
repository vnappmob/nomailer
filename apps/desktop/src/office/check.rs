//! What is refused before a file is parsed.

use std::collections::{HashMap, HashSet};
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use amba_office::preview::{self, Format};
use amba_office::text::FontLibrary;
use amba_office::zip_limits;
use quick_xml::events::Event;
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

/// The relationships by which a workbook names what is read as a stream or not at all.
const STREAMED: [&str; 6] = [
    "worksheet",
    "sharedStrings",
    "calcChain",
    "pivotCacheRecords",
    "pivotCacheDefinition",
    "externalLink",
];

/// Refuses a package with a part of more than `one` bytes of XML, or too much XML in all.
///
/// Every entry is inflated and counted, up to the limit, whatever the package declares. Neither
/// its name nor how it begins says what the engine makes of an entry, since a relationship may
/// point to any of them; [`Xml`] counts what could be read as XML in each.
fn check_trees(bytes: &[u8], workbook: bool, one: u64) -> Result<(), Failure> {
    let corrupt = |e: String| Failure::failed("corrupt", e);
    let mut zip =
        zip::ZipArchive::new(io::Cursor::new(bytes)).map_err(|e| corrupt(e.to_string()))?;
    let streamed = if workbook {
        streamed(&mut zip, one)
    } else {
        HashSet::new()
    };
    let mut all = 0;
    for i in 0..zip.len() {
        let mut part = zip.by_index(i).map_err(|e| corrupt(e.to_string()))?;
        let mut xml = Xml::default();
        if part.name().is_ok_and(|n| streamed.contains(&in_lower(&n))) {
            // Only a longer one can hold a filter that is too large.
            if part.size() <= one {
                continue;
            }
            xml.from = Counted::Filter;
        }
        let left = one.min(MAX_TREES_BYTES - all);
        let mut block = [0; 16 << 10];
        // An entry that turns out to be damaged counts for what came out of it.
        while let Ok(n @ 1..) = part.read(&mut block) {
            let goes_on = xml.add(block.get(..n).unwrap_or_default());
            if xml.bytes > left {
                let why = "a part of the file inflates to more than is shown";
                return Err(Failure::failed("too_large", why));
            }
            if !goes_on {
                break;
            }
        }
        all += xml.bytes;
    }
    Ok(())
}

/// Where the part of a sheet begins that the reader keeps as a tree: its filter. What comes after
/// the first one counts as well, since only a parser could tell where a filter ends; in a sheet as
/// Excel writes it that is little next to the cells.
const FILTER: &[u8] = b"autoFilter";

/// What of a part is counted.
#[derive(Default, PartialEq, Eq)]
enum Counted {
    #[default]
    Tag,
    Filter,
}

/// How much of a part could be XML: from its first tag on, whatever comes before it, up to the
/// first byte that is not UTF-8, where the engine stops as well. That is next to nothing of a
/// picture, a font or a film.
#[derive(Default)]
struct Xml {
    bytes: u64,
    /// The beginning of a character whose other bytes are in the next block.
    cut: Vec<u8>,
    from: Counted,
}

impl Xml {
    /// Counts the next block. `false` when the rest of the part is not XML.
    fn add(&mut self, block: &[u8]) -> bool {
        let mut text = std::mem::take(&mut self.cut);
        text.extend_from_slice(block);
        let (whole, goes_on) = match std::str::from_utf8(&text) {
            Ok(_) => (text.len(), true),
            Err(e) => (e.valid_up_to(), e.error_len().is_none()),
        };
        if goes_on {
            self.cut = text.split_off(whole);
        }
        text.truncate(whole);
        let from = if self.bytes > 0 {
            Some(0)
        } else if self.from == Counted::Tag {
            text.iter().position(|b| *b == b'<')
        } else {
            let found = filter(&text);
            if found.is_none() && goes_on {
                // The name may go on in the next block, which begins with a whole character.
                let mut kept = text.len().saturating_sub(FILTER.len());
                while text.get(kept).is_some_and(|b| b & 0xc0 == 0x80) {
                    kept -= 1;
                }
                let rest = std::mem::replace(&mut self.cut, text.split_off(kept));
                self.cut.extend_from_slice(&rest);
            }
            found
        };
        self.bytes += from.map_or(0, |from| (whole - from) as u64);
        goes_on
    }
}

/// Where the tag of a filter is in `text`, with or without a prefix.
fn filter(text: &[u8]) -> Option<usize> {
    // Most blocks of numbers are told apart by the one letter.
    if !text.contains(&b'l') {
        return None;
    }
    let named = text.windows(FILTER.len() + 1);
    let mut named = named.enumerate();
    let (at, _) =
        named.find(|(_, t)| matches!(t.first(), Some(b'<' | b':')) && t.ends_with(FILTER))?;
    Some(at)
}

/// The name of a part as the engine compares it.
fn in_lower(name: &str) -> String {
    name.replace('\\', "/").to_ascii_lowercase()
}

type Zip<'a> = zip::ZipArchive<io::Cursor<&'a [u8]>>;

/// The parts of a workbook, in lower case, that every relationship to them names as streamed. A
/// part that something else in the package points to as well is not among them.
fn streamed(zip: &mut Zip<'_>, one: u64) -> HashSet<String> {
    let mut named: HashMap<String, bool> = HashMap::new();
    // What is read when nothing names the main part.
    named.insert("xl/workbook.xml".to_owned(), false);
    for i in 0..zip.len() {
        let Ok(part) = zip.by_index(i) else { continue };
        let Ok(name) = part.name().map(|n| in_lower(&n)) else {
            continue;
        };
        let Some((folder, _)) = name
            .split_once("_rels/")
            .filter(|_| name.ends_with(".rels"))
        else {
            continue;
        };
        let mut xml = Vec::new();
        // A longer one is refused when the parts are counted.
        let _ = part.take(one).read_to_end(&mut xml);
        let Some(rels) = relationships(&xml) else {
            // What it names is not known.
            return HashSet::new();
        };
        for (kind, target) in rels {
            let kind = kind.rsplit('/').next().unwrap_or_default();
            *named.entry(resolved(folder, &target)).or_insert(true) &= STREAMED.contains(&kind);
        }
    }
    named.retain(|_, streamed| *streamed);
    named.into_keys().collect()
}

/// The type and target of every relationship within the package, wherever in the part it is: the
/// engine takes them as they come. `None` when it is not XML to the end.
fn relationships(xml: &[u8]) -> Option<Vec<(String, String)>> {
    let mut reader = quick_xml::Reader::from_reader(xml);
    reader.config_mut().check_end_names = false;
    let mut block = Vec::new();
    let mut all = Vec::new();
    loop {
        block.clear();
        let rel = match reader.read_event_into(&mut block).ok()? {
            Event::Start(rel) | Event::Empty(rel) => rel,
            Event::Eof => return Some(all),
            _ => continue,
        };
        let get = |key: &str| {
            let mut all = rel.attributes();
            let mut all = all.with_checks(false).flatten();
            let found = all.find(|a| a.key.as_ref() == key)?;
            quick_xml::escape::unescape(&found.value)
                .ok()
                .map(|v| v.into_owned())
        };
        if let (Some(kind), Some(target)) = (get("Type"), get("Target"))
            && get("TargetMode").as_deref() != Some("External")
        {
            all.push((kind, target));
        }
    }
}

/// The name of the part that a relationship of a part in `folder` points to, in lower case.
fn resolved(folder: &str, target: &str) -> String {
    let target = in_lower(target);
    let from = if target.starts_with('/') { "" } else { folder };
    let mut parts: Vec<&str> = Vec::new();
    for part in from.split('/').chain(target.split('/')) {
        match part {
            "" | "." => {}
            ".." => drop(parts.pop()),
            part => parts.push(part),
        }
    }
    parts.join("/")
}

#[cfg(test)]
pub(super) mod tests {
    use std::io::Write;

    use super::*;

    /// A package of these parts, deflated, with the relationship that names its main part.
    pub fn package(main: &str, parts: &[(&str, &[u8])]) -> Vec<u8> {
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

    /// A workbook whose own relationships are these: type and target.
    fn workbook(rels: &[(&str, &str)], parts: &[(&str, &[u8])]) -> Vec<u8> {
        let mut xml = String::from("<Relationships>");
        for (kind, target) in rels {
            xml.push_str(&format!(
                r#"<Relationship Id="r" Type="http://x/{kind}" Target="{target}"/>"#
            ));
        }
        xml.push_str("</Relationships>");
        let mut all = vec![("xl/_rels/workbook.xml.rels", xml.as_bytes())];
        all.extend(parts);
        package("xl/workbook.xml", &all)
    }

    #[test]
    fn a_workbook_streams_what_it_names_as_a_sheet_and_nothing_else() {
        let large = swollen("worksheet", 20 << 20);
        let sheet = ("xl/worksheets/sheet1.xml", &large[..]);
        let rel = ("worksheet", "worksheets/sheet1.xml");
        assert!(!refused(&workbook(&[rel], &[sheet]), true, MAX_TREE_BYTES));
        assert!(!refused(
            &workbook(&[("worksheet", "/XL/x/../worksheets/Sheet1.xml")], &[sheet]),
            true,
            MAX_TREE_BYTES
        ));
        // A document streams nothing, and what nothing names is counted.
        assert!(refused(&workbook(&[rel], &[sheet]), false, MAX_TREE_BYTES));
        assert!(refused(&workbook(&[], &[sheet]), true, MAX_TREE_BYTES));
        // The root does not say what a part is used for.
        let styles = ("xl/styles.xml", &large[..]);
        let as_styles = ("styles", "styles.xml");
        assert!(refused(
            &workbook(&[as_styles], &[styles]),
            true,
            MAX_TREE_BYTES
        ));
        assert!(refused(
            &workbook(&[("worksheet", "styles.xml"), as_styles], &[styles]),
            true,
            MAX_TREE_BYTES
        ));
        // Nor is the workbook itself a sheet.
        assert!(refused(
            &workbook(
                &[("worksheet", "workbook.xml")],
                &[("xl/workbook.xml", &large)]
            ),
            true,
            MAX_TREE_BYTES
        ));
    }

    #[test]
    fn a_relationship_counts_wherever_it_is() {
        let large = swollen("styleSheet", 9 << 20);
        let rel = |kind: &str| {
            format!(r#"<Relationship Id="r" Type="http://x/{kind}" Target="styles.xml"/>"#)
        };
        let one = |rels: &str| format!("<Relationships>{rels}</Relationships>");
        let (sheet, styles) = (one(&rel("worksheet")), one(&rel("styles")));
        let both = format!("{sheet}{styles}");
        let twice = [
            ("xl/_rels/workbook.xml.rels", both.as_bytes()),
            ("xl/styles.xml", &large),
        ];
        assert!(refused(
            &package("xl/workbook.xml", &twice),
            true,
            MAX_TREE_BYTES
        ));
        let other = [
            ("xl/_rels/a.xml.rels", sheet.as_bytes()),
            ("xl\\_rels\\workbook.xml.rels", styles.as_bytes()),
            ("xl\\Styles.xml", &large),
        ];
        assert!(refused(
            &package("xl/workbook.xml", &other),
            true,
            MAX_TREE_BYTES
        ));
        // One that points out of the package names no part of it.
        let out = sheet.replace("/>", r#" TargetMode="External"/>"#);
        let out = [
            ("xl/_rels/workbook.xml.rels", out.as_bytes()),
            ("xl/styles.xml", &large),
        ];
        assert!(refused(
            &package("xl/workbook.xml", &out),
            true,
            MAX_TREE_BYTES
        ));
    }

    #[test]
    fn the_filter_of_a_sheet_counts_and_its_cells_do_not() {
        let cells = swollen("sheetData", 12 << 20);
        let rel = ("worksheet", "sheet1.xml");
        let sheet = |filter: usize| {
            let filter = swollen("autoFilter", filter);
            [&b"<worksheet>"[..], &cells, &filter, b"</worksheet>"].concat()
        };
        let file = |sheet: &[u8]| workbook(&[rel], &[("xl/sheet1.xml", sheet)]);
        assert!(!refused(&file(&sheet(1 << 20)), true, MAX_TREE_BYTES));
        assert!(refused(&file(&sheet(9 << 20)), true, MAX_TREE_BYTES));
    }

    #[test]
    fn a_filter_is_found_where_two_blocks_meet() {
        let text = "<a>\u{1ec7} fill <x:autoFilter/>".as_bytes();
        for at in 0..=text.len() {
            let mut xml = Xml {
                from: Counted::Filter,
                ..Xml::default()
            };
            assert!(xml.add(&text[..at]) && xml.add(&text[at..]));
            assert_eq!(xml.bytes, 13, "{at}");
        }
    }

    #[test]
    fn what_comes_before_the_first_tag_hides_nothing() {
        let large = swollen("document", 9 << 20);
        for before in [&b"GIF89a"[..], &[b' '; 40_000], &[0; 5000]] {
            let part = [before, &large].concat();
            let file = package("word/document.xml", &[("word/document.xml", &part)]);
            assert!(refused(&file, false, MAX_TREE_BYTES));
        }
        // The engine reads no further than a byte that is not UTF-8, so this is no XML part.
        let part = [&[0x89], &large[..]].concat();
        assert!(amba_office::verifier::xml::parse(&part).is_err());
        let file = package("word/document.xml", &[("word/document.xml", &part)]);
        assert!(!refused(&file, false, MAX_TREE_BYTES));
    }

    #[test]
    fn characters_between_two_blocks_are_whole() {
        let text = "<a>\u{1ec7}\u{1f600}</a>".as_bytes();
        for at in 0..=text.len() {
            let mut xml = Xml::default();
            assert!(xml.add(&text[..at]) && xml.add(&text[at..]));
            assert_eq!((xml.bytes, xml.cut.len()), (text.len() as u64, 0), "{at}");
        }
        let mut xml = Xml::default();
        assert!(xml.add(b"no tag") && !xml.add(b"<a>\xff<b>"));
        assert_eq!(xml.bytes, 3);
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
