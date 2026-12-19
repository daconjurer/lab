//! [`DeviceHandle`], the one way to a device from outside the core.

use tokio::sync::watch;

use super::{Capabilities, DeviceId, DeviceState};

/// A device of the cell, whatever its driver: what it is, what it can do, and its latest state.
///
/// Reading any of it is immediate and sends nothing to the device.
/// Clones are handles to the same device.
#[derive(Debug, Clone)]
pub struct DeviceHandle {
    id: DeviceId,
    kind: &'static str,
    capabilities: Capabilities,
    state: watch::Receiver<DeviceState>,
}

impl DeviceHandle {
    /// A handle to the device whose state is published on `state`; `kind` names its driver, as `ika_rct_digital`.
    pub fn new(
        id: DeviceId,
        kind: &'static str,
        capabilities: Capabilities,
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
    pub fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    /// The latest state published; once its publisher is gone, the last one.
    pub fn state(&self) -> DeviceState {
        *self.state.borrow()
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use lab_capabilities::HeatingState;
    use lab_quantities::{Limits, Temperature};

    use super::*;
    use crate::cell::Link;

    #[test]
    fn a_handle_tells_what_the_device_is_and_its_latest_state() {
        let celsius = Temperature::from_whole_celsius;
        let capabilities = Capabilities {
            heating: Some(Limits {
                min: celsius(25),
                max: celsius(310),
                step: Some(celsius(1)),
            }),
            stirring: None,
        };
        let unavailable = DeviceState {
            at: SystemTime::UNIX_EPOCH,
            link: Link::Unavailable,
            heating: None,
            stirring: None,
        };
        let (publisher, state) = watch::channel(unavailable);
        let id: DeviceId = "rct-1".parse().expect("a valid ID");
        let handle = DeviceHandle::new(id.clone(), "ika_rct_digital", capabilities, state);
        let clone = handle.clone();

        assert_eq!(handle.id(), &id);
        assert_eq!(handle.kind(), "ika_rct_digital");
        assert_eq!(handle.capabilities(), &capabilities);
        assert_eq!(handle.state(), unavailable);

        let connected = DeviceState {
            at: SystemTime::UNIX_EPOCH + Duration::from_secs(1),
            link: Link::Connected,
            heating: Some(HeatingState {
                target: celsius(80),
                temperature: celsius(22),
            }),
            stirring: None,
        };
        publisher.send_replace(connected);
        drop(publisher);
        assert_eq!(handle.state(), connected);
        assert_eq!(clone.state(), connected);
    }
}
