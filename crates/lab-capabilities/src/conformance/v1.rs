//! The suites of every capability's version 1, and of its state.

use lab_quantities::{RotationalSpeed, Temperature};

use super::Harness;
use crate::heating::v1::{Heating, HeatingLimits, HeatingState};
use crate::stirring::v1::{Stirring, StirringLimits, StirringState};
use crate::{CapabilityError, Offered, Stateful};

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

#[cfg(test)]
mod tests {
    use lab_quantities::Limits;

    use super::super::tests::{
        FakeDevice, celsius, fake, lock, now, now_value, offered, rpm, temperature_limits,
    };
    use super::*;
    use crate::Limited;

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
                target: Limits {
                    min: rpm(0.0),
                    max: rpm(1500.0),
                    step: Some(rpm(1.0)),
                },
            }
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

    #[test]
    fn a_correct_device_passes_every_v1_suite() {
        let (mut device, mut harness) = offered();
        now(heating(&mut device, &mut harness));
        let (mut device, mut harness) = offered();
        now(stirring(&mut device, &mut harness));
        let (mut device, mut harness) = offered();
        now(heating_state(&mut device, &mut harness));
        let (mut device, mut harness) = offered();
        now(stirring_state(&mut device, &mut harness));
    }

    #[test]
    fn targets_off_the_limits_or_their_step_never_reach_the_device() {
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
}
