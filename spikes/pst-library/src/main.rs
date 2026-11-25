//! PST library spike for Q1 (board card p2-12): walks a PST file with the
//! `outlook-pst` crate and reports what an importer would need to know.
//!
//! The report holds only counts, sizes, timings, format details and error
//! classes. Folder names are printed as a short hash unless `--names` is given,
//! which is only for synthetic or public files. Subjects, addresses and bodies
//! are never printed.
//!
//! Usage: `pst-library-spike [--names] [--sample N] <file.pst>`
//! `--sample N` fully parses at most N messages per folder (default: all).

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read};
use std::rc::Rc;
use std::time::Instant;

use outlook_pst::ltp::prop_context::PropertyValue;
use outlook_pst::messaging::attachment::{
    AnsiAttachment, Attachment, AttachmentData, UnicodeAttachment,
};
use outlook_pst::messaging::folder::Folder;
use outlook_pst::messaging::message::{AnsiMessage, Message, UnicodeMessage};
use outlook_pst::messaging::store::{AnsiStore, EntryId, Store, UnicodeStore};
use outlook_pst::ndb::node_id::NodeId;
use outlook_pst::{AnsiPstFile, UnicodePstFile};

// MAPI property ids used below (MS-OXPROPS).
const PR_SUBJECT: u16 = 0x0037;
const PR_TRANSPORT_MESSAGE_HEADERS: u16 = 0x007D;
const PR_MESSAGE_CLASS: u16 = 0x001A;
const PR_BODY: u16 = 0x1000;
const PR_RTF_COMPRESSED: u16 = 0x1009;
const PR_HTML: u16 = 0x1013;
const PR_INTERNET_CPID: u16 = 0x3FDE;
const PR_MESSAGE_CODEPAGE: u16 = 0x3FFD;
const PR_ATTACH_METHOD: u16 = 0x3705;
const PR_SENDER_EMAIL_ADDRESS: u16 = 0x0C1F;
const NID_ROOT_FOLDER: u32 = 0x122;

/// A message opened in full, with its attachments, whatever the file format.
struct Opened {
    message: Rc<dyn Message>,
    attachments: Vec<io::Result<Rc<dyn Attachment>>>,
}

enum Flavor {
    Unicode(Rc<UnicodeStore>),
    Ansi(Rc<AnsiStore>),
}

impl Flavor {
    fn store(&self) -> Rc<dyn Store> {
        match self {
            Flavor::Unicode(s) => s.clone(),
            Flavor::Ansi(s) => s.clone(),
        }
    }

    fn name(&self) -> &'static str {
        match self {
            Flavor::Unicode(_) => "Unicode",
            Flavor::Ansi(_) => "ANSI",
        }
    }

    // `Message` and `Attachment` are opened through the concrete types because
    // the crate only offers `Attachment::read` on `UnicodeMessage`/`AnsiMessage`.
    fn open(&self, entry_id: &EntryId) -> io::Result<Opened> {
        macro_rules! open_with {
            ($store:expr, $msg:ty, $att:ty) => {{
                let message = <$msg>::read($store.clone(), entry_id, None)?;
                let mut attachments = Vec::new();
                if let Some(table) = message.attachment_table() {
                    for row in table.rows_matrix() {
                        let sub_node = NodeId::from(u32::from(row.id()));
                        attachments.push(
                            <$att>::read(message.clone(), sub_node, None)
                                .map(|a| a as Rc<dyn Attachment>),
                        );
                    }
                }
                Ok(Opened {
                    message,
                    attachments,
                })
            }};
        }
        match self {
            Flavor::Unicode(s) => open_with!(s, UnicodeMessage, UnicodeAttachment),
            Flavor::Ansi(s) => open_with!(s, AnsiMessage, AnsiAttachment),
        }
    }
}

