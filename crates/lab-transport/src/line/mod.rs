//! Line-based ASCII: one command line, then at most one reply line.
//!
//! [`LineCodec`] frames lines from either end of the wire, the driver's and the simulator's, and [`LineTransport`] is
//! the client: one long-lived TCP connection to one device, with a timeout, pacing and typed errors.
//! Both work in the device's [`LineFormat`](lab_transport_specs::line::LineFormat), which `lab-transport-specs` defines.
//!
//! What it promises under faults is recorded in `requirements/transports/line.md`.

mod codec;
mod transport;

pub use codec::{LineCodec, LineError};
pub use transport::LineTransport;
