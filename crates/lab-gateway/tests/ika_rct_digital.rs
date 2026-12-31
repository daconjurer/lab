//! The device actor with the RCT digital's driver, against the simulated RCT digital: what a holder of the device's
//! handle sees, and what reaches the device, through the faults a real connection has.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::time::Duration;

use lab_capabilities::conformance::{self, Harness};
use lab_capabilities::heating::v1::HeatingState;
use lab_capabilities::stirring::v1::StirringState;
use lab_capabilities::{CapabilityError, CapabilityState, WATCHDOG_MARGIN};
use lab_clock::Clock;
use lab_gateway::actor::{Availability, DeviceHandle, DeviceState, DeviceTask, HeatingHandle};
#[cfg(feature = "sim")]
use lab_gateway::clock::anchored_to;
use lab_gateway::config::CellConfig;
use lab_quantities::{RotationalSpeed, Temperature};
use labsim::ika::rct_digital::RctDigitalSim;
use labsim::{Device, Fault, FaultKind, Simulator, Span};

const ID: &str = "rct-1";

/// The fastest speed, which the driver's 2 s timeout still holds at: 100 ms of real time.
const SPEED: f64 = 20.0;

/// How late things may happen on the run's clock: 25 ms of real scheduling, as the drivers' simulator tests allow.
const SCHEDULING: Duration = Duration::from_millis(500);

/// Generous bound for things that must happen: 5 s of real time, so slow CI machines do not flake.
const EVENTUALLY: Duration = Duration::from_secs(100);

/// An outage the watchdog must not notice.
const OUTAGE: Duration = Duration::from_secs(10);

/// A simulated RCT digital and the gateway's handle to it, on one clock.
struct Run {
    clock: Clock,
    sim: Simulator,
    device: DeviceHandle,
    task: Option<DeviceTask>,
}

impl Run {
    /// Starts the simulator and the device's actor, from a `cell.toml`, waits until the device is available, and
    /// confirms that it is safe, as a person does after every start of the gateway.
    async fn start() -> Self {
        let clock = Clock::new(SPEED).expect("the test speed is valid");
        let device = Device::new(ID, 0, RctDigitalSim::default());
        let sim = Simulator::start(0, clock, vec![device])
            .await
            .expect("the simulator starts on free ports");
        let addr = sim.device_addr(ID).expect("the device is hosted");
        let cell = format!(
            "id = \"test\"\n[[device]]\nid = \"{ID}\"\nkind = \"ika_rct_digital\"\naddr = \"{addr}\"\nsensor = \"medium\""
        );
        let mut cell = CellConfig::from_toml(&cell).expect("the cell is valid");
        let (device, task) = cell
            .devices
            .remove(0)
            .spawn(clock)
            .expect("the demo cell's settings are valid");
        let run = Self {
            clock,
            sim,
            device,
            task: Some(task),
        };
        run.until(Availability::Available).await;
        run.device
            .confirm_safe()
            .await
            .expect("the confirmation is taken");
        run
    }

    /// Waits for the device to be `availability`.
    async fn until(&self, availability: Availability) -> DeviceState {
        let mut states = self.device.states();
        let reached = states.wait_for(|state| state.availability == availability);
        self.clock
            .timeout(EVENTUALLY, reached)
            .await
            .unwrap_or_else(|_| panic!("the device is never {availability}"))
            .expect("the actor runs")
            .clone()
    }

    fn heating(&self) -> HeatingHandle {
        self.device.heating().expect("the device can heat")
    }

    fn fault(&self, kind: FaultKind, span: Span) {
        self.sim
            .control()
            .inject_fault(ID, Fault { kind, span })
            .expect("the device is hosted");
    }

    /// Every command the device received, in order.
    fn actions(&self) -> Vec<String> {
        self.sim
            .control()
            .actions(ID)
            .expect("the device is hosted")
    }

    /// What the device shows for `key` in the simulator's `state`.
    fn shows(&self, key: &str) -> String {
        let state = self.sim.control().state(ID).expect("the device is hosted");
        let mut entries = state.into_iter();
        entries
            .find_map(|(k, value)| (k == key).then_some(value))
            .unwrap_or_else(|| panic!("the state has no {key}"))
    }

    /// How many connections the actor has made: it sets the operating mode on each.
    fn connections(&self) -> usize {
        self.actions().iter().filter(|a| *a == "SET_MODE_A").count()
    }
}

impl Harness for Run {
    /// Offline for longer than requests wait: a single dropped connection would be ridden out, or used up by a poll.
    async fn break_connection(&mut self) {
        self.fault(FaultKind::Offline, Span::For(EVENTUALLY));
    }

    async fn stay_silent(&mut self, duration: Duration) {
        self.clock.sleep(duration).await;
    }

    async fn watchdog_tripped(&mut self) -> bool {
        self.shows("er02") == "on"
    }
}

fn celsius(value: f64) -> Temperature {
    Temperature::from_celsius(value).expect("a temperature")
}

