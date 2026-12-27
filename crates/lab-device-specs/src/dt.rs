//! The Data Terminal (DT) protocol that syringe pumps speak: commands chained on one line, each a word with its
//! arguments glued on, and replies that all carry a status byte.
//!
//! This is a protocol, which the line transport carries; [`namur`](crate::namur) is another.
//! A device declares its kinds of command with [`variants!`](macro@crate::variants), states each one's [`Spec`] in
//! [`CommandTable::spec`], and uses [`Command`] and [`Line`] with its kinds.
//! A line is `/`, the pump's address, one or more commands, and CR; what ends and precedes it is the `LineFormat`'s,
//! which [`format`](fn@format) gives.
//! A [`Reply`] is `/0`, a [`Status`] character, the data, and ETX, then CR LF.
//!
//! The protocol follows Tricontinent's "C-Series Product Manual", 8694-12 H, chapter 5 ("Status and error codes") and
//! chapter 9 ("Data Terminal (DT) protocol", "Pump addressing scheme").

use alloc::format;
use alloc::string::{String, ToString};
use alloc::vec::Vec;
use core::fmt;
use core::ops::RangeInclusive;
use core::time::Duration;

use lab_transport_specs::line::LineFormat;

use crate::command::{InvalidCommand, MalformedReply, OutOfRange};
use crate::variants;
use crate::variants::Variants;

/// Runs the commands before it on the line; without it the pump only stores them.
const RUN: &str = "R";
/// What every reply starts with: the start character and the host's address.
const REPLY_START: &str = "/0";
/// Ends a reply's data.
const ETX: char = '\u{3}';

/// The line prefix of each address, from 1: the start character and the address, one character from `1` to `?`.
const PREFIXES: [&str; 15] = [
    "/1", "/2", "/3", "/4", "/5", "/6", "/7", "/8", "/9", "/:", "/;", "/<", "/=", "/>", "/?",
];

/// The address of one pump on an RS-232 or RS-485 line, from 1 to 15: one more than its address switch shows.
///
/// The range is the protocol's, whatever the pump: an address is one character, and those after `?` address several
/// pumps at once, which `lab` does not use, since such a line cannot be answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address {
    /// What every line to the pump starts with, which stands for the address.
    prefix: &'static str,
}

impl Address {
    /// Address 1: the pump's address switch at 0.
    pub const FIRST: Self = Self { prefix: "/1" };

    /// The address numbered `number`, within 1 to 15.
    pub fn new(number: u8) -> Result<Self, OutOfRange> {
        usize::from(number)
            .checked_sub(1)
            .and_then(|index| PREFIXES.get(index))
            .map(|prefix| Self { prefix })
            .ok_or(OutOfRange {
                value: number.into(),
                range: 1..=15,
            })
    }
}

/// The line format of the pump at `address`, which takes lines of up to `max_len` characters and needs `min_gap` between
/// a reply and the next command: those two are the pump's, and the rest is the protocol's.
pub const fn format(address: Address, max_len: usize, min_gap: Duration) -> LineFormat {
    LineFormat {
        prefix: address.prefix,
        args_start: "",
        args_separator: ",",
        terminator: "\r",
        reply_terminator: "\r\n",
        max_len,
        min_gap,
    }
}

/// A device's kinds of command, each stated once, as data.
pub trait CommandTable: Variants + Copy + Eq + fmt::Debug {
    /// The kind of command as the device's manual states it.
    fn spec(self) -> Spec;
}

/// A kind of command as the manual states it: what building, checking and parsing its commands read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// The command's word, such as `A` or `?19`.
    pub word: &'static str,
    /// What each of its arguments accepts, in order; a command always carries all of them.
    pub args: &'static [RangeInclusive<u16>],
    /// How the pump carries it out.
    pub execution: Execution,
    /// The data its reply carries, besides the status.
    pub data: Data,
}

/// How the pump carries out a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Execution {
    /// Once the line's closing `R` arrives, after the commands before it on the line; the pump is busy until the last
    /// one ends, and refuses the whole line if it is busy already.
    Run,
    /// At once and alone on its line, whether or not the pump is busy: reports and the stop.
    /// Never sent with an `R`, which would run what a stop left unfinished.
    Immediate,
}

