//! A [`StreamConnector`] for tests: hosts starting with `smtp` get the
//! scripted SMTP server, port 4190 the scripted ManageSieve server, every
//! other host the scripted IMAP server. `STARTTLS` hands the same scripted
//! stream back, standing in for the shell's TLS.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll};

use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};

use crate::managesieve::mock::SieveMock;
use crate::mock::MockStream;
use crate::smtp::mock::SmtpMock;
use crate::{Endpoint, StreamConnector};

#[derive(Debug, Clone)]
pub enum TestStream {
    Imap(MockStream),
    Smtp(SmtpMock),
    Sieve(SieveMock),
}

impl AsyncRead for TestStream {
    fn poll_read(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Imap(s) => Pin::new(s).poll_read(cx, buf),
            Self::Smtp(s) => Pin::new(s).poll_read(cx, buf),
            Self::Sieve(s) => Pin::new(s).poll_read(cx, buf),
        }
    }
}

impl AsyncWrite for TestStream {
    fn poll_write(
        self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        data: &[u8],
    ) -> Poll<io::Result<usize>> {
        match self.get_mut() {
            Self::Imap(s) => Pin::new(s).poll_write(cx, data),
            Self::Smtp(s) => Pin::new(s).poll_write(cx, data),
            Self::Sieve(s) => Pin::new(s).poll_write(cx, data),
        }
    }

    fn poll_flush(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Imap(s) => Pin::new(s).poll_flush(cx),
            Self::Smtp(s) => Pin::new(s).poll_flush(cx),
            Self::Sieve(s) => Pin::new(s).poll_flush(cx),
        }
    }

    fn poll_shutdown(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<io::Result<()>> {
        match self.get_mut() {
            Self::Imap(s) => Pin::new(s).poll_shutdown(cx),
            Self::Smtp(s) => Pin::new(s).poll_shutdown(cx),
            Self::Sieve(s) => Pin::new(s).poll_shutdown(cx),
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct TestConnector {
    pub imap: Option<MockStream>,
    pub smtp: Option<SmtpMock>,
    pub sieve: Option<SieveMock>,
}

impl TestConnector {
    pub fn smtp(mock: SmtpMock) -> Self {
        Self {
            imap: None,
            smtp: Some(mock),
            sieve: None,
        }
    }

    pub fn both(imap: MockStream, smtp: SmtpMock) -> Self {
        Self {
            imap: Some(imap),
            smtp: Some(smtp),
            sieve: None,
        }
    }

    fn open(&self, endpoint: &Endpoint) -> io::Result<TestStream> {
        let refused = || io::Error::from(io::ErrorKind::ConnectionRefused);
        if endpoint.port == crate::managesieve::PORT {
            self.sieve
                .clone()
                .map(TestStream::Sieve)
                .ok_or_else(refused)
        } else if endpoint.host.starts_with("smtp") {
            self.smtp.clone().map(TestStream::Smtp).ok_or_else(refused)
        } else {
            self.imap.clone().map(TestStream::Imap).ok_or_else(refused)
        }
    }
}

impl StreamConnector for TestConnector {
    type Plain = TestStream;
    type Stream = TestStream;

    async fn connect_tls(&self, endpoint: &Endpoint) -> io::Result<TestStream> {
        self.open(endpoint)
    }

    async fn connect_plain(&self, endpoint: &Endpoint) -> io::Result<TestStream> {
        self.open(endpoint)
    }

    async fn start_tls(&self, plain: TestStream, _host: &str) -> io::Result<TestStream> {
        if let TestStream::Sieve(mock) = &plain {
            mock.start_tls();
        }
        Ok(plain)
    }
}

/// A connector whose connections never complete, like a host whose
/// firewall drops the packets to a port instead of refusing them.
#[derive(Debug, Clone, Copy, Default)]
pub struct Blackhole;

impl StreamConnector for Blackhole {
    type Plain = TestStream;
    type Stream = TestStream;

    async fn connect_tls(&self, _endpoint: &Endpoint) -> io::Result<TestStream> {
        std::future::pending().await
    }

    async fn connect_plain(&self, _endpoint: &Endpoint) -> io::Result<TestStream> {
        std::future::pending().await
    }

    async fn start_tls(&self, plain: TestStream, _host: &str) -> io::Result<TestStream> {
        Ok(plain)
    }
}
