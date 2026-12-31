//! `cell.toml`: the cell and its devices, the one place for a device's settings.
//!
//! [`CellConfig`] is the format's definition: every field is documented on the structs, and unknown fields are rejected.
//! The file is read once, at startup, and never written, and holds no secrets; what belongs to the host rather than to
//! the cell, as the file's own path, comes from the environment.
//! The demo cell's is `cells/demo/cell.toml`.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use lab_clock::Clock;
use serde::de::Error;
use serde::{Deserialize, Deserializer};

use crate::cell::actor::DeviceTask;
use crate::cell::{CellId, DeviceHandle};
use crate::devices::DeviceConfig;

/// A whole `cell.toml`: one cell, served by one gateway.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellConfig {
    /// The cell's name, by the same rule as a device's: ASCII letters, digits, `-` and `_`.
    #[serde(deserialize_with = "parsed")]
    pub id: CellId,
    /// The cell's devices, one `[[device]]` table each; at least one.
    #[serde(rename = "device")]
    pub devices: Vec<DeviceConfig>,
}

impl CellConfig {
    /// Parses a `cell.toml`; the error names what is at fault.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let cell: Self = toml::from_str(text).map_err(|e| e.to_string().trim_end().to_owned())?;
        if cell.devices.is_empty() {
            return Err("the cell has no devices".into());
        }
        let mut ids = BTreeSet::new();
        for device in &cell.devices {
            if !ids.insert(&device.id) {
                return Err(format!("two devices have the ID {}", device.id));
            }
            device
                .settings()
                .map_err(|e| format!("device {}: {e}", device.id))?;
        }
        Ok(cell)
    }

    /// Starts an actor for each device, on `clock`: their handles, in order, for the [cell](crate::cell::Cell), and
    /// their tasks, each of which stops its actor when dropped.
    pub fn spawn(&self, clock: Clock) -> Result<(Vec<DeviceHandle>, Vec<DeviceTask>), String> {
        let started: Vec<_> = self
            .devices
            .iter()
            .cloned()
            .map(|device| device.spawn(clock))
            .collect::<Result<_, _>>()?;
        Ok(started.into_iter().unzip())
    }
}

/// Where a device listens, as `host:port`; the host is an IP address or a name, resolved at each connection.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Address(String);

impl Address {
    /// The address as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl FromStr for Address {
    type Err = String;

    fn from_str(addr: &str) -> Result<Self, String> {
        match addr.rsplit_once(':') {
            Some((host, port)) if !host.is_empty() && port.parse::<u16>().is_ok_and(|p| p > 0) => {
                Ok(Self(addr.to_owned()))
            }
            _ => Err(format!("{addr:?} is not an address: use host:port")),
        }
    }
}

