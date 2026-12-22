//! What a handle asks its device's actor to do: one capability operation, with the channel its answer goes back on.

use lab_capabilities::{CapabilityError, Heating, Stirring};
use lab_quantities::{RotationalSpeed, Temperature};
use tokio::sync::oneshot;

/// Where the answer to a request goes.
pub type Reply<T> = oneshot::Sender<Result<T, CapabilityError>>;

/// One capability operation and where to answer it: never a wire command, so an operation that takes several runs whole.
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
    SetTarget(Temperature, Reply<()>),
    /// [`Heating::stop_heating`], a command.
    Stop(Reply<()>),
    /// [`Heating::target_temperature`], a read.
    Target(Reply<Temperature>),
    /// [`Heating::temperature`], a read.
    Temperature(Reply<Temperature>),
}

/// The operations of [`Stirring`].
#[derive(Debug)]
pub enum StirringRequest {
    /// [`Stirring::set_target_speed`], a command.
    SetTarget(RotationalSpeed, Reply<()>),
    /// [`Stirring::stop_stirring`], a command.
    Stop(Reply<()>),
    /// [`Stirring::target_speed`], a read.
    Target(Reply<RotationalSpeed>),
    /// [`Stirring::speed`], a read.
    Speed(Reply<RotationalSpeed>),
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
        // A caller that gave up has dropped its end, and needs no answer.
        match self {
            Self::Heating(HeatingRequest::SetTarget(_, reply) | HeatingRequest::Stop(reply))
            | Self::Stirring(StirringRequest::SetTarget(_, reply) | StirringRequest::Stop(reply)) =>
            {
                let _ = reply.send(Err(unavailable()));
            }
            Self::Heating(HeatingRequest::Target(reply) | HeatingRequest::Temperature(reply)) => {
                let _ = reply.send(Err(unavailable()));
            }
            Self::Stirring(StirringRequest::Target(reply) | StirringRequest::Speed(reply)) => {
                let _ = reply.send(Err(unavailable()));
            }
        }
    }

    /// Whether the caller gave up waiting for the answer.
    pub fn is_abandoned(&self) -> bool {
        match self {
            Self::Heating(HeatingRequest::SetTarget(_, reply) | HeatingRequest::Stop(reply))
            | Self::Stirring(StirringRequest::SetTarget(_, reply) | StirringRequest::Stop(reply)) => {
                reply.is_closed()
            }
            Self::Heating(HeatingRequest::Target(reply) | HeatingRequest::Temperature(reply)) => {
                reply.is_closed()
            }
            Self::Stirring(StirringRequest::Target(reply) | StirringRequest::Speed(reply)) => {
                reply.is_closed()
            }
        }
    }
}

impl HeatingRequest {
    /// Carries the operation out on `device` and answers it.
    pub async fn run<D: Heating + Send>(self, device: &mut D) -> Handled {
        let again = Request::Heating;
        match self {
            Self::SetTarget(target, reply) => {
                answer_command(device.set_target_temperature(target).await, reply)
            }
            Self::Stop(reply) => answer_command(device.stop_heating().await, reply),
            Self::Target(reply) => answer_read(device.target_temperature().await, reply, |reply| {
                again(Self::Target(reply))
            }),
            Self::Temperature(reply) => answer_read(device.temperature().await, reply, |reply| {
                again(Self::Temperature(reply))
            }),
        }
    }
}

impl StirringRequest {
    /// Carries the operation out on `device` and answers it.
    pub async fn run<D: Stirring + Send>(self, device: &mut D) -> Handled {
        let again = Request::Stirring;
        match self {
            Self::SetTarget(target, reply) => {
                answer_command(device.set_target_speed(target).await, reply)
            }
            Self::Stop(reply) => answer_command(device.stop_stirring().await, reply),
            Self::Target(reply) => answer_read(device.target_speed().await, reply, |reply| {
                again(Self::Target(reply))
            }),
            Self::Speed(reply) => answer_read(device.speed().await, reply, |reply| {
                again(Self::Speed(reply))
            }),
        }
    }
}

/// What a caller gets when its request cannot reach the device.
pub(super) fn unavailable() -> CapabilityError {
    CapabilityError::Unavailable("the gateway is not connected to the device".into())
}

// Implements: device_actor.command_not_resent
fn answer_command(result: Result<(), CapabilityError>, reply: Reply<()>) -> Handled {
    let lost = matches!(result, Err(CapabilityError::Unavailable(_)));
    let _ = reply.send(result);
    if lost {
        Handled::Lost(None)
    } else {
        Handled::Answered
    }
}

fn answer_read<T>(
    result: Result<T, CapabilityError>,
    reply: Reply<T>,
    again: impl FnOnce(Reply<T>) -> Request,
) -> Handled {
    if matches!(result, Err(CapabilityError::Unavailable(_))) {
        return Handled::Lost(Some(again(reply)));
    }
    let _ = reply.send(result);
    Handled::Answered
}
