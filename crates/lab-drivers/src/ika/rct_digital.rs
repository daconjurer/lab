//! The IKA RCT digital hotplate stirrer: NAMUR lines over its RS-232 or USB port, reached through a serial device
//! server, with the line transport.
//!
//! The commands, their ranges, the line format and the reply formats come from the device's spec,
//! `lab_device_specs::ika::rct_digital`, which the simulated device reads too; it cites the manual and states how the
//! client reads what the manual leaves open (it parses only the first token of a reply, and does not wait for replies
//! to writes).
//!
//! [`RctDigitalDeviceClient`] has one method per command, taking and returning bare values in the device's units
//! (°C, rpm, seconds); [`RctDigitalDriver`] implements the lab capabilities on it ([`Heating`], [`Stirring`],
//! [`CommsWatchdog`]), and is the one place where those values become quantities; it declares each capability's
//! limits ([`Limited`]) from the spec's ranges, and [`Offered`](lab_capabilities::Offered) holds it to them.
//!
//! What the device does for the lab, and the tests that verify it, are recorded in
//! `requirements/devices/ika-rct-digital.md`.

use std::fmt;
use std::ops::RangeInclusive;
use std::time::Duration;

use lab_capabilities::heating::v1::{Heating, HeatingLimits, HeatingState};
use lab_capabilities::stirring::v1::{Stirring, StirringLimits, StirringState};
use lab_capabilities::{CapabilityError, CommsWatchdog, CommsWatchdogLimits, Limited, Stateful};
use lab_clock::Clock;
use lab_device_specs::command::{InvalidCommand, MalformedReply, OutOfRange};
use lab_device_specs::ika::rct_digital::{
    Command, CommandKind, FORMAT, SPEED_SETPOINT, TEMPERATURE_SETPOINT, WATCHDOG,
};
use lab_quantities::{InvalidQuantity, Limits, RotationalSpeed, Temperature, Time};
use lab_transport::TransportError;
use lab_transport::line::LineTransport;
use tokio::net::ToSocketAddrs;

/// The RCT digital's NAMUR commands, one method each, over one connection.
///
/// Reads parse the first token of the reply as a decimal number; writes return once the command is sent.
/// Values are plain numbers in the device's units (°C, rpm, seconds): lab meaning, units and limits belong to the
/// capability implementations.
#[derive(Debug)]
pub struct RctDigitalDeviceClient {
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

impl RctDigitalDeviceClient {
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
        self.request(&Command::new(CommandKind::Name, None)?).await
    }

    /// Temperature at the external sensor, PT 1000 or ETS-D5/D6, in °C (`IN_PV_1`).
    pub async fn medium_temperature(&mut self) -> Result<f64, RctDigitalError> {
        self.read(CommandKind::MediumTemperature).await
    }

    /// Temperature of the hotplate, in °C (`IN_PV_2`).
    pub async fn plate_temperature(&mut self) -> Result<f64, RctDigitalError> {
        self.read(CommandKind::PlateTemperature).await
    }

    /// Stirring speed, in rpm (`IN_PV_4`).
    pub async fn speed(&mut self) -> Result<f64, RctDigitalError> {
        self.read(CommandKind::Speed).await
    }

    /// Temperature setpoint, in °C (`IN_SP_1`).
    pub async fn temperature_setpoint(&mut self) -> Result<f64, RctDigitalError> {
        self.read(CommandKind::TemperatureSetpoint).await
    }

    /// Speed setpoint, in rpm (`IN_SP_4`).
    pub async fn speed_setpoint(&mut self) -> Result<f64, RctDigitalError> {
        self.read(CommandKind::SpeedSetpoint).await
    }

    /// Sets the temperature setpoint, in whole °C within the spec's `TEMPERATURE_SETPOINT` (`OUT_SP_1 <c>`).
    pub async fn set_temperature_setpoint(&mut self, celsius: u16) -> Result<(), RctDigitalError> {
        self.send(CommandKind::SetTemperatureSetpoint, Some(celsius))
            .await
    }

    /// Sets the speed setpoint, in rpm within the spec's `SPEED_SETPOINT` (`OUT_SP_4 <rpm>`).
    pub async fn set_speed_setpoint(&mut self, rpm: u16) -> Result<(), RctDigitalError> {
        self.send(CommandKind::SetSpeedSetpoint, Some(rpm)).await
    }

    /// Switches heating on (`START_1`).
    pub async fn start_heating(&mut self) -> Result<(), RctDigitalError> {
        self.send(CommandKind::StartHeating, None).await
    }

