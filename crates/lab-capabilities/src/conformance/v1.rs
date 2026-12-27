//! The suites of every capability's version 1, and of its state.

use std::time::Duration;

use lab_quantities::{FlowRate, RotationalSpeed, Temperature, Volume};

use super::Harness;
use crate::heating::v1::{Heating, HeatingLimits, HeatingState};
use crate::initialising::v1::{Initialising, InitialisingState};
use crate::stirring::v1::{Stirring, StirringLimits, StirringState};
use crate::valve_positioning::v1::{
    ValvePositioning, ValvePositioningLimits, ValvePositioningState,
};
use crate::volume_control::v1::{VolumeControl, VolumeControlLimits, VolumeControlState};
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

/// How long past its volume over its rate a move to a volume may take, for the device to speed up and slow down.
const MOVE_MARGIN: Duration = Duration::from_secs(1);

/// How long the suite's moves of half the device's volume take, if its flow rates allow it.
const HALF_MOVE: Duration = Duration::from_secs(10);

/// How long a valve may take to turn.
const TURN_MARGIN: Duration = Duration::from_secs(5);

/// Checks a [`VolumeControl`] implementation and its [`VolumeControlState`]: a move takes the time its flow rate says and ends within
/// half a resolution of its volume, a second move meanwhile is [`CapabilityError::Busy`] and changes nothing, a stopped
/// move holds what it had moved, volumes and rates outside the limits are refused without reaching the device, and a
/// lost connection is [`CapabilityError::Unavailable`].
///
/// The device must be ready to move, so initialised if it needs it, with nothing connected that a move could harm.
pub async fn volume_control<D: VolumeControl + Stateful<VolumeControlState>>(
    device: &mut Offered<VolumeControlLimits, D>,
    harness: &mut impl Harness,
) {
    let limits = device.limits();
    let (volumes, rates) = (limits.volume, limits.rate);
    assert!(volumes.min < volumes.max, "volumes {volumes} are empty");
    assert!(rates.min <= rates.max, "flow rates {rates} are empty");

    let ml = |value| Volume::from_milliliters(value).expect("a volume");
    let ml_per_min = |value| FlowRate::from_milliliters_per_minute(value).expect("a flow rate");
    let (empty, full) = (volumes.min.as_milliliters(), volumes.max.as_milliliters());
    let resolution = limits.volume_resolution.as_milliliters();
    // Not on a step, unless the device has none: it must be rounded, not refused.
    let half = ml((empty + full) / 2.0 + resolution * 0.3);
    // Slow enough that the move to `half` can be read and stopped half way, whatever the size of the syringe.
    let rate = ml_per_min(
        ((half.as_milliliters() - empty) / HALF_MOVE.as_secs_f64() * 60.0).clamp(
            rates.min.as_milliliters_per_minute(),
            rates.max.as_milliliters_per_minute(),
        ),
    );
    let takes = |from: f64, to: f64| {
        let minutes = (to - from).abs() / rate.as_milliliters_per_minute();
        Duration::from_secs_f64(minutes * 60.0)
    };

    // From wherever the device is to empty, which no move takes longer than.
    device
        .move_to_volume(volumes.min, rate)
        .await
        .unwrap_or_else(|e| panic!("{} at {rate} was refused: {e}", volumes.min));
    harness.stay_silent(takes(empty, full) + MOVE_MARGIN).await;
    let state = device.read_state().await.expect("the state reads");
    assert_holds(state, volumes.min, limits.volume_resolution);

    for (volume, rate) in [
        (ml(full * 1.1), rate),
        (
            half,
            ml_per_min(rates.max.as_milliliters_per_minute() * 1.1),
        ),
    ] {
        let result = device.move_to_volume(volume, rate).await;
        assert!(
            matches!(result, Err(CapabilityError::OutOfRange(_))),
            "{volume} at {rate} is outside {volumes} at {rates}, yet got {result:?}"
        );
        let state = device.read_state().await.expect("the state reads");
        assert_holds(state, volumes.min, limits.volume_resolution);
    }

    let whole = takes(empty, half.as_milliliters());
    device
        .move_to_volume(half, rate)
        .await
        .unwrap_or_else(|e| panic!("{half} at {rate} was refused: {e}"));
    harness.stay_silent(whole / 2).await;
    let state = device.read_state().await.expect("the state reads");
    assert!(
        state.busy,
        "a move of {whole:?} was over after half of it: {state:?}"
    );
    let result = device.move_to_volume(volumes.min, rate).await;
    assert!(
        matches!(result, Err(CapabilityError::Busy)),
        "a second move during the first gave {result:?}"
    );

    device.stop_move().await.expect("the move stops");
    harness.stay_silent(MOVE_MARGIN).await;
    let stopped = device.read_state().await.expect("the state reads");
    assert!(!stopped.busy, "stopped, yet {stopped:?}");
    assert!(
        volumes.min < stopped.volume
            && stopped.volume.as_milliliters() < empty + (half.as_milliliters() - empty) * 0.75,
        "stopped half way to {half}, yet {stopped:?}"
    );
    harness.stay_silent(whole).await;
    let state = device.read_state().await.expect("the state reads");
    assert_eq!(state, stopped, "a stopped move went on");
    device
        .stop_move()
        .await
        .expect("a stop with nothing to stop is accepted");

    for volume in [half, volumes.min] {
        device
            .move_to_volume(volume, rate)
            .await
            .unwrap_or_else(|e| panic!("{volume} at {rate} was refused: {e}"));
        harness.stay_silent(whole + MOVE_MARGIN).await;
        let state = device.read_state().await.expect("the state reads");
        assert_holds(state, volume, limits.volume_resolution);
    }

    harness.break_connection().await;
    let result = device.read_state().await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "a lost connection gave the state {result:?}"
    );
}

