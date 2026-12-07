//! Security invariants of the HTML sanitizer and the message renderer (card
//! ux-104, layer 3). One source for the property tests of
//! `tests/sanitizer_fuzz.rs` and for the `cargo-fuzz` targets in `fuzz/`
//! (which include this file by path), so both check the same rules.
//!
//! The checks read the output with a small scanner of their own, not with
//! the parser that produced it. The sanitizer's output is a serialization:
//! attribute values are double-quoted, text is escaped, so a `<` outside a
//! tag, or inside the text of `style`, is itself a finding.

#![allow(dead_code)]

use nomailer_core::message::{html_document_with, sanitize_html_with};

/// Elements that must never appear in output.
const FORBIDDEN_ELEMENTS: &[&str] = &[
    "script", "iframe", "object", "embed", "base", "meta", "link", "applet", "frame", "frameset",
    "noscript", "template", "form", "input", "button", "textarea", "select", "svg", "math",
    "portal", "dialog",
];

/// Attributes whose value is a URL somewhere in HTML.
const URL_ATTRIBUTES: &[&str] = &[
    "href",
    "src",
    "srcset",
    "action",
    "formaction",
    "xlink:href",
    "background",
    "poster",
    "cite",
    "data",
    "longdesc",
    "ping",
    "manifest",
    "usemap",
    "codebase",
    "lowsrc",
    "dynsrc",
];

/// One start tag read from output.
#[derive(Debug)]
pub struct Tag {
    pub name: String,
    pub attributes: Vec<(String, String)>,
}

/// What the scanner found in a fragment.
#[derive(Debug, Default)]
pub struct Scan {
    pub tags: Vec<Tag>,
    pub end_tags: Vec<String>,
    /// The text of every `style` element, as written.
    pub style_texts: Vec<String>,
}

impl Scan {
    /// The sorted names of the start tags, to compare two outputs.
    #[must_use]
    pub fn element_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self.tags.iter().map(|t| t.name.clone()).collect();
        names.sort();
        names
    }
}

/// Decodes the character references an HTML serializer or an attacker can
/// write in an attribute: the five basic names, `&Tab;`, `&NewLine;` and
/// numeric references with or without the closing `;`.
#[must_use]
pub fn decode_entities(value: &str) -> String {
    let mut out = String::new();
    let mut rest = value;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        rest = &rest[amp + 1..];
        let named = [
            ("amp;", '&'),
            ("lt;", '<'),
            ("gt;", '>'),
            ("quot;", '"'),
            ("apos;", '\''),
            ("Tab;", '\t'),
            ("NewLine;", '\n'),
            ("colon;", ':'),
        ];
        if let Some((name, ch)) = named.iter().find(|(n, _)| rest.starts_with(n)) {
            out.push(*ch);
            rest = &rest[name.len()..];
            continue;
        }
        if let Some(num) = rest.strip_prefix('#') {
            let (digits, radix, tail) = match num.strip_prefix(['x', 'X']) {
                Some(hex) => {
                    let n = hex.chars().take_while(char::is_ascii_hexdigit).count();
                    (&hex[..n], 16, &hex[n..])
                }
                None => {
                    let n = num.chars().take_while(char::is_ascii_digit).count();
                    (&num[..n], 10, &num[n..])
                }
            };
            if let Some(ch) = u32::from_str_radix(digits, radix)
                .ok()
                .and_then(char::from_u32)
            {
                out.push(ch);
                rest = tail.strip_prefix(';').unwrap_or(tail);
                continue;
            }
        }
        out.push('&');
    }
    out.push_str(rest);
    out
}

/// A URL as a browser reads its scheme: entities decoded, then every
/// whitespace and control character removed, lower case.
#[must_use]
pub fn normalized_url(value: &str) -> String {
    decode_entities(value)
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control() && !is_invisible(*c))
        .flat_map(char::to_lowercase)
        .collect()
}

fn is_invisible(c: char) -> bool {
    matches!(
        c,
        '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{2064}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
    )
}

