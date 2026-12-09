//! `labsim.toml`: the control port, the speed factor and the devices to host.
//!
//! [`Config`] is the format's definition: every field is documented on the structs below, and unknown fields are rejected.
//! A commented sample lives in `crates/labsim/examples/labsim.toml`.
//!
//! ```toml
//! control_port = 4100
//! speed = 20          # optional, default 1, at most 20
//!
//! [[device]]
//! id = "rct-1"
//! kind = "echo"
//! port = 5001
//! ```

use serde::Deserialize;

use crate::{Device, SimDevice};

/// A whole `labsim.toml`: one simulator process and the devices it hosts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// TCP port of the control port, shared by every device (faults and the action log); 0 picks a free one.
    pub control_port: u16,
    /// How many times faster than real time virtual time runs, fixed for the run and at most [`crate::clock::MAX_SPEED`];
    /// optional, 1 (real time) when absent.
    #[serde(default = "real_time")]
    pub speed: f64,
    /// The devices to host, one `[[device]]` table each; none is valid but hosts nothing.
    #[serde(default, rename = "device")]
    pub devices: Vec<DeviceConfig>,
}

/// One `[[device]]` table: a simulated device on its own device port.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceConfig {
    /// Name the control port and the action log use for this device, such as `rct-1`; unique per file.
    pub id: String,
    /// Which simulated device to run; `echo` for now, which replies with the command itself.
    pub kind: String,
    /// TCP port of this device's port; 0 picks a free one.
    pub port: u16,
}

/// Default for [`Config::speed`]: serde's `default` takes a function, not a literal, so this one returns 1.0.
fn real_time() -> f64 {
    1.0
}

impl Config {
    /// Parses a `labsim.toml`; the error names the line and field at fault.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string())
    }

    /// Builds a model for every configured device; fails on a kind the simulator does not know.
    pub fn build_devices(&self) -> Result<Vec<Device>, String> {
        self.devices
            .iter()
            .map(|d| {
                Ok(Device {
                    id: d.id.clone(),
                    port: d.port,
                    model: model(&d.kind).map_err(|e| format!("device {}: {e}", d.id))?,
                })
            })
            .collect()
    }
}

/// Builds the model for a device `kind` from `labsim.toml`; each new simulated device gets an arm here.
fn model(kind: &str) -> Result<Box<dyn SimDevice>, String> {
    match kind {
        "echo" => Ok(Box::new(Echo)),
        _ => Err(format!("unknown device kind {kind:?}; known kinds: echo")),
    }
}

/// Replies to every command with the command itself.
/// A stand-in device for trying the simulator by hand and for smoke tests until real devices land.
struct Echo;

impl SimDevice for Echo {
    fn step(&mut self, _now: std::time::Duration) {}

    fn handle(&mut self, command: &str) -> Option<String> {
        Some(command.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_the_plan_example() {
        let config = Config::from_toml(
            r#"
            control_port = 4100
            speed = 20

            [[device]]
            id = "rct-1"
            kind = "ika_rct_digital"
            port = 5001
            "#,
        )
        .expect("the plan example parses");
        assert_eq!(config.control_port, 4100);
        assert_eq!(config.speed, 20.0);
        assert_eq!(config.devices.len(), 1);
        assert_eq!(config.devices[0].id, "rct-1");
        assert_eq!(config.devices[0].port, 5001);
        // Not built yet (VS-684), so the simulator says so instead of starting without it.
        let Err(err) = config.build_devices() else {
            panic!("ika_rct_digital is not built yet, so building it must fail");
        };
        assert!(
            err.contains(r#"device rct-1: unknown device kind "ika_rct_digital""#),
            "{err}"
        );
    }

    #[test]
    fn speed_defaults_to_real_time() {
        let config = Config::from_toml("control_port = 4100")
            .expect("a config with only the control port parses");
        assert_eq!(config.speed, 1.0);
        assert!(config.devices.is_empty());
    }

    #[test]
    fn rejects_unknown_fields() {
        assert!(Config::from_toml("control_port = 4100\nsped = 60").is_err());
    }

    #[test]
    fn builds_known_kinds() {
        let config = Config::from_toml(
            "control_port = 0\n[[device]]\nid = \"e\"\nkind = \"echo\"\nport = 0",
        )
        .expect("an echo device config parses");
        let mut devices = config.build_devices().expect("echo is a known kind");
        assert_eq!(devices[0].model.handle("IN_NAME"), Some("IN_NAME".into()));
    }
}
