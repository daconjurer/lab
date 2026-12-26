//! What a cell advertises: its ID and, for each device, what it is, whether it can be used now, and what it can do.
//!
//! It is protocol-free, so each server that tells clients what the cell is (the cell API now, SiLA servers later)
//! converts the same description.
//!
//! # Examples
//!
//! A cell with one hotplate stirrer that answers: the description says what it is, that it can be used now, and the
//! limits of each thing it can do.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use std::collections::BTreeMap;
//! use std::time::SystemTime;
//!
//! use lab_capabilities::{Capability, HeatingLimits};
//! use lab_gateway::cell::description::describe;
//! use lab_gateway::cell::{Availability, DeviceHandle, DeviceId, DeviceState};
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
//!     states: Vec::new(),
//! });
//! let id: DeviceId = "rct-1".parse()?;
//! let handle = DeviceHandle::new(id.clone(), "ika_rct_digital", vec![heating], state);
//! let devices = BTreeMap::from([(id, handle)]);
//!
//! let cell = describe("demo", &devices);
//!
//! assert_eq!(cell.id, "demo");
//! let device = &cell.devices[0];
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
//! # use std::collections::BTreeMap;
//! # use std::time::SystemTime;
//! # use lab_capabilities::{Capability, StirringLimits};
//! # use lab_gateway::cell::description::describe;
//! # use lab_gateway::cell::{Availability, DeviceHandle, DeviceId, DeviceState};
//! # use lab_quantities::{Limits, RotationalSpeed};
//! # use tokio::sync::watch;
//! let rpm = RotationalSpeed::from_whole_rpm;
//! let stirring = Capability::Stirring(StirringLimits {
//!     target: Limits { min: rpm(0), max: rpm(1500), step: Some(rpm(1)) },
//! });
//! let state = |availability| DeviceState { at: SystemTime::UNIX_EPOCH, availability, states: Vec::new() };
//! let (publisher, states) = watch::channel(state(Availability::Available));
//! let id: DeviceId = "rct-1".parse()?;
//! let handle = DeviceHandle::new(id.clone(), "ika_rct_digital", vec![stirring], states);
//! let devices = BTreeMap::from([(id, handle)]);
//!
//! // The actor gives the device up.
//! publisher.send_replace(state(Availability::Unavailable));
//! let cell = describe("demo", &devices);
//!
//! assert_eq!(cell.devices[0].availability, Availability::Unavailable);
//! assert_eq!(cell.devices[0].capabilities, [stirring]);
//! # Ok(())
//! # }
//! ```

use std::collections::BTreeMap;

use lab_capabilities::Capability;

use super::{Availability, DeviceHandle, DeviceId};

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
    /// Whether clients can use the device now; the rest is fixed while the gateway runs.
    pub availability: Availability,
    /// What the device can do, with its limits, whether or not it is available.
    pub capabilities: Vec<Capability>,
}

/// What the cell `cell` advertises now, with `devices`: read from each handle's latest state, so it never waits for a
/// device, and describes one that is gone in full.
pub fn describe(cell: &str, devices: &BTreeMap<DeviceId, DeviceHandle>) -> CellDescription {
    CellDescription {
        id: cell.to_owned(),
        devices: devices
            .values()
            .map(|device| DeviceDescription {
                id: device.id().clone(),
                kind: device.kind(),
                availability: device.state().availability,
                capabilities: device.capabilities().to_vec(),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use lab_capabilities::{HeatingLimits, StirringLimits};
    use lab_quantities::{Limits, RotationalSpeed, Temperature};
    use tokio::sync::watch;

    use super::*;
    use crate::cell::DeviceState;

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

    /// The handles of `devices`, each with its ID, capabilities and availability, keyed by ID.
    fn handles(
        devices: &[(&str, Vec<Capability>, Availability)],
    ) -> BTreeMap<DeviceId, DeviceHandle> {
        devices
            .iter()
            .map(|(id, capabilities, availability)| {
                let id: DeviceId = id.parse().expect("a valid ID");
                let (_, state) = watch::channel(DeviceState {
                    at: SystemTime::UNIX_EPOCH,
                    availability: *availability,
                    states: Vec::new(),
                });
                let handle =
                    DeviceHandle::new(id.clone(), "ika_rct_digital", capabilities.clone(), state);
                (id, handle)
            })
            .collect()
    }

    #[test]
    fn a_cell_describes_its_devices_ordered_by_id() {
        let devices = handles(&[
            ("rct-2", vec![heating()], Availability::Available),
            ("rct-1", vec![heating()], Availability::Available),
        ]);

        let description = describe("demo", &devices);

        assert_eq!(description.id, "demo");
        let ids: Vec<_> = description.devices.iter().map(|d| d.id.as_str()).collect();
        assert_eq!(ids, ["rct-1", "rct-2"]);
    }

    #[test]
    fn a_device_is_described_with_the_capabilities_it_has_and_no_others() {
        let devices = handles(&[("rct-1", vec![heating()], Availability::Available)]);

        let description = describe("demo", &devices);

        assert_eq!(description.devices[0].capabilities, [heating()]);
    }

    #[test]
    fn an_unavailable_device_is_still_described_in_full() {
        let devices = handles(&[(
            "rct-1",
            vec![heating(), stirring()],
            Availability::Unavailable,
        )]);

        let description = describe("demo", &devices);

        assert_eq!(
            description.devices,
            [DeviceDescription {
                id: "rct-1".parse().expect("a valid ID"),
                kind: "ika_rct_digital",
                availability: Availability::Unavailable,
                capabilities: vec![heating(), stirring()],
            }]
        );
    }
}
