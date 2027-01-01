//! What a handle asks its device's actor to do: one capability operation, with the [`Responder`] its response goes
//! back through.
//!
//! A request and its response are the gateway's own, between a handle and the actor; what the device sends on the wire
//! is its reply, which a request's response may or may not carry.

use lab_capabilities::CapabilityError;
use lab_capabilities::heating::v1::Heating;
use lab_capabilities::stirring::v1::Stirring;
use lab_quantities::{RotationalSpeed, Temperature};
use tokio::sync::oneshot;

use super::state::unavailable;

/// Where the response to a request goes: the actor sends it once, and the handle that asked returns it.
///
/// It is the sending end of a `oneshot` channel, which travels to the actor inside the request; the caller keeps the
/// receiving end.
pub type Responder<T> = oneshot::Sender<Result<T, CapabilityError>>;

/// One capability operation and its [`Responder`]: never a wire command, so an operation that takes several runs whole.
#[derive(Debug)]
pub enum Request {
    /// An operation of [`Heating`].
    Heating(HeatingRequest),
    /// An operation of [`Stirring`].
    Stirring(StirringRequest),
}

/// The operations of [`Heating`].
#[derive(Debug)]
pub enum HeatingRequest {
    /// [`Heating::set_target_temperature`], a command.
    SetTarget(Temperature, Responder<()>),
    /// [`Heating::stop_heating`], a command.
    Stop(Responder<()>),
    /// [`Heating::target_temperature`], a read.
    Target(Responder<Temperature>),
    /// [`Heating::temperature`], a read.
    Temperature(Responder<Temperature>),
}

/// The operations of [`Stirring`].
#[derive(Debug)]
pub enum StirringRequest {
    /// [`Stirring::set_target_speed`], a command.
    SetTarget(RotationalSpeed, Responder<()>),
    /// [`Stirring::stop_stirring`], a command.
    Stop(Responder<()>),
    /// [`Stirring::target_speed`], a read.
    Target(Responder<RotationalSpeed>),
    /// [`Stirring::speed`], a read.
    Speed(Responder<RotationalSpeed>),
}

/// How a request ended.
#[derive(Debug)]
pub enum Handled {
    /// It was answered, and the device is still there.
    Answered,
    /// The device stopped answering during it.
    /// A read comes back unanswered, since it can be asked again; a command has been answered with
    /// [`Unavailable`](CapabilityError::Unavailable), since whether it took effect is unknown, and sending it again is
    /// for the caller to decide.
    Lost(Option<Request>),
}

impl Request {
    /// Answers with [`Unavailable`](CapabilityError::Unavailable), without reaching the device.
    pub fn refuse(self) {
        self.refuse_with(unavailable());
    }

    /// Answers with `error`, without reaching the device.
    pub(super) fn refuse_with(self, error: CapabilityError) {
        // A caller that gave up has dropped its end, and needs no response.
        match self {
            Self::Heating(
                HeatingRequest::SetTarget(_, responder) | HeatingRequest::Stop(responder),
            )
            | Self::Stirring(
                StirringRequest::SetTarget(_, responder) | StirringRequest::Stop(responder),
            ) => {
                let _ = responder.send(Err(error));
            }
            Self::Heating(
                HeatingRequest::Target(responder) | HeatingRequest::Temperature(responder),
            ) => {
                let _ = responder.send(Err(error));
            }
            Self::Stirring(
                StirringRequest::Target(responder) | StirringRequest::Speed(responder),
            ) => {
                let _ = responder.send(Err(error));
            }
        }
    }

    /// Whether it switches something on, so the actor's guard has to allow it.
    /// Every request is listed, so a new one cannot pass for harmless unnoticed.
    pub(super) fn starts_the_device(&self) -> bool {
        match self {
            Self::Heating(HeatingRequest::SetTarget(..))
            | Self::Stirring(StirringRequest::SetTarget(..)) => true,
            Self::Heating(
                HeatingRequest::Stop(_)
                | HeatingRequest::Target(_)
                | HeatingRequest::Temperature(_),
            )
            | Self::Stirring(
                StirringRequest::Stop(_) | StirringRequest::Target(_) | StirringRequest::Speed(_),
            ) => false,
        }
    }

    /// Whether the caller gave up waiting for the response.
    pub fn is_abandoned(&self) -> bool {
        match self {
            Self::Heating(
                HeatingRequest::SetTarget(_, responder) | HeatingRequest::Stop(responder),
            )
            | Self::Stirring(
                StirringRequest::SetTarget(_, responder) | StirringRequest::Stop(responder),
            ) => responder.is_closed(),
            Self::Heating(
                HeatingRequest::Target(responder) | HeatingRequest::Temperature(responder),
            ) => responder.is_closed(),
            Self::Stirring(
                StirringRequest::Target(responder) | StirringRequest::Speed(responder),
            ) => responder.is_closed(),
        }
    }
}

impl HeatingRequest {
    /// Carries the operation out on `device` and sends its response.
    pub async fn run<D: Heating + Send>(self, device: &mut D) -> Handled {
        let again = Request::Heating;
        match self {
            Self::SetTarget(target, responder) => {
                respond_to_command(device.set_target_temperature(target).await, responder)
            }
            Self::Stop(responder) => respond_to_command(device.stop_heating().await, responder),
            Self::Target(responder) => {
                respond_to_read(device.target_temperature().await, responder, |responder| {
                    again(Self::Target(responder))
                })
            }
            Self::Temperature(responder) => {
                respond_to_read(device.temperature().await, responder, |responder| {
                    again(Self::Temperature(responder))
                })
            }
        }
    }
}

impl StirringRequest {
    /// Carries the operation out on `device` and sends its response.
    pub async fn run<D: Stirring + Send>(self, device: &mut D) -> Handled {
        let again = Request::Stirring;
        match self {
            Self::SetTarget(target, responder) => {
                respond_to_command(device.set_target_speed(target).await, responder)
            }
            Self::Stop(responder) => respond_to_command(device.stop_stirring().await, responder),
            Self::Target(responder) => {
                respond_to_read(device.target_speed().await, responder, |responder| {
                    again(Self::Target(responder))
                })
            }
            Self::Speed(responder) => {
                respond_to_read(device.speed().await, responder, |responder| {
                    again(Self::Speed(responder))
                })
            }
        }
    }
}

// Implements: device_actor.command_not_resent
fn respond_to_command(result: Result<(), CapabilityError>, responder: Responder<()>) -> Handled {
    let lost = matches!(result, Err(CapabilityError::Unavailable(_)));
    let _ = responder.send(result);
    if lost {
        Handled::Lost(None)
    } else {
        Handled::Answered
    }
}

fn respond_to_read<T>(
    result: Result<T, CapabilityError>,
    responder: Responder<T>,
    again: impl FnOnce(Responder<T>) -> Request,
) -> Handled {
    if matches!(result, Err(CapabilityError::Unavailable(_))) {
        return Handled::Lost(Some(again(responder)));
    }
    let _ = responder.send(result);
    Handled::Answered
}