/// Panics unless the device is at rest, within half a `resolution` of `volume`.
fn assert_holds(state: VolumeControlState, volume: Volume, resolution: Volume) {
    // A little over half, for the conversions between units.
    let tolerance = resolution.as_milliliters() * 0.501;
    let off = (state.volume.as_milliliters() - volume.as_milliliters()).abs();
    assert!(
        !state.busy && off <= tolerance,
        "expected {volume} held to within half of {resolution}, got {state:?}"
    );
}

/// Checks a [`ValvePositioning`] implementation and its [`ValvePositioningState`]: every port is reached and reported,
/// ports the valve does not have are refused without reaching the device, and a lost connection is
/// [`CapabilityError::Unavailable`].
///
/// The device must be ready to move, as for [`volume_control`].
pub async fn valve_positioning<D: ValvePositioning + Stateful<ValvePositioningState>>(
    device: &mut Offered<ValvePositioningLimits, D>,
    harness: &mut impl Harness,
) {
    let ports = device.limits().ports;
    assert!(ports > 0, "a valve without ports");
    for port in 1..=ports {
        device
            .move_to_port(port)
            .await
            .unwrap_or_else(|e| panic!("port {port} of {ports} was refused: {e}"));
        harness.stay_silent(TURN_MARGIN).await;
        let state = device.read_state().await.expect("the state reads");
        assert_eq!(state, ValvePositioningState { port, busy: false });
    }

    for port in [Some(0), ports.checked_add(1)].into_iter().flatten() {
        let result = device.move_to_port(port).await;
        assert!(
            matches!(result, Err(CapabilityError::NoSuchPort(_))),
            "port {port} of {ports} gave {result:?}"
        );
        let state = device.read_state().await.expect("the state reads");
        assert_eq!(
            state,
            ValvePositioningState {
                port: ports,
                busy: false
            },
            "the refused port {port} reached the device"
        );
    }

    harness.break_connection().await;
    let result = device.read_state().await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "a lost connection gave the state {result:?}"
    );
}

/// How long a device may take to initialise.
const INITIALISE_MARGIN: Duration = Duration::from_secs(60);

