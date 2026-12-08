//! A conservative CSS sanitizer for received mail (card p4-18, D41).
//!
//! It understands only what mail needs: qualified rules, one level of
//! `@media`, and declarations. Everything it writes out is a piece it has
//! parsed and checked; anything it does not understand is dropped. Selectors
//! are scoped to the wrapper element of the message ([`SCOPE_CLASS`]), so a
//! style block cannot style anything outside the message, also when the
//! message is quoted in a reply. See the architecture document, "P4: mail
//! rendering fidelity".

use crate::trackers::TrackerReport;

/// Class of the element that wraps a sanitized message body. Every selector
/// of a kept style block is scoped to it.
pub const SCOPE_CLASS: &str = "nm-mail";

/// Largest style sheet read, in bytes; the rest is dropped.
const MAX_INPUT: usize = 256 * 1024;

/// Largest number of rules kept.
const MAX_RULES: usize = 4000;

/// Largest number of selectors kept in one rule's list.
const MAX_SELECTORS: usize = 256;

/// Pseudo-classes that change with what the reader does; a rule with one of
/// them never fetches, so allowing a sender's images does not report hovering
/// or focusing back to the sender.
const INTERACTIVE: &[&str] = &[":hover", ":active", ":focus"];

/// Functions that make the engine fetch a resource.
const FETCHING: &[&str] = &[
    "url(",
    "image(",
    "image-set(",
    "src(",
    "cross-fade(",
    "element(",
    "paint(",
];

/// Values that ran code in old engines or can navigate.
const ACTIVE_VALUES: &[&str] = &["expression(", "javascript:", "vbscript:"];

/// Properties that ran code in old engines.
const ACTIVE_PROPERTIES: &[&str] = &["behavior", "-ms-behavior", "-moz-binding"];

/// Properties that may hold an `https:` image when the user allowed remote
/// images for the message.
const IMAGE_PROPERTIES: &[&str] = &[
    "background",
    "background-image",
    "list-style",
    "list-style-image",
];

/// Sanitizes a style sheet. Returns the scoped CSS (empty when nothing is
/// kept) and the number of remote references removed.
#[must_use]
pub fn sanitize_style_sheet(input: &str, allow_images: bool) -> (String, usize) {
    let (out, blocked, _) = sanitize_style_sheet_reporting(input, allow_images);
    (out, blocked)
}

/// Like [`sanitize_style_sheet`], also returning the `url()` references to
/// known tracking addresses it removed (card ux-60, D64), which are not
/// counted as blocked.
#[must_use]
pub fn sanitize_style_sheet_reporting(
    input: &str,
    allow_images: bool,
) -> (String, usize, TrackerReport) {
    let mut cut = input.len().min(MAX_INPUT);
    while !input.is_char_boundary(cut) {
        cut -= 1;
    }
    let chars: Vec<char> = strip_comments(&input[..cut]);
    let mut state = State {
        allow_images,
        blocked: 0,
        rules: 0,
        no_remote: false,
        trackers: TrackerReport::default(),
    };
    let mut out = String::new();
    rule_list(&chars, 0, &mut out, &mut state);
    (out, state.blocked, state.trackers)
}

/// Sanitizes a list of declarations (a `style` attribute). Returns what is
/// kept, `None` when nothing is, and the number of remote references
/// removed.
#[must_use]
pub fn sanitize_declarations(input: &str, allow_images: bool) -> (Option<String>, usize) {
    let (kept, blocked, _) = sanitize_declarations_reporting(input, allow_images);
    (kept, blocked)
}

/// Like [`sanitize_declarations`], also returning the trackers removed.
#[must_use]
pub fn sanitize_declarations_reporting(
    input: &str,
    allow_images: bool,
) -> (Option<String>, usize, TrackerReport) {
    let chars: Vec<char> = strip_comments(input);
    let mut state = State {
        allow_images,
        blocked: 0,
        rules: 0,
        no_remote: false,
        trackers: TrackerReport::default(),
    };
    let kept = declarations(&chars, &mut state);
    (
        (!kept.is_empty()).then_some(kept),
        state.blocked,
        state.trackers,
    )
}

struct State {
    allow_images: bool,
    blocked: usize,
    rules: usize,
    /// Inside a rule that must not fetch even when images are allowed: an
    /// interactive selector or `@media print`.
    no_remote: bool,
    /// `url()` references to known tracking addresses, removed in every
    /// mode (card ux-60, D64).
    trackers: TrackerReport,
}