    /// Switches heating off (`STOP_1`).
    pub async fn stop_heating(&mut self) -> Result<(), RctDigitalError> {
        self.send(CommandKind::StopHeating, None).await
    }

    /// Switches stirring on (`START_4`).
    pub async fn start_stirring(&mut self) -> Result<(), RctDigitalError> {
        self.send(CommandKind::StartStirring, None).await
    }

    /// Switches stirring off (`STOP_4`).
    pub async fn stop_stirring(&mut self) -> Result<(), RctDigitalError> {
        self.send(CommandKind::StopStirring, None).await
    }

    /// Sets operating mode A (`SET_MODE_A`): after a power cut the device keeps its settings and comes back with
    /// heating and stirring off, rather than restarting them as mode B does.
    pub async fn set_mode_a(&mut self) -> Result<(), RctDigitalError> {
        self.send(CommandKind::SetModeA, None).await
    }

    /// Starts the watchdog in mode 1 with a time within the spec's `WATCHDOG` (`OUT_WD1@<secs>`): if no `OUT_WD1@m`
    /// follows within that time, the device switches heating and stirring off and shows Er02.
    /// Checks that the device echoes the time back; re-sending it in time is the caller's job.
    pub async fn arm_watchdog(&mut self, secs: u16) -> Result<(), RctDigitalError> {
        let command = Command::new(CommandKind::ArmWatchdog, Some(secs))?;
        let reply = self.request(&command).await?;
        Ok(command.parse_echo(&reply)?)
    }

