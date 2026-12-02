//! A small ManageSieve client (RFC 5804): `STARTTLS`, `AUTHENTICATE PLAIN`,
//! `LISTSCRIPTS`, `GETSCRIPT`, `PUTSCRIPT`, `SETACTIVE`, `DELETESCRIPT` and
//! `LOGOUT`, for the rules of an IMAP account (card p5-08, D71).
//!
//! See "Rules on IMAP accounts: ManageSieve" under "P2: rules as Sieve" in
//! the architecture document. The protocol details were checked against the
//! text of RFC 5804 on 2026-11-30. Credentials are sent only after `STARTTLS`
//! has succeeded and the capabilities have been read again over TLS. Nothing
//! here logs, and errors never carry server text, which can echo script
//! content or the user name.

use std::time::Duration;

use nomailer_core::backend::mail::MailError;
use nomailer_core::mime::base64;
use tokio::io::{
    AsyncBufRead, AsyncBufReadExt, AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufReader,
};

use crate::{Endpoint, Security, StreamConnector};

/// The port a ManageSieve server listens on (RFC 5804 section 1.8).
pub const PORT: u16 = 4190;

/// Longest wait for a complete response.
const REPLY_TIMEOUT: Duration = Duration::from_secs(60);

/// Longest line accepted outside literals, with its line break. A quoted
/// string holds at most 1024 octets (RFC 5804 section 4, `quoted`).
const MAX_LINE: usize = 8 * 1024;

/// Largest literal accepted from the server: a script or a message. Larger
/// than any script the rules dialog writes, and refused rather than filling
/// memory.
const MAX_LITERAL: usize = 4 * 1024 * 1024;

/// Most lines in one response.
const MAX_LINES: usize = 10_000;

/// Most bytes, lines and literals together, in one response to a command:
/// a hostile server cannot fill memory with many literals on one line.
const RESPONSE_BUDGET: usize = 8 * 1024 * 1024;

/// Most bytes in the greeting and the answers around `STARTTLS` and the
/// sign-in, which hold capabilities only; the greeting arrives before TLS,
/// where anyone on the path can write to it.
const SMALL_BUDGET: usize = 64 * 1024;

/// Longest quoted string sent; longer values go as a literal (RFC 5804
/// section 4, `quoted`).
const MAX_QUOTED: usize = 1024;

/// One item of a response line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Token {
    Atom(String),
    /// A quoted string or a literal, as octets.
    Str(Vec<u8>),
    Open,
    Close,
}

/// How a command ended (RFC 5804 section 1.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Status {
    Ok,
    No,
    Bye,
}

/// The data lines of a response and its completion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Response {
    pub lines: Vec<Vec<Token>>,
    pub status: Status,
    /// The response code in upper case, with its hierarchy (`QUOTA/MAXSIZE`),
    /// without arguments. The human-readable text is not kept.
    pub code: Option<String>,
}

impl Response {
    /// Whether the response code is `name` or one of its more detailed
    /// variants (RFC 5804 section 1.3: `QUOTA/MAXSCRIPTS` counts as `QUOTA`).
    fn has_code(&self, name: &str) -> bool {
        self.code.as_deref().is_some_and(|c| {
            c == name
                || c.strip_prefix(name)
                    .is_some_and(|rest| rest.starts_with('/'))
        })
    }
}

fn protocol(what: &str) -> MailError {
    MailError::Protocol(format!("unreadable ManageSieve response: {what}"))
}

fn network(e: &std::io::Error) -> MailError {
    MailError::Network(e.kind().to_string())
}

/// Splits one line (without its line break) into tokens. Returns the
/// length of a literal that follows the line, when the line ends with
/// `{n}` (or `{n+}`, which only a client should send; accepted anyway).
pub(crate) fn tokenize(line: &[u8]) -> Result<(Vec<Token>, Option<usize>), MailError> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < line.len() {
        match line[i] {
            b' ' => i += 1,
            b'(' => {
                tokens.push(Token::Open);
                i += 1;
            }
            b')' => {
                tokens.push(Token::Close);
                i += 1;
            }
            b'"' => {
                i += 1;
                let mut value = Vec::new();
                loop {
                    match line.get(i) {
                        None => return Err(protocol("unterminated string")),
                        Some(b'"') => {
                            i += 1;
                            break;
                        }
                        Some(b'\\') => {
                            let escaped = line.get(i + 1).ok_or_else(|| protocol("bad escape"))?;
                            value.push(*escaped);
                            i += 2;
                        }
                        Some(b) => {
                            value.push(*b);
                            i += 1;
                        }
                    }
                }
                tokens.push(Token::Str(value));
            }
            b'{' => {
                let close = line[i..]
                    .iter()
                    .position(|&b| b == b'}')
                    .map(|p| p + i)
                    .ok_or_else(|| protocol("unterminated literal length"))?;
                if close + 1 != line.len() {
                    return Err(protocol("literal length not at the end of the line"));
                }
                let digits = &line[i + 1..close];
                let digits = digits.strip_suffix(b"+").unwrap_or(digits);
                if digits.is_empty() || !digits.iter().all(u8::is_ascii_digit) {
                    return Err(protocol("bad literal length"));
                }
                let n: usize = std::str::from_utf8(digits)
                    .ok()
                    .and_then(|d| d.parse().ok())
                    .ok_or_else(|| protocol("bad literal length"))?;
                if n > MAX_LITERAL {
                    return Err(protocol("literal too large"));
                }
                return Ok((tokens, Some(n)));
            }
            _ => {
                let start = i;
                while i < line.len()
                    && !matches!(line[i], b' ' | b'(' | b')' | b'{' | b'"' | b'\\')
                    && !line[i].is_ascii_control()
                {
                    i += 1;
                }
                if i == start {
                    return Err(protocol("unexpected character"));
                }
                tokens.push(Token::Atom(
                    String::from_utf8_lossy(&line[start..i]).into_owned(),
                ));
            }
        }
    }
    Ok((tokens, None))
}

