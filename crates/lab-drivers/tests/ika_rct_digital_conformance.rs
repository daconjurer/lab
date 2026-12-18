//! The capability conformance suites against `RctDigital` on the simulated RCT digital, on one virtual clock shared by
//! the simulator and the driver.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use std::time::Duration;

use common::Run;
use lab_capabilities::conformance::{self, Harness};
use lab_drivers::ika::rct_digital::{RctDigital, TemperatureSensor};
use labsim::{FaultKind, Span};

/// The suites' harness, over the simulator's in-process control: a dropped connection, silence on the run's clock,
/// and Er02 read from the simulated device's state.
struct LabsimHarness(Run);

impl Harness for LabsimHarness {
    async fn break_connection(&mut self) {
        self.0.fault(FaultKind::Drop, Span::Once);
    }

    async fn stay_silent(&mut self, duration: Duration) {
        self.0.clock.sleep(duration).await;
    }

    async fn watchdog_tripped(&mut self) -> bool {
        self.0.state("er02") == "on"
    }
}

/// The driver connected to a simulated RCT digital, and the harness over the simulator.
async fn start() -> (RctDigital, LabsimHarness) {
    let run = Run::start().await;
    let device = RctDigital::new(run.connect().await, TemperatureSensor::Medium);
    (device, LabsimHarness(run))
}

#[tokio::test]
async fn heating_conforms() {
    let (mut device, mut harness) = start().await;
    conformance::heating(&mut device, &mut harness).await;
}

#[tokio::test]
async fn stirring_conforms() {
    let (mut device, mut harness) = start().await;
    conformance::stirring(&mut device, &mut harness).await;
}

#[tokio::test]
async fn watchdog_conforms() {
    let (mut device, mut harness) = start().await;
    conformance::watchdog(&mut device, &mut harness).await;
}