#[derive(Default)]
struct Stats {
    folders: u64,
    folder_errors: u64,
    table_rows: u64,
    content_count_prop: u64,
    content_count_mismatch_folders: u64,
    opened: u64,
    skipped_by_sample: u64,
    classes: BTreeMap<String, u64>,
    errors: BTreeMap<String, u64>,
    subject_unicode: u64,
    subject_string8: u64,
    subject_missing: u64,
    subject_non_ascii: u64,
    subject_vietnamese: u64,
    subject_replacement_char: u64,
    subject_suspect_mojibake: u64,
    string8_codepages: BTreeMap<String, u64>,
    headers_present: u64,
    headers_look_rfc5322: u64,
    body_plain: u64,
    body_html: u64,
    body_rtf: u64,
    rtf_decompressed: u64,
    rtf_decompress_failed: u64,
    rtf_from_html: u64,
    html_decoded: u64,
    html_decode_failed: u64,
    no_body: u64,
    sender_smtp_like: u64,
    sender_exchange_dn: u64,
    attachments: u64,
    attachment_errors: u64,
    attachment_binary_bytes: u64,
    attachment_embedded_messages: u64,
    attachment_methods: BTreeMap<i32, u64>,
    largest_attachment: u64,
}

fn bump<K: Ord>(map: &mut BTreeMap<K, u64>, key: K) {
    *map.entry(key).or_default() += 1;
}

/// Error class without numbers, so that node ids and offsets do not split
/// one class into many and nothing from the file is echoed.
fn error_class(context: &str, err: &dyn std::fmt::Display) -> String {
    let text = err.to_string();
    let mut class: String = text
        .chars()
        .map(|c| {
            if c.is_ascii_hexdigit() && !c.is_ascii_alphabetic() {
                '#'
            } else {
                c
            }
        })
        .collect();
    while class.contains("##") {
        class = class.replace("##", "#");
    }
    class.truncate(120);
    format!("{context}: {class}")
}

fn fnv(name: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in name.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x100000001b3);
    }
    format!("{:08x}", h >> 32)
}

/// Decodes a `PtypString8` value with the message code page, the way an
/// importer has to: the crate returns the raw bytes.
fn decode_string8(bytes: &[u8], code_page: Option<u16>) -> (String, String) {
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    match code_page.and_then(codepage::to_encoding) {
        Some(enc) => {
            let (text, _, _) = enc.decode(bytes);
            (text.into_owned(), format!("cp{}", code_page.unwrap_or(0)))
        }
        None => {
            // No usable code page: Windows-1252 is the Outlook default for
            // Western installs, and the guess is recorded as such.
            let (text, _, _) = encoding_rs::WINDOWS_1252.decode(bytes);
            (text.into_owned(), "unknown(assumed cp1252)".to_string())
        }
    }
}

fn int_prop(message: &dyn Message, id: u16) -> Option<i32> {
    match message.properties().get(id) {
        Some(PropertyValue::Integer32(v)) => Some(*v),
        _ => None,
    }
}

fn string_prop(message: &dyn Message, id: u16, code_page: Option<u16>) -> Option<String> {
    match message.properties().get(id)? {
        PropertyValue::Unicode(v) => Some(String::from_utf16_lossy(v.buffer())),
        PropertyValue::String8(v) => Some(decode_string8(v.buffer(), code_page).0),
        _ => None,
    }
}

fn is_vietnamese(text: &str) -> bool {
    text.chars().any(|c| {
        matches!(c, 'ă' | 'Ă' | 'đ' | 'Đ' | 'ơ' | 'Ơ' | 'ư' | 'Ư')
            || ('\u{1EA0}'..='\u{1EF9}').contains(&c)
    })
}

/// UTF-8 text that was decoded as Windows-1252 somewhere upstream: encoding it
/// back to Windows-1252 gives valid UTF-8 with multi-byte sequences.
/// Correct Vietnamese is not caught, because its precomposed letters are not
/// in Windows-1252.
fn looks_like_mojibake(text: &str) -> bool {
    if text.is_ascii() {
        return false;
    }
    let (bytes, _, unmappable) = encoding_rs::WINDOWS_1252.encode(text);
    !unmappable && std::str::from_utf8(&bytes).is_ok_and(|s| !s.is_ascii() && s != text)
}

