//! A small SMTP submission client: `EHLO`, `STARTTLS`, `AUTH PLAIN` or
//! `AUTH LOGIN`, `MAIL FROM`, `RCPT TO`, `DATA`, `QUIT`.
//!
//! See "Sending and the copy in Sent" under "P5: IMAP account (early, D33)"
//! in the architecture document for why this is not a dependency. Nothing
//! here logs, and errors carry reply codes only: server text can echo
//! addresses.

use std::time::Duration;

use nomailer_core::backend::mail::MailError;
use nomailer_core::mime::base64;
use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWrite, AsyncWriteExt, BufReader};

use crate::credential::{Credential, xoauth2_payload};
use crate::sign_in::SignInError;
use crate::{Endpoint, Security, StreamConnector};

/// The name sent with `EHLO`: an address literal, so that the computer's
/// host name does not leave it.
const CLIENT_NAME: &str = "[127.0.0.1]";

/// Longest wait for an ordinary reply.
const REPLY_TIMEOUT: Duration = Duration::from_secs(60);

/// Longest reply line accepted, with its line break.
const MAX_LINE: usize = 2048;

/// Longest wait for the reply after the message data, which servers may
/// spend scanning the message.
const DATA_TIMEOUT: Duration = Duration::from_secs(180);

/// Who the message is from and to, for the envelope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Envelope {
    /// The envelope sender; empty for the null sender (`MAIL FROM:<>`) of a
    /// report (RFC 8098 section 3).
    pub from: String,
    pub recipients: Vec<String>,
    /// Ask for delivery status notifications (RFC 3461): `RET=HDRS` and
    /// `NOTIFY=SUCCESS,FAILURE`, sent only when the server's `EHLO` answer
    /// lists `DSN`.
    pub dsn: bool,
}

/// What the submission server offers, from its `EHLO` answer after TLS.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Features {
    /// Delivery status notifications (RFC 3461 section 2).
    pub dsn: bool,
}

impl Features {
    fn of(extensions: &[String]) -> Self {
        Self {
            dsn: extensions
                .iter()
                .any(|e| e.split_whitespace().next() == Some("DSN")),
        }
    }
}

/// One reply: its code and the text of each line, without the code.
#[derive(Debug)]
struct Reply {
    code: u16,
    lines: Vec<String>,
}

/// The rejection of an `AUTH XOAUTH2` refused with `535 5.7.139`: SMTP AUTH
/// is turned off for the mailbox or the organization (D84).
pub const SMTP_AUTH_DISABLED: &str = "smtpAuthDisabled";

/// Which step a reply answered, to pick the error for a refusal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    Greeting,
    Hello,
    StartTls,
    Auth,
    MailFrom,
    Recipient,
    Data,
    EndOfData,
}

fn network(e: &std::io::Error) -> MailError {
    MailError::Network(e.kind().to_string())
}

/// The error for a refusal at `step`. 4xx is temporary; 5xx is final.
fn refused(step: Step, code: u16) -> MailError {
    if (400..500).contains(&code) {
        return MailError::Network(format!("the mail server is unavailable ({code})"));
    }
    match (step, code) {
        (Step::Auth, 535 | 534 | 530) => MailError::Authentication,
        (Step::MailFrom, _) => MailError::Rejected("forbiddenFrom".into()),
        (Step::Recipient, _) => MailError::Rejected("invalidRecipients".into()),
        (Step::EndOfData | Step::Data, 552) => MailError::Rejected("tooLarge".into()),
        (Step::StartTls, _) => {
            MailError::Unsupported("an SMTP server that does not offer STARTTLS on this port")
        }
        _ => MailError::Rejected(format!("smtp{code}")),
    }
}

/// An SMTP conversation on one stream.
struct Conversation<T> {
    stream: BufReader<T>,
    /// The text of a refused `AUTH`, for the user (card p5-12).
    refused_auth: Option<String>,
    /// The refusal of `AUTH` carried the enhanced status code `5.7.139`.
    auth_disabled: bool,
}

impl<T: AsyncRead + AsyncWrite + Unpin> Conversation<T> {
    fn new(stream: T) -> Self {
        Self {
            stream: BufReader::new(stream),
            refused_auth: None,
            auth_disabled: false,
        }
    }

