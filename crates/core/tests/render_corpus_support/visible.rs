//! The visible words of an HTML document, for the rendering checks of card
//! ux-104 (`tests/render_corpus.rs`, layers 1 and 2).
//!
//! This is a deliberately small reader, not a browser: it skips what a
//! reader never sees (`head`, `title`, `script`, `style`, `template`, comments
//! and so on) and what the message hides in its own `style` or `hidden`
//! attribute (`display:none`, `visibility:hidden`, `mso-hide:all`,
//! `max-height:0` with `overflow:hidden`). Hiding done by a class in a style
//! block is not seen. It skips `noscript`, which the sanitizer drops with its
//! content as mail clients do (card ux-105). The sanitized document and the original are read by the same
//! code, so a difference between them is the sanitizer's.

const SKIPPED: &[&str] = &[
    "head", "title", "script", "style", "template", "meta", "link", "base", "noscript",
    // The sanitizer removes `svg` and `math` and their text on purpose
    // (invariant 7).
    "svg", "math",
];
/// Elements that do not separate the words around them: `caf<b>é</b>` is
/// one word.
const INLINE: &[&str] = &[
    "a", "abbr", "b", "bdi", "bdo", "big", "cite", "code", "em", "font", "i", "kbd", "label",
    "mark", "q", "s", "small", "span", "strike", "strong", "sub", "sup", "tt", "u", "var",
];
const VOID: &[&str] = &[
    "br", "hr", "img", "input", "meta", "link", "base", "area", "col", "embed", "source", "track",
    "wbr", "param",
];
const LATIN1: [&str; 96] = [
    "nbsp", "iexcl", "cent", "pound", "curren", "yen", "brvbar", "sect", "uml", "copy", "ordf",
    "laquo", "not", "shy", "reg", "macr", "deg", "plusmn", "sup2", "sup3", "acute", "micro",
    "para", "middot", "cedil", "sup1", "ordm", "raquo", "frac14", "frac12", "frac34", "iquest",
    "Agrave", "Aacute", "Acirc", "Atilde", "Auml", "Aring", "AElig", "Ccedil", "Egrave", "Eacute",
    "Ecirc", "Euml", "Igrave", "Iacute", "Icirc", "Iuml", "ETH", "Ntilde", "Ograve", "Oacute",
    "Ocirc", "Otilde", "Ouml", "times", "Oslash", "Ugrave", "Uacute", "Ucirc", "Uuml", "Yacute",
    "THORN", "szlig", "agrave", "aacute", "acirc", "atilde", "auml", "aring", "aelig", "ccedil",
    "egrave", "eacute", "ecirc", "euml", "igrave", "iacute", "icirc", "iuml", "eth", "ntilde",
    "ograve", "oacute", "ocirc", "otilde", "ouml", "divide", "oslash", "ugrave", "uacute", "ucirc",
    "uuml", "yacute", "thorn", "yuml",
];

fn entity(name: &str) -> Option<char> {
    if let Some(num) = name.strip_prefix('#') {
        let code = match num.strip_prefix(['x', 'X']) {
            Some(hex) => u32::from_str_radix(hex, 16).ok()?,
            None => num.parse().ok()?,
        };
        return char::from_u32(code);
    }
    match name {
        "amp" => Some('&'),
        "lt" => Some('<'),
        "gt" => Some('>'),
        "quot" => Some('"'),
        "apos" => Some('\''),
        "ndash" => Some('\u{2013}'),
        "mdash" => Some('\u{2014}'),
        "lsquo" => Some('\u{2018}'),
        "rsquo" => Some('\u{2019}'),
        "ldquo" => Some('\u{201c}'),
        "rdquo" => Some('\u{201d}'),
        "bull" => Some('\u{2022}'),
        "hellip" => Some('\u{2026}'),
        "euro" => Some('\u{20ac}'),
        "trade" => Some('\u{2122}'),
        "zwnj" => Some('\u{200c}'),
        "zwj" => Some('\u{200d}'),
        "ensp" => Some('\u{2002}'),
        "emsp" => Some('\u{2003}'),
        "thinsp" => Some('\u{2009}'),
        _ => LATIN1
            .iter()
            .position(|n| *n == name)
            .and_then(|i| char::from_u32(160 + u32::try_from(i).ok()?)),
    }
}

