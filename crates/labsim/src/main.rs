use std::process::ExitCode;

use labsim::Simulator;
use labsim::config::Config;

#[tokio::main]
async fn main() -> ExitCode {
    let error = run().await.unwrap_err();
    eprintln!("labsim: {error}");
    ExitCode::FAILURE
}

/// Runs until killed; returns only on a startup error.
async fn run() -> Result<(), String> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [flag, path] = args.as_slice() else {
        return Err("usage: labsim --config <labsim.toml>".into());
    };
    if flag != "--config" {
        return Err("usage: labsim --config <labsim.toml>".into());
    }
    let text = std::fs::read_to_string(path).map_err(|e| format!("{path}: {e}"))?;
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
