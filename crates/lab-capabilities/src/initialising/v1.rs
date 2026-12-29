//! Version 1 of the [`Initialising`] contract.

#[cfg(doc)]
use crate::volume_control::v1::VolumeControlState;
use crate::{CapabilityError, StateOf};

/// The version of the [`Initialising`] contract.
/// A change to it that would break a client is a new version, in a module of its own beside this one.
pub const VERSION: u32 = 1;

/// Finds the device's own reference position, as a syringe pump does by driving its plunger to the end of its stroke,
/// before which it refuses to move.
///
/// It moves the device, and whatever that moves: a pump pushes out the liquid it holds.
/// So a host never does it by itself, not even when it connects or reconnects; a client asks for it, knowing where the
/// liquid goes.
/// It has no limits, so it needs no [`Offered`](crate::Offered).
pub trait Initialising {
    /// Starts initialising, whether or not the device already is, and returns once the device accepts it, not when it
    /// ends: the [`InitialisingState`] says when it does.
    /// It is also how a device recovers from a blocked move.
    /// While the device is carrying out a move, this fails with [`Busy`](CapabilityError::Busy) and changes nothing.
    fn initialise(&mut self) -> impl Future<Output = Result<(), CapabilityError>> + Send;
}

/// What an [`Initialising`] device reports about itself; an initialisation that failed is reported as in
/// [`VolumeControlState`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InitialisingState {
    /// Whether the device knows its position, and so accepts moves; a device may lose it, as after a power cut or a
    /// blocked plunger.
    pub initialised: bool,
    /// Whether the device is still carrying out a move or initialising, as in [`VolumeControlState`].
    pub busy: bool,
}

impl<D: Initialising> StateOf<D> for InitialisingState {}

#[cfg(test)]
mod tests {
    #[test]
    fn the_module_is_named_after_the_version() {
        assert!(module_path!().ends_with(&format!("::initialising::v{}::tests", super::VERSION)));
    }
}
