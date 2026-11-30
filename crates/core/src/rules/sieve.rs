//! A Sieve lexer and a generic parser (RFC 5228 sections 2 and 8), enough
//! to split a script into its top-level commands and to read the tests and
//! actions of a rule. Nothing here interprets the script; it only records
//! what is written and where.
//!
//! Hostile input is expected: the script comes from the server and may have
//! been written by any program. The lexer never panics, works on byte
//! offsets that are always on character boundaries, and the parser bounds
//! its nesting. Anything it cannot read is an error, and the caller then
//! treats the whole script as read-only.

/// Largest script the app reads; a bigger one is shown read-only.
pub const MAX_SCRIPT: usize = 1 << 20;
/// Deepest nesting of blocks, test lists and tests.
const MAX_DEPTH: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Tok {
    /// An identifier, in lower case (Sieve identifiers are case-insensitive).
    Ident(String),
    /// A tag such as `:contains`, in lower case, with its colon.
    Tag(String),
    Number(String),
    /// A quoted string, unescaped.
    Str(String),
    /// A multi-line string (`text:`), dot-unstuffed.
    Multi(String),
    LBracket,
    RBracket,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Comma,
    Semi,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Token {
    pub tok: Tok,
    /// Byte range in the script.
    pub start: usize,
    pub end: usize,
}

/// Why a script cannot be read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxError {
    TooLarge,
    Unterminated,
    Unexpected,
    TooDeep,
}

fn is_ident_start(c: u8) -> bool {
    c.is_ascii_alphabetic() || c == b'_'
}

fn is_ident(c: u8) -> bool {
    c.is_ascii_alphanumeric() || c == b'_'
}

/// The end of the line that starts at or after `from`: the offset of its
/// `\n`, or the end of the text.
fn line_end(text: &str, from: usize) -> usize {
    text.get(from..)
        .and_then(|rest| rest.find('\n'))
        .map_or(text.len(), |i| from + i)
}

/// Splits a script into tokens, skipping white space and comments.
///
/// # Errors
///
/// Fails on a script over [`MAX_SCRIPT`], an unterminated string or
/// comment, or a character Sieve does not allow outside strings.
pub fn lex(text: &str) -> Result<Vec<Token>, SyntaxError> {
    if text.len() > MAX_SCRIPT {
        return Err(SyntaxError::TooLarge);
    }
    let b = text.as_bytes();
    let mut out = Vec::new();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        let start = i;
        let single = match c {
            b' ' | b'\t' | b'\r' | b'\n' => {
                i += 1;
                continue;
            }
            b'#' => {
                i = line_end(text, i);
                continue;
            }
            b'/' if b.get(i + 1) == Some(&b'*') => {
                let close = text
                    .get(i + 2..)
                    .and_then(|r| r.find("*/"))
                    .ok_or(SyntaxError::Unterminated)?;
                i = i + 2 + close + 2;
                continue;
            }
            b'[' => Some(Tok::LBracket),
            b']' => Some(Tok::RBracket),
            b'(' => Some(Tok::LParen),
            b')' => Some(Tok::RParen),
            b'{' => Some(Tok::LBrace),
            b'}' => Some(Tok::RBrace),
            b',' => Some(Tok::Comma),
            b';' => Some(Tok::Semi),
            _ => None,
        };
        if let Some(tok) = single {
            i += 1;
            out.push(Token { tok, start, end: i });
            continue;
        }
        if c == b'"' {
            let (value, end) = quoted(text, i)?;
            i = end;
            out.push(Token {
                tok: Tok::Str(value),
                start,
                end,
            });
        } else if c == b':' && b.get(i + 1).is_some_and(|&n| is_ident_start(n)) {
            i += 1;
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            out.push(Token {
                tok: Tok::Tag(text[start..i].to_ascii_lowercase()),
                start,
                end: i,
            });
        } else if c.is_ascii_digit() {
            while i < b.len() && b[i].is_ascii_digit() {
                i += 1;
            }
            if i < b.len() && matches!(b[i], b'K' | b'M' | b'G' | b'k' | b'm' | b'g') {
                i += 1;
            }
            out.push(Token {
                tok: Tok::Number(text[start..i].to_owned()),
                start,
                end: i,
            });
        } else if is_ident_start(c) {
            while i < b.len() && is_ident(b[i]) {
                i += 1;
            }
            let word = text[start..i].to_ascii_lowercase();
            if word == "text" && b.get(i) == Some(&b':') {
                let (value, end) = multi_line(text, i + 1)?;
                i = end;
                out.push(Token {
                    tok: Tok::Multi(value),
                    start,
                    end,
                });
            } else {
                out.push(Token {
                    tok: Tok::Ident(word),
                    start,
                    end: i,
                });
            }
        } else {
            return Err(SyntaxError::Unexpected);
        }
    }
    Ok(out)
}

