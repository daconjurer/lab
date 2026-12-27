//! Conformance suites: one generic test per capability and one per state, which every implementation must pass, so
//! different vendors' devices behave the same behind the same trait.
//!
//! A suite drives a device only through an [`Offered`], which holds it to its limits, plus a [`Harness`] the test
//! provides for what the traits cannot do or see: break the connection, let time pass, and tell whether the watchdog
//! tripped.
//! It checks the limits too, such as a heater's starting no lower than standard ambient, so a device type is offered
//! with the limits it declares ([`Offered::new`]).
//! For a driver, the harness is backed by the simulator's control port; here, by in-crate fakes.
//!
//! Each suite takes a fresh, connected device and leaves it disconnected (or, for the watchdog, tripped), so run each
//! on a device of its own.
//! A suite panics, as a test does, on the first check that fails.
//! Setpoints stay at the bottom and the middle of a device's limits, never at the top, in case a suite ever runs on
//! real hardware; the middle is on the limits' step, and half a step above it must be refused.

use std::time::Duration;

use lab_quantities::{RotationalSpeed, Temperature, Time};

use crate::heating::v1::{Heating, HeatingLimits, HeatingState};
use crate::stirring::v1::{Stirring, StirringLimits, StirringState};
use crate::{
    CapabilityError, CommsWatchdog, CommsWatchdogLimits, Offered, Stateful, WATCHDOG_MARGIN,
};

/// What a suite needs that the traits do not offer; the test provides it for the device under test.
pub trait Harness {
    /// Cuts the device off: its next command must fail with [`CapabilityError::Unavailable`].
    fn break_connection(&mut self) -> impl Future<Output = ()>;

    /// Lets `duration` pass without a command reaching the device.
    fn stay_silent(&mut self, duration: Duration) -> impl Future<Output = ()>;

    /// Whether the device's comms watchdog has tripped and brought it to its safe state.
    fn watchdog_tripped(&mut self) -> impl Future<Output = bool>;
}

/// The middle of `min..=max`, on whole numbers of `step` from `min` (of 1 without a step), in the quantity's unit.
fn middle(min: f64, max: f64, step: Option<f64>) -> f64 {
    let step = step.unwrap_or(1.0);
    min + ((max - min) / 2.0 / step).round() * step
}

/// Checks a [`Heating`] implementation: the lowest target is not below standard ambient, targets within limits are
/// set and read back, targets outside them or off their step are refused without reaching the device, stopping keeps the
/// target, and a lost connection is [`CapabilityError::Unavailable`].
pub async fn heating<D: Heating>(
    device: &mut Offered<HeatingLimits, D>,
    harness: &mut impl Harness,
) {
    let limits = device.limits().target;
    assert!(limits.min <= limits.max, "limits {limits} are empty");
    assert!(
        limits.min >= Temperature::STANDARD_AMBIENT,
        "limits {limits} start below standard ambient, {}, which a heater cannot hold",
        Temperature::STANDARD_AMBIENT
    );

    let celsius = Temperature::from_celsius;
    let (min, max) = (limits.min.as_celsius(), limits.max.as_celsius());
    let step = limits.step.map(|step| step.as_celsius());
    let middle =
        celsius(middle(min, max, step)).expect("the middle of the limits is a temperature");
    for target in [limits.min, middle] {
        device
            .set_target_temperature(target)
            .await
            .unwrap_or_else(|e| panic!("{target} is within {limits}, yet refused: {e}"));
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
            "{target} is outside {limits}, yet got {result:?}"
        );
        let read = device
            .target_temperature()
            .await
            .expect("the target reads back");
        assert_eq!(read, middle, "the refused {target} reached the device");
    }

    if let Some(step) = step {
        let target =
            celsius(middle.as_celsius() + step / 2.0).expect("half a step up is a temperature");
        let result = device.set_target_temperature(target).await;
        assert!(
            matches!(result, Err(CapabilityError::Resolution(_))),
            "{target} is off the step of {limits}, yet got {result:?}"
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
}

/// Checks the [`HeatingState`] of a device that is also [`Heating`]: it reports the target that was set, and a lost
/// connection is [`CapabilityError::Unavailable`].
pub async fn heating_state<D: Heating + Stateful<HeatingState>>(
    device: &mut Offered<HeatingLimits, D>,
    harness: &mut impl Harness,
) {
    // The middle, since a device may start at its lowest target.
    let limits = device.limits().target;
    let target = Temperature::from_celsius(middle(
        limits.min.as_celsius(),
        limits.max.as_celsius(),
        limits.step.map(|step| step.as_celsius()),
    ))
    .expect("the middle of the limits is a temperature");
    device
        .set_target_temperature(target)
        .await
        .expect("the target is set");
    // Only the target is compared: the measured value moves between two reads.
    let state = device.read_state().await.expect("the state reads");
    assert_eq!(
        state.target, target,
        "the state reports a target other than the one set"
    );

    harness.break_connection().await;
    let result = device.read_state().await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "a lost connection gave the state {result:?}"
    );
}