    async fn read_reply(&mut self, wait: Duration) -> Result<Reply, MailError> {
        let read = async {
            let mut lines = Vec::new();
            loop {
                let line = self.read_line().await?;
                let line = line.trim_end_matches(['\r', '\n']);
                let code: u16 = line
                    .get(..3)
                    .and_then(|c| c.parse().ok())
                    .ok_or_else(|| MailError::Protocol("unreadable SMTP reply".into()))?;
                let more = line.as_bytes().get(3) == Some(&b'-');
                lines.push(line.get(4..).unwrap_or("").to_owned());
                if !more {
                    return Ok(Reply { code, lines });
                }
                if lines.len() > 1000 {
                    return Err(MailError::Protocol("SMTP reply too long".into()));
                }
            }
        };
        tokio::time::timeout(wait, read)
            .await
            .map_err(|_| MailError::Network("timed out".into()))?
    }

    /// One reply line, at most [`MAX_LINE`] bytes: RFC 5321 allows 512, and
    /// a server that sends more without a line break is refused instead of
    /// filling memory.
    async fn read_line(&mut self) -> Result<String, MailError> {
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
            if line.len() + take > MAX_LINE {
                return Err(MailError::Protocol("SMTP reply line too long".into()));
            }
            line.extend_from_slice(&available[..take]);
            self.stream.consume(take);
            if done {
                return Ok(String::from_utf8_lossy(&line).into_owned());
            }
        }
    }

    async fn send_line(&mut self, line: &str) -> Result<(), MailError> {
        let mut data = Vec::with_capacity(line.len() + 2);
        data.extend_from_slice(line.as_bytes());
        data.extend_from_slice(b"\r\n");
        self.write(&data, REPLY_TIMEOUT).await
    }

    /// Writes and flushes `data`, failing when it takes longer than `wait`
    /// (a server that stops reading would otherwise hang the queue).
    async fn write(&mut self, data: &[u8], wait: Duration) -> Result<(), MailError> {
        let stream = self.stream.get_mut();
        let write = async {
            stream.write_all(data).await?;
            stream.flush().await
        };
        tokio::time::timeout(wait, write)
            .await
            .map_err(|_| MailError::Network("timed out".into()))?
            .map_err(|e| network(&e))
    }

    /// Sends a command and expects a reply in `ok`.
    async fn command(&mut self, line: &str, step: Step, ok: &[u16]) -> Result<Reply, MailError> {
        self.send_line(line).await?;
        self.expect(step, ok).await
    }

    async fn expect(&mut self, step: Step, ok: &[u16]) -> Result<Reply, MailError> {
        let reply = self.read_reply(REPLY_TIMEOUT).await?;
        if ok.contains(&reply.code) {
            Ok(reply)
        } else {
            let error = refused(step, reply.code);
            if error == MailError::Authentication {
                self.refused_auth = crate::sign_in::smtp_server_says(&reply.lines);
                self.auth_disabled = reply
                    .lines
                    .first()
                    .is_some_and(|l| l.trim_start().starts_with("5.7.139"));
            }
            Err(error)
        }
    }

    /// `EHLO`, returning the extension keywords in upper case.
    async fn hello(&mut self) -> Result<Vec<String>, MailError> {
        let reply = self
            .command(&format!("EHLO {CLIENT_NAME}"), Step::Hello, &[250])
            .await?;
        Ok(reply
            .lines
            .iter()
            .skip(1)
            .map(|l| l.to_ascii_uppercase())
            .collect())
    }

    async fn authenticate(
        &mut self,
        extensions: &[String],
        user: &str,
        credential: &Credential,
    ) -> Result<(), MailError> {
        let methods: Vec<&str> = extensions
            .iter()
            .filter_map(|e| e.strip_prefix("AUTH ").or_else(|| e.strip_prefix("AUTH=")))
            .flat_map(str::split_whitespace)
            .collect();
        let password = match credential {
            Credential::Password(password) => password,
            Credential::Bearer(token) => {
                return self.authenticate_xoauth2(&methods, user, token).await;
            }
        };
        if methods.contains(&"PLAIN") {
            let token = base64(format!("\0{user}\0{password}").as_bytes());
            self.command(&format!("AUTH PLAIN {token}"), Step::Auth, &[235])
                .await?;
        } else if methods.contains(&"LOGIN") {
            self.command("AUTH LOGIN", Step::Auth, &[334]).await?;
            self.command(&base64(user.as_bytes()), Step::Auth, &[334])
                .await?;
            self.command(&base64(password.as_bytes()), Step::Auth, &[235])
                .await?;
        } else {
            return Err(MailError::Unsupported(
                "an SMTP server without password sign-in (AUTH PLAIN or LOGIN)",
            ));
        }
        Ok(())
    }

    /// `AUTH XOAUTH2` with the initial response (D84). A refused token gets
    /// a `334` with a base64 JSON status, answered with an empty line, after
    /// which the server sends its final `535`. `535 5.7.139` means SMTP AUTH
    /// is turned off for the mailbox or organization, which is not a wrong
    /// token: it is [`MailError::Rejected`] with `smtpAuthDisabled`.
    async fn authenticate_xoauth2(
        &mut self,
        methods: &[&str],
        user: &str,
        token: &str,
    ) -> Result<(), MailError> {
        if !methods.contains(&"XOAUTH2") {
            return Err(MailError::Unsupported(
                "an SMTP server without token sign-in (AUTH XOAUTH2)",
            ));
        }
        let payload = xoauth2_payload(user, token).ok_or(MailError::Unsupported(
            "a user name or token containing control characters",
        ))?;
        let first = self
            .command(
                &format!("AUTH XOAUTH2 {}", base64(&payload)),
                Step::Auth,
                &[235, 334],
            )
            .await;
        let result = match first {
            Ok(reply) if reply.code == 334 => self.command("", Step::Auth, &[235]).await.map(drop),
            other => other.map(drop),
        };
        match result {
            Err(MailError::Authentication) if self.auth_disabled => {
                Err(MailError::Rejected(SMTP_AUTH_DISABLED.into()))
            }
            other => other,
        }
    }

    /// Sends the envelope and the message. Errors before the end of the
    /// data mean the message was not accepted; a lost reply after it is
    /// [`MailError::Unconfirmed`].
    async fn transfer(
        &mut self,
        envelope: &Envelope,
        message: &[u8],
        features: Features,
    ) -> Result<(), MailError> {
        // RFC 3461 sections 4.3 and 4.1; only to a server that offers DSN,
        // which would otherwise refuse the parameters.
        let dsn = envelope.dsn && features.dsn;
        let (ret, notify) = if dsn {
            (" RET=HDRS", " NOTIFY=SUCCESS,FAILURE")
        } else {
            ("", "")
        };
        self.command(
            &format!("MAIL FROM:<{}>{ret}", envelope.from),
            Step::MailFrom,
            &[250],
        )
        .await?;
        for to in &envelope.recipients {
            self.command(
                &format!("RCPT TO:<{to}>{notify}"),
                Step::Recipient,
                &[250, 251],
            )
            .await?;
        }
        self.command("DATA", Step::Data, &[354]).await?;
        let data = dot_stuff(message);
        // A write that fails part way may have reached the server: the
        // message is not complete without the final dot, so it was not
        // accepted, and the error stays retryable.
        self.write(&data, DATA_TIMEOUT).await?;
        // From here on the server may have accepted the message.
        match self.read_reply(DATA_TIMEOUT).await {
            Ok(reply) if reply.code == 250 => Ok(()),
            Ok(reply) => Err(refused(Step::EndOfData, reply.code)),
            Err(_) => Err(MailError::Unconfirmed),
        }
    }

    async fn quit(&mut self) {
        let _ = self.send_line("QUIT").await;
    }
}

