//! [`DeviceHandle`], the one way to a device from outside its actor, and its capabilities, [`Offered`] over its actor.

use lab_capabilities::heating::v1::{Heating, HeatingLimits};
use lab_capabilities::stirring::v1::{Stirring, StirringLimits};
use lab_capabilities::{Capability, CapabilityError, Offered};
use lab_clock::Clock;
use lab_quantities::{RotationalSpeed, Temperature};
use tokio::sync::{mpsc, oneshot, watch};

use super::message::Message;
use super::request::{HeatingRequest, Request, Responder, StirringRequest};
use super::state::{DeviceId, DeviceState, unavailable};

/// A device, whatever its driver: what it is, what it can do, and its latest state.
///
/// Reading any of it is immediate and sends nothing to the device.
/// [`heating`](Self::heating) and [`stirring`](Self::stirring) command it and read it directly, through its actor.
/// Clones are handles to the same device.
#[derive(Debug, Clone)]
pub struct DeviceHandle {
    id: DeviceId,
    kind: &'static str,
    capabilities: Vec<Capability>,
    state: watch::Receiver<DeviceState>,
    requests: mpsc::Sender<Message>,
    /// The actor's clock, for when a confirmation was given.
    clock: Clock,
}

impl DeviceHandle {
    /// A handle to the device whose state is published on `state`; `kind` names its driver, as `ika_rct_digital`.
    ///
    /// It has no actor behind it, so commands and direct reads fail as [`Unavailable`](CapabilityError::Unavailable);
    /// [`spawn`](super::spawn) returns one that has.
    pub fn new(
        id: DeviceId,
        kind: &'static str,
        capabilities: Vec<Capability>,
        state: watch::Receiver<DeviceState>,
    ) -> Self {
        let (requests, _) = mpsc::channel(1);
        Self {
            id,
            kind,
            capabilities,
            state,
            requests,
            clock: Clock::real(),
        }
    }