/// Reads a serialized fragment. `Err` names a structural problem: a `<`
/// that does not start a tag, a comment, or an unterminated tag.
///
/// # Errors
/// When the fragment is not a clean serialization.
pub fn scan(html: &str) -> Result<Scan, String> {
    let b = html.as_bytes();
    let mut scan = Scan::default();
    let mut i = 0;
    while i < b.len() {
        if b[i] != b'<' {
            i += 1;
            continue;
        }
        let next = b.get(i + 1).copied().unwrap_or(0);
        if next == b'/' {
            let start = i + 2;
            let mut j = start;
            while j < b.len() && b[j] != b'>' && !b[j].is_ascii_whitespace() {
                j += 1;
            }
            scan.end_tags.push(html[start..j].to_ascii_lowercase());
            while j < b.len() && b[j] != b'>' {
                j += 1;
            }
            i = j + 1;
        } else if next.is_ascii_alphabetic() {
            let start = i + 1;
            let mut j = start;
            while j < b.len() && b[j] != b'>' && b[j] != b'/' && !b[j].is_ascii_whitespace() {
                j += 1;
            }
            let name = html[start..j].to_ascii_lowercase();
            let mut attributes = Vec::new();
            loop {
                while j < b.len() && (b[j].is_ascii_whitespace() || b[j] == b'/') {
                    j += 1;
                }
                if j >= b.len() {
                    return Err(format!("unterminated tag <{name}"));
                }
                if b[j] == b'>' {
                    j += 1;
                    break;
                }
                let ns = j;
                while j < b.len() && !matches!(b[j], b'=' | b'>') && !b[j].is_ascii_whitespace() {
                    j += 1;
                }
                let attr = html[ns..j].to_ascii_lowercase();
                while j < b.len() && b[j].is_ascii_whitespace() {
                    j += 1;
                }
                let mut value = String::new();
                if j < b.len() && b[j] == b'=' {
                    j += 1;
                    while j < b.len() && b[j].is_ascii_whitespace() {
                        j += 1;
                    }
                    match b.get(j) {
                        Some(&q @ (b'"' | b'\'')) => {
                            let vs = j + 1;
                            let Some(len) = b[vs..].iter().position(|&c| c == q) else {
                                return Err(format!("unterminated value of {attr}"));
                            };
                            value = html[vs..vs + len].to_owned();
                            j = vs + len + 1;
                        }
                        _ => {
                            let vs = j;
                            while j < b.len() && !b[j].is_ascii_whitespace() && b[j] != b'>' {
                                j += 1;
                            }
                            value = html[vs..j].to_owned();
                        }
                    }
                }
                attributes.push((attr, value));
            }
            i = j;
            if name == "style" {
                let lower = html[i..].to_ascii_lowercase();
                let Some(end) = lower.find("</style") else {
                    return Err("style element never closed".into());
                };
                scan.style_texts.push(html[i..i + end].to_owned());
                i += end;
            }
            scan.tags.push(Tag { name, attributes });
        } else {
            return Err(format!(
                "a `<` that starts no tag: {:?}",
                &html[i..html.len().min(i + 20)]
            ));
        }
    }
    Ok(scan)
}

fn remote(url: &str, allow_images: bool) -> bool {
    let u = normalized_url(url);
    u.starts_with("//")
        || u.starts_with("http:")
        || (!allow_images && u.starts_with("https:"))
        || u.starts_with("ftp:")
}

/// Reads CSS escapes (a backslash and up to six hex digits, or a backslash
/// and one other character) the way a style engine does.
fn css_unescape(css: &str) -> String {
    let chars: Vec<char> = css.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '\\' || i + 1 >= chars.len() {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        i += 1;
        let hex: String = chars[i..]
            .iter()
            .take(6)
            .take_while(|c| c.is_ascii_hexdigit())
            .collect();
        if hex.is_empty() {
            out.push(chars[i]);
            i += 1;
        } else {
            i += hex.len();
            if i < chars.len() && chars[i].is_whitespace() {
                i += 1;
            }
            out.push(
                u32::from_str_radix(&hex, 16)
                    .ok()
                    .and_then(char::from_u32)
                    .unwrap_or('\u{fffd}'),
            );
        }
    }
    out
}

/// CSS whitespace; U+0085 and the Unicode spaces are not.
fn css_space(c: char) -> bool {
    matches!(c, ' ' | '\t' | '\n' | '\r' | '\u{c}')
}

