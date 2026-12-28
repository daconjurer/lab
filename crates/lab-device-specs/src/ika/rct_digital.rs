//! The IKA RCT digital hotplate stirrer: NAMUR lines over its RS-232 or USB port.
//!
//! The commands, ranges and line format follow IKA's operating instructions, "IKA Plate (RCT digital) / RCT 5 digital",
//! document 20000023651g_EN, 04/2024, pp. 29-31 (section "Interfaces and outputs").
//! Where the manual is silent, this spec assumes one reading, not checked on a real device:
//!
//! - a reading is `<value> <channel>`, temperatures to 0.1 K and speeds in whole rpm, and a reply is parsed by its
//!   first token only, since the manual shows no reply format and other IKA devices are reported to append the channel;
//! - writes (`OUT_SP_*`, `START_*`, `STOP_*`) get no reply, since the manual does not say they reply;
//! - the watchdog's echo is the time alone, and any reply carrying the time is accepted.
//!
//! Of the operating modes (`SET_MODE_n`) only mode A is here: after a power cut it keeps the settings and brings
//! heating and stirring back off (the manual's menu details, p. 21), while mode B brings them back on if they were on.
//! Watchdog mode 2 (`OUT_WD2@m`, `OUT_SP_12@n`, `OUT_SP_42@n`), `IN_PV_5`, `IN_SP_3`, `RESET` and modes B and D are in
//! the manual but not here: `lab` does not use them.
//!
//! Each kind of command is stated once, in [`CommandKind`]'s [`CommandTable::spec`]: its word, where its argument goes
//! and what it accepts, and what the device answers.
//! Building, checking and parsing commands and their replies is the generic [`namur::Command`]'s, which reads that
//! table.

use core::ops::RangeInclusive;
use core::time::Duration;

use lab_transport_specs::line::LineFormat;

use crate::namur::{self, Arg, CommandTable, Reply, Spec};
use crate::variants;

/// The RCT digital's line format: NAMUR commands, a space before arguments, a blank, CR and LF after every command
/// (the manual's "Blank CR LF"), LF-ended replies and lines of at most 80 characters; the manual states no pause
/// between commands.
pub const FORMAT: LineFormat = LineFormat {
    prefix: "",
    args_start: " ",
    args_separator: " ",
    terminator: " \r\n",
    reply_terminator: " \r\n",
    max_len: 80,
    min_gap: Duration::ZERO,
};

/// Temperature setpoints `OUT_SP_1` accepts, in whole °C (the setting resolution is 1 K).
pub const TEMPERATURE_SETPOINT: RangeInclusive<u16> = 0..=310;
/// Speed setpoints `OUT_SP_4` accepts, in rpm.
pub const SPEED_SETPOINT: RangeInclusive<u16> = 0..=1500;
/// Watchdog times `OUT_WD1@m` accepts, in seconds.
pub const WATCHDOG: RangeInclusive<u16> = 20..=1500;

variants! {
    /// One kind of command the RCT digital accepts; an argument is a plain number in the device's units.
    pub enum CommandKind {
        /// `IN_NAME`: the device's name, answered as text.
        Name,
        /// `IN_PV_1`: temperature at the external sensor, PT 1000 or ETS-D5/D6, in °C.
        MediumTemperature,
        /// `IN_PV_2`: temperature of the hotplate, in °C.
        PlateTemperature,
        /// `IN_PV_4`: stirring speed, in rpm.
        Speed,
        /// `IN_SP_1`: temperature setpoint, in °C.
        TemperatureSetpoint,
        /// `IN_SP_4`: speed setpoint, in rpm.
        SpeedSetpoint,
        /// `OUT_SP_1 <c>`: sets the temperature setpoint, in whole °C within [`TEMPERATURE_SETPOINT`].
        SetTemperatureSetpoint,
        /// `OUT_SP_4 <rpm>`: sets the speed setpoint, in rpm within [`SPEED_SETPOINT`].
        SetSpeedSetpoint,
        /// `START_1`: switches heating on.
        StartHeating,
        /// `STOP_1`: switches heating off.
        StopHeating,
        /// `START_4`: switches stirring on.
        StartStirring,
        /// `STOP_4`: switches stirring off.
        StopStirring,
        /// `OUT_WD1@<secs>`: starts the watchdog in mode 1, or restarts it, with a time in seconds within
        /// [`WATCHDOG`], answered with an echo of the time.
        /// If no `OUT_WD1@m` follows within that time, the device switches heating and stirring off and shows Er02.
        ArmWatchdog,
        /// `SET_MODE_A`: operating mode A, so heating and stirring come back off after a power cut.
        /// Its own kind, since a line argument is a number and the mode is a letter.
        SetModeA,
    }
}

