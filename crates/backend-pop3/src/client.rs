//! A small POP3 client: greeting, `STLS`, `USER`/`PASS`, `UIDL`, `LIST`,
//! `TOP`, `RETR`, `DELE` and `QUIT`.
//!
//! See "P6: POP3 account (early, D34)" in the architecture document. Nothing
//! here logs, and errors carry no server text, which can echo addresses.

use nomailer_backend_imap::{Endpoint, Security, StreamConnector};
use nomailer_core::backend::mail::MailError;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

/// Longest line accepted, with its line break. RFC 5322 asks for 998, but
/// real messages have longer ones; a server that sends more without a line
/// break is refused instead of filling memory.
pub(crate) const MAX_LINE: usize = 1 << 20;

/// Largest listing or message accepted.
pub(crate) const MAX_MESSAGE: usize = 256 << 20;

/// Which command a reply answered, to pick the error for a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Cmd {
    Greeting,
    Stls,
    User,
    Pass,
    Uidl,
    List,
    Top,
    Retr,
    Dele,
}

fn network(e: &std::io::Error) -> MailError {
    MailError::Network(e.kind().to_string())
}

/// The error for a `-ERR` reply to `cmd`. Response codes of RFC 3206 that
/// name a temporary condition (mailbox in use, system trouble, login delay)
/// are transient whatever the command.
fn refused(cmd: Cmd, text: &str) -> MailError {
    let upper = text.to_ascii_uppercase();
    if ["[IN-USE]", "[SYS/TEMP]", "[LOGIN-DELAY]"]
        .iter()
        .any(|code| upper.contains(code))
    {
        return MailError::Network("the mail server is busy".into());
    }
    match cmd {
        Cmd::Greeting => MailError::Network("the mail server is unavailable".into()),
        Cmd::User | Cmd::Pass => MailError::Authentication,
        Cmd::Stls => MailError::Unsupported("a POP3 server that does not offer STLS on this port"),
        Cmd::Uidl => MailError::Unsupported("a POP3 server without UIDL"),
        Cmd::Top => MailError::Unsupported("a POP3 server without TOP"),
        Cmd::Retr | Cmd::Dele => MailError::NotFound,
        Cmd::List => MailError::Protocol("the server refused LIST".into()),
    }
}

/// One POP3 conversation on one stream.
pub(crate) struct Session<T> {
    stream: BufReader<T>,
}

impl<T: AsyncRead + AsyncWrite + Unpin> Session<T> {
    fn new(stream: T) -> Self {
        Self {
            stream: BufReader::new(stream),
        }
    }

    /// One line with its line break, at most `limit` bytes.
    async fn read_line(&mut self, limit: usize) -> Result<Vec<u8>, MailError> {
        let mut line: Vec<u8> = Vec::new();
        loop {
            let available = self.stream.fill_buf().await.map_err(|e| network(&e))?;
            if available.is_empty() {
                return Err(MailError::Network("connection closed".into()));
            }
            let (take, done) = match available.iter().position(|&b| b == b'\n') {
                Some(end) => (end + 1, true),
                None => (available.len(), false),
            };
            if line.len() + take > limit {
                return Err(MailError::Protocol("a POP3 line that is too long".into()));
            }
            line.extend_from_slice(&available[..take]);
            self.stream.consume(take);
            if done {
                return Ok(line);
            }
        }
    }

    /// Reads a status line: `+OK` is success, `-ERR` a refusal of `cmd`.
    async fn status(&mut self, cmd: Cmd) -> Result<(), MailError> {
        let line = self.read_line(2048).await?;
        let text = String::from_utf8_lossy(&line);
        let text = text.trim_end_matches(['\r', '\n']);
        if text.starts_with("+OK") {
            Ok(())
        } else if text.starts_with("-ERR") {
            Err(refused(cmd, text))
        } else {
            Err(MailError::Protocol("an unreadable POP3 reply".into()))
        }
    }

    async fn send(&mut self, line: &str) -> Result<(), MailError> {
        let mut out = Vec::with_capacity(line.len() + 2);
        out.extend_from_slice(line.as_bytes());
        out.extend_from_slice(b"\r\n");
        self.stream.write_all(&out).await.map_err(|e| network(&e))?;
        self.stream.flush().await.map_err(|e| network(&e))
    }

    /// The lines of a multi-line reply, dot-unstuffed, without the final
    /// `.`; line breaks are kept as received.
    async fn multiline(&mut self, max_total: usize) -> Result<Vec<u8>, MailError> {
        let mut out = Vec::new();
        loop {
            let line = self.read_line(MAX_LINE).await?;
            if line == b".\r\n" || line == b".\n" {
                return Ok(out);
            }
            let line = line.strip_prefix(b".").unwrap_or(&line);
            if out.len() + line.len() > max_total {
                return Err(MailError::Protocol(
                    "a POP3 message that is too large".into(),
                ));
            }
            out.extend_from_slice(line);
        }
    }

    async fn greeting(&mut self) -> Result<(), MailError> {
        self.status(Cmd::Greeting).await
    }

