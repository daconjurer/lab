//! The Tricontinent C3000MP syringe pump with its 6-way distribution valve: DT lines over its RS-232 or RS-485 port,
//! reached through a serial device server, with the line transport.
//!
//! The commands, their ranges, the line format and the replies come from the device's spec,
//! `lab_device_specs::tricontinent::c3000mp`, which the simulated pump reads too; it cites the manual.
//!
//! [`C3000mpDeviceClient`] has one method per command, taking and returning bare values in the device's units
//! (increments, half increments per second, port numbers); [`C3000mpDriver`] implements the lab capabilities on it
//! ([`VolumeControl`], [`ValvePositioning`], [`Initialising`]), and is the one place where those values become
//! quantities, for the [`Syringe`] fitted.
//!
//! The pump has no comms watchdog: when the host goes silent it finishes what it was told to do
//! (`tricontinent_c3000mp.no_watchdog`).
//!
//! What the device does for the lab, and the tests that verify it, are recorded in
//! `requirements/devices/tricontinent-c3000mp.md`.

use std::fmt;
use std::ops::RangeInclusive;
use std::time::Duration;

use lab_capabilities::initialising::v1::{Initialising, InitialisingState};
use lab_capabilities::valve_positioning::v1::{
    ValvePositioning, ValvePositioningLimits, ValvePositioningState,
};
use lab_capabilities::volume_control::v1::{
    VolumeControl, VolumeControlLimits, VolumeControlState,
};
use lab_capabilities::{CapabilityError, Limited, Stateful};
use lab_clock::Clock;
use lab_device_specs::command::{InvalidCommand, MalformedReply, OutOfRange};
use lab_device_specs::dt::{Address, ErrorCode, Reply, Status};
use lab_device_specs::tricontinent::c3000mp::{
    self as spec, ImmediateCommand, ImmediateKind, Line, PORT, RunCommand, RunKind, RunLine,
    STROKE, TOP_VELOCITY, VALVE_TYPE, VELOCITY_PER_INCREMENT,
};
use lab_quantities::{FlowRate, InvalidQuantity, Limits, Volume};
use lab_transport::TransportError;
use lab_transport::line::LineTransport;
use tokio::net::ToSocketAddrs;

use crate::shared::reading;

/// The C3000MP's DT commands, one method each, over one connection.
///
/// The pump answers every line at once, before what it started ends, so a method that starts a move returns once the
/// pump accepts it, and [`status`](Self::status) says when it ends.
/// The error in a reply fails the call with [`C3000mpError::Pump`], except in [`status`](Self::status), which returns
/// it.
#[derive(Debug)]
pub struct C3000mpDeviceClient {
    /// The connection to the device, speaking the spec's format at the pump's address.
    transport: LineTransport,
}

/// Why a command failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum C3000mpError {
    /// The transport failed: `Timeout`, `Disconnected` or `Malformed` (not a line in the format).
    Transport(TransportError),
    /// A reply that does not say what the command expects; or a command the spec does not accept, which would be a bug
    /// in this client.
    Malformed(String),
    /// An argument outside what its command accepts; nothing was sent.
    OutOfRange {
        /// The argument given.
        value: u16,
        /// The values the command accepts.
        range: RangeInclusive<u16>,
    },
    /// The error the pump reported in its reply: the command's own, or one that stays until the pump is initialised
    /// again, such as an overload.
    Pump(ErrorCode),
}

impl C3000mpDeviceClient {
    /// Connects to the pump at `address` (in practice, to the serial device server in front of it),
    /// within `timeout`, which then bounds every command; the timeout runs on `clock`.
    pub async fn connect(
        addr: impl ToSocketAddrs,
        address: Address,
        timeout: Duration,
        clock: Clock,
    ) -> Result<Self, C3000mpError> {
        let transport =
            LineTransport::connect_tcp(addr, spec::format(address), timeout, clock).await?;
        Ok(Self { transport })
    }