/// An RCT digital command: a [`CommandKind`] and its argument.
pub type Command = namur::Command<CommandKind>;

impl CommandTable for CommandKind {
    /// The manual's commands; the manual shows no reply format, so readings follow this spec's reading of it (see the
    /// module docs): temperatures to 0.1 K, on channel 1 for the medium and 2 for the plate, and speeds in whole rpm,
    /// on channel 4.
    fn spec(self) -> Spec {
        use Arg::{Glued, Separate};
        use Reply::{Echo, Nothing, Text};
        let temperature = |channel| Reply::number(1, channel);
        let speed = Reply::number(0, 4);
        let (word, arg, reply) = match self {
            Self::Name => ("IN_NAME", None, Text),
            Self::MediumTemperature => ("IN_PV_1", None, temperature(1)),
            Self::PlateTemperature => ("IN_PV_2", None, temperature(2)),
            Self::Speed => ("IN_PV_4", None, speed),
            Self::TemperatureSetpoint => ("IN_SP_1", None, temperature(1)),
            Self::SpeedSetpoint => ("IN_SP_4", None, speed),
            Self::SetTemperatureSetpoint => {
                ("OUT_SP_1", Some(Separate(TEMPERATURE_SETPOINT)), Nothing)
            }
            Self::SetSpeedSetpoint => ("OUT_SP_4", Some(Separate(SPEED_SETPOINT)), Nothing),
            Self::StartHeating => ("START_1", None, Nothing),
            Self::StopHeating => ("STOP_1", None, Nothing),
            Self::StartStirring => ("START_4", None, Nothing),
            Self::StopStirring => ("STOP_4", None, Nothing),
            Self::ArmWatchdog => ("OUT_WD1@", Some(Glued(WATCHDOG)), Echo),
            Self::SetModeA => ("SET_MODE_A", None, Nothing),
        };
        Spec { word, arg, reply }
    }
}

#[cfg(test)]
mod tests {
    use alloc::format;

    use super::*;
    use crate::command::{InvalidCommand, MalformedReply, OutOfRange};
    use crate::variants::Variants;

    fn command(kind: CommandKind, arg: Option<u16>) -> Command {
        Command::new(kind, arg).expect("a command the spec accepts")
    }

    #[test]
    fn every_command_parses_back_from_its_line_at_both_ends_of_its_range() {
        for &kind in CommandKind::ALL {
            let ends = match kind.spec().arg {
                Some(arg) => {
                    let (low, high) = arg.range().into_inner();
                    [Some(low), Some(high)]
                }
                None => [None, None],
            };
            for arg in ends {
                let command = command(kind, arg);
                assert_eq!(Command::parse(&FORMAT, &command.line(&FORMAT)), Ok(command));
            }
        }
    }

    #[test]
    fn lines_are_the_manuals() {
        use CommandKind::*;
        let cases = [
            (Name, None, "IN_NAME"),
            (MediumTemperature, None, "IN_PV_1"),
            (PlateTemperature, None, "IN_PV_2"),
            (Speed, None, "IN_PV_4"),
            (TemperatureSetpoint, None, "IN_SP_1"),
            (SpeedSetpoint, None, "IN_SP_4"),
            (SetTemperatureSetpoint, Some(80), "OUT_SP_1 80"),
            (SetSpeedSetpoint, Some(500), "OUT_SP_4 500"),
            (StartHeating, None, "START_1"),
            (StopHeating, None, "STOP_1"),
            (StartStirring, None, "START_4"),
            (StopStirring, None, "STOP_4"),
            (ArmWatchdog, Some(60), "OUT_WD1@60"),
            (SetModeA, None, "SET_MODE_A"),
        ];
        for (kind, arg, line) in cases {
            assert_eq!(command(kind, arg).line(&FORMAT), line);
        }
        assert_eq!(
            command(SetSpeedSetpoint, Some(500)).wire(),
            ("OUT_SP_4".into(), Some("500".into()))
        );
        assert_eq!(
            command(ArmWatchdog, Some(60)).wire(),
            ("OUT_WD1@60".into(), None)
        );
    }

    #[test]
    fn arguments_may_follow_more_than_one_space() {
        assert_eq!(
            Command::parse(&FORMAT, "OUT_SP_1   80"),
            Ok(command(CommandKind::SetTemperatureSetpoint, Some(80)))
        );
    }