/// A quoted string starting at `at` (the opening quote): its value and the
/// offset after the closing quote. A backslash keeps the character after it
/// (RFC 5228 section 2.4.2).
fn quoted(text: &str, at: usize) -> Result<(String, usize), SyntaxError> {
    let mut value = String::new();
    let mut chars = text
        .get(at + 1..)
        .ok_or(SyntaxError::Unterminated)?
        .char_indices();
    while let Some((k, c)) = chars.next() {
        match c {
            '"' => return Ok((value, at + 1 + k + 1)),
            '\\' => match chars.next() {
                Some((_, n)) => value.push(n),
                None => return Err(SyntaxError::Unterminated),
            },
            _ => value.push(c),
        }
    }
    Err(SyntaxError::Unterminated)
}

/// A multi-line string whose `text:` ends just before `at`: optional white
/// space and a hash comment, a line break, then lines up to a line holding
/// only a dot. Returns the value and the offset after the dot's line break.
fn multi_line(text: &str, at: usize) -> Result<(String, usize), SyntaxError> {
    let b = text.as_bytes();
    let mut i = at;
    while i < b.len() && (b[i] == b' ' || b[i] == b'\t') {
        i += 1;
    }
    if b.get(i) == Some(&b'#') {
        i = line_end(text, i);
    }
    if b.get(i) == Some(&b'\r') {
        i += 1;
    }
    if b.get(i) != Some(&b'\n') {
        return Err(SyntaxError::Unexpected);
    }
    i += 1;
    let mut value = String::new();
    loop {
        if i >= b.len() {
            return Err(SyntaxError::Unterminated);
        }
        let end = line_end(text, i);
        let line = text[i..end].strip_suffix('\r').unwrap_or(&text[i..end]);
        if line == "." {
            return Ok((value, if end < b.len() { end + 1 } else { end }));
        }
        value.push_str(line.strip_prefix('.').unwrap_or(line));
        value.push('\n');
        if end >= b.len() {
            return Err(SyntaxError::Unterminated);
        }
        i = end + 1;
    }
}

/// A positional or tagged argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    Tag(String),
    Number(String),
    Str(String),
    /// A multi-line string; it cannot be written on one line.
    Multi(String),
    List(Vec<String>),
}

impl Arg {
    /// The strings of a string or a string list.
    #[must_use]
    pub fn strings(&self) -> Option<Vec<&str>> {
        match self {
            Self::Str(s) | Self::Multi(s) => Some(vec![s.as_str()]),
            Self::List(l) => Some(l.iter().map(String::as_str).collect()),
            _ => None,
        }
    }
}

/// A test with its arguments and nested tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Test {
    pub name: String,
    pub args: Vec<Arg>,
    pub tests: Vec<Test>,
    /// Token range of the whole test.
    pub first: usize,
    pub last: usize,
}

/// A command: an action, or a control command with its test and block.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command {
    pub name: String,
    pub args: Vec<Arg>,
    pub test: Option<Test>,
    /// Tests of a test list (only `allof`/`anyof` take one, as tests).
    pub block: Option<Vec<Command>>,
    /// `elsif` and `else` that follow an `if`.
    pub branches: Vec<Command>,
    /// Token index of the name and of the last token (`;` or `}`).
    pub first: usize,
    pub last: usize,
    /// Token index of the `{` opening the block, if any.
    pub open: Option<usize>,
}

