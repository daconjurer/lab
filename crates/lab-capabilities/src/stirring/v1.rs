//! Version 1 of the [`Stirring`] contract.

use lab_quantities::{Limits, RotationalSpeed};

use crate::{CapabilityError, LimitsOf, StateOf};

/// The version of the [`Stirring`] contract.
/// A change to it that would break a client is a new version, in a module of its own beside this one.
pub const VERSION: u32 = 1;

/// Turns a stirrer at a target speed.
pub trait Stirring {
    /// Sets the target speed and starts stirring at it; stirring already on moves to the new speed.
    /// The speed is within the device's [`StirringLimits`] and on their step, as [`Offered`](crate::Offered) checks.
    /// If the device does not take the new target, the call fails, and stirring that was on may carry on at the old
    /// speed: whether to stop it is the caller's to decide.
    fn set_target_speed(
        &mut self,
        target: RotationalSpeed,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Stops stirring; the device keeps its target speed, which the next
    /// [`set_target_speed`](Self::set_target_speed) replaces.
    /// `Ok` means the stop was sent: a device whose writes get no reply, such as one that speaks NAMUR, cannot confirm
    /// that it took it.
    fn stop_stirring(&mut self) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// The target speed the device holds, whether or not it is stirring.
    fn target_speed(
        &mut self,
    ) -> impl Future<Output = Result<RotationalSpeed, CapabilityError>> + Send;

    /// The stirrer's speed, measured now.
    fn speed(&mut self) -> impl Future<Output = Result<RotationalSpeed, CapabilityError>> + Send;
}

/// The absolute limits of a [`Stirring`] device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StirringLimits {
    /// The target speeds it accepts.
    pub target: Limits<RotationalSpeed>,
}

impl<D: Stirring> LimitsOf<D> for StirringLimits {}

/// What a [`Stirring`] device reports about itself.
///
/// It does not say whether stirring is on, as [`HeatingState`](crate::heating::v1::HeatingState) does not for heating.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StirringState {
    /// The target speed the device holds, whether or not it is stirring.
    pub target: RotationalSpeed,
    /// The stirrer's speed, as measured.
    pub speed: RotationalSpeed,
}

impl<D: Stirring> StateOf<D> for StirringState {}

#[cfg(test)]
mod tests {
    #[test]
    fn the_module_is_named_after_the_version() {
        assert!(module_path!().ends_with(&format!("::stirring::v{}::tests", super::VERSION)));
    }
}
