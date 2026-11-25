//! Reading a PST file with the vendored `outlook-pst` crate (D24, D25).
//!
//! The crate is single-threaded (`Rc`): a [`PstFile`] stays on the thread
//! that opened it. Errors are reported as classes with digits removed, so
//! node ids and offsets do not split one class into many and nothing from
//! the file is echoed.

use std::collections::HashMap;
use std::fs::File;
use std::io::{self, Read};
use std::path::Path;
use std::rc::Rc;

use outlook_pst::ltp::prop_context::GuidValue;
use outlook_pst::ltp::prop_context::PropertyValue;
use outlook_pst::ltp::table_context::TableContext;
use outlook_pst::messaging::attachment::{
    AnsiAttachment, Attachment, AttachmentData, UnicodeAttachment,
};
use outlook_pst::messaging::folder::Folder;
use outlook_pst::messaging::message::{AnsiMessage, Message, UnicodeMessage};
use outlook_pst::messaging::named_prop::{NamedPropertyGuid, NamedPropertyId};
use outlook_pst::messaging::store::{AnsiStore, Store, UnicodeStore};
use outlook_pst::ndb::node_id::NodeId;
use outlook_pst::{AnsiPstFile, UnicodePstFile};

use crate::bag::{AttachmentBag, Content, MessageBag, Props, String8Decoding, Value, prop};
use crate::convert::is_mail_class;
use crate::text::{FNV_OFFSET, code_page, fnv1a};

/// The root folder of every PST file (MS-PST `NID_ROOT_FOLDER`), used when
/// the store names no IPM subtree.
const NID_ROOT_FOLDER: u32 = 0x122;

/// Why something could not be read: a class, safe to log and report.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadError(pub String);

impl std::fmt::Display for ReadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for ReadError {}

/// An error class without digits.
fn class(context: &str, err: &dyn std::fmt::Display) -> ReadError {
    let mut text = String::new();
    for c in err.to_string().chars() {
        let c = if c.is_ascii_digit() { '#' } else { c };
        if !(c == '#' && text.ends_with('#')) {
            text.push(c);
        }
    }
    let text: String = text.chars().take(100).collect();
    ReadError(format!("{context}: {text}"))
}

/// Runs `read`, which calls into the vendored PST parser, and turns a panic
/// in it into an error. A crafted or damaged file can drive the parser's
/// unchecked arithmetic or a size taken from the file into a panic
/// (overflow, capacity overflow, slice bounds); the vendored sources are not
/// changed here (`vendor/outlook-pst/VENDORED.md`). What cannot be caught is
/// an allocation the system refuses, which ends the process; a size the file
/// claims is still bounded by `read_exact` failing at the end of the file
/// before such memory is written. The parser holds no state outside the
/// values `read` drops, so nothing is left half-changed.
fn guarded<T>(context: &str, read: impl FnOnce() -> Result<T, ReadError>) -> Result<T, ReadError> {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(read))
        .unwrap_or_else(|_| Err(ReadError(format!("{context}: damaged structure"))))
}

/// The two on-disk formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Unicode,
    Ansi,
}

/// What a folder holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FolderKind {
    Mail,
    /// Appointments (`IPF.Appointment`).
    Calendar,
    /// Contacts (`IPF.Contact`).
    Contacts,
    /// Tasks, notes, journal or another type that is not imported; the
    /// container class shortened to its first two parts.
    Other(String),
}

/// One folder of the tree shown in the preview.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderInfo {
    /// The folder's node id: the key used to list its items.
    pub id: u32,
    pub parent: Option<u32>,
    pub name: String,
    /// 0 for the top of the tree.
    pub depth: u32,
    /// Rows of the contents table (not `PidTagContentCount`, which the
    /// spike found wrong in some folders).
    pub items: u32,
    /// Items whose class is imported into this kind of folder (mail for a
    /// mail folder, appointments for a calendar, contacts for an address
    /// book), from the contents table's class column; equal to `items` when
    /// the table has no such column.
    pub mail_items: u32,
    pub kind: FolderKind,
}

enum Flavor {
    Unicode(Rc<UnicodeStore>),
    Ansi(Rc<AnsiStore>),
}

