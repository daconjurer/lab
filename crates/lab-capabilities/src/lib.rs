//! Lab capabilities: small async traits a device implements for each thing it can do, so code that needs a device asks
//! for the set of traits it uses, as in `D: Heating + Stirring`.
//!
//! Every capability extends [`Device`], which holds what every device has: an identity and a connection.
//! Values carry their units ([`Celsius`], [`Rpm`]), and each capability reports its [`Limits`]; an implementation checks
//! a value against them before anything reaches its protocol client, so an out-of-range value never reaches the
//! device.
//!
//! A capability states what a device can do, so a device that cannot do something does not implement the trait:
//! [`Heating`] can only add heat, and a device that can also remove it (a chiller or a thermostat) will implement a
//! temperature control capability of its own, so code that needs cooling cannot be given a hotplate.
//! Likewise, only a device that reaches a safe state by itself when the host goes silent implements [`CommsWatchdog`].
//!
//! Each capability has a conformance suite (the `conformance` feature): a generic test any implementation must pass,
//! so different vendors' devices behave the same behind the same trait.
//!
//! Methods that talk to the device return futures that are [`Send`], so a device can be driven from a multi-threaded
//! runtime; an implementation writes them as plain `async fn`s.

#![warn(missing_docs)]

use std::fmt;
use std::time::Duration;

#[cfg(any(test, feature = "conformance"))]
pub mod conformance;
mod units;

pub use units::{Celsius, Limits, Quantity, Rpm};

/// Whether a device's connection can carry commands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionState {
    /// Commands reach the device.
    Connected,
    /// The connection failed, and every command fails with [`CapabilityError::Unavailable`] until the device is
    /// connected again.
    Disconnected,
}

/// Why a capability's command failed.
#[derive(Debug, Clone, PartialEq)]
pub enum CapabilityError {
    /// A value outside the device's limits; nothing was sent.
    OutOfRange {
        /// The value given.
        value: Quantity,
        /// The lowest value accepted.
        min: Quantity,
        /// The highest value accepted.
        max: Quantity,
    },
    /// The device could not be reached: the command timed out, or the connection is down.
    /// Whether the command took effect is unknown.
    Unavailable(String),
    /// The device answered something that makes no sense for the command.
    Device(String),
}

impl fmt::Display for CapabilityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange { value, min, max } => write!(f, "{value} is outside {min} to {max}"),
            Self::Unavailable(detail) => write!(f, "device unavailable: {detail}"),
            Self::Device(detail) => write!(f, "device error: {detail}"),
        }
    }
}

impl std::error::Error for CapabilityError {}

/// What every device has, whatever it can do: the supertrait of every capability.
pub trait Device {
    /// The device's identifier in its cell, from the cell's configuration.
    fn id(&self) -> &str;

    /// Whether the device's connection can carry commands.
    fn connection_state(&self) -> ConnectionState;
}

/// Reaches the device's own safe state when the host stops talking to it, so a crashed host or a cut link cannot leave
/// it running; what that state is (for a hotplate stirrer, heating and stirring off) is the device's.
///
/// The host arms it on every connect and re-arms it well within the timeout; it is not exposed to clients.
/// A device without one keeps doing what it was last told when the host goes silent, and does not implement this.
pub trait CommsWatchdog: Device {
    /// The timeouts the watchdog accepts; a watchdog with a fixed timeout accepts only that one.
    fn timeout_limits(&self) -> Limits<Duration>;

    /// Arms the watchdog with `timeout`, or re-arms it: the host must call this again within `timeout`.
    /// Fails with [`OutOfRange`](CapabilityError::OutOfRange), sending nothing, for a timeout outside
    /// [`timeout_limits`](Self::timeout_limits).
    fn arm(
        &mut self,
        timeout: Duration,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;
}

/// Adds heat to bring a load up to a target temperature and hold it there; it cannot remove heat.
///
/// A target below the current temperature is accepted: the device stops adding heat and the load cools by itself, at
/// a rate the device does not control.
pub trait Heating: Device {
    /// The targets the device accepts.
    fn temperature_limits(&self) -> Limits<Celsius>;

    /// Sets the target and starts heating towards it; heating already on moves to the new target.
    /// Fails with [`OutOfRange`](CapabilityError::OutOfRange), sending nothing, for a target outside
    /// [`temperature_limits`](Self::temperature_limits).
    fn set_target_temperature(
        &mut self,
        target: Celsius,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Stops adding heat; the device keeps its target, which the next
    /// [`set_target_temperature`](Self::set_target_temperature) replaces.
    fn stop_heating(&mut self) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// The target the device holds, whether or not it is heating.
    fn target_temperature(
        &mut self,
    ) -> impl Future<Output = Result<Celsius, CapabilityError>> + Send;

    /// The temperature the device regulates, measured now.
    fn temperature(&mut self) -> impl Future<Output = Result<Celsius, CapabilityError>> + Send;
}

/// Turns a stirrer at a target speed.
pub trait Stirring: Device {
    /// The target speeds the device accepts.
    fn speed_limits(&self) -> Limits<Rpm>;

    /// Sets the target speed and starts stirring at it; stirring already on moves to the new speed.
    /// Fails with [`OutOfRange`](CapabilityError::OutOfRange), sending nothing, for a speed outside
    /// [`speed_limits`](Self::speed_limits).
    fn set_target_speed(
        &mut self,
        target: Rpm,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Stops stirring; the device keeps its target speed, which the next
    /// [`set_target_speed`](Self::set_target_speed) replaces.
    fn stop_stirring(&mut self) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// The target speed the device holds, whether or not it is stirring.
    fn target_speed(&mut self) -> impl Future<Output = Result<Rpm, CapabilityError>> + Send;

    /// The stirrer's speed, measured now.
    fn speed(&mut self) -> impl Future<Output = Result<Rpm, CapabilityError>> + Send;
}
