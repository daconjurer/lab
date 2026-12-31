//! What travels in a device's mailbox, from its handles to its actor.

use super::request::Request;

/// What the handles send their device's actor.
#[derive(Debug)]
pub(super) enum Message {
    /// An operation for the driver to carry out.
    Request(Request),
}

impl Message {
    /// Answers with [`Unavailable`](lab_capabilities::CapabilityError::Unavailable), without reaching the device.
    pub(super) fn refuse(self) {
        match self {
            Self::Request(request) => request.refuse(),
        }
    }
}
