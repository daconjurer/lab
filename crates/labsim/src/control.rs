//! The control port, its protocol and its server: one command per line, one reply per command.
//!
//! - `fault <device> <kind> [once|for <secs>]`, kind one of `drop`, `garbage`, `slow <secs>`, `no_reply`, `offline`;
//!   replies `null`.
//! - `actions <device>`: replies the device's logged commands, in order, as a list of strings.
//! - `state <device>`: replies what the device shows now that its protocol may not report, as an object of named
//!   strings (for the RCT digital, whether heating and stirring are on and Er02 is showing).
//! - `time`: replies a [`Time`], the run's clock, so another process can anchor its own clock to the run's
//!   ([`Time::clock`]).
//!
//! Every reply is one line of JSON, a [`Reply`]: `{"ok":<value>}` with the command's value, or `{"error":"<message>"}`.
//! A client reads it with [`parse`], whatever the command.
//! Without `once` or `for`, a fault hits the next command only.
//! Durations are in seconds on the run's clock.
//! Lines end with LF; a line longer than 1024 bytes is ignored.

use std::collections::BTreeMap;
use std::net::SocketAddr;
use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::BytesMut;
use lab_clock::Clock;
use lab_transport::line::LineCodec;
use lab_transport_specs::line::LineFormat;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::task::JoinSet;
use tokio_util::codec::Encoder;

use crate::SimControl;
use crate::fault::{Fault, FaultKind, Span};
use crate::simulator::{accept_failed, read_item};

/// The control port's lines, framed by `LineCodec` as a line device's port is.
const FORMAT: LineFormat = LineFormat {
    prefix: "",
    args_start: " ",
    args_separator: " ",
    terminator: "\n",
    reply_terminator: "\n",
    max_len: 1024,
    min_gap: Duration::ZERO,
};

/// The reply to a line that is not a command.
const USAGE: &str =
    "expected: fault <device> <kind> [once|for <secs>], actions <device>, state <device> or time";

/// A reply to one command, as one line of JSON: `{"ok":<value>}` or `{"error":"<message>"}`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply<T> {
    /// The command ran; `T` is what it replies.
    Ok(T),
    /// The command did not run, and why.
    Error(String),
}

/// What `state` replies: each thing the device shows, by name.
pub type State = BTreeMap<String, String>;

/// The run's clock, as `time` replies it.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Time {
    /// The clock's timestamp, as Unix time in seconds.
    pub timestamp: f64,
    /// Its virtual seconds per real second.
    pub speed: f64,
}

impl Time {
    /// A clock in step with the run's, starting now at this timestamp and speed, as just read from the control port;
    /// fails on a timestamp before 1970 or a speed [`Clock::new`] refuses.
    pub fn clock(self) -> Result<Clock, String> {
        let since_epoch = Duration::try_from_secs_f64(self.timestamp)
            .map_err(|_| format!("not a Unix time in seconds: {}", self.timestamp))?;
        Clock::anchored(UNIX_EPOCH + since_epoch, self.speed)
    }
}

/// Reads a reply line carrying a `T`: the value, or the reply's error message; fails also on a line that is not such a
/// reply.
pub fn parse<T: DeserializeOwned>(line: &str) -> Result<T, String> {
    match serde_json::from_str(line) {
        Ok(Reply::Ok(value)) => Ok(value),
        Ok(Reply::Error(message)) => Err(message),
        Err(e) => Err(format!("not a control reply ({e}): {line:?}")),
    }
}

/// One control command, parsed from its line.
#[derive(Debug, PartialEq)]
enum ControlCommand {
    /// Inject a fault into a device.
    Fault { device: String, fault: Fault },
    /// Read a device's action log.
    Actions { device: String },
    /// Read what a device shows now.
    State { device: String },
    /// Read the run's clock: its timestamp and its speed.
    Time,
}

/// Serves the control port: any number of clients at once, each on its own task.
pub(crate) async fn serve(listener: TcpListener, addr: SocketAddr, sim: SimControl) {
    let clock = sim.clock;
    let mut clients = JoinSet::new();
    loop {
        while clients.try_join_next().is_some() {}
        match listener.accept().await {
            Ok((stream, _)) => {
                clients.spawn(serve_client(stream, sim.clone()));
            }
            Err(e) => accept_failed(addr, e, clock).await,
        }
    }
}

