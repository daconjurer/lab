//! Lab capabilities: small async traits a device implements for each thing it can do, so code that needs a device asks
//! for the set of traits it uses, as in `D: Heating + Stirring`.
//!
//! Values are `lab_quantities` types ([`Temperature`], [`RotationalSpeed`], [`Time`], [`Volume`], [`FlowRate`]).
//! Each capability has absolute limits of its own, such as [`HeatingLimits`], which a device type declares through
//! [`Limited`], or which come from the device's configuration ([`Offered::with_limits`]), so they are known without a
//! connection; [`Offered`] holds a device to them, so a value out of range,
//! or off the device's step, never reaches the device.
//!
//! A capability states what a device can do, so a device that cannot do something does not implement the trait:
//! [`Heating`] can only add heat, and a device that can also remove it (a chiller or a thermostat) will implement a
//! temperature control capability of its own, so code that needs cooling cannot be given a hotplate.
//! Likewise, only a device that reaches a safe state by itself when the host goes silent implements [`CommsWatchdog`].
//!
//! Each capability has a conformance suite (the `conformance` feature): a generic test any implementation must pass,
//! so different vendors' devices behave the same behind the same trait.
//!
//! A capability lives in a module per version of its contract, as [`heating::v1`], so a type's path says which version it
//! is; what every capability shares is here.
//!
//! Methods that talk to the device return futures that are [`Send`], so a device can be driven from a multi-threaded
//! runtime; an implementation writes them as plain `async fn`s.

#![warn(missing_docs)]

use std::error::Error;
use std::fmt;
use std::sync::Arc;

#[cfg(doc)]
use heating::v1::Heating;
use heating::v1::{HeatingLimits, HeatingState};
#[cfg(doc)]
use initialising::v1::Initialising;
#[cfg(doc)]
use lab_quantities::{FlowRate, RotationalSpeed, Temperature, Volume};
use lab_quantities::{LimitError, Limits, OffStep, OutOfRange, Quantity, Time};
#[cfg(doc)]
use stirring::v1::Stirring;
use stirring::v1::{StirringLimits, StirringState};
#[cfg(doc)]
use valve_positioning::v1::ValvePositioning;
#[cfg(doc)]
use volume_control::v1::VolumeControl;

#[cfg(any(test, feature = "conformance"))]
#[allow(
    clippy::expect_used,
    reason = "a suite is a test, and panics on the first check that fails"
)]
pub mod conformance;
/// Heating, one module per version of its contract.
pub mod heating {
    pub mod v1;
}
/// Initialising, one module per version of its contract.
pub mod initialising {
    pub mod v1;
}
mod offered;
/// Stirring, one module per version of its contract.
pub mod stirring {
    pub mod v1;
}
/// Valve positioning, one module per version of its contract.
pub mod valve_positioning {
    pub mod v1;
}
/// Volume control, one module per version of its contract.
pub mod volume_control {
    pub mod v1;
}

pub use offered::Offered;

/// Why a capability's command failed.
#[derive(Debug, Clone)]
pub enum CapabilityError {
    /// A value outside the device's limits; nothing was sent.
    OutOfRange(AnyOutOfRange),
    /// A value within the device's limits but finer than it can be set, as 80.5 °C for a device that takes whole
    /// degrees; nothing was sent.
    Resolution(AnyOffStep),
    /// A port the device's valve does not have; nothing was sent.
    NoSuchPort(NoSuchPort),
    /// The device is still carrying out a move, and ignored this one; it can be asked again once the move ends.
    Busy,
    /// The device could not be reached: the command timed out, or the connection is down.
    /// Whether the command took effect is unknown.
    Unavailable(String),
    /// The device answered something that makes no sense for the command.
    Device(String),
    /// The host cannot tell whether the device is safe to start, so it refused a command that starts it; nothing was
    /// sent.
    /// Trying again does not help: a person checks the device and confirms it first.
    NeedsConfirmation,
}

impl fmt::Display for CapabilityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange(error) => error.fmt(f),
            Self::Resolution(error) => error.fmt(f),
            Self::NoSuchPort(error) => error.fmt(f),
            Self::Busy => f.write_str("device busy with another move"),
            Self::Unavailable(detail) => write!(f, "device unavailable: {detail}"),
            Self::Device(detail) => write!(f, "device error: {detail}"),
            Self::NeedsConfirmation => f.write_str(
                "the device needs confirmation: check that it is safe to start, then confirm it",
            ),
        }
    }
}

