//! What travels in a device's mailbox, from its handles to its actor.

use super::request::{Request, Responder};
use super::state::unavailable;

/// What the handles send their device's actor.
#[derive(Debug)]
pub(super) enum Message {
    /// An operation for the driver to carry out.
    Request(Request),
    /// A person checked that the device is safe to start: the actor's own to answer, so no driver sees it.
    ConfirmSafe(Responder<()>),
}

impl Message {
    /// Answers with [`Unavailable`](lab_capabilities::CapabilityError::Unavailable), without reaching the device.
    pub(super) fn refuse(self) {
        match self {
            Self::Request(request) => request.refuse(),
            Self::ConfirmSafe(responder) => {
                let _ = responder.send(Err(unavailable()));
            }
        }
    }
}
