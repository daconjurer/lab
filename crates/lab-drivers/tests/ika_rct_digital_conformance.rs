//! The capability conformance suites against `RctDigital` on the simulated RCT digital, on one virtual clock shared by
//! the simulator and the driver.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::time::Duration;

use lab_capabilities::conformance::{self, Harness};
use lab_clock::Clock;
use lab_drivers::ika::rct_digital::{RctDigital, RctDigitalClient, TemperatureSensor};
use labsim::ika::rct_digital::RctDigitalSim;
use labsim::{Device, Fault, FaultKind, SimControl, Simulator, Span};

/// The run's speed: the watchdog suite's 35 s of silence take under 2 s.
const SPEED: f64 = 20.0;
/// The client's timeout on the run's clock: 100 ms of real time at [`SPEED`].
const TIMEOUT: Duration = Duration::from_secs(2);
/// The device's name in the simulator.
const ID: &str = "rct-1";

/// The suites' harness, over the simulator's in-process control: a dropped connection, silence on the run's clock,
/// and Er02 read from the simulated device's state.
struct LabsimHarness {
    control: SimControl,
    clock: Clock,
}

impl Harness for LabsimHarness {
    async fn break_connection(&mut self) {
        let fault = Fault {
            kind: FaultKind::Drop,
            span: Span::Once,
        };
        self.control
            .inject_fault(ID, fault)
            .expect("the device is hosted");
    }

    async fn stay_silent(&mut self, duration: Duration) {
        self.clock.sleep(duration).await;
    }

    async fn watchdog_tripped(&mut self) -> bool {
        let state = self.control.state(ID).expect("the device shows its state");
        state.contains(&("er02", "on".to_owned()))
    }
}

/// A simulator hosting one RCT digital, and the driver connected to it; the simulator stops when dropped.
async fn start() -> (Simulator, RctDigital, LabsimHarness) {
    let clock = Clock::new(SPEED).expect("the test speed is valid");
    let device = Device::new(ID, 0, RctDigitalSim::default());
    let sim = Simulator::start(0, clock, vec![device])
        .await
        .expect("the simulator starts on free ports");
    let addr = sim.device_addr(ID).expect("the device is hosted");
    let client = RctDigitalClient::connect(addr, TIMEOUT, clock)
        .await
        .expect("the simulated device accepts a connection");
    let harness = LabsimHarness {
        control: sim.control().clone(),
        clock,
    };
    (
        sim,
        RctDigital::new(client, TemperatureSensor::Medium),
        harness,
    )
}

#[tokio::test]
async fn heating_conforms() {
    let (_sim, mut device, mut harness) = start().await;
    conformance::heating(&mut device, &mut harness).await;
}

#[tokio::test]
async fn stirring_conforms() {
    let (_sim, mut device, mut harness) = start().await;
    conformance::stirring(&mut device, &mut harness).await;
}

#[tokio::test]
async fn watchdog_conforms() {
    let (_sim, mut device, mut harness) = start().await;
    conformance::watchdog(&mut device, &mut harness).await;
}
