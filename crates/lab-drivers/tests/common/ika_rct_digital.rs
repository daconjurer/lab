//! The simulated RCT digital's setup: its client and its id.

use std::net::SocketAddr;
use std::time::Duration;

use lab_clock::Clock;
use lab_drivers::ika::rct_digital::{RctDigitalDeviceClient, RctDigitalError};
use labsim::ika::rct_digital::RctDigitalSim;

use super::{Run, SimClient, TIMING};

impl SimClient for RctDigitalDeviceClient {
    type Model = RctDigitalSim;
    type Error = RctDigitalError;

    async fn connect(
        addr: SocketAddr,
        timeout: Duration,
        clock: Clock,
    ) -> Result<Self, Self::Error> {
        Self::connect(addr, timeout, clock).await
    }
}

/// The device's name in the simulator.
pub const ID: &str = "rct-1";

/// A simulated RCT digital at [`TIMING`].
pub async fn start() -> Run<RctDigitalDeviceClient> {
    Run::start(RctDigitalSim::default(), ID, TIMING).await
}
