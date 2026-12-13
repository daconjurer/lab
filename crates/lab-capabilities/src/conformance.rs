//! Conformance suites: one generic test per capability, which every implementation must pass, so different vendors'
//! devices behave the same behind the same trait.
//!
//! A suite drives a device only through its traits, plus a [`Harness`] the test provides for what the traits cannot
//! do or see: break the connection, let time pass, and tell whether the watchdog tripped.
//! For a driver, the harness is backed by the simulator's control port; here, by in-crate fakes.
//!
//! Each suite takes a fresh, connected device and leaves it disconnected (or, for the watchdog, tripped), so run each
//! on a device of its own.
//! A suite panics, as a test does, on the first check that fails.
//! Setpoints stay at the bottom and the middle of a device's limits, never at the top, in case a suite ever runs on
//! real hardware.

use std::time::Duration;

use lab_quantities::{RotationalSpeed, Temperature, Time};

use crate::{CapabilityError, CommsWatchdog, ConnectionState, Heating, Stirring};

/// What a suite needs that the traits do not offer; the test provides it for the device under test.
pub trait Harness {
    /// Cuts the device off: its next command must fail with [`CapabilityError::Unavailable`].
    fn break_connection(&mut self) -> impl Future<Output = ()>;

    /// Lets `duration` pass without a command reaching the device.
    fn stay_silent(&mut self, duration: Duration) -> impl Future<Output = ()>;

    /// Whether the device's comms watchdog has tripped and brought it to its safe state.
    fn watchdog_tripped(&mut self) -> impl Future<Output = bool>;
}

/// Checks a [`Heating`] implementation: targets within limits are set and read back, targets outside them are refused
/// without reaching the device, stopping keeps the target, and a lost connection is [`CapabilityError::Unavailable`].
pub async fn heating<D: Heating>(device: &mut D, harness: &mut impl Harness) {
    assert_eq!(device.connection_state(), ConnectionState::Connected);
    let limits = device.temperature_limits();
    assert!(limits.min <= limits.max, "limits {limits:?} are empty");

    let celsius = Temperature::from_celsius;
    let (min, max) = (limits.min.as_celsius(), limits.max.as_celsius());
    let middle =
        celsius(((min + max) / 2.0).round()).expect("the middle of the limits is a temperature");
    for target in [limits.min, middle] {
        device
            .set_target_temperature(target)
            .await
            .unwrap_or_else(|e| panic!("{target} is within {limits:?}, yet refused: {e}"));
        let read = device
            .target_temperature()
            .await
            .expect("the target reads back");
        assert_eq!(read, target, "set {target}, read back {read}");
    }

    for target in [celsius(max + 1.0), celsius(min - 1.0)]
        .into_iter()
        .flatten()
    {
        let result = device.set_target_temperature(target).await;
        assert!(
            matches!(result, Err(CapabilityError::OutOfRange(_))),
            "{target} is outside {limits:?}, yet got {result:?}"
        );
        let read = device
            .target_temperature()
            .await
            .expect("the target reads back");
        assert_eq!(read, middle, "the refused {target} reached the device");
    }

    device.temperature().await.expect("the temperature reads");
    device.stop_heating().await.expect("heating stops");
    let read = device
        .target_temperature()
        .await
        .expect("the target reads back");
    assert_eq!(read, middle, "stopping changed the target");

    harness.break_connection().await;
    let result = device.temperature().await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "a lost connection gave {result:?}"
    );
    assert_eq!(device.connection_state(), ConnectionState::Disconnected);
}

/// Checks a [`Stirring`] implementation: speeds within limits are set and read back, speeds outside them are refused
/// without reaching the device, stopping keeps the target, and a lost connection is [`CapabilityError::Unavailable`].
pub async fn stirring<D: Stirring>(device: &mut D, harness: &mut impl Harness) {
    assert_eq!(device.connection_state(), ConnectionState::Connected);
    let limits = device.speed_limits();
    assert!(limits.min <= limits.max, "limits {limits:?} are empty");

    let rpm = RotationalSpeed::from_rpm;
    let (min, max) = (limits.min.as_rpm(), limits.max.as_rpm());
    let middle = rpm(((min + max) / 2.0).round()).expect("the middle of the limits is a speed");
    for target in [limits.min, middle] {
        device
            .set_target_speed(target)
            .await
            .unwrap_or_else(|e| panic!("{target} is within {limits:?}, yet refused: {e}"));
        let read = device.target_speed().await.expect("the target reads back");
        assert_eq!(read, target, "set {target}, read back {read}");
    }

    for target in [rpm(max + 1.0), rpm(min - 1.0)].into_iter().flatten() {
        let result = device.set_target_speed(target).await;
        assert!(
            matches!(result, Err(CapabilityError::OutOfRange(_))),
            "{target} is outside {limits:?}, yet got {result:?}"
        );
        let read = device.target_speed().await.expect("the target reads back");
        assert_eq!(read, middle, "the refused {target} reached the device");
    }

    device.speed().await.expect("the speed reads");
    device.stop_stirring().await.expect("stirring stops");
    let read = device.target_speed().await.expect("the target reads back");
    assert_eq!(read, middle, "stopping changed the target");

    harness.break_connection().await;
    let result = device.speed().await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "a lost connection gave {result:?}"
    );
    assert_eq!(device.connection_state(), ConnectionState::Disconnected);
}

