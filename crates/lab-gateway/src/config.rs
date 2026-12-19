//! `cell.toml`: the cell and its devices, the one place for a device's settings.
//!
//! [`Cell`] is the format's definition: every field is documented on the structs, and unknown fields are rejected.
//! The file is read once, at startup, and never written, and holds no secrets; what belongs to the host rather than to
//! the cell, as the file's own path, comes from the environment.
//! The demo cell's is `cells/demo/cell.toml`.

use std::collections::BTreeSet;
use std::fmt;
use std::str::FromStr;

use serde::de::Error;
use serde::{Deserialize, Deserializer};

use crate::devices::DeviceConfig;

/// A whole `cell.toml`: one cell, served by one gateway.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cell {
    /// The cell's name.
    pub id: String,
    /// The cell's devices, one `[[device]]` table each; at least one.
    #[serde(rename = "device")]
    pub devices: Vec<DeviceConfig>,
}

impl Cell {
    /// Parses a `cell.toml`; the error names what is at fault.
    pub fn from_toml(text: &str) -> Result<Self, String> {
        let cell: Self = toml::from_str(text).map_err(|e| e.to_string().trim_end().to_owned())?;
        if cell.id.trim().is_empty() {
            return Err("the cell's id is empty".into());
        }
        if cell.devices.is_empty() {
            return Err("the cell has no devices".into());
        }
        let mut ids = BTreeSet::new();
        for device in &cell.devices {
            if !ids.insert(&device.id) {
                return Err(format!("two devices have the ID {}", device.id));
            }
        }
        Ok(cell)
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
            assert!(Cell::from_toml(text).is_err(), "{text:?}");
        }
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

        /// The error for a cell with these `[[device]]` lines.
        fn refused(device: &str) -> String {
            Cell::from_toml(&format!("id = \"demo\"\n[[device]]\n{device}"))
                .expect_err("the device is refused")
        }

        #[test]
        fn the_demo_cell_parses() {
            let cell = Cell::from_toml(include_str!("../../../cells/demo/cell.toml"))
                .expect("the demo cell is valid");
            assert_eq!(cell.id, "demo");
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
            assert!(Cell::from_toml(&format!("id = \"demo\"\n[[device]]\n{valid}")).is_ok());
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
    }
}