/// An open PST file.
pub struct PstFile {
    flavor: Flavor,
    format: Format,
    /// The file's ids of the named properties the converter reads, to the
    /// fixed ids of [`prop::named`].
    named: HashMap<u16, u16>,
}

impl PstFile {
    /// Opens a Unicode or ANSI PST file.
    ///
    /// # Errors
    ///
    /// Fails when neither format can be read.
    pub fn open(path: &Path) -> Result<Self, ReadError> {
        guarded("open", || Self::open_unguarded(path))
    }

    fn open_unguarded(path: &Path) -> Result<Self, ReadError> {
        match UnicodePstFile::open(path) {
            Ok(pst) => {
                let store = UnicodeStore::read(Rc::new(pst)).map_err(|e| class("store", &e))?;
                let named = named_ids(store.clone());
                Ok(Self {
                    flavor: Flavor::Unicode(store),
                    format: Format::Unicode,
                    named,
                })
            }
            Err(unicode) => match AnsiPstFile::open(path) {
                Ok(pst) => {
                    let store = AnsiStore::read(Rc::new(pst)).map_err(|e| class("store", &e))?;
                    let named = named_ids(store.clone());
                    Ok(Self {
                        flavor: Flavor::Ansi(store),
                        format: Format::Ansi,
                        named,
                    })
                }
                Err(_) => Err(class("open", &unicode)),
            },
        }
    }

    #[must_use]
    pub fn format(&self) -> Format {
        self.format
    }

    fn store(&self) -> Rc<dyn Store> {
        match &self.flavor {
            Flavor::Unicode(s) => s.clone(),
            Flavor::Ansi(s) => s.clone(),
        }
    }

    fn open_folder(&self, id: u32) -> Result<Rc<dyn Folder>, ReadError> {
        let store = self.store();
        let entry = store
            .properties()
            .make_entry_id(NodeId::from(id))
            .map_err(|e| class("folder", &e))?;
        store.open_folder(&entry).map_err(|e| class("folder", &e))
    }

    /// The folder tree under the IPM subtree (the folders Outlook shows),
    /// depth first, parents before children. The first entry is the top
    /// of the tree.
    ///
    /// # Errors
    ///
    /// Fails when the top folder cannot be opened; a child folder that
    /// cannot be opened is left out.
    pub fn folders(&self) -> Result<Vec<FolderInfo>, ReadError> {
        guarded("folder", || self.folders_unguarded())
    }

    fn folders_unguarded(&self) -> Result<Vec<FolderInfo>, ReadError> {
        let store = self.store();
        let top = store
            .properties()
            .ipm_sub_tree_entry_id()
            .map(|e| u32::from(e.node_id()))
            .unwrap_or(NID_ROOT_FOLDER);
        let mut out = Vec::new();
        self.walk(top, None, 0, &mut out)?;
        Ok(out)
    }

    fn walk(
        &self,
        id: u32,
        parent: Option<u32>,
        depth: u32,
        out: &mut Vec<FolderInfo>,
    ) -> Result<(), ReadError> {
        let folder = self.open_folder(id)?;
        let props = folder.properties();
        let name = props
            .display_name()
            .map(|n| n.trim_end_matches('\0').to_owned())
            .unwrap_or_default();
        let container = match props.get(prop::CONTAINER_CLASS) {
            Some(PropertyValue::Unicode(v)) => String::from_utf16_lossy(v.buffer()),
            Some(PropertyValue::String8(v)) => String::from_utf8_lossy(v.buffer()).into_owned(),
            _ => String::new(),
        };
        let container = container.trim_end_matches('\0');
        let upper = container.to_ascii_uppercase();
        let kind = if container.is_empty()
            || upper == "IPF"
            || upper.starts_with("IPF.NOTE")
            || upper.starts_with("IPF.IMAP")
        {
            FolderKind::Mail
        } else if upper == "IPF.APPOINTMENT" || upper.starts_with("IPF.APPOINTMENT.") {
            FolderKind::Calendar
        } else if upper == "IPF.CONTACT" || upper.starts_with("IPF.CONTACT.") {
            FolderKind::Contacts
        } else {
            FolderKind::Other(crate::convert::short_class(container))
        };
        let matches: fn(&str) -> bool = match kind {
            FolderKind::Calendar => crate::pim::is_appointment_class,
            FolderKind::Contacts => crate::pim::is_contact_class,
            _ => is_mail_class,
        };
        let (items, mail_items) = folder
            .contents_table()
            .map(|t| count_items(t.as_ref(), matches))
            .unwrap_or((0, 0));
        out.push(FolderInfo {
            id,
            parent,
            name,
            depth,
            items,
            mail_items,
            kind,
        });
        let children: Vec<u32> = folder
            .hierarchy_table()
            .map(|t| t.rows_matrix().map(|r| u32::from(r.id())).collect())
            .unwrap_or_default();
        for child in children {
            // A child that cannot be opened is left out of the tree rather
            // than failing the whole preview.
            let _ = self.walk(child, Some(id), depth + 1, out);
        }
        Ok(())
    }

