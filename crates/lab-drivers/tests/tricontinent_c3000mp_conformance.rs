//! The capability conformance suites against `C3000mpDriver` on the simulated C3000MP, on one virtual clock shared by
//! the simulator and the driver.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use common::LabsimHarness;
use common::tricontinent_c3000mp::{CONFIG, driver, ready, start};
use lab_capabilities::{Offered, conformance};
use lab_drivers::tricontinent::c3000mp::{C3000mpDeviceClient, C3000mpDriver};
use labsim::tricontinent::c3000mp::Physics;

/// The driver of an initialised pump, and the harness over the simulator; the pump has no watchdog to trip.
async fn setup() -> (C3000mpDriver, LabsimHarness<C3000mpDeviceClient>) {
    let run = start(Physics::default()).await;
    let device = ready(&run).await;
    let tripped = ("watchdog", "none");
    (device, LabsimHarness { run, tripped })
}

#[tokio::test]
async fn volume_control_conforms() {
    let (device, mut harness) = setup().await;
    let limits = CONFIG
        .syringe
        .limits()
        .expect("the syringe's limits are valid");
    conformance::v1::volume_control(&mut Offered::with_limits(limits, device), &mut harness).await;
}

#[tokio::test]
async fn valve_positioning_conforms() {
    let (device, mut harness) = setup().await;
    conformance::v1::valve_positioning(&mut Offered::new(device), &mut harness).await;
}

/// Verifies: tricontinent_c3000mp.initialising
#[tokio::test]
async fn initialising_conforms() {
    let run = start(Physics::default()).await;
    let mut device = driver(&run).await;
    let tripped = ("watchdog", "none");
    conformance::v1::initialising(&mut device, &mut LabsimHarness { run, tripped }).await;
}