/// Removes comments and the HTML comment markers `<!--` and `-->` outside
/// strings. An unterminated comment ends the input.
fn strip_comments(input: &str) -> Vec<char> {
    let chars: Vec<char> = input.chars().collect();
    let mut out = Vec::with_capacity(chars.len());
    let mut i = 0;
    let mut quote: Option<char> = None;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            out.push(c);
            if c == '\\' && i + 1 < chars.len() {
                out.push(chars[i + 1]);
                i += 2;
                continue;
            }
            if c == q || matches!(c, '\n' | '\r' | '\u{c}') {
                quote = None;
            }
            i += 1;
            continue;
        }
        if c == '/' && chars.get(i + 1) == Some(&'*') {
            match find_seq(&chars, i + 2, &['*', '/']) {
                Some(end) => {
                    out.push(' ');
                    i = end + 2;
                }
                None => break,
            }
            continue;
        }
        if starts_with(&chars, i, &['<', '!', '-', '-']) {
            out.push(' ');
            i += 4;
            continue;
        }
        if starts_with(&chars, i, &['-', '-', '>']) {
            out.push(' ');
            i += 3;
            continue;
        }
        if c == '"' || c == '\'' {
            quote = Some(c);
        }
        out.push(c);
        i += 1;
    }
    out
}

fn starts_with(chars: &[char], at: usize, seq: &[char]) -> bool {
    chars.get(at..at + seq.len()) == Some(seq)
}

fn find_seq(chars: &[char], from: usize, seq: &[char]) -> Option<usize> {
    (from..chars.len()).find(|&i| starts_with(chars, i, seq))
}

/// Index of the first of `stops` at nesting level zero, outside strings.
fn find_top(chars: &[char], from: usize, stops: &[char]) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut i = from;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q || matches!(c, '\n' | '\r' | '\u{c}') {
                quote = None;
            }
        } else if depth == 0 && stops.contains(&c) {
            return Some(i);
        } else {
            match c {
                '"' | '\'' => quote = Some(c),
                '(' | '[' => depth += 1,
                ')' | ']' => depth = depth.saturating_sub(1),
                _ => {}
            }
        }
        i += 1;
    }
    None
}

/// Index of the `}` that closes the block opened at `open`, outside strings.
fn block_end(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    let mut quote: Option<char> = None;
    let mut i = open;
    while i < chars.len() {
        let c = chars[i];
        if let Some(q) = quote {
            if c == '\\' {
                i += 2;
                continue;
            }
            if c == q || matches!(c, '\n' | '\r' | '\u{c}') {
                quote = None;
            }
        } else {
            match c {
                '"' | '\'' => quote = Some(c),
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(i);
                    }
                }
                _ => {}
            }
        }
        i += 1;
    }
    None
}

fn text(chars: &[char]) -> String {
    chars.iter().collect()
}

/// Parses a list of rules; `depth` is 0 at the top and 1 inside `@media`.
fn rule_list(chars: &[char], depth: usize, out: &mut String, state: &mut State) {
    let mut pos = 0;
    while pos < chars.len() {
        if state.rules >= MAX_RULES {
            return;
        }
        let c = chars[pos];
        if c.is_whitespace() || c == '}' || c == ';' {
            pos += 1;
            continue;
        }
        if c == '@' {
            let name: String = chars[pos + 1..]
                .iter()
                .take_while(|c| c.is_ascii_alphanumeric() || **c == '-')
                .collect::<String>()
                .to_ascii_lowercase();
            let Some(stop) = find_top(chars, pos + 1, &['{', ';']) else {
                return;
            };
            if chars[stop] == ';' {
                if name == "import" {
                    state.blocked += 1;
                }
                pos = stop + 1;
                continue;
            }
            let Some(end) = block_end(chars, stop) else {
                return;
            };
            let prelude = text(&chars[pos + 1 + name.len()..stop]);
            if name == "import" {
                state.blocked += 1;
            } else if name == "media"
                && depth == 0
                && let Some(query) = media_query(&prelude)
            {
                let mut inner = String::new();
                let outer = state.no_remote;
                state.no_remote = query.to_ascii_lowercase().contains("print");
                rule_list(&chars[stop + 1..end], 1, &mut inner, state);
                state.no_remote = outer;
                if !inner.is_empty() {
                    out.push_str("@media ");
                    out.push_str(&query);
                    out.push('{');
                    out.push_str(&inner);
                    out.push('}');
                }
            }
            pos = end + 1;
            continue;
        }
        let Some(open) = find_top(chars, pos, &['{']) else {
            return;
        };
        let Some(end) = block_end(chars, open) else {
            return;
        };
        state.rules += 1;
        let selectors = scoped_selectors(&text(&chars[pos..open]));
        let outer = state.no_remote;
        if let Some(list) = &selectors {
            let lower = list.to_ascii_lowercase();
            state.no_remote |= INTERACTIVE.iter().any(|p| lower.contains(p));
        }
        let body = declarations(&chars[open + 1..end], state);
        state.no_remote = outer;
        if let (Some(selectors), false) = (selectors, body.is_empty()) {
            out.push_str(&selectors);
            out.push('{');
            out.push_str(&body);
            out.push('}');
        }
        pos = end + 1;
    }
}

