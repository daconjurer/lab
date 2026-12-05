//! `labsim.toml`: the control port, the speed factor and the devices to host.
//!
//! ```toml
//! control_port = 4100
//! speed = 60          # optional, default 1
//!
//! [[device]]
//! id = "rct-1"
//! kind = "echo"
//! port = 5001
//! ```

use serde::Deserialize;

use crate::{Device, SimDevice};

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    pub control_port: u16,
    #[serde(default = "real_time")]
    pub speed: f64,
    #[serde(default, rename = "device")]
    pub devices: Vec<DeviceConfig>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DeviceConfig {
    pub id: String,
    pub kind: String,
    pub port: u16,
}

fn real_time() -> f64 {
    1.0
}

impl Config {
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
            speed = 60

            [[device]]
            id = "rct-1"
            kind = "ika_rct_digital"
            port = 5001
            "#,
        )
        .unwrap();
        assert_eq!(config.control_port, 4100);
        assert_eq!(config.speed, 60.0);
        assert_eq!(config.devices.len(), 1);
        assert_eq!(config.devices[0].id, "rct-1");
        assert_eq!(config.devices[0].port, 5001);
        // Not built yet (VS-684), so the simulator says so instead of starting without it.
        let err = config.build_devices().err().unwrap();
        assert!(
            err.contains(r#"device rct-1: unknown device kind "ika_rct_digital""#),
            "{err}"
        );
    }

    #[test]
    fn speed_defaults_to_real_time() {
        let config = Config::from_toml("control_port = 4100").unwrap();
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
        .unwrap();
        let mut devices = config.build_devices().unwrap();
        assert_eq!(devices[0].model.handle("IN_NAME"), Some("IN_NAME".into()));
    }
}