/// One raw line, at most [`MAX_LINE`] bytes, without its line break.
async fn read_raw_line<R: AsyncBufRead + Unpin>(r: &mut R) -> Result<Vec<u8>, MailError> {
    let mut line: Vec<u8> = Vec::new();
    loop {
        let available = r.fill_buf().await.map_err(|e| network(&e))?;
        if available.is_empty() {
            return Err(MailError::Network("connection closed".into()));
        }
        let (take, done) = match available.iter().position(|&b| b == b'\n') {
            Some(end) => (end + 1, true),
            None => (available.len(), false),
        };
        if line.len() + take > MAX_LINE {
            return Err(protocol("line too long"));
        }
        line.extend_from_slice(&available[..take]);
        r.consume(take);
        if done {
            line.pop();
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            return Ok(line);
        }
    }
}

/// One logical line: a line and every literal it announces, with the rest
/// of the line after each literal.
pub(crate) async fn read_tokens<R: AsyncBufRead + Unpin>(
    r: &mut R,
    budget: &mut usize,
) -> Result<Vec<Token>, MailError> {
    let mut tokens = Vec::new();
    loop {
        let raw = read_raw_line(r).await?;
        *budget = budget
            .checked_sub(raw.len())
            .ok_or_else(|| protocol("response too large"))?;
        let (mut found, literal) = tokenize(&raw)?;
        tokens.append(&mut found);
        let Some(n) = literal else {
            return Ok(tokens);
        };
        // Counted before the memory is taken.
        *budget = budget
            .checked_sub(n)
            .ok_or_else(|| protocol("response too large"))?;
        let mut value = vec![0; n];
        r.read_exact(&mut value).await.map_err(|e| network(&e))?;
        tokens.push(Token::Str(value));
    }
}

/// Reads data lines up to the completion (`OK`, `NO` or `BYE`), within
/// [`RESPONSE_BUDGET`].
#[cfg(test)]
pub(crate) async fn read_response<R: AsyncBufRead + Unpin>(
    r: &mut R,
) -> Result<Response, MailError> {
    read_response_within(r, RESPONSE_BUDGET).await
}

/// Reads data lines up to the completion, refusing a response of more than
/// `budget` bytes.
pub(crate) async fn read_response_within<R: AsyncBufRead + Unpin>(
    r: &mut R,
    mut budget: usize,
) -> Result<Response, MailError> {
    let mut lines = Vec::new();
    loop {
        let tokens = read_tokens(r, &mut budget).await?;
        let status = match tokens.first() {
            Some(Token::Atom(a)) if a.eq_ignore_ascii_case("OK") => Some(Status::Ok),
            Some(Token::Atom(a)) if a.eq_ignore_ascii_case("NO") => Some(Status::No),
            Some(Token::Atom(a)) if a.eq_ignore_ascii_case("BYE") => Some(Status::Bye),
            _ => None,
        };
        if let Some(status) = status {
            let code = match (tokens.get(1), tokens.get(2)) {
                (Some(Token::Open), Some(Token::Atom(code))) => Some(code.to_ascii_uppercase()),
                (Some(Token::Open), _) => return Err(protocol("bad response code")),
                _ => None,
            };
            return Ok(Response {
                lines,
                status,
                code,
            });
        }
        if lines.len() >= MAX_LINES {
            return Err(protocol("too many lines"));
        }
        lines.push(tokens);
    }
}

/// What a server offers, from its capability lines (RFC 5804 section 1.7).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Capabilities {
    /// SASL mechanisms, in upper case.
    pub sasl: Vec<String>,
    /// The Sieve extensions of the `SIEVE` capability, as listed.
    pub sieve: Vec<String>,
    pub starttls: bool,
}

impl Capabilities {
    pub(crate) fn of(lines: &[Vec<Token>]) -> Self {
        let mut caps = Self::default();
        for line in lines {
            let Some(Token::Str(name)) = line.first() else {
                continue;
            };
            let value = match line.get(1) {
                Some(Token::Str(v)) => String::from_utf8_lossy(v).into_owned(),
                _ => String::new(),
            };
            // Capability names are case-insensitive.
            match String::from_utf8_lossy(name).to_ascii_uppercase().as_str() {
                "SASL" => {
                    caps.sasl = value
                        .split_whitespace()
                        .map(str::to_ascii_uppercase)
                        .collect();
                }
                "SIEVE" => caps.sieve = value.split_whitespace().map(str::to_owned).collect(),
                "STARTTLS" => caps.starttls = true,
                _ => {}
            }
        }
        caps
    }
}

