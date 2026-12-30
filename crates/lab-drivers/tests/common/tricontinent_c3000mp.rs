//! The simulated C3000MP's setup: its client and its id.

use std::net::SocketAddr;
use std::time::Duration;

use lab_clock::Clock;
use lab_device_specs::dt::Address;
use lab_device_specs::tricontinent::c3000mp::format;
use lab_drivers::tricontinent::c3000mp::{C3000mpDeviceClient, C3000mpError};
use labsim::tricontinent::c3000mp::{C3000mpSim, Physics};

use super::{Run, SimClient, TIMING};

impl SimClient for C3000mpDeviceClient {
    type Model = C3000mpSim;
    type Error = C3000mpError;

    async fn connect(
        addr: SocketAddr,
        timeout: Duration,
        clock: Clock,
    ) -> Result<Self, Self::Error> {
        Self::connect(addr, Address::FIRST, timeout, clock).await
    }
}

/// The device's name in the simulator.
pub const ID: &str = "pump-1";

/// A simulated C3000MP with `physics`, at [`TIMING`].
pub async fn start(physics: Physics) -> Run<C3000mpDeviceClient> {
    Run::start(C3000mpSim::new(format(Address::FIRST), physics), ID, TIMING).await
}