fn analyse(opened: &Opened, stats: &mut Stats) {
    let message = opened.message.as_ref();
    let code_page = int_prop(message, PR_MESSAGE_CODEPAGE)
        .or_else(|| int_prop(message, PR_INTERNET_CPID))
        .and_then(|v| u16::try_from(v).ok());

    let class = string_prop(message, PR_MESSAGE_CLASS, code_page)
        .map(|c| c.trim_end_matches('\0').to_string())
        .unwrap_or_else(|| "(none)".into());
    // Classes are standard names such as IPM.Note; keep only the first two
    // parts so that custom form names do not leak.
    let short: String = class.split('.').take(2).collect::<Vec<_>>().join(".");
    bump(&mut stats.classes, short);

    match message.properties().get(PR_SUBJECT) {
        Some(PropertyValue::Unicode(v)) => {
            stats.subject_unicode += 1;
            let s = String::from_utf16_lossy(v.buffer());
            subject_checks(&s, stats);
        }
        Some(PropertyValue::String8(v)) => {
            stats.subject_string8 += 1;
            let (s, cp) = decode_string8(v.buffer(), code_page);
            bump(&mut stats.string8_codepages, cp);
            subject_checks(&s, stats);
        }
        _ => stats.subject_missing += 1,
    }

    if let Some(h) = string_prop(message, PR_TRANSPORT_MESSAGE_HEADERS, code_page) {
        stats.headers_present += 1;
        let lower = h.to_ascii_lowercase();
        if lower.contains("\nfrom:") || lower.starts_with("from:") || lower.contains("received:") {
            stats.headers_look_rfc5322 += 1;
        }
    }

    match string_prop(message, PR_SENDER_EMAIL_ADDRESS, code_page) {
        Some(a) if a.contains('@') => stats.sender_smtp_like += 1,
        Some(a) if a.to_ascii_uppercase().starts_with("/O=") => stats.sender_exchange_dn += 1,
        _ => {}
    }

    let props = message.properties();
    let has_plain = props.get(PR_BODY).is_some();
    let has_html = props.get(PR_HTML).is_some();
    let has_rtf = props.get(PR_RTF_COMPRESSED).is_some();
    stats.body_plain += u64::from(has_plain);
    stats.body_html += u64::from(has_html);
    stats.body_rtf += u64::from(has_rtf);
    if !has_plain && !has_html && !has_rtf {
        stats.no_body += 1;
    }
    if let Some(PropertyValue::Binary(v)) = props.get(PR_RTF_COMPRESSED) {
        // compressed-rtf 1.0.1 panics on some malformed input; count it
        // instead of aborting the walk.
        let buffer = v.buffer().to_vec();
        let result = std::panic::catch_unwind(move || compressed_rtf::decompress_rtf(&buffer));
        match result {
            Err(_) => {
                stats.rtf_decompress_failed += 1;
                bump(
                    &mut stats.errors,
                    "rtf: decompress_rtf panicked".to_string(),
                );
            }
            Ok(Ok(rtf)) => {
                stats.rtf_decompressed += 1;
                if rtf.contains("\\fromhtml1") {
                    stats.rtf_from_html += 1;
                }
            }
            Ok(Err(e)) => {
                stats.rtf_decompress_failed += 1;
                bump(&mut stats.errors, error_class("rtf", &e));
            }
        }
    }
    if let Some(PropertyValue::Binary(v)) = props.get(PR_HTML) {
        let cpid = int_prop(message, PR_INTERNET_CPID).and_then(|v| u16::try_from(v).ok());
        match cpid.and_then(codepage::to_encoding) {
            Some(enc) => {
                let (_, _, had_errors) = enc.decode(v.buffer());
                if had_errors {
                    stats.html_decode_failed += 1;
                } else {
                    stats.html_decoded += 1;
                }
            }
            None => stats.html_decode_failed += 1,
        }
    }

    for attachment in &opened.attachments {
        stats.attachments += 1;
        match attachment {
            Ok(a) => {
                if let Ok(m) = a.properties().attachment_method() {
                    bump(&mut stats.attachment_methods, m);
                } else if let Some(PropertyValue::Integer32(m)) =
                    a.properties().get(PR_ATTACH_METHOD)
                {
                    bump(&mut stats.attachment_methods, *m);
                }
                match a.data() {
                    Some(AttachmentData::Binary(b)) => {
                        let n = b.buffer().len() as u64;
                        stats.attachment_binary_bytes += n;
                        stats.largest_attachment = stats.largest_attachment.max(n);
                    }
                    Some(AttachmentData::Message(_)) => stats.attachment_embedded_messages += 1,
                    None => {}
                }
            }
            Err(e) => {
                stats.attachment_errors += 1;
                bump(&mut stats.errors, error_class("attachment", e));
            }
        }
    }
}

