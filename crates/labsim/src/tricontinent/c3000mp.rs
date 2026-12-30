//! The simulated Tricontinent C3000MP syringe pump with its 6-way distribution valve: its commands, from the device's
//! spec (`lab_device_specs::tricontinent::c3000mp`, which the driver reads too), and a model of what happens behind them.
//!
//! In two parts, so that the first can one day come from the device's declaration:
//!
//! - [`C3000mpSim`] is the protocol: which lines the pump accepts and when, its errors, and the steps of a line, one
//!   after another;
//! - `Mechanics` is the physics: a plunger that moves at a velocity, and a valve that takes time to turn.
//!
//! What it does, from the manual (8694-12 H, chapter 5, "Command execution guidelines" and "Status and error codes"):
//!
//! - A busy pump takes reports, `Q`, `T` and `V`; it ignores anything else and answers with a command overflow.
//! - An error in a command comes in the reply to it, and is not repeated.
//! - A blocked plunger stops, drops the rest of the line, and shows the overload in every reply until a `Z`; a move
//!   before that fails with an initialization failure. Blocked during a `Z`, it shows an initialization failure instead.
//! - `T` stops the plunger where it is, drops the rest of the line, and lets a valve that is turning finish.
//! - `V` alone, while the plunger moves, changes that move only.
//!
//! Where the manual is silent or unclear, the model takes the reading that is harder on a driver, or the simplest one:
//!
//! - only `Q` shows that the pump is busy; every other reply says idle, since the manual says not to trust it there;
//! - a line with any command in error is refused whole, where the real pump may run it up to that command;
//! - `Z` stopped or blocked part way leaves the pump not initialized;
//! - an overload leaves `?19` at 1;
//! - the valve turns before a `Z` too, since the manual asks for one before plunger moves only.
//!
//! The model is pure: [`SimDevice::step`] advances it to a time on the run's clock and [`SimDevice::handle`] applies a
//! line at that time, so its tests run on explicit times, with no clock and no socket.

use std::collections::VecDeque;
use std::time::Duration;

use lab_clock::ClockTime;
use lab_device_specs::command::InvalidCommand;
use lab_device_specs::dt::{Address, ErrorCode, Reply, Status};
use lab_device_specs::tricontinent::c3000mp::{
    DEFAULT_TOP_VELOCITY, ImmediateKind, Line, PORT, RunCommand, RunKind, TOP_VELOCITY_WHILE_BUSY,
    VELOCITY_PER_INCREMENT, format,
};
use lab_transport::line::LineCodec;
use lab_transport_specs::line::LineFormat;

use crate::SimDevice;

/// What the simulated pump answers to `?23`; the date is made up.
pub const FIRMWARE: &str = "C3000MP: 010126";
/// What it answers to `?76`: the 6-way distribution valve, and the port settings.
pub const CONFIGURATION: &str = "6WD/9600/100K";

/// The model's constants: the calibration knobs of the simulated device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Physics {
    /// How long the valve takes from one port to the next.
    pub valve_step: Duration,
    /// Where something blocks the plunger, in increments, for tests: the first move to reach it fails with a plunger
    /// overload, and it is gone afterwards.
    pub blocked_at: Option<u16>,
}

impl Default for Physics {
    /// A valve at the manual's 250 ms between neighbouring ports, its slowest, and nothing in the plunger's way.
    fn default() -> Self {
        Self {
            valve_step: Duration::from_millis(250),
            blocked_at: None,
        }
    }
}

/// The plunger and the valve, and what is moving, one thing at a time.
// ponytail: the plunger has no ramps, so a full stroke at 6000 takes 1 s and not 1.25 s; below 2000 the difference is
// under 1%. Add them if a test ever needs the fastest moves' real times.
#[derive(Debug)]
struct Mechanics {
    physics: Physics,
    /// The plunger's position, in increments.
    position: f64,
    /// The port the valve is at, or was at before the turn it is making.
    port: u16,
    motion: Option<Motion>,
}