impl Error for CapabilityError {}

impl<Q: Quantity> From<OutOfRange<Q>> for CapabilityError {
    fn from(error: OutOfRange<Q>) -> Self {
        Self::OutOfRange(AnyOutOfRange(Arc::new(error)))
    }
}

impl<Q: Quantity> From<OffStep<Q>> for CapabilityError {
    fn from(error: OffStep<Q>) -> Self {
        Self::Resolution(AnyOffStep(Arc::new(error)))
    }
}

impl<Q: Quantity> From<LimitError<Q>> for CapabilityError {
    fn from(error: LimitError<Q>) -> Self {
        match error {
            LimitError::OutOfRange(error) => error.into(),
            LimitError::OffStep(error) => error.into(),
        }
    }
}

/// A port a valve does not have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoSuchPort {
    /// The port asked for.
    pub port: u8,
    /// How many ports the valve has.
    pub ports: u8,
}

impl fmt::Display for NoSuchPort {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "port {} is not one of 1 to {}", self.port, self.ports)
    }
}

impl Error for NoSuchPort {}

impl From<NoSuchPort> for CapabilityError {
    fn from(error: NoSuchPort) -> Self {
        Self::NoSuchPort(error)
    }
}

/// An [`OutOfRange`] of any quantity, so one method can refuse values of different quantities (a volume and a rate)
/// with one error type; [`downcast`](Self::downcast) reads the typed error back.
#[derive(Debug, Clone)]
pub struct AnyOutOfRange(Arc<dyn Error + Send + Sync>);

impl AnyOutOfRange {
    /// The typed error, if the value refused was a `Q`.
    pub fn downcast<Q: Quantity>(&self) -> Option<&OutOfRange<Q>> {
        self.0.downcast_ref()
    }
}

impl fmt::Display for AnyOutOfRange {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// An [`OffStep`] of any quantity, read back typed with [`downcast`](Self::downcast), as [`AnyOutOfRange`] is.
// ponytail: a second type-erased wrapper beside `AnyOutOfRange`; merge them into one if a third kind of refusal comes.
#[derive(Debug, Clone)]
pub struct AnyOffStep(Arc<dyn Error + Send + Sync>);

impl AnyOffStep {
    /// The typed error, if the value refused was a `Q`.
    pub fn downcast<Q: Quantity>(&self) -> Option<&OffStep<Q>> {
        self.0.downcast_ref()
    }
}

impl fmt::Display for AnyOffStep {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Reaches the device's own safe state when the host stops talking to it, so a crashed host or a cut link cannot leave
/// it running; what that state is (for a hotplate stirrer, heating and stirring off) is the device's.
///
/// Once armed, if the host sends nothing for longer than the timeout, the device is in its safe state no later than
/// [`WATCHDOG_MARGIN`] after the timeout ends; while the host re-arms it within the timeout, it does not trip.
/// The `watchdog` conformance suite checks both.
///
/// The host arms it on every connect and re-arms it well within the timeout; it is not exposed to clients.
/// A device without one keeps doing what it was last told when the host goes silent, and does not implement this.
///
/// It is the backstop for when the host itself is gone, and it knows no context: one safe state, whatever the device
/// was doing.
/// While the host runs, what it does about a lost link or a lost client is the run's safe policy, which knows the
/// context, and may as well hold a device as stop it; that is the host's, not this trait's, and covers every device,
/// with or without a watchdog of its own.
pub trait CommsWatchdog {
    /// Arms the watchdog with `timeout`, or re-arms it: the host must call this again within `timeout`.
    /// The timeout is within the [`CommsWatchdogLimits`] of the device, as [`Offered`] checks; one finer than the
    /// device takes may be rounded down, since a shorter timeout is only ever safer.
    fn arm(&mut self, timeout: Time) -> impl Future<Output = Result<(), CapabilityError>> + Send;
}

/// How late a [`CommsWatchdog`] may reach its safe state after its timeout ends: a device counts its timeout in whole
/// seconds.
pub const WATCHDOG_MARGIN: std::time::Duration = std::time::Duration::from_secs(1);

/// Declares the absolute limits `L` of one of a device type's capabilities, as [`HeatingLimits`] for its [`Heating`]:
/// fixed by the type, so known without a device, and so without a connection.
///
/// A device type implements it once per capability with limits, and only for limits that are valid for it
/// ([`LimitsOf`]).
/// [`Offered::new`] reads them, and holds the device to them.
/// Limits that depend on how a device is set up, as a pump's on the syringe fitted, are not the type's: they come from
/// its configuration, through [`Offered::with_limits`].
pub trait Limited<L: LimitsOf<Self>>: Sized {
    /// The limits, the same for every device of the type.
    fn limits() -> L;
}

/// Marks limits that a device `D` may have: the link between limits and the capability they belong to, as
/// [`StateOf`] is for a state, which the compiler checks wherever a device implements [`Limited`] or an [`Offered`]
/// holds it.
///
/// [`HeatingLimits`] are valid for a device that implements [`Heating`], [`StirringLimits`] for one that implements
/// [`Stirring`], and so on for every capability.
///
/// A device that cannot heat has no heating limits:
///
/// ```compile_fail,E0277
/// use lab_capabilities::heating::v1::HeatingLimits;
/// use lab_capabilities::Limited;
///
/// struct Thermometer;
///
/// impl Limited<HeatingLimits> for Thermometer {
///     fn limits() -> HeatingLimits {
///         unimplemented!()
///     }
/// }
/// ```
pub trait LimitsOf<D> {}

impl<D: CommsWatchdog> LimitsOf<D> for CommsWatchdogLimits {}

/// The absolute limits of a [`CommsWatchdog`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CommsWatchdogLimits {
    /// The timeouts it accepts; a watchdog with a fixed timeout accepts only that one.
    pub timeout: Limits<Time>,
}

/// How a host keeps a [`CommsWatchdog`] armed: the timeout it arms it with, and how often it arms it again.
///
/// Made only for a device's limits, so a timeout the device would refuse is refused when the settings are made,
/// before anything is sent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WatchdogSettings {
    timeout: Time,
    refresh: std::time::Duration,
}

