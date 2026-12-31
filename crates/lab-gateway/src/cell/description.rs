//! What a cell advertises: its ID and, for each device, what it is, whether it can be used now, and what it can do.
//!
//! It names no protocol type, and the gateway builds without any protocol (`--no-default-features`, checked in
//! `just rust-lint`); each server converts it to its own protocol, as the cell API does with
//! `servers::cell_api::to_proto`, so the SiLA 2 servers planned for a later phase can describe the cell from the same
//! value.
//!
//! # Examples
//!
//! A cell with one hotplate stirrer that answers: the description says what it is, that it can be used now, and the
//! limits of each thing it can do.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use std::time::SystemTime;
//!
//! use lab_capabilities::heating::v1::HeatingLimits;
//! use lab_capabilities::Capability;
//! use lab_gateway::actor::{Availability, DeviceHandle, DeviceState};
//! use lab_gateway::cell::Cell;
//! use lab_quantities::{Limits, Temperature};
//! use tokio::sync::watch;
//!
//! let celsius = Temperature::from_whole_celsius;
//! let heating = Capability::Heating(HeatingLimits {
//!     target: Limits { min: celsius(25), max: celsius(310), step: Some(celsius(1)) },
//! });
//! // The device's actor publishes its state on this channel; here the test does.
//! let (_publisher, state) = watch::channel(DeviceState {
//!     at: SystemTime::UNIX_EPOCH,
//!     availability: Availability::Available,
//!     needs_confirmation: false,
//!     states: Vec::new(),
//! });
//! let handle = DeviceHandle::new("rct-1".parse()?, "ika_rct_digital", vec![heating], state);
//! let cell = Cell::new("demo", [handle])?;
//!
//! let description = cell.describe();
//!
//! assert_eq!(description.id, "demo");
//! let device = &description.devices[0];
//! assert_eq!(device.id.as_str(), "rct-1");
//! assert_eq!(device.kind, "ika_rct_digital");
//! assert_eq!(device.availability, Availability::Available);
//! assert_eq!(device.capabilities, [heating]);
//! # Ok(())
//! # }
//! ```
//!
//! A device that stops answering is still described in full, since what it can do does not change while it is gone;
//! only its availability does, and the next description shows it at once, without waiting for the device.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # use std::time::SystemTime;
//! # use lab_capabilities::stirring::v1::StirringLimits;
//! # use lab_capabilities::Capability;
//! # use lab_gateway::actor::{Availability, DeviceHandle, DeviceState};
//! # use lab_gateway::cell::Cell;
//! # use lab_quantities::{Limits, RotationalSpeed};
//! # use tokio::sync::watch;
//! let rpm = RotationalSpeed::from_whole_rpm;
//! let stirring = Capability::Stirring(StirringLimits {
//!     target: Limits { min: rpm(0), max: rpm(1500), step: Some(rpm(1)) },
//! });
//! let state = |availability| DeviceState {
//!     at: SystemTime::UNIX_EPOCH,
//!     availability,
//!     needs_confirmation: false,
//!     states: Vec::new(),
//! };
//! let (publisher, states) = watch::channel(state(Availability::Available));
//! let handle = DeviceHandle::new("rct-1".parse()?, "ika_rct_digital", vec![stirring], states);
//! let cell = Cell::new("demo", [handle])?;
//!
//! // The actor gives the device up.
//! publisher.send_replace(state(Availability::Unavailable));
//! let description = cell.describe();
//!
//! assert_eq!(description.devices[0].availability, Availability::Unavailable);
//! assert_eq!(description.devices[0].capabilities, [stirring]);
//! # Ok(())
//! # }
//! ```

use lab_capabilities::Capability;

use super::Cell;
use crate::actor::{Availability, DeviceId};

/// A cell, as it advertises itself.
#[derive(Debug, Clone, PartialEq)]
pub struct CellDescription {
    /// The cell's name.
    pub id: String,
    /// Every device the cell runs, ordered by ID.
    pub devices: Vec<DeviceDescription>,
}

