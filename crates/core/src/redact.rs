//! Removes what must never reach a log or a problem report.
//!
//! Invariant 8 and the repository rules forbid credentials, addresses and
//! server host names in logs. Code that logs avoids them, but errors from
//! libraries and servers carry them anyway, so every line goes through a
//! [`Redactor`]. It works on text alone and needs no dependency.
//!
//! It removes: values that follow `password`, `token`, `secret`, `api key`
//! and similar names, and the rest of an `Authorization` line; `Bearer`
//! tokens, `XOAUTH2` payloads and words that look like a JWT or an `XOAUTH2`
//! string (card ux-62); URLs; email addresses; IPv4 addresses; host names (any dotted
//! name whose last part is letters, internationalized names included); and every string it was taught with
//! [`Redactor::learn`] (user names, domains), whatever its shape. Message
//! subjects and bodies have no recognizable shape: they must never be
//! passed to a log in the first place.
//!
//! Redaction errs on the side of removing too much (a file name such as
//! `settings.json` also reads as a host name). It is idempotent.

/// Shortest string worth learning; shorter ones would damage ordinary words.
const MIN_KNOWN: usize = 3;

/// Names after which the value is a secret.
const SECRET_NAMES: &[&str] = &[
    "password",
    "passwd",
    "passphrase",
    "secret",
    "token",
    "api_key",
    "api-key",
    "apikey",
    "api key",
    "credential",
    // Short names count only as whole words (`bypass:` is not one).
    "pass",
    "pwd",
];

/// Names that must not be the tail of a longer word.
const WHOLE_WORD_NAMES: &[&str] = &["pass", "pwd"];

#[derive(Debug, Default, Clone)]
pub struct Redactor {
    /// Lower-case strings to remove wherever they appear, longest first.
    known: Vec<String>,
}

impl Redactor {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Teaches the redactor a string that must not appear (a user name, the
    /// local part or domain of an address). Case is ignored. Strings of
    /// fewer than three characters are ignored.
    pub fn learn(&mut self, text: &str) {
        let text = text.trim().to_lowercase();
        if text.chars().count() < MIN_KNOWN || self.known.contains(&text) {
            return;
        }
        self.known.push(text);
        self.known.sort_by_key(|k| std::cmp::Reverse(k.len()));
    }

    /// Teaches the pieces of an email address: the whole address, its local
    /// part and its domain.
    pub fn learn_address(&mut self, address: &str) {
        self.learn(address);
        if let Some((local, domain)) = address.rsplit_once('@') {
            self.learn(local);
            self.learn(domain);
        }
    }

    /// Teaches the host name of a URL.
    pub fn learn_url(&mut self, url: &str) {
        let rest = url.split_once("://").map_or(url, |(_, r)| r);
        let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
        let authority = authority.rsplit('@').next().unwrap_or("");
        let host = authority.rsplit_once(':').map_or(authority, |(h, port)| {
            if port.chars().all(|c| c.is_ascii_digit()) {
                h
            } else {
                authority
            }
        });
        self.learn(host);
    }

    /// Returns `text` with everything described in the module documentation
    /// replaced by a marker such as `<email>`.
    #[must_use]
    pub fn redact(&self, text: &str) -> String {
        let text = secrets(text);
        // Addresses first: a long address is `<url>`, not a token.
        let text = urls(&text);
        let text = token_words(&text);
        let text = emails(&text);
        let text = ipv6(&text);
        // Host names first, so a learned domain cannot leave its other
        // labels behind (`mail.<redacted>`).
        let text = hosts(&text);
        self.known_strings(&text)
    }

    fn known_strings(&self, text: &str) -> String {
        let mut text = text.to_owned();
        for known in &self.known {
            // ASCII lower-casing keeps byte offsets, so positions found in
            // the copy are valid in the original. Non-ASCII letters match
            // only in the same case.
            let mut out = String::with_capacity(text.len());
            let lower = text.to_ascii_lowercase();
            let mut at = 0;
            while let Some(found) = lower[at..].find(known.as_str()) {
                let start = at + found;
                out.push_str(&text[at..start]);
                out.push_str("<redacted>");
                at = start + known.len();
            }
            out.push_str(&text[at..]);
            text = out;
        }
        text
    }
}

/// True for what a log line must not hold as it is: control characters
/// (line breaks among them), the Unicode line and paragraph separators, and
/// the bidirectional controls. The first two would let one message pose as
/// several lines; the last would let a line read differently from what it
/// holds. Shells replace each with a space before writing a line.
#[must_use]
pub fn is_line_break(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{2028}'
                | '\u{2029}'
                | '\u{061c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2066}'..='\u{2069}'
        )
}

