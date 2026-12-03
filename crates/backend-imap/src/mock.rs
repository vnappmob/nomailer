//! A scripted IMAP server for tests, driven by transcripts in `fixtures/`.
//!
//! Transcript format, one item per line:
//!
//! - `# ...` is a comment; blank lines are ignored.
//! - `S: <line>` is a server line. `{tag}` is replaced by the tag of the
//!   command it answers. `{#}` is replaced by the byte length of the `L:`
//!   lines that follow, so literals need no hand-counted sizes.
//! - `L: <line>` is a line inside a literal.
//! - `C: <command>` is the next command the client must send, without its
//!   tag; `C:` alone is an empty line (the answer to a SASL challenge). A
//!   command that ends in a literal is written with `{*}` in place of the
//!   literal's size; the mock answers `+ Ready`, reads the literal
//!   (kept for inspection, see [`MockStream::literals`]) and then answers
//!   with the block. A line without a tag (`DONE`) gets the tag of the
//!   command before it.
//!
//! Server lines before the first `C:` form the greeting.

use std::collections::VecDeque;
use std::io;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

#[derive(Debug, Default)]
struct State {
    /// Expected command and its reply template.
    script: VecDeque<(String, String)>,
    /// Bytes waiting to be read by the client.
    outgoing: Vec<u8>,
    /// Bytes written by the client and not yet a full line.
    incoming: Vec<u8>,
    /// A command waiting for its literal: bytes still to read (with the
    /// final CRLF), the command with `{*}`, and its tag.
    literal: Option<(usize, String, String)>,
    /// Literals the client sent, in order.
    literals: Vec<Vec<u8>>,
    /// Tag of the last tagged command.
    last_tag: String,
    /// The server went away: reads end, writes fail.
    closed: bool,
}

/// The client side of the scripted connection.
#[derive(Debug, Clone)]
pub struct MockStream(Arc<Mutex<State>>);

/// Assembles one server block, resolving `{#}` against the `L:` lines.
fn push_server_block(out: &mut String, lines: &[(char, &str)]) {
    let mut i = 0;
    while i < lines.len() {
        let (kind, text) = lines[i];
        assert_eq!(kind, 'S', "literal line without a preceding S: line");
        let mut literal = String::new();
        let mut j = i + 1;
        while j < lines.len() && lines[j].0 == 'L' {
            literal.push_str(lines[j].1);
            literal.push_str("\r\n");
            j += 1;
        }
        out.push_str(&text.replace("{#}", &format!("{{{}}}", literal.len())));
        out.push_str("\r\n");
        out.push_str(&literal);
        i = j;
    }
}

impl MockStream {
    pub fn from_transcript(transcript: &str) -> Self {
        let mut greeting = String::new();
        let mut script = VecDeque::new();
        let mut command: Option<String> = None;
        let mut block: Vec<(char, &str)> = Vec::new();

        let mut flush = |command: &Option<String>, block: &mut Vec<(char, &str)>| {
            let mut reply = String::new();
            push_server_block(&mut reply, block);
            block.clear();
            match command {
                None => greeting.push_str(&reply),
                Some(c) => script.push_back((c.clone(), reply)),
            }
        };

        for line in transcript.lines() {
            let line = line.trim_end_matches('\r');
            if line.trim().is_empty() || line.starts_with('#') {
                continue;
            }
            if let Some(rest) = line.strip_prefix("C: ") {
                flush(&command, &mut block);
                command = Some(rest.to_owned());
            } else if line == "C:" {
                // An empty client line, as the answer to a SASL challenge.
                flush(&command, &mut block);
                command = Some(String::new());
            } else if let Some(rest) = line.strip_prefix("S: ") {
                block.push(('S', rest));
            } else if let Some(rest) = line.strip_prefix("L: ") {
                block.push(('L', rest));
            } else if line == "L:" {
                block.push(('L', ""));
            } else {
                panic!("bad transcript line: {line}");
            }
        }
        flush(&command, &mut block);

        Self(Arc::new(Mutex::new(State {
            script,
            outgoing: greeting.into_bytes(),
            ..State::default()
        })))
    }

    /// Literals the client sent (for example appended messages), in order.
    pub fn literals(&self) -> Vec<Vec<u8>> {
        self.0.lock().unwrap().literals.clone()
    }

    /// Drops the connection, as a server or router would.
    pub fn close(&self) {
        self.0.lock().unwrap().closed = true;
    }

    /// Commands the client has not sent yet.
    pub fn remaining(&self) -> Vec<String> {
        let state = self.0.lock().unwrap();
        state.script.iter().map(|(c, _)| c.clone()).collect()
    }
}

fn answer(state: &mut State, tag: &str, command: &str) {
    let (expected, reply) = state
        .script
        .pop_front()
        .unwrap_or_else(|| panic!("unscripted command: {command}"));
    assert_eq!(command, expected, "client sent an unexpected command");
    let reply = reply.replace("{tag}", tag);
    state.outgoing.extend_from_slice(reply.as_bytes());
}

impl AsyncRead for MockStream {
    fn poll_read(
        self: Pin<&mut Self>,
        _cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let mut state = self.0.lock().unwrap();
        if state.closed {
            return Poll::Ready(Ok(()));
        }
        // The client only reads after writing a command, so an empty buffer
        // means the script has nothing more to say: report end of stream.
        let n = state.outgoing.len().min(buf.remaining());
        buf.put_slice(&state.outgoing[..n]);
        state.outgoing.drain(..n);
        Poll::Ready(Ok(()))
    }
}

impl AsyncWrite for MockStream {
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
            if let Some((need, command, tag)) = state.literal.clone() {
                if state.incoming.len() < need {
                    break;
                }
                let mut literal: Vec<u8> = state.incoming.drain(..need).collect();
                literal.truncate(need - 2);
                state.literals.push(literal);
                state.literal = None;
                answer(&mut state, &tag, &command);
                continue;
            }
            let Some(end) = state.incoming.windows(2).position(|w| w == b"\r\n") else {
                break;
            };
            let line: Vec<u8> = state.incoming.drain(..end + 2).collect();
            let line = String::from_utf8(line).unwrap();
            let line = line.trim_end();
            let (tag, command) = match line.split_once(' ') {
                Some((tag, command)) => (tag.to_owned(), command.to_owned()),
                None => (state.last_tag.clone(), line.to_owned()),
            };
            if line.contains(' ') {
                state.last_tag.clone_from(&tag);
            }
            if let Some(open) = command.rfind('{')
                && command.ends_with('}')
                && let Ok(size) = command[open + 1..command.len() - 1].parse::<usize>()
            {
                let pattern = format!("{}{{*}}", &command[..open]);
                state.literal = Some((size + 2, pattern, tag));
                state.outgoing.extend_from_slice(b"+ Ready\r\n");
                continue;
            }
            answer(&mut state, &tag, &command);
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
