//! The Tricontinent C3000MP syringe pump with its 6-way distribution valve: the DT protocol over its RS-232 or RS-485
//! port.
//!
//! The commands, ranges and line format follow Tricontinent's "C-Series Product Manual", 8694-12 H, chapter 5
//! ("Operating instructions") and chapter 9 ("Data Terminal (DT) protocol", "OEM and DT timing and polling
//! guidelines").
//!
//! What the manual says that a command's own line does not show:
//!
//! - positions and velocities depend on the increment mode, and this spec's are normal mode's (`N0`), which the pump
//!   powers up in; `Z` keeps the mode, and the manual recommends initialising in this one;
//! - velocity counts half increments: see [`VELOCITY_PER_INCREMENT`];
//! - `Z` resets the top velocity to [its default](DEFAULT_TOP_VELOCITY), so a line that moves the plunger sets its own (`V1000A1500R`);
//! - `V` alone, while the plunger moves, changes that move's velocity only;
//! - ports are numbered clockwise after `Z`.
//!
//! Relative and "not busy" moves (`P`, `D`, `a`, `p`, `d`), the micro-increment modes (`N1`, `N2`), the ramp settings
//! (`v`, `c`, `L`), `Y`, `W` and `w`, loops and stored programs are in the manual but not here: `lab` does not use
//! them.

use core::ops::RangeInclusive;
use core::time::Duration;

use lab_transport_specs::line::LineFormat;

use crate::dt::{self, Address, CommandTable, Data, Execution, Spec};
use crate::variants;

/// The line format of the pump at `address`.
/// Its command buffer holds 255 characters, and the manual asks for at least 10 ms between a reply and the next
/// command, and recommends the 50 ms used here.
pub fn format(address: Address) -> LineFormat {
    dt::format(address, 255, Duration::from_millis(50))
}

/// Increments in the plunger's full stroke, which moves the syringe's whole volume.
pub const STROKE: u16 = 3000;
/// Plunger positions `A` accepts and `?` reports, in increments: 0 is empty and [`STROKE`] full.
pub const POSITION: RangeInclusive<u16> = 0..=STROKE;
/// Top velocities `V` accepts, in half increments per second.
pub const TOP_VELOCITY: RangeInclusive<u16> = 1..=6000;
/// Those `V` accepts while the pump is busy, for the current move only.
pub const TOP_VELOCITY_WHILE_BUSY: RangeInclusive<u16> = 1..=2000;
/// The top velocity at power-up and after `Z`, in half increments per second.
pub const DEFAULT_TOP_VELOCITY: u16 = 1400;
/// What `V` counts for each increment per second: the manual's "Calculating flow rates" gives velocity twice the
/// resolution of position, so `V6000` moves 3000 increments, a full stroke, in 1 s.
/// A fast stroke takes longer than that, since the plunger speeds up and slows down: the manual's table of defined
/// speeds gives 1.25 s at 6000, 3.03 s for the formula's 3 s at 2000, and the formula's 6 s at 1000.
pub const VELOCITY_PER_INCREMENT: u16 = 2;
/// The valve's ports; its other connection is the syringe.
pub const PORT: RangeInclusive<u16> = 1..=6;
/// How `Z` drives the plunger: 0 at full force, for syringes of 1 mL and larger; 1 at half, for 250 and 500 µL; 2 at a
/// third, for 50 and 100 µL; 3, 4 and 10 to 40 at full force and other speeds.
pub const DRIVE: RangeInclusive<u16> = 0..=40;
/// What `?76` starts with when the pump is set up for the 6-way distribution valve.
pub const VALVE_TYPE: &str = "6WD";

variants! {
    /// One kind of command the C3000MP accepts; arguments are plain numbers in the device's units.
    pub enum CommandKind {
        /// `N0`: normal increment mode, which this spec's positions and velocities are in.
        SetNormalIncrements,
        /// `Z<drive>,<in>,<out>`: initialises the valve and the plunger, which pushes the syringe's liquid out through
        /// the output port; [`DRIVE`], then two of [`PORT`].
        Initialize,
        /// `I<port>`: turns the valve clockwise to a port within [`PORT`].
        TurnClockwise,
        /// `O<port>`: turns the valve counterclockwise to a port within [`PORT`].
        TurnCounterclockwise,
        /// `V<velocity>`: sets the plunger's top velocity, in half increments per second within [`TOP_VELOCITY`].
        SetTopVelocity,
        /// `A<position>`: moves the plunger to a position, in increments within [`POSITION`].
        MoveTo,
        /// `T`: stops the plunger at once; a valve that is turning finishes its turn.
        Stop,
        /// `Q`: the status alone; the only reply whose busy flag can be trusted.
        Status,
        /// `?`: the plunger's position, in increments.
        Position,
        /// `?6`: the port the valve is at.
        Port,
        /// `?19`: whether the pump has been initialised, 1 for yes.
        Initialized,
        /// `?23`: the firmware's version, as `C3000MP: MMDDYY`.
        Firmware,
        /// `?76`: the valve's type and the port settings, as `6WD/9600/100K`; see [`VALVE_TYPE`].
        Configuration,
    }
}

/// A C3000MP command: a [`CommandKind`] and its arguments.
pub type Command = dt::Command<CommandKind>;
/// A line of C3000MP commands.
pub type Line = dt::Line<CommandKind>;

