//! PST import: reads an Outlook PST file and converts its messages to
//! RFC 5322 messages that a server can import, and its calendar items and
//! contacts to JSCalendar events and JSContact cards ([`pim`]).
//!
//! Native only (invariant 3): this crate is never a dependency of the core.
//! See the architecture document, "P2: PST import". The reader stops at an
//! owned property bag ([`bag::MessageBag`]); the converter works on bags
//! only, so it is tested without PST files.

pub mod bag;
pub mod convert;
mod mime;
pub mod pim;
pub mod reader;
mod rtf;
mod text;

pub use bag::{AttachmentBag, Content, MessageBag, Props, Value};
pub use convert::{Converted, Outcome, convert};
pub use pim::{PimItem, PimOutcome, convert_pim};
pub use reader::{FolderInfo, FolderKind, Format, PstFile, ReadError, fingerprint};