/// Something moving.
#[derive(Debug)]
enum Motion {
    /// The plunger, to a position in increments, at a velocity in half increments per second.
    Plunger { target: u16, velocity: u16 },
    /// The valve, to a port, with the time it still needs.
    Valve { port: u16, left: Duration },
}

/// How a motion got on.
enum Progress {
    /// It needs more time than it had.
    Moving,
    /// It ended after this long.
    Done(Duration),
    /// The plunger was blocked after this long.
    Blocked(Duration),
}

impl Mechanics {
    /// How long the valve takes to turn to `port`: by one port at a time, from 6 on to 1.
    fn turn_time(&self, port: u16, clockwise: bool) -> Duration {
        let (from, to) = if clockwise {
            (self.port, port)
        } else {
            (port, self.port)
        };
        let ports = *PORT.end();
        self.physics.valve_step * u32::from((to + ports - from) % ports)
    }

    /// Carries on with the motion, if there is one, for at most `time`.
    fn advance(&mut self, time: Duration) -> Progress {
        let progress = match &mut self.motion {
            None => return Progress::Done(Duration::ZERO),
            Some(Motion::Valve { port, left }) => {
                if *left > time {
                    *left -= time;
                    return Progress::Moving;
                }
                self.port = *port;
                Progress::Done(*left)
            }
            Some(Motion::Plunger { target, velocity }) => {
                let target = f64::from(*target);
                let block = self.physics.blocked_at.map(f64::from).filter(|block| {
                    (self.position < *block && *block <= target)
                        || (target <= *block && *block < self.position)
                });
                let end = block.unwrap_or(target);
                let speed = f64::from(*velocity) / f64::from(VELOCITY_PER_INCREMENT);
                let distance = end - self.position;
                let needed = Duration::from_secs_f64(distance.abs() / speed);
                if needed > time {
                    self.position += distance.signum() * speed * time.as_secs_f64();
                    return Progress::Moving;
                }
                self.position = end;
                if block.is_some() {
                    self.physics.blocked_at = None;
                    Progress::Blocked(needed)
                } else {
                    Progress::Done(needed)
                }
            }
        };
        self.motion = None;
        progress
    }
}

/// One step of a line the pump accepted.
#[derive(Debug, Clone, Copy)]
enum Step {
    /// Sets the top velocity of the moves after it.
    SetTopVelocity(u16),
    /// Moves the plunger at the top velocity.
    MoveTo(u16),
    /// Turns the valve.
    Turn { port: u16, clockwise: bool },
    /// The pump no longer knows its position, and resets its top velocity: how `Z` starts.
    Forget,
    /// The pump knows its position: how `Z` ends.
    Initialized,
}

/// A simulated C3000MP, from power-on: not initialized, the plunger at 0 and the valve at port 1.
#[derive(Debug)]
pub struct C3000mpSim {
    /// The line format, which has the pump's address.
    format: LineFormat,
    /// The time the model was last advanced to.
    time: ClockTime,
    mechanics: Mechanics,
    /// The accepted steps still to start.
    steps: VecDeque<Step>,
    /// The top velocity of the next move, in half increments per second.
    top_velocity: u16,
    initialized: bool,
    /// The error every reply shows since the plunger was blocked, until a `Z`.
    blocked: Option<ErrorCode>,
}

impl C3000mpSim {
    /// A pump at power-on that reads and answers lines in `format`, with the given constants.
    pub fn new(format: LineFormat, physics: Physics) -> Self {
        Self {
            format,
            time: ClockTime::START,
            mechanics: Mechanics {
                physics,
                position: 0.0,
                port: *PORT.start(),
                motion: None,
            },
            steps: VecDeque::new(),
            top_velocity: DEFAULT_TOP_VELOCITY,
            initialized: false,
            blocked: None,
        }
    }

    fn busy(&self) -> bool {
        self.mechanics.motion.is_some() || !self.steps.is_empty()
    }

