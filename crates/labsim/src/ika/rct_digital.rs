//! The simulated IKA RCT digital hotplate stirrer: its commands, from the device's spec
//! (`lab_device_specs::ika::rct_digital`, which the driver reads too), and a model of what happens behind them.
//!
//! - The plate follows a first-order lag towards the setpoint while heating, and towards the room otherwise.
//! - The medium, at the external sensor, lags the plate.
//! - The stirrer ramps linearly towards its setpoint while stirring, and down to 0 otherwise.
//! - The watchdog, armed with `OUT_WD1@m`, switches heating and stirring off when no `OUT_WD1@m` arrives within m
//!   seconds, and latches Er02: `START_1` and `START_4` are then ignored until the simulator restarts, since the
//!   manual only gives the general error procedure (switch off, fix, switch on).
//!
//! The model is pure: [`SimDevice::step`] advances it to a time on the run's clock and [`SimDevice::handle`] applies a
//! command at that time, so its tests run on explicit times, with no clock and no socket.

use std::time::Duration;

use lab_clock::ClockTime;
use lab_device_specs::ika::rct_digital::{Command, CommandKind, FORMAT};
use lab_quantities::Temperature;
use lab_transport::line::LineCodec;

use crate::SimDevice;

/// What the simulated device answers to `IN_NAME`; the manual does not give the real device's reply.
pub const NAME: &str = "RCT digital";

/// Longest step the model integrates at once: the medium follows a moving plate, so it needs short steps.
const SUBSTEP: Duration = Duration::from_secs(1);

/// The model's constants: the calibration knobs of the simulated device.
/// [`Physics::default`] is realistic for about a litre of water; tests that need a faster or slower device build
/// their own.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Physics {
    /// Room temperature in °C, where the plate and the medium start and cool to.
    pub ambient: f64,
    /// Time constant of the plate towards its target.
    pub plate_tau: Duration,
    /// Time constant of the medium towards the plate.
    pub medium_tau: Duration,
    /// How fast the stirrer speeds up or slows down, in rpm per second.
    pub stir_ramp: f64,
}

impl Default for Physics {
    /// A room at standard ambient temperature (25 °C, `Temperature::STANDARD_AMBIENT`, the lowest target a heater
    /// takes), a plate with a 60 s time constant, a litre of water with 300 s, and a stirrer that reaches
    /// 1500 rpm in 6 s.
    fn default() -> Self {
        Self {
            ambient: Temperature::STANDARD_AMBIENT.as_celsius(),
            plate_tau: Duration::from_secs(60),
            medium_tau: Duration::from_secs(300),
            stir_ramp: 250.0,
        }
    }
}

/// A simulated RCT digital, from power-on: plate and medium at room temperature, setpoints 0, heating and stirring
/// off, no watchdog.
#[derive(Debug)]
pub struct RctDigitalSim {
    /// The model's constants.
    physics: Physics,
    /// The time the model was last advanced to.
    time: ClockTime,
    /// Plate temperature, in °C.
    plate: f64,
    /// Medium temperature at the external sensor, in °C.
    medium: f64,
    /// Actual stirring speed, in rpm.
    speed: f64,
    /// Temperature setpoint, in whole °C.
    temperature_setpoint: u16,
    /// Speed setpoint, in rpm.
    speed_setpoint: u16,
    /// Whether heating is on.
    heating: bool,
    /// Whether stirring is on.
    stirring: bool,
    /// When the armed watchdog trips, if it is armed.
    watchdog_deadline: Option<ClockTime>,
    /// Whether the watchdog tripped: the device shows Er02 and will not start heating or stirring.
    er02: bool,
}

impl RctDigitalSim {
    /// A device at power-on with the given constants.
    pub fn new(physics: Physics) -> Self {
        Self {
            physics,
            time: ClockTime::START,
            plate: physics.ambient,
            medium: physics.ambient,
            speed: 0.0,
            temperature_setpoint: 0,
            speed_setpoint: 0,
            heating: false,
            stirring: false,
            watchdog_deadline: None,
            er02: false,
        }
    }