struct Parser<'a> {
    toks: &'a [Token],
    pos: usize,
    depth: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<&Tok> {
        self.toks.get(self.pos).map(|t| &t.tok)
    }

    fn bump(&mut self) -> Result<&Tok, SyntaxError> {
        let t = self.toks.get(self.pos).ok_or(SyntaxError::Unterminated)?;
        self.pos += 1;
        Ok(&t.tok)
    }

    fn enter(&mut self) -> Result<(), SyntaxError> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(SyntaxError::TooDeep);
        }
        Ok(())
    }

    fn args(&mut self) -> Result<Vec<Arg>, SyntaxError> {
        let mut args = Vec::new();
        loop {
            let arg = match self.peek() {
                Some(Tok::Tag(t)) => Arg::Tag(t.clone()),
                Some(Tok::Number(n)) => Arg::Number(n.clone()),
                Some(Tok::Str(s)) => Arg::Str(s.clone()),
                Some(Tok::Multi(s)) => Arg::Multi(s.clone()),
                Some(Tok::LBracket) => {
                    self.pos += 1;
                    let mut list = Vec::new();
                    loop {
                        match self.bump()? {
                            Tok::Str(s) | Tok::Multi(s) => list.push(s.clone()),
                            _ => return Err(SyntaxError::Unexpected),
                        }
                        match self.bump()? {
                            Tok::Comma => {}
                            Tok::RBracket => break,
                            _ => return Err(SyntaxError::Unexpected),
                        }
                    }
                    args.push(Arg::List(list));
                    continue;
                }
                _ => return Ok(args),
            };
            self.pos += 1;
            args.push(arg);
        }
    }

    fn test(&mut self) -> Result<Test, SyntaxError> {
        self.enter()?;
        let first = self.pos;
        let Tok::Ident(name) = self.bump()?.clone() else {
            return Err(SyntaxError::Unexpected);
        };
        let args = self.args()?;
        let mut tests = Vec::new();
        match self.peek() {
            Some(Tok::LParen) => {
                self.pos += 1;
                loop {
                    tests.push(self.test()?);
                    match self.bump()? {
                        Tok::Comma => {}
                        Tok::RParen => break,
                        _ => return Err(SyntaxError::Unexpected),
                    }
                }
            }
            Some(Tok::Ident(_)) => tests.push(self.test()?),
            _ => {}
        }
        self.depth -= 1;
        Ok(Test {
            name,
            args,
            tests,
            first,
            last: self.pos - 1,
        })
    }

    fn command(&mut self) -> Result<Command, SyntaxError> {
        self.enter()?;
        let first = self.pos;
        let Tok::Ident(name) = self.bump()?.clone() else {
            return Err(SyntaxError::Unexpected);
        };
        let args = self.args()?;
        let test = match self.peek() {
            Some(Tok::Ident(_)) => Some(self.test()?),
            Some(Tok::LParen) => {
                // A bare test list after a command name is not Sieve.
                return Err(SyntaxError::Unexpected);
            }
            _ => None,
        };
        let mut open = None;
        let block = match self.bump()? {
            Tok::Semi => None,
            Tok::LBrace => {
                open = Some(self.pos - 1);
                let mut inner = Vec::new();
                while self.peek() != Some(&Tok::RBrace) {
                    if self.peek().is_none() {
                        return Err(SyntaxError::Unterminated);
                    }
                    inner.push(self.command()?);
                }
                self.pos += 1;
                Some(inner)
            }
            _ => return Err(SyntaxError::Unexpected),
        };
        let mut command = Command {
            name,
            args,
            test,
            block,
            branches: Vec::new(),
            first,
            last: self.pos - 1,
            open,
        };
        if (command.name == "if" || command.name == "elsif")
            && let Some(Tok::Ident(next)) = self.peek()
            && (next == "elsif" || next == "else")
        {
            let mut branch = self.command()?;
            command.branches.push(Command {
                branches: Vec::new(),
                ..branch.clone()
            });
            command.branches.append(&mut branch.branches);
            command.last = self.pos - 1;
        }
        self.depth -= 1;
        Ok(command)
    }
}

