//! The simulated RCT digital through an hour of virtual time, in a table, with no clock and no socket.
//!
//! The model is pure: `step` advances it to a time on the run's clock and `handle` applies a command at that time,
//! so this example picks the times itself and the hour takes milliseconds.
//! Every value is read back with the device's own commands, as a driver reads it.
//!
//! ```text
//! cargo run -p labsim --example ika_rct_digital
//! ```
//!
//! `heat.py`, next to this file, runs a shorter scenario against a running labsim, where virtual time passes 20 times
//! faster than real time.

use std::time::Duration;

use lab_clock::{Clock, ClockTime};
use labsim::SimDevice;
use labsim::ika::rct_digital::RctDigitalSim;

/// What happens, at a time in virtual seconds: the commands sent then, none for a plain reading.
const SCENARIO: &[(u64, &[&str])] = &[
    (0, &["OUT_SP_1 80", "OUT_SP_4 600", "START_1", "START_4"]),
    (1, &[]),
    (2, &[]),
    (3, &[]),
    (30, &[]),
    (60, &[]),
    (120, &[]),
    (300, &[]),
    (600, &["OUT_WD1@20"]),
    (610, &[]),
    // The watchdog trips at 620 s: heating and stirring off, Er02 latched.
    (621, &[]),
    (625, &[]),
    (660, &[]),
    (900, &["START_1", "START_4"]),
    (1200, &[]),
    (2400, &[]),
    (3600, &[]),
];

fn main() {
    let real = Clock::real();
    let mut sim = RctDigitalSim::default();
    println!(
        "{:>6}  {:>8}  {:>9}  {:>5}  {:>5}  commands",
        "time s", "plate °C", "medium °C", "rpm", "SP °C"
    );
    for &(secs, commands) in SCENARIO {
        sim.step(ClockTime::START + Duration::from_secs(secs));
        let mut sent = Vec::new();
        for &command in commands {
            match sim.handle(command.into()) {
                Some(reply) => sent.push(format!("{command} -> {reply}")),
                None => sent.push(command.into()),
            }
        }
        let mut read = |command: &str| {
            let reply = sim
                .handle(command.into())
                .unwrap_or_else(|| panic!("{command} gets a reply"));
            // A reading replies `<value> <channel>`.
            reply
                .split_whitespace()
                .next()
                .unwrap_or_default()
                .to_owned()
        };
        let row = format!(
            "{secs:>6}  {:>8}  {:>9}  {:>5}  {:>5}  {}",
            read("IN_PV_2"),
            read("IN_PV_1"),
            read("IN_PV_4"),
            read("IN_SP_1"),
            sent.join(", ")
        );
        println!("{}", row.trim_end());
    }
    println!(
        "\n{} s of virtual time in {:.1?} of real time.",
        SCENARIO.last().map_or(0, |&(secs, _)| secs),
        real.now().since_start()
    );
}