    /// Integrates the model from its time to `to`, in substeps of at most [`SUBSTEP`].
    // ponytail: the cost grows with the time between two commands (3600 substeps for an hour); a closed form for the
    // plate and medium cascade if gaps of weeks ever matter.
    fn advance(&mut self, to: ClockTime) {
        let Physics {
            ambient,
            plate_tau,
            medium_tau,
            stir_ramp,
        } = self.physics;
        while self.time < to {
            let dt = (to - self.time).min(SUBSTEP);
            // A hotplate heats towards its setpoint but cannot cool below the room.
            let plate_target = if self.heating {
                f64::from(self.temperature_setpoint).max(ambient)
            } else {
                ambient
            };
            let plate_before = self.plate;
            self.plate += (plate_target - self.plate) * lag(dt, plate_tau);
            // The plate's mean over the substep, which keeps 1 s substeps within a few thousandths of a kelvin.
            let plate_mean = (plate_before + self.plate) / 2.0;
            self.medium += (plate_mean - self.medium) * lag(dt, medium_tau);
            let speed_target = if self.stirring {
                f64::from(self.speed_setpoint)
            } else {
                0.0
            };
            let most = stir_ramp * dt.as_secs_f64();
            self.speed += (speed_target - self.speed).clamp(-most, most);
            self.time = self.time + dt;
        }
    }

    /// The watchdog tripped: heating and stirring off, Er02 latched, the watchdog disarmed.
    fn trip(&mut self) {
        self.heating = false;
        self.stirring = false;
        self.er02 = true;
        self.watchdog_deadline = None;
    }
}

impl Default for RctDigitalSim {
    /// A device at power-on with [`Physics::default`].
    fn default() -> Self {
        Self::new(Physics::default())
    }
}

/// The fraction of the way a first-order lag with time constant `tau` closes towards its target in `dt`: exact for any
/// `dt` while the target holds.
fn lag(dt: Duration, tau: Duration) -> f64 {
    1.0 - (-dt.as_secs_f64() / tau.as_secs_f64()).exp()
}

impl SimDevice for RctDigitalSim {
    type Request = String;
    type Reply = String;
    type Codec = LineCodec;

    fn codec(&self) -> LineCodec {
        LineCodec::device(FORMAT)
    }

    /// Advances the model to `now`; a watchdog deadline that passed since the last command is applied at its own time,
    /// so the plate cools and the stirrer slows from the deadline on.
    fn step(&mut self, now: ClockTime) {
        if let Some(deadline) = self.watchdog_deadline
            && deadline <= now
        {
            self.advance(deadline);
            self.trip();
        }
        self.advance(now);
    }

    /// Whether heating and stirring are on and Er02 is showing, which NAMUR cannot read, then the temperatures and the
    /// speed.
    fn state(&self) -> Vec<(&'static str, String)> {
        let on = |flag: bool| if flag { "on" } else { "off" }.to_owned();
        vec![
            ("heating", on(self.heating)),
            ("stirring", on(self.stirring)),
            ("er02", on(self.er02)),
            ("plate", format!("{:.2}", self.plate)),
            ("medium", format!("{:.2}", self.medium)),
            ("speed", format!("{:.0}", self.speed)),
        ]
    }

    /// Applies one command at the time of the last [`step`](SimDevice::step); a line the spec does not accept is
    /// ignored, as the device ignores what it cannot parse.
    /// A command's argument is always there when its kind takes one, since the spec parsed it.
    fn handle(&mut self, line: String) -> Option<String> {
        let command = Command::parse(&FORMAT, &line).ok()?;
        match command.kind() {
            CommandKind::Name => Some(NAME.into()),
            CommandKind::MediumTemperature => command.encode_number(self.medium),
            CommandKind::PlateTemperature => command.encode_number(self.plate),
            CommandKind::Speed => command.encode_number(self.speed),
            CommandKind::TemperatureSetpoint => {
                command.encode_number(self.temperature_setpoint.into())
            }
            CommandKind::SpeedSetpoint => command.encode_number(self.speed_setpoint.into()),
            CommandKind::SetTemperatureSetpoint => {
                self.temperature_setpoint = command.arg()?;
                None
            }
            CommandKind::SetSpeedSetpoint => {
                self.speed_setpoint = command.arg()?;
                None
            }
            CommandKind::StartHeating => {
                self.heating = !self.er02;
                None
            }
            CommandKind::StopHeating => {
                self.heating = false;
                None
            }
            CommandKind::StartStirring => {
                self.stirring = !self.er02;
                None
            }
            CommandKind::StopStirring => {
                self.stirring = false;
                None
            }
            // The model has no power cut, so the operating mode changes nothing it shows.
            CommandKind::SetModeA => None,
            CommandKind::ArmWatchdog => {
                let secs = command.arg()?;
                self.watchdog_deadline = Some(self.time + Duration::from_secs(secs.into()));
                command.encode_echo()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use lab_device_specs::namur::{CommandTable, Reply};
    use lab_device_specs::variants::Variants;

    use super::*;

    fn at(secs: f64) -> ClockTime {
        ClockTime::START + Duration::from_secs_f64(secs)
    }

    /// Sends `line` at `secs` on the run's clock, as the device port does: step, then handle.
    fn send(sim: &mut RctDigitalSim, secs: f64, line: &str) -> Option<String> {
        sim.step(at(secs));
        sim.handle(line.into())
    }

    fn assert_close(actual: f64, expected: f64, tolerance: f64) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} is not within {tolerance} of {expected}"
        );
    }