    /// Runs the accepted steps, one after another, up to `to`.
    fn advance(&mut self, to: ClockTime) {
        loop {
            match self.mechanics.advance(to - self.time) {
                Progress::Moving => break,
                Progress::Done(after) => self.time = self.time + after,
                Progress::Blocked(after) => {
                    self.time = self.time + after;
                    // Only a `Z` moves the plunger of a pump that is not initialized.
                    self.blocked = Some(if self.initialized {
                        ErrorCode::PlungerOverload
                    } else {
                        ErrorCode::InitializationFailure
                    });
                    self.steps.clear();
                }
            }
            let Some(step) = self.steps.pop_front() else {
                break;
            };
            self.start(step);
        }
        self.time = to;
    }

    fn start(&mut self, step: Step) {
        match step {
            Step::SetTopVelocity(velocity) => self.top_velocity = velocity,
            Step::MoveTo(target) => {
                self.mechanics.motion = Some(Motion::Plunger {
                    target,
                    velocity: self.top_velocity,
                });
            }
            Step::Turn { port, clockwise } => {
                let left = self.mechanics.turn_time(port, clockwise);
                self.mechanics.motion = Some(Motion::Valve { port, left });
            }
            Step::Forget => {
                self.initialized = false;
                self.blocked = None;
                self.top_velocity = DEFAULT_TOP_VELOCITY;
            }
            Step::Initialized => self.initialized = true,
        }
    }

    /// Accepts the commands of a line to run, or says why not, in which case none of them runs.
    fn run(&mut self, commands: &[RunCommand]) -> Result<(), ErrorCode> {
        if self.busy() {
            return self.change_velocity(commands);
        }
        let mut initialized = self.initialized;
        let mut overload = self.blocked == Some(ErrorCode::PlungerOverload);
        let mut steps = VecDeque::new();
        for command in commands {
            let kind = command.kind();
            if overload
                && matches!(
                    kind,
                    RunKind::MoveTo | RunKind::TurnClockwise | RunKind::TurnCounterclockwise
                )
            {
                return Err(ErrorCode::InitializationFailure);
            }
            match (kind, command.args()) {
                (RunKind::Initialize, &[_, _, output]) => {
                    (initialized, overload) = (true, false);
                    // ponytail: every drive runs at the default velocity, right for 0 to 2, one per syringe size; the
                    // manual gives the others their own. The short way back from the stop is left out too.
                    steps.extend([
                        Step::Forget,
                        Step::Turn {
                            port: output,
                            clockwise: true,
                        },
                        Step::MoveTo(0),
                        Step::Initialized,
                    ]);
                }
                (RunKind::MoveTo, &[position]) => {
                    if !initialized {
                        return Err(ErrorCode::NotInitialized);
                    }
                    steps.push_back(Step::MoveTo(position));
                }
                (RunKind::TurnClockwise, &[port]) => steps.push_back(Step::Turn {
                    port,
                    clockwise: true,
                }),
                (RunKind::TurnCounterclockwise, &[port]) => steps.push_back(Step::Turn {
                    port,
                    clockwise: false,
                }),
                (RunKind::SetTopVelocity, &[velocity]) => {
                    steps.push_back(Step::SetTopVelocity(velocity))
                }
                // `N0`: the pump is always in this mode here.
                _ => {}
            }
        }
        self.steps = steps;
        // Starts the first step at once, so a `Q` right after shows the pump busy.
        self.advance(self.time);
        Ok(())
    }

    /// What a busy pump does with a line to run: `V` alone changes the current move, and anything else is ignored.
    fn change_velocity(&mut self, commands: &[RunCommand]) -> Result<(), ErrorCode> {
        let [command] = commands else {
            return Err(ErrorCode::CommandOverflow);
        };
        let (RunKind::SetTopVelocity, &[new]) = (command.kind(), command.args()) else {
            return Err(ErrorCode::CommandOverflow);
        };
        if !TOP_VELOCITY_WHILE_BUSY.contains(&new) {
            return Err(ErrorCode::InvalidOperand);
        }
        if let Some(Motion::Plunger { velocity, .. }) = &mut self.mechanics.motion {
            *velocity = new;
        }
        Ok(())
    }