/// Checks a [`CommsWatchdog`] implementation: timeouts outside its limits are refused, re-arming in time keeps it
/// from tripping, and silence past the timeout trips it.
pub async fn watchdog<D: CommsWatchdog>(device: &mut D, harness: &mut impl Harness) {
    assert_eq!(device.connection_state(), ConnectionState::Connected);
    let limits = device.timeout_limits();
    assert!(limits.min <= limits.max, "limits {limits:?} are empty");

    let seconds = Time::from_seconds;
    let (min, max) = (limits.min.as_seconds(), limits.max.as_seconds());
    for timeout in [seconds(max + 1.0), seconds(min - 1.0)]
        .into_iter()
        .flatten()
    {
        let result = device.arm(timeout).await;
        assert!(
            matches!(result, Err(CapabilityError::OutOfRange(_))),
            "{timeout} is outside {limits:?}, yet got {result:?}"
        );
    }

    let timeout = Duration::try_from(limits.min).expect("the shortest timeout fits a Duration");
    let in_time = timeout * 3 / 4;
    for _ in 0..2 {
        device
            .arm(limits.min)
            .await
            .unwrap_or_else(|e| panic!("{} is within {limits:?}, yet refused: {e}", limits.min));
        harness.stay_silent(in_time).await;
    }
    assert!(
        !harness.watchdog_tripped().await,
        "re-armed every {in_time:?}, yet the {timeout:?} watchdog tripped"
    );

    harness.stay_silent(timeout / 2).await;
    assert!(
        harness.watchdog_tripped().await,
        "silent for {:?} past a {timeout:?} watchdog, yet it did not trip",
        in_time + timeout / 2
    );
}

#[cfg(test)]
mod tests {
    use std::pin::pin;
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
    use std::task::{Context, Waker};

    use lab_quantities::{Limits, Quantity};

    use super::*;
    use crate::Device;

    /// A fake device's state, shared by the device and its harness.
    struct State {
        connected: bool,
        target_temperature: Temperature,
        target_speed: RotationalSpeed,
        /// The armed timeout and the silence since it was armed.
        armed: Option<(Duration, Duration)>,
        tripped: bool,
        /// A broken fake, to show the suites catch it: sends values without checking them.
        skips_limits: bool,
        /// A broken fake, to show the suites catch it: a watchdog that never trips.
        watchdog_never_trips: bool,
    }

    struct FakeDevice(Arc<Mutex<State>>);
    struct FakeHarness(Arc<Mutex<State>>);

    fn celsius(value: f64) -> Temperature {
        Temperature::from_celsius(value).expect("a temperature")
    }

    fn rpm(value: f64) -> RotationalSpeed {
        RotationalSpeed::from_rpm(value).expect("a speed")
    }

    fn seconds(value: f64) -> Time {
        Time::from_seconds(value).expect("a time")
    }

    fn temperature_limits() -> Limits<Temperature> {
        Limits {
            min: celsius(0.0),
            max: celsius(310.0),
        }
    }

    fn speed_limits() -> Limits<RotationalSpeed> {
        Limits {
            min: rpm(0.0),
            max: rpm(1500.0),
        }
    }

    fn watchdog_limits() -> Limits<Time> {
        Limits {
            min: seconds(20.0),
            max: seconds(1500.0),
        }
    }

    fn fake() -> (FakeDevice, FakeHarness) {
        let state = Arc::new(Mutex::new(State {
            connected: true,
            target_temperature: celsius(0.0),
            target_speed: rpm(0.0),
            armed: None,
            tripped: false,
            skips_limits: false,
            watchdog_never_trips: false,
        }));
        (FakeDevice(Arc::clone(&state)), FakeHarness(state))
    }

    /// Runs a suite on a fake to the end: the fakes never wait, so a suite finishes on its first poll.
    fn now(suite: impl Future<Output = ()>) {
        let poll = pin!(suite).poll(&mut Context::from_waker(Waker::noop()));
        assert!(poll.is_ready(), "a suite on a fake waited");
    }