/// The data in a command's reply.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Data {
    /// None: the status is the whole reply.
    Nothing,
    /// A whole number within this range.
    Number(RangeInclusive<u16>),
    /// Text, such as the firmware's version.
    Text,
}

/// A command of one of a device's kinds, with its arguments.
/// One that exists has the arguments its kind takes, each within what the kind accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Command<K> {
    /// Which command.
    kind: K,
    /// Its arguments, in the device's units.
    args: Vec<u16>,
}

impl<K: CommandTable> Command<K> {
    /// The command of `kind` with `args`, as many as the kind takes, each within what it accepts.
    pub fn new(kind: K, args: &[u16]) -> Result<Self, InvalidCommand> {
        let command = Self {
            kind,
            args: args.into(),
        };
        let ranges = kind.spec().args;
        if ranges.len() != args.len() {
            return Err(InvalidCommand::Malformed(command.text()));
        }
        for (range, &value) in ranges.iter().zip(args) {
            if !range.contains(&value) {
                let range = range.clone();
                return Err(InvalidCommand::OutOfRange(OutOfRange { value, range }));
            }
        }
        Ok(command)
    }

    /// Which command it is.
    pub fn kind(&self) -> K {
        self.kind
    }

    /// Its arguments, as many as its kind takes.
    pub fn args(&self) -> &[u16] {
        &self.args
    }

    /// The number in the reply to a command answered with one: digits only, within what the kind's spec says.
    /// It does not look at the reply's status, whose error is the caller's to check first.
    pub fn parse_number(&self, reply: &Reply) -> Result<u16, MalformedReply> {
        let Data::Number(range) = self.kind.spec().data else {
            return Err(MalformedReply(format!(
                "{} is not answered with a number",
                self.text()
            )));
        };
        reply
            .data
            .parse()
            .ok()
            .filter(|value| range.contains(value))
            .ok_or_else(|| MalformedReply(format!("{} replied {:?}", self.text(), reply.data)))
    }

    /// The word with its arguments glued on, separated by commas: `Z0,1,6`.
    fn text(&self) -> String {
        let args: Vec<_> = self.args.iter().map(u16::to_string).collect();
        format!("{}{}", self.kind.spec().word, args.join(","))
    }
}

/// The commands of one line, which the pump takes or refuses together: one or more to [run](Execution::Run) in order,
/// or a single [immediate](Execution::Immediate) one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Line<K>(Vec<Command<K>>);

impl<K: CommandTable> Line<K> {
    /// The line of `commands`; fails for none, and for an immediate command with any other.
    pub fn new(commands: Vec<Command<K>>) -> Result<Self, InvalidCommand> {
        let line = Self(commands);
        let alone = line.0.len() == 1;
        if alone || (!line.0.is_empty() && line.runs()) {
            Ok(line)
        } else {
            Err(InvalidCommand::Malformed(line.text()))
        }
    }

    /// The commands, in the order the pump carries them out.
    pub fn commands(&self) -> &[Command<K>] {
        &self.0
    }

    /// The commands as sent, with the closing `R` if they need one, and without the format's prefix and terminator:
    /// `V1000A1500R`.
    pub fn text(&self) -> String {
        let mut text: String = self.0.iter().map(Command::text).collect();
        if self.runs() {
            text.push_str(RUN);
        }
        text
    }

    /// Parses a line in `format` as the pump receives it, framed and trimmed: the inverse of [`Line::text`] with the
    /// format's prefix.
    /// Stricter than the pump, which fills in missing arguments and stores a line without its `R`: both are malformed
    /// here, since [`Line`] never sends them.
    pub fn parse(format: &LineFormat, line: &str) -> Result<Self, InvalidCommand> {
        let malformed = || InvalidCommand::Malformed(line.into());
        let text = line.strip_prefix(format.prefix).ok_or_else(malformed)?;
        let of = |execution| {
            K::ALL
                .iter()
                .copied()
                .filter(move |kind| kind.spec().execution == execution)
        };
        // Matched whole, so `?` does not pass for the start of `?6`.
        if let Some(kind) = of(Execution::Immediate).find(|kind| kind.spec().word == text) {
            return Self::new(Vec::from([Command::new(kind, &[])?]));
        }
        let mut rest = text.strip_suffix(RUN).ok_or_else(malformed)?;
        let mut commands = Vec::new();
        while !rest.is_empty() {
            let (kind, after) = of(Execution::Run)
                .find_map(|kind| Some((kind, rest.strip_prefix(kind.spec().word)?)))
                .ok_or_else(malformed)?;
            let end = after
                .find(|c: char| !c.is_ascii_digit() && c != ',')
                .unwrap_or(after.len());
            let (args, next) = after.split_at(end);
            let args = match args {
                "" => Vec::new(),
                args => args
                    .split(',')
                    .map(|arg| arg.parse().map_err(|_| malformed()))
                    .collect::<Result<_, _>>()?,
            };
            commands.push(Command::new(kind, &args)?);
            rest = next;
        }
        Self::new(commands)
    }

