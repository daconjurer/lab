//! The transport layer of a driver: it moves a device's messages over its link, and knows nothing of what they mean.
//!
//! One module per kind of transport, each behind no more than the dependencies it needs; a driver uses the one its
//! device speaks, and all of them report failures as a [`TransportError`].
//!
//! - [`line`](mod@line): line-based ASCII, one command and reply line at a time, such as NAMUR.
//!
//! The link is TCP: a device on RS-232 or USB is reached through a serial device server in raw TCP mode.
//! There are no retries, no reconnection and no logging here: failures surface at once, and the device actor that owns
//! the transport reconnects.

#![warn(missing_docs)]

pub mod line;

use std::{fmt, io};

/// Why a transport call failed, whatever the transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    /// The connection or the reply did not come within the timeout; the transport has closed its connection, and a new
    /// one is needed.
    Timeout,
    /// The connection could not be made, was closed or broke, or the transport had already closed it after an earlier
    /// failure (`NotConnected`); a new connection is needed.
    Disconnected(io::ErrorKind),
    /// A reply the transport cannot frame, such as a line that is not ASCII or too long; the transport stays usable.
    Malformed(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => f.write_str("timed out"),
            Self::Disconnected(kind) => write!(f, "disconnected: {kind}"),
            Self::Malformed(why) => write!(f, "malformed reply: {why}"),
        }
    }
}

impl std::error::Error for TransportError {}