/// One device of a cell, as the cell advertises it.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceDescription {
    /// The cell's name for the device.
    pub id: DeviceId,
    /// The kind of device, as `ika_rct_digital`.
    pub kind: &'static str,
    /// Whether clients can use the device now.
    pub availability: Availability,
    /// Whether commands that start the device are refused until a person confirms it is safe, as
    /// [`DeviceState::needs_confirmation`](crate::actor::DeviceState::needs_confirmation) says.
    pub needs_confirmation: bool,
    /// What the device can do, with its limits, whether or not it is available.
    pub capabilities: Vec<Capability>,
}

impl Cell {
    /// What the cell advertises now: read from each device's latest state, so it never waits for a device, and
    /// describes one that is gone in full.
    pub fn describe(&self) -> CellDescription {
        CellDescription {
            id: self.id.clone(),
            devices: self
                .devices
                .values()
                .map(|device| {
                    let state = device.state();
                    DeviceDescription {
                        id: device.id().clone(),
                        kind: device.kind(),
                        availability: state.availability,
                        needs_confirmation: state.needs_confirmation,
                        capabilities: device.capabilities().to_vec(),
                    }
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use lab_capabilities::heating::v1::HeatingLimits;
    use lab_capabilities::stirring::v1::StirringLimits;
    use lab_quantities::{Limits, RotationalSpeed, Temperature};
    use tokio::sync::watch;

    use super::*;
    use crate::actor::{DeviceHandle, DeviceState};

    fn heating() -> Capability {
        let celsius = Temperature::from_whole_celsius;
        Capability::Heating(HeatingLimits {
            target: Limits {
                min: celsius(25),
                max: celsius(310),
                step: Some(celsius(1)),
            },
        })
    }

    fn stirring() -> Capability {
        let rpm = RotationalSpeed::from_whole_rpm;
        Capability::Stirring(StirringLimits {
            target: Limits {
                min: rpm(50),
                max: rpm(1500),
                step: Some(rpm(10)),
            },
        })
    }

    /// The cell `demo` of `devices`, each with its ID, capabilities and availability.
    fn cell(devices: &[(&str, Vec<Capability>, Availability)]) -> Cell {
        let handles = devices.iter().map(|(id, capabilities, availability)| {
            let id: DeviceId = id.parse().expect("a valid ID");
            let (_, state) = watch::channel(DeviceState {
                at: SystemTime::UNIX_EPOCH,
                availability: *availability,
                needs_confirmation: false,
                states: Vec::new(),
            });
            DeviceHandle::new(id, "ika_rct_digital", capabilities.clone(), state)
        });
        Cell::new("demo", handles).expect("the IDs differ")
    }

    #[test]
    fn a_cell_describes_its_devices_ordered_by_id() {
        let cell = cell(&[
            ("rct-2", vec![heating()], Availability::Available),
            ("rct-1", vec![heating()], Availability::Available),
        ]);

        let description = cell.describe();

        assert_eq!(description.id, "demo");
        let ids: Vec<_> = description.devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["rct-1", "rct-2"]);
    }

    #[test]
    fn a_device_is_described_with_the_capabilities_it_has_and_no_others() {
        let cell = cell(&[("rct-1", vec![heating()], Availability::Available)]);

        let description = cell.describe();

        assert_eq!(description.devices[0].capabilities, [heating()]);
    }

    #[test]
    fn an_unavailable_device_is_still_described_in_full() {
        let cell = cell(&[(
            "rct-1",
            vec![heating(), stirring()],
            Availability::Unavailable,
        )]);

        let description = cell.describe();

        assert_eq!(
            description.devices,
            [DeviceDescription {
                id: "rct-1".parse().expect("a valid ID"),
                kind: "ika_rct_digital",
                availability: Availability::Unavailable,
                needs_confirmation: false,
                capabilities: vec![heating(), stirring()],
            }]
        );
    }
}
