//! `labsim.toml`: the control port, the speed factor and the devices to host.
//!
//! [`Config`] is the format's definition: every field is documented on the structs, and unknown fields are rejected.
//! A commented sample lives in `crates/labsim/examples/labsim.toml`.
//!
//! ```toml
//! control_port = 4100
//! speed = 20          # optional, default 1, at most 20
//!
//! [[device]]
//! id = "rct-1"
//! kind = "ika_rct_digital"
//! port = 5001
//! ```

use serde::Deserialize;

use crate::Device;
use crate::devices::DeviceConfig;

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
        self.devices.iter().map(Device::from).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::devices::DeviceKind;

    #[test]
    fn parses_each_kind() {
        let config = Config::from_toml(
            r#"
            control_port = 4100
            speed = 20

            [[device]]
            id = "rct-1"
            kind = "ika_rct_digital"
            port = 5001

            [[device]]
            id = "echo-1"
            kind = "echo"
            port = 5002

            [[device]]
            id = "pump-1"
            kind = "tricontinent_c3000mp"
            port = 5003
            "#,
        )
        .expect("a config with every kind parses");
        assert_eq!(config.control_port, 4100);
        assert_eq!(config.speed, 20.0);
        assert_eq!(config.devices.len(), 3);
        assert_eq!(config.devices[0].id, "rct-1");
        assert_eq!(config.devices[0].kind, DeviceKind::IkaRctDigital);
        assert_eq!(config.devices[0].kind.to_string(), "ika_rct_digital");
        assert_eq!(config.devices[0].port, 5001);
        assert_eq!(config.devices[1].kind, DeviceKind::Echo);
        assert_eq!(config.devices[1].kind.to_string(), "echo");
        assert_eq!(config.devices[2].kind, DeviceKind::TricontinentC3000mp);
        assert_eq!(config.devices[2].kind.to_string(), "tricontinent_c3000mp");
        assert_eq!(config.build_devices().len(), 3);
    }

    #[test]
    fn an_unknown_kind_fails_parsing_naming_the_known_ones() {
        // A device on the roadmap but not simulated yet, so the simulator says so instead of starting without it.
        let Err(err) = Config::from_toml(
            "control_port = 4100\n[[device]]\nid = \"cf41-1\"\nkind = \"julabo_cf41\"\nport = 5001",
        ) else {
            panic!("julabo_cf41 is not simulated, so parsing it must fail");
        };
        assert!(
            err.contains(
                "unknown variant `julabo_cf41`, expected one of `echo`, `ika_rct_digital`, `tricontinent_c3000mp`"
            ),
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