/// Serves one control client: one reply per command line, until it disconnects.
async fn serve_client(mut stream: TcpStream, sim: SimControl) {
    let mut codec = LineCodec::device(FORMAT);
    let mut buf = BytesMut::new();
    while let Some(line) = read_item(&mut stream, &mut codec, &mut buf).await {
        let mut reply = BytesMut::new();
        if codec.encode(execute(&sim, &line), &mut reply).is_err()
            || stream.write_all(&reply).await.is_err()
        {
            return;
        }
    }
}

/// Runs one control command line and returns its reply, without the line end.
fn execute(sim: &SimControl, line: &str) -> String {
    line.parse()
        .and_then(|command| run(sim, command))
        .or_else(|message| serialize(&Reply::<()>::Error(message)))
        .unwrap_or_else(|_| r#"{"error":"the reply does not serialize"}"#.into())
}

/// Runs one command and returns its reply line; the error is the message of the reply it fails with.
fn run(sim: &SimControl, command: ControlCommand) -> Result<String, String> {
    match command {
        ControlCommand::Fault { device, fault } => {
            sim.inject_fault(&device, fault)?;
            ok(())
        }
        ControlCommand::Actions { device } => ok(sim.actions(&device)?),
        ControlCommand::State { device } => ok(sim
            .state(&device)?
            .into_iter()
            .map(|(name, value)| (name.to_owned(), value))
            .collect::<State>()),
        ControlCommand::Time => ok(Time {
            timestamp: unix_seconds(sim.clock.timestamp())?,
            speed: sim.clock.speed(),
        }),
    }
}

/// The reply line for a command that ran and replies `value`.
fn ok(value: impl Serialize) -> Result<String, String> {
    serialize(&Reply::Ok(value))
}

fn serialize<T: Serialize>(reply: &Reply<T>) -> Result<String, String> {
    serde_json::to_string(reply).map_err(|e| e.to_string())
}

/// A timestamp as Unix time in seconds; fails before 1970, which only a host with a wrong clock shows.
fn unix_seconds(timestamp: SystemTime) -> Result<f64, String> {
    timestamp
        .duration_since(UNIX_EPOCH)
        .map(|since_epoch| since_epoch.as_secs_f64())
        .map_err(|_| "the system time is before 1970".into())
}

impl FromStr for ControlCommand {
    type Err = String;

    fn from_str(line: &str) -> Result<Self, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        match words.as_slice() {
            ["fault", device, rest @ ..] => Ok(Self::Fault {
                device: (*device).into(),
                fault: parse_fault(rest)?,
            }),
            ["actions", device] => Ok(Self::Actions {
                device: (*device).into(),
            }),
            ["state", device] => Ok(Self::State {
                device: (*device).into(),
            }),
            ["time"] => Ok(Self::Time),
            _ => Err(USAGE.into()),
        }
    }
}

/// Parses what follows `fault <device>`: the kind, with its delay for `slow`, then `once` or `for <secs>`.
fn parse_fault(words: &[&str]) -> Result<Fault, String> {
    let (kind, rest) = match words {
        ["slow", delay, rest @ ..] => (FaultKind::Slow(secs(delay)?), rest),
        [kind, rest @ ..] => {
            let kind = match *kind {
                "drop" => FaultKind::Drop,
                "garbage" => FaultKind::Garbage,
                "no_reply" => FaultKind::NoReply,
                "offline" => FaultKind::Offline,
                other => {
                    return Err(format!(
                        "unknown fault kind {other}; expected drop, garbage, slow <secs>, no_reply or offline"
                    ));
                }
            };
            (kind, rest)
        }
        [] => return Err(USAGE.into()),
    };
    let span = match rest {
        [] | ["once"] => Span::Once,
        ["for", duration] => Span::For(secs(duration)?),
        _ => return Err(USAGE.into()),
    };
    Ok(Fault { kind, span })
}