fn is_value_end(c: char) -> bool {
    c.is_whitespace() || matches!(c, '"' | '\'' | '&' | ',' | ';' | ')' | '<' | '>')
}

/// Replaces the value after a secret name, `Bearer` tokens and the rest of
/// `Authorization` lines.
fn secrets(text: &str) -> String {
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let Some((start, end, whole_line)) = next_secret_name(&lower, at) else {
            break;
        };
        // After the name: optional quote or space, then `=` or `:`.
        let rest = &text[end..];
        let skipped = rest
            .find(|c: char| !matches!(c, '"' | '\'' | ' '))
            .unwrap_or(rest.len());
        let after = &rest[skipped..];
        let bearer = matches!(&lower[start..end], "bearer" | "xoauth2");
        let separated = after.starts_with(['=', ':']);
        if !(separated || bearer && skipped > 0) {
            // Not an assignment: keep the word and go on after it.
            out.push_str(&text[at..end]);
            at = end;
            continue;
        }
        let after_sep = &after[usize::from(separated)..];
        let gap = after_sep
            .find(|c: char| !matches!(c, '"' | '\'' | ' '))
            .unwrap_or(after_sep.len());
        let value_start = end + skipped + usize::from(separated) + gap;
        // A quoted value may hold spaces; it ends at the closing quote.
        let quote = text[..value_start]
            .chars()
            .last()
            .filter(|c| matches!(c, '"' | '\''));
        let value_len = if whole_line {
            text[value_start..]
                .find('\n')
                .unwrap_or(text.len() - value_start)
        } else {
            let stop = |c: char| quote.map_or_else(|| is_value_end(c), |q| c == q);
            text[value_start..]
                .find(stop)
                .unwrap_or(text.len() - value_start)
        };
        out.push_str(&text[at..value_start]);
        if value_len > 0 {
            out.push_str("<secret>");
        }
        at = value_start + value_len;
    }
    out.push_str(&text[at..]);
    out
}

/// Finds the next secret name at or after `from`: its start, its end, and
/// whether the value runs to the end of the line.
fn next_secret_name(lower: &str, from: usize) -> Option<(usize, usize, bool)> {
    let mut best: Option<(usize, usize, bool)> = None;
    let names = SECRET_NAMES.iter().map(|n| (*n, false)).chain([
        ("authorization", true),
        ("bearer", false),
        ("xoauth2", false),
    ]);
    for (name, whole_line) in names {
        let whole_word = WHOLE_WORD_NAMES.contains(&name);
        let mut search = from;
        while let Some(found) = lower[search..].find(name) {
            let start = search + found;
            let glued = whole_word
                && lower[..start]
                    .chars()
                    .next_back()
                    // `_` does not glue: `SMTP_PASS=` is a name.
                    .is_some_and(char::is_alphanumeric);
            if glued {
                search = start + name.len();
                continue;
            }
            if best.is_none_or(|(b, _, _)| start < b) {
                best = Some((start, start + name.len(), whole_line));
            }
            break;
        }
    }
    best
}

/// Prefixes of words that are tokens whatever precedes them (card ux-62,
/// D84): `eyJ` starts the base64url of a JSON object (a JWT, such as an ID
/// or access token), `dXNlcj` the base64 of `user=` (an `XOAUTH2` string),
/// `EwA`, `EwB` and `EwC` the opaque access tokens Microsoft issues for
/// personal accounts.
const TOKEN_PREFIXES: &[&str] = &["eyJ", "dXNlcj", "EwA", "EwB", "EwC"];

