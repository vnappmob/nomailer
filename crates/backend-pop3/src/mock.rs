//! A scripted POP3 server for tests: a maildrop with synthetic messages
//! that answers the commands the client sends, commits `DELE` only when it
//! receives `QUIT` (as RFC 1939 says), and can be told to misbehave. Message
//! numbers are fixed when a connection logs in.

use std::collections::BTreeSet;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use nomailer_backend_imap::{Endpoint, StreamConnector};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

pub(crate) const USER: &str = "user@example.test";
pub(crate) const PASSWORD: &str = "synthetic-password";

#[derive(Debug, Clone)]
pub(crate) struct Msg {
    pub uidl: String,
    pub raw: Vec<u8>,
}

#[derive(Debug, Default)]
pub(crate) struct Drop {
    pub messages: Vec<Msg>,
    /// The server offers `STLS`.
    pub stls: bool,
    /// `PASS` is answered with `[IN-USE]`.
    pub locked: bool,
    /// The connection dies, without answering, at this many-th `RETR`
    /// (counted across connections from 1); `None` never.
    pub die_at_retr: Option<usize>,
    /// `RETR` of these UIDLs is refused, as if they had just been deleted.
    pub refuse_retr: Vec<String>,
    /// The next `QUIT` is carried out but the connection dies before the
    /// answer: the deletions happened, the client cannot know.
    pub die_after_quit: bool,
    /// The next `QUIT` is never received: the connection dies first, so
    /// nothing marked is deleted (RFC 1939).
    pub die_before_quit: bool,
    /// Every command word the clients sent, with `USER` and `PASS`
    /// arguments left out.
    pub commands: Vec<String>,
    pub retrs: usize,
    pub connections: usize,
}

#[derive(Debug, Clone, Default)]
pub(crate) struct Server(pub Arc<Mutex<Drop>>);

pub(crate) fn message(n: usize, extra: &str) -> Vec<u8> {
    format!(
        "From: sender@example.test\r\nTo: {USER}\r\nSubject: Synthetic {n}\r\n\
Message-ID: <m{n}@example.test>\r\nDate: Mon, 02 Jan 2027 10:00:00 +0000\r\n\r\nBody {n}\r\n{extra}"
    )
    .into_bytes()
}

impl Server {
    pub(crate) fn with(messages: &[(&str, Vec<u8>)]) -> Self {
        let server = Self::default();
        {
            let mut d = server.lock();
            d.stls = true;
            d.messages = messages
                .iter()
                .map(|(u, raw)| Msg {
                    uidl: (*u).into(),
                    raw: raw.clone(),
                })
                .collect();
        }
        server
    }

    pub(crate) fn lock(&self) -> std::sync::MutexGuard<'_, Drop> {
        self.0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub(crate) fn add(&self, uidl: &str, raw: Vec<u8>) {
        self.lock().messages.push(Msg {
            uidl: uidl.into(),
            raw,
        });
    }

    pub(crate) fn remove(&self, uidl: &str) {
        self.lock().messages.retain(|m| m.uidl != uidl);
    }

    pub(crate) fn uidls(&self) -> Vec<String> {
        self.lock()
            .messages
            .iter()
            .map(|m| m.uidl.clone())
            .collect()
    }

    pub(crate) fn count(&self, command: &str) -> usize {
        self.lock()
            .commands
            .iter()
            .filter(|c| *c == command)
            .count()
    }

    pub(crate) fn connector(&self) -> Connector {
        Connector(self.clone())
    }
}

#[derive(Debug)]
pub(crate) struct Conn {
    server: Server,
    out: Vec<u8>,
    incoming: Vec<u8>,
    closed: bool,
    user_ok: bool,
    authed: bool,
    snapshot: Vec<Msg>,
    marked: BTreeSet<String>,
}

impl Conn {
    fn new(server: &Server) -> Self {
        server.lock().connections += 1;
        Self {
            server: server.clone(),
            out: b"+OK POP3 ready\r\n".to_vec(),
            incoming: Vec::new(),
            closed: false,
            user_ok: false,
            authed: false,
            snapshot: Vec::new(),
            marked: BTreeSet::new(),
        }
    }

    fn reply(&mut self, text: &str) {
        self.out.extend_from_slice(text.as_bytes());
        self.out.extend_from_slice(b"\r\n");
    }

    fn multiline(&mut self, data: &[u8]) {
        for line in data.split_inclusive(|&b| b == b'\n') {
            if line.starts_with(b".") {
                self.out.push(b'.');
            }
            self.out.extend_from_slice(line);
        }
        if !data.is_empty() && !data.ends_with(b"\n") {
            self.out.extend_from_slice(b"\r\n");
        }
        self.out.extend_from_slice(b".\r\n");
    }

