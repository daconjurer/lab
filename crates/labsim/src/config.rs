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

use std::fmt;

use serde::Deserialize;

use crate::Device;
use crate::echo::Echo;

/// A whole `labsim.toml`: one simulator process and the devices it hosts.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// TCP port of the control port, shared by every device (faults and the action log); 0 picks a free one.
    pub control_port: u16,
    /// How many times faster than real time virtual time runs, fixed for the run and at most [`lab_clock::MAX_SPEED`];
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
    /// Which simulated device to run; a kind the simulator does not know fails parsing, naming the known ones.
    pub kind: DeviceKind,
    /// TCP port of this device's port; 0 picks a free one.
    pub port: u16,
}

/// The simulated devices `labsim` can run, spelled in `labsim.toml` as below.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DeviceKind {
    /// `echo`: replies to every command with the command itself (see [`crate::echo`]).
    Echo,
}

/// Default for [`Config::speed`]: serde's `default` takes a function, not a literal, so this one returns 1.0.
fn real_time() -> f64 {
    1.0
}

impl Config {
    /// Parses a `labsim.toml`; the error names the line and field at fault.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        toml::from_str(text).map_err(|e| e.to_string().trim_end().to_owned())
    }

    /// Builds every configured device.
    pub fn build_devices(&self) -> Vec<Device> {
        self.devices.iter().map(DeviceConfig::build).collect()
    }
}

impl DeviceConfig {
    /// Builds the device its `kind` names; each new kind gets an arm here, which the compiler checks.
    fn build(&self) -> Device {
        match self.kind {
            DeviceKind::Echo => Device::new(&self.id, self.port, Echo),
        }
    }
}

impl fmt::Display for DeviceKind {
    /// The kind as `labsim.toml` spells it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Echo => "echo",
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_a_device() {
        let config = Config::from_toml(
            r#"
            control_port = 4100
            speed = 20

            [[device]]
            id = "rct-1"
            kind = "echo"
            port = 5001
            "#,
        )
        .expect("an echo device config parses");
        assert_eq!(config.control_port, 4100);
        assert_eq!(config.speed, 20.0);
        assert_eq!(config.devices.len(), 1);
        assert_eq!(config.devices[0].id, "rct-1");
        assert_eq!(config.devices[0].kind, DeviceKind::Echo);
        assert_eq!(config.devices[0].kind.to_string(), "echo");
        assert_eq!(config.devices[0].port, 5001);
        assert_eq!(config.build_devices().len(), 1);
    }

    #[test]
    fn an_unknown_kind_fails_parsing_naming_the_known_ones() {
        // The plan's example: not built yet (VS-684), so the simulator says so instead of starting without it.
        let Err(err) = Config::from_toml(
            "control_port = 4100\n[[device]]\nid = \"rct-1\"\nkind = \"ika_rct_digital\"\nport = 5001",
        ) else {
            panic!("ika_rct_digital is not built yet, so parsing it must fail");
        };
        assert!(
            err.contains("unknown variant `ika_rct_digital`, expected `echo`"),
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
}