    /// Stops the plunger and drops the steps not started; a valve that is turning finishes.
    fn stop(&mut self) {
        self.steps.clear();
        if let Some(Motion::Plunger { .. }) = self.mechanics.motion {
            self.mechanics.motion = None;
        }
    }
}

impl Default for C3000mpSim {
    /// A pump at address 1, with [`Physics::default`].
    fn default() -> Self {
        Self::new(format(Address::FIRST), Physics::default())
    }
}

impl SimDevice for C3000mpSim {
    type Request = String;
    type Reply = String;
    type Codec = LineCodec;

    fn codec(&self) -> LineCodec {
        LineCodec::device(self.format)
    }

    fn step(&mut self, now: ClockTime) {
        self.advance(now);
    }

    /// Whether the pump is busy and initialized, the error since the plunger was blocked, then the plunger's position and the valve's port.
    fn state(&self) -> Vec<(&'static str, String)> {
        let yes = |flag: bool| if flag { "yes" } else { "no" }.to_owned();
        vec![
            ("busy", yes(self.busy())),
            ("initialized", yes(self.initialized)),
            (
                "error",
                self.blocked
                    .map_or("none".into(), |error| error.to_string()),
            ),
            ("position", format!("{:.0}", self.mechanics.position)),
            ("port", self.mechanics.port.to_string()),
        ]
    }

    /// Applies one line at the time of the last [`step`](SimDevice::step), and answers it at once, before what it
    /// started ends; a line to another address gets no answer.
    fn handle(&mut self, line: String) -> Option<String> {
        if !line.starts_with(self.format.prefix) {
            return None;
        }
        let mut data = String::new();
        let mut busy = false;
        let result = match Line::parse(&self.format, &line) {
            Err(InvalidCommand::OutOfRange(_)) => Err(ErrorCode::InvalidOperand),
            Err(InvalidCommand::Malformed(_)) => Err(ErrorCode::InvalidCommand),
            Ok(Line::Run(line)) => self.run(line.commands()),
            Ok(Line::Immediate(command)) => {
                match command.kind() {
                    ImmediateKind::Stop => self.stop(),
                    ImmediateKind::Status => busy = self.busy(),
                    ImmediateKind::Position => data = format!("{:.0}", self.mechanics.position),
                    ImmediateKind::Port => data = self.mechanics.port.to_string(),
                    ImmediateKind::Initialized => data = u8::from(self.initialized).to_string(),
                    ImmediateKind::Firmware => data = FIRMWARE.into(),
                    ImmediateKind::Configuration => data = CONFIGURATION.into(),
                }
                Ok(())
            }
        };
        let error = result.err().or(self.blocked);
        let status = Status { busy, error };
        Some(Reply { status, data }.line())
    }
}

#[cfg(test)]
mod tests {
    use lab_device_specs::dt::CommandTable;
    use lab_device_specs::dt::Data;
    use lab_device_specs::tricontinent::c3000mp::{ImmediateCommand, RunLine};
    use lab_device_specs::variants::Variants;

    use super::*;

    fn at(secs: f64) -> ClockTime {
        ClockTime::START + Duration::from_secs_f64(secs)
    }

    /// Sends `line` at `secs` on the run's clock, as the device port does: step, then handle.
    fn send(sim: &mut C3000mpSim, secs: f64, line: &str) -> Reply {
        sim.step(at(secs));
        let reply = sim.handle(format!("/1{line}")).expect("the pump answers");
        Reply::parse(&reply).expect("a DT reply")
    }

    /// Sends a line the pump accepts.
    fn accept(sim: &mut C3000mpSim, secs: f64, line: &str) {
        assert_eq!(send(sim, secs, line).status.error, None, "{line}");
    }