fn decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(i) = rest.find('&') {
        out.push_str(&rest[..i]);
        rest = &rest[i + 1..];
        let end = rest
            .char_indices()
            .take(12)
            .find(|(_, c)| !c.is_ascii_alphanumeric() && *c != '#')
            .map_or(rest.len().min(12), |(j, _)| j);
        match entity(&rest[..end]) {
            Some(c) => {
                out.push(c);
                rest = rest[end..].strip_prefix(';').unwrap_or(&rest[end..]);
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// Value of `name` in a start tag's text (`a href="x" b`), lower-cased name.
fn attribute(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find(name) {
        let at = from + i;
        from = at + name.len();
        let before_ok = at == 0 || lower.as_bytes()[at - 1].is_ascii_whitespace();
        let after = tag[at + name.len()..].trim_start();
        if !before_ok {
            continue;
        }
        let Some(value) = after.strip_prefix('=') else {
            if after.is_empty() || !after.starts_with(|c: char| c.is_ascii_alphanumeric()) {
                return Some(String::new());
            }
            continue;
        };
        let value = value.trim_start();
        return Some(match value.chars().next() {
            Some(q @ ('"' | '\'')) => value[1..].split(q).next().unwrap_or("").to_owned(),
            _ => value
                .split(|c: char| c.is_ascii_whitespace() || c == '>')
                .next()
                .unwrap_or("")
                .to_owned(),
        });
    }
    None
}

fn hides(tag: &str) -> bool {
    if attribute(tag, "hidden").is_some() {
        return true;
    }
    let Some(style) = attribute(tag, "style") else {
        return false;
    };
    let style: String = style
        .to_ascii_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace())
        .collect();
    let zero_height = style.find("max-height:0").is_some_and(|i| {
        !style[i + "max-height:0".len()..].starts_with(|c: char| c.is_ascii_digit() || c == '.')
    });
    style.contains("display:none")
        || style.contains("visibility:hidden")
        || style.contains("mso-hide:all")
        || (zero_height && style.contains("overflow:hidden"))
}

/// The text a reader sees in `html`, entities decoded, tags removed.
pub fn visible_text(html: &str) -> String {
    let mut out = String::new();
    // Open elements, each with whether it hides its content.
    let mut stack: Vec<(String, bool)> = Vec::new();
    let mut hidden = 0usize;
    let mut rest = html;
    while !rest.is_empty() {
        let Some(lt) = rest.find('<') else {
            if hidden == 0 {
                out.push_str(&decode(rest));
            }
            break;
        };
        if hidden == 0 {
            out.push_str(&decode(&rest[..lt]));
        }
        rest = &rest[lt..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |e| &after[e + 3..]);
            continue;
        }
        let Some(gt) = tag_end(rest) else { break };
        let inner = &rest[1..gt];
        rest = rest.get(gt + 1..).unwrap_or("");
        if inner.starts_with('!') || inner.starts_with('?') {
            continue;
        }
        if let Some(closing) = inner.strip_prefix('/') {
            let name = closing.trim().to_ascii_lowercase();
            if let Some(pos) = stack.iter().rposition(|(n, _)| *n == name) {
                for (_, h) in stack.drain(pos..) {
                    if h {
                        hidden -= 1;
                    }
                }
            }
            if !INLINE.contains(&name.as_str()) {
                out.push(' ');
            }
            continue;
        }
        let name: String = inner
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == ':' || *c == '-')
            .collect::<String>()
            .to_ascii_lowercase();
        if name.is_empty() {
            continue;
        }
        if !INLINE.contains(&name.as_str()) {
            out.push(' ');
        }
        // Raw-text elements: their content is never markup.
        if matches!(name.as_str(), "script" | "style" | "textarea" | "title") {
            let close = format!("</{name}");
            let lower = rest.to_ascii_lowercase();
            let end = lower.find(&close).unwrap_or(lower.len());
            if name == "textarea" && hidden == 0 {
                out.push_str(&decode(&rest[..end]));
            }
            rest = &rest[end..];
            continue;
        }
        if VOID.contains(&name.as_str()) || inner.ends_with('/') {
            continue;
        }
        let hide = hides(inner) || SKIPPED.contains(&name.as_str());
        if hide {
            hidden += 1;
        }
        stack.push((name, hide));
    }
    out
}

