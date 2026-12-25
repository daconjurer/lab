//! The gateway's core: the cell's devices as the rest of the gateway sees them, with no protocol and no driver type.
//!
//! Everything outside the core reaches a device through its [`DeviceHandle`].

pub mod actor;
pub mod description;
mod handle;
pub mod request;

use std::error::Error;
use std::fmt;
use std::str::FromStr;
use std::time::SystemTime;

use lab_capabilities::CapabilityState;

pub use handle::{DeviceHandle, HeatingHandle, HeatingRequests, StirringHandle, StirringRequests};

/// The cell's name for a device, as `rct-1`: one or more ASCII letters, digits, `-` and `_`, so it can be part of a
/// telemetry topic or an API call as it is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(String);

impl DeviceId {
    /// The ID as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for DeviceId {
    type Err = InvalidDeviceId;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if !id.is_empty() && id.chars().all(allowed) {
            Ok(Self(id.to_owned()))
        } else {
            Err(InvalidDeviceId(id.to_owned()))
        }
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Text that is not a [`DeviceId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidDeviceId(String);

impl fmt::Display for InvalidDeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} is not a device ID: use ASCII letters, digits, \"-\" and \"_\"",
            self.0
        )
    }
}

impl Error for InvalidDeviceId {}

/// Whether clients can use a device through its actor: a policy over whether it answers, which an open connection
/// alone does not show, and not the connection itself, which the transport calls its link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// The device answers.
    Available,
    /// The device stopped answering a moment ago, and the gateway is trying to get it back before failing requests.
    Recovering,
    /// The device is gone; the gateway keeps trying to reconnect, and requests fail at once.
    Unavailable,
}

impl fmt::Display for Availability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Available => "available",
            Self::Recovering => "recovering",
            Self::Unavailable => "unavailable",
        })
    }
}

/// The latest the gateway knows of a device: a copy, at most one poll old while available; the device holds the truth.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceState {
    /// When the readings were taken, on the cell's clock; without readings, when this state was published.
    /// It stands still while [recovering](Availability::Recovering), so it tells how old the readings are.
    pub at: SystemTime,
    /// Whether clients can use the device.
    pub availability: Availability,
    /// One state for each of the device's capabilities while it has current readings, and none otherwise.
    pub states: Vec<CapabilityState>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_id_is_ascii_letters_digits_dashes_and_underscores() {
        for id in ["rct-1", "RCT_2", "7"] {
            let parsed: DeviceId = id.parse().expect("a valid ID");
            assert_eq!(parsed.as_str(), id);
            assert_eq!(parsed.to_string(), id);
        }
        for id in ["", "rct/1", "rct 1", "rct-1\n", "rührer"] {
            assert_eq!(
                id.parse::<DeviceId>(),
                Err(InvalidDeviceId(id.to_owned())),
                "{id:?}"
            );
        }
    }
}
