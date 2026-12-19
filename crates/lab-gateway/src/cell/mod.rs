//! The gateway's core: the cell's devices as the rest of the gateway sees them, with no protocol and no driver type.
//!
//! Everything outside the core reaches a device through its [`DeviceHandle`].

mod handle;

use std::error::Error;
use std::fmt;
use std::str::FromStr;
use std::time::SystemTime;

use lab_capabilities::{HeatingState, StirringState};
use lab_quantities::{Limits, RotationalSpeed, Temperature};

pub use handle::DeviceHandle;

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

/// What a device can do: each capability it has, with its limits, and `None` for each it lacks.
///
/// A comms watchdog is not listed: the gateway uses it, and clients never need it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Capabilities {
    /// The targets its `Heating` accepts.
    pub heating: Option<Limits<Temperature>>,
    /// The target speeds its `Stirring` accepts.
    pub stirring: Option<Limits<RotationalSpeed>>,
}

/// Whether a device is answering, which an open connection alone does not show.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    /// The device answers.
    Connected,
    /// The device stopped answering a moment ago, and the gateway is trying to get it back before failing requests.
    Recovering,
    /// The device is gone; the gateway keeps trying to reconnect, and requests fail at once.
    Unavailable,
}

/// The latest the gateway knows of a device: a copy, at most one poll old while connected; the device holds the truth.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DeviceState {
    /// When the readings were taken, on the cell's clock; without readings, when this state was published.
    /// It stands still while [recovering](Link::Recovering), so it tells how old the readings are.
    pub at: SystemTime,
    /// Whether the device is answering.
    pub link: Link,
    /// The heating readings; `None` without a current one, or if the device cannot heat, which [`Capabilities`] tells.
    pub heating: Option<HeatingState>,
    /// The stirring readings; `None` as for [`heating`](Self::heating).
    pub stirring: Option<StirringState>,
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