    /// This handle, sending its requests on `requests` to an actor on `clock`.
    pub(super) fn with_actor(self, requests: mpsc::Sender<Message>, clock: Clock) -> Self {
        Self {
            requests,
            clock,
            ..self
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

    /// The latest state published; once the actor is stopped, unavailable.
    pub fn state(&self) -> DeviceState {
        self.state.borrow().clone()
    }

    /// A receiver that wakes when a new state is published; one that falls behind skips to the latest.
    pub fn states(&self) -> watch::Receiver<DeviceState> {
        self.state.clone()
    }

    /// The device's heating, if it has it, held to the limits its driver declares.
    pub fn heating(&self) -> Option<HeatingHandle> {
        let limits = self.limits()?;
        Some(Offered::with_limits(
            limits,
            HeatingRequests(self.requests.clone()),
        ))
    }

    /// The device's stirring, if it has it, held to the limits its driver declares.
    pub fn stirring(&self) -> Option<StirringHandle> {
        let limits = self.limits()?;
        Some(Offered::with_limits(
            limits,
            StirringRequests(self.requests.clone()),
        ))
    }

    /// Tells the device's actor that a person checked that the device is safe, so it takes commands that start it.
    /// It covers the device as it is now, so it is given once the device is available: one from before the watchdog was
    /// found to have possibly run out fails as [`Unavailable`](CapabilityError::Unavailable), and has to be given again.
    pub async fn confirm_safe(&self) -> Result<(), CapabilityError> {
        let asked = self.clock.now();
        send(&self.requests, |responder| {
            Message::ConfirmSafe(asked, responder)
        })
        .await
    }

    /// The limits of the one capability whose limits are `L`, if the device has it: each capability's limits know
    /// their own variant of [`Capability`], so no capability names another.
    fn limits<L: TryFrom<Capability>>(&self) -> Option<L> {
        self.capabilities
            .iter()
            .find_map(|&capability| L::try_from(capability).ok())
    }
}

/// A device's heating, as its clients use it: [`HeatingRequests`] held to the device's [`HeatingLimits`], so a target
/// off them never reaches the actor.
pub type HeatingHandle = Offered<HeatingLimits, HeatingRequests>;

/// A device's stirring, as its clients use it, as [`HeatingHandle`] is for heating.
pub type StirringHandle = Offered<StirringLimits, StirringRequests>;

/// A device's [`Heating`], carried out by its actor, one request at a time.
///
/// While the device is [recovering](super::Availability::Recovering) a request waits for it; once it is
/// [unavailable](super::Availability::Unavailable) a request fails at once.
/// A caller that stops waiting before its request starts withdraws it; once started, it runs whole.
///
/// It is a clone of its device's one mailbox sender, the same as the device's other capabilities hold, so requests to
/// every capability of a device queue in one order.
/// It is the same type for every device: it only sends requests, and which device carries them out, and whether it can,
/// is decided behind the mailbox by the device's driver.
#[derive(Debug, Clone)]
pub struct HeatingRequests(mpsc::Sender<Message>);

/// A device's [`Stirring`], carried out by its actor as [`HeatingRequests`] describes.
#[derive(Debug, Clone)]
pub struct StirringRequests(mpsc::Sender<Message>);

/// Sends the request `request` builds around a new [`Responder`], and returns the response the actor sends through it.
async fn ask<T>(
    requests: &mpsc::Sender<Message>,
    request: impl FnOnce(Responder<T>) -> Request,
) -> Result<T, CapabilityError> {
    send(requests, |responder| Message::Request(request(responder))).await
}

/// Sends the message `message` builds around a new [`Responder`], and returns the response.
async fn send<T>(
    messages: &mpsc::Sender<Message>,
    message: impl FnOnce(Responder<T>) -> Message,
) -> Result<T, CapabilityError> {
    let (responder, response) = oneshot::channel();
    messages
        .send(message(responder))
        .await
        .map_err(|_| unavailable())?;
    // The actor drops a request without a response only if it stopped, or panicked while carrying it out.
    response.await.unwrap_or_else(|_| {
        Err(CapabilityError::Unavailable(
            "the device's actor stopped during the request".into(),
        ))
    })
}

impl Heating for HeatingRequests {
    async fn set_target_temperature(&mut self, target: Temperature) -> Result<(), CapabilityError> {
        ask(&self.0, |responder| {
            Request::Heating(HeatingRequest::SetTarget(target, responder))
        })
        .await
    }

    async fn stop_heating(&mut self) -> Result<(), CapabilityError> {
        ask(&self.0, |responder| {
            Request::Heating(HeatingRequest::Stop(responder))
        })
        .await
    }

    async fn target_temperature(&mut self) -> Result<Temperature, CapabilityError> {
        ask(&self.0, |responder| {
            Request::Heating(HeatingRequest::Target(responder))
        })
        .await
    }

    async fn temperature(&mut self) -> Result<Temperature, CapabilityError> {
        ask(&self.0, |responder| {
            Request::Heating(HeatingRequest::Temperature(responder))
        })
        .await
    }
}

impl Stirring for StirringRequests {
    async fn set_target_speed(&mut self, target: RotationalSpeed) -> Result<(), CapabilityError> {
        ask(&self.0, |responder| {
            Request::Stirring(StirringRequest::SetTarget(target, responder))
        })
        .await
    }

    async fn stop_stirring(&mut self) -> Result<(), CapabilityError> {
        ask(&self.0, |responder| {
            Request::Stirring(StirringRequest::Stop(responder))
        })
        .await
    }

    async fn target_speed(&mut self) -> Result<RotationalSpeed, CapabilityError> {
        ask(&self.0, |responder| {
            Request::Stirring(StirringRequest::Target(responder))
        })
        .await
    }

    async fn speed(&mut self) -> Result<RotationalSpeed, CapabilityError> {
        ask(&self.0, |responder| {
            Request::Stirring(StirringRequest::Speed(responder))
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, SystemTime};

    use lab_capabilities::CapabilityState;
    use lab_capabilities::heating::v1::{HeatingLimits, HeatingState};
    use lab_quantities::{Limits, Temperature};

    use super::*;
    use crate::actor::Availability;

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
            availability: Availability::Unavailable,
            needs_confirmation: true,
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

        let available = DeviceState {
            at: SystemTime::UNIX_EPOCH + Duration::from_secs(1),
            availability: Availability::Available,
            needs_confirmation: false,
            states: vec![CapabilityState::Heating(HeatingState {
                target: celsius(80),
                temperature: celsius(22),
            })],
        };
        publisher.send_replace(available.clone());
        drop(publisher);
        assert_eq!(handle.state(), available);
        assert_eq!(clone.state(), available);
    }
}
