//! The `echo` device: replies to every command with the command itself.
//! A stand-in for trying the simulator by hand, and a peer for transport tests.

use std::time::Duration;

use lab_clock::ClockTime;
use lab_transport::line::LineCodec;
use lab_transport_specs::line::LineFormat;

use crate::SimDevice;

/// Echo's line format: NAMUR's framing (a blank, CR and LF after commands and replies; lines framed on LF) with lines
/// of up to 200 bytes, more than the 80 the RCT digital allows, to leave room for other devices' commands.
pub const FORMAT: LineFormat = LineFormat {
    prefix: "",
    args_start: " ",
    args_separator: " ",
    terminator: " \r\n",
    reply_terminator: " \r\n",
    max_len: 200,
    min_gap: Duration::ZERO,
};

/// Replies to every command with the command itself, trimmed.
#[derive(Debug, Default)]
pub struct Echo;

impl SimDevice for Echo {
    type Request = String;
    type Reply = String;
    type Codec = LineCodec;

    fn codec(&self) -> LineCodec {
        LineCodec::device(FORMAT)
    }

    fn step(&mut self, _now: ClockTime) {}

    fn handle(&mut self, command: String) -> Option<String> {
        Some(command)
    }
}