/// Reads a field from a string, as its type parses it.
pub(crate) fn parsed<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: FromStr<Err: fmt::Display>,
{
    String::deserialize(deserializer)?
        .parse()
        .map_err(D::Error::custom)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_cell_needs_an_id_and_a_device() {
        for text in [
            "id = \"demo\"",
            "id = \"demo\"\ndevice = []",
            "id = \" \"\ndevice = []",
        ] {
            assert!(CellConfig::from_toml(text).is_err(), "{text:?}");
        }
        let error = CellConfig::from_toml("id = \"my cell/1\"\ndevice = []");
        let error = error.expect_err("the ID is refused");
        assert!(error.contains("\"my cell/1\" is not a cell ID"), "{error}");
    }

    #[test]
    fn an_address_is_a_host_and_a_port() {
        for addr in ["127.0.0.1:5001", "labsim:5001", "[::1]:5001"] {
            let parsed: Address = addr.parse().expect("a valid address");
            assert_eq!(parsed.as_str(), addr);
        }
        for addr in ["", "labsim", "labsim:", ":5001", "labsim:0", "labsim:70000"] {
            assert!(addr.parse::<Address>().is_err(), "{addr:?}");
        }
    }

    #[cfg(feature = "ika-rct-digital")]
    mod devices {
        use super::*;
        use crate::devices::DeviceKind;
        use lab_drivers::ika::rct_digital::TemperatureSensor;
        use lab_quantities::Time;
        use std::time::Duration;

        /// The error for a cell with these `[[device]]` lines.
        fn refused(device: &str) -> String {
            CellConfig::from_toml(&format!("id = \"demo\"\n[[device]]\n{device}"))
                .expect_err("the device is refused")
        }

        #[test]
        fn the_demo_cell_parses() {
            let cell = CellConfig::from_toml(include_str!("../../../cells/demo/cell.toml"))
                .expect("the demo cell is valid");
            assert_eq!(cell.id.as_str(), "demo");
            let [device] = cell.devices.as_slice() else {
                panic!("the demo cell has one device");
            };
            assert_eq!(device.id.as_str(), "rct-1");
            let DeviceKind::IkaRctDigital(config) = &device.kind;
            assert_eq!(config.addr.as_str(), "127.0.0.1:5001");
            assert_eq!(config.sensor, TemperatureSensor::Medium);
        }

        #[test]
        fn a_device_is_refused_for_a_bad_field_naming_it() {
            let valid =
                "id = \"rct-1\"\nkind = \"ika_rct_digital\"\naddr = \"h:1\"\nsensor = \"plate\"";
            assert!(CellConfig::from_toml(&format!("id = \"demo\"\n[[device]]\n{valid}")).is_ok());
            for (from, to, named) in [
                ("rct-1", "rct 1", "\"rct 1\" is not a device ID"),
                (
                    "ika_rct_digital",
                    "julabo_cf41",
                    "expected `ika_rct_digital`",
                ),
                ("h:1", "h", "\"h\" is not an address"),
                ("plate", "lid", "expected `medium` or `plate`"),
                ("sensor = \"plate\"", "", "missing field `sensor`"),
                ("sensor", "speed = 1\nsensor", "unknown field `speed`"),
            ] {
                let error = refused(&valid.replace(from, to));
                assert!(error.contains(named), "{to:?} gave: {error}");
            }
            let error = refused(&format!("{valid}\n[[device]]\n{valid}"));
            assert_eq!(error, "two devices have the ID rct-1");
        }

        #[test]
        fn a_device_s_settings_default_and_are_checked_against_its_driver_s_limits() {
            let device =
                "id = \"rct-1\"\nkind = \"ika_rct_digital\"\naddr = \"h:1\"\nsensor = \"plate\"";
            let settings = |tables: &str| {
                let mut cell = CellConfig::from_toml(&format!(
                    "id = \"demo\"\n[[device]]\n{device}\n{tables}"
                ))?;
                cell.devices.remove(0).settings()
            };
            let seconds = |s: f64| Time::from_seconds(s).expect("a time");

            let (watchdog, state) = settings("").expect("the defaults are valid");
            assert_eq!(watchdog.timeout(), seconds(30.0));
            assert_eq!(watchdog.refresh(), Duration::from_secs(5));
            assert_eq!(state.poll(), Duration::from_secs(1));
            assert_eq!(state.recovery(), Duration::from_secs(5));

            let (watchdog, state) = settings(
                "[device.watchdog]\ntimeout = 60\nrefresh = 2.5\n[device.state]\npoll = 0.5\nrecovery = 10",
            )
            .expect("the settings are valid");
            assert_eq!(watchdog.timeout(), seconds(60.0));
            assert_eq!(watchdog.refresh(), Duration::from_millis(2500));
            assert_eq!(state.poll(), Duration::from_millis(500));
            assert_eq!(state.recovery(), Duration::from_secs(10));

            for (tables, named) in [
                // The RCT digital's watchdog takes 20 s to 1500 s.
                (
                    "[device.watchdog]\ntimeout = 10",
                    "device rct-1: the watchdog's timeout",
                ),
                (
                    "[device.watchdog]\ntimeout = 2000",
                    "device rct-1: the watchdog's timeout",
                ),
                ("[device.watchdog]\nrefresh = 30", "not shorter than its"),
                (
                    "[device.watchdog]\nrefresh = -1",
                    "device rct-1: watchdog.refresh",
                ),
                ("[device.state]\npoll = 0", "device rct-1: state.poll"),
                (
                    "[device.state]\nrecovery = -5",
                    "device rct-1: state.recovery",
                ),
                ("[device.state]\nperiod = 1", "unknown field `period`"),
            ] {
                let error = settings(tables).expect_err("the settings are refused");
                assert!(error.contains(named), "{tables:?} gave: {error}");
            }
        }
    }
}