    /// Starts initialising in normal increment mode (`N0Z<drive>,<input>,<output>`), which pushes the syringe's liquid
    /// out through the `output` port; within the spec's `DRIVE` and `PORT`.
    /// It is what clears an overload or a failed initialisation, so a reply that still shows one does not fail it.
    // Implements: tricontinent_c3000mp.initialise_clears_errors
    pub async fn initialise(
        &mut self,
        drive: u16,
        input: u16,
        output: u16,
    ) -> Result<(), C3000mpError> {
        let result = self
            .run(&[
                (RunKind::SetNormalIncrements, &[]),
                (RunKind::Initialize, &[drive, input, output]),
            ])
            .await;
        match result {
            // Not this line's: what the pump shows until it is initialised, which this line starts.
            // Had it refused the line, the reply would show that error instead, as the newest.
            Err(C3000mpError::Pump(error)) if shown_until_initialised(error) => Ok(()),
            result => result,
        }
    }

    /// Starts turning the valve clockwise to a port within the spec's `PORT` (`I<port>`).
    pub async fn turn_clockwise(&mut self, port: u16) -> Result<(), C3000mpError> {
        self.run(&[(RunKind::TurnClockwise, &[port])]).await
    }

    /// Starts turning the valve counterclockwise to a port within the spec's `PORT` (`O<port>`).
    pub async fn turn_counterclockwise(&mut self, port: u16) -> Result<(), C3000mpError> {
        self.run(&[(RunKind::TurnCounterclockwise, &[port])]).await
    }

    /// Changes the velocity of the move under way, in half increments per second (`V<velocity>`).
    /// Without one it has no effect on later moves, since each [`move_to`](Self::move_to) sets its own.
    /// The velocity is within the spec's `TOP_VELOCITY`; during a move the pump accepts only its
    /// `TOP_VELOCITY_WHILE_BUSY`, which the client leaves to the pump to check, since only the pump knows it is moving.
    pub async fn set_top_velocity(&mut self, velocity: u16) -> Result<(), C3000mpError> {
        self.run(&[(RunKind::SetTopVelocity, &[velocity])]).await
    }

    /// Starts moving the plunger to a position, in increments within the spec's `POSITION`, at a top velocity in half
    /// increments per second within its `TOP_VELOCITY` (`V<velocity>A<position>`).
    /// Both go on one line, since initialising resets the velocity.
    pub async fn move_to(&mut self, position: u16, velocity: u16) -> Result<(), C3000mpError> {
        self.run(&[
            (RunKind::SetTopVelocity, &[velocity]),
            (RunKind::MoveTo, &[position]),
        ])
        .await
    }

    /// Stops the plunger and drops the rest of the line (`T`); a valve that is turning finishes.
    pub async fn stop(&mut self) -> Result<(), C3000mpError> {
        self.query(ImmediateKind::Stop).await.map(drop)
    }

    /// Whether the pump is busy, and its error (`Q`), which is returned and does not fail the call.
    pub async fn status(&mut self) -> Result<Status, C3000mpError> {
        let line = Line::Immediate(ImmediateCommand::new(ImmediateKind::Status, &[])?);
        Ok(self.exchange(&line).await?.status)
    }

    /// The plunger's position, in increments (`?`).
    pub async fn position(&mut self) -> Result<u16, C3000mpError> {
        self.number(ImmediateKind::Position).await
    }

    /// The port the valve is at (`?6`).
    pub async fn port(&mut self) -> Result<u16, C3000mpError> {
        self.number(ImmediateKind::Port).await
    }

    /// Whether the pump has been initialised since it was switched on (`?19`).
    pub async fn initialised(&mut self) -> Result<bool, C3000mpError> {
        Ok(self.number(ImmediateKind::Initialized).await? == 1)
    }

    /// The firmware's version, as the pump sends it (`?23`).
    pub async fn firmware(&mut self) -> Result<String, C3000mpError> {
        Ok(self.query(ImmediateKind::Firmware).await?.data)
    }

    /// The valve's type and the serial and CAN rates, as the pump sends them (`?76`).
    pub async fn configuration(&mut self) -> Result<String, C3000mpError> {
        Ok(self.query(ImmediateKind::Configuration).await?.data)
    }

