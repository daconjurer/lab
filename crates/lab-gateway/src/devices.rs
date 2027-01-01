//! The kinds of device this gateway is built with: for each, its settings in `cell.toml` and how the actor runs its
//! driver.
//!
//! One module per driver, behind a Cargo feature of the same name as in `lab-drivers`, so a cell's binary carries only
//! its own drivers; a kind that is not built in is refused when the configuration is read.

use std::time::Duration;

use lab_capabilities::{CommsWatchdog, CommsWatchdogLimits, Limited, WatchdogSettings};
use lab_clock::Clock;
use lab_quantities::Time;
use serde::Deserialize;

use crate::actor::{DeviceHandle, DeviceId, DeviceTask, StateSettings};
#[cfg(feature = "ika-rct-digital")]
use crate::actor::{Watchdog, spawn};
use crate::config::parsed;

#[cfg(feature = "ika-rct-digital")]
pub mod ika_rct_digital;

/// One `[[device]]` table: the device's ID, its `kind`, and that kind's own settings.
#[derive(Debug, Clone, Deserialize)]
pub struct DeviceConfig {
    /// The cell's name for the device; unique in the cell.
    #[serde(deserialize_with = "parsed")]
    pub id: DeviceId,
    /// `[device.watchdog]`: how the gateway keeps the device's comms watchdog armed.
    #[serde(default)]
    pub watchdog: WatchdogConfig,
    /// `[device.state]`: how the gateway keeps the device's published state current.
    #[serde(default)]
    pub state: StateConfig,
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

/// `[device.watchdog]`: how the gateway keeps a device's comms watchdog armed, in seconds; each field has a default.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct WatchdogConfig {
    /// How long the device may hear nothing before it goes to its own safe state, within the device's limits: short,
    /// since it bounds how long a device runs unattended after the gateway dies. 30 s by default.
    pub timeout: f64,
    /// Time between two armings, shorter than the timeout; short enough for the device to ride out a short outage. 5 s
    /// by default.
    pub refresh: f64,
}

impl Default for WatchdogConfig {
    fn default() -> Self {
        Self {
            timeout: 30.0,
            refresh: 5.0,
        }
    }
}

/// `[device.state]`: how the gateway keeps a device's published state current, in seconds; each field has a default.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct StateConfig {
    /// Time between two readings of the device's state; with the watchdog, the polls also keep a serial device server
    /// from closing the connection as idle. 1 s by default.
    pub poll: f64,
    /// How long requests wait for a lost device to come back before they are refused. 5 s by default.
    pub recovery: f64,
}

impl Default for StateConfig {
    fn default() -> Self {
        Self {
            poll: 1.0,
            recovery: 5.0,
        }
    }
}

impl DeviceConfig {
    /// The actor's settings for the device, the watchdog's checked against the limits its driver declares; the error
    /// names the setting at fault.
    pub fn settings(&self) -> Result<(WatchdogSettings, StateSettings), String> {
        match self.kind {
            #[cfg(feature = "ika-rct-digital")]
            DeviceKind::IkaRctDigital(_) => settings::<
                lab_drivers::ika::rct_digital::RctDigitalDriver,
            >(self.watchdog, self.state),
        }
    }

    /// Starts the device's actor on `clock`, with its [`settings`](Self::settings).
    pub fn spawn(self, clock: Clock) -> Result<(DeviceHandle, DeviceTask), String> {
        let (watchdog, state) = self.settings()?;
        #[cfg(not(feature = "ika-rct-digital"))]
        let _ = (clock, watchdog, state);
        match self.kind {
            #[cfg(feature = "ika-rct-digital")]
            DeviceKind::IkaRctDigital(config) => {
                type Driver = lab_drivers::ika::rct_digital::RctDigitalDriver;
                let watchdog = Some(Watchdog::new(watchdog));
                Ok(spawn::<Driver>(self.id, config, watchdog, state, clock))
            }
        }
    }
}

/// The settings of a device whose driver is `D`.
#[cfg_attr(
    not(feature = "ika-rct-digital"),
    expect(
        dead_code,
        reason = "used by every kind of device, and none is built in"
    )
)]
fn settings<D: CommsWatchdog + Limited<CommsWatchdogLimits>>(
    watchdog: WatchdogConfig,
    state: StateConfig,
) -> Result<(WatchdogSettings, StateSettings), String> {
    let seconds = |value: f64| {
        Duration::try_from_secs_f64(value).map_err(|_| format!("{value} is not a time in seconds"))
    };
    let timeout =
        Time::from_seconds(watchdog.timeout).map_err(|e| format!("watchdog.timeout: {e}"))?;
    let refresh = seconds(watchdog.refresh).map_err(|e| format!("watchdog.refresh: {e}"))?;
    let watchdog =
        WatchdogSettings::new(timeout, refresh, D::limits()).map_err(|e| e.to_string())?;
    let poll = seconds(state.poll).map_err(|e| format!("state.poll: {e}"))?;
    let recovery = seconds(state.recovery).map_err(|e| format!("state.recovery: {e}"))?;
    let state =
        StateSettings::new(poll, recovery).ok_or("state.poll: the poll period must not be zero")?;
    Ok((watchdog, state))
}