    #[test]
    fn arguments_just_outside_their_range_are_rejected() {
        let cases = [
            (
                "OUT_SP_1 311",
                CommandKind::SetTemperatureSetpoint,
                311,
                TEMPERATURE_SETPOINT,
            ),
            (
                "OUT_SP_4 1501",
                CommandKind::SetSpeedSetpoint,
                1501,
                SPEED_SETPOINT,
            ),
            ("OUT_WD1@19", CommandKind::ArmWatchdog, 19, WATCHDOG),
            ("OUT_WD1@1501", CommandKind::ArmWatchdog, 1501, WATCHDOG),
        ];
        for (line, kind, value, range) in cases {
            let out_of_range = Err(InvalidCommand::OutOfRange(OutOfRange { value, range }));
            assert_eq!(Command::new(kind, Some(value)), out_of_range, "{line}");
            assert_eq!(Command::parse(&FORMAT, line), out_of_range, "{line}");
        }
    }

    #[test]
    fn lines_that_are_not_commands_are_malformed() {
        for line in [
            "",
            "FOO",
            "in_pv_1",
            "IN_PV_3",
            "IN_PV_1 5",
            "OUT_SP_1",
            "OUT_SP_1 80 90",
            "OUT_SP_1 eighty",
            "OUT_SP_1 80.5",
            "OUT_SP_1 -1",
            "OUT_WD1@",
            "OUT_WD1@60 5",
            "OUT_WD1@ 60",
            "OUT_WD2@60",
            "START_1 now",
            "SET_MODE_B",
            "SET_MODE_A A",
        ] {
            assert_eq!(
                Command::parse(&FORMAT, line),
                Err(InvalidCommand::Malformed(line.into())),
                "{line:?}"
            );
        }
    }

    #[test]
    fn the_spec_states_each_kind_of_argument_and_reply() {
        assert_eq!(
            CommandKind::ArmWatchdog.spec(),
            Spec {
                word: "OUT_WD1@",
                arg: Some(Arg::Glued(WATCHDOG)),
                reply: Reply::Echo
            }
        );
        assert_eq!(
            CommandKind::PlateTemperature.spec().reply,
            Reply::number(1, 2)
        );
        assert_eq!(
            CommandKind::SetSpeedSetpoint.spec().arg,
            Some(Arg::Separate(SPEED_SETPOINT))
        );
        assert_eq!(CommandKind::Name.spec().reply, Reply::Text);
        assert_eq!(CommandKind::StopHeating.spec().reply, Reply::Nothing);
    }

    #[test]
    fn readings_carry_their_channel_at_the_devices_resolution() {
        let cases = [
            (CommandKind::MediumTemperature, 25.34, "25.3 1"),
            (CommandKind::PlateTemperature, 80.0, "80.0 2"),
            (CommandKind::Speed, 599.6, "600 4"),
            (CommandKind::TemperatureSetpoint, 80.0, "80.0 1"),
            (CommandKind::SpeedSetpoint, 500.0, "500 4"),
        ];
        for (kind, value, reply) in cases {
            assert_eq!(command(kind, None).encode_number(value), Some(reply.into()));
        }
    }

    #[test]
    fn readings_parse_back_with_or_without_the_channel() {
        let plate = command(CommandKind::PlateTemperature, None);
        let encoded = plate.encode_number(80.5).expect("a reading");
        assert_eq!(plate.parse_number(&encoded), Ok(80.5));
        assert_eq!(
            command(CommandKind::Speed, None).parse_number("600"),
            Ok(600.0)
        );
    }

    #[test]
    fn replies_that_are_not_finite_numbers_are_malformed() {
        let medium = command(CommandKind::MediumTemperature, None);
        for reply in ["", "abc", "inf", "NaN", "x 25.3"] {
            assert_eq!(
                medium.parse_number(reply),
                Err(MalformedReply(format!("IN_PV_1 replied {reply:?}"))),
                "{reply:?}"
            );
        }
    }

    #[test]
    fn the_watchdog_echo_must_carry_the_time() {
        let arm = command(CommandKind::ArmWatchdog, Some(60));
        assert_eq!(arm.encode_echo(), Some("60".into()));
        assert_eq!(arm.parse_echo("60"), Ok(()));
        assert_eq!(arm.parse_echo("OUT_WD1@60"), Ok(()));
        assert_eq!(
            arm.parse_echo("OUT_WD1@600"),
            Err(MalformedReply(
                r#"OUT_WD1@60 replied "OUT_WD1@600", without echoing its argument"#.into()
            ))
        );
        assert!(arm.parse_echo("").is_err());
    }
}