impl WatchdogSettings {
    /// Settings for a watchdog with `limits`: `timeout` must be within them, and `refresh` shorter than it, or the
    /// watchdog would trip between two armings.
    pub fn new(
        timeout: Time,
        refresh: std::time::Duration,
        limits: CommsWatchdogLimits,
    ) -> Result<Self, WatchdogSettingsError> {
        let timeout = limits
            .timeout
            .check(timeout)
            .map_err(WatchdogSettingsError::Timeout)?;
        if refresh.is_zero() || Time::from(refresh) >= timeout {
            return Err(WatchdogSettingsError::Refresh { refresh, timeout });
        }
        Ok(Self { timeout, refresh })
    }

    /// The timeout the host arms the watchdog with.
    pub fn timeout(&self) -> Time {
        self.timeout
    }

    /// How long the host waits between two armings.
    pub fn refresh(&self) -> std::time::Duration {
        self.refresh
    }
}

/// Why [`WatchdogSettings`] were refused.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WatchdogSettingsError {
    /// The timeout is outside the device's limits, or off their step.
    Timeout(LimitError<Time>),
    /// The refresh is zero, or not shorter than the timeout.
    Refresh {
        /// The refresh asked for.
        refresh: std::time::Duration,
        /// The timeout it must be shorter than.
        timeout: Time,
    },
}

impl fmt::Display for WatchdogSettingsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout(e) => write!(f, "the watchdog's timeout: {e}"),
            Self::Refresh { refresh, timeout } => write!(
                f,
                "the watchdog is armed every {refresh:?}, which is not shorter than its {timeout} timeout"
            ),
        }
    }
}

impl Error for WatchdogSettingsError {}

/// Reports a state `S`, everything it can tell about one side of itself, in one call.
///
/// A device implements it once per state it has, as a hotplate stirrer for [`HeatingState`] and for [`StirringState`],
/// and only for a state that is valid for it ([`StateOf`]).
/// No capability requires it: code that reads a state names it in its bounds, as the conformance suites do with
/// `D: Heating + Stateful<HeatingState>`.
/// It is bounded by `Sized` only because a device is always a concrete type, so [`StateOf`] needs no `?Sized`.
pub trait Stateful<S: StateOf<Self>>: Sized {
    /// Reads the state from the device now; a state that takes several reads fails with the first that fails.
    fn read_state(&mut self) -> impl Future<Output = Result<S, CapabilityError>> + Send;
}

