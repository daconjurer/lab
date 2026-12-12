//! Line framing for a [`LineFormat`], from either end of the wire.

use std::{fmt, io, mem};

use bytes::BytesMut;
use tokio_util::codec::{Decoder, Encoder};

use lab_transport_specs::line::LineFormat;

/// Frames lines in one [`LineFormat`]: the client end ([`LineCodec::client`]) writes commands and reads replies, the
/// device end ([`LineCodec::device`], used by the simulator) reads commands and writes replies.
///
/// Decoding splits on the byte that ends an incoming line, trims surrounding whitespace and skips blank lines.
/// A line longer than `max_len` is discarded up to its end, and so is a line that is not ASCII: the client end reports
/// each as an error, once, while the device end skips them silently, as a device ignores input it cannot parse.
/// Encoding appends the outgoing terminator; building the line itself is [`LineFormat::command`]'s job.
#[derive(Debug)]
pub struct LineCodec {
    /// Ends an incoming line.
    end: u8,
    /// Written after every outgoing line.
    terminator: &'static str,
    /// The format's `max_len`: longest line in either direction, not counting the byte that ends it.
    max_len: usize,
    /// Whether a malformed incoming line is an error (client) or skipped (device).
    report: bool,
    /// Inside a line longer than `max_len`, already handled, discarding up to its end.
    discarding: bool,
}

/// Why a line could not be decoded or written.
#[derive(Debug)]
pub enum LineError {
    /// The line was longer than the format's `max_len`; the rest of it is discarded.
    TooLong {
        /// The format's `max_len`.
        max_len: usize,
    },
    /// The line held bytes outside ASCII, shown escaped.
    NotAscii(String),
    /// Reading or writing the stream failed.
    Io(io::Error),
}

impl LineCodec {
    /// The client end: writes commands ended by `terminator`, reads replies ended by `reply_terminator`, and reports
    /// malformed replies.
    pub fn client(format: LineFormat) -> Self {
        Self::new(
            format.reply_terminator,
            format.terminator,
            format.max_len,
            true,
        )
    }

    /// The device end: reads commands ended by `terminator`, writes replies ended by `reply_terminator`, and skips
    /// malformed commands.
    pub fn device(format: LineFormat) -> Self {
        Self::new(
            format.terminator,
            format.reply_terminator,
            format.max_len,
            false,
        )
    }

    fn new(incoming: &str, outgoing: &'static str, max_len: usize, report: bool) -> Self {
        Self {
            // An empty terminator is a malformed format; LF is the common case.
            end: incoming.as_bytes().last().copied().unwrap_or(b'\n'),
            terminator: outgoing,
            max_len,
            report,
            discarding: false,
        }
    }

    /// Reports a malformed line at the client end; the device end carries on.
    fn malformed(&self, error: LineError) -> Result<(), LineError> {
        if self.report { Err(error) } else { Ok(()) }
    }
}

impl Decoder for LineCodec {
    type Item = String;
    type Error = LineError;

    fn decode(&mut self, buf: &mut BytesMut) -> Result<Option<String>, LineError> {
        loop {
            let Some(end) = buf.iter().position(|&b| b == self.end) else {
                if self.discarding || buf.len() > self.max_len {
                    // Every byte waiting belongs to a line that is already too long.
                    buf.clear();
                    if !mem::replace(&mut self.discarding, true) {
                        self.malformed(LineError::TooLong {
                            max_len: self.max_len,
                        })?;
                    }
                }
                return Ok(None);
            };
            let raw = buf.split_to(end + 1);
            let line = &raw[..end];
            if mem::take(&mut self.discarding) {
                // The end of a line reported when it grew too long.
                continue;
            }
            if line.len() > self.max_len {
                self.malformed(LineError::TooLong {
                    max_len: self.max_len,
                })?;
                continue;
            }
            if !line.is_ascii() {
                self.malformed(LineError::NotAscii(line.escape_ascii().to_string()))?;
                continue;
            }
            let line = line.trim_ascii();
            if !line.is_empty() {
                // ASCII, so the conversion is lossless.
                return Ok(Some(String::from_utf8_lossy(line).into_owned()));
            }
        }
    }
}

