//! The client end of a line protocol over one long-lived connection.

use std::io;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use std::time::Duration;

use bytes::BytesMut;
use lab_clock::{Clock, ClockTime};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, ReadBuf};
use tokio::net::{TcpStream, ToSocketAddrs};
use tokio_util::codec::{Decoder, Encoder};

use lab_transport_specs::line::LineFormat;

use super::{LineCodec, LineError};
use crate::TransportError;

/// Most unexpected bytes discarded before a command; more means the link is not carrying replies to commands.
const DRAIN_LIMIT: usize = 16 * 1024;

/// One device's connection, speaking its [`LineFormat`]: one command at a time, each reply read within a timeout,
/// commands paced by the format's `min_gap`, with the timeout and the pacing on the run's [`Clock`].
///
/// Before each command the transport discards any bytes already waiting, so a late reply, or an unexpected reply to
/// [`LineTransport::send`], is never read as the answer to the next request.
///
/// After [`TransportError::Timeout`] or [`TransportError::Disconnected`] the stream's state is unknown, so the transport
/// closes it at once: the device server frees its port even if the owner keeps this transport, and every later call
/// fails with `Disconnected(NotConnected)`.
/// Those two errors are the owner's signal to connect again; [`TransportError::Malformed`] leaves the connection usable.
#[derive(Debug)]
pub struct LineTransport<S = TcpStream> {
    /// The connection to the device; `None` once closed after a timeout or a disconnect.
    stream: Option<S>,
    /// The device's line protocol, which builds each command and sets `min_gap`.
    format: LineFormat,
    /// Frames commands and replies in `format`; replaced before each command, so a half-read long line is forgotten.
    codec: LineCodec,
    /// Bytes read but not yet decoded.
    read: BytesMut,
    /// Bounds every exchange, on `clock`.
    timeout: Duration,
    /// The run's clock, for the timeout and the pacing.
    clock: Clock,
    /// When the last exchange ended, for `min_gap`.
    last_exchange: Option<ClockTime>,
}

impl LineTransport<TcpStream> {
    /// Connects to a device within `timeout`, which then bounds every exchange; the timeout and the format's `min_gap`
    /// run on `clock`.
    pub async fn connect_tcp(
        addr: impl ToSocketAddrs,
        format: LineFormat,
        timeout: Duration,
        clock: Clock,
    ) -> Result<Self, TransportError> {
        let stream = clock
            .timeout(timeout, TcpStream::connect(addr))
            .await
            .map_err(|_| TransportError::Timeout)?
            .map_err(disconnected)?;
        // Command lines are small: send each at once rather than wait to fill a segment.
        stream.set_nodelay(true).map_err(disconnected)?;
        Ok(Self::new(stream, format, timeout, clock))
    }
}

impl<S: AsyncRead + AsyncWrite + Unpin> LineTransport<S> {
    fn new(stream: S, format: LineFormat, timeout: Duration, clock: Clock) -> Self {
        Self {
            stream: Some(stream),
            format,
            codec: LineCodec::client(format),
            read: BytesMut::new(),
            timeout,
            clock,
            last_exchange: None,
        }
    }

    /// Sends `command` with `args` and returns the reply line, trimmed.
    pub async fn request(
        &mut self,
        command: &str,
        args: &[&str],
    ) -> Result<String, TransportError> {
        let line = self.format.command(command, args);
        let result = match self.prepare().await {
            Ok(()) => {
                let (clock, timeout) = (self.clock, self.timeout);
                clock
                    .timeout(timeout, async {
                        self.write(line).await?;
                        self.read_line().await
                    })
                    .await
                    .unwrap_or(Err(TransportError::Timeout))
            }
            Err(e) => Err(e),
        };
        self.settle(result)
    }

    /// Sends `command` with `args` and does not wait for a reply.
    pub async fn send(&mut self, command: &str, args: &[&str]) -> Result<(), TransportError> {
        let line = self.format.command(command, args);
        let result = match self.prepare().await {
            Ok(()) => {
                let (clock, timeout) = (self.clock, self.timeout);
                clock
                    .timeout(timeout, self.write(line))
                    .await
                    .unwrap_or(Err(TransportError::Timeout))
            }
            Err(e) => Err(e),
        };
        self.settle(result)
    }

