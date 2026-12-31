//! A device as its actor publishes it: its ID, whether it can be used, and its latest readings.

use std::borrow::Borrow;
use std::error::Error;
use std::fmt;
use std::str::FromStr;
use std::time::SystemTime;

use lab_capabilities::{CapabilityError, CapabilityState};
use lab_clock::Clock;
use tokio::sync::watch;

/// The cell's name for a device, as `rct-1`: one or more ASCII letters, digits, `-` and `_`, so it can be part of a
/// telemetry topic or an API call as it is.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DeviceId(String);

impl DeviceId {
    /// The ID as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// Lets the cell look a device up by the text a client sent, which need not be a valid ID.
impl Borrow<str> for DeviceId {
    fn borrow(&self) -> &str {
        &self.0
    }
}

impl FromStr for DeviceId {
    type Err = InvalidDeviceId;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        let allowed = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
        if !id.is_empty() && id.chars().all(allowed) {
            Ok(Self(id.to_owned()))
        } else {
            Err(InvalidDeviceId(id.to_owned()))
        }
    }
}

impl fmt::Display for DeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Text that is not a [`DeviceId`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidDeviceId(String);

impl fmt::Display for InvalidDeviceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{:?} is not a device ID: use ASCII letters, digits, \"-\" and \"_\"",
            self.0
        )
    }
}

impl Error for InvalidDeviceId {}

/// Whether clients can use a device through its actor: a policy over whether it answers, which an open connection
/// alone does not show, and not the connection itself, which the transport calls its link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Availability {
    /// The device answers.
    Available,
    /// The device stopped answering a moment ago, and the gateway is trying to get it back before failing requests.
    Recovering,
    /// The device is gone; the gateway keeps trying to reconnect, and requests fail at once.
    Unavailable,
}

impl fmt::Display for Availability {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Available => "available",
            Self::Recovering => "recovering",
            Self::Unavailable => "unavailable",
        })
    }
}

/// The latest the gateway knows of a device: a copy, at most one poll old while available; the device holds the truth.
#[derive(Debug, Clone, PartialEq)]
pub struct DeviceState {
    /// When the readings were taken, on the cell's clock; without readings, when this state was published.
    /// It stands still while [recovering](Availability::Recovering), so it tells how old the readings are.
    pub at: SystemTime,
    /// Whether clients can use the device.
    pub availability: Availability,
    /// Whether commands that start the device are refused until a person
    /// [confirms that it is safe](super::DeviceHandle::confirm_safe), as after every start of the gateway, which cannot
    /// know what happened to the device meanwhile, and once the device's own watchdog may have switched it off.
    pub needs_confirmation: bool,
    /// One state for each of the device's capabilities while it has current readings, and none otherwise.
    pub states: Vec<CapabilityState>,
}

/// What a caller gets while the device cannot be reached.
pub(crate) fn unavailable() -> CapabilityError {
    CapabilityError::Unavailable("the gateway is not connected to the device".into())
}

/// The actor's end of the state channel: one method per availability the device is published with, each stamped with the
/// time, and one for whether it needs confirmation, which its availability never changes.
/// The supervisor and each actor it starts publish through clones of it.
///
/// Dropping a clone publishes the device as unavailable, so whichever goes last, whether the actor stopped or panicked,
/// leaves no handle reading a device that nothing runs as available.
#[derive(Clone)]
pub(super) struct StatePublisher {
    sender: watch::Sender<DeviceState>,
    clock: Clock,
}

impl StatePublisher {
    /// A channel whose device starts unavailable, and the receiver its handles read.
    pub(super) fn new(
        clock: Clock,
        needs_confirmation: bool,
    ) -> (Self, watch::Receiver<DeviceState>) {
        let (sender, receiver) = watch::channel(DeviceState {
            at: clock.timestamp(),
            availability: Availability::Unavailable,
            needs_confirmation,
            states: Vec::new(),
        });
        (Self { sender, clock }, receiver)
    }

    /// The device answered, with these readings.
    // Implements: device_actor.state
    pub(super) fn available(&self, states: Vec<CapabilityState>) {
        self.sender.send_modify(|state| {
            state.at = self.clock.timestamp();
            state.availability = Availability::Available;
            state.states = states;
        });
    }

    /// The device stopped answering a moment ago: the last readings stay, with their time.
    // Implements: device_actor.state
    pub(super) fn recovering(&self) {
        self.sender
            .send_modify(|state| state.availability = Availability::Recovering);
    }

    /// The device is not there: no readings.
    // Implements: device_actor.state
    pub(super) fn unavailable(&self) {
        self.sender.send_modify(|state| {
            state.at = self.clock.timestamp();
            state.availability = Availability::Unavailable;
            state.states = Vec::new();
        });
    }

    /// Whether a person has to confirm the device, as the actor's guard says.
    // Implements: device_actor.confirmed
    pub(super) fn needs_confirmation(&self, needs_confirmation: bool) {
        self.sender.send_if_modified(|state| {
            std::mem::replace(&mut state.needs_confirmation, needs_confirmation)
                != needs_confirmation
        });
    }
}

impl Drop for StatePublisher {
    // Implements: device_actor.stopped_unavailable, device_actor.panic
    fn drop(&mut self) {
        self.unavailable();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_id_is_ascii_letters_digits_dashes_and_underscores() {
        for id in ["rct-1", "RCT_2", "7"] {
            let parsed: DeviceId = id.parse().expect("a valid ID");
            assert_eq!(parsed.as_str(), id);
            assert_eq!(parsed.to_string(), id);
        }
        for id in ["", "rct/1", "rct 1", "rct-1\n", "rührer"] {
            assert_eq!(
                id.parse::<DeviceId>(),
                Err(InvalidDeviceId(id.to_owned())),
                "{id:?}"
            );
        }
    }
}