    /// Whether the line runs its commands, and so ends with `R`.
    pub fn runs(&self) -> bool {
        self.0
            .iter()
            .all(|command| command.kind.spec().execution == Execution::Run)
    }
}

variants! {
    /// What went wrong, as a reply's status says; the manual gives each a code.
    pub enum ErrorCode {
        /// 1: initialising failed, or the pump was told to move after an overload.
        InitializationFailure,
        /// 2: a command the pump does not know.
        InvalidCommand,
        /// 3: an argument the command does not accept.
        InvalidOperand,
        /// 4: a wrong checksum, which only the pump's other serial protocol sends.
        InvalidChecksum,
        /// 6: faulty data in the pump's memory.
        EepromFailure,
        /// 7: the pump was told to move before it was initialised.
        NotInitialized,
        /// 8: the CAN bus failed.
        CanBusFailure,
        /// 9: the plunger was blocked; it moves again only after initialising.
        PlungerOverload,
        /// 10: the valve was blocked; it moves again only after initialising.
        ValveOverload,
        /// 11: the valve's position does not let the plunger move.
        PlungerMoveNotAllowed,
        /// 15: a command that the busy pump ignored, or a line too long for it.
        CommandOverflow,
    }
}

impl ErrorCode {
    /// The manual's code.
    pub fn code(self) -> u8 {
        match self {
            Self::InitializationFailure => 1,
            Self::InvalidCommand => 2,
            Self::InvalidOperand => 3,
            Self::InvalidChecksum => 4,
            Self::EepromFailure => 6,
            Self::NotInitialized => 7,
            Self::CanBusFailure => 8,
            Self::PlungerOverload => 9,
            Self::ValveOverload => 10,
            Self::PlungerMoveNotAllowed => 11,
            Self::CommandOverflow => 15,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self {
            Self::InitializationFailure => "initialization failure",
            Self::InvalidCommand => "invalid command",
            Self::InvalidOperand => "invalid operand",
            Self::InvalidChecksum => "invalid checksum",
            Self::EepromFailure => "EEPROM failure",
            Self::NotInitialized => "device not initialized",
            Self::CanBusFailure => "CAN bus failure",
            Self::PlungerOverload => "plunger overload",
            Self::ValveOverload => "valve overload",
            Self::PlungerMoveNotAllowed => "plunger move not allowed",
            Self::CommandOverflow => "command overflow",
        };
        write!(f, "{what} (error {})", self.code())
    }
}

/// The status every reply carries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    /// Whether the pump is carrying out commands; to be trusted only in the reply to the status query (`Q`).
    pub busy: bool,
    /// The error, if any; to be trusted in every reply.
    pub error: Option<ErrorCode>,
}

impl Status {
    /// Bits 7, 6 and 4 of the status byte, which are always `01.0`.
    const FIXED_MASK: u8 = 0b1101_0000;
    /// What those bits hold.
    const FIXED: u8 = 0b0100_0000;
    /// Bit 5: set when the pump is idle.
    const IDLE: u8 = 0b0010_0000;
    /// Bits 0 to 3: the error's code, 0 for none.
    const ERROR_MASK: u8 = 0b0000_1111;

    /// The status byte.
    fn byte(self) -> u8 {
        let idle = if self.busy { 0 } else { Self::IDLE };
        Self::FIXED | idle | self.error.map_or(0, ErrorCode::code)
    }