/// A media query of plain characters, whitespace collapsed; `None` if it
/// holds anything else.
fn media_query(prelude: &str) -> Option<String> {
    let query = collapse(prelude);
    (!query.is_empty()
        && brackets_balanced(&query)
        && query
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || " (),:.-".contains(c)))
    .then_some(query)
}

fn collapse(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Characters a kept selector may contain.
fn selector_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || " -_.#:*>+~()[]=^$|,".contains(c)
}

/// Scopes a selector list to the message wrapper; `None` if no selector of
/// the list is kept.
fn scoped_selectors(prelude: &str) -> Option<String> {
    let prelude = collapse(prelude);
    if prelude.is_empty() || !prelude.chars().all(selector_char) || !brackets_balanced(&prelude) {
        return None;
    }
    let mut kept = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let chars: Vec<char> = prelude.chars().collect();
    let mut start = 0;
    loop {
        let end = find_top(&chars, start, &[',']).unwrap_or(chars.len());
        if let Some(one) = scope_one(text(&chars[start..end]).trim())
            && seen.insert(one.clone())
        {
            kept.push(one);
        }
        if end >= chars.len() || kept.len() >= MAX_SELECTORS {
            break;
        }
        start = end + 1;
    }
    (!kept.is_empty()).then(|| kept.join(","))
}

/// Scopes one complex selector: leading `html`, `body` and `:root`
/// compounds become the wrapper, anything else is placed inside it.
fn scope_one(selector: &str) -> Option<String> {
    if selector.is_empty() || selector.starts_with(['>', '+', '~']) {
        return None;
    }
    let mut rest = selector;
    let mut combinator = " ";
    loop {
        let end = rest
            .find(|c: char| c.is_whitespace() || matches!(c, '>' | '+' | '~'))
            .unwrap_or(rest.len());
        let compound = rest[..end].to_ascii_lowercase();
        if !matches!(compound.as_str(), "html" | "body" | ":root") {
            break;
        }
        rest = rest[end..].trim_start();
        combinator = " ";
        if let Some(after) = rest.strip_prefix('>') {
            combinator = ">";
            rest = after.trim_start();
        }
    }
    if rest.starts_with(['+', '~']) {
        return None;
    }
    if rest.is_empty() {
        Some(format!(".{SCOPE_CLASS}"))
    } else {
        Some(format!(".{SCOPE_CLASS}{combinator}{rest}"))
    }
}

/// Filters a declaration list, keeping order and `!important`.
fn declarations(chars: &[char], state: &mut State) -> String {
    let mut kept: Vec<String> = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        let end = find_top(chars, start, &[';']).unwrap_or(chars.len());
        if let Some(one) = declaration(&text(&chars[start..end]), state) {
            kept.push(one);
        }
        start = end + 1;
    }
    kept.join(";")
}

fn declaration(raw: &str, state: &mut State) -> Option<String> {
    let (name, value) = raw.split_once(':')?;
    let name = name.trim().to_ascii_lowercase();
    // A string ended by a line break would close differently once the value
    // is collapsed onto one line, so such a value is never kept.
    if break_in_string(value) {
        return None;
    }
    let value = collapse(value);
    let lower = value.to_ascii_lowercase();
    if value.is_empty() || !plain_identifier(&name) {
        return None;
    }
    // CSS escapes can spell any function name.
    if value.contains('\\') {
        if value.contains('(') {
            state.blocked += 1;
        }
        return None;
    }
    if value.contains(['<', '{', '}']) || !balanced_quotes(&value) || !brackets_balanced(&value) {
        return None;
    }
    // `&` has no meaning in a CSS value. It is kept only inside the address
    // of a `url()`, where it separates the parameters of a query string
    // (card ux-110); that `url()` must still pass every check below. A
    // `<style>` block is raw text and an attribute is escaped when it is
    // written, so no `&` is decoded after this check.
    let stray_ampersand = value.contains('&') && outside_url_addresses(&value).contains('&');
    if stray_ampersand && !FETCHING.iter().any(|f| lower.contains(f)) {
        return None;
    }
    // What is written out must read as this one declaration again.
    let collapsed: Vec<char> = value.chars().collect();
    if find_top(&collapsed, 0, &[';']).is_some() {
        return None;
    }
    if ACTIVE_PROPERTIES.contains(&name.as_str())
        || ACTIVE_VALUES.iter().any(|f| lower.contains(f))
        || lower.contains("var(")
    {
        return None;
    }
    if FETCHING.iter().any(|f| lower.contains(f)) {
        if let Some(address) = url_addresses(&value)
            .into_iter()
            .find(|a| crate::trackers::is_remote(a) && crate::trackers::is_known_tracker(a))
        {
            state.trackers.add(&address);
            return None;
        }
        // Removed, and counted as any other image that is not allowed.
        if stray_ampersand {
            state.blocked += 1;
            return None;
        }
        if state.allow_images {
            let value = upgraded(&value);
            let lower = value.to_ascii_lowercase();
            if !state.no_remote && allowed_image(&name, &lower) {
                return Some(format!("{name}:{value}"));
            }
            // Images are allowed, so nothing more would show: not counted.
            if state.no_remote && allowed_image(&name, &lower) {
                return None;
            }
        }
        state.blocked += 1;
        return None;
    }
    if name == "position" && (lower.contains("fixed") || lower.contains("sticky")) {
        return None;
    }
    Some(format!("{name}:{value}"))
}