/// Marks a state that a device `D` may report through [`Stateful`]: the link between a state and the capability it
/// belongs to, which the compiler checks wherever a device implements [`Stateful`] or code asks for it.
///
/// [`HeatingState`] is valid for a device that implements [`Heating`], and [`StirringState`] for one that implements
/// [`Stirring`], and so on; a state that needs no capability, such as a balance's weight, is valid for every device.
///
/// A device that cannot heat cannot report a heating state:
///
/// ```compile_fail,E0277
/// use lab_capabilities::heating::v1::HeatingState;
/// use lab_capabilities::{CapabilityError, Stateful};
///
/// struct Thermometer;
///
/// impl Stateful<HeatingState> for Thermometer {
///     async fn read_state(&mut self) -> Result<HeatingState, CapabilityError> {
///         unimplemented!()
///     }
/// }
/// ```
pub trait StateOf<D> {}

/// One thing a device can do, with its limits: each variant is named after its trait.
///
/// A device lists only the capabilities it has, so that whoever reaches it through a type that hides its driver knows
/// what it can do, and within which limits, without asking the device.
/// A [`CommsWatchdog`] is not one: it keeps the device safe, and no client commands it.
/// [`VolumeControl`], [`ValvePositioning`] and [`Initialising`] are not here: drivers implement them, and the gateway
/// does not offer them to clients.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Capability {
    /// [`Heating`], with its limits.
    Heating(HeatingLimits),
    /// [`Stirring`], with its limits.
    Stirring(StirringLimits),
}

/// The heating limits of a [`Capability`], to find one in a device's list without naming the other capabilities; any
/// other capability comes back as the error.
impl TryFrom<Capability> for HeatingLimits {
    type Error = Capability;

    fn try_from(capability: Capability) -> Result<Self, Capability> {
        match capability {
            Capability::Heating(limits) => Ok(limits),
            other => Err(other),
        }
    }
}

/// The stirring limits of a [`Capability`], as for [`HeatingLimits`].
impl TryFrom<Capability> for StirringLimits {
    type Error = Capability;

    fn try_from(capability: Capability) -> Result<Self, Capability> {
        match capability {
            Capability::Stirring(limits) => Ok(limits),
            other => Err(other),
        }
    }
}

/// The state of one of a device's [capabilities](Capability), as the device reported it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CapabilityState {
    /// A [`HeatingState`].
    Heating(HeatingState),
    /// A [`StirringState`].
    Stirring(StirringState),
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;

    fn seconds(value: f64) -> Time {
        Time::from_seconds(value).expect("a time")
    }

    fn limits() -> CommsWatchdogLimits {
        CommsWatchdogLimits {
            timeout: Limits {
                min: seconds(20.0),
                max: seconds(1500.0),
                step: None,
            },
        }
    }

    #[test]
    fn watchdog_settings_keep_the_timeout_within_the_limits_and_the_refresh_below_it() {
        let settings = WatchdogSettings::new(seconds(30.0), Duration::from_secs(5), limits())
            .expect("30 s is within 20 s to 1500 s, and 5 s is shorter");
        assert_eq!(settings.timeout(), seconds(30.0));
        assert_eq!(settings.refresh(), Duration::from_secs(5));

        let error = WatchdogSettings::new(seconds(10.0), Duration::from_secs(5), limits())
            .expect_err("10 s is below 20 s");
        assert!(
            matches!(error, WatchdogSettingsError::Timeout(_)),
            "{error:?}"
        );
        assert_eq!(
            error.to_string(),
            "the watchdog's timeout: 10 s is outside 20 s to 1500 s"
        );

        for refresh in [
            Duration::ZERO,
            Duration::from_secs(30),
            Duration::from_secs(40),
        ] {
            let error = WatchdogSettings::new(seconds(30.0), refresh, limits())
                .expect_err("a refresh must be shorter than the timeout, and not zero");
            assert!(
                matches!(error, WatchdogSettingsError::Refresh { .. }),
                "{refresh:?} gave {error:?}"
            );
        }
    }
}