/// Lines starting with `.` get another `.`, line breaks become CRLF, and
/// the data ends with `CRLF . CRLF` (RFC 5321 section 4.5.2).
fn dot_stuff(message: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(message.len() + 64);
    let mut at_line_start = true;
    let mut i = 0;
    while i < message.len() {
        let b = message[i];
        if at_line_start && b == b'.' {
            out.push(b'.');
        }
        match b {
            b'\r' if message.get(i + 1) == Some(&b'\n') => {
                out.extend_from_slice(b"\r\n");
                i += 2;
                at_line_start = true;
                continue;
            }
            b'\r' | b'\n' => {
                out.extend_from_slice(b"\r\n");
                at_line_start = true;
            }
            _ => {
                out.push(b);
                at_line_start = false;
            }
        }
        i += 1;
    }
    if !at_line_start {
        out.extend_from_slice(b"\r\n");
    }
    out.extend_from_slice(b".\r\n");
    out
}

/// Opens a conversation that is encrypted and signed in, ready for a
/// transfer, and runs `then` on it before `QUIT`.
async fn session<C: StreamConnector>(
    connector: &C,
    endpoint: &Endpoint,
    user: &str,
    credential: &Credential,
    transfer: Option<(&Envelope, &[u8])>,
) -> Result<Features, MailError> {
    session_reporting(connector, endpoint, user, credential, transfer, &mut None).await
}