    #[test]
    fn every_command_gets_its_reply() {
        let mut sim = RctDigitalSim::default();
        let replies = [
            ("IN_NAME", Some("RCT digital")),
            ("IN_PV_1", Some("25.0 1")),
            ("IN_PV_2", Some("25.0 2")),
            ("IN_PV_4", Some("0 4")),
            ("IN_SP_1", Some("0.0 1")),
            ("IN_SP_4", Some("0 4")),
            ("OUT_SP_1 80", None),
            ("OUT_SP_4 600", None),
            ("IN_SP_1", Some("80.0 1")),
            ("IN_SP_4", Some("600 4")),
            ("START_1", None),
            ("STOP_1", None),
            ("START_4", None),
            ("STOP_4", None),
            ("OUT_WD1@60", Some("60")),
            ("SET_MODE_A", None),
        ];
        for (line, reply) in replies {
            assert_eq!(send(&mut sim, 0.0, line).as_deref(), reply, "{line}");
        }
    }

    #[test]
    fn answers_exactly_the_commands_the_spec_says_answer() {
        let mut sim = RctDigitalSim::default();
        for &kind in CommandKind::ALL {
            let arg = kind.spec().arg.map(|arg| *arg.range().start());
            let command = Command::new(kind, arg).expect("the lowest argument is accepted");
            let reply = send(&mut sim, 0.0, &command.line(&FORMAT));
            assert_eq!(
                reply.is_some(),
                kind.spec().reply != Reply::Nothing,
                "{kind:?}"
            );
        }
    }

    #[test]
    fn lines_the_spec_rejects_change_nothing() {
        let mut sim = RctDigitalSim::default();
        for line in [
            "OUT_SP_1 311",
            "OUT_SP_4 1501",
            "OUT_WD1@19",
            "FOO",
            "OUT_SP_1",
        ] {
            assert_eq!(send(&mut sim, 0.0, line), None, "{line}");
        }
        assert_eq!(send(&mut sim, 0.0, "IN_SP_1").as_deref(), Some("0.0 1"));
        assert_eq!(send(&mut sim, 0.0, "IN_SP_4").as_deref(), Some("0 4"));
        assert_eq!(sim.watchdog_deadline, None);
    }

    #[test]
    fn heating_reaches_the_setpoint_and_cools_back_when_stopped() {
        let mut sim = RctDigitalSim::default();
        send(&mut sim, 0.0, "OUT_SP_1 80");
        send(&mut sim, 0.0, "START_1");
        sim.step(at(60.0));
        assert!(sim.medium < sim.plate, "the medium lags the plate");
        // Five time constants: within 55 K * e^-5, about 0.37 K.
        sim.step(at(300.0));
        assert_close(sim.plate, 80.0, 0.5);
        assert!(sim.medium < sim.plate, "the medium still lags the plate");
        send(&mut sim, 300.0, "STOP_1");
        sim.step(at(600.0));
        let medium = sim.medium;
        sim.step(at(900.0));
        assert_close(sim.plate, 25.0, 0.01);
        assert!(sim.medium < medium, "the medium cools after the plate");
        assert!(sim.medium > 25.0, "the medium cools slower than the plate");
    }

    #[test]
    fn a_setpoint_below_the_room_leaves_the_plate_at_room_temperature() {
        let mut sim = RctDigitalSim::default();
        send(&mut sim, 0.0, "OUT_SP_1 10");
        send(&mut sim, 0.0, "START_1");
        sim.step(at(600.0));
        assert_close(sim.plate, 25.0, 1e-9);
    }

    #[test]
    fn the_stirrer_ramps_to_its_setpoint_and_back_to_zero() {
        let mut sim = RctDigitalSim::default();
        send(&mut sim, 0.0, "OUT_SP_4 600");
        send(&mut sim, 0.0, "START_4");
        sim.step(at(1.2));
        assert_close(sim.speed, 300.0, 1e-9);
        sim.step(at(2.4));
        assert_close(sim.speed, 600.0, 1e-9);
        assert_eq!(send(&mut sim, 10.0, "IN_PV_4").as_deref(), Some("600 4"));
        send(&mut sim, 10.0, "STOP_4");
        sim.step(at(12.4));
        assert_close(sim.speed, 0.0, 1e-9);
    }

