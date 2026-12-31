//! What a client can ask of a device of the cell, by the device's ID: the one way in from the servers, which never see
//! a device's handle.

use std::error::Error;
use std::fmt;
use std::time::SystemTime;

use lab_capabilities::heating::v1::HeatingState;
use lab_capabilities::stirring::v1::StirringState;
use lab_capabilities::{CapabilityError, CapabilityState};
use lab_quantities::{RotationalSpeed, Temperature};

use super::Cell;
use crate::actor::{DeviceHandle, DeviceId, HeatingHandle, StirringHandle, unavailable};

/// A capability's state, and when it was read from the device, on the cell's clock.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Reading<S> {
    /// When the device was read; it stands still while the device is
    /// [recovering](crate::actor::Availability::Recovering).
    pub at: SystemTime,
    /// What it reported.
    pub state: S,
}

/// Why a call on a device of the cell failed.
#[derive(Debug, Clone)]
pub enum CallError {
    /// The cell has no device with this ID, which may not even be a valid one.
    UnknownDevice(String),
    /// The device cannot do what was asked, whatever its state.
    NotOffered {
        /// The device.
        device: DeviceId,
        /// The capability it lacks, as "heating".
        capability: &'static str,
    },
    /// The device can do it, and it failed.
    Capability(CapabilityError),
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownDevice(id) => write!(f, "the cell has no device {id:?}"),
            Self::NotOffered { device, capability } => {
                write!(f, "device {device} has no {capability}")
            }
            Self::Capability(error) => error.fmt(f),
        }
    }
}

impl Error for CallError {}

impl From<CapabilityError> for CallError {
    fn from(error: CapabilityError) -> Self {
        Self::Capability(error)
    }
}

/// The calls on the cell's devices, each naming its device by ID.
///
/// A command goes through the device's actor, and is refused there or before it if the value is off the device's limits.
/// A state is the latest the actor published, so reading it sends nothing to the device and never waits; it fails with
/// [`Unavailable`](CapabilityError::Unavailable) once the device has no current readings.
impl Cell {
    /// Sets the device's target temperature and starts heating towards it.
    pub async fn set_target_temperature(
        &self,
        device: &str,
        target: Temperature,
    ) -> Result<(), CallError> {
        Ok(self.heating(device)?.set_target_temperature(target).await?)
    }

    /// Stops the device's heating.
    pub async fn stop_heating(&self, device: &str) -> Result<(), CallError> {
        Ok(self.heating(device)?.stop_heating().await?)
    }

    /// The device's latest heating state.
    pub fn heating_state(&self, device: &str) -> Result<Reading<HeatingState>, CallError> {
        self.heating(device)?;
        self.reading(device, |state| match state {
            CapabilityState::Heating(state) => Some(state),
            CapabilityState::Stirring(_) => None,
        })
    }

    /// Sets the device's target speed and starts stirring at it.
    pub async fn set_target_speed(
        &self,
        device: &str,
        target: RotationalSpeed,
    ) -> Result<(), CallError> {
        Ok(self.stirring(device)?.set_target_speed(target).await?)
    }

    /// Stops the device's stirring.
    pub async fn stop_stirring(&self, device: &str) -> Result<(), CallError> {
        Ok(self.stirring(device)?.stop_stirring().await?)
    }

    /// The device's latest stirring state.
    pub fn stirring_state(&self, device: &str) -> Result<Reading<StirringState>, CallError> {
        self.stirring(device)?;
        self.reading(device, |state| match state {
            CapabilityState::Stirring(state) => Some(state),
            CapabilityState::Heating(_) => None,
        })
    }

    /// Takes a person's word that they checked the device and it is safe to start, so commands that start it are
    /// carried out.
    ///
    /// It covers the device as it is now, so it is given once the device is available; one that came too early fails as
    /// [`DeviceHandle::confirm_safe`](crate::actor::DeviceHandle::confirm_safe) says.
    /// It sends nothing to the device, and confirming one that does not
    /// [need it](crate::actor::DeviceState::needs_confirmation) changes nothing.
    pub async fn confirm_safe(&self, device: &str) -> Result<(), CallError> {
        Ok(self.device(device)?.confirm_safe().await?)
    }

    fn device(&self, id: &str) -> Result<&DeviceHandle, CallError> {
        self.devices
            .get(id)
            .ok_or_else(|| CallError::UnknownDevice(id.to_owned()))
    }

    fn heating(&self, id: &str) -> Result<HeatingHandle, CallError> {
        let device = self.device(id)?;
        device.heating().ok_or_else(|| CallError::NotOffered {
            device: device.id().clone(),
            capability: "heating",
        })
    }

    fn stirring(&self, id: &str) -> Result<StirringHandle, CallError> {
        let device = self.device(id)?;
        device.stirring().ok_or_else(|| CallError::NotOffered {
            device: device.id().clone(),
            capability: "stirring",
        })
    }

    /// The one state of the device's latest that `pick` takes.
    fn reading<S>(
        &self,
        device: &str,
        pick: impl FnMut(CapabilityState) -> Option<S>,
    ) -> Result<Reading<S>, CallError> {
        let latest = self.device(device)?.state();
        let state = latest.states.into_iter().find_map(pick);
        Ok(Reading {
            at: latest.at,
            state: state.ok_or_else(unavailable)?,
        })
    }
}