impl Encoder<String> for LineCodec {
    type Error = LineError;

    fn encode(&mut self, line: String, dst: &mut BytesMut) -> Result<(), LineError> {
        dst.reserve(line.len() + self.terminator.len());
        dst.extend_from_slice(line.as_bytes());
        dst.extend_from_slice(self.terminator.as_bytes());
        Ok(())
    }
}

impl fmt::Display for LineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { max_len } => write!(f, "line longer than {max_len} bytes"),
            Self::NotAscii(line) => write!(f, "line is not ASCII: {line}"),
            Self::Io(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for LineError {}

impl From<io::Error> for LineError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    /// The IKA RCT digital's format, as `lab-drivers` defines it.
    const IKA: LineFormat = LineFormat {
        prefix: "",
        args_start: " ",
        args_separator: " ",
        terminator: " \r\n",
        reply_terminator: " \r\n",
        max_len: 80,
        min_gap: Duration::ZERO,
    };

    /// CR after commands, CR LF after replies, as JULABO circulators use.
    const CR_COMMANDS: LineFormat = LineFormat {
        terminator: "\r",
        reply_terminator: "\r\n",
        min_gap: Duration::from_millis(250),
        ..IKA
    };

    /// CR LF both ways, as Heidolph overhead stirrers use.
    const CR_LF: LineFormat = LineFormat {
        terminator: "\r\n",
        reply_terminator: "\r\n",
        min_gap: Duration::from_millis(100),
        ..IKA
    };

    /// An address prefix and comma-separated arguments, as a Tricontinent pump at address 1 takes.
    const ADDRESSED: LineFormat = LineFormat {
        prefix: "/1",
        args_start: "",
        args_separator: ",",
        terminator: "\r",
        reply_terminator: "\r\n",
        ..IKA
    };

    fn encode(codec: &mut LineCodec, line: String) -> BytesMut {
        let mut buf = BytesMut::new();
        codec.encode(line, &mut buf).expect("encoding cannot fail");
        buf
    }

    /// Decodes every line in `bytes`, stopping at the first error.
    fn decode_all(codec: &mut LineCodec, bytes: &[u8]) -> Result<Vec<String>, String> {
        let mut buf = BytesMut::from(bytes);
        let mut lines = Vec::new();
        while let Some(line) = codec.decode(&mut buf).map_err(|e| e.to_string())? {
            lines.push(line);
        }
        Ok(lines)
    }

    #[test]
    fn builds_and_ends_commands_in_each_format() {
        let cases: [(LineFormat, &str, &[&str], &[u8]); 5] = [
            (IKA, "IN_PV_1", &[], b"IN_PV_1 \r\n"),
            (IKA, "OUT_SP_1", &["80"], b"OUT_SP_1 80 \r\n"),
            (CR_COMMANDS, "out_sp_00", &["25.5"], b"out_sp_00 25.5\r"),
            (CR_LF, "OUT_SP_3", &["300"], b"OUT_SP_3 300\r\n"),
            (ADDRESSED, "A", &["3000", "1"], b"/1A3000,1\r"),
        ];
        for (format, command, args, wire) in cases {
            let line = format.command(command, args);
            assert_eq!(&encode(&mut LineCodec::client(format), line)[..], wire);
        }
    }

    #[test]
    fn decodes_replies_in_each_format_and_trims_them() {
        let cases: [(LineFormat, &[u8], &[&str]); 4] = [
            (IKA, b"25.3 2 \r\nRCT digital\n", &["25.3 2", "RCT digital"]),
            // Either reading of IKA's terminator: "blank CR LF" or 0x20 0x0D 0x20 0x0A.
            (IKA, b"25.3 \r \n", &["25.3"]),
            (CR_COMMANDS, b"25.50\r\n", &["25.50"]),
            (ADDRESSED, b"/0`3000\r\n", &["/0`3000"]),
        ];
        for (format, wire, lines) in cases {
            assert_eq!(
                decode_all(&mut LineCodec::client(format), wire),
                Ok(lines.iter().map(|l| l.to_string()).collect())
            );
        }
    }

    #[test]
    fn the_device_end_frames_commands_on_the_command_terminator() {
        let mut device = LineCodec::device(CR_COMMANDS);
        assert_eq!(
            decode_all(&mut device, b"in_pv_00\rversion\r"),
            Ok(vec!["in_pv_00".into(), "version".into()])
        );
        assert_eq!(&encode(&mut device, "25.50".into())[..], b"25.50\r\n");
    }

    #[test]
    fn waits_for_the_end_of_a_line() {
        let mut codec = LineCodec::client(IKA);
        let mut buf = BytesMut::from(&b"25."[..]);
        assert_eq!(
            codec.decode(&mut buf).expect("a partial line is fine"),
            None
        );
        buf.extend_from_slice(b"3\r\n");
        assert_eq!(
            codec.decode(&mut buf).expect("the line is complete"),
            Some("25.3".into())
        );
    }

    #[test]
    fn skips_blank_lines() {
        assert_eq!(
            decode_all(&mut LineCodec::client(IKA), b"\r\n \n25.3\n"),
            Ok(vec!["25.3".into()])
        );
    }

    #[test]
    fn the_longest_line_is_accepted() {
        let line = "A".repeat(IKA.max_len);
        assert_eq!(
            decode_all(&mut LineCodec::client(IKA), format!("{line}\n").as_bytes()),
            Ok(vec![line])
        );
    }

    #[test]
    fn an_over_long_line_is_reported_once_and_discarded_to_its_end() {
        let mut codec = LineCodec::client(IKA);
        let mut buf = BytesMut::from("B".repeat(IKA.max_len + 1).as_bytes());
        assert!(matches!(
            codec.decode(&mut buf),
            Err(LineError::TooLong { max_len: 80 })
        ));
        assert!(buf.is_empty(), "the waiting bytes are dropped");
        buf.extend_from_slice(b"BBBB\n25.3\n");
        assert_eq!(
            codec
                .decode(&mut buf)
                .expect("the rest is discarded silently"),
            Some("25.3".into())
        );
        // Complete in the buffer at once: reported, and the next line still decodes.
        let mut buf = BytesMut::from(format!("{}\n25.3\n", "B".repeat(200)).as_bytes());
        assert!(matches!(
            codec.decode(&mut buf),
            Err(LineError::TooLong { .. })
        ));
        assert_eq!(
            codec.decode(&mut buf).expect("the next line is fine"),
            Some("25.3".into())
        );
    }

    #[test]
    fn a_line_outside_ascii_is_reported_escaped() {
        let mut codec = LineCodec::client(IKA);
        let mut buf = BytesMut::from(&b"\xfe\x13?\xff~\x00 \r\n25.3\n"[..]);
        let Err(LineError::NotAscii(line)) = codec.decode(&mut buf) else {
            panic!("non-ASCII bytes are an error at the client end");
        };
        assert_eq!(line, r"\xfe\x13?\xff~\x00 \r");
        assert_eq!(
            codec.decode(&mut buf).expect("the next line is fine"),
            Some("25.3".into())
        );
    }

    #[test]
    fn the_device_end_skips_malformed_lines() {
        let too_long = "B".repeat(IKA.max_len * 3);
        assert_eq!(
            decode_all(
                &mut LineCodec::device(IKA),
                format!("{too_long}\n\u{fe}\nIN_PV_1 \r\n").as_bytes()
            ),
            Ok(vec!["IN_PV_1".into()])
        );
    }
}