    /// Fails at once if closed, waits out `min_gap`, then discards what is waiting.
    async fn prepare(&mut self) -> Result<(), TransportError> {
        if self.stream.is_none() {
            return Err(closed());
        }
        if let Some(last) = self.last_exchange
            && !self.format.min_gap.is_zero()
        {
            self.clock.sleep_until(last + self.format.min_gap).await;
        }
        self.drain()
    }

    /// Discards decoded-but-unread bytes and whatever the stream can give without waiting.
    fn drain(&mut self) -> Result<(), TransportError> {
        self.read.clear();
        // Forget a too-long line half read: what follows belongs to the next reply.
        self.codec = LineCodec::client(self.format);
        let stream = self.stream.as_mut().ok_or_else(closed)?;
        let mut cx = Context::from_waker(Waker::noop());
        let mut chunk = [0; 1024];
        let mut drained = 0;
        loop {
            let mut buf = ReadBuf::new(&mut chunk);
            match Pin::new(&mut *stream).poll_read(&mut cx, &mut buf) {
                Poll::Pending => return Ok(()),
                Poll::Ready(Ok(())) if buf.filled().is_empty() => {
                    return Err(TransportError::Disconnected(io::ErrorKind::UnexpectedEof));
                }
                Poll::Ready(Ok(())) => drained += buf.filled().len(),
                Poll::Ready(Err(e)) => return Err(disconnected(e)),
            }
            if drained > DRAIN_LIMIT {
                return Err(TransportError::Malformed(format!(
                    "more than {DRAIN_LIMIT} unexpected bytes waiting before a command"
                )));
            }
        }
    }

    async fn write(&mut self, line: String) -> Result<(), TransportError> {
        let mut bytes = BytesMut::new();
        self.codec.encode(line, &mut bytes)?;
        let stream = self.stream.as_mut().ok_or_else(closed)?;
        stream.write_all(&bytes).await.map_err(disconnected)?;
        stream.flush().await.map_err(disconnected)
    }

    async fn read_line(&mut self) -> Result<String, TransportError> {
        loop {
            if let Some(line) = self.codec.decode(&mut self.read)? {
                return Ok(line);
            }
            let stream = self.stream.as_mut().ok_or_else(closed)?;
            match stream.read_buf(&mut self.read).await {
                Ok(0) => return Err(TransportError::Disconnected(io::ErrorKind::UnexpectedEof)),
                Ok(_) => {}
                Err(e) => return Err(disconnected(e)),
            }
        }
    }

    /// Ends an exchange: closes the stream if its state is now unknown, and starts the `min_gap`.
    fn settle<T>(&mut self, result: Result<T, TransportError>) -> Result<T, TransportError> {
        if matches!(
            result,
            Err(TransportError::Timeout | TransportError::Disconnected(_))
        ) {
            // Dropping the stream closes the connection, which frees the device server's port.
            self.stream = None;
        }
        self.last_exchange = Some(self.clock.now());
        result
    }
}

/// What every call on a closed transport fails with.
fn closed() -> TransportError {
    TransportError::Disconnected(io::ErrorKind::NotConnected)
}

fn disconnected(e: io::Error) -> TransportError {
    TransportError::Disconnected(e.kind())
}

impl From<LineError> for TransportError {
    fn from(e: LineError) -> Self {
        match e {
            LineError::Io(e) => disconnected(e),
            malformed => Self::Malformed(malformed.to_string()),
        }
    }
}

#[cfg(test)]
mod tests {
    use tokio::io::{DuplexStream, duplex};

    use super::*;

    const FORMAT: LineFormat = LineFormat {
        prefix: "",
        args_start: " ",
        args_separator: " ",
        terminator: " \r\n",
        reply_terminator: " \r\n",
        max_len: 80,
        min_gap: Duration::ZERO,
    };
    const TIMEOUT: Duration = Duration::from_secs(1);

