//! The control port protocol: one command per line, one reply per command.
//!
//! - `fault <device> <kind> [once|for <secs>]`, kind one of `drop`, `garbage`, `slow <secs>`, `no_reply`, `offline`; replies `ok`.
//! - `actions <device>`: replies `ok <n>`, then the device's n logged commands, one per line.
//! - `speed <factor>`: replies `ok`.
//!
//! Errors reply `error <message>`. Without `once` or `for`, a fault hits the next command only.

use std::time::Duration;

use crate::SimControl;
use crate::fault::{Fault, FaultKind, Span};

const USAGE: &str =
    "expected: fault <device> <kind> [once|for <secs>], actions <device> or speed <factor>";

/// Runs one control command line and returns its reply, `error <message>` included, without the line end.
pub(crate) fn execute(sim: &SimControl, line: &str) -> String {
    run(sim, line).unwrap_or_else(|e| format!("error {e}"))
}

/// Parses and runs one command; the error is the message that follows `error `.
fn run(sim: &SimControl, line: &str) -> Result<String, String> {
    let words: Vec<&str> = line.split_whitespace().collect();
    match words.as_slice() {
        ["fault", device, rest @ ..] => {
            sim.inject_fault(device, parse_fault(rest)?)?;
            Ok("ok".into())
        }
        ["actions", device] => {
            let actions = sim.actions(device)?;
            let mut reply = format!("ok {}", actions.len());
            for action in actions {
                reply.push('\n');
                reply.push_str(&action);
            }
            Ok(reply)
        }
        ["speed", factor] => {
            let speed = factor
                .parse()
                .map_err(|_| format!("not a number: {factor}"))?;
            sim.set_speed(speed)?;
            Ok("ok".into())
        }
        _ => Err(USAGE.into()),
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

    fn parse(line: &str) -> Result<Fault, String> {
        let words: Vec<&str> = line.split_whitespace().collect();
        parse_fault(&words)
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
            assert_eq!(parse(line), Ok(Fault { kind, span }), "{line}");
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
            "drop once now",
        ] {
            assert!(parse(line).is_err(), "{line:?}");
        }
    }
}