    /// Sends a read command and parses the number in its reply.
    async fn read(&mut self, kind: CommandKind) -> Result<f64, RctDigitalError> {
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
    async fn send(&mut self, kind: CommandKind, arg: Option<u16>) -> Result<(), RctDigitalError> {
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

/// Which temperature [`Heating::temperature`] reads, and so which one the device regulates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TemperatureSensor {
    /// The external sensor in the medium, a PT 1000 or an ETS-D5/D6 (`IN_PV_1`): plugged in, the device regulates the
    /// medium.
    Medium,
    /// The hotplate's own sensor (`IN_PV_2`), when no external sensor is plugged in.
    Plate,
}

/// The RCT digital as lab capabilities: [`Heating`], [`Stirring`] and [`CommsWatchdog`] over one connected
/// [`RctDigitalDeviceClient`].
///
/// It neither connects nor reconnects: whoever owns the device builds a new one on every connection, after what the
/// capabilities do not cover, such as [`RctDigitalDeviceClient::set_mode_a`].
/// It takes values within the limits it declares ([`Limited`]), and on their step, as
/// [`Offered`](lab_capabilities::Offered) checks; the spec's ranges stay checked by the client, as a last guard.
/// Setting a target sends the setpoint, reads it back, and only then sends the start command: NAMUR writes have no
/// reply, so the read-back is what shows the device took it.
/// A setpoint the device does not hold fails the call with [`CapabilityError::Device`], and nothing is started; a
/// start command that fails after it fails the call with [`CapabilityError::Unavailable`], with the setpoint changed.
/// Starting and stopping cannot be confirmed, since NAMUR cannot report whether heating or stirring is on.
/// Stopping keeps the setpoint on the device.
#[derive(Debug)]
pub struct RctDigitalDriver {
    /// The connection to the device.
    client: RctDigitalDeviceClient,
    /// Which temperature [`Heating::temperature`] reads.
    sensor: TemperatureSensor,
}

impl RctDigitalDriver {
    /// The capabilities of the device behind `client`; `sensor` says whether an external sensor is plugged in, which
    /// NAMUR cannot tell, so it comes from the cell's configuration.
    pub fn new(client: RctDigitalDeviceClient, sensor: TemperatureSensor) -> Self {
        Self { client, sensor }
    }
}

impl Limited<HeatingLimits> for RctDigitalDriver {
    /// The spec's `TEMPERATURE_SETPOINT` in whole °C, from standard ambient up, since the device cannot cool.
    fn limits() -> HeatingLimits {
        let celsius = Temperature::from_whole_celsius;
        let lowest = celsius(*TEMPERATURE_SETPOINT.start());
        HeatingLimits {
            target: Limits {
                min: if lowest < Temperature::STANDARD_AMBIENT {
                    Temperature::STANDARD_AMBIENT
                } else {
                    lowest
                },
                max: celsius(*TEMPERATURE_SETPOINT.end()),
                step: Some(celsius(1)),
            },
        }
    }
}

impl Limited<StirringLimits> for RctDigitalDriver {
    /// The spec's `SPEED_SETPOINT`, in whole rpm.
    fn limits() -> StirringLimits {
        let rpm = RotationalSpeed::from_whole_rpm;
        StirringLimits {
            target: Limits {
                min: rpm(*SPEED_SETPOINT.start()),
                max: rpm(*SPEED_SETPOINT.end()),
                step: Some(rpm(1)),
            },
        }
    }
}

impl Limited<CommsWatchdogLimits> for RctDigitalDriver {
    /// The spec's `WATCHDOG`, in seconds; a fractional timeout is rounded down, so it has no step.
    fn limits() -> CommsWatchdogLimits {
        let seconds = Time::from_whole_seconds;
        CommsWatchdogLimits {
            timeout: Limits {
                min: seconds(*WATCHDOG.start()),
                max: seconds(*WATCHDOG.end()),
                step: None,
            },
        }
    }
}

/// A value its limits accept, in whole device units: on a step of one within a `u16` range, so rounding only takes
/// away conversion error, and the cast cannot overflow.
fn whole(value: f64) -> u16 {
    value.round() as u16
}

/// Whether the device holds the setpoint just `sent`, as read back: a setpoint is a whole number in the device's
/// units, so the reading is rounded before it is compared.
// Implements: ika_rct_digital.temperature_held, ika_rct_digital.speed_held
fn held(sent: u16, read: f64) -> Result<(), CapabilityError> {
    if read.round() == f64::from(sent) {
        Ok(())
    } else {
        Err(CapabilityError::Device(format!(
            "the device holds a setpoint of {read} after {sent} was sent"
        )))
    }
}

/// A reading from the device as a quantity; a number the quantity refuses, such as a speed below zero, is the device
/// saying something impossible.
fn reading<Q>(
    value: f64,
    quantity: fn(f64) -> Result<Q, InvalidQuantity>,
) -> Result<Q, CapabilityError> {
    quantity(value).map_err(|e| CapabilityError::Device(format!("an impossible reading: {e}")))
}

impl From<RctDigitalError> for CapabilityError {
    /// A broken or timed-out connection is [`Unavailable`](Self::Unavailable): the transport has closed its connection, and a new
    /// connection is the owner's to make.
    /// A reply that makes no sense is [`Device`](Self::Device), and so is an argument the spec refuses, which the
    /// limits should have caught first: a bug between the limits and the spec, or a value that bypassed
    /// [`Offered`](lab_capabilities::Offered).
    fn from(error: RctDigitalError) -> Self {
        match error {
            RctDigitalError::Transport(
                TransportError::Timeout | TransportError::Disconnected(_),
            ) => Self::Unavailable(error.to_string()),
            RctDigitalError::Transport(TransportError::Malformed(_))
            | RctDigitalError::Malformed(_)
            | RctDigitalError::OutOfRange { .. } => Self::Device(error.to_string()),
        }
    }
}

impl Stateful<HeatingState> for RctDigitalDriver {
    async fn read_state(&mut self) -> Result<HeatingState, CapabilityError> {
        Ok(HeatingState {
            target: self.target_temperature().await?,
            temperature: self.temperature().await?,
        })
    }
}

impl Heating for RctDigitalDriver {
    // Implements: ika_rct_digital.writes, ika_rct_digital.temperature_held
    async fn set_target_temperature(&mut self, target: Temperature) -> Result<(), CapabilityError> {
        let celsius = whole(target.as_celsius());
        self.client.set_temperature_setpoint(celsius).await?;
        held(celsius, self.client.temperature_setpoint().await?)?;
        Ok(self.client.start_heating().await?)
    }

    async fn stop_heating(&mut self) -> Result<(), CapabilityError> {
        Ok(self.client.stop_heating().await?)
    }

    async fn target_temperature(&mut self) -> Result<Temperature, CapabilityError> {
        reading(
            self.client.temperature_setpoint().await?,
            Temperature::from_celsius,
        )
    }

    async fn temperature(&mut self) -> Result<Temperature, CapabilityError> {
        let celsius = match self.sensor {
            TemperatureSensor::Medium => self.client.medium_temperature().await?,
            TemperatureSensor::Plate => self.client.plate_temperature().await?,
        };
        reading(celsius, Temperature::from_celsius)
    }
}

impl Stateful<StirringState> for RctDigitalDriver {
    async fn read_state(&mut self) -> Result<StirringState, CapabilityError> {
        Ok(StirringState {
            target: self.target_speed().await?,
            speed: self.speed().await?,
        })
    }
}

impl Stirring for RctDigitalDriver {
    // Implements: ika_rct_digital.writes, ika_rct_digital.speed_held
    async fn set_target_speed(&mut self, target: RotationalSpeed) -> Result<(), CapabilityError> {
        let rpm = whole(target.as_rpm());
        self.client.set_speed_setpoint(rpm).await?;
        held(rpm, self.client.speed_setpoint().await?)?;
        Ok(self.client.start_stirring().await?)
    }

    async fn stop_stirring(&mut self) -> Result<(), CapabilityError> {
        Ok(self.client.stop_stirring().await?)
    }

    async fn target_speed(&mut self) -> Result<RotationalSpeed, CapabilityError> {
        reading(
            self.client.speed_setpoint().await?,
            RotationalSpeed::from_rpm,
        )
    }

    async fn speed(&mut self) -> Result<RotationalSpeed, CapabilityError> {
        reading(self.client.speed().await?, RotationalSpeed::from_rpm)
    }
}

impl CommsWatchdog for RctDigitalDriver {
    /// Rounds a fractional timeout down to whole seconds, since a shorter timeout is only ever safer.
    // Implements: ika_rct_digital.watchdog_trips
    async fn arm(&mut self, timeout: Time) -> Result<(), CapabilityError> {
        // Seconds are the quantity's base unit, so there is no conversion error to floor across.
        let seconds = timeout.as_seconds().floor() as u16;
        Ok(self.client.arm_watchdog(seconds).await?)
    }
}

#[cfg(test)]
mod tests {
    use std::io;

    use lab_quantities::LimitError;

    use super::*;

    fn celsius(value: f64) -> Temperature {
        Temperature::from_celsius(value).expect("a temperature")
    }

    fn temperature_limits() -> Limits<Temperature> {
        <RctDigitalDriver as Limited<HeatingLimits>>::limits().target
    }

    #[test]
    fn limits_come_from_the_spec_with_heating_from_standard_ambient() {
        let speed: StirringLimits = RctDigitalDriver::limits();
        let watchdog: CommsWatchdogLimits = RctDigitalDriver::limits();
        assert_eq!(
            temperature_limits().to_string(),
            "25 °C to 310 °C in steps of 1 °C"
        );
        assert_eq!(
            speed.target.to_string(),
            "0 rpm to 1500 rpm in steps of 1 rpm"
        );
        assert_eq!(watchdog.timeout.to_string(), "20 s to 1500 s");
    }

    #[test]
    fn whole_values_reach_the_wire_and_fractional_ones_do_not() {
        let limits = temperature_limits();
        for degrees in [25.0, 80.0, 168.0, 310.0] {
            let target = limits
                .check(celsius(degrees))
                .expect("a whole degree is accepted");
            assert_eq!(f64::from(whole(target.as_celsius())), degrees);
        }
        assert!(matches!(
            limits.check(celsius(80.5)),
            Err(LimitError::OffStep(_))
        ));
        assert!(matches!(
            CapabilityError::from(limits.check(celsius(80.5)).expect_err("off the step")),
            CapabilityError::Resolution(_)
        ));
        assert!(matches!(
            CapabilityError::from(limits.check(celsius(24.0)).expect_err("below the room")),
            CapabilityError::OutOfRange(_)
        ));
    }

    #[test]
    fn impossible_readings_are_device_errors() {
        assert_eq!(
            reading(80.0, Temperature::from_celsius).expect("a temperature"),
            celsius(80.0)
        );
        let error = reading(-5.0, RotationalSpeed::from_rpm).expect_err("a negative speed");
        assert!(
            matches!(&error, CapabilityError::Device(why) if why == "an impossible reading: -5 rpm is not a valid rotational speed"),
            "{error:?}"
        );
    }

    #[test]
    fn errors_map_to_what_the_caller_can_do_about_them() {
        let unavailable = [
            RctDigitalError::Transport(TransportError::Timeout),
            RctDigitalError::Transport(TransportError::Disconnected(io::ErrorKind::BrokenPipe)),
        ];
        for error in unavailable {
            assert!(
                matches!(
                    CapabilityError::from(error.clone()),
                    CapabilityError::Unavailable(_)
                ),
                "{error:?}"
            );
        }
        let device = [
            RctDigitalError::Transport(TransportError::Malformed("not ASCII".into())),
            RctDigitalError::Malformed("IN_PV_1 replied \"x\"".into()),
            RctDigitalError::OutOfRange {
                value: 311,
                range: TEMPERATURE_SETPOINT,
            },
        ];
        for error in device {
            assert!(
                matches!(
                    CapabilityError::from(error.clone()),
                    CapabilityError::Device(_)
                ),
                "{error:?}"
            );
        }
    }
}