    /// Sends a line of commands to run, and checks that the pump accepted it.
    async fn run(&mut self, commands: &[(RunKind, &[u16])]) -> Result<(), C3000mpError> {
        let commands = commands
            .iter()
            .map(|(kind, args)| RunCommand::new(*kind, args))
            .collect::<Result<_, _>>()?;
        let line = Line::Run(RunLine::new(commands)?);
        accepted(self.exchange(&line).await?).map(drop)
    }

    /// Sends a report, or the stop, and returns its reply if it has no error.
    async fn query(&mut self, kind: ImmediateKind) -> Result<Reply, C3000mpError> {
        let line = Line::Immediate(ImmediateCommand::new(kind, &[])?);
        accepted(self.exchange(&line).await?)
    }

    /// Sends a report and parses the number in its reply.
    async fn number(&mut self, kind: ImmediateKind) -> Result<u16, C3000mpError> {
        let reply = self.query(kind).await?;
        Ok(ImmediateCommand::new(kind, &[])?.parse_number(&reply)?)
    }

    /// Sends one line and returns the reply, whatever its status.
    async fn exchange(&mut self, line: &Line) -> Result<Reply, C3000mpError> {
        let reply = self.transport.request(&line.text(), &[]).await?;
        Ok(Reply::parse(&reply)?)
    }
}

/// Whether the pump keeps showing `error` in its replies until it is initialised, whatever they answer.
fn shown_until_initialised(error: ErrorCode) -> bool {
    matches!(
        error,
        ErrorCode::PlungerOverload | ErrorCode::ValveOverload | ErrorCode::InitializationFailure
    )
}

/// `reply` unless the pump reports an error in it.
fn accepted(reply: Reply) -> Result<Reply, C3000mpError> {
    match reply.status.error {
        None => Ok(reply),
        Some(error) => Err(C3000mpError::Pump(error)),
    }
}

impl From<TransportError> for C3000mpError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

impl From<InvalidCommand> for C3000mpError {
    fn from(e: InvalidCommand) -> Self {
        match e {
            InvalidCommand::OutOfRange(OutOfRange { value, range }) => {
                Self::OutOfRange { value, range }
            }
            InvalidCommand::Malformed(_) => Self::Malformed(e.to_string()),
        }
    }
}

impl From<MalformedReply> for C3000mpError {
    fn from(MalformedReply(why): MalformedReply) -> Self {
        Self::Malformed(why)
    }
}

impl fmt::Display for C3000mpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => e.fmt(f),
            Self::Malformed(why) => write!(f, "malformed: {why}"),
            Self::OutOfRange { value, range } => {
                write!(f, "{value} is outside {} to {}", range.start(), range.end())
            }
            Self::Pump(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for C3000mpError {}

/// The syringe fitted, one of the sizes the manual gives flow rates for, or its smallest, 50 µL.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Syringe {
    /// 50 µL.
    Ul50,
    /// 100 µL.
    Ul100,
    /// 250 µL.
    Ul250,
    /// 500 µL.
    Ul500,
    /// 1 mL.
    Ml1,
    /// 2.5 mL.
    Ml2_5,
    /// 5 mL.
    Ml5,
    /// 12.5 mL.
    Ml12_5,
}

/// The fastest flow the manual recommends through the 6-way valve, 1500 µL/s, in mL/min.
const VALVE_FLOW: f64 = 90.0;

impl Syringe {
    /// What it holds at the plunger's full stroke, in mL.
    fn milliliters(self) -> f64 {
        match self {
            Self::Ul50 => 0.05,
            Self::Ul100 => 0.1,
            Self::Ul250 => 0.25,
            Self::Ul500 => 0.5,
            Self::Ml1 => 1.0,
            Self::Ml2_5 => 2.5,
            Self::Ml5 => 5.0,
            Self::Ml12_5 => 12.5,
        }
    }

