//! The IKA RCT digital hotplate stirrer, run by `lab_drivers::ika::rct_digital`.

use std::time::Duration;

use lab_capabilities::{
    CapabilityError, CommsWatchdog, CommsWatchdogLimits, HeatingState, Limited, Stateful,
    StirringState,
};
use lab_clock::Clock;
use lab_drivers::ika::rct_digital::{RctDigitalDeviceClient, RctDigitalDriver, TemperatureSensor};
use lab_quantities::Time;
use serde::Deserialize;

use crate::cell::actor::Driver;
use crate::cell::request::{Handled, Request};
use crate::config::{Address, parsed};
use lab_capabilities::{Capability, CapabilityState};

/// How long the device may take to connect or to answer one command.
const IO_TIMEOUT: Duration = Duration::from_secs(2);

/// The settings of an `ika_rct_digital` in `cell.toml`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// Where the serial device server in front of the device listens.
    #[serde(deserialize_with = "parsed")]
    pub addr: Address,
    /// Which sensor the device regulates on, `medium` or `plate`.
    /// Required, since the device cannot tell whether an external sensor is plugged in.
    #[serde(with = "Sensor")]
    pub sensor: TemperatureSensor,
}

/// How `cell.toml` spells a [`TemperatureSensor`].
#[derive(Deserialize)]
#[serde(remote = "TemperatureSensor", rename_all = "snake_case")]
enum Sensor {
    Medium,
    Plate,
}

impl Driver for RctDigitalDriver {
    type Config = Config;

    const KIND: &'static str = "ika_rct_digital";

    fn capabilities() -> Vec<Capability> {
        vec![
            Capability::Heating(Self::limits()),
            Capability::Stirring(Self::limits()),
        ]
    }

    /// Sets operating mode A on every connection, since the device may have been replaced or reset meanwhile.
    async fn connect(config: &Config, clock: Clock) -> Result<Self, CapabilityError> {
        let mut client =
            RctDigitalDeviceClient::connect(config.addr.as_str(), IO_TIMEOUT, clock).await?;
        client.set_mode_a().await?;
        Ok(Self::new(client, config.sensor))
    }

    /// Checks the timeout against the watchdog's limits, as [`Offered`](lab_capabilities::Offered) would: the actor
    /// arms the watchdog on the driver itself, which offers it to no one.
    async fn arm_watchdog(&mut self, timeout: Duration) -> Result<(), CapabilityError> {
        let limits: CommsWatchdogLimits = Self::limits();
        self.arm(limits.timeout.check(Time::from(timeout))?).await
    }

    async fn read(&mut self) -> Result<Vec<CapabilityState>, CapabilityError> {
        Ok(vec![
            CapabilityState::Heating(Stateful::<HeatingState>::read_state(self).await?),
            CapabilityState::Stirring(Stateful::<StirringState>::read_state(self).await?),
        ])
    }

    async fn handle(&mut self, request: Request) -> Handled {
        match request {
            Request::Heating(request) => request.run(self).await,
            Request::Stirring(request) => request.run(self).await,
        }
    }
}