fn subject_checks(subject: &str, stats: &mut Stats) {
    if !subject.is_ascii() {
        stats.subject_non_ascii += 1;
    }
    if is_vietnamese(subject) {
        stats.subject_vietnamese += 1;
    }
    if subject.contains('\u{FFFD}') {
        stats.subject_replacement_char += 1;
    }
    if looks_like_mojibake(subject) {
        stats.subject_suspect_mojibake += 1;
    }
}

struct Walker {
    flavor: Flavor,
    store: Rc<dyn Store>,
    names: bool,
    sample: Option<u64>,
    stats: Stats,
    tree: Vec<String>,
}

impl Walker {
    fn walk(&mut self, folder: Rc<dyn Folder>, depth: usize, path: &str) {
        self.stats.folders += 1;
        let props = folder.properties();
        let name = props
            .display_name()
            .map(|n| n.trim_end_matches('\0').to_string())
            .unwrap_or_else(|_| "(no name)".into());
        let label = if self.names { name.clone() } else { fnv(&name) };
        let path = if path.is_empty() {
            label.clone()
        } else {
            format!("{path}/{label}")
        };

        let prop_count = props.content_count().map(|c| c.max(0) as u64).unwrap_or(0);
        let rows: Vec<u32> = folder
            .contents_table()
            .map(|t| t.rows_matrix().map(|r| u32::from(r.id())).collect())
            .unwrap_or_default();
        let row_count = rows.len() as u64;
        self.stats.table_rows += row_count;
        self.stats.content_count_prop += prop_count;
        if prop_count != row_count {
            self.stats.content_count_mismatch_folders += 1;
        }

        let mut opened_here = 0u64;
        let mut failed_here = 0u64;
        for (i, row) in rows.iter().enumerate() {
            if self.sample.is_some_and(|n| i as u64 >= n) {
                self.stats.skipped_by_sample += 1;
                continue;
            }
            let entry_id = match self.store.properties().make_entry_id(NodeId::from(*row)) {
                Ok(id) => id,
                Err(e) => {
                    failed_here += 1;
                    bump(&mut self.stats.errors, error_class("entry id", &e));
                    continue;
                }
            };
            match self.flavor.open(&entry_id) {
                Ok(opened) => {
                    opened_here += 1;
                    self.stats.opened += 1;
                    analyse(&opened, &mut self.stats);
                }
                Err(e) => {
                    failed_here += 1;
                    bump(&mut self.stats.errors, error_class("message", &e));
                }
            }
        }

        self.tree.push(format!(
            "{indent}{path}\trows={row_count}\tcontent_count={prop_count}\topened={opened_here}\tfailed={failed_here}",
            indent = "  ".repeat(depth)
        ));

        let children: Vec<u32> = folder
            .hierarchy_table()
            .map(|t| t.rows_matrix().map(|r| u32::from(r.id())).collect())
            .unwrap_or_default();
        for child in children {
            let opened = self
                .store
                .properties()
                .make_entry_id(NodeId::from(child))
                .and_then(|id| self.store.open_folder(&id));
            match opened {
                // Child paths leave out the unnamed root folder, so that they
                // line up with pffexport's directory names.
                Ok(f) => self.walk(f, depth + 1, if depth == 0 { "" } else { &path }),
                Err(e) => {
                    self.stats.folder_errors += 1;
                    bump(&mut self.stats.errors, error_class("folder", &e));
                }
            }
        }
    }
}

fn header_version(path: &str) -> io::Result<u16> {
    let mut buf = [0u8; 12];
    File::open(path)?.read_exact(&mut buf)?;
    Ok(u16::from_le_bytes([buf[10], buf[11]]))
}