/// [`session`], putting the text of a refused `AUTH` into `said`.
async fn session_reporting<C: StreamConnector>(
    connector: &C,
    endpoint: &Endpoint,
    user: &str,
    credential: &Credential,
    transfer: Option<(&Envelope, &[u8])>,
    said: &mut Option<String>,
) -> Result<Features, MailError> {
    match endpoint.security {
        Security::Tls => {
            let stream = connector
                .connect_tls(endpoint)
                .await
                .map_err(|e| network(&e))?;
            let mut talk = Conversation::new(stream);
            talk.expect(Step::Greeting, &[220]).await?;
            let extensions = talk.hello().await?;
            let result = finish(&mut talk, &extensions, user, credential, transfer).await;
            *said = talk.refused_auth.take();
            result
        }
        Security::StartTls => {
            let plain = connector
                .connect_plain(endpoint)
                .await
                .map_err(|e| network(&e))?;
            let mut talk = Conversation::new(plain);
            talk.expect(Step::Greeting, &[220]).await?;
            let extensions = talk.hello().await?;
            if !extensions.iter().any(|e| e == "STARTTLS") {
                return Err(refused(Step::StartTls, 502));
            }
            talk.command("STARTTLS", Step::StartTls, &[220]).await?;
            let plain = talk.stream.into_inner();
            let stream = connector
                .start_tls(plain, &endpoint.host)
                .await
                .map_err(|e| network(&e))?;
            let mut talk = Conversation::new(stream);
            // RFC 3207: what was learnt before TLS is discarded.
            let extensions = talk.hello().await?;
            let result = finish(&mut talk, &extensions, user, credential, transfer).await;
            *said = talk.refused_auth.take();
            result
        }
    }
}

/// The `SIZE` the server advertised in its `EHLO` answer, when it is above
/// zero (zero means no stated limit, RFC 1870 section 5).
fn advertised_size(extensions: &[String]) -> Option<u64> {
    extensions
        .iter()
        .find_map(|e| e.strip_prefix("SIZE "))
        .and_then(|n| n.trim().parse::<u64>().ok())
        .filter(|n| *n > 0)
}

async fn finish<T: AsyncRead + AsyncWrite + Unpin>(
    talk: &mut Conversation<T>,
    extensions: &[String],
    user: &str,
    credential: &Credential,
    transfer: Option<(&Envelope, &[u8])>,
) -> Result<Features, MailError> {
    let features = Features::of(extensions);
    talk.authenticate(extensions, user, credential).await?;
    if let Some((envelope, message)) = transfer {
        // RFC 1870: a server that states a maximum message size is not asked
        // to take a larger message; the user gets `tooLarge` at once.
        if let Some(max) = advertised_size(extensions)
            && message.len() as u64 > max
        {
            talk.quit().await;
            return Err(MailError::Rejected("tooLarge".into()));
        }
        talk.transfer(envelope, message, features).await?;
    }
    talk.quit().await;
    Ok(features)
}