fn rpm(value: f64) -> RotationalSpeed {
    RotationalSpeed::from_rpm(value).expect("a speed")
}

/// The heating state in `state`, if it has one.
fn heating_state(state: &DeviceState) -> Option<HeatingState> {
    state.states.iter().find_map(|state| match state {
        CapabilityState::Heating(heating) => Some(*heating),
        CapabilityState::Stirring(_) => None,
    })
}

/// The stirring state in `state`, if it has one.
fn stirring_state(state: &DeviceState) -> Option<StirringState> {
    state.states.iter().find_map(|state| match state {
        CapabilityState::Stirring(stirring) => Some(*stirring),
        CapabilityState::Heating(_) => None,
    })
}

#[tokio::test]
async fn heating_through_the_handle_conforms() {
    let mut run = Run::start().await;
    conformance::v1::heating(&mut run.heating(), &mut run).await;
}

#[tokio::test]
async fn stirring_through_the_handle_conforms() {
    let mut run = Run::start().await;
    let mut stirring = run.device.stirring().expect("the device can stir");
    conformance::v1::stirring(&mut stirring, &mut run).await;
}

/// Verifies: device_actor.connect
#[tokio::test]
async fn connecting_sets_the_device_up_and_reads_it_back() {
    let run = Run::start().await;
    let actions = run.actions();
    assert_eq!(
        actions[..6],
        [
            "SET_MODE_A",
            "OUT_WD1@30",
            "IN_SP_1",
            "IN_PV_1",
            "IN_SP_4",
            "IN_PV_4"
        ]
    );
    let state = run.device.state();
    assert!(heating_state(&state).is_some() && stirring_state(&state).is_some());
}

/// Verifies: device_actor.whole_requests
#[tokio::test]
async fn a_command_is_never_interleaved_with_another_callers_or_a_poll() {
    let run = Run::start().await;
    let (mut first, mut second) = (run.heating(), run.heating());
    for target in 0..20 {
        let target = f64::from(target);
        let (a, b) = tokio::join!(
            first.set_target_temperature(celsius(40.0 + target)),
            second.set_target_temperature(celsius(80.0 + target)),
        );
        a.expect("the first caller's target is set");
        b.expect("the second caller's target is set");
    }
    let actions = run.actions();
    let setpoints = actions
        .iter()
        .enumerate()
        .filter(|(_, a)| a.starts_with("OUT_SP_1"));
    let mut seen = 0;
    for (i, setpoint) in setpoints {
        // The last start is sent without a reply, so the simulator may not have logged it yet.
        let after: Vec<_> = actions[i + 1..].iter().take(2).collect();
        assert!(
            ["IN_SP_1", "START_1"]
                .iter()
                .zip(&after)
                .all(|(e, a)| e == a),
            "{setpoint} was followed by {after:?}"
        );
        seen += 1;
    }
    assert_eq!(seen, 40);
}

/// A single lost reply or connection: no caller that reads sees an error, and the device never becomes unavailable.
async fn rides_out(fault: FaultKind) {
    let run = Run::start().await;
    let mut states = run.device.states();
    states.mark_unchanged();
    run.fault(fault, Span::Once);
    let ended = run.clock.now() + OUTAGE;
    let mut heating = run.heating();
    let mut unavailable = false;
    while run.clock.now() < ended {
        heating.temperature().await.expect("the read is answered");
        unavailable |= states.borrow_and_update().availability == Availability::Unavailable;
        run.clock.sleep(Duration::from_millis(200)).await;
    }
    assert!(!unavailable, "the device became unavailable");
    assert_eq!(run.connections(), 2, "the fault was not met");
}

/// Verifies: device_actor.recovering
#[tokio::test]
async fn a_dropped_connection_is_ridden_out() {
    rides_out(FaultKind::Drop).await;
}

/// Verifies: device_actor.recovering
#[tokio::test]
async fn a_lost_reply_is_ridden_out() {
    rides_out(FaultKind::NoReply).await;
}

/// An outage longer than requests wait: they fail, then the device comes back still heating, its watchdog not tripped.
async fn survives(fault: FaultKind) {
    let run = Run::start().await;
    let mut heating = run.heating();
    heating
        .set_target_temperature(celsius(60.0))
        .await
        .expect("the target is set");
    // The start has no reply, so it may still be on its way: a fault now would swallow it.
    heating.temperature().await.expect("the read is answered");
    assert_eq!(run.shows("heating"), "on");
    run.fault(fault, Span::For(OUTAGE));
    run.until(Availability::Recovering).await;
    let recovering = run.clock.now();
    let state = run.until(Availability::Unavailable).await;
    let waited = run.clock.now() - recovering;
    assert!(
        waited <= Duration::from_secs(5) + SCHEDULING,
        "unavailable only after {waited:?}"
    );
    assert_eq!(state.states, []);

    let asked = run.clock.now();
    let result = heating.set_target_temperature(celsius(80.0)).await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "got {result:?}"
    );
    let waited = run.clock.now() - asked;
    assert!(waited <= SCHEDULING, "refused only after {waited:?}");

    let state = run.until(Availability::Available).await;
    let target = heating_state(&state).expect("the heating reads").target;
    assert_eq!(target, celsius(60.0), "the refused target was not sent");
    assert_eq!(run.shows("er02"), "off", "the watchdog tripped");
    assert!(!state.needs_confirmation);
    assert_eq!(run.shows("heating"), "on");
}