/// Which command a response answered, to pick the error for a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Greeting,
    StartTls,
    Auth,
    Read,
    Put,
    Write,
}

/// The error for a response that is not `OK`. Server text is never kept.
fn refused(step: Step, response: &Response) -> MailError {
    if response.has_code("TRYLATER") {
        return MailError::Network("the Sieve server is unavailable for now".into());
    }
    match (step, response.status) {
        (Step::Greeting, Status::Bye) => {
            MailError::Network("the Sieve server closed the connection".into())
        }
        (Step::Greeting, _) => MailError::Unsupported("a ManageSieve server that refuses sessions"),
        (Step::Auth, _) => MailError::Authentication,
        (Step::StartTls, _) => MailError::Unsupported("a ManageSieve server without STARTTLS"),
        (_, Status::Bye) => MailError::Network("the Sieve server closed the connection".into()),
        _ if response.has_code("NONEXISTENT") => MailError::NotFound,
        _ if response.has_code("ACTIVE") => MailError::Rejected("scriptIsActive".into()),
        _ if response.has_code("QUOTA") => MailError::Rejected("tooLarge".into()),
        // RFC 5804 section 2.6: a script that fails validation is refused
        // with NO.
        (Step::Put, _) => MailError::Rejected("invalidScript".into()),
        _ => MailError::Rejected("sieveRefused".into()),
    }
}

/// Appends `value` as a ManageSieve string: quoted when it is short and
/// holds no line break, otherwise as a client literal `{n+}`.
pub(crate) fn push_string(out: &mut Vec<u8>, value: &[u8]) {
    let quotable =
        value.len() <= MAX_QUOTED && !value.iter().any(|&b| matches!(b, 0 | b'\r' | b'\n'));
    if quotable {
        out.push(b'"');
        for &b in value {
            if b == b'"' || b == b'\\' {
                out.push(b'\\');
            }
            out.push(b);
        }
        out.push(b'"');
    } else {
        push_literal(out, value);
    }
}

/// Appends `value` as a non-synchronizing literal (RFC 5804 section 4,
/// `literal-c2s`).
fn push_literal(out: &mut Vec<u8>, value: &[u8]) {
    out.extend_from_slice(format!("{{{}+}}\r\n", value.len()).as_bytes());
    out.extend_from_slice(value);
}

/// A signed-in ManageSieve session over TLS.
pub struct Client<S> {
    io: BufReader<S>,
    capabilities: Capabilities,
}

impl<S> std::fmt::Debug for Client<S> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("managesieve::Client")
            .finish_non_exhaustive()
    }
}

async fn send<T: AsyncWrite + Unpin>(stream: &mut T, data: &[u8]) -> Result<(), MailError> {
    let write = async {
        stream.write_all(data).await?;
        stream.flush().await
    };
    tokio::time::timeout(REPLY_TIMEOUT, write)
        .await
        .map_err(|_| MailError::Network("timed out".into()))?
        .map_err(|e| network(&e))
}

async fn receive<R: AsyncBufRead + Unpin>(r: &mut R) -> Result<Response, MailError> {
    receive_within(r, RESPONSE_BUDGET).await
}

async fn receive_within<R: AsyncBufRead + Unpin>(
    r: &mut R,
    budget: usize,
) -> Result<Response, MailError> {
    tokio::time::timeout(REPLY_TIMEOUT, read_response_within(r, budget))
        .await
        .map_err(|_| MailError::Network("timed out".into()))?
}

