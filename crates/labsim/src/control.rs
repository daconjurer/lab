//! The control port, its protocol and its server: one command per line, one reply per command.
//!
//! - `fault <device> <kind> [once|for <secs>]`, kind one of `drop`, `garbage`, `slow <secs>`, `no_reply`, `offline`; replies `ok`.
//! - `actions <device>`: replies `ok <n>`, then the device's n logged commands, one per line.
//! - `state <device>`: replies `ok <n>`, then n lines `<name> <value>`, what the device shows now that its protocol may
//!   not report (for the RCT digital, whether heating and stirring are on and Er02 is showing).
//! - `time`: replies `ok 2`, then `timestamp <secs>`, the run's clock as Unix time with millisecond precision, and
//!   `speed <n>`, its virtual seconds per real second, so another process can anchor its own clock to the run's
//!   (`lab_clock::Clock::anchored`).
//!
//! Errors reply `error <message>`. Without `once` or `for`, a fault hits the next command only.
//! Durations are in seconds on the run's clock.
//! Lines end with LF; a line longer than 1024 bytes is ignored.

use std::net::SocketAddr;
use std::str::FromStr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bytes::BytesMut;
use lab_transport::line::LineCodec;
use lab_transport_specs::line::LineFormat;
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

/// Runs one control command line and returns its reply, `error <message>` included, without the line end.
fn execute(sim: &SimControl, line: &str) -> String {
    line.parse()
        .and_then(|command| run(sim, command))
        .unwrap_or_else(|e| format!("error {e}"))
}

/// Runs one command; the error is the message that follows `error `.
fn run(sim: &SimControl, command: ControlCommand) -> Result<String, String> {
    match command {
        ControlCommand::Fault { device, fault } => {
            sim.inject_fault(&device, fault)?;
            Ok("ok".into())
        }
        ControlCommand::Actions { device } => {
            let actions = sim.actions(&device)?;
            let mut reply = format!("ok {}", actions.len());
            for action in actions {
                reply.push('\n');
                reply.push_str(&action);
            }
            Ok(reply)
        }
        ControlCommand::State { device } => {
            let state = sim.state(&device)?;
            let mut reply = format!("ok {}", state.len());
            for (name, value) in state {
                reply.push_str(&format!("\n{name} {value}"));
            }
            Ok(reply)
        }
        ControlCommand::Time => Ok(format!(
            "ok 2\ntimestamp {}\nspeed {}",
            unix_seconds(sim.clock.timestamp())?,
            sim.clock.speed()
        )),
    }
}

/// A timestamp as the `time` command replies it: Unix time in seconds, to the millisecond; fails before 1970, which only
/// a host with a wrong clock shows.
fn unix_seconds(timestamp: SystemTime) -> Result<String, String> {
    let since_epoch = timestamp
        .duration_since(UNIX_EPOCH)
        .map_err(|_| "the system time is before 1970")?;
    Ok(format!("{:.3}", since_epoch.as_secs_f64()))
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
    fn timestamps_are_unix_seconds_to_the_millisecond() {
        let at = |millis| unix_seconds(UNIX_EPOCH + Duration::from_millis(millis));
        assert_eq!(at(0), Ok("0.000".into()));
        assert_eq!(at(1_797_638_400_123), Ok("1797638400.123".into()));
        assert!(unix_seconds(UNIX_EPOCH - Duration::from_secs(1)).is_err());
    }
}