    /// A device heating to 200 °C and stirring at 600 rpm from 0 s.
    fn running(watchdog: Option<u16>) -> RctDigitalSim {
        let mut sim = RctDigitalSim::default();
        for line in ["OUT_SP_1 200", "START_1", "OUT_SP_4 600", "START_4"] {
            send(&mut sim, 0.0, line);
        }
        if let Some(secs) = watchdog {
            let echo = send(&mut sim, 0.0, &format!("OUT_WD1@{secs}"));
            assert_eq!(echo, Some(secs.to_string()));
        }
        sim
    }

    #[test]
    fn silence_past_the_watchdog_time_switches_heating_and_stirring_off() {
        let mut sim = running(Some(20));
        sim.step(at(19.9));
        assert!(sim.heating && sim.stirring && !sim.er02);
        sim.step(at(25.0));
        assert!(!sim.heating && !sim.stirring && sim.er02);
        assert_eq!(sim.watchdog_deadline, None);
        assert_close(sim.speed, 0.0, 1e-9);
    }

    #[test]
    fn state_shows_a_trip_once_stepped_past_the_deadline() {
        let mut sim = running(Some(20));
        let value = |sim: &RctDigitalSim, name| {
            sim.state()
                .into_iter()
                .find(|(n, _)| *n == name)
                .map(|(_, value)| value)
                .expect("the state has the value")
        };
        assert_eq!(value(&sim, "er02"), "off");
        assert_eq!(value(&sim, "heating"), "on");
        // No command after the deadline: stepping alone trips it, as the control port's `state` does.
        sim.step(at(21.0));
        assert_eq!(value(&sim, "er02"), "on");
        assert_eq!(value(&sim, "heating"), "off");
        assert_eq!(value(&sim, "stirring"), "off");
    }

    #[test]
    fn re_arming_in_time_keeps_the_device_running() {
        let mut sim = running(Some(20));
        for secs in [15.0, 30.0, 45.0] {
            assert_eq!(send(&mut sim, secs, "OUT_WD1@20").as_deref(), Some("20"));
        }
        sim.step(at(64.9));
        assert!(sim.heating && sim.stirring && !sim.er02);
    }

    #[test]
    fn only_the_watchdog_command_resets_the_watchdog() {
        let mut sim = running(Some(20));
        for (secs, line) in [
            (5.0, "IN_PV_2"),
            (10.0, "START_4"),
            (15.0, "OUT_SP_4 600"),
            (19.0, "STOP_1"),
        ] {
            send(&mut sim, secs, line);
        }
        sim.step(at(20.0));
        assert!(sim.er02);
    }

    #[test]
    fn er02_keeps_heating_and_stirring_off_until_restart() {
        let mut sim = running(Some(20));
        sim.step(at(30.0));
        for line in ["START_1", "START_4"] {
            send(&mut sim, 30.0, line);
        }
        assert!(!sim.heating && !sim.stirring && sim.er02);
        // Reads, setpoints and the watchdog still work.
        send(&mut sim, 30.0, "OUT_SP_1 50");
        assert_eq!(send(&mut sim, 30.0, "IN_SP_1").as_deref(), Some("50.0 1"));
        assert_eq!(send(&mut sim, 30.0, "OUT_WD1@30").as_deref(), Some("30"));
    }

    #[test]
    fn a_trip_between_two_commands_is_applied_at_the_deadline() {
        // The watchdog trips at 20 s, but the next command comes at 100 s.
        let mut tripped = running(Some(20));
        tripped.step(at(100.0));
        // The same device, told to stop at exactly 20 s.
        let mut stopped = running(None);
        send(&mut stopped, 20.0, "STOP_1");
        send(&mut stopped, 20.0, "STOP_4");
        stopped.step(at(100.0));
        assert_close(tripped.plate, stopped.plate, 1e-9);
        assert_close(tripped.medium, stopped.medium, 1e-9);
        assert_close(tripped.speed, stopped.speed, 1e-9);
        assert!(
            tripped.plate > 25.5,
            "still cooling, so the comparison is not trivial"
        );
    }

    #[test]
    fn custom_physics_changes_the_timings() {
        let mut sim = RctDigitalSim::new(Physics {
            stir_ramp: 100.0,
            plate_tau: Duration::from_secs(600),
            ..Physics::default()
        });
        send(&mut sim, 0.0, "OUT_SP_4 600");
        send(&mut sim, 0.0, "START_4");
        send(&mut sim, 0.0, "OUT_SP_1 80");
        send(&mut sim, 0.0, "START_1");
        sim.step(at(2.4));
        assert_close(sim.speed, 240.0, 1e-9);
        sim.step(at(300.0));
        // Half a time constant: 55 K * (1 - e^-0.5), about 21.6 K up.
        assert_close(sim.plate, 25.0 + 55.0 * (1.0 - (-0.5f64).exp()), 1e-9);
    }
}