/// Verifies: device_actor.refusal, device_actor.refused, device_actor.reconnect, device_actor.outage
#[tokio::test]
async fn an_offline_device_becomes_unavailable_and_comes_back() {
    survives(FaultKind::Offline).await;
}

/// Verifies: device_actor.refusal, device_actor.refused, device_actor.reconnect, device_actor.outage
#[tokio::test]
async fn a_silent_device_becomes_unavailable_and_comes_back() {
    survives(FaultKind::NoReply).await;
}

/// Verifies: device_actor.watchdog_ran_out, device_actor.start_refused
#[tokio::test]
async fn an_outage_that_trips_the_watchdog_is_noticed_although_the_device_cannot_report_it() {
    let run = Run::start().await;
    run.fault(FaultKind::Offline, Span::For(Duration::from_secs(40)));
    run.until(Availability::Unavailable).await;
    let state = run.until(Availability::Available).await;
    assert_eq!(run.shows("er02"), "on", "the watchdog did not trip");
    assert!(state.needs_confirmation);

    let mut stirring = run.device.stirring().expect("the device can stir");
    for result in [
        run.heating().set_target_temperature(celsius(60.0)).await,
        stirring.set_target_speed(rpm(300.0)).await,
    ] {
        assert!(
            matches!(result, Err(CapabilityError::NeedsConfirmation)),
            "got {result:?}"
        );
    }
    run.heating().stop_heating().await.expect("heating stops");
    stirring.stop_stirring().await.expect("stirring stops");
    let sent = run.actions();
    assert!(
        !sent
            .iter()
            .any(|a| a.starts_with("OUT_SP_") || a.starts_with("START_")),
        "a refused start reached the device: {sent:?}"
    );
}

/// Verifies: device_actor.garbled_replies
#[tokio::test]
async fn garbage_once_keeps_the_connection_and_garbage_for_long_drops_it() {
    let run = Run::start().await;
    run.fault(FaultKind::Garbage, Span::Once);
    run.clock.sleep(OUTAGE).await;
    assert_eq!(run.connections(), 1);
    assert_eq!(run.device.state().availability, Availability::Available);

    run.fault(FaultKind::Garbage, Span::For(OUTAGE));
    run.until(Availability::Recovering).await;
    run.until(Availability::Available).await;
    assert!(run.connections() > 1);
}

/// Verifies: device_actor.watchdog
#[tokio::test]
async fn without_its_actor_a_heating_device_goes_to_its_safe_state() {
    let mut run = Run::start().await;
    run.heating()
        .set_target_temperature(celsius(60.0))
        .await
        .expect("the target is set");
    run.task = None;
    let deadline = run.clock.now() + Duration::from_secs(30) + WATCHDOG_MARGIN + SCHEDULING;
    while run.shows("er02") == "off" {
        assert!(run.clock.now() < deadline, "the watchdog did not trip");
        run.clock.sleep(Duration::from_millis(200)).await;
    }
    assert_eq!(run.shows("heating"), "off");
}

#[cfg(feature = "sim")]
#[tokio::test]
async fn a_clock_anchored_to_the_simulator_agrees_with_its_timestamps() {
    let run = Run::start().await;
    let clock = anchored_to(&run.sim.control_addr().to_string())
        .await
        .expect("the simulator tells its time");
    assert_eq!(clock.speed(), SPEED);
    let (ours, theirs) = (clock.timestamp(), run.clock.timestamp());
    let apart = theirs
        .duration_since(ours)
        .unwrap_or_else(|ahead| ahead.duration());
    assert!(apart <= SCHEDULING, "the clocks are {apart:?} apart");
}

#[tokio::test]
async fn two_callers_command_heating_and_stirring_at_once() {
    let run = Run::start().await;
    let mut heating = run.heating();
    let mut stirring = run.device.stirring().expect("the device can stir");
    let (heated, stirred) = tokio::join!(
        heating.set_target_temperature(celsius(60.0)),
        stirring.set_target_speed(rpm(300.0)),
    );
    heated.expect("the temperature is set");
    stirred.expect("the speed is set");
    let reached = |state: &DeviceState| {
        heating_state(state).is_some_and(|h| h.target == celsius(60.0))
            && stirring_state(state).is_some_and(|s| s.target == rpm(300.0))
    };
    let mut states = run.device.states();
    run.clock
        .timeout(EVENTUALLY, states.wait_for(reached))
        .await
        .expect("a poll publishes the new targets")
        .expect("the actor runs");
}