/// Connects to the ManageSieve server of `host`, starts TLS and signs in.
///
/// `STARTTLS` is required: a server that does not offer it is left with
/// `LOGOUT` before anything else is sent, so the password never travels in
/// plain text. The capabilities read before TLS are discarded and read again
/// over TLS (RFC 5804 section 2.2).
///
/// # Errors
///
/// [`MailError::Network`] when the server cannot be reached,
/// [`MailError::Unsupported`] when it offers no `STARTTLS` or no `PLAIN`
/// sign-in, [`MailError::Authentication`] when it refuses the credentials.
pub async fn connect<C: StreamConnector>(
    connector: &C,
    host: &str,
    user: &str,
    password: &str,
) -> Result<Client<C::Stream>, MailError> {
    let endpoint = Endpoint {
        host: host.to_owned(),
        port: PORT,
        security: Security::StartTls,
    };
    // A firewall that drops packets to this port would otherwise hold the
    // caller for the shell's general connect timeout (card p2-36).
    let plain = crate::Beside(connector)
        .connect_plain(&endpoint)
        .await
        .map_err(|e| network(&e))?;
    let mut io = BufReader::new(plain);
    let greeting = receive_within(&mut io, SMALL_BUDGET).await?;
    if greeting.status != Status::Ok {
        return Err(refused(Step::Greeting, &greeting));
    }
    if !Capabilities::of(&greeting.lines).starttls {
        let _ = send(io.get_mut(), b"LOGOUT\r\n").await;
        return Err(refused(Step::StartTls, &greeting));
    }
    send(io.get_mut(), b"STARTTLS\r\n").await?;
    let started = receive_within(&mut io, SMALL_BUDGET).await?;
    if started.status != Status::Ok {
        return Err(refused(Step::StartTls, &started));
    }
    // Anything the server sent after its OK arrived before TLS and could
    // have been injected on the way; the session is not used.
    if !io.buffer().is_empty() {
        return Err(protocol("data after STARTTLS"));
    }
    let stream = connector
        .start_tls(io.into_inner(), host)
        .await
        .map_err(|e| network(&e))?;
    let mut io = BufReader::new(stream);
    let renewed = receive_within(&mut io, SMALL_BUDGET).await?;
    if renewed.status != Status::Ok {
        return Err(refused(Step::StartTls, &renewed));
    }
    let mut client = Client {
        io,
        capabilities: Capabilities::of(&renewed.lines),
    };
    if !client.capabilities.sasl.iter().any(|m| m == "PLAIN") {
        client.logout().await;
        return Err(MailError::Unsupported(
            "a ManageSieve server without password sign-in (PLAIN)",
        ));
    }
    let token = base64(format!("\0{user}\0{password}").as_bytes());
    let mut command = b"AUTHENTICATE \"PLAIN\" ".to_vec();
    push_string(&mut command, token.as_bytes());
    command.extend_from_slice(b"\r\n");
    client.run(&command, Step::Auth).await?;
    Ok(client)
}

/// A script as `LISTSCRIPTS` reports it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    pub name: String,
    pub active: bool,
}

impl<S: AsyncRead + AsyncWrite + Unpin> Client<S> {
    /// What the server offered after TLS.
    #[must_use]
    pub fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    async fn run(&mut self, command: &[u8], step: Step) -> Result<Response, MailError> {
        send(self.io.get_mut(), command).await?;
        let response = receive(&mut self.io).await?;
        if response.status == Status::Ok {
            Ok(response)
        } else {
            Err(refused(step, &response))
        }
    }

    fn named(verb: &str, name: &str) -> Vec<u8> {
        let mut command = format!("{verb} ").into_bytes();
        push_string(&mut command, name.as_bytes());
        command.extend_from_slice(b"\r\n");
        command
    }

    /// Every script of the account (RFC 5804 section 2.7).
    ///
    /// # Errors
    ///
    /// Fails when the server refuses or the connection fails.
    pub async fn list_scripts(&mut self) -> Result<Vec<Listed>, MailError> {
        let response = self.run(b"LISTSCRIPTS\r\n", Step::Read).await?;
        response
            .lines
            .iter()
            .map(|line| match line.as_slice() {
                [Token::Str(name)] => Ok(Listed {
                    name: String::from_utf8_lossy(name).into_owned(),
                    active: false,
                }),
                [Token::Str(name), Token::Atom(a)] if a.eq_ignore_ascii_case("ACTIVE") => {
                    Ok(Listed {
                        name: String::from_utf8_lossy(name).into_owned(),
                        active: true,
                    })
                }
                _ => Err(protocol("bad script list")),
            })
            .collect()
    }

    /// The text of a script (RFC 5804 section 2.9).
    ///
    /// # Errors
    ///
    /// [`MailError::NotFound`] when there is no such script.
    pub async fn get_script(&mut self, name: &str) -> Result<String, MailError> {
        let response = self
            .run(&Self::named("GETSCRIPT", name), Step::Read)
            .await?;
        match response.lines.first().map(Vec::as_slice) {
            Some([Token::Str(text)]) => Ok(String::from_utf8_lossy(text).into_owned()),
            _ => Err(protocol("no script text")),
        }
    }

    /// Stores a script, replacing one of the same name (RFC 5804 section
    /// 2.6). It does not change which script is active.
    ///
    /// # Errors
    ///
    /// `Rejected("invalidScript")` when the server finds the script invalid.
    pub async fn put_script(&mut self, name: &str, content: &str) -> Result<(), MailError> {
        let mut command = b"PUTSCRIPT ".to_vec();
        push_string(&mut command, name.as_bytes());
        command.push(b' ');
        push_literal(&mut command, content.as_bytes());
        command.extend_from_slice(b"\r\n");
        self.run(&command, Step::Put).await.map(|_| ())
    }

    /// Makes `name` the active script, deactivating the one that was;
    /// an empty name deactivates every script (RFC 5804 section 2.8).
    ///
    /// # Errors
    ///
    /// [`MailError::NotFound`] when there is no such script.
    pub async fn set_active(&mut self, name: &str) -> Result<(), MailError> {
        self.run(&Self::named("SETACTIVE", name), Step::Write)
            .await
            .map(|_| ())
    }