    /// How `Z` drives the plunger, which the manual recommends by size: at full force from 1 mL, at half for 250 and
    /// 500 µL, and at a third below.
    fn drive(self) -> u16 {
        match self {
            Self::Ul50 | Self::Ul100 => 2,
            Self::Ul250 | Self::Ul500 => 1,
            Self::Ml1 | Self::Ml2_5 | Self::Ml5 | Self::Ml12_5 => 0,
        }
    }

    /// The volume one increment moves, in mL.
    fn increment(self) -> f64 {
        self.milliliters() / f64::from(STROKE)
    }

    /// The flow rate one unit of velocity gives, in mL/min.
    fn velocity_unit(self) -> f64 {
        self.increment() / f64::from(VELOCITY_PER_INCREMENT) * 60.0
    }

    /// The limits of a pump with this syringe, known without a connection, for
    /// [`Offered::with_limits`](lab_capabilities::Offered::with_limits): its whole volume, and flow rates from the
    /// slowest velocity up to the fastest or to the 1500 µL/s recommended through the valve, whichever is lower.
    pub fn limits(self) -> Result<VolumeControlLimits, InvalidQuantity> {
        let ml = Volume::from_milliliters;
        let ml_per_min = FlowRate::from_milliliters_per_minute;
        let unit = self.velocity_unit();
        Ok(VolumeControlLimits {
            volume: Limits {
                min: ml(0.0)?,
                max: ml(self.milliliters())?,
                step: None,
            },
            rate: Limits {
                min: ml_per_min(unit)?,
                max: ml_per_min((unit * f64::from(*TOP_VELOCITY.end())).min(VALVE_FLOW))?,
                step: None,
            },
            volume_resolution: ml(self.increment())?,
            rate_resolution: ml_per_min(unit)?,
        })
    }
}

/// How the pump is set up, which it cannot tell, so it comes from the cell's configuration.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct C3000mpConfig {
    /// The syringe fitted.
    pub syringe: Syringe,
    /// The port initialising draws from, by a small stroke on its way.
    pub input: u8,
    /// The port initialising pushes the syringe's liquid out through: the one that leads to waste.
    pub waste: u8,
}

/// The C3000MP as lab capabilities: [`VolumeControl`], [`ValvePositioning`] and [`Initialising`] over one connected
/// [`C3000mpDeviceClient`].
///
/// It neither connects nor reconnects: whoever owns the device builds a new one on every connection.
/// It never initialises the pump by itself, since that pushes the syringe's liquid out, and never sends a move twice.
/// It takes values within [`Syringe::limits`] and its declared ports ([`Limited`]), as
/// [`Offered`](lab_capabilities::Offered) checks; the spec's ranges stay checked by the client, as a last guard.
/// The volume held is always read from the plunger's position, never added up from the moves.
/// The position means nothing until the pump is initialised, so reading the volume fails until then.
/// An error the pump reports fails the call with [`CapabilityError::Device`], and a move it ignored because it was
/// busy with [`CapabilityError::Busy`]; only a stop succeeds past an overload, which has already ended the move.
#[derive(Debug)]
pub struct C3000mpDriver {
    /// The connection to the device.
    client: C3000mpDeviceClient,
    config: C3000mpConfig,
}

impl C3000mpDriver {
    /// The capabilities of the pump behind `client`, set up as `config` says.
    /// It only reads from the pump: fails if `config` names a port the valve does not have, or if the pump is not set
    /// up for the 6-way distribution valve, whose ports another valve would not turn to.
    // Implements: tricontinent_c3000mp.connecting_moves_nothing, tricontinent_c3000mp.setup_checked
    pub async fn new(
        mut client: C3000mpDeviceClient,
        config: C3000mpConfig,
    ) -> Result<Self, CapabilityError> {
        let ports = <Self as Limited<ValvePositioningLimits>>::limits();
        ports.check(config.input)?;
        ports.check(config.waste)?;
        // Read past an error the pump shows until it is initialised, which this driver can still do.
        let command =
            ImmediateCommand::new(ImmediateKind::Configuration, &[]).map_err(C3000mpError::from)?;
        let reply = client.exchange(&Line::Immediate(command)).await?;
        if reply.data.split('/').next() != Some(VALVE_TYPE) {
            return Err(CapabilityError::Device(format!(
                "the pump is not set up for the 6-way distribution valve ({VALVE_TYPE}): {:?}",
                reply.data
            )));
        }
        Ok(Self { client, config })
    }