    /// The node ids of a folder's items, in contents-table order.
    ///
    /// # Errors
    ///
    /// Fails when the folder cannot be opened.
    pub fn items(&self, folder: u32) -> Result<Vec<u32>, ReadError> {
        guarded("folder", || self.items_unguarded(folder))
    }

    fn items_unguarded(&self, folder: u32) -> Result<Vec<u32>, ReadError> {
        let folder = self.open_folder(folder)?;
        Ok(folder
            .contents_table()
            .map(|t| t.rows_matrix().map(|r| u32::from(r.id())).collect())
            .unwrap_or_default())
    }

    /// Reads one message with its recipients and attachments.
    ///
    /// # Errors
    ///
    /// Fails when the message cannot be opened. An attachment that cannot
    /// be read is counted in the bag instead.
    pub fn message(&self, item: u32) -> Result<MessageBag, ReadError> {
        guarded("message", || self.message_unguarded(item))
    }

    fn message_unguarded(&self, item: u32) -> Result<MessageBag, ReadError> {
        let store = self.store();
        let entry = store
            .properties()
            .make_entry_id(NodeId::from(item))
            .map_err(|e| class("message", &e))?;
        macro_rules! read_with {
            ($store:expr, $msg:ty, $att:ty) => {{
                let message =
                    <$msg>::read($store.clone(), &entry, None).map_err(|e| class("message", &e))?;
                let mut bag = message_bag(message.as_ref());
                bag.props.rename(&self.named);
                let cp = bag_code_page(&bag);
                if let Some(table) = message.attachment_table() {
                    for row in table.rows_matrix() {
                        let sub_node = NodeId::from(u32::from(row.id()));
                        match <$att>::read(message.clone(), sub_node, None) {
                            Ok(a) => bag.attachments.push(attachment_bag(a.as_ref(), cp)),
                            Err(_) => bag.unreadable_attachments += 1,
                        }
                    }
                }
                Ok(bag)
            }};
        }
        match &self.flavor {
            Flavor::Unicode(s) => read_with!(s, UnicodeMessage, UnicodeAttachment),
            Flavor::Ansi(s) => read_with!(s, AnsiMessage, AnsiAttachment),
        }
    }
}

/// The file's ids of the named properties the converter reads. The names
/// are looked up in the file's name-to-id map: a property set (GUID) and a
/// numeric id; the file's id for it is where the value is stored. A file
/// without a readable map gives an empty table, and such items convert
/// without their named properties.
fn named_ids(store: Rc<dyn Store>) -> HashMap<u16, u16> {
    let mut out = HashMap::new();
    let Ok(map) = store.named_property_map() else {
        return out;
    };
    let props = map.properties();
    let (Ok(guids), Ok(entries)) = (props.stream_guid(), props.stream_entry()) else {
        return out;
    };
    for entry in entries {
        let (NamedPropertyId::Number(lid), NamedPropertyGuid::GuidIndex(g)) =
            (entry.id(), entry.guid())
        else {
            continue;
        };
        let Some(set) = guids.get(usize::from(g)) else {
            continue;
        };
        if let Some(canonical) = canonical_id(set, lid) {
            out.insert(entry.prop_id(), canonical);
        }
    }
    out
}

fn guid_is(g: &GuidValue, d1: u32, d2: u16, d3: u16, d4: [u8; 8]) -> bool {
    g.data1() == d1 && g.data2() == d2 && g.data3() == d3 && *g.data4() == d4
}