    fn message(&self, arg: &str) -> Option<Msg> {
        let n: usize = arg.split_whitespace().next()?.parse().ok()?;
        let m = self.snapshot.get(n.checked_sub(1)?)?;
        (!self.marked.contains(&m.uidl)).then(|| m.clone())
    }

    fn command(&mut self, line: &str) {
        let (word, arg) = line.split_once(' ').unwrap_or((line, ""));
        let word = word.to_ascii_uppercase();
        self.server.lock().commands.push(word.clone());
        match word.as_str() {
            "STLS" => {
                if self.server.lock().stls {
                    self.reply("+OK Begin TLS negotiation");
                } else {
                    self.reply("-ERR STLS not supported");
                }
            }
            "USER" => {
                self.user_ok = arg == USER;
                self.reply("+OK");
            }
            "PASS" => {
                if self.server.lock().locked {
                    self.reply("-ERR [IN-USE] Mailbox is locked by another session");
                } else if self.user_ok && arg == PASSWORD {
                    self.authed = true;
                    self.snapshot = self.server.lock().messages.clone();
                    self.reply("+OK Logged in");
                } else {
                    self.reply("-ERR [AUTH] Authentication failed");
                }
            }
            _ if !self.authed => self.reply("-ERR not authenticated"),
            "UIDL" => {
                self.reply("+OK");
                let lines: String = self
                    .snapshot
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| !self.marked.contains(&m.uidl))
                    .map(|(i, m)| format!("{} {}\r\n", i + 1, m.uidl))
                    .collect();
                self.multiline(lines.as_bytes());
            }
            "LIST" => {
                self.reply("+OK");
                let lines: String = self
                    .snapshot
                    .iter()
                    .enumerate()
                    .filter(|(_, m)| !self.marked.contains(&m.uidl))
                    .map(|(i, m)| format!("{} {}\r\n", i + 1, m.raw.len()))
                    .collect();
                self.multiline(lines.as_bytes());
            }
            "TOP" => match self.message(arg) {
                Some(m) => {
                    self.reply("+OK");
                    let end = m
                        .raw
                        .windows(4)
                        .position(|w| w == b"\r\n\r\n")
                        .map_or(m.raw.len(), |p| p + 4);
                    self.multiline(&m.raw[..end]);
                }
                None => self.reply("-ERR no such message"),
            },
            "RETR" => {
                let nth = {
                    let mut d = self.server.lock();
                    d.retrs += 1;
                    d.retrs
                };
                if self.server.lock().die_at_retr == Some(nth) {
                    self.closed = true;
                    return;
                }
                match self.message(arg) {
                    Some(m) if !self.server.lock().refuse_retr.contains(&m.uidl) => {
                        self.reply("+OK");
                        self.multiline(&m.raw);
                    }
                    _ => self.reply("-ERR no such message"),
                }
            }
            "DELE" => match self.message(arg) {
                Some(m) => {
                    self.marked.insert(m.uidl);
                    self.reply("+OK marked");
                }
                None => self.reply("-ERR no such message"),
            },
            "QUIT" => {
                let marked = std::mem::take(&mut self.marked);
                if std::mem::take(&mut self.server.lock().die_before_quit) {
                    self.closed = true;
                    return;
                }
                self.server
                    .lock()
                    .messages
                    .retain(|m| !marked.contains(&m.uidl));
                if std::mem::take(&mut self.server.lock().die_after_quit) {
                    self.closed = true;
                    return;
                }
                self.reply("+OK bye");
                self.closed = true;
            }
            _ => self.reply("-ERR unknown command"),
        }
    }
}

impl AsyncRead for Conn {
    fn poll_read(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let n = self.out.len().min(buf.remaining());
        buf.put_slice(&self.out[..n]);
        self.out.drain(..n);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for Conn {
    fn poll_write(
        mut self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        if self.closed {
            return Poll::Ready(Err(io::ErrorKind::BrokenPipe.into()));
        }
        self.incoming.extend_from_slice(data);
        while let Some(end) = self.incoming.windows(2).position(|w| w == b"\r\n") {
            let line: Vec<u8> = self.incoming.drain(..end + 2).collect();
            let line = String::from_utf8_lossy(&line).trim_end().to_owned();
            self.command(&line);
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

/// Opens a connection to the scripted server; `STLS` hands the same stream
/// back, standing in for the shell's TLS.
pub(crate) struct Connector(Server);

impl StreamConnector for Connector {
    type Plain = Conn;
    type Stream = Conn;

    async fn connect_tls(&self, _endpoint: &Endpoint) -> io::Result<Conn> {
        Ok(Conn::new(&self.0))
    }

    async fn connect_plain(&self, _endpoint: &Endpoint) -> io::Result<Conn> {
        Ok(Conn::new(&self.0))
    }

    async fn start_tls(&self, plain: Conn, _host: &str) -> io::Result<Conn> {
        Ok(plain)
    }
}
