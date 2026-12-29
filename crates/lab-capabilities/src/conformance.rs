//! Conformance suites: one generic test per capability and one per state, which every implementation must pass, so
//! different vendors' devices behave the same behind the same trait.
//!
//! The suites of every capability's version 1 are in [`v1`]; a later version gets its own suites in a module beside it.
//! What is the same for every version is here: the [`Harness`], and the suite of the watchdog, which has no versions.
//!
//! A suite drives a device only through an [`Offered`], which holds it to its limits, plus a [`Harness`] the test
//! provides for what the traits cannot do or see: break the connection, let time pass, and tell whether the watchdog
//! tripped.
//! It checks the limits too, such as a heater's starting no lower than standard ambient, so a device type is offered
//! with the limits it declares ([`Offered::new`]), or with those of the configuration under test.
//! For a driver, the harness is backed by the simulator's control port; here, by in-crate fakes.
//!
//! Each suite takes a fresh, connected device and leaves it disconnected (or, for the watchdog, tripped), so run each
//! on a device of its own.
//! A suite panics, as a test does, on the first check that fails.
//! Setpoints stay at the bottom and the middle of a device's limits, never at the top, in case a suite ever runs on
//! real hardware; the middle is on the limits' step, and half a step above it must be refused.

use std::time::Duration;

use lab_quantities::Time;

use crate::{CapabilityError, CommsWatchdog, CommsWatchdogLimits, Offered, WATCHDOG_MARGIN};

pub mod v1;

/// What a suite needs that the traits do not offer; the test provides it for the device under test.
pub trait Harness {
    /// Cuts the device off: its next command must fail with [`CapabilityError::Unavailable`].
    fn break_connection(&mut self) -> impl Future<Output = ()>;

    /// Lets `duration` pass without a command reaching the device.
    fn stay_silent(&mut self, duration: Duration) -> impl Future<Output = ()>;

    /// Whether the device's comms watchdog has tripped and brought it to its safe state.
    fn watchdog_tripped(&mut self) -> impl Future<Output = bool>;
}