/// The fixed id of a named property of a property set, if the converter
/// reads it (MS-OXPROPS, as remembered; see [`crate::pim`]).
fn canonical_id(set: &GuidValue, lid: u32) -> Option<u16> {
    use prop::named::*;
    const TAIL: [u8; 8] = [0xC0, 0, 0, 0, 0, 0, 0, 0x46];
    if guid_is(set, 0x0006_2002, 0, 0, TAIL) {
        // PSETID_Appointment
        return match lid {
            0x820D => Some(APPT_START),
            0x820E => Some(APPT_END),
            0x8208 => Some(APPT_LOCATION),
            0x8215 => Some(APPT_ALL_DAY),
            0x8216 => Some(APPT_RECUR),
            0x8223 => Some(APPT_IS_RECURRING),
            0x8205 => Some(APPT_BUSY_STATUS),
            _ => None,
        };
    }
    if guid_is(set, 0x0006_2008, 0, 0, TAIL) {
        // PSETID_Common
        return match lid {
            0x8501 => Some(REMINDER_DELTA),
            0x8503 => Some(REMINDER_SET),
            0x8506 => Some(PRIVATE),
            _ => None,
        };
    }
    if guid_is(
        set,
        0x6ED8_DA90,
        0x450B,
        0x101B,
        [0x98, 0xDA, 0x00, 0xAA, 0x00, 0x3F, 0x13, 0x05],
    ) {
        // PSETID_Meeting
        return (lid == 0x0003).then_some(GLOBAL_OBJECT_ID);
    }
    if guid_is(set, 0x0006_2004, 0, 0, TAIL) {
        // PSETID_Address
        return match lid {
            0x8082 => Some(EMAIL1_TYPE),
            0x8083 => Some(EMAIL1_ADDRESS),
            0x8092 => Some(EMAIL2_TYPE),
            0x8093 => Some(EMAIL2_ADDRESS),
            0x80A2 => Some(EMAIL3_TYPE),
            0x80A3 => Some(EMAIL3_ADDRESS),
            0x8045 => Some(WORK_STREET),
            0x8046 => Some(WORK_CITY),
            0x8047 => Some(WORK_STATE),
            0x8048 => Some(WORK_POSTAL_CODE),
            0x8049 => Some(WORK_COUNTRY),
            _ => None,
        };
    }
    None
}

/// Rows of a contents table, and those whose class `matches`.
fn count_items(table: &dyn TableContext, matches: fn(&str) -> bool) -> (u32, u32) {
    let context = table.context();
    let class_column = context
        .columns()
        .iter()
        .position(|c| c.prop_id() == prop::MESSAGE_CLASS);
    let mut items = 0u32;
    let mut mail = 0u32;
    for row in table.rows_matrix() {
        items += 1;
        let Some(index) = class_column else {
            mail += 1;
            continue;
        };
        let class = row
            .columns(context)
            .ok()
            .and_then(|mut cols| cols.get_mut(index).and_then(Option::take))
            .and_then(|value| {
                table
                    .read_column(&value, context.columns()[index].prop_type())
                    .ok()
            });
        let text = match class {
            Some(PropertyValue::Unicode(v)) => String::from_utf16_lossy(v.buffer()),
            Some(PropertyValue::String8(v)) => String::from_utf8_lossy(v.buffer()).into_owned(),
            _ => String::new(),
        };
        if matches(text.trim_end_matches('\0')) {
            mail += 1;
        }
    }
    (items, mail)
}

/// The code page for `PtypString8` values: `PidTagMessageCodepage`, then
/// `PidTagInternetCodepage`, when the encoding is known.
fn code_page_of(props: &[(u16, &PropertyValue)]) -> Option<u16> {
    [prop::MESSAGE_CODEPAGE, prop::INTERNET_CPID]
        .into_iter()
        .filter_map(|id| {
            props
                .iter()
                .find(|(p, _)| *p == id)
                .and_then(|(_, v)| match v {
                    PropertyValue::Integer32(n) => u16::try_from(*n).ok(),
                    _ => None,
                })
        })
        .find(|cp| code_page(*cp).is_some())
}