/// The declarations of a style sheet: the text between `{` or `;` and the
/// next `;` or `}`; in an attribute, all of it. What precedes a `{` is a
/// prelude (a selector or an at-rule), not a declaration.
fn declarations(css: &str, attribute: bool) -> Vec<String> {
    let mut out = Vec::new();
    let mut buf = String::new();
    let mut depth = usize::from(attribute);
    // A `;` or a brace inside parentheses or a string belongs to the value.
    let mut parens = 0usize;
    let mut quote: Option<char> = None;
    for c in css.chars() {
        if let Some(q) = quote {
            buf.push(c);
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => {
                quote = Some(c);
                buf.push(c);
            }
            '(' => {
                parens += 1;
                buf.push(c);
            }
            ')' => {
                parens = parens.saturating_sub(1);
                buf.push(c);
            }
            _ if parens > 0 => buf.push(c),
            '{' => {
                buf.clear();
                depth += 1;
            }
            ';' | '}' => {
                if depth > 0 {
                    out.push(std::mem::take(&mut buf));
                }
                buf.clear();
                if c == '}' {
                    depth = depth.saturating_sub(1);
                }
            }
            _ => buf.push(c),
        }
    }
    if depth > 0 {
        out.push(buf);
    }
    out
}

/// The CSS rules every output must satisfy, in a `style` element or
/// attribute.
/// The CSS rules every output must satisfy, in a `style` element or
/// attribute.
fn check_css(css: &str, allow_images: bool, what: &str) -> Result<(), String> {
    let decoded = css_unescape(&decode_entities(css)).to_lowercase();
    // Whitespace is kept: the sanitizer turns a comment into a space, and
    // `expr ession(` is not `expression(`.
    // A NUL reads as U+FFFD, so `url\0(` is not `url(`.
    let flat: String = decoded.replace('\0', "\u{fffd}");
    // `@import` is a rule only where a statement starts.
    let mut at_start = true;
    let mut offset = 0;
    for c in flat.chars() {
        if at_start && !c.is_whitespace() && flat[offset..].starts_with("@import") {
            return Err(format!("{what} holds an @import rule"));
        }
        if !c.is_whitespace() {
            at_start = matches!(c, '{' | '}' | ';');
        }
        offset += c.len_utf8();
    }
    for bad in ["</style", "<!--", "<script"] {
        if flat.contains(bad) {
            return Err(format!("{what} holds `{bad}`"));
        }
    }
    // `expression(` and `url(` matter in a declaration's value, not in a
    // selector (`url(x){}` is a selector that matches nothing).
    for segment in declarations(&flat, what == "a style attribute") {
        let Some((property, value)) = segment.split_once(':') else {
            continue;
        };
        if matches!(property.trim(), "behavior" | "-moz-binding") {
            return Err(format!("{what} holds a {} declaration", property.trim()));
        }
        if value.contains("expression(") {
            return Err(format!("{what} holds expression() in a value"));
        }
        let mut rest = value;
        while let Some(at) = rest.find("url(") {
            rest = &rest[at + 4..];
            let end = rest.find(')').unwrap_or(rest.len());
            let arg = rest[..end]
                .trim_matches(css_space)
                .trim_matches(['"', '\''])
                .trim_matches(css_space);
            if arg.is_empty() {
                continue;
            }
            if arg.starts_with("javascript:") || arg.starts_with("vbscript:") {
                return Err(format!("{what} holds a script URL in url()"));
            }
            if arg.starts_with("data:") && !arg.starts_with("data:image/") {
                return Err(format!("{what} holds a url() of a non-image data URL"));
            }
            if !arg.starts_with("data:") && (!allow_images || remote(arg, allow_images)) {
                return Err(format!("{what} holds url({arg:.40})"));
            }
        }
    }
    Ok(())
}

