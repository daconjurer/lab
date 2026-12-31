//! The gateway of one lab cell, configured by the environment:
//!
//! - `GATEWAY_CELL`: the path of the cell's `cell.toml`.
//! - `GATEWAY_CLOCK`: `host:port` of the simulator's control port, to run on its clock; unset, the clock is real.
//!   Only a gateway built with the `sim` feature takes it; any other refuses to start with it set.
//!
//! A gateway built with the `cell-api` feature serves the cell API over TLS, and reads:
//!
//! - `GATEWAY_TLS_CERT` and `GATEWAY_TLS_KEY`: the paths of the server's certificate chain and private key, PEM, the
//!   key in PKCS #8 or RSA; required, since the cell API has no plaintext mode.
//! - `GATEWAY_CELL_API_ADDR` and `GATEWAY_CELL_API_PORT`: the IP address and port it listens on, `127.0.0.1` and
//!   `50051` unless set.

use std::convert::Infallible;
use std::env::{self, VarError};
use std::process::ExitCode;

use lab_clock::Clock;
use lab_gateway::actor::DeviceHandle;
use lab_gateway::cell::Cell;
use lab_gateway::config::CellConfig;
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
    let config = CellConfig::from_toml(&text).map_err(|e| format!("{path}: {e}"))?;
    let clock = match variable("GATEWAY_CLOCK")? {
        Some(addr) => simulator_clock(&addr)
            .await
            .map_err(|e| format!("GATEWAY_CLOCK {addr}: {e}"))?,
        None => Clock::real(),
    };
    eprintln!("lab-gateway: cell {}, speed {}", config.id, clock.speed());
    // Before any device starts, so a bad setting stops the gateway before it touches one.
    #[cfg(feature = "cell-api")]
    let (listener, tls) = cell_api_settings().await?;

    // Dropping a task stops its device's actor, so they are kept for the process's life.
    let (devices, _tasks) = config.spawn(clock)?;
    let mut reports = JoinSet::new();
    for device in &devices {
        eprintln!("lab-gateway: device {} ({})", device.id(), device.kind());
        reports.spawn(report_availability(device.clone()));
    }
    let cell = Cell::new(&config.id, devices)?;

    #[cfg(feature = "cell-api")]
    {
        use lab_gateway::servers::cell_api;
        let never = std::future::pending();
        cell_api::serve(listener, tls, cell, never)
            .await
            .map_err(|e| format!("the cell API stopped: {e}"))?;
    }
    // Without the cell API, nothing serves the cell yet.
    #[cfg(not(feature = "cell-api"))]
    let _cell = cell;
    std::future::pending().await
}

/// The cell API's listener, bound, and its certificate and key, read from the environment.
#[cfg(feature = "cell-api")]
async fn cell_api_settings()
-> Result<(tokio::net::TcpListener, lab_gateway::servers::cell_api::Tls), String> {
    use lab_gateway::servers::cell_api::{Tls, listen_address};

    let read = |name: &str| -> Result<Vec<u8>, String> {
        let path = variable(name)?.ok_or_else(|| {
            format!("{name} must be the path of a PEM file: the cell API runs only over TLS")
        })?;
        std::fs::read(&path).map_err(|e| format!("{name} {path}: {e}"))
    };
    let tls = Tls::from_pem(read("GATEWAY_TLS_CERT")?, read("GATEWAY_TLS_KEY")?)
        .map_err(|e| format!("GATEWAY_TLS_CERT and GATEWAY_TLS_KEY: {e}"))?;
    let address = listen_address(
        variable("GATEWAY_CELL_API_ADDR")?.as_deref(),
        variable("GATEWAY_CELL_API_PORT")?.as_deref(),
    )?;
    let listener = tokio::net::TcpListener::bind(address)
        .await
        .map_err(|e| format!("the cell API cannot listen on {address}: {e}"))?;
    let bound = listener
        .local_addr()
        .map_err(|e| format!("the cell API's address: {e}"))?;
    eprintln!("lab-gateway: cell API on {bound}");
    Ok((listener, tls))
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

/// Prints each change of the device's availability, and of whether it needs a person's confirmation.
async fn report_availability(device: DeviceHandle) {
    let mut states = device.states();
    let mut availability = states.borrow_and_update().availability;
    let mut needs_confirmation = false;
    while let Ok(state) = states
        .wait_for(|state| {
            state.availability != availability || state.needs_confirmation != needs_confirmation
        })
        .await
    {
        if state.needs_confirmation != needs_confirmation {
            needs_confirmation = state.needs_confirmation;
            let change = if needs_confirmation {
                "needs confirmation: it is not started until a person confirms it is safe"
            } else {
                "can be started: a person confirmed it is safe"
            };
            eprintln!("lab-gateway: device {} {change}", device.id());
        }
        if state.availability != availability {
            availability = state.availability;
            eprintln!("lab-gateway: device {} is {availability}", device.id());
        }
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