/// Words at least this long are tokens when they hold both letters and
/// digits, whatever they start with (refresh tokens have no fixed prefix),
/// unless they hold a `/`: those are paths, such as a CalDAV event's href or
/// a log file's, which Microsoft's base64url tokens never contain.
const LONG_WORD: usize = 40;

/// Replaces words that start with one of [`TOKEN_PREFIXES`] and are long
/// enough to be a token, and any long word of letters and digits.
fn token_words(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while !rest.is_empty() {
        let skip = rest.find(|c| !is_token_boundary(c)).unwrap_or(rest.len());
        out.push_str(&rest[..skip]);
        rest = &rest[skip..];
        let len = rest.find(is_token_boundary).unwrap_or(rest.len());
        let word = &rest[..len];
        let prefixed = len >= 16 && TOKEN_PREFIXES.iter().any(|p| word.starts_with(p));
        let long = len >= LONG_WORD
            && !word.contains('/')
            && word.bytes().any(|b| b.is_ascii_digit())
            && word.bytes().any(|b| b.is_ascii_alphabetic());
        out.push_str(if prefixed || long { "<secret>" } else { word });
        rest = &rest[len..];
    }
    out
}

/// A character that cannot be part of a base64 or base64url token.
fn is_token_boundary(c: char) -> bool {
    !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '+' | '/' | '='))
}

fn urls(text: &str) -> String {
    const SCHEMES: &[&str] = &["https://", "http://", "wss://", "ws://"];
    let lower = text.to_ascii_lowercase();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < text.len() {
        let next = SCHEMES
            .iter()
            .filter_map(|s| lower[at..].find(s).map(|i| at + i))
            .min();
        let Some(start) = next else { break };
        out.push_str(&text[at..start]);
        out.push_str("<url>");
        let end = text[start..]
            .find(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '<' | '>' | ')'))
            .map_or(text.len(), |i| start + i);
        at = end;
    }
    out.push_str(&text[at..]);
    out
}

/// Byte index of the last `"` not escaped by a backslash.
fn last_unescaped_quote(s: &str) -> Option<usize> {
    s.char_indices()
        .rev()
        .find(|&(i, c)| c == '"' && !s[..i].ends_with('\\'))
        .map(|(i, _)| i)
}

fn is_local(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '_' | '%' | '+' | '-')
}

fn is_domain(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '-')
}

fn emails(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if chars[i] != '@' {
            out.push(chars[i]);
            i += 1;
            continue;
        }
        // A quoted local part (`"John Doe"@example.test`) may hold spaces and
        // other characters; it goes whole when a domain follows.
        let mut domain_end = i + 1;
        while domain_end < chars.len() && is_domain(chars[domain_end]) {
            domain_end += 1;
        }
        if domain_end > i + 1 && out.ends_with('"') {
            let body = &out[..out.len() - 1];
            if let Some(open) = last_unescaped_quote(body)
                && body[open..].chars().count() <= 66
                && !body[open..].contains('\n')
            {
                out.truncate(open);
                out.push_str("<email>");
                let mut end = domain_end;
                while end > i + 1 && chars[end - 1] == '.' {
                    end -= 1;
                }
                i = end;
                continue;
            }
        }
        // Take back the local part already copied.
        let mut local = 0;
        while local < out.chars().count() {
            let last = out.chars().rev().nth(local);
            if last.is_some_and(is_local) {
                local += 1;
            } else {
                break;
            }
        }
        let mut end = i + 1;
        while end < chars.len() && is_domain(chars[end]) {
            end += 1;
        }
        let has_domain = end > i + 1;
        if local == 0 && !has_domain {
            out.push('@');
            i += 1;
            continue;
        }
        for _ in 0..local {
            out.pop();
        }
        out.push_str("<email>");
        // A trailing dot is punctuation, not part of the address.
        while end > i + 1 && chars[end - 1] == '.' {
            end -= 1;
        }
        i = end;
    }
    out
}