/// Parses the top-level commands of a lexed script.
///
/// # Errors
///
/// Fails when the tokens are not a sequence of Sieve commands, or nest
/// deeper than the parser allows.
pub fn commands(toks: &[Token]) -> Result<Vec<Command>, SyntaxError> {
    let mut p = Parser {
        toks,
        pos: 0,
        depth: 0,
    };
    let mut out = Vec::new();
    while p.pos < toks.len() {
        out.push(p.command()?);
    }
    Ok(out)
}

/// Parses a test written alone, as in the comment of a disabled rule.
///
/// # Errors
///
/// Fails unless the tokens are exactly one test.
pub fn single_test(toks: &[Token]) -> Result<Test, SyntaxError> {
    let mut p = Parser {
        toks,
        pos: 0,
        depth: 0,
    };
    let test = p.test()?;
    if p.pos == toks.len() {
        Ok(test)
    } else {
        Err(SyntaxError::Unexpected)
    }
}

/// A Sieve quoted string for `text`, escaping only `\` and `"` (what
/// Roundcube's `escape_string` does for a string without line breaks).
#[must_use]
pub fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        if c == '\\' || c == '"' {
            out.push('\\');
        }
        out.push(c);
    }
    out.push('"');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(text: &str) -> Vec<Tok> {
        lex(text).unwrap().into_iter().map(|t| t.tok).collect()
    }

    #[test]
    fn tokens_and_spans() {
        let text = "if header :contains \"Subject\" [\"a\\\"b\",\"c\"] { stop; } # x\r\n";
        let toks = lex(text).unwrap();
        assert_eq!(toks[0].tok, Tok::Ident("if".into()));
        assert_eq!(&text[toks[3].start..toks[3].end], "\"Subject\"");
        assert_eq!(toks[5].tok, Tok::Str("a\"b".into()));
        assert_eq!(toks.last().unwrap().tok, Tok::RBrace);
    }

    #[test]
    fn comments_numbers_and_multiline() {
        assert_eq!(
            kinds("/* a */ size :over 100K; # c"),
            vec![
                Tok::Ident("size".into()),
                Tok::Tag(":over".into()),
                Tok::Number("100K".into()),
                Tok::Semi
            ]
        );
        assert_eq!(
            kinds("vacation text: # c\r\nline\r\n..dot\r\n.\r\n;"),
            vec![
                Tok::Ident("vacation".into()),
                Tok::Multi("line\n.dot\n".into()),
                Tok::Semi
            ]
        );
    }

    #[test]
    fn broken_input_is_an_error_not_a_panic() {
        for bad in [
            "\"open",
            "/* open",
            "text:\r\nno end",
            "text: x",
            "\u{e9}",
            "if \"a\\",
            "@",
            "\"\\",
        ] {
            assert!(lex(bad).is_err(), "{bad:?}");
        }
        assert_eq!(lex(&"#".repeat(MAX_SCRIPT + 1)), Err(SyntaxError::TooLarge));
    }

    #[test]
    fn commands_with_branches() {
        let toks =
            lex("require \"x\"; if true { stop; } elsif false { keep; } else { discard; } keep;")
                .unwrap();
        let cmds = commands(&toks).unwrap();
        assert_eq!(cmds.len(), 3);
        assert_eq!(cmds[1].branches.len(), 2);
        assert_eq!(cmds[1].branches[1].name, "else");
        assert_eq!(toks[cmds[1].last].tok, Tok::RBrace);
    }

    #[test]
    fn nesting_is_bounded() {
        let deep = format!("{}{}", "if true {".repeat(200), "}".repeat(200));
        assert_eq!(commands(&lex(&deep).unwrap()), Err(SyntaxError::TooDeep));
        let tests = format!("if {}true{} {{}}", "not ".repeat(200), "");
        assert_eq!(commands(&lex(&tests).unwrap()), Err(SyntaxError::TooDeep));
    }

    #[test]
    fn malformed_commands_are_errors() {
        for bad in [
            "if true",
            "stop",
            "{ }",
            "if true { stop;",
            "fileinto [\"a\" \"b\"];",
            "x (y);",
            "]",
        ] {
            let toks = lex(bad).unwrap();
            assert!(commands(&toks).is_err(), "{bad:?}");
        }
    }
}