    fn refuse(sim: &mut C3000mpSim, secs: f64, line: &str, error: ErrorCode) {
        assert_eq!(send(sim, secs, line).status.error, Some(error), "{line}");
    }

    fn busy(sim: &mut C3000mpSim, secs: f64) -> bool {
        send(sim, secs, "Q").status.busy
    }

    fn data(sim: &mut C3000mpSim, secs: f64, line: &str) -> String {
        send(sim, secs, line).data
    }

    /// A pump initialized at 0 s with port 1 as its output, where the valve and the plunger already are.
    fn initialized(physics: Physics) -> C3000mpSim {
        let mut sim = C3000mpSim::new(format(Address::FIRST), physics);
        accept(&mut sim, 0.0, "Z0,6,1R");
        assert_eq!(data(&mut sim, 0.0, "?19"), "1");
        sim
    }

    fn ready() -> C3000mpSim {
        initialized(Physics::default())
    }

    #[test]
    fn a_move_takes_the_time_its_velocity_says() {
        let mut sim = ready();
        // 1500 increments at 500 a second.
        accept(&mut sim, 0.0, "V1000A1500R");
        assert!(busy(&mut sim, 0.0));
        assert_eq!(data(&mut sim, 1.0, "?"), "500");
        assert!(busy(&mut sim, 2.99));
        assert!(!busy(&mut sim, 3.0));
        assert_eq!(data(&mut sim, 3.0, "?"), "1500");
        // The velocity stays for the next move, which goes the other way.
        accept(&mut sim, 10.0, "A500R");
        assert_eq!(data(&mut sim, 11.0, "?"), "1000");
        assert!(!busy(&mut sim, 12.0));
    }