/// Signs in to the submission server and leaves, to check the settings
/// when an account is added.
///
/// # Errors
///
/// As for [`submit`], without the transfer.
pub async fn check<C: StreamConnector>(
    connector: &C,
    endpoint: &Endpoint,
    user: &str,
    credential: &Credential,
) -> Result<(), MailError> {
    probe(connector, endpoint, user, credential)
        .await
        .map(|_| ())
}

/// [`check`], keeping what the server said when it refused the sign-in
/// (card p5-12).
///
/// # Errors
///
/// As for [`check`].
pub async fn check_reporting<C: StreamConnector>(
    connector: &C,
    endpoint: &Endpoint,
    user: &str,
    credential: &Credential,
) -> Result<(), SignInError> {
    let mut said = None;
    session_reporting(connector, endpoint, user, credential, None, &mut said)
        .await
        .map(|_| ())
        .map_err(|error| SignInError {
            server_says: if error == MailError::Authentication
                || error == MailError::Rejected(SMTP_AUTH_DISABLED.into())
            {
                said
            } else {
                None
            },
            error,
        })
}

/// Signs in to the submission server and leaves, returning what it offers.
///
/// # Errors
///
/// As for [`check`].
pub async fn probe<C: StreamConnector>(
    connector: &C,
    endpoint: &Endpoint,
    user: &str,
    credential: &Credential,
) -> Result<Features, MailError> {
    session(connector, endpoint, user, credential, None).await
}

/// Submits one message. Returns what the server offers, from its `EHLO`
/// answer.
///
/// # Errors
///
/// [`MailError::Network`] when the server cannot be reached or answers 4xx
/// before accepting the message (it was not sent), [`MailError::Rejected`]
/// for a 5xx refusal (`forbiddenFrom`, `invalidRecipients`, `tooLarge`),
/// [`MailError::Authentication`] for refused credentials, and
/// [`MailError::Unconfirmed`] when the connection is lost after the data was
/// sent and before the server answered.
pub async fn submit<C: StreamConnector>(
    connector: &C,
    endpoint: &Endpoint,
    user: &str,
    credential: &Credential,
    envelope: &Envelope,
    message: &[u8],
) -> Result<Features, MailError> {
    if envelope.recipients.is_empty() {
        return Err(MailError::Rejected("noRecipients".into()));
    }
    let unsafe_address = |a: &str| !a.is_ascii() || a.contains(['<', '>', '\r', '\n', ' ']);
    if unsafe_address(&envelope.from) {
        return Err(MailError::Rejected("forbiddenFrom".into()));
    }
    if envelope.recipients.iter().any(|a| unsafe_address(a)) {
        return Err(MailError::Rejected("invalidRecipients".into()));
    }
    session(
        connector,
        endpoint,
        user,
        credential,
        Some((envelope, message)),
    )
    .await
}

#[cfg(test)]
pub(crate) mod mock {
    //! A scripted SMTP server. Transcript lines: `C: <line>` is what the
    //! client must send next (`C: <data>` stands for a whole message after
    //! `DATA`, which is kept for inspection), `S: <line>` is the server's
    //! answer. Server lines before the first `C:` are the greeting. A
    //! `S: <close>` line closes the connection instead of answering. `C:`
    //! alone is an empty client line.

    use std::collections::VecDeque;
    use std::io;
    use std::pin::Pin;
    use std::sync::{Arc, Mutex};
    use std::task::{Context, Poll};

    use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

    #[derive(Debug, Default)]
    struct State {
        script: VecDeque<(String, String)>,
        outgoing: Vec<u8>,
        incoming: Vec<u8>,
        in_data: bool,
        closed: bool,
        pub data: Vec<Vec<u8>>,
        pub sent: Vec<String>,
    }

    #[derive(Debug, Clone)]
    pub struct SmtpMock(Arc<Mutex<State>>);

