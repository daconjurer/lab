//! Version 1 of the [`VolumeControl`] contract.

use lab_quantities::{FlowRate, Limits, Volume};

#[cfg(doc)]
use crate::initialising::v1::Initialising;
use crate::{CapabilityError, LimitsOf, StateOf};

/// The version of the [`VolumeControl`] contract.
/// A change to it that would break a client is a new version, in a module of its own beside this one.
pub const VERSION: u32 = 1;

/// Holds a volume of liquid, as a syringe does, and draws liquid in or pushes it out by moving to another volume.
///
/// A move names the volume to hold at its end, not how much to move, so asking twice moves the plunger once: after an
/// [`Unavailable`](CapabilityError::Unavailable), when whether the move started is unknown, the state says what the
/// device holds, and asking again is safe as long as the valve has not turned since.
/// Moving 1 mL out is a move to 1 mL less than the volume held.
///
/// It is about the device alone, and is no transfer: where the liquid comes from or goes to depends on the port that is
/// open and what is connected to it, which the device does not know, and neither the move nor the state says that any
/// liquid arrived.
///
/// A device that must be initialised first refuses to move until it is, with [`Device`](CapabilityError::Device);
/// that is [`Initialising`], a capability of its own, since it moves the liquid too.
pub trait VolumeControl {
    /// Starts moving to hold `volume`, at `rate`, and returns once the device accepts the move, not when it ends: the
    /// [`VolumeControlState`] says when it does.
    /// Both are within the device's [`VolumeControlLimits`], as [`Offered`](crate::Offered) checks, and rounded to its resolution.
    /// The move takes as long as its volume takes at that rate, plus the time the device needs to speed up and slow
    /// down.
    /// While the device is carrying out a move, this one fails with [`Busy`](CapabilityError::Busy) and changes nothing.
    fn move_to_volume(
        &mut self,
        volume: Volume,
        rate: FlowRate,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Stops the move where it is; the device then holds what its [`VolumeControlState`] says, and the rest of the move is
    /// dropped.
    /// With no move to stop it does nothing.
    fn stop_move(&mut self) -> impl Future<Output = Result<(), CapabilityError>> + Send;
}

/// The absolute limits of a [`VolumeControl`] device, for the syringe it has.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeControlLimits {
    /// The volumes it can hold, without a step: a volume finer than its resolution is rounded, not refused.
    pub volume: Limits<Volume>,
    /// The flow rates it can move liquid at, without a step, as for the volume.
    pub rate: Limits<FlowRate>,
    /// The difference between two neighbouring volumes it can hold; it holds the one nearest the volume asked for.
    pub volume_resolution: Volume,
    /// The difference between two neighbouring flow rates; it moves at the one nearest the rate asked for.
    /// Near the lowest rate that can be a large part of the rate.
    pub rate_resolution: FlowRate,
}

impl<D: VolumeControl> LimitsOf<D> for VolumeControlLimits {}

/// What a [`VolumeControl`] device reports about itself.
///
/// A move that failed after the device accepted it, as when the plunger is blocked, makes the read fail with
/// [`Device`](CapabilityError::Device).
/// So does a device that must be initialised first and is not, or not yet: it does not know what it holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VolumeControlState {
    /// The volume held, as measured, so it is right during a move and after a stopped one.
    pub volume: Volume,
    /// Whether the device is still carrying out a move, and so would answer another with
    /// [`Busy`](CapabilityError::Busy).
    /// It is the device's, not the capability's: a pump that cannot move its plunger while its valve turns is busy then too.
    pub busy: bool,
}

impl<D: VolumeControl> StateOf<D> for VolumeControlState {}

#[cfg(test)]
mod tests {
    #[test]
    fn the_module_is_named_after_the_version() {
        assert!(module_path!().ends_with(&format!("::volume_control::v{}::tests", super::VERSION)));
    }
}
