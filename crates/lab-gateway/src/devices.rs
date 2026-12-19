//! The kinds of device this gateway is built with: for each, its settings in `cell.toml` and how the actor runs its
//! driver.
//!
//! One module per driver, behind a Cargo feature of the same name as in `lab-drivers`, so a cell's binary carries only
//! its own drivers; a kind that is not built in is refused when the configuration is read.

use lab_clock::Clock;
use serde::Deserialize;

use crate::cell::actor::DeviceTask;
use crate::cell::{DeviceHandle, DeviceId};
use crate::config::parsed;

#[cfg(feature = "ika-rct-digital")]
pub mod ika_rct_digital;

/// One `[[device]]` table: the device's ID, its `kind`, and that kind's own settings.
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceConfig {
    /// The cell's name for the device; unique in the cell.
    #[serde(deserialize_with = "parsed")]
    pub id: DeviceId,
    /// The kind of device and its settings.
    // Flattened, so `deny_unknown_fields` sits on each kind's settings, which get every field but `id` and `kind`.
    #[serde(flatten)]
    pub kind: DeviceKind,
}

/// The kinds of device built in, by `kind` in `cell.toml`, each with its settings.
#[derive(Debug, Clone, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum DeviceKind {
    /// `ika_rct_digital`: the IKA RCT digital hotplate stirrer.
    #[cfg(feature = "ika-rct-digital")]
    IkaRctDigital(ika_rct_digital::Config),
}

impl DeviceConfig {
    /// Starts the device's actor on `clock`.
    pub fn spawn(self, clock: Clock) -> (DeviceHandle, DeviceTask) {
        #[cfg(not(feature = "ika-rct-digital"))]
        let _ = clock;
        match self.kind {
            #[cfg(feature = "ika-rct-digital")]
            DeviceKind::IkaRctDigital(config) => crate::cell::actor::spawn::<
                lab_drivers::ika::rct_digital::RctDigitalDriver,
            >(self.id, config, clock),
        }
    }
}