    async fn login(&mut self, user: &str, password: &str) -> Result<(), MailError> {
        // A line break would end the command early and start another one.
        if user.contains(['\r', '\n']) || password.contains(['\r', '\n']) {
            return Err(MailError::Authentication);
        }
        self.send(&format!("USER {user}")).await?;
        self.status(Cmd::User).await?;
        self.send(&format!("PASS {password}")).await?;
        self.status(Cmd::Pass).await
    }

    /// `(message number, UIDL)` for every message, in server order.
    pub(crate) async fn uidl(&mut self) -> Result<Vec<(u32, String)>, MailError> {
        self.send("UIDL").await?;
        self.status(Cmd::Uidl).await?;
        let body = self.multiline(MAX_MESSAGE).await?;
        let text = String::from_utf8_lossy(&body);
        let mut out = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let (number, uidl) = line
                .split_once(' ')
                .ok_or_else(|| MailError::Protocol("an unreadable UIDL line".into()))?;
            let number: u32 = number
                .parse()
                .map_err(|_| MailError::Protocol("an unreadable UIDL line".into()))?;
            let uidl = uidl.trim();
            if uidl.is_empty()
                || uidl.len() > 70
                || !uidl.bytes().all(|b| (0x21..=0x7e).contains(&b))
            {
                return Err(MailError::Protocol("an unreadable UIDL line".into()));
            }
            out.push((number, uidl.to_owned()));
        }
        Ok(out)
    }

    /// `(message number, size in octets)` for every message.
    pub(crate) async fn list(&mut self) -> Result<Vec<(u32, u64)>, MailError> {
        self.send("LIST").await?;
        self.status(Cmd::List).await?;
        let body = self.multiline(MAX_MESSAGE).await?;
        let text = String::from_utf8_lossy(&body);
        let mut out = Vec::new();
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let mut parts = line.split_whitespace();
            let number = parts.next().and_then(|n| n.parse().ok());
            let size = parts.next().and_then(|n| n.parse().ok());
            match (number, size) {
                (Some(n), Some(s)) => out.push((n, s)),
                _ => return Err(MailError::Protocol("an unreadable LIST line".into())),
            }
        }
        Ok(out)
    }

    /// The header of message `number`.
    pub(crate) async fn top(&mut self, number: u32) -> Result<Vec<u8>, MailError> {
        self.send(&format!("TOP {number} 0")).await?;
        self.status(Cmd::Top).await?;
        self.multiline(MAX_MESSAGE).await
    }

    /// The whole message `number`.
    pub(crate) async fn retr(&mut self, number: u32) -> Result<Vec<u8>, MailError> {
        self.send(&format!("RETR {number}")).await?;
        self.status(Cmd::Retr).await?;
        self.multiline(MAX_MESSAGE).await
    }

    /// Marks message `number` for deletion at `QUIT`.
    pub(crate) async fn dele(&mut self, number: u32) -> Result<(), MailError> {
        self.send(&format!("DELE {number}")).await?;
        self.status(Cmd::Dele).await
    }

    /// Ends the session. Deletions take effect only if the server answers
    /// `+OK`; an error means they may not have.
    pub(crate) async fn quit(&mut self) -> Result<(), MailError> {
        self.send("QUIT").await?;
        // The reply to QUIT answers no other command; any refusal is an error.
        let line = self.read_line(2048).await?;
        if line.starts_with(b"+OK") {
            Ok(())
        } else {
            Err(MailError::Protocol(
                "the server did not confirm QUIT".into(),
            ))
        }
    }
}

/// The type of a session on the shell's encrypted stream.
pub(crate) type Open<C> = Session<<C as StreamConnector>::Stream>;

/// Connects, secures the stream and logs in. There is no unencrypted mode:
/// a server that refuses `STLS` on a `pop3` address ends the attempt.
pub(crate) async fn open<C: StreamConnector>(
    connector: &C,
    endpoint: &Endpoint,
    user: &str,
    password: &str,
) -> Result<Open<C>, MailError> {
    let mut session = match endpoint.security {
        Security::Tls => {
            let stream = connector
                .connect_tls(endpoint)
                .await
                .map_err(|e| network(&e))?;
            let mut session = Session::new(stream);
            session.greeting().await?;
            session
        }
        Security::StartTls => {
            let plain = connector
                .connect_plain(endpoint)
                .await
                .map_err(|e| network(&e))?;
            let mut session = Session::new(plain);
            session.greeting().await?;
            session.send("STLS").await?;
            session.status(Cmd::Stls).await?;
            // Bytes that arrived before TLS started would be read as if they
            // were protected.
            if !session.stream.buffer().is_empty() {
                return Err(MailError::Protocol("data sent before TLS started".into()));
            }
            let plain = session.stream.into_inner();
            let stream = connector
                .start_tls(plain, &endpoint.host)
                .await
                .map_err(|e| network(&e))?;
            Session::new(stream)
        }
    };
    session.login(user, password).await?;
    Ok(session)
}
