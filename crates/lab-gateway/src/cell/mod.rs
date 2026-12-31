//! The gateway's core: the cell's devices as the rest of the gateway sees them, with no protocol and no driver type.
//!
//! The [`Cell`] is closed: the servers and the rest of the gateway use it only through its methods, never its devices.
//! Inside the core, a device is reached through its [`DeviceHandle`].

pub mod actor;
pub mod call;
pub mod description;
mod handle;
pub mod request;

use std::borrow::Borrow;
use std::collections::BTreeMap;
use std::error::Error;
use std::fmt;
use std::str::FromStr;
use std::time::SystemTime;

use lab_capabilities::CapabilityState;

pub use handle::{DeviceHandle, HeatingHandle, HeatingRequests, StirringHandle, StirringRequests};

/// The cell the gateway runs: its name and its devices.
#[derive(Debug, Clone)]
pub struct Cell {
    id: CellId,
    devices: BTreeMap<DeviceId, DeviceHandle>,
}

impl Cell {
    /// Creates the cell `id` from the handles of its devices, whose actors run elsewhere.
    ///
    /// Fails if two devices have the same ID.
    pub fn new(
        id: CellId,
        devices: impl IntoIterator<Item = DeviceHandle>,
    ) -> Result<Self, String> {
        let mut by_id = BTreeMap::new();
        for device in devices {
            if let Some(device) = by_id.insert(device.id().clone(), device) {
                return Err(format!("two devices have the ID {}", device.id()));
            }
        }
        Ok(Self { id, devices: by_id })
    }

    /// The cell's name.
    pub fn id(&self) -> &CellId {
        &self.id
    }
}

/// The one rule for a cell's and a device's ID, `kind` saying which: one or more ASCII letters, digits, `-` and `_`, so
/// it can be part of a telemetry topic, a file name or an API call as it is.
fn check_id(kind: &'static str, id: &str) -> Result<String, InvalidId> {
    let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    if !id.is_empty() && id.chars().all(allowed) {
        Ok(id.to_owned())
    } else {
        Err(InvalidId {
            kind,
            id: id.to_owned(),
        })
    }
}

/// A cell's name, as `demo`: one or more ASCII letters, digits, `-` and `_`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CellId(String);

impl CellId {
    /// The ID as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for CellId {
    type Err = InvalidId;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        check_id("cell", id).map(Self)
    }
}

impl fmt::Display for CellId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// The cell's name for a device, as `rct-1`, by the same rule as a [`CellId`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(String);

impl DeviceId {
    /// The ID as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Lets the cell look a device up by the text a client sent, which need not be a valid ID.
impl Borrow<str> for DeviceId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl FromStr for DeviceId {
    type Err = InvalidId;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        check_id("device", id).map(Self)
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Text that is not a [`CellId`] or a [`DeviceId`], whichever it was read as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidId {
    kind: &'static str,
    id: String,
}

impl fmt::Display for InvalidId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} is not a {} ID: use ASCII letters, digits, \"-\" and \"_\"",
            self.id, self.kind
        )
    }
}

impl Error for InvalidId {}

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
    use tokio::sync::watch;

    use super::*;

    #[test]
    fn a_cell_refuses_two_devices_with_one_id() {
        let demo: CellId = "demo".parse().expect("a valid ID");
        let handle = |id: &str| {
            let (_, state) = watch::channel(DeviceState {
                at: SystemTime::UNIX_EPOCH,
                availability: Availability::Available,
                states: Vec::new(),
            });
            DeviceHandle::new(
                id.parse().expect("a valid ID"),
                "ika_rct_digital",
                Vec::new(),
                state,
            )
        };
        assert_eq!(
            Cell::new(demo.clone(), [handle("rct-1"), handle("rct-2")])
                .map(|c| c.describe().devices.len()),
            Ok(2)
        );
        assert_eq!(
            Cell::new(demo, [handle("rct-1"), handle("rct-1")]).map(|_| ()),
            Err("two devices have the ID rct-1".to_owned())
        );
    }

    #[test]
    fn an_id_is_ascii_letters_digits_dashes_and_underscores() {
        for id in ["rct-1", "RCT_2", "7"] {
            let parsed: DeviceId = id.parse().expect("a valid ID");
            assert_eq!(parsed.as_str(), id);
            assert_eq!(parsed.to_string(), id);
            let parsed: CellId = id.parse().expect("a valid ID");
            assert_eq!(parsed.as_str(), id);
            assert_eq!(parsed.to_string(), id);
        }
        for id in ["", "rct/1", "rct 1", "rct-1\n", "rührer"] {
            let message = |kind| {
                format!("{id:?} is not a {kind} ID: use ASCII letters, digits, \"-\" and \"_\"")
            };
            let error = id.parse::<DeviceId>().expect_err("the ID is refused");
            assert_eq!(error.to_string(), message("device"));
            let error = id.parse::<CellId>().expect_err("the ID is refused");
            assert_eq!(error.to_string(), message("cell"));
        }
    }
}