    fn lock(state: &Mutex<State>) -> MutexGuard<'_, State> {
        state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    impl FakeDevice {
        /// The state, as a command that reaches the device sees it.
        fn send(&self) -> Result<MutexGuard<'_, State>, CapabilityError> {
            let state = lock(&self.0);
            if state.connected {
                Ok(state)
            } else {
                Err(CapabilityError::Unavailable("disconnected".into()))
            }
        }

        fn check<Q: Quantity>(&self, limits: Limits<Q>, value: Q) -> Result<Q, CapabilityError> {
            if lock(&self.0).skips_limits {
                Ok(value)
            } else {
                Ok(limits.check(value)?)
            }
        }
    }

    impl Device for FakeDevice {
        fn id(&self) -> &str {
            "fake-1"
        }

        fn connection_state(&self) -> ConnectionState {
            if lock(&self.0).connected {
                ConnectionState::Connected
            } else {
                ConnectionState::Disconnected
            }
        }
    }

    impl CommsWatchdog for FakeDevice {
        fn timeout_limits(&self) -> Limits<Time> {
            watchdog_limits()
        }

        async fn arm(&mut self, timeout: Time) -> Result<(), CapabilityError> {
            let timeout = self.check(watchdog_limits(), timeout)?;
            let timeout = Duration::try_from(timeout).expect("a watchdog timeout fits a Duration");
            self.send()?.armed = Some((timeout, Duration::ZERO));
            Ok(())
        }
    }

    impl Heating for FakeDevice {
        fn temperature_limits(&self) -> Limits<Temperature> {
            temperature_limits()
        }

        async fn set_target_temperature(
            &mut self,
            target: Temperature,
        ) -> Result<(), CapabilityError> {
            let target = self.check(temperature_limits(), target)?;
            self.send()?.target_temperature = target;
            Ok(())
        }

        async fn stop_heating(&mut self) -> Result<(), CapabilityError> {
            self.send().map(drop)
        }

        async fn target_temperature(&mut self) -> Result<Temperature, CapabilityError> {
            Ok(self.send()?.target_temperature)
        }

        async fn temperature(&mut self) -> Result<Temperature, CapabilityError> {
            self.send().map(|_| celsius(22.0))
        }
    }

    impl Stirring for FakeDevice {
        fn speed_limits(&self) -> Limits<RotationalSpeed> {
            speed_limits()
        }

        async fn set_target_speed(
            &mut self,
            target: RotationalSpeed,
        ) -> Result<(), CapabilityError> {
            let target = self.check(speed_limits(), target)?;
            self.send()?.target_speed = target;
            Ok(())
        }

        async fn stop_stirring(&mut self) -> Result<(), CapabilityError> {
            self.send().map(drop)
        }

        async fn target_speed(&mut self) -> Result<RotationalSpeed, CapabilityError> {
            Ok(self.send()?.target_speed)
        }

        async fn speed(&mut self) -> Result<RotationalSpeed, CapabilityError> {
            self.send().map(|_| rpm(0.0))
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
        assert_eq!(error.to_string(), "400 °C is outside 0 °C to 310 °C");
    }

    #[test]
    fn a_correct_device_passes_every_suite() {
        let (mut device, mut harness) = fake();
        now(heating(&mut device, &mut harness));
        let (mut device, mut harness) = fake();
        now(stirring(&mut device, &mut harness));
        let (mut device, mut harness) = fake();
        now(watchdog(&mut device, &mut harness));
    }

    #[test]
    #[should_panic(expected = "is outside")]
    fn the_heating_suite_catches_a_device_that_skips_its_limits() {
        let (mut device, mut harness) = fake();
        lock(&device.0).skips_limits = true;
        now(heating(&mut device, &mut harness));
    }

    #[test]
    #[should_panic(expected = "is outside")]
    fn the_stirring_suite_catches_a_device_that_skips_its_limits() {
        let (mut device, mut harness) = fake();
        lock(&device.0).skips_limits = true;
        now(stirring(&mut device, &mut harness));
    }

    #[test]
    #[should_panic(expected = "is outside")]
    fn the_watchdog_suite_catches_a_device_that_skips_its_limits() {
        let (mut device, mut harness) = fake();
        lock(&device.0).skips_limits = true;
        now(watchdog(&mut device, &mut harness));
    }

    #[test]
    #[should_panic(expected = "yet it did not trip")]
    fn the_watchdog_suite_catches_a_watchdog_that_never_trips() {
        let (mut device, mut harness) = fake();
        lock(&device.0).watchdog_never_trips = true;
        now(watchdog(&mut device, &mut harness));
    }
}
