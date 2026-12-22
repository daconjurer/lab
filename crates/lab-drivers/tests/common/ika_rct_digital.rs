//! The simulated RCT digital's setup: its client, its id and the pace its tests run at.

use std::net::SocketAddr;
use std::time::Duration;

use lab_clock::Clock;
use lab_drivers::ika::rct_digital::{RctDigitalDeviceClient, RctDigitalError};
use labsim::ika::rct_digital::RctDigitalSim;

use super::{Run, SimClient, Timing};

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

/// The fastest pace the tests' bounds hold at, so the watchdog suite's 35 s of silence take under 2 s.
/// A timeout fired 31 to 55 ms late on the run's clock over 30 runs on a laptop, a few ms of real latency; the
/// scheduling allowance is about ten times that.
pub const TIMING: Timing = Timing {
    speed: 20.0,
    timeout: Duration::from_millis(100),
    scheduling: Duration::from_millis(25),
    eventually: Duration::from_secs(5),
};

/// A simulated RCT digital at [`TIMING`].
pub async fn start() -> Run<RctDigitalDeviceClient> {
    Run::start(RctDigitalSim::default(), ID, TIMING).await
}