    /// Whether the pump is busy; an error it shows fails the call.
    // Implements: tricontinent_c3000mp.overload_reported
    async fn busy(&mut self) -> Result<bool, CapabilityError> {
        let status = self.client.status().await?;
        match status.error {
            None => Ok(status.busy),
            Some(error) => Err(C3000mpError::Pump(error).into()),
        }
    }
}

impl Limited<ValvePositioningLimits> for C3000mpDriver {
    /// The ports of the 6-way distribution valve.
    fn limits() -> ValvePositioningLimits {
        ValvePositioningLimits {
            ports: *PORT.end() as u8,
        }
    }
}

impl From<C3000mpError> for CapabilityError {
    /// A broken or timed-out connection is [`Unavailable`](Self::Unavailable): the transport has closed its
    /// connection, and a new connection is the owner's to make.
    /// A command overflow is [`Busy`](Self::Busy), and any other error of the pump's [`Device`](Self::Device), as is a
    /// reply that makes no sense, and an argument the spec refuses, which the limits should have caught first.
    fn from(error: C3000mpError) -> Self {
        match error {
            C3000mpError::Transport(TransportError::Timeout | TransportError::Disconnected(_)) => {
                Self::Unavailable(error.to_string())
            }
            C3000mpError::Pump(ErrorCode::CommandOverflow) => Self::Busy,
            C3000mpError::Transport(TransportError::Malformed(_))
            | C3000mpError::Malformed(_)
            | C3000mpError::OutOfRange { .. }
            | C3000mpError::Pump(_) => Self::Device(error.to_string()),
        }
    }
}

/// `value` as a whole number of `unit`s, the nearest: a volume in increments, or a flow rate in units of velocity.
/// The limits keep it within a `u16`.
fn nearest(value: f64, unit: f64) -> u16 {
    (value / unit).round() as u16
}

impl Stateful<VolumeControlState> for C3000mpDriver {
    /// Asks whether the pump is busy first, so that the volume of an idle pump is the one the move ended at, and
    /// whether it is initialised last, so that a pump that lost its position before it was read does not pass.
    // Implements: tricontinent_c3000mp.volume_measured, tricontinent_c3000mp.volume_unknown
    async fn read_state(&mut self) -> Result<VolumeControlState, CapabilityError> {
        let busy = self.busy().await?;
        let position = f64::from(self.client.position().await?);
        if !self.client.initialised().await? {
            return Err(C3000mpError::Pump(ErrorCode::NotInitialized).into());
        }
        let volume = reading(
            position * self.config.syringe.increment(),
            Volume::from_milliliters,
        )?;
        Ok(VolumeControlState { volume, busy })
    }
}

impl VolumeControl for C3000mpDriver {
    // Implements: tricontinent_c3000mp.flow_rate, tricontinent_c3000mp.move_not_resent
    async fn move_to_volume(
        &mut self,
        volume: Volume,
        rate: FlowRate,
    ) -> Result<(), CapabilityError> {
        let syringe = self.config.syringe;
        let position = nearest(volume.as_milliliters(), syringe.increment());
        let velocity = nearest(rate.as_milliliters_per_minute(), syringe.velocity_unit());
        Ok(self.client.move_to(position, velocity).await?)
    }

    /// Also stops an initialisation, which leaves the pump not initialised.
    // Implements: tricontinent_c3000mp.stop_after_overload
    async fn stop_move(&mut self) -> Result<(), CapabilityError> {
        match self.client.stop().await {
            // Not the stop's: what ended the move before it. Reading the state still reports it.
            Err(C3000mpError::Pump(error)) if shown_until_initialised(error) => Ok(()),
            result => Ok(result?),
        }
    }
}

