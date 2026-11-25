//! A minimal MIME writer: header fields, leaf parts in base64, multiparts
//! and `message/rfc822` parts. Lines end in CRLF.

use crate::text::{base64_lines, fnv1a};

/// A MIME entity.
pub struct Part {
    /// Header fields other than `Content-Type` and
    /// `Content-Transfer-Encoding`, already encoded.
    pub headers: Vec<(String, String)>,
    pub content_type: String,
    pub body: Body,
}

pub enum Body {
    /// Written in base64.
    Leaf(Vec<u8>),
    /// `multipart/<subtype>` children.
    Multipart(Vec<Part>),
    /// A complete message, written as is (7bit or 8bit).
    Message(Vec<u8>),
}

impl Part {
    pub fn leaf(content_type: impl Into<String>, data: Vec<u8>) -> Self {
        Self {
            headers: Vec::new(),
            content_type: content_type.into(),
            body: Body::Leaf(data),
        }
    }

    pub fn multipart(subtype: &str, parts: Vec<Part>) -> Self {
        Self {
            headers: Vec::new(),
            content_type: format!("multipart/{subtype}"),
            body: Body::Multipart(parts),
        }
    }

    pub fn header(mut self, name: &str, value: String) -> Self {
        self.headers.push((name.to_owned(), value));
        self
    }
}

/// Writes entities with boundaries that are unique within one message.
pub struct Writer {
    seed: u64,
    next: u32,
}

impl Writer {
    /// `seed` makes boundaries differ between messages, so an embedded
    /// message cannot contain its parent's boundary.
    pub fn new(seed: &[u8]) -> Self {
        Self {
            seed: fnv1a(seed, crate::text::FNV_OFFSET),
            next: 0,
        }
    }

    fn boundary(&mut self) -> String {
        self.next += 1;
        // `=_` cannot occur in base64 or in quoted-printable text.
        format!("=_nomailer_{:016x}_{}", self.seed, self.next)
    }

    /// Writes `part` with `top` header fields before its own (the message
    /// header for the top-level entity).
    pub fn write(&mut self, top: &[(String, String)], part: &Part, out: &mut Vec<u8>) {
        for (name, value) in top.iter().chain(&part.headers) {
            push_field(out, name, value);
        }
        match &part.body {
            Body::Leaf(data) => {
                push_field(out, "Content-Type", &part.content_type);
                push_field(out, "Content-Transfer-Encoding", "base64");
                out.extend_from_slice(b"\r\n");
                base64_lines(data, out);
            }
            Body::Message(raw) => {
                push_field(out, "Content-Type", &part.content_type);
                let encoding = if raw.is_ascii() { "7bit" } else { "8bit" };
                push_field(out, "Content-Transfer-Encoding", encoding);
                out.extend_from_slice(b"\r\n");
                out.extend_from_slice(raw);
                if !raw.ends_with(b"\r\n") {
                    out.extend_from_slice(b"\r\n");
                }
            }
            Body::Multipart(parts) => {
                let boundary = self.boundary();
                push_field(
                    out,
                    "Content-Type",
                    &format!("{}; boundary=\"{boundary}\"", part.content_type),
                );
                out.extend_from_slice(b"\r\n");
                for child in parts {
                    out.extend_from_slice(format!("--{boundary}\r\n").as_bytes());
                    self.write(&[], child, out);
                }
                out.extend_from_slice(format!("--{boundary}--\r\n").as_bytes());
            }
        }
    }
}

fn push_field(out: &mut Vec<u8>, name: &str, value: &str) {
    out.extend_from_slice(name.as_bytes());
    out.extend_from_slice(b": ");
    out.extend_from_slice(value.as_bytes());
    out.extend_from_slice(b"\r\n");
}
