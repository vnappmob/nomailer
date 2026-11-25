//! An owned copy of what the converter needs from one PST message.
//!
//! The reader fills it; tests build it by hand. Strings are already decoded
//! (`PtypString8` with the message's code page), so nothing here depends on
//! the PST crate.

use std::collections::BTreeMap;

/// MAPI property ids (MS-OXPROPS) used by the reader and the converter.
pub mod prop {
    pub const MESSAGE_CLASS: u16 = 0x001A;
    pub const SUBJECT: u16 = 0x0037;
    pub const CLIENT_SUBMIT_TIME: u16 = 0x0039;
    pub const SENT_REPRESENTING_NAME: u16 = 0x0042;
    pub const SENT_REPRESENTING_ADDRTYPE: u16 = 0x0064;
    pub const SENT_REPRESENTING_EMAIL_ADDRESS: u16 = 0x0065;
    pub const TRANSPORT_MESSAGE_HEADERS: u16 = 0x007D;
    pub const SENDER_NAME: u16 = 0x0C1A;
    pub const RECIPIENT_TYPE: u16 = 0x0C15;
    pub const SENDER_ADDRTYPE: u16 = 0x0C1E;
    pub const SENDER_EMAIL_ADDRESS: u16 = 0x0C1F;
    pub const MESSAGE_DELIVERY_TIME: u16 = 0x0E06;
    pub const MESSAGE_FLAGS: u16 = 0x0E07;
    pub const BODY: u16 = 0x1000;
    pub const RTF_COMPRESSED: u16 = 0x1009;
    pub const HTML: u16 = 0x1013;
    pub const INTERNET_MESSAGE_ID: u16 = 0x1035;
    pub const INTERNET_REFERENCES: u16 = 0x1039;
    pub const IN_REPLY_TO_ID: u16 = 0x1042;
    pub const LAST_VERB_EXECUTED: u16 = 0x1081;
    pub const FLAG_STATUS: u16 = 0x1090;
    pub const DISPLAY_NAME: u16 = 0x3001;
    pub const ADDRTYPE: u16 = 0x3002;
    pub const EMAIL_ADDRESS: u16 = 0x3003;
    pub const CREATION_TIME: u16 = 0x3007;
    pub const CONTAINER_CLASS: u16 = 0x3613;
    pub const ATTACH_FILENAME: u16 = 0x3704;
    pub const ATTACH_METHOD: u16 = 0x3705;
    pub const ATTACH_LONG_FILENAME: u16 = 0x3707;
    pub const ATTACH_MIME_TAG: u16 = 0x370E;
    pub const ATTACH_CONTENT_ID: u16 = 0x3712;
    pub const SMTP_ADDRESS: u16 = 0x39FE;
    pub const INTERNET_CPID: u16 = 0x3FDE;
    pub const MESSAGE_CODEPAGE: u16 = 0x3FFD;
    pub const SENDER_SMTP_ADDRESS: u16 = 0x5D01;
    pub const SENT_REPRESENTING_SMTP_ADDRESS: u16 = 0x5D02;

    // Contacts (MS-OXOCNTC). Unverified from memory until a real file
    // confirms them; the opt-in sample test counts what each one finds.
    pub const GENERATION: u16 = 0x3A05;
    pub const GIVEN_NAME: u16 = 0x3A06;
    pub const BUSINESS_PHONE: u16 = 0x3A08;
    pub const HOME_PHONE: u16 = 0x3A09;
    pub const SURNAME: u16 = 0x3A11;
    pub const COMPANY: u16 = 0x3A16;
    pub const JOB_TITLE: u16 = 0x3A17;
    pub const PRIMARY_PHONE: u16 = 0x3A1A;
    pub const BUSINESS_PHONE2: u16 = 0x3A1B;
    pub const MOBILE_PHONE: u16 = 0x3A1C;
    pub const OTHER_PHONE: u16 = 0x3A1F;
    pub const HOME_PHONE2: u16 = 0x3A2F;
    pub const BIRTHDAY: u16 = 0x3A42;
    pub const MIDDLE_NAME: u16 = 0x3A44;
    pub const HOME_COUNTRY: u16 = 0x3A5A;
    pub const HOME_POSTAL_CODE: u16 = 0x3A5B;
    pub const HOME_STATE: u16 = 0x3A5C;
    pub const HOME_STREET: u16 = 0x3A5D;
    pub const HOME_CITY: u16 = 0x3A59;
    pub const OTHER_COUNTRY: u16 = 0x3A60;
    pub const OTHER_POSTAL_CODE: u16 = 0x3A61;
    pub const OTHER_STATE: u16 = 0x3A62;
    pub const OTHER_STREET: u16 = 0x3A63;
    pub const OTHER_CITY: u16 = 0x3A5F;