impl Stateful<ValvePositioningState> for C3000mpDriver {
    async fn read_state(&mut self) -> Result<ValvePositioningState, CapabilityError> {
        let busy = self.busy().await?;
        // The client only returns the spec's ports, which a `u8` holds.
        let port = self.client.port().await? as u8;
        Ok(ValvePositioningState { port, busy })
    }
}

impl ValvePositioning for C3000mpDriver {
    /// Turns clockwise, always.
    // ponytail: up to five ports on when one back would do, at most 250 ms each; read the port first and turn the
    // shorter way if the time ever matters.
    async fn move_to_port(&mut self, port: u8) -> Result<(), CapabilityError> {
        Ok(self.client.turn_clockwise(port.into()).await?)
    }
}

impl Stateful<InitialisingState> for C3000mpDriver {
    /// A pump that overloaded is not initialised, whatever it reports, since it refuses to move until it is again.
    async fn read_state(&mut self) -> Result<InitialisingState, CapabilityError> {
        let Status { busy, error } = self.client.status().await?;
        let initialised = match error {
            None => self.client.initialised().await?,
            Some(ErrorCode::PlungerOverload | ErrorCode::ValveOverload) => false,
            Some(error) => return Err(C3000mpError::Pump(error).into()),
        };
        Ok(InitialisingState { initialised, busy })
    }
}

impl Initialising for C3000mpDriver {
    /// Pushes the syringe's liquid out through the waste port.
    // Implements: tricontinent_c3000mp.initialising
    async fn initialise(&mut self) -> Result<(), CapabilityError> {
        let C3000mpConfig {
            syringe,
            input,
            waste,
        } = self.config;
        Ok(self
            .client
            .initialise(syringe.drive(), input.into(), waste.into())
            .await?)
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;

    const SYRINGES: [Syringe; 8] = [
        Syringe::Ul50,
        Syringe::Ul100,
        Syringe::Ul250,
        Syringe::Ul500,
        Syringe::Ml1,
        Syringe::Ml2_5,
        Syringe::Ml5,
        Syringe::Ml12_5,
    ];

    #[test]
    fn everything_within_the_limits_is_within_the_spec() {
        for syringe in SYRINGES {
            let limits = syringe.limits().expect("the syringe's limits are valid");
            for (volume, position) in [(limits.volume.min, 0), (limits.volume.max, STROKE)] {
                assert_eq!(
                    nearest(volume.as_milliliters(), syringe.increment()),
                    position,
                    "{syringe:?}"
                );
            }
            for rate in [limits.rate.min, limits.rate.max] {
                let velocity = nearest(rate.as_milliliters_per_minute(), syringe.velocity_unit());
                assert!(TOP_VELOCITY.contains(&velocity), "{syringe:?} at {rate}");
            }
        }
    }

    #[test]
    fn errors_map_to_what_the_caller_can_do_about_them() {
        let map = |error: C3000mpError| CapabilityError::from(error);
        for error in [
            TransportError::Timeout,
            TransportError::Disconnected(io::ErrorKind::BrokenPipe),
        ] {
            let mapped = map(C3000mpError::Transport(error));
            assert!(
                matches!(mapped, CapabilityError::Unavailable(_)),
                "{mapped:?}"
            );
        }
        assert!(matches!(
            map(C3000mpError::Pump(ErrorCode::CommandOverflow)),
            CapabilityError::Busy
        ));
        for error in [
            C3000mpError::Transport(TransportError::Malformed("not ASCII".into())),
            C3000mpError::Malformed("? replied \"x\"".into()),
            C3000mpError::OutOfRange {
                value: 0,
                range: TOP_VELOCITY,
            },
            C3000mpError::Pump(ErrorCode::NotInitialized),
            C3000mpError::Pump(ErrorCode::PlungerOverload),
        ] {
            let mapped = map(error);
            assert!(matches!(mapped, CapabilityError::Device(_)), "{mapped:?}");
        }
    }
}