    impl SmtpMock {
        pub fn from_transcript(transcript: &str) -> Self {
            let mut greeting = String::new();
            let mut script = VecDeque::new();
            let mut command: Option<String> = None;
            let mut reply = String::new();
            for line in transcript.lines() {
                if line.trim().is_empty() || line.starts_with('#') {
                    continue;
                }
                let client = if line == "C:" {
                    // An empty line, as the answer to a SASL challenge.
                    Some("")
                } else {
                    line.strip_prefix("C: ")
                };
                if let Some(c) = client {
                    match command.take() {
                        None => greeting = std::mem::take(&mut reply),
                        Some(prev) => script.push_back((prev, std::mem::take(&mut reply))),
                    }
                    command = Some(c.to_owned());
                } else if let Some(s) = line.strip_prefix("S: ") {
                    reply.push_str(s);
                    reply.push_str("\r\n");
                } else {
                    panic!("bad transcript line: {line}");
                }
            }
            match command {
                None => greeting = reply,
                Some(prev) => script.push_back((prev, reply)),
            }
            Self(Arc::new(Mutex::new(State {
                script,
                outgoing: greeting.into_bytes(),
                ..State::default()
            })))
        }

        pub fn remaining(&self) -> Vec<String> {
            self.0
                .lock()
                .unwrap()
                .script
                .iter()
                .map(|(c, _)| c.clone())
                .collect()
        }

        /// Messages received after `DATA`, dot-stuffed as sent.
        pub fn data(&self) -> Vec<Vec<u8>> {
            self.0.lock().unwrap().data.clone()
        }

        /// Every command line the client sent.
        pub fn sent(&self) -> Vec<String> {
            self.0.lock().unwrap().sent.clone()
        }

        fn answer(state: &mut State, got: &str) {
            let (expected, reply) = state
                .script
                .pop_front()
                .unwrap_or_else(|| panic!("unscripted SMTP command: {got}"));
            assert_eq!(got, expected, "client sent an unexpected SMTP command");
            if reply.contains("<close>") {
                state.closed = true;
            } else {
                state.outgoing.extend_from_slice(reply.as_bytes());
            }
        }
    }

