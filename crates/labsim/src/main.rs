use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use labsim::Simulator;
use labsim::config::Config;

/// A lab simulator: hosts simulated devices on their real protocols, with virtual time and fault injection.
#[derive(Parser)]
#[command(version, about)]
struct Args {
    /// The labsim.toml to run (see crates/labsim/examples/labsim.toml).
    #[arg(long, value_name = "FILE")]
    config: PathBuf,
}

#[tokio::main]
async fn main() -> ExitCode {
    let error = run().await.unwrap_err();
    eprintln!("labsim: {error}");
    ExitCode::FAILURE
}

/// Runs until killed; returns only on a startup error.
async fn run() -> Result<(), String> {
    let args = Args::parse();
    let path = args.config.display();
    let text = std::fs::read_to_string(&args.config).map_err(|e| format!("{path}: {e}"))?;
    let config = Config::from_toml(&text).map_err(|e| format!("{path}: {e}"))?;
    let devices = config.build_devices().map_err(|e| format!("{path}: {e}"))?;
    let sim = Simulator::start(config.control_port, config.speed, devices)
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "labsim: control port on {}, speed {}",
        sim.control_addr(),
        config.speed
    );
    for device in &config.devices {
        let addr = sim.device_addr(&device.id).expect("started above");
        eprintln!("labsim: device {} ({}) on {addr}", device.id, device.kind);
    }
    std::future::pending().await
}
