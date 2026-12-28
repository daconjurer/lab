//! What can be wrong with a command or its reply, whatever the protocol.

use alloc::string::String;
use core::fmt;
use core::ops::RangeInclusive;

/// An argument outside what its command accepts, or an address outside what the protocol has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutOfRange {
    /// The value given.
    pub value: u16,
    /// The values accepted.
    pub range: RangeInclusive<u16>,
}

/// A command the device's spec does not accept.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InvalidCommand {
    /// An unknown command, or one with a missing, extra or non-numeric argument; with the command as text.
    Malformed(String),
    /// A known command whose argument is outside what it accepts.
    OutOfRange(OutOfRange),
}

/// A reply that does not say what its command expects; with the command and the reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MalformedReply(pub String);

impl fmt::Display for OutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} is outside {} to {}",
            self.value,
            self.range.start(),
            self.range.end()
        )
    }
}

impl fmt::Display for InvalidCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Malformed(command) => write!(f, "not a command: {command:?}"),
            Self::OutOfRange(e) => e.fmt(f),
        }
    }
}

impl fmt::Display for MalformedReply {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "malformed reply: {}", self.0)
    }
}

impl core::error::Error for OutOfRange {}
impl core::error::Error for InvalidCommand {}
impl core::error::Error for MalformedReply {}