/// Checks a [`CommsWatchdog`] implementation: timeouts outside its limits are refused, re-arming in time keeps it
/// from tripping, and silence past the timeout trips it within [`WATCHDOG_MARGIN`].
pub async fn watchdog<D: CommsWatchdog>(
    device: &mut Offered<CommsWatchdogLimits, D>,
    harness: &mut impl Harness,
) {
    let limits = device.limits().timeout;
    assert!(limits.min <= limits.max, "limits {limits} are empty");

    let seconds = Time::from_seconds;
    let (min, max) = (limits.min.as_seconds(), limits.max.as_seconds());
    for timeout in [seconds(max + 1.0), seconds(min - 1.0)]
        .into_iter()
        .flatten()
    {
        let result = device.arm(timeout).await;
        assert!(
            matches!(result, Err(CapabilityError::OutOfRange(_))),
            "{timeout} is outside {limits}, yet got {result:?}"
        );
    }

    let timeout = Duration::try_from(limits.min).expect("the shortest timeout fits a Duration");
    let in_time = timeout * 3 / 4;
    for _ in 0..2 {
        device
            .arm(limits.min)
            .await
            .unwrap_or_else(|e| panic!("{} is within {limits}, yet refused: {e}", limits.min));
        harness.stay_silent(in_time).await;
    }
    assert!(
        !harness.watchdog_tripped().await,
        "re-armed every {in_time:?}, yet the {timeout:?} watchdog tripped"
    );

    let late = timeout - in_time + WATCHDOG_MARGIN;
    harness.stay_silent(late).await;
    assert!(
        harness.watchdog_tripped().await,
        "silent for {:?} on a {timeout:?} watchdog, yet it did not trip",
        in_time + late
    );
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::task::{Context, Waker};

    use lab_quantities::{Limits, RotationalSpeed, Temperature};

    use super::*;
    use crate::Limited;

    /// A fake device's state, shared by the device and its harness.
    pub(super) struct State {
        connected: bool,
        pub(super) target_temperature: Temperature,
        pub(super) target_speed: RotationalSpeed,
        /// The armed timeout and the silence since it was armed.
        armed: Option<(Duration, Duration)>,
        tripped: bool,
        /// A broken fake, to show the suites catch it: a watchdog that never trips.
        watchdog_never_trips: bool,
        /// A broken fake, to show the suites catch it: states whose target is not the one it holds.
        pub(super) misreports_state: bool,
    }

    pub(super) struct FakeDevice(Arc<Mutex<State>>);
    pub(super) struct FakeHarness(pub(super) Arc<Mutex<State>>);

    pub(super) fn celsius(value: f64) -> Temperature {
        Temperature::from_celsius(value).expect("a temperature")
    }

    pub(super) fn rpm(value: f64) -> RotationalSpeed {
        RotationalSpeed::from_rpm(value).expect("a speed")
    }

    fn seconds(value: f64) -> Time {
        Time::from_seconds(value).expect("a time")
    }

    pub(super) fn temperature_limits() -> Limits<Temperature> {
        Limits {
            min: Temperature::STANDARD_AMBIENT,
            max: celsius(310.0),
            step: Some(celsius(1.0)),
        }
    }

    fn watchdog_limits() -> Limits<Time> {
        Limits {
            min: seconds(20.0),
            max: seconds(1500.0),
            step: None,
        }
    }

    pub(super) fn fake() -> (FakeDevice, FakeHarness) {
        let state = Arc::new(Mutex::new(State {
            connected: true,
            target_temperature: celsius(0.0),
            target_speed: rpm(0.0),
            armed: None,
            tripped: false,
            watchdog_never_trips: false,
            misreports_state: false,
        }));
        (FakeDevice(Arc::clone(&state)), FakeHarness(state))
    }

    /// Runs a suite on a fake to the end: the fakes never wait, so a suite finishes on its first poll.
    pub(super) fn now(suite: impl Future<Output = ()>) {
        let poll = pin!(suite).poll(&mut Context::from_waker(Waker::noop()));
        assert!(poll.is_ready(), "a suite on a fake waited");
    }

    /// What a call on a fake returns: the fakes never wait, so it is ready on its first poll.
    pub(super) fn now_value<T>(call: impl Future<Output = T>) -> T {
        match pin!(call).poll(&mut Context::from_waker(Waker::noop())) {
            std::task::Poll::Ready(value) => value,
            std::task::Poll::Pending => panic!("a call on a fake waited"),
        }
    }

    pub(super) fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
        state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl FakeDevice {
        /// The state, as a command that reaches the device sees it.
        pub(super) fn send(&self) -> Result<MutexGuard<'_, State>, CapabilityError> {
            let state = lock(&self.0);
            if state.connected {
                Ok(state)
            } else {
                Err(CapabilityError::Unavailable("disconnected".into()))
            }
        }
    }

    impl Limited<CommsWatchdogLimits> for FakeDevice {
        fn limits() -> CommsWatchdogLimits {
            CommsWatchdogLimits {
                timeout: watchdog_limits(),
            }
        }
    }

    impl CommsWatchdog for FakeDevice {
        async fn arm(&mut self, timeout: Time) -> Result<(), CapabilityError> {
            let timeout = Duration::try_from(timeout).expect("a watchdog timeout fits a Duration");
            self.send()?.armed = Some((timeout, Duration::ZERO));
            Ok(())
        }
    }

    impl Harness for FakeHarness {
        async fn break_connection(&mut self) {
            lock(&self.0).connected = false;
        }

        async fn stay_silent(&mut self, duration: Duration) {
            let mut state = lock(&self.0);
            let Some((timeout, silence)) = state.armed else {
                return;
            };
            let silence = silence + duration;
            state.armed = Some((timeout, silence));
            state.tripped |= silence > timeout && !state.watchdog_never_trips;
        }

        async fn watchdog_tripped(&mut self) -> bool {
            lock(&self.0).tripped
        }
    }

    #[test]
    fn an_out_of_range_error_reads_back_as_its_quantity() {
        let error = CapabilityError::from(
            temperature_limits()
                .check(celsius(400.0))
                .expect_err("400 °C is above 310 °C"),
        );
        let CapabilityError::OutOfRange(any) = &error else {
            panic!("expected OutOfRange, got {error:?}");
        };
        let typed = any
            .downcast::<Temperature>()
            .expect("a temperature was refused");
        assert_eq!(typed.value, celsius(400.0));
        assert!(any.downcast::<RotationalSpeed>().is_none());
        assert_eq!(error.to_string(), "400 °C is outside 25 °C to 310 °C");
    }

    #[test]
    fn an_off_step_error_reads_back_as_its_quantity() {
        let error = CapabilityError::from(
            temperature_limits()
                .check(celsius(80.5))
                .expect_err("80.5 °C is off the 1 °C step"),
        );
        let CapabilityError::Resolution(any) = &error else {
            panic!("expected Resolution, got {error:?}");
        };
        let typed = any
            .downcast::<Temperature>()
            .expect("a temperature was refused");
        assert_eq!(typed.value, celsius(80.5));
        assert!(any.downcast::<RotationalSpeed>().is_none());
        assert_eq!(
            error.to_string(),
            "80.5 °C is not a whole number of 1 °C steps from 25 °C"
        );
    }

    /// A fake device, offered with the limits it declares, and its harness.
    pub(super) fn offered<L: crate::LimitsOf<FakeDevice> + Copy>()
    -> (Offered<L, FakeDevice>, FakeHarness)
    where
        FakeDevice: Limited<L>,
    {
        let (device, harness) = fake();
        (Offered::new(device), harness)
    }

    #[test]
    fn a_correct_device_passes_the_watchdog_suite() {
        let (mut device, mut harness) = offered();
        now(watchdog(&mut device, &mut harness));
    }

    #[test]
    fn a_timeout_off_the_limits_never_reaches_the_device() {
        let (mut device, _harness) = offered::<CommsWatchdogLimits>();
        let result = now_value(device.arm(seconds(19.0)));
        assert!(
            matches!(result, Err(CapabilityError::OutOfRange(_))),
            "{result:?}"
        );
        // A watchdog's limits have no step: a fractional timeout is the device's to round down.
        now_value(device.arm(seconds(20.5))).expect("20.5 s is within the limits");
    }

    #[test]
    #[should_panic(expected = "yet it did not trip")]
    fn the_watchdog_suite_catches_a_watchdog_that_never_trips() {
        let (mut device, mut harness) = offered();
        lock(&harness.0).watchdog_never_trips = true;
        now(watchdog(&mut device, &mut harness));
    }
}