impl CommandTable for CommandKind {
    fn spec(self) -> Spec {
        use Data::{Nothing, Number, Text};
        use Execution::{Immediate, Run};
        let (word, args, execution, data): (_, &'static [RangeInclusive<u16>], _, _) = match self {
            // One of the mode command's three arguments, stated as its own word since the others are not used.
            Self::SetNormalIncrements => ("N0", &[], Run, Nothing),
            Self::Initialize => ("Z", &[DRIVE, PORT, PORT], Run, Nothing),
            Self::TurnClockwise => ("I", &[PORT], Run, Nothing),
            Self::TurnCounterclockwise => ("O", &[PORT], Run, Nothing),
            Self::SetTopVelocity => ("V", &[TOP_VELOCITY], Run, Nothing),
            Self::MoveTo => ("A", &[POSITION], Run, Nothing),
            Self::Stop => ("T", &[], Immediate, Nothing),
            Self::Status => ("Q", &[], Immediate, Nothing),
            Self::Position => ("?", &[], Immediate, Number(POSITION)),
            Self::Port => ("?6", &[], Immediate, Number(PORT)),
            Self::Initialized => ("?19", &[], Immediate, Number(0..=1)),
            Self::Firmware => ("?23", &[], Immediate, Text),
            Self::Configuration => ("?76", &[], Immediate, Text),
        };
        Spec {
            word,
            args,
            execution,
            data,
        }
    }
}

#[cfg(test)]
mod tests {
    use alloc::format as text;
    use alloc::vec::Vec;

    use super::*;
    use crate::command::{InvalidCommand, OutOfRange};
    use crate::variants::Variants;

    /// A kind of command and its arguments.
    type Part<'a> = (CommandKind, &'a [u16]);

    fn address(number: u8) -> Address {
        Address::new(number).expect("an address the protocol has")
    }

    fn line(commands: &[Part]) -> Line {
        let commands = commands
            .iter()
            .map(|(kind, args)| Command::new(*kind, args).expect("a command the spec accepts"))
            .collect();
        Line::new(commands).expect("a line the spec accepts")
    }

    #[test]
    fn every_command_parses_back_at_both_ends_of_its_ranges() {
        let format = format(address(1));
        for &kind in CommandKind::ALL {
            let ranges = kind.spec().args;
            for args in [
                ranges
                    .iter()
                    .map(|range| *range.start())
                    .collect::<Vec<_>>(),
                ranges.iter().map(|range| *range.end()).collect(),
            ] {
                let line = line(&[(kind, &args)]);
                assert_eq!(
                    Line::parse(&format, &text!("/1{}", line.text())),
                    Ok(line),
                    "{kind:?} {args:?}"
                );
            }
        }
    }

    #[test]
    fn lines_are_the_manuals() {
        use CommandKind::*;
        let cases: [(&[Part], &str); 13] = [
            (
                &[(SetNormalIncrements, &[]), (Initialize, &[0, 1, 6])],
                "N0Z0,1,6R",
            ),
            (&[(TurnClockwise, &[2])], "I2R"),
            (&[(TurnCounterclockwise, &[3])], "O3R"),
            (&[(MoveTo, &[300])], "A300R"),
            (
                &[(SetTopVelocity, &[1000]), (MoveTo, &[1500])],
                "V1000A1500R",
            ),
            (&[(SetTopVelocity, &[1000])], "V1000R"),
            (&[(Stop, &[])], "T"),
            (&[(Status, &[])], "Q"),
            (&[(Position, &[])], "?"),
            (&[(Port, &[])], "?6"),
            (&[(Initialized, &[])], "?19"),
            (&[(Firmware, &[])], "?23"),
            (&[(Configuration, &[])], "?76"),
        ];
        for (commands, text) in cases {
            assert_eq!(line(commands).text(), text);
        }
    }

    #[test]
    fn arguments_just_outside_their_range_are_rejected() {
        let format = format(address(1));
        let cases = [
            ("/1A3001R", 3001, POSITION),
            ("/1V0A5R", 0, TOP_VELOCITY),
            ("/1V6001A5R", 6001, TOP_VELOCITY),
            ("/1I0R", 0, PORT),
            ("/1O7R", 7, PORT),
            ("/1Z41,1,6R", 41, DRIVE),
            ("/1Z0,0,6R", 0, PORT),
        ];
        for (line, value, range) in cases {
            assert_eq!(
                Line::parse(&format, line),
                Err(InvalidCommand::OutOfRange(OutOfRange { value, range })),
                "{line}"
            );
        }
    }

    #[test]
    fn commands_the_spec_leaves_out_are_malformed() {
        let format = format(address(1));
        for line in ["/1N1R", "/1N2R", "/1P300R", "/1ZR", "/1a300R", "/1?1"] {
            assert!(
                matches!(
                    Line::parse(&format, line),
                    Err(InvalidCommand::Malformed(_))
                ),
                "{line}"
            );
        }
    }

    #[test]
    fn each_pump_answers_to_its_own_address() {
        let second = format(address(2));
        assert_eq!(
            second.command(&line(&[(CommandKind::Status, &[])]).text(), &[]),
            "/2Q"
        );
        assert!(Line::parse(&second, "/1Q").is_err());
    }
}
