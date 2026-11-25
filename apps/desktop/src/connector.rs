//! The shell's byte streams for IMAP and SMTP: TCP from `tokio` and TLS
//! from the platform library through `tokio-native-tls`, as `reqwest` uses
//! for HTTP. See "Connection and TLS" under "P5: IMAP account (early, D33)"
//! in the architecture document.

use std::future::Future;
use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use nomailer_backend_imap::{Endpoint, StreamConnector};
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpStream;
use tokio::time::Sleep;
use tokio_native_tls::{TlsConnector, TlsStream, native_tls};

/// Longest wait for a TCP connection or a TLS handshake.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Longest wait for a read or a write to make progress once connected. It
/// is longer than one IDLE slice (25 s in `push`) and than the SMTP client's
/// reply timeouts, which are the waits the protocols expect.
const STALL_TIMEOUT: Duration = Duration::from_secs(120);

/// TCP keepalive, so a peer that vanished without closing is noticed even
/// while nothing is being read.
const KEEPALIVE: Duration = Duration::from_secs(60);

/// A stream whose reads and writes fail with `TimedOut` when they make no
/// progress for [`STALL_TIMEOUT`]. The IMAP library has no timeouts of its
/// own, so a server that stops answering would otherwise hang a sync, the
/// queue runner or the push thread for good.
#[derive(Debug)]
pub struct Timed<S> {
    inner: S,
    limit: Duration,
    read_deadline: Option<Pin<Box<Sleep>>>,
    write_deadline: Option<Pin<Box<Sleep>>>,
}

impl<S> Timed<S> {
    fn new(inner: S, limit: Duration) -> Self {
        Self {
            inner,
            limit,
            read_deadline: None,
            write_deadline: None,
        }
    }
}

/// Arms the deadline on the first `Pending` and reports `TimedOut` once it
/// passes; any progress disarms it.
fn stalled(deadline: &mut Option<Pin<Box<Sleep>>>, limit: Duration, cx: &mut Context<'_>) -> bool {
    let sleep = deadline.get_or_insert_with(|| Box::pin(tokio::time::sleep(limit)));
    sleep.as_mut().poll(cx).is_ready()
}

impl<S: AsyncRead + Unpin> AsyncRead for Timed<S> {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_read(cx, buf) {
            Poll::Pending => {
                if stalled(&mut this.read_deadline, this.limit, cx) {
                    this.read_deadline = None;
                    Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
                } else {
                    Poll::Pending
                }
            }
            ready => {
                this.read_deadline = None;
                ready
            }
        }
    }
}

impl<S: AsyncWrite + Unpin> AsyncWrite for Timed<S> {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_write(cx, data) {
            Poll::Pending => {
                if stalled(&mut this.write_deadline, this.limit, cx) {
                    this.write_deadline = None;
                    Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
                } else {
                    Poll::Pending
                }
            }
            ready => {
                this.write_deadline = None;
                ready
            }
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        let this = self.get_mut();
        match Pin::new(&mut this.inner).poll_flush(cx) {
            Poll::Pending => {
                if stalled(&mut this.write_deadline, this.limit, cx) {
                    this.write_deadline = None;
                    Poll::Ready(Err(io::ErrorKind::TimedOut.into()))
                } else {
                    Poll::Pending
                }
            }
            ready => {
                this.write_deadline = None;
                ready
            }
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        Pin::new(&mut self.get_mut().inner).poll_shutdown(cx)
    }
}

/// Opens IMAP and SMTP connections with the platform's certificate checks.
#[derive(Debug, Clone, Copy, Default)]
pub struct TcpConnector;

/// The host to connect to: an IPv6 literal loses its brackets.
fn bare(host: &str) -> &str {
    host.strip_prefix('[')
        .and_then(|h| h.strip_suffix(']'))
        .unwrap_or(host)
}

fn timed_out() -> io::Error {
    io::Error::from(io::ErrorKind::TimedOut)
}

impl StreamConnector for TcpConnector {
    type Plain = TcpStream;
    type Stream = Timed<TlsStream<TcpStream>>;

    async fn connect_tls(&self, endpoint: &Endpoint) -> io::Result<Self::Stream> {
        let plain = self.connect_plain(endpoint).await?;
        self.start_tls(plain, &endpoint.host).await
    }

    async fn connect_plain(&self, endpoint: &Endpoint) -> io::Result<Self::Plain> {
        let connect = TcpStream::connect((bare(&endpoint.host), endpoint.port));
        let stream = tokio::time::timeout(CONNECT_TIMEOUT, connect)
            .await
            .map_err(|_| timed_out())??;
        let keepalive = socket2::TcpKeepalive::new()
            .with_time(KEEPALIVE)
            .with_interval(KEEPALIVE);
        // Best effort: without keepalive the stall timeout still applies.
        let _ = socket2::SockRef::from(&stream).set_tcp_keepalive(&keepalive);
        Ok(stream)
    }

    async fn start_tls(&self, plain: Self::Plain, host: &str) -> io::Result<Self::Stream> {
        let tls = TlsConnector::from(native_tls::TlsConnector::new().map_err(io::Error::other)?);
        let handshake = tls.connect(bare(host), plain);
        let tls = tokio::time::timeout(CONNECT_TIMEOUT, handshake)
            .await
            .map_err(|_| timed_out())?
            // The library's error names the certificate problem, not the
            // host or anything the user typed.
            .map_err(io::Error::other)?;
        Ok(Timed::new(tls, STALL_TIMEOUT))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stream that never answers.
    #[derive(Debug)]
    struct Silent;

    impl AsyncRead for Silent {
        fn poll_read(
            self: Pin<&mut Self>,
            _cx: &mut Context<'_>,
            _buf: &mut ReadBuf<'_>,
        ) -> Poll<io::Result<()>> {
            Poll::Pending
        }
    }

    #[test]
    fn a_stalled_read_times_out() {
        use tokio::io::AsyncReadExt;
        tauri::async_runtime::block_on(async {
            let mut stream = Timed::new(Silent, Duration::from_millis(50));
            let mut buf = [0u8; 4];
            let err = stream.read(&mut buf).await.unwrap_err();
            assert_eq!(err.kind(), io::ErrorKind::TimedOut);
        });
    }

    #[test]
    fn ipv6_literals_lose_their_brackets() {
        assert_eq!(bare("[::1]"), "::1");
        assert_eq!(bare("imap.example.test"), "imap.example.test");
    }
}
