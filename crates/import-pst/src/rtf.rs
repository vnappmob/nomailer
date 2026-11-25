//! Plain text from RTF, for messages whose only body is compressed RTF.
//!
//! Not an RTF renderer: it keeps the text of the document and drops
//! formatting, tables of fonts and colours, pictures and other
//! destinations. Hex escapes are decoded with the document's `\ansicpg`
//! code page, `\u` escapes as Unicode.

use crate::text::code_page;

/// Destinations whose text is not part of the document body.
const SKIPPED: &[&str] = &[
    "fonttbl",
    "colortbl",
    "stylesheet",
    "info",
    "pict",
    "object",
    "header",
    "footer",
    "listtable",
    "listoverridetable",
    "rsidtbl",
    "generator",
    "xmlnstbl",
    "themedata",
    "datastore",
    "latentstyles",
    "filetbl",
    "revtbl",
];

struct Group {
    skip: bool,
    /// Characters to drop after a `\u` escape (`\uc`).
    uc: usize,
}

/// The text of an RTF document.
pub fn to_text(rtf: &str) -> String {
    let bytes = rtf.as_bytes();
    let mut out = String::new();
    let mut pending: Vec<u8> = Vec::new();
    let mut encoding = encoding_rs::WINDOWS_1252;
    let mut stack: Vec<Group> = vec![Group { skip: false, uc: 1 }];
    let mut drop_next = 0usize;
    let mut i = 0;

    let flush = |pending: &mut Vec<u8>, out: &mut String, enc: &'static encoding_rs::Encoding| {
        if !pending.is_empty() {
            out.push_str(&enc.decode_without_bom_handling(pending).0);
            pending.clear();
        }
    };

    while i < bytes.len() {
        let skip = stack.last().is_some_and(|g| g.skip);
        match bytes[i] {
            b'{' => {
                let uc = stack.last().map_or(1, |g| g.uc);
                stack.push(Group { skip, uc });
                // `{\*\dest ...}` is an optional destination: skipped.
                if bytes.get(i + 1) == Some(&b'\\')
                    && bytes.get(i + 2) == Some(&b'*')
                    && let Some(g) = stack.last_mut()
                {
                    g.skip = true;
                }
                i += 1;
            }
            b'}' => {
                if stack.len() > 1 {
                    stack.pop();
                }
                i += 1;
            }
            b'\\' => {
                let next = bytes.get(i + 1).copied().unwrap_or(b' ');
                if next == b'\'' {
                    let hex = bytes
                        .get(i + 2..i + 4)
                        .and_then(|h| std::str::from_utf8(h).ok());
                    if let Some(b) = hex.and_then(|h| u8::from_str_radix(h, 16).ok()) {
                        if drop_next > 0 {
                            drop_next -= 1;
                        } else if !skip {
                            pending.push(b);
                        }
                    }
                    i += 4;
                    continue;
                }
                if !next.is_ascii_alphabetic() {
                    // Control symbol: `\\`, `\{`, `\}`, `\~`, `\-`, `\*`, …
                    if !skip {
                        match next {
                            b'\\' | b'{' | b'}' => {
                                flush(&mut pending, &mut out, encoding);
                                out.push(char::from(next));
                            }
                            b'~' => {
                                flush(&mut pending, &mut out, encoding);
                                out.push('\u{a0}');
                            }
                            b'\n' | b'\r' => {
                                flush(&mut pending, &mut out, encoding);
                                out.push('\n');
                            }
                            _ => {}
                        }
                    }
                    i += 2;
                    continue;
                }
                let start = i + 1;
                let mut j = start;
                while j < bytes.len() && bytes[j].is_ascii_alphabetic() {
                    j += 1;
                }
                let word = &rtf[start..j];
                let num_start = j;
                if j < bytes.len() && bytes[j] == b'-' {
                    j += 1;
                }
                while j < bytes.len() && bytes[j].is_ascii_digit() {
                    j += 1;
                }
                let param: Option<i64> = rtf[num_start..j].parse().ok();
                if j < bytes.len() && bytes[j] == b' ' {
                    j += 1;
                }
                i = j;
                if SKIPPED.contains(&word) {
                    if let Some(g) = stack.last_mut() {
                        g.skip = true;
                    }
                    continue;
                }
                match word {
                    "ansicpg" => {
                        if let Some(enc) = param
                            .and_then(|p| u16::try_from(p).ok())
                            .and_then(code_page)
                        {
                            encoding = enc;
                        }
                    }
                    "uc" => {
                        if let Some(g) = stack.last_mut() {
                            g.uc = param.and_then(|p| usize::try_from(p).ok()).unwrap_or(1);
                        }
                    }
                    "u" if !skip => {
                        flush(&mut pending, &mut out, encoding);
                        let code = param.unwrap_or(0);
                        let code = if code < 0 { code + 65_536 } else { code };
                        if let Some(c) = u32::try_from(code).ok().and_then(char::from_u32) {
                            out.push(c);
                        }
                        drop_next = stack.last().map_or(1, |g| g.uc);
                    }
                    "par" | "line" | "row" | "sect" | "page" if !skip => {
                        flush(&mut pending, &mut out, encoding);
                        out.push('\n');
                    }
                    "tab" | "cell" if !skip => {
                        flush(&mut pending, &mut out, encoding);
                        out.push('\t');
                    }
                    _ => {}
                }
            }
            b'\r' | b'\n' => i += 1,
            b => {
                if drop_next > 0 {
                    drop_next -= 1;
                } else if !skip {
                    pending.push(b);
                }
                i += 1;
            }
        }
    }
    flush(&mut pending, &mut out, encoding);
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_text_and_drops_tables() {
        let rtf = r"{\rtf1\ansi\ansicpg1252\deff0{\fonttbl{\f0 Arial;}}{\colortbl;\red0\green0\blue0;}
{\*\generator Test;}\f0\fs20 Hello\par World \{braces\}\tab end\par}";
        assert_eq!(to_text(rtf), "Hello\nWorld {braces}\tend");
    }

    #[test]
    fn decodes_hex_with_the_code_page_and_unicode_escapes() {
        let rtf = r"{\rtf1\ansi\ansicpg1252 caf\'e9 \uc1\u7879?t}";
        assert_eq!(to_text(rtf), "café ệt");
    }

    #[test]
    fn negative_unicode_escapes() {
        // \u-3913 is U+F0B7 in the private use area; it must not panic.
        let rtf = r"{\rtf1 a\u-3913?b}";
        assert_eq!(to_text(rtf), "a\u{f0b7}b");
    }
}
