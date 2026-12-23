//! The gateway of one lab cell, configured by the environment:
//!
//! - `GATEWAY_CELL`: the path of the cell's `cell.toml`.
//! - `GATEWAY_CLOCK`: `host:port` of the simulator's control port, to run on its clock; unset, the clock is real.
//!   Only a gateway built with the `sim` feature takes it; any other refuses to start with it set.

use std::convert::Infallible;
use std::env::{self, VarError};
use std::process::ExitCode;

use lab_clock::Clock;
use lab_gateway::cell::DeviceHandle;
use lab_gateway::config::Cell;
use tokio::task::JoinSet;

#[tokio::main]
async fn main() -> ExitCode {
    let Err(error) = run().await;
    eprintln!("lab-gateway: {error}");
    ExitCode::FAILURE
}

/// Runs until killed, which leaves the devices to their watchdogs; returns only on a startup error, which the
/// `Infallible` success type spells out.
async fn run() -> Result<Infallible, String> {
    let path = variable("GATEWAY_CELL")?.ok_or("GATEWAY_CELL must be the path of a cell.toml")?;
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let cell = Cell::from_toml(&text).map_err(|e| format!("{path}: {e}"))?;
    let clock = match variable("GATEWAY_CLOCK")? {
        Some(addr) => simulator_clock(&addr)
            .await
            .map_err(|e| format!("GATEWAY_CLOCK {addr}: {e}"))?,
        None => Clock::real(),
    };
    eprintln!("lab-gateway: cell {}, speed {}", cell.id, clock.speed());

    let mut reports = JoinSet::new();
    // Dropping a task stops its device's actor, so they are kept for the process's life.
    let mut tasks = Vec::new();
    for device in cell.devices {
        let (handle, task) = device.spawn(clock)?;
        eprintln!("lab-gateway: device {} ({})", handle.id(), handle.kind());
        reports.spawn(report_availability(handle));
        tasks.push(task);
    }
    std::future::pending().await
}

/// A clock in step with the simulator whose control port is at `addr`.
#[cfg(feature = "sim")]
async fn simulator_clock(addr: &str) -> Result<Clock, String> {
    lab_gateway::clock::anchored_to(addr).await
}

/// Refuses a simulator's clock, which only a gateway built with the `sim` feature runs on.
#[cfg(not(feature = "sim"))]
async fn simulator_clock(_addr: &str) -> Result<Clock, String> {
    Err("this gateway was built without the sim feature, so it runs only on the real clock".into())
}

/// Prints each change of the device's availability.
async fn report_availability(device: DeviceHandle) {
    let mut states = device.states();
    let mut availability = states.borrow_and_update().availability;
    while let Ok(state) = states
        .wait_for(|state| state.availability != availability)
        .await
    {
        availability = state.availability;
        eprintln!("lab-gateway: device {} is {availability}", device.id());
    }
}

/// An environment variable, `None` if it is not set.
fn variable(name: &str) -> Result<Option<String>, String> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(VarError::NotPresent) => Ok(None),
        Err(e @ VarError::NotUnicode(_)) => Err(format!("{name}: {e}")),
    }
}