    /// Deletes an inactive script (RFC 5804 section 2.10).
    ///
    /// # Errors
    ///
    /// [`MailError::NotFound`] when there is no such script,
    /// `Rejected("scriptIsActive")` when it is active.
    pub async fn delete_script(&mut self, name: &str) -> Result<(), MailError> {
        self.run(&Self::named("DELETESCRIPT", name), Step::Write)
            .await
            .map(|_| ())
    }

    /// Ends the session; failures are ignored.
    pub async fn logout(&mut self) {
        if send(self.io.get_mut(), b"LOGOUT\r\n").await.is_ok() {
            let _ = receive(&mut self.io).await;
        }
    }
}

#[cfg(test)]
pub(crate) mod mock {
    //! A scripted ManageSieve server, driven by transcripts in `fixtures/`
    //! (`*.sieve`). One item per line:
    //!
    //! - `# ...` is a comment; blank lines are ignored.
    //! - `S: <line>` is what the server sends; `C: <line>` is what the
    //!   client must send next, byte for byte. `S:` or `C:` alone is an
    //!   empty line (the end of a line after a literal).
    //! - `L: <line>` is a line inside a literal, sent by whichever side sent
    //!   the line before; `{#}` (or `{#+}`) in that line is replaced by the
    //!   byte length of the `L:` lines that follow, line breaks included.
    //! - `T: tls` is where the client must start TLS: the test connector's
    //!   `start_tls` must come next, with nothing else read or written.
    //! - `S: <close>` closes the connection.
    //!
    //! Server lines before the first `C:` form the greeting. The mock
    //! panics when the client sends `AUTHENTICATE` before TLS.

