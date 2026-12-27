//! [`Offered`]: a capability as its clients use it, a device held to the capability's absolute limits.

use lab_quantities::{FlowRate, RotationalSpeed, Temperature, Time, Volume};

use crate::heating::v1::{Heating, HeatingLimits, HeatingState};
use crate::stirring::v1::{Stirring, StirringLimits, StirringState};
use crate::valve_positioning::v1::{
    ValvePositioning, ValvePositioningLimits, ValvePositioningState,
};
use crate::volume_control::v1::{VolumeControl, VolumeControlLimits, VolumeControlState};
use crate::{CapabilityError, CommsWatchdog, CommsWatchdogLimits, Limited, LimitsOf, Stateful};

/// One capability of a device, as its clients use it: the device, which carries out the capability over whatever
/// reaches it, held to the capability's absolute limits `L`.
///
/// A value outside the limits fails with [`OutOfRange`](CapabilityError::OutOfRange), and one off their step with
/// [`Resolution`](CapabilityError::Resolution), without reaching the device; everything else goes to the device as
/// it is.
/// The limits are the capability's, not the device's to report, so reading them needs no connection.
///
/// An `Offered` owns its device, so it offers one capability of it: a device that has several is offered once per
/// capability, through as many handles as it takes to reach it, as the gateway does through its device actor.
///
/// The limits must be valid for the device ([`LimitsOf`]), so a device that cannot heat is never offered with heating
/// limits, not even as a type:
///
/// ```compile_fail,E0277
/// use lab_capabilities::heating::v1::HeatingLimits;
/// use lab_capabilities::Offered;
///
/// struct Thermometer;
///
/// fn offer(_: Offered<HeatingLimits, Thermometer>) {}
/// ```
#[derive(Debug, Clone)]
pub struct Offered<L: LimitsOf<D>, D> {
    limits: L,
    device: D,
}

impl<L: LimitsOf<D> + Copy, D> Offered<L, D> {
    /// `device`, held to the limits its type declares.
    pub fn new(device: D) -> Self
    where
        D: Limited<L>,
    {
        Self::with_limits(D::limits(), device)
    }

    /// `device`, held to `limits`: for a device reached through a type that hides its driver, and so its declared
    /// limits, such as a handle to the gateway's device actor, or one whose limits come from its configuration, as a
    /// pump's from the syringe fitted.
    pub fn with_limits(limits: L, device: D) -> Self {
        Self { limits, device }
    }

    /// The limits the device is held to.
    pub fn limits(&self) -> L {
        self.limits
    }
}

impl<D: Heating> Offered<HeatingLimits, D> {
    /// [`Heating::set_target_temperature`], for a target within the limits and on their step.
    pub async fn set_target_temperature(
        &mut self,
        target: Temperature,
    ) -> Result<(), CapabilityError> {
        let target = self.limits.target.check(target)?;
        self.device.set_target_temperature(target).await
    }

    /// [`Heating::stop_heating`].
    pub async fn stop_heating(&mut self) -> Result<(), CapabilityError> {
        self.device.stop_heating().await
    }

    /// [`Heating::target_temperature`].
    pub async fn target_temperature(&mut self) -> Result<Temperature, CapabilityError> {
        self.device.target_temperature().await
    }

    /// [`Heating::temperature`].
    pub async fn temperature(&mut self) -> Result<Temperature, CapabilityError> {
        self.device.temperature().await
    }

    /// [`Stateful::read_state`] for the [`HeatingState`].
    pub async fn read_state(&mut self) -> Result<HeatingState, CapabilityError>
    where
        D: Stateful<HeatingState>,
    {
        self.device.read_state().await
    }
}

impl<D: Stirring> Offered<StirringLimits, D> {
    /// [`Stirring::set_target_speed`], for a speed within the limits and on their step.
    pub async fn set_target_speed(
        &mut self,
        target: RotationalSpeed,
    ) -> Result<(), CapabilityError> {
        let target = self.limits.target.check(target)?;
        self.device.set_target_speed(target).await
    }

    /// [`Stirring::stop_stirring`].
    pub async fn stop_stirring(&mut self) -> Result<(), CapabilityError> {
        self.device.stop_stirring().await
    }

    /// [`Stirring::target_speed`].
    pub async fn target_speed(&mut self) -> Result<RotationalSpeed, CapabilityError> {
        self.device.target_speed().await
    }

    /// [`Stirring::speed`].
    pub async fn speed(&mut self) -> Result<RotationalSpeed, CapabilityError> {
        self.device.speed().await
    }

    /// [`Stateful::read_state`] for the [`StirringState`].
    pub async fn read_state(&mut self) -> Result<StirringState, CapabilityError>
    where
        D: Stateful<StirringState>,
    {
        self.device.read_state().await
    }
}

impl<D: VolumeControl> Offered<VolumeControlLimits, D> {
    /// [`VolumeControl::move_to_volume`], for a volume and a rate within the limits.
    pub async fn move_to_volume(
        &mut self,
        volume: Volume,
        rate: FlowRate,
    ) -> Result<(), CapabilityError> {
        let volume = self.limits.volume.check(volume)?;
        let rate = self.limits.rate.check(rate)?;
        self.device.move_to_volume(volume, rate).await
    }

    /// [`VolumeControl::stop_move`].
    pub async fn stop_move(&mut self) -> Result<(), CapabilityError> {
        self.device.stop_move().await
    }

    /// [`Stateful::read_state`] for the [`VolumeControlState`].
    pub async fn read_state(&mut self) -> Result<VolumeControlState, CapabilityError>
    where
        D: Stateful<VolumeControlState>,
    {
        self.device.read_state().await
    }
}

impl<D: ValvePositioning> Offered<ValvePositioningLimits, D> {
    /// [`ValvePositioning::move_to_port`], for a port the valve has.
    pub async fn move_to_port(&mut self, port: u8) -> Result<(), CapabilityError> {
        let port = self.limits.check(port)?;
        self.device.move_to_port(port).await
    }

    /// [`Stateful::read_state`] for the [`ValvePositioningState`].
    pub async fn read_state(&mut self) -> Result<ValvePositioningState, CapabilityError>
    where
        D: Stateful<ValvePositioningState>,
    {
        self.device.read_state().await
    }
}

impl<D: CommsWatchdog> Offered<CommsWatchdogLimits, D> {
    /// [`CommsWatchdog::arm`], for a timeout within the limits.
    pub async fn arm(&mut self, timeout: Time) -> Result<(), CapabilityError> {
        let timeout = self.limits.timeout.check(timeout)?;
        self.device.arm(timeout).await
    }
}