/// Replaces IPv6 literals (`fe80::1`, `2001:db8::7`, `::ffff:10.0.0.1`).
/// Only shapes that cannot be a clock time or a counter qualify: a `::` or
/// the full eight groups.
fn ipv6(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut run = String::new();
    let mut before: Option<char> = None;
    for c in text.chars() {
        if c.is_ascii_hexdigit() || c == ':' || c == '.' && !run.is_empty() {
            run.push(c);
            continue;
        }
        flush_ipv6(&mut out, &mut run, before, Some(c));
        out.push(c);
        before = Some(c);
    }
    flush_ipv6(&mut out, &mut run, before, None);
    out
}

fn flush_ipv6(out: &mut String, run: &mut String, before: Option<char>, after: Option<char>) {
    if run.is_empty() {
        return;
    }
    let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
    let trimmed = run.trim_end_matches('.');
    if !word(before) && !word(after) && is_ipv6(trimmed) {
        out.push_str("<ip>");
        out.push_str(&run[trimmed.len()..]);
    } else {
        out.push_str(run);
    }
    run.clear();
}

fn is_ipv6(s: &str) -> bool {
    let colons = s.matches(':').count();
    // Eight groups in full; an IPv4 tail stands for two of them.
    let v4_tail = s.rsplit(':').next().is_some_and(is_ipv4);
    let full = colons >= 7 || colons == 6 && v4_tail;
    if colons < 2 || !(s.contains("::") || full) || s.matches("::").count() > 1 {
        return false;
    }
    if s.contains(":::") || !s.chars().any(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    let groups: Vec<&str> = s.split(':').collect();
    let last = groups.len() - 1;
    groups.iter().enumerate().all(|(n, g)| {
        g.chars().all(|c| c.is_ascii_hexdigit()) && g.len() <= 4 || n == last && is_ipv4(g)
    })
}

fn is_ipv4(s: &str) -> bool {
    let parts: Vec<&str> = s.split('.').collect();
    parts.len() == 4
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 3 && p.chars().all(|c| c.is_ascii_digit()))
}

/// A character of a host name, internationalized ones included: a name cut
/// at its first non-ASCII letter would leave labels behind and no longer
/// match a learned server.
fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '.' | '-' | '_')
}

/// Replaces IPv4 addresses and host names.
fn hosts(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut token = String::new();
    for c in text.chars() {
        if is_name_char(c) {
            token.push(c);
        } else {
            flush_token(&mut out, &mut token);
            out.push(c);
        }
    }
    flush_token(&mut out, &mut token);
    out
}

