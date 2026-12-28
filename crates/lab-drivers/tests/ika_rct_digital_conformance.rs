//! The capability conformance suites against `RctDigitalDriver` on the simulated RCT digital, on one virtual clock shared by
//! the simulator and the driver.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use common::LabsimHarness;
use common::ika_rct_digital::start;
use lab_capabilities::{Offered, conformance};
use lab_drivers::ika::rct_digital::{RctDigitalDeviceClient, RctDigitalDriver, TemperatureSensor};

/// The driver connected to a simulated RCT digital, and the harness over the simulator, which reads the watchdog's
/// trip as Er02.
async fn setup() -> (RctDigitalDriver, LabsimHarness<RctDigitalDeviceClient>) {
    let run = start().await;
    let device = RctDigitalDriver::new(run.connect().await, TemperatureSensor::Medium);
    let harness = LabsimHarness {
        run,
        tripped: ("er02", "on"),
    };
    (device, harness)
}

#[tokio::test]
async fn heating_conforms() {
    let (device, mut harness) = setup().await;
    conformance::v1::heating(&mut Offered::new(device), &mut harness).await;
}

#[tokio::test]
async fn stirring_conforms() {
    let (device, mut harness) = setup().await;
    conformance::v1::stirring(&mut Offered::new(device), &mut harness).await;
}

#[tokio::test]
async fn heating_state_conforms() {
    let (device, mut harness) = setup().await;
    conformance::v1::heating_state(&mut Offered::new(device), &mut harness).await;
}

#[tokio::test]
async fn stirring_state_conforms() {
    let (device, mut harness) = setup().await;
    conformance::v1::stirring_state(&mut Offered::new(device), &mut harness).await;
}

/// Verifies: ika_rct_digital.watchdog_trips
#[tokio::test]
async fn watchdog_conforms() {
    let (device, mut harness) = setup().await;
    conformance::watchdog(&mut Offered::new(device), &mut harness).await;
}