    use std::collections::VecDeque;
    use std::io;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll};

    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    #[derive(Debug)]
    enum Step {
        Client(Vec<u8>),
        Server(Vec<u8>),
        Tls,
        Close,
    }

    #[derive(Debug, Default)]
    struct State {
        steps: VecDeque<Step>,
        outgoing: Vec<u8>,
        incoming: Vec<u8>,
        closed: bool,
        tls: bool,
        /// Every client block received, for inspection.
        received: Vec<Vec<u8>>,
    }

    #[derive(Debug, Clone)]
    pub struct SieveMock(Arc<Mutex<State>>);

    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Side {
        Client,
        Server,
    }

    impl SieveMock {
        pub fn from_transcript(transcript: &str) -> Self {
            let mut items: Vec<(Side, Vec<u8>)> = Vec::new();
            let mut steps = VecDeque::new();
            // The line holding a `{#}` placeholder and the literal's length.
            let mut owner: Option<(usize, usize)> = None;
            let patch = |items: &mut Vec<(Side, Vec<u8>)>, owner: &mut Option<(usize, usize)>| {
                if let Some((at, len)) = owner.take() {
                    let line = String::from_utf8(items[at].1.clone()).unwrap();
                    items[at].1 = line.replacen("{#", &format!("{{{len}"), 1).into_bytes();
                }
            };
            let flush = |items: &mut Vec<(Side, Vec<u8>)>, steps: &mut VecDeque<Step>| {
                let mut merged: Option<(Side, Vec<u8>)> = None;
                for (side, bytes) in items.drain(..) {
                    match &mut merged {
                        Some((s, b)) if *s == side => b.extend_from_slice(&bytes),
                        _ => {
                            if let Some((s, b)) = merged.take() {
                                steps.push_back(match s {
                                    Side::Client => Step::Client(b),
                                    Side::Server => Step::Server(b),
                                });
                            }
                            merged = Some((side, bytes));
                        }
                    }
                }
                if let Some((s, b)) = merged {
                    steps.push_back(match s {
                        Side::Client => Step::Client(b),
                        Side::Server => Step::Server(b),
                    });
                }
            };
            for line in transcript.lines() {
                if line.trim().is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some(l) = line.strip_prefix("L: ").or(line.strip_prefix("L:")) {
                    let (at, len) = owner.as_mut().expect("L: line without {#}");
                    let side = items[*at].0;
                    *len += l.len() + 2;
                    items.push((side, format!("{l}\r\n").into_bytes()));
                    continue;
                }
                patch(&mut items, &mut owner);
                if line == "T: tls" {
                    flush(&mut items, &mut steps);
                    steps.push_back(Step::Tls);
                    continue;
                }
                if line == "S: <close>" {
                    flush(&mut items, &mut steps);
                    steps.push_back(Step::Close);
                    continue;
                }
                let (side, text) = if let Some(c) = line.strip_prefix("C:") {
                    (Side::Client, c.strip_prefix(' ').unwrap_or(c))
                } else if let Some(s) = line.strip_prefix("S:") {
                    (Side::Server, s.strip_prefix(' ').unwrap_or(s))
                } else {
                    panic!("bad transcript line: {line}");
                };
                if text.contains("{#") {
                    owner = Some((items.len(), 0));
                }
                items.push((side, format!("{text}\r\n").into_bytes()));
            }
            patch(&mut items, &mut owner);
            flush(&mut items, &mut steps);
            let mock = Self(Arc::new(Mutex::new(State {
                steps,
                ..State::default()
            })));
            Self::advance(&mut mock.0.lock().unwrap());
            mock
        }

        /// Queues the server's lines up to the next client block or TLS.
        fn advance(state: &mut State) {
            while let Some(step) = state.steps.front() {
                match step {
                    Step::Server(bytes) => {
                        let bytes = bytes.clone();
                        state.outgoing.extend_from_slice(&bytes);
                        state.steps.pop_front();
                    }
                    Step::Close => {
                        state.closed = true;
                        state.steps.pop_front();
                    }
                    Step::Client(_) | Step::Tls => break,
                }
            }
        }

        /// Called by the test connector's `start_tls`.
        pub fn start_tls(&self) {
            let mut state = self.0.lock().unwrap();
            assert!(
                matches!(state.steps.front(), Some(Step::Tls)),
                "TLS started where the transcript does not expect it"
            );
            assert!(
                state.incoming.is_empty() && state.outgoing.is_empty(),
                "bytes left over at STARTTLS"
            );
            state.steps.pop_front();
            state.tls = true;
            Self::advance(&mut state);
        }

        /// The client blocks the transcript still expects.
        pub fn remaining(&self) -> usize {
            self.0
                .lock()
                .unwrap()
                .steps
                .iter()
                .filter(|s| matches!(s, Step::Client(_)))
                .count()
        }

        /// Every client block received.
        pub fn received(&self) -> Vec<Vec<u8>> {
            self.0.lock().unwrap().received.clone()
        }
    }

    impl AsyncRead for SieveMock {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let mut state = self.0.lock().unwrap();
            let n = state.outgoing.len().min(buf.remaining());
            if n == 0 && !state.closed {
                panic!("the client waits for a server line the transcript does not have");
            }
            buf.put_slice(&state.outgoing[..n]);
            state.outgoing.drain(..n);
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncWrite for SieveMock {
        fn poll_write(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            data: &[u8],
        ) -> Poll<io::Result<usize>> {
            let mut state = self.0.lock().unwrap();
            if state.closed {
                return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
            }
            state.incoming.extend_from_slice(data);
            loop {
                let Some(Step::Client(expected)) = state.steps.front() else {
                    panic!(
                        "unscripted client data: {:?}",
                        String::from_utf8_lossy(&state.incoming)
                    );
                };
                let expected = expected.clone();
                let n = expected.len().min(state.incoming.len());
                assert_eq!(
                    String::from_utf8_lossy(&state.incoming[..n]),
                    String::from_utf8_lossy(&expected[..n]),
                    "client sent unexpected data"
                );
                if state.incoming.len() < expected.len() {
                    break;
                }
                if expected.starts_with(b"AUTHENTICATE") {
                    assert!(state.tls, "AUTHENTICATE sent before TLS");
                }
                state.incoming.drain(..expected.len());
                state.steps.pop_front();
                state.received.push(expected);
                Self::advance(&mut state);
                if state.incoming.is_empty() {
                    break;
                }
            }
            Poll::Ready(Ok(data.len()))
        }

        fn poll_flush(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }

        fn poll_shutdown(self: Pin<&mut Self>, _cx: &mut Context<'_>) -> Poll<io::Result<()>> {
            Poll::Ready(Ok(()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::mock::SieveMock;
    use super::*;
    use crate::test_connector::TestConnector;

    const USER: &str = "user@example.test";
    const PASSWORD: &str = "test-password";

    fn scripted(transcript: &str) -> (TestConnector, SieveMock) {
        let mock = SieveMock::from_transcript(transcript);
        (
            TestConnector {
                imap: None,
                smtp: None,
                sieve: Some(mock.clone()),
            },
            mock,
        )
    }

    fn s(v: &str) -> Token {
        Token::Str(v.as_bytes().to_vec())
    }

    fn a(v: &str) -> Token {
        Token::Atom(v.into())
    }

    #[test]
    fn lines_split_into_atoms_strings_and_codes() {
        let (t, lit) = tokenize(br#"NO (QUOTA/MAXSIZE) "too \"big\" \\ here""#).unwrap();
        assert_eq!(lit, None);
        assert_eq!(
            t,
            vec![
                a("NO"),
                Token::Open,
                a("QUOTA/MAXSIZE"),
                Token::Close,
                s(r#"too "big" \ here"#)
            ]
        );
        let (t, lit) = tokenize(br#""SIEVE" "fileinto vacation""#).unwrap();
        assert_eq!(t, vec![s("SIEVE"), s("fileinto vacation")]);
        assert_eq!(lit, None);
        // A literal announced at the end of the line, server and client form.
        assert_eq!(tokenize(b"{13}").unwrap(), (vec![], Some(13)));
        assert_eq!(tokenize(b"NO {5+}").unwrap(), (vec![a("NO")], Some(5)));
        assert_eq!(tokenize(b"\"\"").unwrap(), (vec![s("")], None));
    }

    #[test]
    fn malformed_lines_are_refused() {
        for bad in [
            &b"\"open"[..],
            b"\"bad \\",
            b"{12} trailing",
            b"{}",
            b"{x}",
            b"{99999999999}",
            b"{5000000}",
            b"\\",
        ] {
            assert!(
                matches!(tokenize(bad), Err(MailError::Protocol(_))),
                "{:?}",
                String::from_utf8_lossy(bad)
            );
        }
    }

    #[tokio::test]
    async fn literals_are_read_by_length_and_the_line_continues() {
        // RFC 5804 section 2.7's example: a name with a quote, as a literal.
        let mut input: &[u8] =
            b"\"summer_script\"\r\n{13}\r\nclever\"script\r\n\"main_script\" ACTIVE\r\nOK\r\n";
        let r = read_response(&mut input).await.unwrap();
        assert_eq!(r.status, Status::Ok);
        assert_eq!(
            r.lines,
            vec![
                vec![s("summer_script")],
                vec![s("clever\"script")],
                vec![s("main_script"), a("ACTIVE")]
            ]
        );
        // A literal may hold line breaks and anything that looks like a
        // completion.
        let mut input: &[u8] = b"{12}\r\nOK\r\nNO \"x\"\r\n\r\nOK (WARNINGS) \"w\"\r\n";
        let r = read_response(&mut input).await.unwrap();
        assert_eq!(r.lines, vec![vec![s("OK\r\nNO \"x\"\r\n")]]);
        assert_eq!(r.code.as_deref(), Some("WARNINGS"));
        // A short literal or a closed connection is a network error.
        let mut input: &[u8] = b"{20}\r\nshort";
        assert!(matches!(
            read_response(&mut input).await,
            Err(MailError::Network(_))
        ));
        // A line with no end is refused once it exceeds the limit.
        let long = vec![b'a'; MAX_LINE + 10];
        let mut input: &[u8] = &long;
        assert!(matches!(
            read_response(&mut input).await,
            Err(MailError::Protocol(_))
        ));
    }

    #[tokio::test]
    async fn a_response_larger_than_its_budget_is_refused() {
        // Many literals on one line: refused once their sum passes the
        // budget, before the memory for the next one is taken.
        let mut line = Vec::new();
        for _ in 0..4 {
            line.extend_from_slice(b"{40}\r\n");
            line.extend_from_slice(&[b'x'; 40]);
        }
        line.extend_from_slice(b"\r\nOK\r\n");
        let mut short: &[u8] = &line;
        assert!(matches!(
            read_response_within(&mut short, 100).await,
            Err(MailError::Protocol(_))
        ));
        let mut enough: &[u8] = &line;
        let r = read_response_within(&mut enough, 1000).await.unwrap();
        assert_eq!(r.lines[0].len(), 4);
    }

    #[test]
    fn strings_are_quoted_or_sent_as_literals() {
        let mut out = Vec::new();
        push_string(&mut out, br#"a "b" \c"#);
        assert_eq!(out, br#""a \"b\" \\c""#);
        let mut out = Vec::new();
        push_string(&mut out, b"two\r\nlines");
        assert_eq!(out, b"{10+}\r\ntwo\r\nlines");
        let mut out = Vec::new();
        push_string(&mut out, &[b'x'; MAX_QUOTED + 1]);
        assert!(out.starts_with(b"{1025+}\r\n"));
    }

    #[test]
    fn capabilities_are_read_case_insensitively() {
        let lines = vec![
            vec![s("SIeVE"), s("fileinto  vacation")],
            vec![s("sasl"), s("plain login")],
            vec![s("StartTLS")],
            vec![s("UNKNOWN"), s("ignored")],
        ];
        let caps = Capabilities::of(&lines);
        assert_eq!(caps.sieve, vec!["fileinto", "vacation"]);
        assert_eq!(caps.sasl, vec!["PLAIN", "LOGIN"]);
        assert!(caps.starttls);
    }

    #[tokio::test]
    async fn a_session_starts_tls_before_signing_in_and_keeps_other_scripts() {
        let (connector, mock) = scripted(include_str!("../fixtures/sieve-session.sieve"));
        let mut client = connect(&connector, "imap.example.test", USER, PASSWORD)
            .await
            .unwrap();
        // The capabilities are the ones read over TLS.
        assert_eq!(client.capabilities().sasl, vec!["PLAIN", "LOGIN"]);
        assert!(!client.capabilities().starttls);
        assert!(client.capabilities().sieve.iter().any(|e| e == "mime"));
        let listed = client.list_scripts().await.unwrap();
        assert_eq!(
            listed,
            vec![
                Listed {
                    name: "roundcube".into(),
                    active: true
                },
                Listed {
                    name: "nomailer-rules".into(),
                    active: false
                }
            ]
        );
        let text = client.get_script("roundcube").await.unwrap();
        assert!(text.starts_with("require [\"fileinto\"];\r\n"));
        assert!(text.ends_with("}\r\n"));
        client
            .put_script(
                "nomailer-rules",
                "# nomailer-rules: generated; edit the rules in nomailer\r\nrequire [\"fileinto\"];\r\n",
            )
            .await
            .unwrap();
        client.set_active("nomailer-rules").await.unwrap();
        let listed = client.list_scripts().await.unwrap();
        assert!(listed.iter().any(|s| s.name == "roundcube" && !s.active));
        assert_eq!(mock.remaining(), 0);
        // Nothing was deleted, and the password went out once, after TLS.
        let sent = mock.received();
        assert!(!sent.iter().any(|c| c.starts_with(b"DELETESCRIPT")));
        let auth = sent
            .iter()
            .position(|c| c.starts_with(b"AUTHENTICATE"))
            .unwrap();
        let tls = sent.iter().position(|c| c == b"STARTTLS\r\n").unwrap();
        assert!(tls < auth);
    }

    /// A host whose firewall drops packets to port 4190 instead of
    /// refusing them costs a short wait, not the shell's general connect
    /// timeout (card p2-36): the rules wait behind it, and before that card
    /// every other account's sync did too.
    #[tokio::test(start_paused = true)]
    async fn a_port_that_drops_packets_gives_up_within_the_beside_limit() {
        use crate::test_connector::Blackhole;
        let started = tokio::time::Instant::now();
        let attempt = connect(&Blackhole, "imap.example.test", USER, PASSWORD);
        let err = tokio::time::timeout(Duration::from_secs(120), attempt)
            .await
            .expect("the connection attempt never gave up")
            .unwrap_err();
        assert!(matches!(err, MailError::Network(_)), "{err:?}");
        assert!(err.is_transient());
        assert!(started.elapsed() <= crate::BESIDE_CONNECT_TIMEOUT);
    }

    #[tokio::test]
    async fn no_starttls_means_no_password() {
        let (connector, mock) = scripted(include_str!("../fixtures/sieve-no-starttls.sieve"));
        let err = connect(&connector, "imap.example.test", USER, PASSWORD)
            .await
            .unwrap_err();
        assert!(matches!(err, MailError::Unsupported(_)), "{err:?}");
        assert_eq!(mock.received(), vec![b"LOGOUT\r\n".to_vec()]);
    }

    #[tokio::test]
    async fn data_injected_before_tls_is_refused() {
        // A line after the STARTTLS answer arrived in plain text; the
        // session must not go on, and the password is not sent.
        let transcript = "S: \"SASL\" \"\"\nS: \"STARTTLS\"\nS: OK\nC: STARTTLS\nS: OK\n\
                          S: \"SASL\" \"PLAIN\"\nS: OK\n";
        let (connector, mock) = scripted(transcript);
        let err = connect(&connector, "imap.example.test", USER, PASSWORD)
            .await
            .unwrap_err();
        assert!(matches!(err, MailError::Protocol(_)), "{err:?}");
        assert!(!mock.received().iter().any(|c| c.starts_with(b"AUTH")));
    }

    #[tokio::test]
    async fn a_refused_starttls_or_sign_in_stops() {
        let transcript = "S: \"SASL\" \"\"\nS: \"STARTTLS\"\nS: OK\nC: STARTTLS\nS: NO \"no\"\n";
        let (connector, _) = scripted(transcript);
        let err = connect(&connector, "imap.example.test", USER, PASSWORD)
            .await
            .unwrap_err();
        assert!(matches!(err, MailError::Unsupported(_)), "{err:?}");
        let (connector, mock) = scripted(include_str!("../fixtures/sieve-auth-refused.sieve"));
        let err = connect(&connector, "imap.example.test", USER, PASSWORD)
            .await
            .unwrap_err();
        assert!(matches!(err, MailError::Authentication), "{err:?}");
        assert_eq!(mock.remaining(), 0);
        // No PLAIN after TLS: nothing is sent but LOGOUT.
        let transcript = "S: \"SASL\" \"\"\nS: \"STARTTLS\"\nS: OK\nC: STARTTLS\nS: OK\nT: tls\n\
                          S: \"SASL\" \"GSSAPI\"\nS: OK\nC: LOGOUT\nS: OK\n";
        let (connector, mock) = scripted(transcript);
        let err = connect(&connector, "imap.example.test", USER, PASSWORD)
            .await
            .unwrap_err();
        assert!(matches!(err, MailError::Unsupported(_)), "{err:?}");
        assert_eq!(mock.remaining(), 0);
    }

    #[tokio::test]
    async fn refusals_map_to_errors_by_response_code() {
        let (connector, mock) = scripted(include_str!("../fixtures/sieve-delete.sieve"));
        let mut client = connect(&connector, "imap.example.test", USER, PASSWORD)
            .await
            .unwrap();
        assert!(client.list_scripts().await.unwrap()[0].active);
        client.set_active("").await.unwrap();
        client.delete_script("nomailer-rules").await.unwrap();
        assert_eq!(
            client.delete_script("nomailer-rules").await,
            Err(MailError::NotFound)
        );
        assert_eq!(
            client.put_script("big", "keep;\r\n").await,
            Err(MailError::Rejected("tooLarge".into()))
        );
        assert_eq!(client.get_script("gone").await, Err(MailError::NotFound));
        assert!(matches!(
            client.set_active("busy").await,
            Err(MailError::Network(_))
        ));
        assert_eq!(mock.remaining(), 0);
    }
}
