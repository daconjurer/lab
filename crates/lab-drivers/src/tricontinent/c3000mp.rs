//! The Tricontinent C3000MP syringe pump with its 6-way distribution valve: DT lines over its RS-232 or RS-485 port,
//! reached through a serial device server, with the line transport.
//!
//! The commands, their ranges, the line format and the replies come from the device's spec,
//! `lab_device_specs::tricontinent::c3000mp`, which the simulated pump reads too; it cites the manual.
//!
//! [`C3000mpDeviceClient`] has one method per command, taking and returning bare values in the device's units
//! (increments, half increments per second, port numbers).
//!
//! The pump has no comms watchdog: when the host goes silent it finishes what it was told to do
//! (`tricontinent_c3000mp.no_watchdog`).
//!
//! What the device does for the lab, and the tests that verify it, are recorded in
//! `requirements/devices/tricontinent-c3000mp.md`.

use std::fmt;
use std::ops::RangeInclusive;
use std::time::Duration;

use lab_clock::Clock;
use lab_device_specs::command::{InvalidCommand, MalformedReply, OutOfRange};
use lab_device_specs::dt::{Address, ErrorCode, Reply, Status};
use lab_device_specs::tricontinent::c3000mp::{
    self as spec, ImmediateCommand, ImmediateKind, Line, RunCommand, RunKind, RunLine,
};
use lab_transport::TransportError;
use lab_transport::line::LineTransport;
use tokio::net::ToSocketAddrs;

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
            Err(C3000mpError::Pump(
                ErrorCode::PlungerOverload
                | ErrorCode::ValveOverload
                | ErrorCode::InitializationFailure,
            )) => Ok(()),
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