    /// Named properties. A PST file assigns each one an id from 0x8000 up
    /// that differs from file to file; the reader renames the ones listed
    /// in [`crate::reader`] to these fixed ids (a private range), so the
    /// converter never sees a file's own numbering.
    pub mod named {
        pub const APPT_START: u16 = 0xE001;
        pub const APPT_END: u16 = 0xE002;
        pub const APPT_LOCATION: u16 = 0xE003;
        pub const APPT_ALL_DAY: u16 = 0xE004;
        pub const APPT_RECUR: u16 = 0xE005;
        pub const APPT_IS_RECURRING: u16 = 0xE006;
        pub const APPT_BUSY_STATUS: u16 = 0xE007;
        pub const REMINDER_DELTA: u16 = 0xE008;
        pub const REMINDER_SET: u16 = 0xE009;
        pub const PRIVATE: u16 = 0xE00A;
        pub const GLOBAL_OBJECT_ID: u16 = 0xE00B;
        pub const EMAIL1_ADDRESS: u16 = 0xE010;
        pub const EMAIL1_TYPE: u16 = 0xE011;
        pub const EMAIL2_ADDRESS: u16 = 0xE012;
        pub const EMAIL2_TYPE: u16 = 0xE013;
        pub const EMAIL3_ADDRESS: u16 = 0xE014;
        pub const EMAIL3_TYPE: u16 = 0xE015;
        pub const WORK_STREET: u16 = 0xE016;
        pub const WORK_CITY: u16 = 0xE017;
        pub const WORK_STATE: u16 = 0xE018;
        pub const WORK_POSTAL_CODE: u16 = 0xE019;
        pub const WORK_COUNTRY: u16 = 0xE01A;
    }
}

/// A property value, reduced to the kinds the converter reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Int(i64),
    Bool(bool),
    /// `PtypTime`: 100-nanosecond intervals since 1601-01-01 UTC.
    Time(i64),
    Text(String),
    Bytes(Vec<u8>),
}

/// The properties of a message, recipient or attachment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Props(BTreeMap<u16, Value>);

impl Props {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, id: u16, value: Value) {
        self.0.insert(id, value);
    }

    /// Builder form of [`Self::insert`], for tests.
    #[must_use]
    pub fn with(mut self, id: u16, value: Value) -> Self {
        self.insert(id, value);
        self
    }

    /// Renames properties: each `(from, to)` of `map` that is present moves
    /// to its new id. Used for named properties, whose ids differ between
    /// files.
    pub fn rename(&mut self, map: &std::collections::HashMap<u16, u16>) {
        let from: Vec<u16> = self
            .0
            .keys()
            .copied()
            .filter(|k| map.contains_key(k))
            .collect();
        for id in from {
            if let (Some(value), Some(to)) = (self.0.remove(&id), map.get(&id)) {
                self.0.insert(*to, value);
            }
        }
    }

    #[must_use]
    pub fn get(&self, id: u16) -> Option<&Value> {
        self.0.get(&id)
    }

    /// A text value with trailing NULs removed; `None` when absent or empty.
    #[must_use]
    pub fn text(&self, id: u16) -> Option<&str> {
        match self.0.get(&id)? {
            Value::Text(s) => Some(s.trim_end_matches('\0')).filter(|s| !s.is_empty()),
            _ => None,
        }
    }

    #[must_use]
    pub fn int(&self, id: u16) -> Option<i64> {
        match self.0.get(&id)? {
            Value::Int(v) => Some(*v),
            Value::Bool(b) => Some(i64::from(*b)),
            _ => None,
        }
    }

    #[must_use]
    pub fn time(&self, id: u16) -> Option<i64> {
        match self.0.get(&id)? {
            Value::Time(v) => Some(*v),
            _ => None,
        }
    }

    #[must_use]
    pub fn bytes(&self, id: u16) -> Option<&[u8]> {
        match self.0.get(&id)? {
            Value::Bytes(v) => Some(v),
            _ => None,
        }
    }
}

/// One message with its recipients and attachments.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MessageBag {
    pub props: Props,
    /// One entry per row of the recipient table.
    pub recipients: Vec<Props>,
    pub attachments: Vec<AttachmentBag>,
    /// Attachments the reader could not read at all; counted, not imported.
    pub unreadable_attachments: u32,
    /// How `PtypString8` values were decoded, when the message had any.
    pub string8: Option<String8Decoding>,
}

/// The code page used for a message's `PtypString8` values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum String8Decoding {
    /// `PidTagMessageCodepage` or `PidTagInternetCodepage`.
    CodePage(u16),
    /// Neither was usable; Windows-1252 was assumed.
    Assumed1252,
}

/// One attachment.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AttachmentBag {
    pub props: Props,
    pub content: Content,
}

/// What an attachment holds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Content {
    /// File data (attach method 1).
    Bytes(Vec<u8>),
    /// An embedded message (attach method 5).
    Message(Box<MessageBag>),
    /// No data the importer can use.
    #[default]
    Missing,
}

/// Converts a `PtypTime` value to seconds since the Unix epoch.
#[must_use]
pub fn filetime_to_unix(filetime: i64) -> i64 {
    filetime.div_euclid(10_000_000) - 11_644_473_600
}
