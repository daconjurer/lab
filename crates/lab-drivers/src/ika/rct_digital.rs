//! The IKA RCT digital hotplate stirrer: NAMUR lines over its RS-232 or USB port, reached through a serial device
//! server, with the line transport.
//!
//! The commands, ranges and line format follow IKA's operating instructions, "IKA Plate (RCT digital) / RCT 5 digital",
//! document 20000023651g_EN, 04/2024, pp. 29-31 (section "Interfaces and outputs").
//! Where the manual is silent the client is tolerant: it parses only the first token of a reply, since the manual shows
//! no reply format and other IKA devices append a channel number (`25.3 2`), and it does not wait for replies to
//! writes, since the manual does not say whether they reply.

use std::fmt;
use std::ops::RangeInclusive;
use std::time::Duration;

use lab_clock::Clock;
use lab_transport::TransportError;
use lab_transport::line::LineTransport;
use lab_transport_specs::line::LineFormat;
use tokio::net::ToSocketAddrs;

/// The RCT digital's line format: NAMUR commands, a space before arguments, a blank, CR and LF after every command
/// (the manual's "Blank CR LF"), LF-ended replies and lines of at most 80 characters; the manual states no pause
/// between commands.
pub const FORMAT: LineFormat = LineFormat {
    prefix: "",
    args_start: " ",
    args_separator: " ",
    terminator: " \r\n",
    reply_terminator: " \r\n",
    max_len: 80,
    min_gap: Duration::ZERO,
};

/// Temperature setpoints `OUT_SP_1` accepts, in whole °C (the setting resolution is 1 K).
pub const TEMPERATURE_SETPOINT: RangeInclusive<u16> = 0..=310;
/// Speed setpoints `OUT_SP_4` accepts, in rpm.
pub const SPEED_SETPOINT: RangeInclusive<u16> = 0..=1500;
/// Watchdog times `OUT_WD1@m` accepts, in seconds.
pub const WATCHDOG: RangeInclusive<u16> = 20..=1500;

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
    /// A reply line that does not say what the command expects, such as a reading that is not a number.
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
        Ok(self.transport.request("IN_NAME", &[]).await?)
    }

    /// Temperature at the external sensor, PT 1000 or ETS-D5/D6, in °C (`IN_PV_1`).
    pub async fn medium_temperature(&mut self) -> Result<f64, RctDigitalError> {
        self.read("IN_PV_1").await
    }

    /// Temperature of the hotplate, in °C (`IN_PV_2`).
    pub async fn plate_temperature(&mut self) -> Result<f64, RctDigitalError> {
        self.read("IN_PV_2").await
    }

    /// Stirring speed, in rpm (`IN_PV_4`).
    pub async fn speed(&mut self) -> Result<f64, RctDigitalError> {
        self.read("IN_PV_4").await
    }

    /// Temperature setpoint, in °C (`IN_SP_1`).
    pub async fn temperature_setpoint(&mut self) -> Result<f64, RctDigitalError> {
        self.read("IN_SP_1").await
    }

    /// Speed setpoint, in rpm (`IN_SP_4`).
    pub async fn speed_setpoint(&mut self) -> Result<f64, RctDigitalError> {
        self.read("IN_SP_4").await
    }

    /// Sets the temperature setpoint, in whole °C within [`TEMPERATURE_SETPOINT`] (`OUT_SP_1 <c>`).
    pub async fn set_temperature_setpoint(&mut self, celsius: u16) -> Result<(), RctDigitalError> {
        check(celsius, TEMPERATURE_SETPOINT)?;
        Ok(self
            .transport
            .send("OUT_SP_1", &[&celsius.to_string()])
            .await?)
    }

    /// Sets the speed setpoint, in rpm within [`SPEED_SETPOINT`] (`OUT_SP_4 <rpm>`).
    pub async fn set_speed_setpoint(&mut self, rpm: u16) -> Result<(), RctDigitalError> {
        check(rpm, SPEED_SETPOINT)?;
        Ok(self.transport.send("OUT_SP_4", &[&rpm.to_string()]).await?)
    }

    /// Switches heating on (`START_1`).
    pub async fn start_heating(&mut self) -> Result<(), RctDigitalError> {
        Ok(self.transport.send("START_1", &[]).await?)
    }

    /// Switches heating off (`STOP_1`).
    pub async fn stop_heating(&mut self) -> Result<(), RctDigitalError> {
        Ok(self.transport.send("STOP_1", &[]).await?)
    }

    /// Switches stirring on (`START_4`).
    pub async fn start_stirring(&mut self) -> Result<(), RctDigitalError> {
        Ok(self.transport.send("START_4", &[]).await?)
    }

    /// Switches stirring off (`STOP_4`).
    pub async fn stop_stirring(&mut self) -> Result<(), RctDigitalError> {
        Ok(self.transport.send("STOP_4", &[]).await?)
    }

    /// Starts the watchdog in mode 1 with a time within [`WATCHDOG`] (`OUT_WD1@<secs>`): if no `OUT_WD1@m` follows
    /// within that time, the device switches heating and stirring off and shows Er02.
    /// Checks that the device echoes the time back; re-sending it in time is the caller's job.
    pub async fn arm_watchdog(&mut self, secs: u16) -> Result<(), RctDigitalError> {
        check(secs, WATCHDOG)?;
        let command = format!("OUT_WD1@{secs}");
        let reply = self.transport.request(&command, &[]).await?;
        // The manual gives no echo format, so any number in the reply that equals the time will do.
        if reply
            .split(|c: char| !c.is_ascii_digit())
            .any(|n| n.parse() == Ok(secs))
        {
            Ok(())
        } else {
            Err(RctDigitalError::Malformed(format!(
                "{command} replied {reply:?}, without the time"
            )))
        }
    }

    /// Sends a read command and parses the first token of its reply as a decimal number.
    async fn read(&mut self, command: &str) -> Result<f64, RctDigitalError> {
        let reply = self.transport.request(command, &[]).await?;
        reply
            .split_whitespace()
            .next()
            .and_then(|token| token.parse::<f64>().ok())
            .filter(|value| value.is_finite())
            .ok_or_else(|| RctDigitalError::Malformed(format!("{command} replied {reply:?}")))
    }
}

fn check(value: u16, range: RangeInclusive<u16>) -> Result<(), RctDigitalError> {
    if range.contains(&value) {
        Ok(())
    } else {
        Err(RctDigitalError::OutOfRange { value, range })
    }
}

impl From<TransportError> for RctDigitalError {
    fn from(e: TransportError) -> Self {
        Self::Transport(e)
    }
}

impl fmt::Display for RctDigitalError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Transport(e) => e.fmt(f),
            Self::Malformed(why) => write!(f, "malformed reply: {why}"),
            Self::OutOfRange { value, range } => {
                write!(f, "{value} is outside {} to {}", range.start(), range.end())
            }
        }
    }
}

impl std::error::Error for RctDigitalError {}
