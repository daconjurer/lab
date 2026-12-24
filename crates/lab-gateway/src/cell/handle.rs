//! [`DeviceHandle`], the one way to a device from outside the core.

use lab_capabilities::Capability;
use tokio::sync::watch;

use super::{DeviceId, DeviceState};

/// A device of the cell, whatever its driver: what it is, what it can do, and its latest state.
///
/// Reading any of it is immediate and sends nothing to the device.
/// Clones are handles to the same device.
#[derive(Debug, Clone)]
pub struct DeviceHandle {
    id: DeviceId,
    kind: &'static str,
    capabilities: Vec<Capability>,
    state: watch::Receiver<DeviceState>,
}

impl DeviceHandle {
    /// A handle to the device whose state is published on `state`; `kind` names its driver, as `ika_rct_digital`.
    pub fn new(
        id: DeviceId,
        kind: &'static str,
        capabilities: Vec<Capability>,
        state: watch::Receiver<DeviceState>,
    ) -> Self {
        Self {
            id,
            kind,
            capabilities,
            state,
        }
    }

    /// The cell's name for the device.
    pub fn id(&self) -> &DeviceId {
        &self.id
    }

    /// The kind of device, as `ika_rct_digital`.
    pub fn kind(&self) -> &'static str {
        self.kind
    }

    /// What the device can do, known even while it is unavailable.
    pub fn capabilities(&self) -> &[Capability] {
        &self.capabilities
    }

    /// The latest state published; once its publisher is gone, the last one.
    pub fn state(&self) -> DeviceState {
        self.state.borrow().clone()
    }

    /// The states as they are published, for whoever needs to see each change.
    pub fn states(&self) -> watch::Receiver<DeviceState> {
        self.state.clone()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use lab_capabilities::{CapabilityState, HeatingLimits, HeatingState};
    use lab_quantities::{Limits, Temperature};

    use super::*;
    use crate::cell::Link;

    #[test]
    fn a_handle_tells_what_the_device_is_and_its_latest_state() {
        let celsius = Temperature::from_whole_celsius;
        let capabilities = vec![Capability::Heating(HeatingLimits {
            target: Limits {
                min: celsius(25),
                max: celsius(310),
                step: Some(celsius(1)),
            },
        })];
        let unavailable = DeviceState {
            at: SystemTime::UNIX_EPOCH,
            link: Link::Unavailable,
            states: Vec::new(),
        };
        let (publisher, state) = watch::channel(unavailable.clone());
        let id: DeviceId = "rct-1".parse().expect("a valid ID");
        let handle = DeviceHandle::new(id.clone(), "ika_rct_digital", capabilities.clone(), state);
        let clone = handle.clone();

        assert_eq!(handle.id(), &id);
        assert_eq!(handle.kind(), "ika_rct_digital");
        assert_eq!(handle.capabilities(), &capabilities);
        assert_eq!(handle.state(), unavailable);

        let connected = DeviceState {
            at: SystemTime::UNIX_EPOCH + Duration::from_secs(1),
            link: Link::Connected,
            states: vec![CapabilityState::Heating(HeatingState {
                target: celsius(80),
                temperature: celsius(22),
            })],
        };
        publisher.send_replace(connected.clone());
        drop(publisher);
        assert_eq!(handle.state(), connected);
        assert_eq!(clone.state(), connected);
    }
}