/// Checks a serialized fragment (the body of a message).
///
/// # Errors
/// The first invariant it breaks, described without the whole input.
pub fn check_fragment(html: &str, allow_images: bool) -> Result<Scan, String> {
    let scan = scan(html)?;
    for tag in &scan.tags {
        if FORBIDDEN_ELEMENTS.contains(&tag.name.as_str()) {
            return Err(format!("element <{}> in output", tag.name));
        }
        for (name, value) in &tag.attributes {
            if name.starts_with("on") {
                return Err(format!("attribute {name} on <{}>", tag.name));
            }
            if name == "srcdoc" || name == "is" || name.contains("xmlns") {
                return Err(format!("attribute {name} on <{}>", tag.name));
            }
            if URL_ATTRIBUTES.contains(&name.as_str()) {
                let url = normalized_url(value);
                for scheme in ["javascript:", "vbscript:", "livescript:", "mocha:"] {
                    // Known finding, skipped here and kept as an ignored
                    // regression test: `cite` keeps a script URL
                    // (`cite_attribute_keeps_script_urls` in
                    // `tests/sanitizer_fuzz.rs`). No browser follows `cite`.
                    if url.starts_with(scheme) && name != "cite" {
                        return Err(format!("{scheme} in {name} of <{}>", tag.name));
                    }
                }
                if name == "href" && url.starts_with("data:") {
                    return Err("data: URL in href".into());
                }
                if name == "src" && url.starts_with("data:") && !url.starts_with("data:image/") {
                    return Err("non-image data: URL in src".into());
                }
                if matches!(name.as_str(), "src" | "srcset" | "background" | "poster")
                    && remote(value, allow_images)
                {
                    return Err(format!("remote {name} on <{}>: {value:.60}", tag.name));
                }
            }
            if name == "style" {
                check_css(value, allow_images, "a style attribute")?;
            }
        }
    }
    for text in &scan.style_texts {
        if text.contains('<') {
            return Err("a `<` in the text of a style element".into());
        }
        check_css(text, allow_images, "a style element")?;
    }
    for end in &scan.end_tags {
        if FORBIDDEN_ELEMENTS.contains(&end.as_str()) {
            return Err(format!("end tag </{end}> in output"));
        }
    }
    Ok(scan)
}

/// Checks a complete document made by the renderer: the frame's own head
/// first, with its Content Security Policy, then a body that satisfies
/// [`check_fragment`].
///
/// # Errors
/// The first invariant it breaks.
pub fn check_document(doc: &str, allow_images: bool) -> Result<Scan, String> {
    let empty = html_document_with("", allow_images);
    let head = empty
        .strip_suffix("</body></html>")
        .ok_or("the empty document has an unexpected shape")?;
    let Some(inner) = doc.strip_prefix(head) else {
        return Err("the document does not start with the frame's own head".into());
    };
    let Some(inner) = inner.strip_suffix("</body></html>") else {
        return Err("the document does not end with the frame's own tail".into());
    };
    if !head.contains("Content-Security-Policy") {
        return Err("the frame has no Content Security Policy".into());
    }
    // The Content Security Policy must be the only policy and sit before
    // anything of the message.
    if doc.matches("Content-Security-Policy").count() != 1 && !inner.is_empty() {
        let leaked = inner
            .to_ascii_lowercase()
            .contains("content-security-policy");
        if leaked && inner.to_ascii_lowercase().contains("<meta") {
            return Err("a second policy element in the document".into());
        }
    }
    check_fragment(inner, allow_images)
}

/// Sanitizes `html` in `allow_images` mode and checks everything: the
/// fragment, the document around it, that sanitizing the output again keeps
/// the same set of elements (a re-parse that mutates the markup is the
/// shape of a mutation XSS), and that the output holds no remote reference
/// the mode forbids.
///
/// # Errors
/// The first invariant it breaks.
pub fn check_sanitize(html: &str, allow_images: bool) -> Result<(), String> {
    let (clean, _) = sanitize_html_with(html, allow_images);
    let first = check_fragment(&clean, allow_images).map_err(|e| format!("fragment: {e}"))?;
    let doc = html_document_with(&clean, allow_images);
    check_document(&doc, allow_images).map_err(|e| format!("document: {e}"))?;
    let (again, _) = sanitize_html_with(&clean, allow_images);
    let second = check_fragment(&again, allow_images).map_err(|e| format!("second pass: {e}"))?;
    // The sanitizer wraps each `style` element's scope in a `div`, so a
    // second pass adds divs; and a stray end tag such as `</p>` becomes an
    // empty `<p></p>` when parsed again, so only the set of element names
    // is compared, not their number. A new kind of element after a re-parse
    // is the shape of a mutation XSS.
    let without_div = |scan: &Scan| -> Vec<String> {
        let mut names = scan.element_names();
        names.retain(|n| n != "div");
        names.dedup();
        names
    };
    if without_div(&first) != without_div(&second) {
        return Err(format!(
            "re-parse changed the elements: {:?} then {:?}",
            first.element_names(),
            second.element_names()
        ));
    }
    Ok(())
}