/// A property name: letters, digits and hyphens, starting with a letter or
/// one hyphen (vendor prefixes). Custom properties (`--x`) are not kept.
fn plain_identifier(name: &str) -> bool {
    let body = name.strip_prefix('-').unwrap_or(name);
    body.starts_with(|c: char| c.is_ascii_lowercase())
        && body
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// Whether a line break, carriage return or form feed sits inside a quoted
/// string of `value`.
fn break_in_string(value: &str) -> bool {
    let mut quote: Option<char> = None;
    let mut escaped = false;
    for c in value.chars() {
        if let Some(q) = quote {
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if matches!(c, '\n' | '\r' | '\u{c}') {
                return true;
            } else if c == q {
                quote = None;
            }
        } else if c == '"' || c == '\'' {
            quote = Some(c);
        }
    }
    false
}

/// Whether `(`/`)` and `[`/`]` outside strings pair up properly.
fn brackets_balanced(value: &str) -> bool {
    let mut stack = Vec::new();
    let mut quote: Option<char> = None;
    for c in value.chars() {
        if let Some(q) = quote {
            if c == q {
                quote = None;
            }
            continue;
        }
        match c {
            '"' | '\'' => quote = Some(c),
            '(' => stack.push(')'),
            '[' => stack.push(']'),
            ')' | ']' if stack.pop() != Some(c) => return false,
            _ => {}
        }
    }
    stack.is_empty() && quote.is_none()
}

fn balanced_quotes(value: &str) -> bool {
    let mut quote: Option<char> = None;
    for c in value.chars() {
        match quote {
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None => {}
        }
    }
    quote.is_none()
}

/// One `url()` holding a plain `https:` address in an image property, and
/// no other fetching function.
/// With images allowed, the address of the first `url(` that starts with
/// `http://` or `//` is rewritten to `https://` (card ux-45, D52); the
/// frame's policy admits `https:` images only. Anything else is returned
/// unchanged and checked by [`allowed_image`] as before.
fn upgraded(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    let Some(at) = lower.find("url(") else {
        return value.to_owned();
    };
    let mut start = at + 4;
    start += value[start..].len() - value[start..].trim_start().len();
    if value[start..].starts_with(['"', '\'']) {
        start += 1;
    }
    let tail = &lower[start..];
    if tail.starts_with("http://") {
        format!("{}https://{}", &value[..start], &value[start + 7..])
    } else if tail.starts_with("//") {
        format!("{}https:{}", &value[..start], &value[start..])
    } else {
        value.to_owned()
    }
}

/// A declaration value without what lies between each `url(` and the next
/// `)`, as [`url_addresses`] reads them.
fn outside_url_addresses(value: &str) -> String {
    let lower = value.to_ascii_lowercase();
    let mut out = String::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("url(") {
        let start = from + at + 4;
        out.push_str(&value[from..start]);
        let end = lower[start..].find(')').map_or(lower.len(), |e| start + e);
        from = end;
    }
    out.push_str(&value[from..]);
    out
}

/// The addresses of every `url(` in a declaration value, unquoted.
fn url_addresses(value: &str) -> Vec<String> {
    let lower = value.to_ascii_lowercase();
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(at) = lower[from..].find("url(") {
        let start = from + at + 4;
        let end = lower[start..].find(')').map_or(lower.len(), |e| start + e);
        let address = value[start..end].trim();
        let address = address
            .strip_prefix(['"', '\''])
            .unwrap_or(address)
            .trim_end_matches(['"', '\''])
            .trim();
        out.push(address.to_owned());
        from = end;
    }
    out
}

fn allowed_image(name: &str, lower: &str) -> bool {
    if !IMAGE_PROPERTIES.contains(&name) || lower.matches("url(").count() != 1 {
        return false;
    }
    if FETCHING
        .iter()
        .filter(|f| **f != "url(")
        .any(|f| lower.contains(f))
    {
        return false;
    }
    let Some(at) = lower.find("url(") else {
        return false;
    };
    let inner = &lower[at + 4..];
    let Some(close) = inner.find(')') else {
        return false;
    };
    let address = inner[..close].trim();
    let address = address
        .strip_prefix('"')
        .and_then(|a| a.strip_suffix('"'))
        .or_else(|| {
            address
                .strip_prefix('\'')
                .and_then(|a| a.strip_suffix('\''))
        })
        .unwrap_or(address);
    address.starts_with("https://")
        && address.len() > "https://".len()
        && !address
            .chars()
            .any(|c| c.is_whitespace() || "\"'()".contains(c))
        && !character_reference(address)
}

/// Whether an `&` of `address` (lower case) could start a character
/// reference: `&#`, a name ended by `;`, or `&lt`, which HTML decodes to
/// `<` even without the `;` (card ux-110). Nothing decodes the address
/// after the sanitizer (a `<style>` block is raw text, and the serializer
/// escapes every `&` of an attribute), but a reader that decoded it once
/// more must still find no `<`. A query string's `&name=value` passes.
fn character_reference(address: &str) -> bool {
    address.match_indices('&').any(|(at, _)| {
        let rest = &address[at + 1..];
        let name = rest
            .find(|c: char| !c.is_ascii_alphanumeric())
            .map_or(rest, |end| &rest[..end]);
        // `&amp` decodes to `&` without the `;` too, so a chain of them
        // can spell a reference after more decoding.
        let mut after = rest;
        while let Some(more) = after.strip_prefix("amp") {
            after = more;
        }
        after.starts_with('#')
            || after.starts_with("lt")
            || (!name.is_empty() && rest[name.len()..].starts_with(';'))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn allowed_http_and_protocol_relative_images_are_upgraded() {
        for (input, kept) in [
            (
                "background:url(http://img.example.test/a.png)",
                "background:url(https://img.example.test/a.png)",
            ),
            (
                "background-image:url( 'HTTP://img.example.test/a.png')",
                "background-image:url( 'https://img.example.test/a.png')",
            ),
            (
                "background:url(\"//img.example.test/a.png\")",
                "background:url(\"https://img.example.test/a.png\")",
            ),
        ] {
            let (out, blocked) = sanitize_declarations(input, true);
            assert_eq!(out.as_deref(), Some(kept), "{input}");
            assert_eq!(blocked, 0);
            // Blocked, they are removed and counted as before.
            let (out, blocked) = sanitize_declarations(input, false);
            assert_eq!(out, None);
            assert_eq!(blocked, 1);
        }
        // Other schemes are not turned into https.
        let (out, blocked) = sanitize_declarations("background:url(ftp://x.example.test/a)", true);
        assert_eq!(out, None);
        assert_eq!(blocked, 1);
    }

    /// Card ux-110: `&` in the address of a kept `url()`, the query
    /// separator of most image CDNs.
    #[test]
    fn ampersand_in_a_kept_image_address() {
        for input in [
            "background:url(https://cdn.example.test/p.jpg?a=1&b=2) no-repeat center / cover",
            "background-image:url(\"https://cdn.example.test/p.jpg?a=1&b=2\")",
            "background:url('https://cdn.example.test/p.jpg?a=1&b=2&c')",
            "background:url(https://cdn.example.test/p.jpg?a=1&gtin=2&amount=3)",
            "list-style-image:url(https://cdn.example.test/dot.png?x=1&y=2)",
        ] {
            let (out, blocked) = sanitize_declarations(input, true);
            assert_eq!(out.as_deref(), Some(input), "{input}");
            assert_eq!(blocked, 0, "{input}");
            // Blocked, it is removed and counted, so Show images appears.
            let (out, blocked) = sanitize_declarations(input, false);
            assert_eq!(out, None, "{input}");
            assert_eq!(blocked, 1, "{input}");
        }
        // Upgraded from http as any other address.
        let (out, _) = sanitize_declarations("background:url(http://cdn.example.test/p?a&b)", true);
        assert_eq!(
            out.as_deref(),
            Some("background:url(https://cdn.example.test/p?a&b)")
        );
        // In a style sheet too, and inside `@media`.
        let css = "td{background:url(https://cdn.example.test/p.jpg?a=1&b=2)}\
                   @media (max-width:480px){td{background-image:url(\"https://cdn.example.test/m.jpg?a&b\")}}";
        let (out, blocked) = sanitize_style_sheet(css, true);
        assert_eq!(blocked, 0);
        assert_eq!(
            out,
            ".nm-mail td{background:url(https://cdn.example.test/p.jpg?a=1&b=2)}\
             @media (max-width:480px){.nm-mail td{background-image:url(\"https://cdn.example.test/m.jpg?a&b\")}}"
        );
        let (out, blocked) = sanitize_style_sheet(css, false);
        assert_eq!(out, "");
        assert_eq!(blocked, 2);
    }

    #[test]
    fn ampersand_elsewhere_is_still_removed() {
        for input in [
            "color:red&",
            "font-family:\"A&B\", Arial",
            "content:\"&lt;\"",
            // Outside the address of the `url()`.
            "background:url(https://cdn.example.test/p.jpg) &x",
            "background:url(https://cdn.example.test/p.jpg) no-repeat, url(https://cdn.example.test/q?a&b)",
            "background:url(\"https://cdn.example.test/p.jpg\"&)",
            // Not an image property: removed and counted, as without `&`.
            "cursor:url(https://cdn.example.test/c.cur?a&b), auto",
        ] {
            for allow in [true, false] {
                let (out, _) = sanitize_declarations(input, allow);
                assert_eq!(out, None, "{input} {allow}");
            }
        }
        // A `<` in any form never reaches the output.
        for input in [
            "background:url(https://cdn.example.test/p?a&</style>)",
            "background:url(https://cdn.example.test/p?a&<b)",
        ] {
            let (out, _) = sanitize_declarations(input, true);
            assert_eq!(out, None, "{input}");
        }
    }

    /// An `&` that could start a character reference is never written,
    /// so decoding the output once more cannot make a `<` (card ux-110,
    /// found by the fuzz test). Such an image counts as blocked.
    #[test]
    fn character_references_in_an_image_address_are_removed() {
        for input in [
            "background:url(https://cdn.example.test/p.jpg?a=1&amp;b=2)",
            "background:url(http://&#60/style)",
            "background:url(https://x.example.test/a?&#60;/style&#62;)",
            "background:url(https://x.example.test/a?&#x3c;/style)",
            "background:url(https://x.example.test/a?&lt;/style&gt;)",
            "background:url(https://x.example.test/a?&lt/style)",
            "background:url(https://x.example.test/a?&LT/style)",
            "background:url(https://x.example.test/a?&amp;lt;/style)",
            "background:url(https://x.example.test/a?&lpar;)",
            "background:url(https://x.example.test/a?&amplt/style)",
            "background:url(https://x.example.test/a?&ampamp#60/style)",
        ] {
            for allow in [true, false] {
                let (out, blocked) = sanitize_declarations(input, allow);
                assert_eq!(out, None, "{input} {allow}");
                assert_eq!(blocked, 1, "{input} {allow}");
            }
        }
    }

    #[test]
    fn a_stray_ampersand_beside_a_url_is_still_counted() {
        for allow in [true, false] {
            let (out, blocked, trackers) = sanitize_declarations_reporting(
                "background:url(https://cdn.example.test/p?a&b) &",
                allow,
            );
            assert_eq!((out, blocked, trackers.count), (None, 1, 0), "{allow}");
            let (out, blocked, trackers) = sanitize_declarations_reporting(
                "background:url(https://mailtrack.io/s.png?a&b) &",
                allow,
            );
            assert_eq!((out, blocked, trackers.count), (None, 0, 1), "{allow}");
        }
    }

    #[test]
    fn tracker_address_with_ampersand_is_removed_in_every_mode() {
        let input = "background-image:url('https://u1.ct.sendgrid.net/wf/open?upn=a&b=c')";
        for allow in [true, false] {
            let (out, blocked, trackers) = sanitize_declarations_reporting(input, allow);
            assert_eq!(out, None);
            assert_eq!(blocked, 0);
            assert_eq!(trackers.count, 1, "{allow}");
        }
        let (out, blocked, trackers) = sanitize_style_sheet_reporting(
            "p{background:url(https://mailtrack.io/s.png?a=1&amp;b=2)}",
            true,
        );
        assert_eq!(out, "");
        assert_eq!(blocked, 0);
        assert_eq!(trackers.count, 1);
    }

    fn sheet(css: &str) -> (String, usize) {
        sanitize_style_sheet(css, false)
    }

    #[test]
    fn ordinary_rules_are_kept_and_scoped() {
        let (css, blocked) = sheet(
            "body { margin:0; background:#f4f4f4 }\n\
             .header td, h1 { color: #003366; font-family: \"Segoe UI\", Arial }\n\
             html > body .x { padding: 4px !important }\n\
             table>tr>td{border:1px solid #ccc}",
        );
        assert_eq!(blocked, 0);
        assert_eq!(
            css,
            ".nm-mail{margin:0;background:#f4f4f4}\
             .nm-mail .header td,.nm-mail h1{color:#003366;font-family:\"Segoe UI\", Arial}\
             .nm-mail .x{padding:4px !important}\
             .nm-mail table>tr>td{border:1px solid #ccc}"
        );
    }

    #[test]
    fn child_combinator_after_the_root_is_kept() {
        assert_eq!(
            sheet("body > table{width:100%}").0,
            ".nm-mail>table{width:100%}"
        );
        assert_eq!(sheet(":root{color:red}").0, ".nm-mail{color:red}");
        assert_eq!(sheet("html>body{color:red}").0, ".nm-mail{color:red}");
    }

    #[test]
    fn selectors_that_could_reach_outside_are_dropped() {
        for css in [
            "body + div{color:red}",
            "body ~ p{color:red}",
            "> p{color:red}",
            "+ p{color:red}",
            "a[href=\"x\"]{color:red}",
            "a\\:hover{color:red}",
            "p/**/</style><script>{color:red}",
            "p<x{color:red}",
            "@{color:red}",
        ] {
            let (out, _) = sheet(css);
            assert!(!out.contains("color:red"), "{css} kept: {out}");
        }
        // A bad selector in a list drops only itself.
        assert_eq!(sheet("p, body + div{color:red}").0, ".nm-mail p{color:red}");
    }

    #[test]
    fn imports_and_fetches_are_removed_and_counted() {
        let (css, blocked) = sheet(
            "@import url(https://t.example.net/a.css);\n\
             @import 'https://t.example.net/b.css';\n\
             p{background:url(https://t.example.net/x.png);color:red}\n\
             div{background-image:image-set('https://t.example.net/y.png' 1x)}\n\
             span{content:src('https://e.example.net')}\n\
             i{background:-webkit-cross-fade(url(a),url(b),50%)}\n\
             b{background:u\\72l(https://t.example.net/z)}",
        );
        assert_eq!(css, ".nm-mail p{color:red}");
        assert_eq!(blocked, 7);
    }

    #[test]
    fn active_and_escaping_css_is_removed() {
        let (css, _) = sheet(
            "p{width:expression(alert(1));behavior:url(x.htc);-moz-binding:url(x.xml#a);\
             color:red;background:javascript:alert(1)}\n\
             div{position:fixed;top:0;left:0}\n\
             nav{position: sticky}\n\
             em{position:absolute}\n\
             q{content:\"\\201C\"}\n\
             s{--x:red;color:var(--x)}\n\
             u{content:\"</style><script>alert(1)</script>\"}",
        );
        assert_eq!(
            css,
            ".nm-mail p{color:red}.nm-mail div{top:0;left:0}.nm-mail em{position:absolute}"
        );
        assert!(!css.contains('<'));
    }

    #[test]
    fn only_media_is_kept_among_at_rules() {
        let (css, blocked) = sheet(
            "@font-face{font-family:x;src:url(https://f.example.net/x.woff)}\n\
             @keyframes spin{from{color:red}to{color:blue}}\n\
             @supports (display:grid){p{color:red}}\n\
             @namespace svg url(http://www.w3.org/2000/svg);\n\
             @charset \"utf-8\";\n\
             @media only screen and (max-width: 600px) { .col { width: 100% !important } \
               @media print{p{color:red}} }\n\
             @media screen and (width < 600px) { p{color:red} }\n\
             p{color:green}",
        );
        assert_eq!(
            css,
            "@media only screen and (max-width: 600px){.nm-mail .col{width:100% !important}}\
             .nm-mail p{color:green}"
        );
        assert_eq!(blocked, 0);
    }

    #[test]
    fn comments_and_html_markers_are_skipped() {
        let (css, _) = sheet("<!-- p{color:red} /* q{color:blue} */ s{color:/*x*/green} -->");
        assert_eq!(css, ".nm-mail p{color:red}.nm-mail s{color:green}");
        // An unterminated comment ends the sheet.
        assert_eq!(
            sheet("p{color:red} /* q{color:blue}").0,
            ".nm-mail p{color:red}"
        );
    }

    #[test]
    fn broken_input_is_dropped_not_copied() {
        assert_eq!(sheet("p{color:red").0, "");
        assert_eq!(sheet("p{color:red} q{").0, ".nm-mail p{color:red}");
        assert_eq!(sheet("}}} p{color:red}").0, ".nm-mail p{color:red}");
        assert_eq!(sheet("p{color:\"red}").0, "");
        assert_eq!(sheet("p{a{color:red}}").0, "");
        assert_eq!(sheet("").0, "");
    }

    #[test]
    fn strings_hide_braces_and_semicolons() {
        // The `;` and `}` in the string end neither the declaration nor the
        // block; the declaration itself is dropped for its brace.
        assert_eq!(
            sheet("p{font-family:\"A;B}\";color:red}").0,
            ".nm-mail p{color:red}"
        );
        assert_eq!(
            sheet("p{font-family:\"A;B\";color:red}").0,
            ".nm-mail p{font-family:\"A;B\";color:red}"
        );
    }

    #[test]
    fn a_newline_in_a_string_cannot_shift_declaration_boundaries() {
        // qa review of p4-18: a string ended by a newline, then collapsed.
        let (css, _) = sheet("p{font-family:'x\n';position:fixed;'y'z\n;color:red}");
        assert!(!css.contains("fixed"), "{css}");
        assert!(css.is_empty() || css == ".nm-mail p{color:red}", "{css}");
        for attr in [
            "font-family:'a\n(';position:fixed;inset:0",
            "font-family:'a\r(';z-index:2147483647",
            "font-family:\"a\u{c}(\";position:fixed",
        ] {
            let (kept, _) = sanitize_declarations(attr, false);
            let kept = kept.unwrap_or_default();
            assert!(
                !kept.contains("fixed") && !kept.contains("2147483647"),
                "{attr}: {kept}"
            );
        }
        // Values that span lines outside strings are still fine.
        assert_eq!(
            sheet("p{font-family:Georgia,\n serif}").0,
            ".nm-mail p{font-family:Georgia, serif}"
        );
    }

    #[test]
    fn mismatched_brackets_drop_the_rule() {
        let (css, _) = sheet("p:is(]{color:red} x) ~ *{color:blue}");
        assert!(!css.contains("color"), "{css}");
        assert_eq!(sheet("p{width:calc(1px]}").0, "");
        assert_eq!(
            sheet("p:not([x]){color:red}").0,
            ".nm-mail p:not([x]){color:red}"
        );
    }

    #[test]
    fn selector_lists_are_capped_and_deduplicated_quickly() {
        let list: Vec<String> = (0..20_000).map(|i| format!("p.c{i}")).collect();
        // Deduplication is by hash and stops at the cap, so this is linear.
        let (css, _) = sheet(&format!("{}{{color:red}}", list.join(",")));
        assert_eq!(css.matches(".nm-mail").count(), MAX_SELECTORS);
        assert_eq!(sheet("p,p,p{color:red}").0, ".nm-mail p{color:red}");
    }

    #[test]
    fn interactive_and_print_rules_never_fetch_even_with_images_allowed() {
        let (css, _) = sanitize_style_sheet(
            "a:hover{background:url(https://t.example.net/h.png);color:red}\
             a:focus-visible{background-image:url(https://t.example.net/f.png)}\
             b:active{list-style:url(https://t.example.net/a.png)}\
             @media print{p{background:url(https://t.example.net/p.png);color:blue}}\
             q{background:url(https://images.example.com/q.png)}",
            true,
        );
        assert_eq!(
            css,
            ".nm-mail a:hover{color:red}@media print{.nm-mail p{color:blue}}\
             .nm-mail q{background:url(https://images.example.com/q.png)}"
        );
    }

    #[test]
    fn https_images_are_kept_only_when_allowed() {
        let css = "p{background:#fff url(\"https://images.example.com/a.png\") no-repeat}\
                   q{background-image:url(http://images.example.com/b.png)}\
                   s{cursor:url(https://images.example.com/c.cur),auto}\
                   u{background:url(https://a.example.com/1.png),url(https://a.example.com/2.png)}";
        let (out, blocked) = sanitize_style_sheet(css, true);
        // Plain HTTP is upgraded to HTTPS (D52).
        assert_eq!(
            out,
            ".nm-mail p{background:#fff url(\"https://images.example.com/a.png\") no-repeat}\
             .nm-mail q{background-image:url(https://images.example.com/b.png)}"
        );
        assert_eq!(blocked, 2);
        let (out, blocked) = sanitize_style_sheet(css, false);
        assert_eq!(out, "");
        assert_eq!(blocked, 4);
    }

    #[test]
    fn huge_input_is_cut() {
        let css = "p{color:red}".repeat(MAX_RULES + 10);
        let (out, _) = sheet(&css);
        assert_eq!(out.matches("color:red").count(), MAX_RULES);
        let big = format!("p{{color:red}}{}", "x".repeat(MAX_INPUT * 2));
        assert_eq!(sheet(&big).0, ".nm-mail p{color:red}");
    }

    #[test]
    fn declarations_keep_the_good_ones() {
        assert_eq!(
            sanitize_declarations(
                "color: #0645ad; background: url(https://t.example.net/x); font-weight:bold",
                false
            ),
            (Some("color:#0645ad;font-weight:bold".to_owned()), 1)
        );
        assert_eq!(
            sanitize_declarations("background:url(https://t.example.net/x)", false),
            (None, 1)
        );
        assert_eq!(sanitize_declarations("position:fixed", false), (None, 0));
        assert_eq!(sanitize_declarations("", false), (None, 0));
    }
}