/// Checks a [`Stirring`] implementation: speeds within limits are set and read back, speeds outside them or off their
/// step are refused without reaching the device, stopping keeps the target, and a lost connection is
/// [`CapabilityError::Unavailable`].
pub async fn stirring<D: Stirring>(
    device: &mut Offered<StirringLimits, D>,
    harness: &mut impl Harness,
) {
    let limits = device.limits().target;
    assert!(limits.min <= limits.max, "limits {limits} are empty");

    let rpm = RotationalSpeed::from_rpm;
    let (min, max) = (limits.min.as_rpm(), limits.max.as_rpm());
    let step = limits.step.map(|step| step.as_rpm());
    let middle = rpm(middle(min, max, step)).expect("the middle of the limits is a speed");
    for target in [limits.min, middle] {
        device
            .set_target_speed(target)
            .await
            .unwrap_or_else(|e| panic!("{target} is within {limits}, yet refused: {e}"));
        let read = device.target_speed().await.expect("the target reads back");
        assert_eq!(read, target, "set {target}, read back {read}");
    }

    for target in [rpm(max + 1.0), rpm(min - 1.0)].into_iter().flatten() {
        let result = device.set_target_speed(target).await;
        assert!(
            matches!(result, Err(CapabilityError::OutOfRange(_))),
            "{target} is outside {limits}, yet got {result:?}"
        );
        let read = device.target_speed().await.expect("the target reads back");
        assert_eq!(read, middle, "the refused {target} reached the device");
    }

    if let Some(step) = step {
        let target = rpm(middle.as_rpm() + step / 2.0).expect("half a step up is a speed");
        let result = device.set_target_speed(target).await;
        assert!(
            matches!(result, Err(CapabilityError::Resolution(_))),
            "{target} is off the step of {limits}, yet got {result:?}"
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
}

/// Checks the [`StirringState`] of a device that is also [`Stirring`]: it reports the target that was set, and a lost
/// connection is [`CapabilityError::Unavailable`].
pub async fn stirring_state<D: Stirring + Stateful<StirringState>>(
    device: &mut Offered<StirringLimits, D>,
    harness: &mut impl Harness,
) {
    // The middle, since a device may start at its lowest target.
    let limits = device.limits().target;
    let target = RotationalSpeed::from_rpm(middle(
        limits.min.as_rpm(),
        limits.max.as_rpm(),
        limits.step.map(|step| step.as_rpm()),
    ))
    .expect("the middle of the limits is a speed");
    device
        .set_target_speed(target)
        .await
        .expect("the target is set");
    // Only the target is compared: the measured value moves between two reads.
    let state = device.read_state().await.expect("the state reads");
    assert_eq!(
        state.target, target,
        "the state reports a target other than the one set"
    );

    harness.break_connection().await;
    let result = device.read_state().await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "a lost connection gave the state {result:?}"
    );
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

    use lab_quantities::Limits;

    use super::*;
    use crate::Limited;

    /// A fake device's state, shared by the device and its harness.
    struct State {
        connected: bool,
        target_temperature: Temperature,
        target_speed: RotationalSpeed,
        /// The armed timeout and the silence since it was armed.
        armed: Option<(Duration, Duration)>,
        tripped: bool,
        /// A broken fake, to show the suites catch it: a watchdog that never trips.
        watchdog_never_trips: bool,
        /// A broken fake, to show the suites catch it: states whose target is not the one it holds.
        misreports_state: bool,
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
            min: Temperature::STANDARD_AMBIENT,
            max: celsius(310.0),
            step: Some(celsius(1.0)),
        }
    }

    fn speed_limits() -> Limits<RotationalSpeed> {
        Limits {
            min: rpm(0.0),
            max: rpm(1500.0),
            step: Some(rpm(1.0)),
        }
    }

    fn watchdog_limits() -> Limits<Time> {
        Limits {
            min: seconds(20.0),
            max: seconds(1500.0),
            step: None,
        }
    }

    fn fake() -> (FakeDevice, FakeHarness) {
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
    fn now(suite: impl Future<Output = ()>) {
        let poll = pin!(suite).poll(&mut Context::from_waker(Waker::noop()));
        assert!(poll.is_ready(), "a suite on a fake waited");
    }

    /// What a call on a fake returns: the fakes never wait, so it is ready on its first poll.
    fn now_value<T>(call: impl Future<Output = T>) -> T {
        match pin!(call).poll(&mut Context::from_waker(Waker::noop())) {
            std::task::Poll::Ready(value) => value,
            std::task::Poll::Pending => panic!("a call on a fake waited"),
        }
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
    }

    impl Limited<HeatingLimits> for FakeDevice {
        fn limits() -> HeatingLimits {
            HeatingLimits {
                target: temperature_limits(),
            }
        }
    }

    impl Limited<StirringLimits> for FakeDevice {
        fn limits() -> StirringLimits {
            StirringLimits {
                target: speed_limits(),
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

    impl Stateful<HeatingState> for FakeDevice {
        async fn read_state(&mut self) -> Result<HeatingState, CapabilityError> {
            let state = self.send()?;
            Ok(HeatingState {
                target: if state.misreports_state {
                    celsius(0.0)
                } else {
                    state.target_temperature
                },
                temperature: celsius(22.0),
            })
        }
    }

    impl Heating for FakeDevice {
        async fn set_target_temperature(
            &mut self,
            target: Temperature,
        ) -> Result<(), CapabilityError> {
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

    impl Stateful<StirringState> for FakeDevice {
        async fn read_state(&mut self) -> Result<StirringState, CapabilityError> {
            let state = self.send()?;
            Ok(StirringState {
                target: if state.misreports_state {
                    rpm(0.0)
                } else {
                    state.target_speed
                },
                speed: rpm(0.0),
            })
        }
    }

    impl Stirring for FakeDevice {
        async fn set_target_speed(
            &mut self,
            target: RotationalSpeed,
        ) -> Result<(), CapabilityError> {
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
    fn offered<L: crate::LimitsOf<FakeDevice> + Copy>() -> (Offered<L, FakeDevice>, FakeHarness)
    where
        FakeDevice: Limited<L>,
    {
        let (device, harness) = fake();
        (Offered::new(device), harness)
    }

    #[test]
    fn a_correct_device_passes_every_suite() {
        let (mut device, mut harness) = offered();
        now(heating(&mut device, &mut harness));
        let (mut device, mut harness) = offered();
        now(stirring(&mut device, &mut harness));
        let (mut device, mut harness) = offered();
        now(heating_state(&mut device, &mut harness));
        let (mut device, mut harness) = offered();
        now(stirring_state(&mut device, &mut harness));
        let (mut device, mut harness) = offered();
        now(watchdog(&mut device, &mut harness));
    }

    #[test]
    fn values_off_the_limits_or_their_step_never_reach_the_device() {
        let (mut device, harness) = offered::<HeatingLimits>();
        let state = &harness.0;
        for (target, refused) in [
            (311.0, "OutOfRange"),
            (24.0, "OutOfRange"),
            (80.5, "Resolution"),
        ] {
            let result = now_value(device.set_target_temperature(celsius(target)));
            let name = match result {
                Err(CapabilityError::OutOfRange(_)) => "OutOfRange",
                Err(CapabilityError::Resolution(_)) => "Resolution",
                _ => "something else",
            };
            assert_eq!(name, refused, "{target} °C gave {result:?}");
            assert_eq!(
                lock(state).target_temperature,
                celsius(0.0),
                "{target} °C reached the device"
            );
        }
        now_value(device.set_target_temperature(celsius(80.0)))
            .expect("80 °C is within the limits");
        assert_eq!(lock(state).target_temperature, celsius(80.0));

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
    #[should_panic(expected = "start below standard ambient")]
    fn the_heating_suite_catches_a_heater_whose_targets_start_below_the_room() {
        let (device, mut harness) = fake();
        let limits = HeatingLimits {
            target: Limits {
                min: celsius(0.0),
                ..temperature_limits()
            },
        };
        now(heating(
            &mut Offered::with_limits(limits, device),
            &mut harness,
        ));
    }

    #[test]
    #[should_panic(expected = "the state reports a target other than the one set")]
    fn the_heating_state_suite_catches_a_device_that_misreports_its_state() {
        let (mut device, mut harness) = offered();
        lock(&harness.0).misreports_state = true;
        now(heating_state(&mut device, &mut harness));
    }

    #[test]
    #[should_panic(expected = "the state reports a target other than the one set")]
    fn the_stirring_state_suite_catches_a_device_that_misreports_its_state() {
        let (mut device, mut harness) = offered();
        lock(&harness.0).misreports_state = true;
        now(stirring_state(&mut device, &mut harness));
    }

    #[test]
    #[should_panic(expected = "yet it did not trip")]
    fn the_watchdog_suite_catches_a_watchdog_that_never_trips() {
        let (mut device, mut harness) = offered();
        lock(&harness.0).watchdog_never_trips = true;
        now(watchdog(&mut device, &mut harness));
    }
}
