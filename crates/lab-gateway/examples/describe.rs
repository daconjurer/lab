//! A cell described from its `cell.toml`, as the cell API describes it, printed as a table.
//!
//! ```text
//! cargo run -p lab-gateway --example describe [-- path/to/cell.toml]
//! ```
//!
//! It reads the demo cell, `cells/demo/cell.toml`, unless given another, starts each device's actor on the real clock,
//! gives each device a moment to answer, then prints what `describe` returns.
//! Start the simulator first to see the device available:
//!
//! ```text
//! cargo run -p labsim -- --config crates/labsim/examples/labsim.toml
//! ```
//!
//! Without it, the device is still described in full, as unavailable: what it can do comes from its driver, not from
//! the device.

use std::collections::BTreeMap;
use std::time::Duration;

use lab_capabilities::{Capability, HEATING_VERSION, STIRRING_VERSION};
use lab_clock::Clock;
use lab_gateway::cell::Availability;
use lab_gateway::cell::description::{CellDescription, describe};
use lab_gateway::config::Cell;

/// How long each device has to answer before it is described as it is.
const ANSWER: Duration = Duration::from_secs(2);

#[tokio::main]
async fn main() -> Result<(), String> {
    let path = std::env::args().nth(1).unwrap_or_else(|| {
        concat!(env!("CARGO_MANIFEST_DIR"), "/../../cells/demo/cell.toml").into()
    });
    let text = std::fs::read_to_string(&path).map_err(|e| format!("{path}: {e}"))?;
    let cell = Cell::from_toml(&text).map_err(|e| format!("{path}: {e}"))?;

    let clock = Clock::real();
    let mut devices = BTreeMap::new();
    // Dropping a task stops its device's actor, so they are kept until the description is printed.
    let mut tasks = Vec::new();
    for device in cell.devices {
        let (handle, task) = device.spawn(clock)?;
        devices.insert(handle.id().clone(), handle);
        tasks.push(task);
    }
    for device in devices.values() {
        let mut states = device.states();
        let answered = states.wait_for(|state| state.availability == Availability::Available);
        // A device that does not answer in time is described as it is: unavailable.
        let _ = clock.timeout(ANSWER, answered).await;
    }

    print(&describe(&cell.id, &devices));
    Ok(())
}

fn print(cell: &CellDescription) {
    println!("cell {}", cell.id);
    for device in &cell.devices {
        println!("  {}  {}  {}", device.id, device.kind, device.availability);
        for capability in &device.capabilities {
            let (name, limits, version) = match capability {
                Capability::Heating(limits) => {
                    ("heating", limits.target.to_string(), HEATING_VERSION)
                }
                Capability::Stirring(limits) => {
                    ("stirring", limits.target.to_string(), STIRRING_VERSION)
                }
            };
            println!("    {name:<9} {limits}, version {version}");
        }
    }
}