    #[test]
    fn the_valve_takes_250_ms_for_each_port_it_passes() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "I3R");
        assert!(busy(&mut sim, 0.49));
        assert_eq!(data(&mut sim, 0.49, "?6"), "1");
        assert!(!busy(&mut sim, 0.5));
        assert_eq!(data(&mut sim, 0.5, "?6"), "3");
        // Clockwise from 3 to 2 is five ports on, and counterclockwise one back.
        accept(&mut sim, 1.0, "I2R");
        assert!(busy(&mut sim, 2.24));
        assert!(!busy(&mut sim, 2.25));
        accept(&mut sim, 3.0, "O1R");
        assert!(!busy(&mut sim, 3.25));
        // Already there.
        accept(&mut sim, 4.0, "I1R");
        assert!(!busy(&mut sim, 4.0));
    }

    #[test]
    fn the_commands_of_a_line_run_one_after_another() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "I2V1000A500I3A0R");
        assert_eq!(data(&mut sim, 0.25, "?6"), "2");
        assert_eq!(data(&mut sim, 1.25, "?"), "500");
        assert_eq!(data(&mut sim, 1.5, "?6"), "3");
        assert!(busy(&mut sim, 2.49));
        assert!(!busy(&mut sim, 2.5));
        // The same line with nothing asked in between ends the same.
        let mut unwatched = ready();
        accept(&mut unwatched, 0.0, "I2V1000A500I3A0R");
        unwatched.step(at(2.5));
        assert_eq!(unwatched.state(), sim.state());
    }

    #[test]
    fn a_busy_pump_ignores_all_but_reports_and_velocity() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "V1000A1500R");
        for line in ["A0R", "I2R", "N0R", "Z0,6,1R", "V500A0R"] {
            refuse(&mut sim, 1.0, line, ErrorCode::CommandOverflow);
        }
        // The error came in the reply, and is not repeated.
        assert_eq!(send(&mut sim, 1.0, "Q").status.error, None);
        for line in ["?", "?6", "?19", "?23", "?76"] {
            accept(&mut sim, 1.0, line);
        }
        assert!(!busy(&mut sim, 3.0));
        assert_eq!(data(&mut sim, 3.0, "?"), "1500");
    }

    #[test]
    fn velocity_alone_changes_the_current_move_only() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "V1000A1500R");
        accept(&mut sim, 1.0, "V2000R");
        refuse(&mut sim, 1.0, "V2001R", ErrorCode::InvalidOperand);
        assert!(busy(&mut sim, 1.99));
        assert!(!busy(&mut sim, 2.0));
        // Back at 500 increments a second.
        accept(&mut sim, 2.0, "A500R");
        assert_eq!(data(&mut sim, 3.0, "?"), "1000");
        // An idle pump takes it for the moves to come.
        accept(&mut sim, 5.0, "V6000R");
        accept(&mut sim, 5.0, "A3000R");
        assert_eq!(data(&mut sim, 5.5, "?"), "2000");
    }

    #[test]
    fn a_stop_leaves_the_plunger_where_it_is_and_drops_the_rest() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "V1000A1500I4R");
        accept(&mut sim, 1.0, "T");
        assert!(!busy(&mut sim, 1.0));
        assert_eq!(data(&mut sim, 9.0, "?"), "500");
        assert_eq!(data(&mut sim, 9.0, "?6"), "1");
        accept(&mut sim, 9.0, "A0R");
    }

    #[test]
    fn a_stop_lets_the_valve_finish_its_turn() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "I3A1500R");
        accept(&mut sim, 0.1, "T");
        assert!(busy(&mut sim, 0.49));
        assert!(!busy(&mut sim, 0.5));
        assert_eq!(data(&mut sim, 9.0, "?6"), "3");
        assert_eq!(data(&mut sim, 9.0, "?"), "0");
    }

    #[test]
    fn only_the_status_query_shows_the_pump_busy() {
        let mut sim = ready();
        assert!(!send(&mut sim, 0.0, "A1500R").status.busy);
        assert!(!send(&mut sim, 0.1, "?").status.busy);
        assert!(busy(&mut sim, 0.1));
    }

    #[test]
    fn the_plunger_moves_only_once_initialized() {
        let mut sim = C3000mpSim::default();
        assert_eq!(data(&mut sim, 0.0, "?19"), "0");
        refuse(&mut sim, 0.0, "A100R", ErrorCode::NotInitialized);
        assert_eq!(send(&mut sim, 0.0, "Q").status.error, None);
        accept(&mut sim, 0.0, "I2R");
        accept(&mut sim, 1.0, "Z0,6,1A100R");
        sim.step(at(9.0));
        assert_eq!(data(&mut sim, 9.0, "?19"), "1");
        assert_eq!(data(&mut sim, 9.0, "?"), "100");
    }

    #[test]
    fn initializing_empties_the_syringe_through_the_output_and_resets_the_velocity() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "V6000A1400R");
        accept(&mut sim, 1.0, "Z0,1,3R");
        // Two ports on in 0.5 s, before the plunger moves, then 1400 increments at 700 a second.
        assert_eq!(data(&mut sim, 1.5, "?6"), "3");
        assert_eq!(data(&mut sim, 1.5, "?"), "1400");
        assert_eq!(data(&mut sim, 2.5, "?"), "700");
        assert_eq!(data(&mut sim, 2.5, "?19"), "0");
        assert!(busy(&mut sim, 3.49));
        assert!(!busy(&mut sim, 3.5));
        assert_eq!(data(&mut sim, 3.5, "?19"), "1");
        accept(&mut sim, 4.0, "A1400R");
        assert_eq!(data(&mut sim, 5.0, "?"), "700");
    }

    #[test]
    fn initializing_stopped_part_way_leaves_the_pump_not_initialized() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "V6000A1400R");
        accept(&mut sim, 1.0, "Z0,6,1R");
        accept(&mut sim, 2.0, "T");
        assert_eq!(data(&mut sim, 2.0, "?"), "700");
        refuse(&mut sim, 2.0, "A0R", ErrorCode::NotInitialized);
    }

    /// A pump whose plunger is blocked at 1000 increments, once.
    fn blocked() -> C3000mpSim {
        initialized(Physics {
            blocked_at: Some(1000),
            ..Physics::default()
        })
    }

    #[test]
    fn a_blocked_plunger_overloads_until_initialized() {
        let mut sim = blocked();
        accept(&mut sim, 0.0, "V1000A1500I2R");
        // Accepted, and blocked 2 s later: the reply to the move could not say.
        assert_eq!(send(&mut sim, 1.99, "Q").status.error, None);
        for line in ["Q", "?", "?6", "T"] {
            refuse(&mut sim, 2.0, line, ErrorCode::PlungerOverload);
        }
        assert!(!busy(&mut sim, 2.0));
        assert_eq!(data(&mut sim, 2.0, "?"), "1000");
        assert_eq!(data(&mut sim, 9.0, "?6"), "1");
        for line in ["A0R", "I2R", "O2R"] {
            refuse(&mut sim, 9.0, line, ErrorCode::InitializationFailure);
        }
        refuse(&mut sim, 9.0, "Q", ErrorCode::PlungerOverload);
        accept(&mut sim, 9.0, "Z0,6,1R");
        assert!(!busy(&mut sim, 20.0));
        accept(&mut sim, 20.0, "A1500R");
        assert_eq!(data(&mut sim, 30.0, "?"), "1500");
    }

    #[test]
    fn a_plunger_blocked_while_initializing_fails_it() {
        let mut sim = ready();
        accept(&mut sim, 0.0, "A1500R");
        sim.step(at(9.0));
        sim.mechanics.physics.blocked_at = Some(1000);
        accept(&mut sim, 9.0, "Z0,6,1R");
        refuse(&mut sim, 20.0, "Q", ErrorCode::InitializationFailure);
        refuse(&mut sim, 20.0, "A0R", ErrorCode::NotInitialized);
        accept(&mut sim, 20.0, "Z0,6,1R");
        assert_eq!(data(&mut sim, 30.0, "?19"), "1");
    }

    #[test]
    fn a_line_the_spec_rejects_runs_nothing() {
        let mut sim = ready();
        for (line, error) in [
            ("A3001R", ErrorCode::InvalidOperand),
            ("A100I7R", ErrorCode::InvalidOperand),
            ("X5R", ErrorCode::InvalidCommand),
            ("A100", ErrorCode::InvalidCommand),
            ("R", ErrorCode::InvalidCommand),
        ] {
            refuse(&mut sim, 0.0, line, error);
        }
        let status = send(&mut sim, 9.0, "Q").status;
        assert_eq!((status.busy, status.error), (false, None));
        assert_eq!(data(&mut sim, 9.0, "?"), "0");
    }

    #[test]
    fn another_pumps_line_gets_no_answer() {
        assert_eq!(ready().handle("/2Q".into()), None);
    }

    #[test]
    fn every_command_replies_with_the_data_the_spec_says() {
        for &kind in RunKind::ALL {
            let args: Vec<_> = kind
                .spec()
                .args
                .iter()
                .map(|range| *range.start())
                .collect();
            let command = RunCommand::new(kind, &args).expect("the lowest arguments are accepted");
            let line = Line::Run(RunLine::new(vec![command]).expect("one command makes a line"));
            assert_eq!(data(&mut ready(), 0.0, &line.text()), "", "{kind:?}");
        }
        for &kind in ImmediateKind::ALL {
            let command = ImmediateCommand::new(kind, &[]).expect("it has no arguments");
            let line = Line::Immediate(command.clone());
            let reply = send(&mut ready(), 0.0, &line.text());
            match kind.spec().data {
                Data::Nothing => assert_eq!(reply.data, "", "{kind:?}"),
                Data::Number(_) => assert!(command.parse_number(&reply).is_ok(), "{kind:?}"),
                Data::Text => assert!(!reply.data.is_empty(), "{kind:?}"),
            }
        }
    }
}