    impl AsyncRead for SmtpMock {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            let mut state = self.0.lock().unwrap();
            let n = state.outgoing.len().min(buf.remaining());
            buf.put_slice(&state.outgoing[..n]);
            state.outgoing.drain(..n);
            Poll::Ready(Ok(()))
        }
    }

    impl AsyncWrite for SmtpMock {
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
                if state.in_data {
                    let Some(end) = state.incoming.windows(5).position(|w| w == b"\r\n.\r\n")
                    else {
                        break;
                    };
                    let message: Vec<u8> = state.incoming.drain(..end + 5).collect();
                    state.data.push(message);
                    state.in_data = false;
                    Self::answer(&mut state, "<data>");
                    continue;
                }
                let Some(end) = state.incoming.windows(2).position(|w| w == b"\r\n") else {
                    break;
                };
                let line: Vec<u8> = state.incoming.drain(..end + 2).collect();
                let line = String::from_utf8(line).unwrap().trim_end().to_owned();
                state.sent.push(line.clone());
                let is_data = line == "DATA";
                Self::answer(&mut state, &line);
                if is_data && state.outgoing.starts_with(b"354") {
                    state.in_data = true;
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
    use super::mock::SmtpMock;
    use super::*;
    use crate::test_connector::TestConnector;

    const USER: &str = "alice@example.test";
    const PASSWORD: &str = "test-password";

    fn pw() -> Credential {
        Credential::Password(PASSWORD.into())
    }

    fn endpoint(security: Security) -> Endpoint {
        Endpoint {
            host: "smtp.example.test".into(),
            port: if security == Security::Tls { 465 } else { 587 },
            security,
        }
    }

    fn envelope() -> Envelope {
        Envelope {
            from: "alice@example.test".into(),
            recipients: vec!["bob@example.test".into(), "carol@example.test".into()],
            dsn: false,
        }
    }

    async fn run(transcript: &str, security: Security) -> (Result<(), MailError>, SmtpMock) {
        run_with(transcript, security, &envelope()).await
    }

    async fn run_with(
        transcript: &str,
        security: Security,
        envelope: &Envelope,
    ) -> (Result<(), MailError>, SmtpMock) {
        let mock = SmtpMock::from_transcript(transcript);
        let connector = TestConnector::smtp(mock.clone());
        let result = submit(
            &connector,
            &endpoint(security),
            USER,
            &pw(),
            envelope,
            b"Subject: hi\r\n\r\n.leading dot\r\nend",
        )
        .await
        .map(|_| ());
        (result, mock)
    }

    const DSN_SEND: &str = "S: 220 ready\nC: EHLO [127.0.0.1]\nS: 250-smtp.example.test\nS: 250-DSN\nS: 250 AUTH PLAIN\nC: AUTH PLAIN AGFsaWNlQGV4YW1wbGUudGVzdAB0ZXN0LXBhc3N3b3Jk\nS: 235 ok\nC: MAIL FROM:<alice@example.test> RET=HDRS\nS: 250 ok\nC: RCPT TO:<bob@example.test> NOTIFY=SUCCESS,FAILURE\nS: 250 ok\nC: RCPT TO:<carol@example.test> NOTIFY=SUCCESS,FAILURE\nS: 250 ok\nC: DATA\nS: 354 go\nC: <data>\nS: 250 queued\nC: QUIT\nS: 221 bye\n";

    #[tokio::test]
    async fn delivery_receipts_are_asked_for_when_the_server_offers_dsn() {
        let mut env = envelope();
        env.dsn = true;
        let (result, mock) = run_with(DSN_SEND, Security::Tls, &env).await;
        result.unwrap();
        assert!(mock.remaining().is_empty());
        // Without DSN in the EHLO answer, no parameter is sent.
        let plain = DSN_SEND
            .replace("S: 250-DSN\n", "")
            .replace(" RET=HDRS", "")
            .replace(" NOTIFY=SUCCESS,FAILURE", "");
        let (result, mock) = run_with(&plain, Security::Tls, &env).await;
        result.unwrap();
        assert!(mock.remaining().is_empty());
        // The features are reported.
        let connector = TestConnector::smtp(SmtpMock::from_transcript(DSN_SEND));
        let features = submit(
            &connector,
            &endpoint(Security::Tls),
            USER,
            &pw(),
            &env,
            b"x",
        )
        .await
        .unwrap();
        assert!(features.dsn);
    }

    #[tokio::test]
    async fn a_report_goes_out_with_the_null_sender() {
        let transcript = DSN_SEND
            .replace("<alice@example.test> RET=HDRS", "<>")
            .replace(" NOTIFY=SUCCESS,FAILURE", "");
        let env = Envelope {
            from: String::new(),
            recipients: vec!["bob@example.test".into(), "carol@example.test".into()],
            dsn: false,
        };
        let (result, mock) = run_with(&transcript, Security::Tls, &env).await;
        result.unwrap();
        assert!(mock.sent().contains(&"MAIL FROM:<>".to_owned()));
    }

    #[tokio::test]
    async fn implicit_tls_with_auth_plain() {
        let (result, mock) = run(include_str!("../fixtures/smtp-send.smtp"), Security::Tls).await;
        result.unwrap();
        assert!(mock.remaining().is_empty());
        let data = &mock.data()[0];
        assert_eq!(
            String::from_utf8_lossy(data),
            "Subject: hi\r\n\r\n..leading dot\r\nend\r\n.\r\n"
        );
        // AUTH PLAIN carries base64("\0user\0password"), never the clear text.
        assert!(mock.sent().iter().all(|l| !l.contains(PASSWORD)));
    }

    #[tokio::test]
    async fn starttls_and_auth_login() {
        let (result, mock) = run(
            include_str!("../fixtures/smtp-starttls.smtp"),
            Security::StartTls,
        )
        .await;
        result.unwrap();
        assert!(mock.remaining().is_empty());
    }

    #[tokio::test]
    async fn no_starttls_is_refused_before_any_credential() {
        let (result, mock) = run(
            "S: 220 smtp.example.test ESMTP\nC: EHLO [127.0.0.1]\nS: 250-smtp.example.test\nS: 250 AUTH PLAIN\n",
            Security::StartTls,
        )
        .await;
        assert!(
            matches!(result, Err(MailError::Unsupported(_))),
            "{result:?}"
        );
        assert_eq!(mock.sent(), ["EHLO [127.0.0.1]"]);
    }

    #[tokio::test]
    async fn refusals_map_to_mail_errors() {
        let auth = "S: 220 ready\nC: EHLO [127.0.0.1]\nS: 250-x\nS: 250 AUTH PLAIN\nC: AUTH PLAIN AGFsaWNlQGV4YW1wbGUudGVzdAB0ZXN0LXBhc3N3b3Jk\n";
        let (r, _) = run(&format!("{auth}S: 535 5.7.8 bad\n"), Security::Tls).await;
        assert_eq!(r, Err(MailError::Authentication));
        let from = format!("{auth}S: 235 ok\nC: MAIL FROM:<alice@example.test>\n");
        let (r, _) = run(&format!("{from}S: 553 not yours\n"), Security::Tls).await;
        assert_eq!(r, Err(MailError::Rejected("forbiddenFrom".into())));
        let rcpt = format!("{from}S: 250 ok\nC: RCPT TO:<bob@example.test>\n");
        let (r, _) = run(&format!("{rcpt}S: 550 no such user\n"), Security::Tls).await;
        assert_eq!(r, Err(MailError::Rejected("invalidRecipients".into())));
        let (r, _) = run(&format!("{rcpt}S: 451 try later\n"), Security::Tls).await;
        assert!(r.as_ref().is_err_and(MailError::is_transient), "{r:?}");
    }

    #[tokio::test]
    async fn a_message_above_the_advertised_size_is_refused_before_it_is_sent() {
        let script = "S: 220 ready\nC: EHLO [127.0.0.1]\nS: 250-x\nS: 250-SIZE 10\nS: 250 AUTH PLAIN\nC: AUTH PLAIN AGFsaWNlQGV4YW1wbGUudGVzdAB0ZXN0LXBhc3N3b3Jk\nS: 235 ok\nC: QUIT\nS: 221 bye\n";
        let (r, mock) = run(script, Security::Tls).await;
        assert_eq!(r, Err(MailError::Rejected("tooLarge".into())));
        assert!(mock.data().is_empty());
        assert_eq!(advertised_size(&["SIZE 0".into()]), None);
        assert_eq!(advertised_size(&["SIZE 35882577".into()]), Some(35_882_577));
        assert_eq!(advertised_size(&["SIZE".into()]), None);
    }

    #[tokio::test]
    async fn a_lost_reply_after_the_data_is_unconfirmed() {
        let (result, mock) = run(include_str!("../fixtures/smtp-lost.smtp"), Security::Tls).await;
        assert_eq!(result, Err(MailError::Unconfirmed));
        assert_eq!(mock.data().len(), 1);
        // A refusal of the data itself means it was not sent.
        let refused =
            include_str!("../fixtures/smtp-lost.smtp").replace("S: <close>", "S: 552 too big");
        let (result, _) = run(&refused, Security::Tls).await;
        assert_eq!(result, Err(MailError::Rejected("tooLarge".into())));
    }

    #[tokio::test]
    async fn unsafe_addresses_are_refused_locally() {
        let connector = TestConnector::smtp(SmtpMock::from_transcript(""));
        let mut env = envelope();
        env.recipients.push("x>\r\nRSET".into());
        let r = submit(
            &connector,
            &endpoint(Security::Tls),
            USER,
            &pw(),
            &env,
            b"x",
        )
        .await;
        assert_eq!(r, Err(MailError::Rejected("invalidRecipients".into())));
    }

    #[tokio::test]
    async fn an_endless_reply_line_is_refused() {
        let long = format!("S: 220 {}\n", "x".repeat(100_000));
        let connector = TestConnector::smtp(SmtpMock::from_transcript(&long));
        let r = check(&connector, &endpoint(Security::Tls), USER, &pw()).await;
        assert_eq!(
            r,
            Err(MailError::Protocol("SMTP reply line too long".into()))
        );
    }

    #[test]
    fn dot_stuffing() {
        assert_eq!(dot_stuff(b".a\nb\r\n."), b"..a\r\nb\r\n..\r\n.\r\n");
        assert_eq!(dot_stuff(b"x\r\n"), b"x\r\n.\r\n");
    }
}
