//! Line-based ASCII: one command line, then at most one reply line.
//!
//! A device's line protocol is data, a `lab_transport_specs::line::LineFormat`; [`LineCodec`] frames lines in that format from either end of the
//! wire, the driver's and the simulator's, and [`LineTransport`] is the client: one long-lived TCP connection to one
//! device, with a timeout, pacing and typed errors.

mod codec;
mod transport;

pub use codec::{LineCodec, LineError};
pub use transport::LineTransport;
