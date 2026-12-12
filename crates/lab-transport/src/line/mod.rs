//! Line-based ASCII: one command line, then at most one reply line.
//!
//! A device's line protocol is data, a [`LineFormat`]; [`LineCodec`] frames lines in that format from either end of the
//! wire, the driver's and the simulator's, and [`LineTransport`] is the client: one long-lived TCP connection to one
//! device, with a timeout, pacing and typed errors.

mod codec;
mod transport;

use std::time::Duration;

pub use codec::{LineCodec, LineError};
pub use transport::LineTransport;

/// One device's line protocol: how a command line is built and ended, how a reply line ends, and how fast commands
/// may follow each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineFormat {
    /// Before every command, such as a pump's address (`/1`); often empty.
    pub prefix: &'static str,
    /// Between the command and its first argument.
    pub args_start: &'static str,
    /// Between two arguments.
    pub args_separator: &'static str,
    /// After every command, such as `"\r\n"`; the device frames commands on its last byte.
    pub terminator: &'static str,
    /// After every reply, such as `"\r\n"`; the client frames replies on its last byte, and surrounding whitespace is
    /// trimmed from every line, so only that byte has to be right.
    pub reply_terminator: &'static str,
    /// Longest line accepted in either direction, not counting the byte that ends it.
    pub max_len: usize,
    /// Shortest pause between the end of one exchange and the next command.
    pub min_gap: Duration,
}

impl LineFormat {
    /// The line for `command` with `args`, without its terminator.
    pub fn command(&self, command: &str, args: &[&str]) -> String {
        let mut line = format!("{}{command}", self.prefix);
        if !args.is_empty() {
            line.push_str(self.args_start);
            line.push_str(&args.join(self.args_separator));
        }
        line
    }
}
