//! The gateway of one lab cell, configured by the environment:
//!
//! - `GATEWAY_CELL`: the path of the cell's `cell.toml`.
//! - `GATEWAY_CLOCK`: `host:port` of the simulator's control port, to run on its clock; unset, the clock is real.
//!   Only a gateway built with the `sim` feature takes it; any other refuses to start with it set.
//! - `GATEWAY_FOXGLOVE_PORT`: the port of the live view for Foxglove, on `127.0.0.1` only, since it has no TLS; 8765 is
//!   what Foxglove expects, and unset, there is no live view.
//! - `GATEWAY_MCAP_DIR`: an existing directory to record the devices' states in, one MCAP file per start of the gateway;
//!   unset, nothing is recorded.
//!
//! SIGINT and SIGTERM stop it, completing the recording; the devices are left to their watchdogs.
//!
//! A gateway built with the `cell-api` feature serves the cell API over TLS, and reads:
//!
//! - `GATEWAY_TLS_CERT` and `GATEWAY_TLS_KEY`: the paths of the server's certificate chain and private key, PEM, the
//!   key in PKCS #8 or RSA; required, since the cell API has no plaintext mode.
//! - `GATEWAY_CELL_API_ADDR` and `GATEWAY_CELL_API_PORT`: the IP address and port it listens on, `127.0.0.1` and
//!   `50051` unless set.

use std::env::{self, VarError};
use std::net::{Ipv4Addr, SocketAddr};
use std::path::PathBuf;
use std::process::ExitCode;
#[cfg(feature = "cell-api")]
use std::time::Duration;

use lab_clock::Clock;
use lab_gateway::cell::{Cell, CellId, DeviceHandle};
use lab_gateway::config::CellConfig;
use lab_gateway::telemetry::Telemetry;
use tokio::signal::unix::{SignalKind, signal};
use tokio::task::JoinSet;

/// How long calls in flight have to finish once the gateway is told to stop: less than the 10 s a container's stop
/// allows before it kills the process, so the recording is completed.
#[cfg(feature = "cell-api")]
const DRAIN: Duration = Duration::from_secs(5);

#[tokio::main]
async fn main() -> ExitCode {
    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("lab-gateway: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Runs until told to stop, which leaves the devices to their watchdogs, or until it cannot start or go on.
async fn run() -> Result<(), String> {
    let stop = stop_requested()?;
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
    let mut telemetry = telemetry(&config.id, clock).await?;

    // Dropping a task stops its device's actor, so they are kept for the process's life.
    let (devices, _tasks) = config.spawn(clock)?;
    let mut reports = JoinSet::new();
    for device in &devices {
        eprintln!("lab-gateway: device {} ({})", device.id(), device.kind());
        reports.spawn(report_availability(device.clone()));
        telemetry.follow(device);
    }
    let cell = Cell::new(config.id, devices)?;

    #[cfg(feature = "cell-api")]
    {
        use lab_gateway::servers::cell_api;
        let (stop_api, api_stops) = tokio::sync::oneshot::channel::<()>();
        let mut api = std::pin::pin!(cell_api::serve(listener, tls, cell, async {
            let _ = api_stops.await;
        }));
        tokio::select! {
            result = &mut api => {
                let cause = result.err().unwrap_or_else(|| "without an error".into());
                return Err(format!("the cell API stopped: {cause}"));
            }
            () = stop => {}
        }
        drop(stop_api);
        // Calls that outlast it are cut off, as they were when the gateway was killed.
        let _ = Clock::real().timeout(DRAIN, api).await;
    }
    // Without the cell API, nothing serves the cell yet.
    #[cfg(not(feature = "cell-api"))]
    {
        let _cell = cell;
        stop.await;
    }
    telemetry.stop().await
}

/// Completes on the first SIGINT or SIGTERM, counted from this call.
fn stop_requested() -> Result<impl Future<Output = ()>, String> {
    let listen = |kind| signal(kind).map_err(|e| format!("cannot listen for signals: {e}"));
    let (mut interrupt, mut terminate) = (
        listen(SignalKind::interrupt())?,
        listen(SignalKind::terminate())?,
    );
    Ok(async move {
        tokio::select! {
            _ = interrupt.recv() => {}
            _ = terminate.recv() => {}
        }
    })
}

/// The cell's telemetry, as the environment asks for it.
async fn telemetry(cell: &CellId, clock: Clock) -> Result<Telemetry, String> {
    let live = match variable("GATEWAY_FOXGLOVE_PORT")? {
        Some(port) => {
            let port = port
                .parse()
                .map_err(|_| format!("GATEWAY_FOXGLOVE_PORT: {port:?} is not a port"))?;
            Some(SocketAddr::from((Ipv4Addr::LOCALHOST, port)))
        }
        None => None,
    };
    let recordings = variable("GATEWAY_MCAP_DIR")?.map(PathBuf::from);
    let telemetry = Telemetry::start(cell, clock, live, recordings.as_deref()).await?;
    if let Some(port) = telemetry.live_port() {
        eprintln!("lab-gateway: live view on ws://127.0.0.1:{port}");
    }
    if let Some(path) = telemetry.recording() {
        eprintln!("lab-gateway: recording to {}", path.display());
    }
    Ok(telemetry)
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