    /// The status a byte says; `None` for one that is not a status, or whose error the manual does not list.
    fn from_byte(byte: u8) -> Option<Self> {
        if byte & Self::FIXED_MASK != Self::FIXED {
            return None;
        }
        let error = match byte & Self::ERROR_MASK {
            0 => None,
            code => Some(*ErrorCode::ALL.iter().find(|error| error.code() == code)?),
        };
        let busy = byte & Self::IDLE == 0;
        Some(Self { busy, error })
    }
}

/// The pump's answer to a line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reply {
    /// The pump's status.
    pub status: Status,
    /// The data, empty for a command answered with its status alone.
    pub data: String,
}

impl Reply {
    /// The reply's line, without the format's terminator.
    pub fn line(&self) -> String {
        let status = char::from(self.status.byte());
        format!("{REPLY_START}{status}{}{ETX}", self.data)
    }

    /// Parses a reply line, framed and trimmed: the inverse of [`Reply::line`].
    /// The ETX is required: a line without it was cut short, and its number could be a shorter one.
    pub fn parse(line: &str) -> Result<Self, MalformedReply> {
        let parse = || {
            let body = line.strip_prefix(REPLY_START)?.strip_suffix(ETX)?;
            let status = body.chars().next()?;
            Some(Self {
                status: Status::from_byte(u8::try_from(status).ok()?)?,
                data: body.get(status.len_utf8()..)?.into(),
            })
        };
        parse().ok_or_else(|| MalformedReply(format!("not a DT reply: {line:?}")))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FORMAT: LineFormat = format(Address::FIRST, 255, Duration::ZERO);

    variants! {
        /// Commands of each shape, two of them with words that start alike.
        enum Toy {
            Home,
            Speed,
            Stop,
            Position,
            Port,
        }
    }

    impl CommandTable for Toy {
        fn spec(self) -> Spec {
            use Execution::{Immediate, Run};
            let (word, args, execution, data): (_, &'static [RangeInclusive<u16>], _, _) =
                match self {
                    Self::Home => ("Z", &[0..=2, 1..=6], Run, Data::Nothing),
                    Self::Speed => ("V", &[1..=100], Run, Data::Nothing),
                    Self::Stop => ("T", &[], Immediate, Data::Nothing),
                    Self::Position => ("?", &[], Immediate, Data::Number(0..=3000)),
                    Self::Port => ("?6", &[], Immediate, Data::Number(1..=6)),
                };
            Spec {
                word,
                args,
                execution,
                data,
            }
        }
    }

    fn command(kind: Toy, args: &[u16]) -> Command<Toy> {
        Command::new(kind, args).expect("a command the toy spec accepts")
    }

    fn reply(data: &str) -> Reply {
        let status = Status {
            busy: false,
            error: None,
        };
        Reply {
            status,
            data: data.into(),
        }
    }

    #[test]
    fn lines_parse_back_from_their_text() {
        let cases = [
            (
                [command(Toy::Speed, &[50]), command(Toy::Home, &[0, 6])].to_vec(),
                "V50Z0,6R",
            ),
            ([command(Toy::Speed, &[7])].to_vec(), "V7R"),
            ([command(Toy::Stop, &[])].to_vec(), "T"),
            ([command(Toy::Position, &[])].to_vec(), "?"),
            ([command(Toy::Port, &[])].to_vec(), "?6"),
        ];
        for (commands, text) in cases {
            let line = Line::new(commands).expect("a line");
            assert_eq!(line.text(), text);
            assert_eq!(Line::parse(&FORMAT, &format!("/1{text}")), Ok(line));
        }
    }

    #[test]
    fn an_immediate_command_is_alone_on_its_line() {
        for commands in [
            Vec::new(),
            [command(Toy::Speed, &[50]), command(Toy::Stop, &[])].to_vec(),
            [command(Toy::Stop, &[]), command(Toy::Position, &[])].to_vec(),
        ] {
            assert!(
                matches!(
                    Line::new(commands.clone()),
                    Err(InvalidCommand::Malformed(_))
                ),
                "{commands:?}"
            );
        }
    }

    #[test]
    fn a_command_needs_the_arguments_its_kind_takes_each_within_range() {
        let malformed = |text: &str| Err(InvalidCommand::Malformed(text.into()));
        assert_eq!(Command::new(Toy::Home, &[0]), malformed("Z0"));
        assert_eq!(Command::new(Toy::Stop, &[1]), malformed("T1"));
        assert_eq!(
            Command::new(Toy::Home, &[0, 7]),
            Err(InvalidCommand::OutOfRange(OutOfRange {
                value: 7,
                range: 1..=6
            }))
        );
    }

    #[test]
    fn lines_that_are_not_commands_are_malformed() {
        for line in [
            "",
            "/1",
            "/1R",
            "/2T",
            "T",
            "/1TR",
            "/1?6R",
            "/1V50",
            "/1VR",
            "/1V50,R",
            "/1Z0R",
            "/1X5R",
            "/1V50TR",
            "/1V-5R",
            "/1V 50R",
            "/1V70000R",
            "/1V50RR",
        ] {
            assert_eq!(
                Line::<Toy>::parse(&FORMAT, line)
                    .map_err(|e| matches!(e, InvalidCommand::Malformed(_))),
                Err(true),
                "{line:?}"
            );
        }
        assert!(matches!(
            Line::<Toy>::parse(&FORMAT, "/1V50Z0,7R"),
            Err(InvalidCommand::OutOfRange(_))
        ));
    }

    #[test]
    fn every_status_is_the_manuals_character_and_parses_back() {
        // The manual's table 5-9, busy then idle.
        let cases = [
            (None, '@', '`'),
            (Some(ErrorCode::InitializationFailure), 'A', 'a'),
            (Some(ErrorCode::InvalidCommand), 'B', 'b'),
            (Some(ErrorCode::InvalidOperand), 'C', 'c'),
            (Some(ErrorCode::InvalidChecksum), 'D', 'd'),
            (Some(ErrorCode::EepromFailure), 'F', 'f'),
            (Some(ErrorCode::NotInitialized), 'G', 'g'),
            (Some(ErrorCode::CanBusFailure), 'H', 'h'),
            (Some(ErrorCode::PlungerOverload), 'I', 'i'),
            (Some(ErrorCode::ValveOverload), 'J', 'j'),
            (Some(ErrorCode::PlungerMoveNotAllowed), 'K', 'k'),
            (Some(ErrorCode::CommandOverflow), 'O', 'o'),
        ];
        assert_eq!(cases.len(), ErrorCode::ALL.len() + 1);
        for (error, busy, idle) in cases {
            for (busy, character) in [(true, busy), (false, idle)] {
                let reply = Reply {
                    status: Status { busy, error },
                    data: "1500".into(),
                };
                let line = format!("/0{character}1500\u{3}");
                assert_eq!(reply.line(), line);
                assert_eq!(Reply::parse(&line), Ok(reply));
            }
        }
    }

    #[test]
    fn lines_that_are_not_replies_are_malformed() {
        for line in [
            "",
            "/0",
            "/0\u{3}",
            // Cut short, so 1500 could have been 15000.
            "/0`1500",
            "/1`1500\u{3}",
            "`1500\u{3}",
            // Not status bytes, then the codes the manual leaves out.
            "/01500\u{3}",
            "/0p\u{3}",
            "/0é\u{3}",
            "/0e\u{3}",
            "/0l\u{3}",
        ] {
            assert!(Reply::parse(line).is_err(), "{line:?}");
        }
    }

    #[test]
    fn numbers_are_read_within_what_the_spec_says() {
        let position = command(Toy::Position, &[]);
        assert_eq!(position.parse_number(&reply("0")), Ok(0));
        assert_eq!(position.parse_number(&reply("3000")), Ok(3000));
        for data in ["", "3001", "-1", "12.5", "i"] {
            assert_eq!(
                position.parse_number(&reply(data)),
                Err(MalformedReply(format!("? replied {data:?}")))
            );
        }
        assert_eq!(
            command(Toy::Stop, &[]).parse_number(&reply("1")),
            Err(MalformedReply("T is not answered with a number".into()))
        );
    }

    #[test]
    fn addresses_go_from_1_to_15() {
        for (number, prefix) in [(1, "/1"), (10, "/:"), (15, "/?")] {
            assert_eq!(Address::new(number), Ok(Address { prefix }));
        }
        assert_eq!(Address::new(1), Ok(Address::FIRST));
        for number in [0, 16] {
            assert_eq!(
                Address::new(number),
                Err(OutOfRange {
                    value: number.into(),
                    range: 1..=15
                })
            );
        }
    }
}
