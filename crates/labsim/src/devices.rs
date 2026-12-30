//! The kinds of device the simulator can host: for each, its name in `labsim.toml` and the model it runs.

use std::fmt;

use serde::Deserialize;

use crate::Device;
use crate::echo::Echo;
use crate::ika::rct_digital::RctDigitalSim;
use crate::tricontinent::c3000mp::C3000mpSim;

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
    /// `ika_rct_digital`: the IKA RCT digital hotplate stirrer (see [`crate::ika::rct_digital`]).
    IkaRctDigital,
    /// `tricontinent_c3000mp`: the Tricontinent C3000MP syringe pump with a 6-way valve, at address 1 (see
    /// [`crate::tricontinent::c3000mp`]).
    #[serde(rename = "tricontinent_c3000mp")]
    TricontinentC3000mp,
}

impl From<&DeviceConfig> for Device {
    /// The device a `[[device]]` table describes, running the model its `kind` names.
    fn from(config: &DeviceConfig) -> Self {
        let DeviceConfig { id, kind, port } = config;
        match kind {
            DeviceKind::Echo => Self::new(id, *port, Echo),
            DeviceKind::IkaRctDigital => Self::new(id, *port, RctDigitalSim::default()),
            DeviceKind::TricontinentC3000mp => Self::new(id, *port, C3000mpSim::default()),
        }
    }
}

impl fmt::Display for DeviceKind {
    /// The kind as `labsim.toml` spells it.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Echo => "echo",
            Self::IkaRctDigital => "ika_rct_digital",
            Self::TricontinentC3000mp => "tricontinent_c3000mp",
        })
    }
}
