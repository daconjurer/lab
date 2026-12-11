use std::convert::Infallible;
use std::path::PathBuf;
use std::process::ExitCode;

use clap::Parser;
use lab_clock::Clock;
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
    let Err(error) = run().await;
    eprintln!("labsim: {error}");
    ExitCode::FAILURE
}

/// Runs until killed; returns only on a startup error, which the `Infallible` success type spells out.
async fn run() -> Result<Infallible, String> {
    let args = Args::parse();
    let path = args.config.display();
    let text = std::fs::read_to_string(&args.config).map_err(|e| format!("{path}: {e}"))?;
    let config = Config::from_toml(&text).map_err(|e| format!("{path}: {e}"))?;
    let clock = Clock::new(config.speed).map_err(|e| format!("{path}: {e}"))?;
    let sim = Simulator::start(config.control_port, clock, config.build_devices())
        .await
        .map_err(|e| e.to_string())?;
    eprintln!(
        "labsim: control port on {}, speed {}",
        sim.control_addr(),
        config.speed
    );
    for device in &config.devices {
        let addr = sim
            .device_addr(&device.id)
            .ok_or_else(|| format!("device {} did not start", device.id))?;
        eprintln!("labsim: device {} ({}) on {addr}", device.id, device.kind);
    }
    std::future::pending().await
}