fn main() {
    let mut names = false;
    let mut sample = None;
    let mut file = None;
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--names" => names = true,
            "--sample" => sample = args.next().and_then(|n| n.parse().ok()),
            _ => file = Some(a),
        }
    }
    let Some(file) = file else {
        eprintln!("usage: pst-library-spike [--names] [--sample N] <file.pst>");
        std::process::exit(2);
    };

    let size = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
    let version = header_version(&file).unwrap_or(0);
    println!("size_bytes\t{size}");
    println!("header_wVer\t{version}");

    let t0 = Instant::now();
    let flavor = match UnicodePstFile::open(&file) {
        Ok(pst) => UnicodeStore::read(Rc::new(pst)).map(Flavor::Unicode),
        Err(unicode_err) => match AnsiPstFile::open(&file) {
            Ok(pst) => AnsiStore::read(Rc::new(pst)).map(Flavor::Ansi),
            Err(ansi_err) => {
                println!("open\tFAILED");
                println!("error\t{}", error_class("open unicode", &unicode_err));
                println!("error\t{}", error_class("open ansi", &ansi_err));
                std::process::exit(1);
            }
        },
    };
    let flavor = match flavor {
        Ok(f) => f,
        Err(e) => {
            println!("open\tFAILED");
            println!("error\t{}", error_class("store", &e));
            std::process::exit(1);
        }
    };
    let open_ms = t0.elapsed().as_millis();
    println!("format\t{}", flavor.name());
    println!("open_ms\t{open_ms}");

    let store = flavor.store();
    let root = store
        .properties()
        .make_entry_id(NodeId::from(NID_ROOT_FOLDER))
        .and_then(|id| store.open_folder(&id));
    let root = match root {
        Ok(r) => r,
        Err(e) => {
            println!("root\tFAILED");
            println!("error\t{}", error_class("root folder", &e));
            std::process::exit(1);
        }
    };

    let mut walker = Walker {
        flavor,
        store,
        names,
        sample,
        stats: Stats::default(),
        tree: Vec::new(),
    };
    let t1 = Instant::now();
    walker.walk(root, 0, "");
    let walk_ms = t1.elapsed().as_millis();

    println!("walk_ms\t{walk_ms}");
    println!("# folder tree (path\trows\tcontent_count\topened\tfailed)");
    for line in &walker.tree {
        println!("{line}");
    }
    let s = &walker.stats;
    println!("# totals");
    for (k, v) in [
        ("folders", s.folders),
        ("folder_errors", s.folder_errors),
        ("contents_table_rows", s.table_rows),
        ("content_count_property_sum", s.content_count_prop),
        (
            "folders_where_count_differs",
            s.content_count_mismatch_folders,
        ),
        ("messages_opened", s.opened),
        ("messages_skipped_by_sample", s.skipped_by_sample),
        ("subject_unicode", s.subject_unicode),
        ("subject_string8", s.subject_string8),
        ("subject_missing", s.subject_missing),
        ("subject_non_ascii", s.subject_non_ascii),
        ("subject_vietnamese", s.subject_vietnamese),
        ("subject_replacement_char", s.subject_replacement_char),
        ("subject_suspect_mojibake", s.subject_suspect_mojibake),
        ("transport_headers_present", s.headers_present),
        ("transport_headers_look_rfc5322", s.headers_look_rfc5322),
        ("sender_smtp_like", s.sender_smtp_like),
        ("sender_exchange_dn", s.sender_exchange_dn),
        ("body_plain", s.body_plain),
        ("body_html", s.body_html),
        ("body_rtf", s.body_rtf),
        ("rtf_decompressed", s.rtf_decompressed),
        ("rtf_decompress_failed", s.rtf_decompress_failed),
        ("rtf_encapsulated_html", s.rtf_from_html),
        ("html_decoded", s.html_decoded),
        ("html_decode_failed_or_no_cpid", s.html_decode_failed),
        ("no_body", s.no_body),
        ("attachments", s.attachments),
        ("attachment_errors", s.attachment_errors),
        ("attachment_binary_bytes", s.attachment_binary_bytes),
        ("largest_attachment_bytes", s.largest_attachment),
        (
            "attachment_embedded_messages",
            s.attachment_embedded_messages,
        ),
    ] {
        println!("{k}\t{v}");
    }
    for (k, v) in &s.classes {
        println!("class\t{k}\t{v}");
    }
    for (k, v) in &s.string8_codepages {
        println!("string8_codepage\t{k}\t{v}");
    }
    for (k, v) in &s.attachment_methods {
        println!("attach_method\t{k}\t{v}");
    }
    for (k, v) in &s.errors {
        println!("error\t{v}\t{k}");
    }
}
