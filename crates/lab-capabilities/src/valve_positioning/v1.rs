//! Version 1 of the [`ValvePositioning`] contract.

#[cfg(doc)]
use crate::volume_control::v1::VolumeControlState;
use crate::{CapabilityError, LimitsOf, NoSuchPort, StateOf};

/// The version of the [`ValvePositioning`] contract.
/// A change to it that would break a client is a new version, in a module of its own beside this one.
pub const VERSION: u32 = 1;

/// Turns a valve that connects one of its ports at a time.
///
/// What is connected to a port is not the device's to know, so a port here is a number, not a vessel.
pub trait ValvePositioning {
    /// Starts turning the valve to `port`, and returns once the device accepts the move, not when it ends: the
    /// [`ValvePositioningState`] says when it does.
    /// The port is one of the device's [`ValvePositioningLimits`], as [`Offered`](crate::Offered) checks.
    /// On its way the valve may pass over other ports.
    /// While the device is carrying out a move, this one fails with [`Busy`](CapabilityError::Busy) and changes nothing.
    fn move_to_port(
        &mut self,
        port: u8,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;
}

/// The absolute limits of a [`ValvePositioning`] device.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValvePositioningLimits {
    /// How many ports its valve has, numbered from 1.
    pub ports: u8,
}

impl ValvePositioningLimits {
    /// `port` if the valve has it.
    pub fn check(&self, port: u8) -> Result<u8, NoSuchPort> {
        if (1..=self.ports).contains(&port) {
            Ok(port)
        } else {
            Err(NoSuchPort {
                port,
                ports: self.ports,
            })
        }
    }
}

impl<D: ValvePositioning> LimitsOf<D> for ValvePositioningLimits {}

/// What a [`ValvePositioning`] device reports about itself; a move that failed is reported as in [`VolumeControlState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ValvePositioningState {
    /// The port connected; while the device is busy it may be the one the valve is leaving or the one it is turning to.
    pub port: u8,
    /// Whether the device is still carrying out a move, as in [`VolumeControlState`].
    pub busy: bool,
}

impl<D: ValvePositioning> StateOf<D> for ValvePositioningState {}

#[cfg(test)]
mod tests {
    #[test]
    fn the_module_is_named_after_the_version() {
        assert!(
            module_path!().ends_with(&format!("::valve_positioning::v{}::tests", super::VERSION))
        );
    }
}
