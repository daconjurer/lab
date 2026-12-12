//! Commands of line protocols in which a command is a word and its arguments, such as NAMUR: what a device's command
//! table states for each kind of command, and building, checking and parsing commands and their replies from it,
//! written once for every device.
//!
//! A device declares its kinds of command with [`kinds!`](crate::kinds), states each one's [`Spec`] in
//! [`CommandKind::spec`], and uses [`Command`] with its kinds.
//! How a line splits into a word and its arguments is the [`LineFormat`]'s to say; which words exist, where their
//! argument goes, what it accepts and what the device answers is the table's.

use alloc::borrow::Cow;
use alloc::format;
use alloc::string::{String, ToString};
use core::fmt;
use core::ops::RangeInclusive;

use lab_transport_specs::line::LineFormat;

/// A fieldless enum that lists its variants; [`kinds!`](crate::kinds) declares one, so the list cannot miss a variant.
pub trait Variants: Sized + 'static {
    /// Every variant, in the order declared.
    const ALL: &'static [Self];
}

/// A device's kinds of command, each stated once, as data.
pub trait CommandKind: Variants + Copy + Eq + fmt::Debug {
    /// The kind of command as the device's manual states it.
    fn spec(self) -> Spec;
}

/// Declares a fieldless enum of a device's kinds of command, deriving `Debug`, `Clone`, `Copy`, `PartialEq` and `Eq`,
/// and lists its variants in [`Variants::ALL`](crate::line::Variants::ALL).
#[macro_export]
macro_rules! kinds {
    (
        $(#[$meta:meta])*
        $vis:vis enum $name:ident {
            $($(#[$variant_meta:meta])* $variant:ident,)*
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        $vis enum $name {
            $($(#[$variant_meta])* $variant,)*
        }

        impl $crate::line::Variants for $name {
            const ALL: &'static [Self] = &[$(Self::$variant,)*];
        }
    };
}

/// A kind of command as the manual states it: what building, checking and parsing its commands read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Spec {
    /// The command's word, such as `OUT_SP_1`; with a glued argument, the part before it, such as `OUT_WD1@`.
    pub word: &'static str,
    /// The argument it takes, if any.
    pub arg: Option<Arg>,
    /// What the device answers.
    pub reply: Reply,
}

/// Where a command's argument goes, and the whole numbers it accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arg {
    /// After the word, where the line format puts arguments: `OUT_SP_1 80`.
    Separate(RangeInclusive<u16>),
    /// Glued onto the word: `OUT_WD1@60`.
    Glued(RangeInclusive<u16>),
}

/// What the device answers to a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    /// Nothing.
    Nothing,
    /// Text, such as the device's name.
    Text,
    /// A number, in this format.
    Number(NumberFormat),
    /// The argument, echoed back.
    Echo,
}

/// How the device reports a number: `<value> <channel>`, the value to `decimals` places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NumberFormat {
    /// Decimal places.
    pub decimals: usize,
    /// The channel the device names after the value.
    pub channel: u8,
}

/// A command of one of a device's kinds, with its argument.
/// One that exists has an argument exactly when its kind takes one, within what the kind accepts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command<K> {
    /// Which command.
    kind: K,
    /// Its argument, in the device's units.
    arg: Option<u16>,
}

/// An argument outside what its command accepts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OutOfRange {
    /// The argument given.
    pub value: u16,
    /// What the command accepts.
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

impl Reply {
    /// A number reported to `decimals` places, on `channel`.
    pub const fn number(decimals: usize, channel: u8) -> Self {
        Self::Number(NumberFormat { decimals, channel })
    }
}

impl Arg {
    /// The whole numbers the argument accepts.
    pub fn range(self) -> RangeInclusive<u16> {
        match self {
            Self::Separate(range) | Self::Glued(range) => range,
        }
    }
}

impl<K: CommandKind> Command<K> {
    /// The command of `kind` with `arg`, given exactly when the kind takes an argument, within what it accepts.
    pub fn new(kind: K, arg: Option<u16>) -> Result<Self, InvalidCommand> {
        let command = Self { kind, arg };
        match (kind.spec().arg, arg) {
            (None, None) => Ok(command),
            (Some(spec), Some(value)) => {
                let range = spec.range();
                if range.contains(&value) {
                    Ok(command)
                } else {
                    Err(InvalidCommand::OutOfRange(OutOfRange { value, range }))
                }
            }
            _ => Err(InvalidCommand::Malformed(command.text())),
        }
    }

    /// Which command it is.
    pub fn kind(&self) -> K {
        self.kind
    }

    /// Its argument, if its kind takes one.
    pub fn arg(&self) -> Option<u16> {
        self.arg
    }

    /// The command's word and its argument, as [`LineFormat::command`] takes them; a glued argument is part of the
    /// word (`OUT_WD1@60`).
    pub fn wire(&self) -> (Cow<'static, str>, Option<String>) {
        let Spec { word, arg, .. } = self.kind.spec();
        match (arg, self.arg) {
            (Some(Arg::Glued(_)), Some(value)) => (format!("{word}{value}").into(), None),
            (_, arg) => (word.into(), arg.map(|value| value.to_string())),
        }
    }

    /// The command's line in `format`, without its terminator.
    pub fn line(&self, format: &LineFormat) -> String {
        let (word, arg) = self.wire();
        let arg = arg.as_deref();
        format.command(&word, arg.as_slice())
    }

    /// Parses a line in `format` as the device receives it, framed and trimmed: the inverse of [`Command::line`].
    /// The format splits the line into a word and its arguments; the kinds' specs say which command that is.
    pub fn parse(format: &LineFormat, line: &str) -> Result<Self, InvalidCommand> {
        let malformed = || InvalidCommand::Malformed(line.into());
        let (word, args) = format.split(line).ok_or_else(malformed)?;
        let arg = match args[..] {
            [] => None,
            [arg] => Some(arg),
            _ => return Err(malformed()),
        };
        let (kind, value) = K::ALL
            .iter()
            .find_map(|&kind| {
                let spec = kind.spec();
                let value = match (&spec.arg, arg) {
                    (None, None) if word == spec.word => return Some((kind, None)),
                    (Some(Arg::Separate(_)), Some(arg)) if word == spec.word => arg,
                    (Some(Arg::Glued(_)), None) => word.strip_prefix(spec.word)?,
                    _ => return None,
                };
                Some((kind, Some(value.parse().ok()?)))
            })
            .ok_or_else(malformed)?;
        Self::new(kind, value)
    }

    /// The reply the device sends with `value` to a command it answers with a number: `<value> <channel>`, rounded
    /// to what the device reports; `None` for any other command.
    pub fn encode_number(&self, value: f64) -> Option<String> {
        let Reply::Number(NumberFormat { decimals, channel }) = self.kind.spec().reply else {
            return None;
        };
        Some(format!("{value:.decimals$} {channel}"))
    }

    /// The number in a reply to a command the device answers with a number: the reply's first token, a finite
    /// decimal number; anything after it, such as the channel, is ignored.
    pub fn parse_number(&self, reply: &str) -> Result<f64, MalformedReply> {
        let Reply::Number(_) = self.kind.spec().reply else {
            return Err(MalformedReply(format!(
                "{} is not answered with a number",
                self.text()
            )));
        };
        reply
            .split_whitespace()
            .next()
            .and_then(|token| token.parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .ok_or_else(|| MalformedReply(format!("{} replied {reply:?}", self.text())))
    }

    /// The reply the device sends to a command that echoes its argument: the argument alone; `None` for any other
    /// command.
    pub fn encode_echo(&self) -> Option<String> {
        match self.kind.spec().reply {
            Reply::Echo => self.arg.map(|value| value.to_string()),
            _ => None,
        }
    }

    /// Checks a reply to a command that echoes its argument carries it as a whole number, so `600` does not pass for
    /// `60`; any number in the reply that equals the argument will do.
    pub fn parse_echo(&self, reply: &str) -> Result<(), MalformedReply> {
        let echoed = self.kind.spec().reply == Reply::Echo
            && self.arg.is_some_and(|value| {
                reply
                    .split(|c: char| !c.is_ascii_digit())
                    .any(|n| n.parse() == Ok(value))
            });
        if echoed {
            Ok(())
        } else {
            Err(MalformedReply(format!(
                "{} replied {reply:?}, without echoing its argument",
                self.text()
            )))
        }
    }

    /// The command as text for messages: its word and its argument, with a space between them unless glued.
    fn text(&self) -> String {
        match self.wire() {
            (word, Some(arg)) => format!("{word} {arg}"),
            (word, None) => word.into_owned(),
        }
    }
}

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

#[cfg(test)]
mod tests {
    use core::time::Duration;

    use super::*;

    /// A format unlike NAMUR's, so nothing here leans on spaces: an address before every command, and commas between
    /// arguments.
    const FORMAT: LineFormat = LineFormat {
        prefix: "/1",
        args_start: " ",
        args_separator: ",",
        terminator: "\r",
        reply_terminator: "\r\n",
        max_len: 80,
        min_gap: Duration::ZERO,
    };

    kinds! {
        /// One kind of command of each shape.
        enum Toy {
            Reset,
            Speed,
            Timeout,
        }
    }

    impl CommandKind for Toy {
        fn spec(self) -> Spec {
            let (word, arg, reply) = match self {
                Self::Reset => ("Z", None, Reply::Nothing),
                Self::Speed => ("V", Some(Arg::Separate(1..=100)), Reply::number(1, 4)),
                Self::Timeout => ("T=", Some(Arg::Glued(5..=60)), Reply::Echo),
            };
            Spec { word, arg, reply }
        }
    }

    fn command(kind: Toy, arg: Option<u16>) -> Command<Toy> {
        Command::new(kind, arg).expect("a command the toy spec accepts")
    }

    #[test]
    fn kinds_lists_every_variant_in_order() {
        assert_eq!(Toy::ALL, [Toy::Reset, Toy::Speed, Toy::Timeout]);
    }

    #[test]
    fn every_shape_of_command_parses_back_from_its_line() {
        let cases = [
            (Toy::Reset, None, "/1Z"),
            (Toy::Speed, Some(50), "/1V 50"),
            (Toy::Timeout, Some(30), "/1T=30"),
        ];
        for (kind, arg, line) in cases {
            assert_eq!(command(kind, arg).line(&FORMAT), line);
            assert_eq!(
                Command::parse(&FORMAT, line),
                Ok(command(kind, arg)),
                "{line}"
            );
        }
    }

    #[test]
    fn a_command_needs_the_argument_its_kind_takes_within_range() {
        let malformed = |text: &str| Err(InvalidCommand::Malformed(text.into()));
        assert_eq!(Command::new(Toy::Reset, Some(5)), malformed("Z 5"));
        assert_eq!(Command::new(Toy::Speed, None), malformed("V"));
        assert_eq!(Command::new(Toy::Timeout, None), malformed("T="));
        assert_eq!(
            Command::new(Toy::Speed, Some(101)),
            Err(InvalidCommand::OutOfRange(OutOfRange {
                value: 101,
                range: 1..=100
            }))
        );
    }

    #[test]
    fn lines_that_are_not_commands_are_malformed() {
        for line in [
            "V 50",
            "/1V",
            "/1V 50,60",
            "/1Z 5",
            "/1T= 30",
            "/1T=x",
            "/1X",
        ] {
            assert_eq!(
                Command::<Toy>::parse(&FORMAT, line),
                Err(InvalidCommand::Malformed(line.into())),
                "{line:?}"
            );
        }
    }

    #[test]
    fn replies_follow_the_kind() {
        let speed = command(Toy::Speed, Some(50));
        assert_eq!(speed.encode_number(12.34), Some("12.3 4".into()));
        assert_eq!(speed.parse_number("12.3 4"), Ok(12.3));
        assert_eq!(speed.encode_echo(), None);

        let timeout = command(Toy::Timeout, Some(30));
        assert_eq!(timeout.encode_echo(), Some("30".into()));
        assert_eq!(timeout.parse_echo("30"), Ok(()));
        assert_eq!(timeout.encode_number(1.0), None);

        let reset = command(Toy::Reset, None);
        assert_eq!(
            reset.parse_number("1"),
            Err(MalformedReply("Z is not answered with a number".into()))
        );
        assert!(reset.parse_echo("1").is_err());
    }
}
