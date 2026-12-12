//! The IKA RCT digital hotplate stirrer: NAMUR lines over its RS-232 or USB port, reached through a serial device
//! server, with the line transport.
//!
//! The commands, their ranges, the line format and the reply formats come from the device's spec,
//! `lab_device_specs::ika::rct_digital`, which the simulated device reads too; it cites the manual and states how the
//! client reads what the manual leaves open (it parses only the first token of a reply, and does not wait for replies
//! to writes).

use std::fmt;
use std::ops::RangeInclusive;
use std::time::Duration;

use lab_clock::Clock;
use lab_device_specs::ika::rct_digital::{Command, FORMAT, Kind};
use lab_device_specs::line::{InvalidCommand, MalformedReply, OutOfRange};
use lab_transport::TransportError;
use lab_transport::line::LineTransport;
use tokio::net::ToSocketAddrs;

/// The RCT digital's NAMUR commands, one method each, over one connection.
///
/// Reads parse the first token of the reply as a decimal number; writes return once the command is sent.
/// Values are plain numbers in the device's units (°C, rpm, seconds): lab meaning, units and limits belong to the
/// capability implementations.
#[derive(Debug)]
pub struct RctDigitalClient {
    /// The connection to the device, speaking [`FORMAT`].
    transport: LineTransport,
}

/// Why a command failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RctDigitalError {
    /// The transport failed: `Timeout`, `Disconnected` or `Malformed` (not a line in the format).
    Transport(TransportError),
    /// A reply line that does not say what the command expects, such as a reading that is not a number; or a command
    /// the spec does not accept, which would be a bug in this client.
    Malformed(String),
    /// An argument outside what the command accepts; nothing was sent.
    OutOfRange {
        /// The argument given.
        value: u16,
        /// What the command accepts.
        range: RangeInclusive<u16>,
    },
}

impl RctDigitalClient {
    /// Connects to the device (in practice, the serial device server in front of it) within `timeout`, which then
    /// bounds every command; the timeout runs on `clock`.
    pub async fn connect(
        addr: impl ToSocketAddrs,
        timeout: Duration,
        clock: Clock,
    ) -> Result<Self, RctDigitalError> {
        let transport = LineTransport::connect_tcp(addr, FORMAT, timeout, clock).await?;
        Ok(Self { transport })
    }

    /// The device's name (`IN_NAME`), as it sends it.
    pub async fn name(&mut self) -> Result<String, RctDigitalError> {
        self.request(&Command::new(Kind::Name, None)?).await
    }

    /// Temperature at the external sensor, PT 1000 or ETS-D5/D6, in °C (`IN_PV_1`).
    pub async fn medium_temperature(&mut self) -> Result<f64, RctDigitalError> {
        self.read(Kind::MediumTemperature).await
    }

    /// Temperature of the hotplate, in °C (`IN_PV_2`).
    pub async fn plate_temperature(&mut self) -> Result<f64, RctDigitalError> {
        self.read(Kind::PlateTemperature).await
    }

    /// Stirring speed, in rpm (`IN_PV_4`).
    pub async fn speed(&mut self) -> Result<f64, RctDigitalError> {
        self.read(Kind::Speed).await
    }

    /// Temperature setpoint, in °C (`IN_SP_1`).
    pub async fn temperature_setpoint(&mut self) -> Result<f64, RctDigitalError> {
        self.read(Kind::TemperatureSetpoint).await
    }

    /// Speed setpoint, in rpm (`IN_SP_4`).
    pub async fn speed_setpoint(&mut self) -> Result<f64, RctDigitalError> {
        self.read(Kind::SpeedSetpoint).await
    }

    /// Sets the temperature setpoint, in whole °C within the spec's `TEMPERATURE_SETPOINT` (`OUT_SP_1 <c>`).
    pub async fn set_temperature_setpoint(&mut self, celsius: u16) -> Result<(), RctDigitalError> {
        self.send(Kind::SetTemperatureSetpoint, Some(celsius)).await
    }

    /// Sets the speed setpoint, in rpm within the spec's `SPEED_SETPOINT` (`OUT_SP_4 <rpm>`).
    pub async fn set_speed_setpoint(&mut self, rpm: u16) -> Result<(), RctDigitalError> {
        self.send(Kind::SetSpeedSetpoint, Some(rpm)).await
    }

    /// Switches heating on (`START_1`).
    pub async fn start_heating(&mut self) -> Result<(), RctDigitalError> {
        self.send(Kind::StartHeating, None).await
    }

    /// Switches heating off (`STOP_1`).
    pub async fn stop_heating(&mut self) -> Result<(), RctDigitalError> {
        self.send(Kind::StopHeating, None).await
    }

    /// Switches stirring on (`START_4`).
    pub async fn start_stirring(&mut self) -> Result<(), RctDigitalError> {
        self.send(Kind::StartStirring, None).await
    }

    /// Switches stirring off (`STOP_4`).
    pub async fn stop_stirring(&mut self) -> Result<(), RctDigitalError> {
        self.send(Kind::StopStirring, None).await
    }

    /// Starts the watchdog in mode 1 with a time within the spec's `WATCHDOG` (`OUT_WD1@<secs>`): if no `OUT_WD1@m`
    /// follows within that time, the device switches heating and stirring off and shows Er02.
    /// Checks that the device echoes the time back; re-sending it in time is the caller's job.
    pub async fn arm_watchdog(&mut self, secs: u16) -> Result<(), RctDigitalError> {
        let command = Command::new(Kind::ArmWatchdog, Some(secs))?;
        let reply = self.request(&command).await?;
        Ok(command.parse_echo(&reply)?)
    }

    /// Sends a read command and parses the number in its reply.
    async fn read(&mut self, kind: Kind) -> Result<f64, RctDigitalError> {
        let command = Command::new(kind, None)?;
        let reply = self.request(&command).await?;
        Ok(command.parse_number(&reply)?)
    }

    /// Sends a command and returns the reply line.
    async fn request(&mut self, command: &Command) -> Result<String, RctDigitalError> {
        let (word, arg) = command.wire();
        let arg = arg.as_deref();
        Ok(self.transport.request(&word, arg.as_slice()).await?)
    }

    /// Builds a command, which checks its argument, and sends it without waiting for a reply.
    async fn send(&mut self, kind: Kind, arg: Option<u16>) -> Result<(), RctDigitalError> {
        let (word, arg) = Command::new(kind, arg)?.wire();
        let arg = arg.as_deref();
        Ok(self.transport.send(&word, arg.as_slice()).await?)
    }
}

impl From<TransportError> for RctDigitalError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

impl From<InvalidCommand> for RctDigitalError {
    fn from(e: InvalidCommand) -> Self {
        match e {
            InvalidCommand::OutOfRange(OutOfRange { value, range }) => {
                Self::OutOfRange { value, range }
            }
            InvalidCommand::Malformed(_) => Self::Malformed(e.to_string()),
        }
    }
}

impl From<MalformedReply> for RctDigitalError {
    fn from(MalformedReply(why): MalformedReply) -> Self {
        Self::Malformed(why)
    }
}

impl fmt::Display for RctDigitalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => e.fmt(f),
            Self::Malformed(why) => write!(f, "malformed: {why}"),
            Self::OutOfRange { value, range } => {
                write!(f, "{value} is outside {} to {}", range.start(), range.end())
            }
        }
    }
}

impl std::error::Error for RctDigitalError {}
