//! The simulated C3000MP's setup: its client, its configuration and its id.

use std::net::SocketAddr;
use std::time::Duration;

use lab_capabilities::initialising::v1::{Initialising, InitialisingState};
use lab_capabilities::{CapabilityError, StateOf, Stateful};
use lab_clock::Clock;
use lab_device_specs::dt::Address;
use lab_device_specs::tricontinent::c3000mp::format;
use lab_drivers::tricontinent::c3000mp::{
    C3000mpConfig, C3000mpDeviceClient, C3000mpDriver, C3000mpError, Syringe,
};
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

/// A 5 mL syringe, fed from port 1, with the waste on port 6.
pub const CONFIG: C3000mpConfig = C3000mpConfig {
    syringe: Syringe::Ml5,
    input: 1,
    waste: 6,
};

/// A simulated C3000MP with `physics`, at [`TIMING`].
pub async fn start(physics: Physics) -> Run<C3000mpDeviceClient> {
    Run::start(C3000mpSim::new(format(Address::FIRST), physics), ID, TIMING).await
}

/// The driver on a new connection to the pump.
pub async fn driver(run: &Run<C3000mpDeviceClient>) -> C3000mpDriver {
    C3000mpDriver::new(run.connect().await, CONFIG)
        .await
        .expect("the simulated pump is set up as configured")
}

/// Reads the state `S` of the pump.
pub async fn read<S>(pump: &mut C3000mpDriver) -> Result<S, CapabilityError>
where
    S: StateOf<C3000mpDriver>,
    C3000mpDriver: Stateful<S>,
{
    Stateful::<S>::read_state(pump).await
}

/// The driver of a pump initialised and at rest: empty, with the valve at the waste.
pub async fn ready(run: &Run<C3000mpDeviceClient>) -> C3000mpDriver {
    let mut pump = driver(run).await;
    initialise(&mut pump).await;
    pump
}

/// Initialises the pump, and waits for it to end.
pub async fn initialise(pump: &mut C3000mpDriver) {
    pump.initialise().await.expect("initialising starts");
    loop {
        let state: InitialisingState = read(pump).await.expect("the state reads");
        if !state.busy {
            assert!(state.initialised, "initialising ended without success");
            return;
        }
    }
}