    /// A transport on an in-memory stream, and the device's end of it.
    fn transport(format: LineFormat) -> (LineTransport<DuplexStream>, DuplexStream) {
        let (client, device) = duplex(64 * 1024);
        let transport = LineTransport::new(client, format, TIMEOUT, Clock::real());
        (transport, device)
    }

    /// Reads whatever the client wrote so far, without waiting.
    fn written(device: &mut DuplexStream) -> Vec<u8> {
        let mut cx = Context::from_waker(Waker::noop());
        let mut chunk = [0; 1024];
        let mut buf = ReadBuf::new(&mut chunk);
        match Pin::new(device).poll_read(&mut cx, &mut buf) {
            Poll::Ready(Ok(())) => buf.filled().to_vec(),
            Poll::Ready(Err(e)) => panic!("{e}"),
            Poll::Pending => Vec::new(),
        }
    }

    #[tokio::test]
    async fn discards_stale_bytes_before_a_command() {
        let (mut transport, mut device) = transport(FORMAT);
        device
            .write_all(b"late reply \r\nand a half")
            .await
            .expect("the stale bytes are written");
        let request = transport.request("IN_PV_1", &[]);
        let reply = async {
            let mut command = [0; 10];
            device
                .read_exact(&mut command)
                .await
                .expect("the command arrives");
            assert_eq!(&command, b"IN_PV_1 \r\n");
            device
                .write_all(b"25.3 2 \r\n")
                .await
                .expect("the reply is written");
        };
        let (result, ()) = tokio::join!(request, reply);
        assert_eq!(result, Ok("25.3 2".into()));
    }

    #[tokio::test]
    async fn too_many_stale_bytes_are_malformed_but_not_fatal() {
        let (mut transport, mut device) = transport(FORMAT);
        device
            .write_all(&[b'x'; DRAIN_LIMIT + 1])
            .await
            .expect("the stale bytes are written");
        assert!(matches!(
            transport.send("START_1", &[]).await,
            Err(TransportError::Malformed(_))
        ));
        assert_eq!(written(&mut device), b"", "nothing is sent");
        assert_eq!(transport.send("START_1", &[]).await, Ok(()));
        assert_eq!(written(&mut device), b"START_1 \r\n");
    }

    #[tokio::test]
    async fn a_closed_stream_is_found_before_writing() {
        let (mut transport, device) = transport(FORMAT);
        drop(device);
        assert_eq!(
            transport.send("START_1", &[]).await,
            Err(TransportError::Disconnected(io::ErrorKind::UnexpectedEof))
        );
    }

    /// Verifies: line_transport.lost_link
    #[tokio::test(start_paused = true)]
    async fn a_timeout_closes_the_connection() {
        let (mut transport, mut device) = transport(FORMAT);
        assert_eq!(
            transport.request("IN_PV_1", &[]).await,
            Err(TransportError::Timeout)
        );
        let mut command = [0; 10];
        device
            .read_exact(&mut command)
            .await
            .expect("the command arrived before the timeout");
        // The device's end reads end of stream: the connection is closed, not just abandoned.
        let mut rest = [0; 16];
        assert_eq!(
            device.read(&mut rest).await.expect("the device end reads"),
            0
        );
        for _ in 0..2 {
            assert_eq!(
                transport.request("IN_PV_1", &[]).await,
                Err(TransportError::Disconnected(io::ErrorKind::NotConnected))
            );
        }
    }

    #[tokio::test(start_paused = true)]
    async fn commands_are_paced_by_the_min_gap_on_the_clock() {
        let gap = Duration::from_millis(250);
        let (mut transport, mut device) = transport(LineFormat {
            min_gap: gap,
            ..FORMAT
        });
        transport
            .send("START_1", &[])
            .await
            .expect("the first command is sent");
        let first = transport.clock.now();
        transport
            .send("START_4", &[])
            .await
            .expect("the second command is sent");
        assert!(transport.clock.now() - first >= gap);
        assert_eq!(written(&mut device), b"START_1 \r\nSTART_4 \r\n");
    }
}
