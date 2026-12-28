//! Version 1 of the [`Heating`] contract.

use lab_quantities::{Limits, Temperature};

use crate::{CapabilityError, LimitsOf, StateOf};

/// The version of the [`Heating`] contract, which a cell advertises beside the device's limits.
/// A change to it that would break a client is a new version, in a module of its own beside this one.
pub const VERSION: u32 = 1;

/// Adds heat to bring a load up to a target temperature and hold it there; it cannot remove heat.
///
/// A target below the current temperature is accepted: the device stops adding heat and the load cools by itself, at
/// a rate the device does not control.
/// A target below the room is not: it could only mean "do not heat", which [`stop_heating`](Self::stop_heating) says,
/// so the lowest target of its [`HeatingLimits`] is never below [`Temperature::STANDARD_AMBIENT`], and code that needs
/// cooling finds out at once.
pub trait Heating {
    /// Sets the target and starts heating towards it; heating already on moves to the new target.
    /// The target is within the device's [`HeatingLimits`] and on their step, as [`Offered`](crate::Offered) checks.
    /// If the device does not take the new target, the call fails, and heating that was on may carry on at the old one:
    /// whether to stop it is the caller's to decide.
    fn set_target_temperature(
        &mut self,
        target: Temperature,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Stops adding heat; the device keeps its target, which the next
    /// [`set_target_temperature`](Self::set_target_temperature) replaces.
    /// `Ok` means the stop was sent: a device whose writes get no reply, such as one that speaks NAMUR, cannot confirm
    /// that it took it.
    fn stop_heating(&mut self) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// The target the device holds, whether or not it is heating.
    fn target_temperature(
        &mut self,
    ) -> impl Future<Output = Result<Temperature, CapabilityError>> + Send;

    /// The temperature the device regulates, measured now.
    fn temperature(&mut self) -> impl Future<Output = Result<Temperature, CapabilityError>> + Send;
}

/// The absolute limits of a [`Heating`] device.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatingLimits {
    /// The targets it accepts, from [`Temperature::STANDARD_AMBIENT`] up.
    pub target: Limits<Temperature>,
}

impl<D: Heating> LimitsOf<D> for HeatingLimits {}

/// What a [`Heating`] device reports about itself.
///
/// It does not say whether heating is on: not every device can report it, so that is for whoever commands it to know.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatingState {
    /// The target the device holds, whether or not it is heating.
    pub target: Temperature,
    /// The temperature the device regulates, as measured.
    pub temperature: Temperature,
}

impl<D: Heating> StateOf<D> for HeatingState {}

#[cfg(test)]
mod tests {
    #[test]
    fn the_module_is_named_after_the_version() {
        assert!(module_path!().ends_with(&format!("::heating::v{}::tests", super::VERSION)));
    }
}