fn bag_code_page(bag: &MessageBag) -> Option<u16> {
    match bag.string8 {
        Some(String8Decoding::CodePage(cp)) => Some(cp),
        _ => [prop::MESSAGE_CODEPAGE, prop::INTERNET_CPID]
            .into_iter()
            .filter_map(|id| bag.props.int(id).and_then(|n| u16::try_from(n).ok()))
            .find(|cp| code_page(*cp).is_some()),
    }
}

/// Decodes `PtypString8` bytes; records which decoding was used.
fn decode_string8(bytes: &[u8], cp: Option<u16>, used: &mut Option<String8Decoding>) -> String {
    let bytes = bytes.strip_suffix(&[0]).unwrap_or(bytes);
    match cp.and_then(|c| code_page(c).map(|e| (c, e))) {
        Some((c, enc)) => {
            *used = Some(String8Decoding::CodePage(c));
            enc.decode_without_bom_handling(bytes).0.into_owned()
        }
        None => {
            *used = Some(String8Decoding::Assumed1252);
            encoding_rs::WINDOWS_1252
                .decode_without_bom_handling(bytes)
                .0
                .into_owned()
        }
    }
}

fn value(v: &PropertyValue, cp: Option<u16>, used: &mut Option<String8Decoding>) -> Option<Value> {
    Some(match v {
        PropertyValue::Integer16(n) => Value::Int(i64::from(*n)),
        PropertyValue::Integer32(n) => Value::Int(i64::from(*n)),
        PropertyValue::Integer64(n) => Value::Int(*n),
        PropertyValue::Boolean(b) => Value::Bool(*b),
        PropertyValue::Time(t) => Value::Time(*t),
        PropertyValue::Unicode(s) => Value::Text(String::from_utf16_lossy(s.buffer())),
        PropertyValue::String8(s) => Value::Text(decode_string8(s.buffer(), cp, used)),
        PropertyValue::Binary(b) => Value::Bytes(b.buffer().to_vec()),
        _ => return None,
    })
}

fn props_from<'a>(
    pairs: impl Iterator<Item = (&'a u16, &'a PropertyValue)>,
    cp: Option<u16>,
    used: &mut Option<String8Decoding>,
) -> Props {
    let mut props = Props::new();
    for (id, v) in pairs {
        if let Some(v) = value(v, cp, used) {
            props.insert(*id, v);
        }
    }
    props
}

/// A message's properties and recipients; attachments are added by the
/// caller, which knows the concrete message type.
fn message_bag(message: &dyn Message) -> MessageBag {
    let pairs: Vec<(u16, &PropertyValue)> =
        message.properties().iter().map(|(k, v)| (*k, v)).collect();
    let cp = code_page_of(&pairs);
    let mut used = None;
    let props = props_from(message.properties().iter(), cp, &mut used);
    let mut recipients = Vec::new();
    if let Some(table) = message.recipient_table() {
        let context = table.context();
        for row in table.rows_matrix() {
            let Ok(columns) = row.columns(context) else {
                continue;
            };
            let mut r = Props::new();
            for (descriptor, column) in context.columns().iter().zip(columns) {
                let Some(column) = column else { continue };
                if let Ok(v) = table.read_column(&column, descriptor.prop_type())
                    && let Some(v) = value(&v, cp, &mut used)
                {
                    r.insert(descriptor.prop_id(), v);
                }
            }
            recipients.push(r);
        }
    }
    MessageBag {
        props,
        recipients,
        attachments: Vec::new(),
        unreadable_attachments: 0,
        string8: used,
    }
}

fn attachment_bag(attachment: &dyn Attachment, cp: Option<u16>) -> AttachmentBag {
    let mut used = None;
    let mut props = props_from(attachment.properties().iter(), cp, &mut used);
    let content = match attachment.data() {
        Some(AttachmentData::Binary(b)) => Content::Bytes(b.buffer().to_vec()),
        Some(AttachmentData::Message(m)) => {
            let mut bag = message_bag(m.as_ref());
            // The crate opens an embedded message as `Rc<dyn Message>`,
            // which offers no way to open its attachments; they are counted.
            bag.unreadable_attachments = m.attachment_table().map_or(0, |t| {
                u32::try_from(t.rows_matrix().count()).unwrap_or(u32::MAX)
            });
            Content::Message(Box::new(bag))
        }
        None => Content::Missing,
    };
    // The data is in `content`; do not carry it twice.
    if let Some(Value::Bytes(_)) = props.get(0x3701) {
        props.insert(0x3701, Value::Int(0));
    }
    AttachmentBag { props, content }
}

