//! Lab capabilities: small async traits a device implements for each thing it can do, so code that needs a device asks
//! for the set of traits it uses, as in `D: Heating + Stirring`.
//!
//! Values are `lab_quantities` types ([`Temperature`], [`RotationalSpeed`], [`Time`]), and each capability reports its
//! [`Limits`]; an implementation checks a value against them before anything reaches its protocol client, so a value
//! out of range, or off the device's step, never reaches the device.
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

use std::error::Error;
use std::fmt;
use std::sync::Arc;

use lab_quantities::{
    LimitError, Limits, OffStep, OutOfRange, Quantity, RotationalSpeed, Temperature, Time,
};

#[cfg(any(test, feature = "conformance"))]
#[allow(
    clippy::expect_used,
    reason = "a suite is a test, and panics on the first check that fails"
)]
pub mod conformance;

/// Why a capability's command failed.
#[derive(Debug, Clone)]
pub enum CapabilityError {
    /// A value outside the device's limits; nothing was sent.
    OutOfRange(AnyOutOfRange),
    /// A value within the device's limits but finer than it can be set, as 80.5 °C for a device that takes whole
    /// degrees; nothing was sent.
    Resolution(AnyOffStep),
    /// The device could not be reached: the command timed out, or the connection is down.
    /// Whether the command took effect is unknown.
    Unavailable(String),
    /// The device answered something that makes no sense for the command.
    Device(String),
}

impl fmt::Display for CapabilityError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::OutOfRange(error) => error.fmt(f),
            Self::Resolution(error) => error.fmt(f),
            Self::Unavailable(detail) => write!(f, "device unavailable: {detail}"),
            Self::Device(detail) => write!(f, "device error: {detail}"),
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
/// The host arms it on every connect and re-arms it well within the timeout; it is not exposed to clients.
/// A device without one keeps doing what it was last told when the host goes silent, and does not implement this.
pub trait CommsWatchdog {
    /// The timeouts the watchdog accepts; a watchdog with a fixed timeout accepts only that one.
    fn timeout_limits(&self) -> Limits<Time>;

    /// Arms the watchdog with `timeout`, or re-arms it: the host must call this again within `timeout`.
    /// Fails with [`OutOfRange`](CapabilityError::OutOfRange), sending nothing, for a timeout outside
    /// [`timeout_limits`](Self::timeout_limits); a timeout finer than the device takes may be rounded down, since a
    /// shorter timeout is only ever safer.
    fn arm(&mut self, timeout: Time) -> impl Future<Output = Result<(), CapabilityError>> + Send;
}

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
/// [`Stirring`]; a state that needs no capability, such as a balance's weight, is valid for every device.
///
/// A device that cannot heat cannot report a heating state:
///
/// ```compile_fail,E0277
/// use lab_capabilities::{CapabilityError, HeatingState, Stateful};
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

impl<D: Heating> StateOf<D> for HeatingState {}

impl<D: Stirring> StateOf<D> for StirringState {}

/// What a [`Heating`] device reports about itself.
///
/// It does not say whether heating is on: not every device can report it, so that is for whoever commands it to know.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HeatingState {
    /// The target the device holds, whether or not it is heating.
    pub target: Temperature,
    /// The temperature the device regulates, as measured.
    pub temperature: Temperature,
}

/// What a [`Stirring`] device reports about itself.
///
/// It does not say whether stirring is on, as [`HeatingState`] does not for heating.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StirringState {
    /// The target speed the device holds, whether or not it is stirring.
    pub target: RotationalSpeed,
    /// The stirrer's speed, as measured.
    pub speed: RotationalSpeed,
}

/// One thing a device can do, with its limits: each variant is named after its trait.
///
/// A device lists only the capabilities it has, so that whoever reaches it through a type that hides its driver knows
/// what it can do, and within which limits, without asking the device.
/// A [`CommsWatchdog`] is not one: it keeps the device safe, and no client commands it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Capability {
    /// [`Heating`], with the targets it accepts.
    Heating(Limits<Temperature>),
    /// [`Stirring`], with the target speeds it accepts.
    Stirring(Limits<RotationalSpeed>),
}

/// The state of one of a device's [capabilities](Capability), as the device reported it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CapabilityState {
    /// A [`HeatingState`].
    Heating(HeatingState),
    /// A [`StirringState`].
    Stirring(StirringState),
}

/// Adds heat to bring a load up to a target temperature and hold it there; it cannot remove heat.
///
/// A target below the current temperature is accepted: the device stops adding heat and the load cools by itself, at
/// a rate the device does not control.
/// A target below the room is not: it could only mean "do not heat", which [`stop_heating`](Self::stop_heating) says,
/// so the lowest target is never below [`Temperature::STANDARD_AMBIENT`], and code that needs cooling finds out at once.
pub trait Heating {
    /// The targets the device accepts, from [`Temperature::STANDARD_AMBIENT`] up.
    fn temperature_limits(&self) -> Limits<Temperature>;

    /// Sets the target and starts heating towards it; heating already on moves to the new target.
    /// Fails, sending nothing, with [`OutOfRange`](CapabilityError::OutOfRange) for a target outside
    /// [`temperature_limits`](Self::temperature_limits), or [`Resolution`](CapabilityError::Resolution) for one off
    /// their step.
    /// If the device does not take the new target, the call fails, and heating that was on may carry on at the old one:
    /// whether to stop it is the caller's to decide.
    fn set_target_temperature(
        &mut self,
        target: Temperature,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Stops adding heat; the device keeps its target, which the next
    /// [`set_target_temperature`](Self::set_target_temperature) replaces.
    fn stop_heating(&mut self) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// The target the device holds, whether or not it is heating.
    fn target_temperature(
        &mut self,
    ) -> impl Future<Output = Result<Temperature, CapabilityError>> + Send;

    /// The temperature the device regulates, measured now.
    fn temperature(&mut self) -> impl Future<Output = Result<Temperature, CapabilityError>> + Send;
}

/// Turns a stirrer at a target speed.
pub trait Stirring {
    /// The target speeds the device accepts.
    fn speed_limits(&self) -> Limits<RotationalSpeed>;

    /// Sets the target speed and starts stirring at it; stirring already on moves to the new speed.
    /// Fails, sending nothing, with [`OutOfRange`](CapabilityError::OutOfRange) for a speed outside
    /// [`speed_limits`](Self::speed_limits), or [`Resolution`](CapabilityError::Resolution) for one off their step.
    /// If the device does not take the new target, the call fails, and stirring that was on may carry on at the old
    /// speed: whether to stop it is the caller's to decide.
    fn set_target_speed(
        &mut self,
        target: RotationalSpeed,
    ) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// Stops stirring; the device keeps its target speed, which the next
    /// [`set_target_speed`](Self::set_target_speed) replaces.
    fn stop_stirring(&mut self) -> impl Future<Output = Result<(), CapabilityError>> + Send;

    /// The target speed the device holds, whether or not it is stirring.
    fn target_speed(
        &mut self,
    ) -> impl Future<Output = Result<RotationalSpeed, CapabilityError>> + Send;

    /// The stirrer's speed, measured now.
    fn speed(&mut self) -> impl Future<Output = Result<RotationalSpeed, CapabilityError>> + Send;
}