fn secs(text: &str) -> Result<Duration, String> {
    text.parse()
        .ok()
        .and_then(|secs| Duration::try_from_secs_f64(secs).ok())
        .ok_or_else(|| format!("not a duration in seconds: {text}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fault(line: &str) -> Result<Fault, String> {
        match format!("fault dev {line}").parse()? {
            ControlCommand::Fault { device, fault } => {
                assert_eq!(device, "dev");
                Ok(fault)
            }
            other => panic!("{line:?} parsed as {other:?}"),
        }
    }

    #[test]
    fn parses_every_kind_and_span() {
        let ms = Duration::from_millis;
        let cases = [
            ("drop", FaultKind::Drop, Span::Once),
            ("garbage once", FaultKind::Garbage, Span::Once),
            ("no_reply for 2", FaultKind::NoReply, Span::For(ms(2000))),
            ("slow 0.5", FaultKind::Slow(ms(500)), Span::Once),
            (
                "slow 1.5 for 0.25",
                FaultKind::Slow(ms(1500)),
                Span::For(ms(250)),
            ),
            ("offline for 5", FaultKind::Offline, Span::For(ms(5000))),
        ];
        for (line, kind, span) in cases {
            assert_eq!(fault(line), Ok(Fault { kind, span }), "{line}");
        }
    }

    #[test]
    fn rejects_malformed_faults() {
        for line in [
            "",
            "melt",
            "slow",
            "slow once",
            "drop twice",
            "drop for",
            "drop for -1",
            "drop for x",
            "drop for 1e20",
            "drop once now",
        ] {
            assert!(fault(line).is_err(), "{line:?}");
        }
    }

    #[test]
    fn parses_actions_and_time_and_rejects_other_commands() {
        assert_eq!(
            "  actions rct-1 ".parse(),
            Ok(ControlCommand::Actions {
                device: "rct-1".into()
            })
        );
        assert_eq!(
            "state rct-1".parse(),
            Ok(ControlCommand::State {
                device: "rct-1".into()
            })
        );
        assert_eq!(" time ".parse(), Ok(ControlCommand::Time));
        for line in [
            "",
            "help",
            "actions",
            "actions a b",
            "state",
            "state a b",
            "fault",
            "time now",
        ] {
            assert_eq!(
                line.parse::<ControlCommand>(),
                Err(USAGE.into()),
                "{line:?}"
            );
        }
    }

    #[test]
    fn timestamps_are_unix_seconds() {
        let at = |millis| unix_seconds(UNIX_EPOCH + Duration::from_millis(millis));
        assert_eq!(at(0), Ok(0.0));
        assert_eq!(at(1_797_638_400_125), Ok(1_797_638_400.125));
        assert!(unix_seconds(UNIX_EPOCH - Duration::from_secs(1)).is_err());
    }

    #[test]
    fn replies_are_one_line_of_json() {
        assert_eq!(ok(()), Ok(r#"{"ok":null}"#.into()));
        assert_eq!(
            ok(["OUT_SP_1 80", "START_1"]),
            Ok(r#"{"ok":["OUT_SP_1 80","START_1"]}"#.into())
        );
        assert_eq!(
            ok(Time {
                timestamp: 1_797_638_400.125,
                speed: 20.0
            }),
            Ok(r#"{"ok":{"timestamp":1797638400.125,"speed":20.0}}"#.into())
        );
        assert_eq!(
            serialize(&Reply::<()>::Error("unknown device nope".into())),
            Ok(r#"{"error":"unknown device nope"}"#.into())
        );
    }

    #[test]
    fn parse_gives_the_value_or_the_error() {
        let time = Time {
            timestamp: 1_797_638_400.125,
            speed: 20.0,
        };
        assert_eq!(
            parse(r#"{"ok":{"timestamp":1797638400.125,"speed":20.0}}"#),
            Ok(time)
        );
        assert_eq!(parse::<()>(r#"{"ok":null}"#), Ok(()));
        assert_eq!(
            parse::<Time>(r#"{"error":"unknown device nope"}"#),
            Err("unknown device nope".into())
        );
        for line in ["ok 2", r#"{"ok":[]}"#, r#"{"fine":null}"#, ""] {
            assert!(parse::<Time>(line).is_err(), "{line:?}");
        }
    }

    #[test]
    fn a_time_anchors_a_clock_at_its_timestamp_and_speed() {
        let clock = Time {
            timestamp: 1_797_638_400.0,
            speed: 20.0,
        }
        .clock()
        .expect("the time is valid");
        assert_eq!(clock.speed(), 20.0);
        assert!(clock.timestamp() >= UNIX_EPOCH + Duration::from_secs(1_797_638_400));
        for (timestamp, speed) in [(-1.0, 20.0), (f64::NAN, 20.0), (0.0, 0.0)] {
            assert!(
                Time { timestamp, speed }.clock().is_err(),
                "{timestamp} {speed}"
            );
        }
    }
}