/// Index of the `>` closing the tag that starts at the beginning of `s`,
/// skipping quoted attribute values.
fn tag_end(s: &str) -> Option<usize> {
    let mut quote: Option<char> = None;
    for (i, c) in s.char_indices().skip(1) {
        match (quote, c) {
            (None, '"' | '\'') => quote = Some(c),
            (Some(q), _) if c == q => quote = None,
            (None, '>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// The lower-cased words of `text`: runs of letters and digits.
pub fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

/// A start tag: lower-cased name and attributes (names lower-cased, values
/// as written, quotes removed).
pub struct Tag {
    pub name: String,
    pub attrs: Vec<(String, String)>,
}

/// Every start tag of `html` outside comments and raw-text elements
/// (`script`, `style`, `textarea`, `title`).
pub fn start_tags(html: &str) -> Vec<Tag> {
    let mut tags = Vec::new();
    let mut rest = html;
    while let Some(lt) = rest.find('<') {
        rest = &rest[lt..];
        if let Some(after) = rest.strip_prefix("<!--") {
            rest = after.find("-->").map_or("", |e| &after[e + 3..]);
            continue;
        }
        let Some(gt) = tag_end(rest) else { break };
        let inner = &rest[1..gt];
        rest = rest.get(gt + 1..).unwrap_or("");
        if inner.starts_with(['/', '!', '?']) {
            continue;
        }
        let name_len = inner
            .find(|c: char| c.is_ascii_whitespace() || c == '/')
            .unwrap_or(inner.len());
        let name = inner[..name_len].to_ascii_lowercase();
        if name.is_empty() || !name.starts_with(|c: char| c.is_ascii_alphabetic()) {
            continue;
        }
        tags.push(Tag {
            attrs: parse_attrs(&inner[name_len..]),
            name: name.clone(),
        });
        if matches!(name.as_str(), "script" | "style" | "textarea" | "title") {
            let close = format!("</{name}");
            let end = rest.to_ascii_lowercase().find(&close).unwrap_or(rest.len());
            rest = &rest[end..];
        }
    }
    tags
}

fn parse_attrs(mut s: &str) -> Vec<(String, String)> {
    let mut attrs = Vec::new();
    loop {
        s = s.trim_start_matches(|c: char| c.is_ascii_whitespace() || c == '/');
        if s.is_empty() {
            return attrs;
        }
        let name_end = s
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '/')
            .unwrap_or(s.len());
        let name = s[..name_end].to_ascii_lowercase();
        s = s[name_end..].trim_start();
        let mut value = String::new();
        if let Some(after) = s.strip_prefix('=') {
            let after = after.trim_start();
            match after.chars().next() {
                Some(q @ ('"' | '\'')) => {
                    let body = &after[1..];
                    let end = body.find(q).unwrap_or(body.len());
                    value = body[..end].to_owned();
                    s = body.get(end + 1..).unwrap_or("");
                }
                _ => {
                    let end = after
                        .find(|c: char| c.is_ascii_whitespace())
                        .unwrap_or(after.len());
                    value = after[..end].to_owned();
                    s = &after[end..];
                }
            }
        }
        if !name.is_empty() {
            attrs.push((name, value));
        }
    }
}