/// Checks an [`Initialising`] implementation and its [`InitialisingState`]: the device is initialised once it is no
/// longer busy, initialising again is accepted, and a lost connection is [`CapabilityError::Unavailable`].
///
/// Nothing may be connected that a move could harm.
pub async fn initialising<D: Initialising + Stateful<InitialisingState>>(
    device: &mut D,
    harness: &mut impl Harness,
) {
    for _ in 0..2 {
        device.initialise().await.expect("initialising starts");
        harness.stay_silent(INITIALISE_MARGIN).await;
        let state = device.read_state().await.expect("the state reads");
        assert_eq!(
            state,
            InitialisingState {
                initialised: true,
                busy: false
            }
        );
    }

    harness.break_connection().await;
    let result = device.read_state().await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "a lost connection gave the state {result:?}"
    );
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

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

    /// A way a pump can break the contract, to show the suites catch it.
    #[derive(Clone, Copy, PartialEq)]
    enum Fault {
        None,
        /// Moves at once, whatever the flow rate.
        Instant,
        /// Accepts a move during another.
        NeverBusy,
        /// Goes on after a stop.
        IgnoresStop,
        /// Reports the volume asked for, not the one held.
        ReportsTarget,
        /// Turns its valve to the first port only.
        StuckValve,
        /// Accepts to initialise, and does not.
        NeverInitialises,
    }

    /// A fake syringe pump and valve: 1 mL in 3000 steps, whose clock only the harness moves.
    struct Pump {
        fault: Fault,
        connected: bool,
        /// The plunger, in steps, and what it is moving to.
        steps: f64,
        target: f64,
        /// In steps per second.
        speed: f64,
        port: u8,
        initialised: bool,
    }

    const STEPS_PER_ML: f64 = 3000.0;

    struct FakePump(Arc<Mutex<Pump>>);
    struct PumpHarness(Arc<Mutex<Pump>>);

    impl FakePump {
        fn send(&self) -> Result<MutexGuard<'_, Pump>, CapabilityError> {
            let pump = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if pump.connected {
                Ok(pump)
            } else {
                Err(CapabilityError::Unavailable("disconnected".into()))
            }
        }
    }

    impl VolumeControl for FakePump {
        async fn move_to_volume(
            &mut self,
            volume: Volume,
            rate: FlowRate,
        ) -> Result<(), CapabilityError> {
            let mut pump = self.send()?;
            if pump.steps != pump.target && pump.fault != Fault::NeverBusy {
                return Err(CapabilityError::Busy);
            }
            pump.target = (volume.as_milliliters() * STEPS_PER_ML).round();
            pump.speed = rate.as_milliliters_per_minute() * STEPS_PER_ML / 60.0;
            if pump.fault == Fault::Instant {
                pump.steps = pump.target;
            }
            Ok(())
        }

        async fn stop_move(&mut self) -> Result<(), CapabilityError> {
            let mut pump = self.send()?;
            if pump.fault != Fault::IgnoresStop {
                pump.steps = pump.steps.round();
                pump.target = pump.steps;
            }
            Ok(())
        }
    }

    impl Stateful<VolumeControlState> for FakePump {
        async fn read_state(&mut self) -> Result<VolumeControlState, CapabilityError> {
            let pump = self.send()?;
            let steps = if pump.fault == Fault::ReportsTarget {
                pump.target + 1.0
            } else {
                pump.steps
            };
            Ok(VolumeControlState {
                volume: ml(steps / STEPS_PER_ML),
                busy: pump.steps != pump.target,
            })
        }
    }

    impl ValvePositioning for FakePump {
        async fn move_to_port(&mut self, port: u8) -> Result<(), CapabilityError> {
            let mut pump = self.send()?;
            if pump.fault != Fault::StuckValve {
                pump.port = port;
            }
            Ok(())
        }
    }

    impl Stateful<ValvePositioningState> for FakePump {
        async fn read_state(&mut self) -> Result<ValvePositioningState, CapabilityError> {
            let port = self.send()?.port;
            Ok(ValvePositioningState { port, busy: false })
        }
    }

    impl Initialising for FakePump {
        async fn initialise(&mut self) -> Result<(), CapabilityError> {
            let mut pump = self.send()?;
            pump.initialised = pump.fault != Fault::NeverInitialises;
            Ok(())
        }
    }

    impl Stateful<InitialisingState> for FakePump {
        async fn read_state(&mut self) -> Result<InitialisingState, CapabilityError> {
            let initialised = self.send()?.initialised;
            Ok(InitialisingState {
                initialised,
                busy: false,
            })
        }
    }

    impl Harness for PumpHarness {
        async fn break_connection(&mut self) {
            self.0
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .connected = false;
        }

        async fn stay_silent(&mut self, duration: Duration) {
            let mut pump = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            let reach = pump.speed * duration.as_secs_f64();
            pump.steps += (pump.target - pump.steps).clamp(-reach, reach);
        }

        async fn watchdog_tripped(&mut self) -> bool {
            false
        }
    }

    fn ml(value: f64) -> Volume {
        Volume::from_milliliters(value).expect("a volume")
    }

    fn ml_per_min(value: f64) -> FlowRate {
        FlowRate::from_milliliters_per_minute(value).expect("a flow rate")
    }

    /// What a configuration with a 1 mL syringe and a 6-port valve gives.
    fn volume_limits() -> VolumeControlLimits {
        VolumeControlLimits {
            volume: Limits {
                min: ml(0.0),
                max: ml(1.0),
                step: None,
            },
            rate: Limits {
                min: ml_per_min(0.01),
                max: ml_per_min(60.0),
                step: None,
            },
            volume_resolution: ml(1.0 / STEPS_PER_ML),
            rate_resolution: ml_per_min(0.01),
        }
    }

    fn pump(fault: Fault) -> (FakePump, PumpHarness) {
        let pump = Arc::new(Mutex::new(Pump {
            fault,
            connected: true,
            steps: 700.0,
            target: 700.0,
            speed: 0.0,
            port: 1,
            initialised: false,
        }));
        (FakePump(Arc::clone(&pump)), PumpHarness(pump))
    }

    fn volume_with(fault: Fault) {
        let (device, mut harness) = pump(fault);
        let mut device = Offered::with_limits(volume_limits(), device);
        now(volume_control(&mut device, &mut harness));
    }

    fn valve_with(fault: Fault) {
        let (device, mut harness) = pump(fault);
        let limits = ValvePositioningLimits { ports: 6 };
        let mut device = Offered::with_limits(limits, device);
        now(valve_positioning(&mut device, &mut harness));
    }

    fn initialising_with(fault: Fault) {
        let (mut device, mut harness) = pump(fault);
        now(initialising(&mut device, &mut harness));
    }

    #[test]
    fn a_correct_pump_passes_every_suite() {
        volume_with(Fault::None);
        valve_with(Fault::None);
        initialising_with(Fault::None);
    }

    #[test]
    #[should_panic(expected = "was over after half of it")]
    fn the_volume_control_suite_catches_a_pump_that_ignores_the_flow_rate() {
        volume_with(Fault::Instant);
    }

    #[test]
    #[should_panic(expected = "a second move during the first gave Ok")]
    fn the_volume_control_suite_catches_a_pump_that_takes_a_move_during_another() {
        volume_with(Fault::NeverBusy);
    }

    #[test]
    #[should_panic(expected = "stopped, yet")]
    fn the_volume_control_suite_catches_a_pump_that_does_not_stop() {
        volume_with(Fault::IgnoresStop);
    }

    #[test]
    #[should_panic(expected = "held to within half of")]
    fn the_volume_control_suite_catches_a_pump_that_misreports_its_volume() {
        volume_with(Fault::ReportsTarget);
    }

    #[test]
    #[should_panic(expected = "assertion `left == right` failed")]
    fn the_valve_suite_catches_a_valve_that_does_not_turn() {
        valve_with(Fault::StuckValve);
    }

    #[test]
    #[should_panic(expected = "assertion `left == right` failed")]
    fn the_initialising_suite_catches_a_pump_that_does_not_initialise() {
        initialising_with(Fault::NeverInitialises);
    }

    #[test]
    fn a_port_the_valve_does_not_have_is_refused_by_name() {
        let error = ValvePositioningLimits { ports: 6 }
            .check(7)
            .map_err(CapabilityError::from)
            .expect_err("a 6-port valve has no port 7");
        assert_eq!(error.to_string(), "port 7 is not one of 1 to 6");
    }
}
