//! The cell: its devices by ID, as the rest of the gateway sees them, with no protocol and no driver type.
//!
//! The [`Cell`] is closed: the servers and the rest of the gateway use it only through its methods, never its devices.
//! It reaches each device through its [`DeviceHandle`], whose [actor](crate::actor) knows nothing of the cell.

pub mod call;
pub mod description;

use std::collections::BTreeMap;

use crate::actor::{DeviceHandle, DeviceId};

/// The cell the gateway runs: its name and its devices.
#[derive(Debug, Clone)]
pub struct Cell {
    id: String,
    devices: BTreeMap<DeviceId, DeviceHandle>,
}

impl Cell {
    /// The cell `id`, of `devices`, whose actors run elsewhere; two devices with one ID are refused.
    pub fn new(id: &str, devices: impl IntoIterator<Item = DeviceHandle>) -> Result<Self, String> {
        let mut by_id = BTreeMap::new();
        for device in devices {
            if let Some(device) = by_id.insert(device.id().clone(), device) {
                return Err(format!("two devices have the ID {}", device.id()));
            }
        }
        Ok(Self {
            id: id.to_owned(),
            devices: by_id,
        })
    }

    /// The cell's name.
    pub fn id(&self) -> &str {
        &self.id
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use tokio::sync::watch;

    use super::*;
    use crate::actor::{Availability, DeviceState};

    #[test]
    fn a_cell_refuses_two_devices_with_one_id() {
        let handle = |id: &str| {
            let (_, state) = watch::channel(DeviceState {
                at: SystemTime::UNIX_EPOCH,
                availability: Availability::Available,
                needs_confirmation: false,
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
            Cell::new("demo", [handle("rct-1"), handle("rct-2")])
                .map(|c| c.describe().devices.len()),
            Ok(2)
        );
        assert_eq!(
            Cell::new("demo", [handle("rct-1"), handle("rct-1")]).map(|_| ()),
            Err("two devices have the ID rct-1".to_owned())
        );
    }
}