/// A fingerprint of a file: FNV-1a over its first 64 KiB and its size.
/// It tells a resumed import whether the file is still the same one.
///
/// # Errors
///
/// Fails when the file cannot be read.
pub fn fingerprint(path: &Path) -> io::Result<u64> {
    let mut file = File::open(path)?;
    let size = file.metadata()?.len();
    let mut head = vec![0u8; 64 * 1024];
    let mut filled = 0;
    while filled < head.len() {
        let n = file.read(&mut head[filled..])?;
        if n == 0 {
            break;
        }
        filled += n;
    }
    head.truncate(filled);
    Ok(fnv1a(&size.to_le_bytes(), fnv1a(&head, FNV_OFFSET)))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn empty_pst() -> std::path::PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../vendor/outlook-pst/examples/Empty.pst")
    }

    #[test]
    fn opens_the_public_empty_store() {
        let pst = PstFile::open(&empty_pst()).unwrap();
        assert_eq!(pst.format(), Format::Unicode);
        let folders = pst.folders().unwrap();
        assert!(!folders.is_empty());
        assert_eq!(folders[0].depth, 0);
        assert_eq!(folders[0].parent, None);
        assert!(folders.iter().skip(1).all(|f| f.parent.is_some()));
        assert!(folders.iter().all(|f| f.items == 0 && f.mail_items == 0));
        for f in &folders {
            assert!(pst.items(f.id).unwrap().is_empty());
        }
    }

    #[test]
    fn a_file_that_is_not_a_pst_is_refused_with_a_class() {
        let dir = std::env::temp_dir().join(format!("nomailer-pst-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("not.pst");
        std::fs::write(
            &path,
            b"!BDN this is not a PST file at all, only some text 12345",
        )
        .unwrap();
        let err = PstFile::open(&path).err().unwrap();
        assert!(err.0.starts_with("open: "), "{err}");
        assert!(!err.0.contains("12345"));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn fingerprints_change_with_content() {
        let a = fingerprint(&empty_pst()).unwrap();
        assert_eq!(a, fingerprint(&empty_pst()).unwrap());
        let dir = std::env::temp_dir().join(format!("nomailer-fp-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("copy.pst");
        let mut data = std::fs::read(empty_pst()).unwrap();
        std::fs::write(&path, &data).unwrap();
        assert_eq!(fingerprint(&path).unwrap(), a);
        data[100] ^= 1;
        std::fs::write(&path, &data).unwrap();
        assert_ne!(fingerprint(&path).unwrap(), a);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn string8_values_use_the_message_code_page() {
        let mut used = None;
        // "Vi" + U+1EC7 is not in 1258 as one byte; 0xEA is "ê" in 1258.
        assert_eq!(decode_string8(b"Vi\xeat\0", Some(1258), &mut used), "Viêt");
        assert_eq!(used, Some(String8Decoding::CodePage(1258)));
        let mut used = None;
        assert_eq!(decode_string8(b"caf\xe9", None, &mut used), "café");
        assert_eq!(used, Some(String8Decoding::Assumed1252));
    }

    #[test]
    fn a_panic_in_the_parser_is_an_error() {
        let read: Result<u32, ReadError> = guarded("message", || {
            let sizes: Vec<u16> = vec![4];
            // What the parser does with a crafted row size: 4 - 8 overflows.
            let n = sizes[0]
                .checked_sub(8)
                .map_or_else(|| panic!("overflow"), usize::from);
            Ok(u32::try_from(n).unwrap_or(0))
        });
        assert_eq!(read, Err(ReadError("message: damaged structure".into())));
        assert_eq!(guarded("message", || Ok(7)), Ok(7));
    }

    #[test]
    fn error_classes_hide_digits() {
        let e = class("message", &"Invalid node 0x1234 at offset 99887");
        assert_eq!(e.0, "message: Invalid node #x# at offset #");
    }
}