fn flush_token(out: &mut String, token: &mut String) {
    if token.is_empty() {
        return;
    }
    let core_start = token.find(char::is_alphanumeric).unwrap_or(0);
    let core_end = token
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphanumeric())
        .map_or(0, |(i, c)| i + c.len_utf8());
    if core_start >= core_end {
        out.push_str(token);
        token.clear();
        return;
    }
    let core = &token[core_start..core_end];
    let labels: Vec<&str> = core.split('.').collect();
    let marker = if labels.len() >= 2 && labels.iter().all(|l| !l.is_empty()) {
        if labels.len() == 4 && labels.iter().all(|l| l.chars().all(|c| c.is_ascii_digit())) {
            Some("<ip>")
        } else {
            let last = labels[labels.len() - 1];
            // A punycode TLD (`xn--p1ai`) holds digits and hyphens.
            let punycode = last.len() > 4 && last.as_bytes()[..4].eq_ignore_ascii_case(b"xn--");
            (punycode || last.chars().count() >= 2 && last.chars().all(char::is_alphabetic))
                .then_some("<host>")
        }
    } else {
        None
    };
    match marker {
        Some(marker) => {
            out.push_str(&token[..core_start]);
            out.push_str(marker);
            out.push_str(&token[core_end..]);
        }
        None => out.push_str(token),
    }
    token.clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r() -> Redactor {
        let mut r = Redactor::new();
        r.learn_address("alice@example.test");
        r.learn_url("https://mail.example.test:8443/.well-known/jmap");
        r
    }

    #[test]
    fn email_addresses_go() {
        let out = Redactor::new().redact("sent to bob.smith+x@sub.example.org, ok");
        assert_eq!(out, "sent to <email>, ok");
        assert_eq!(Redactor::new().redact("mail me@host."), "mail <email>.");
    }

    #[test]
    fn a_lone_at_sign_stays() {
        assert_eq!(Redactor::new().redact("a @ b"), "a @ b");
    }

    #[test]
    fn urls_go_with_paths_and_queries() {
        let out =
            Redactor::new().redact("GET https://mail.example.test/jmap/session?x=1 failed (503)");
        assert_eq!(out, "GET <url> failed (503)");
        assert!(!Redactor::new().redact("ws://h/x").contains("h/x"));
    }

    #[test]
    fn host_names_and_ips_go() {
        let out = Redactor::new().redact("dns error for mail.example.test: 10.0.12.7 refused");
        assert_eq!(out, "dns error for <host>: <ip> refused");
        assert_eq!(
            Redactor::new().redact("host mail.example.test."),
            "host <host>."
        );
    }

    #[test]
    fn host_names_with_letters_beyond_ascii_go_whole() {
        // sec-02: the name was cut at the first non-ASCII letter, which left
        // its first labels behind and kept a learned server from matching.
        assert_eq!(
            Redactor::new().redact("TLS failed for mail.c\u{f4}ng-ty.example now"),
            "TLS failed for <host> now"
        );
        let mut r = Redactor::new();
        r.learn_url("https://h\u{f2}m-th\u{1b0}.c\u{f4}ng-ty.example/jmap");
        let out = r.redact("refused by h\u{f2}m-th\u{1b0}.c\u{f4}ng-ty.example");
        assert!(!out.contains("c\u{f4}ng"), "{out}");
        assert!(!out.contains("h\u{f2}m"), "{out}");
        let text = "\u{0110}\u{e3} \u{111}\u{1ed3}ng b\u{1ed9} 12 th\u{1b0}, xong.";
        assert_eq!(Redactor::new().redact(text), text);
    }

    #[test]
    fn ipv6_literals_go_by_shape() {
        // sec-05 P1: only learned, bracketed ones went before.
        let r = Redactor::new();
        for (input, want) in [
            (
                "connect to [2001:db8::7]:993 failed",
                "connect to [<ip>]:993 failed",
            ),
            ("peer fe80::1 gone", "peer <ip> gone"),
            ("peer ::1.", "peer <ip>."),
            (
                "addr 2001:0db8:85a3:0000:0000:8a2e:0370:7334 down",
                "addr <ip> down",
            ),
            ("mapped ::ffff:10.0.12.7 refused", "mapped <ip> refused"),
        ] {
            assert_eq!(r.redact(input), want, "{input}");
        }
        // Times, ratios and Rust paths stay.
        let kept = "at 12:30:45.123 ratio 3:1 std::io::Error key a:b";
        assert_eq!(r.redact(kept), kept);
        assert_eq!(r.redact(&r.redact("peer fe80::1 gone")), "peer <ip> gone");
    }

    #[test]
    fn punycode_top_level_domains_go() {
        // sec-05 P2: `xn--p1ai` holds digits, so it was not "letters".
        let r = Redactor::new();
        assert_eq!(
            r.redact("TLS failed for mail.example.xn--p1ai now"),
            "TLS failed for <host> now"
        );
        assert_eq!(r.redact("host xn--80ak6aa92e.xn--p1ai."), "host <host>.");
        assert_eq!(r.redact("host MAIL.EXAMPLE.XN--P1AI"), "host <host>");
    }

    #[test]
    fn short_secret_names_count_as_whole_words() {
        // sec-05 P3.
        let r = Redactor::new();
        assert_eq!(
            r.redact("login pass: hunter2 ok"),
            "login pass: <secret> ok"
        );
        assert_eq!(
            r.redact("url?user=a&pwd=hunter2&x=1"),
            "url?user=a&pwd=<secret>&x=1"
        );
        assert_eq!(r.redact("PWD = 'two words'"), "PWD = '<secret>'");
        // Words that only end in the name, or have no value, stay.
        for kept in [
            "bypass: on",
            "tests passed: 5",
            "pass the salt",
            "compwd=1",
            "pass",
        ] {
            assert_eq!(r.redact(kept), kept);
        }
    }

    #[test]
    fn a_quoted_local_part_goes_whole() {
        // sec-05 P3: the name inside the quotes was kept.
        let r = Redactor::new();
        assert_eq!(
            r.redact("rejected \"John Doe\"@example.test by server"),
            "rejected <email> by server"
        );
        assert_eq!(r.redact("to \"a@b\"@example.test."), "to <email>.");
        // Quotes with no address after them stay.
        assert_eq!(r.redact("say \"hi\" @ home"), "say \"hi\" @ home");
    }

    #[test]
    fn qa_escaped_quotes_in_a_quoted_local_part_go_whole() {
        let r = Redactor::new();
        assert_eq!(r.redact(r#"to "a\"b c"@example.test."#), "to <email>.");
    }

    #[test]
    fn qa_env_style_secret_names_with_underscores_go() {
        let r = Redactor::new();
        assert_eq!(r.redact("SMTP_PASS=hunter2 x"), "SMTP_PASS=<secret> x");
        assert_eq!(r.redact("db_pwd: hunter2"), "db_pwd: <secret>");
        assert_eq!(r.redact("bypass: on"), "bypass: on");
    }

    #[test]
    fn qa_ipv6_with_six_groups_and_an_ipv4_tail_goes_whole() {
        let r = Redactor::new();
        assert_eq!(r.redact("a 1:2:3:4:5:6:1.2.3.4 b"), "a <ip> b");
    }

    #[test]
    fn ordinary_text_is_kept() {
        let text = "sync stored 12 messages in 1.5s (v0.1.3), e.g. full";
        assert_eq!(Redactor::new().redact(text), text);
    }

    #[test]
    fn values_after_secret_names_go() {
        let rd = Redactor::new();
        assert_eq!(rd.redact("password=hunter2 next"), "password=<secret> next");
        assert_eq!(
            rd.redact("Password: \"p w\" x"),
            "Password: \"<secret>\" w\" x".replace("\"<secret>\" w\"", "\"<secret>\"")
        );
        assert_eq!(rd.redact("token=abc&x=1"), "token=<secret>&x=1");
        assert_eq!(
            rd.redact("Authorization: Basic YWxpY2U6cHc=\nnext"),
            "Authorization: <secret>\nnext"
        );
        assert_eq!(rd.redact("sent Bearer abc.def"), "sent Bearer <secret>");
    }

    #[test]
    fn secret_words_without_a_value_stay() {
        let rd = Redactor::new();
        assert_eq!(
            rd.redact("the password was refused"),
            "the password was refused"
        );
        assert_eq!(rd.redact("token expired"), "token expired");
    }

    #[test]
    fn learned_strings_go_in_any_case() {
        let out = r().redact("user Alice failed; ALICE again; example.test");
        assert!(!out.to_lowercase().contains("alice"), "{out}");
        assert!(!out.contains("example"), "{out}");
    }

    #[test]
    fn learned_url_host_goes_even_in_odd_shapes() {
        let out = r().redact("tls handshake with mail.example.test:8443 failed");
        assert!(!out.contains("example"), "{out}");
    }

    #[test]
    fn short_strings_are_not_learned() {
        let mut rd = Redactor::new();
        rd.learn("al");
        assert_eq!(rd.redact("all fine, al"), "all fine, al");
    }

    #[test]
    fn oauth_tokens_are_dropped() {
        let rd = Redactor::new();
        assert_eq!(
            rd.redact("C: AUTH XOAUTH2 dXNlcj11QGV4YW1wbGUudGVzdAFhdXRoPUJlYXJlciB0AQE="),
            "C: AUTH XOAUTH2 <secret>"
        );
        assert_eq!(
            rd.redact("payload dXNlcj11QGV4YW1wbGUudGVzdAFhdXRoPUJlYXJlciB0AQE= sent"),
            "payload <secret> sent"
        );
        assert_eq!(
            rd.redact("id eyJhbGciOiJSUzI1NiJ9.eyJzdWIiOiJ4In0.c2ln, next"),
            "id <secret>, next"
        );
        assert_eq!(
            rd.redact("{\"x\":\"eyJ0eXAiOiJKV1QifQ\"}"),
            "{\"x\":\"<secret>\"}"
        );
        // Short words and words that merely contain the prefix stay.
        assert_eq!(
            rd.redact("eyJ is short; keyJson stays"),
            "eyJ is short; keyJson stays"
        );
        assert_eq!(
            rd.redact("keyJson eyJhbGciOiJSUzI1NiJ9.e30.c2ln"),
            "keyJson <secret>"
        );
    }

    #[test]
    fn opaque_and_long_tokens_are_dropped() {
        let rd = Redactor::new();
        assert_eq!(
            rd.redact("got EwBwA8l6BAAUO9chh8cJscQLmU+LSWpbnr0vmwwAAYhKPTz1 back"),
            "got <secret> back"
        );
        assert_eq!(
            rd.redact("refresh 0.AXoAbCdEf12345GhIjKlMnOpQrStUvWxYz0123456789-_ end"),
            "refresh <secret> end"
        );
        // Plain long words without digits and short ones stay.
        assert_eq!(
            rd.redact("internationalizationandlocalizationofthingsinwords x1"),
            "internationalizationandlocalizationofthingsinwords x1"
        );
    }

    #[test]
    fn long_paths_and_addresses_keep_their_shape() {
        // A CalDAV failure (card p5-15): the event's path stays readable and
        // the server address becomes `<url>`, not a token.
        let rd = r();
        assert_eq!(
            rd.redact(
                "account 3: dav calendars failed: Http { status: 404, href: \
                 \"/dav/calendars/user/0b3f9a7c-1e2d-4c5b-8a9f-123456789abc/\" }"
            ),
            "account 3: dav calendars failed: Http { status: 404, href: \
             \"/dav/calendars/user/0b3f9a7c-1e2d-4c5b-8a9f-123456789abc/\" }"
        );
        assert_eq!(
            rd.redact(
                "PROPFIND https://dav.example.test/remote.php/dav/calendars/u1/personal-2026/ 207"
            ),
            "PROPFIND <url> 207"
        );
        assert_eq!(
            rd.redact("log at /var/folders/xy/AbCdEf0123456789/T/nomailer-2026-12-03/logs/"),
            "log at /var/folders/xy/AbCdEf0123456789/T/nomailer-2026-12-03/logs/"
        );
    }

    #[test]
    fn line_breaks_and_bidi_controls_are_named() {
        for c in [
            '\n', '\r', '\u{85}', '\u{2028}', '\u{2029}', '\u{202e}', '\u{2066}', '\u{200f}',
        ] {
            assert!(is_line_break(c), "{c:?}");
        }
        for c in ['a', ' ', '\u{e9}', '\u{200d}'] {
            assert!(!is_line_break(c), "{c:?}");
        }
    }

    #[test]
    fn redaction_is_idempotent() {
        let rd = r();
        let once =
            rd.redact("alice@example.test at https://mail.example.test/x password=abc 10.1.1.1");
        assert_eq!(rd.redact(&once), once);
    }

    #[test]
    fn a_library_error_is_cleaned() {
        let error = "error sending request for url (https://mail.example.test/jmap/): \
                     client error (Connect): dns error: failed to lookup address \
                     information for mail.example.test: alice@example.test";
        let out = r().redact(error);
        for needle in ["example", "alice", "mail."] {
            assert!(!out.contains(needle), "{needle} in {out}");
        }
    }
}
