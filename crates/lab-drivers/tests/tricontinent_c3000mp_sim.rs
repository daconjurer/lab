//! The C3000MP's client and driver against the simulated pump, on one virtual clock: what the capabilities do on the
//! pump, every fault kind the simulator injects, and recovery on a new connection.
//!
//! These verify the device's requirements in `requirements/devices/tricontinent-c3000mp.md`; the capability traits'
//! contracts are the conformance suites'.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use std::time::Duration;

use common::Run;
use common::tricontinent_c3000mp::{CONFIG, driver, read, ready, start};
use lab_capabilities::CapabilityError;
use lab_capabilities::initialising::v1::{Initialising, InitialisingState};
use lab_capabilities::valve_positioning::v1::{ValvePositioning, ValvePositioningState};
use lab_capabilities::volume_control::v1::{VolumeControl, VolumeControlState};
use lab_device_specs::dt::Address;
use lab_device_specs::tricontinent::c3000mp::format;
use lab_drivers::tricontinent::c3000mp::{
    C3000mpConfig, C3000mpDeviceClient, C3000mpDriver, C3000mpError, Syringe,
};
use lab_quantities::{FlowRate, Volume};
use lab_transport::TransportError;
use labsim::tricontinent::c3000mp::{CONFIGURATION, FIRMWARE, Physics};
use labsim::{FaultKind, Span};

type PumpRun = Run<C3000mpDeviceClient>;

fn ml(value: f64) -> Volume {
    Volume::from_milliliters(value).expect("a volume")
}

fn ml_per_min(value: u16) -> FlowRate {
    FlowRate::from_whole_milliliters_per_minute(value)
}

async fn volume(pump: &mut C3000mpDriver) -> Result<VolumeControlState, CapabilityError> {
    read(pump).await
}

/// Waits for the pump behind `client` to be idle.
async fn idle(client: &mut C3000mpDeviceClient) {
    while client.status().await.expect("the status reads").busy {}
}

/// Waits for the pump to be idle and returns the volume it then holds, in mL.
async fn settled(pump: &mut C3000mpDriver) -> f64 {
    loop {
        let state = volume(pump).await.expect("the state reads");
        if !state.busy {
            return state.volume.as_milliliters();
        }
    }
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-6,
        "{actual} is not {expected}"
    );
}

/// The lines the pump received that make it do something: all but reports.
fn runs(run: &PumpRun) -> Vec<String> {
    let mut actions = run.actions();
    actions.retain(|line| line.ends_with('R'));
    actions
}

/// Connects once the device port is free again, after a fault closed the connection before.
async fn reconnect(run: &PumpRun) -> C3000mpDeviceClient {
    let start = run.clock.now();
    loop {
        if let Ok(mut client) = run.try_connect().await
            && client.status().await.is_ok()
        {
            return client;
        }
        assert!(
            run.clock.now() - start < run.eventually(),
            "never reconnected"
        );
        run.clock.sleep(Duration::from_millis(200)).await;
    }
}

/// The driver on a new connection, as [`reconnect`] makes it.
async fn reconnect_driver(run: &PumpRun) -> C3000mpDriver {
    C3000mpDriver::new(reconnect(run).await, CONFIG)
        .await
        .expect("the simulated pump is set up as configured")
}

/// Verifies: tricontinent_c3000mp.connecting_moves_nothing
#[tokio::test]
async fn connecting_only_reads() {
    let run = start(Physics::default()).await;
    let mut pump = driver(&run).await;
    let state: InitialisingState = read(&mut pump).await.expect("the state reads");
    assert_eq!(
        state,
        InitialisingState {
            initialised: false,
            busy: false
        }
    );
    assert_eq!(runs(&run), Vec::<String>::new());
    // It says so, rather than initialise by itself.
    let result = pump.move_to_volume(ml(1.0), ml_per_min(60)).await;
    assert!(
        matches!(&result, Err(CapabilityError::Device(why)) if why.contains("not initialized")),
        "{result:?}"
    );
}

/// Verifies: tricontinent_c3000mp.reads, tricontinent_c3000mp.writes
#[tokio::test]
async fn reads_return_what_the_pump_holds() {
    let run = start(Physics::default()).await;
    let mut client = run.connect().await;
    client.initialize(0, 1, 2).await.expect("it initialises");
    idle(&mut client).await;
    client.move_to(600, 6000).await.expect("the plunger moves");
    idle(&mut client).await;
    client.turn_clockwise(4).await.expect("the valve turns");
    idle(&mut client).await;
    client
        .turn_counterclockwise(3)
        .await
        .expect("the valve turns back");
    idle(&mut client).await;
    assert_eq!(client.initialized().await, Ok(true));
    assert_eq!(client.position().await, Ok(600));
    assert_eq!(run.state("position"), "600");
    assert_eq!(client.port().await, Ok(3));
    assert_eq!(run.state("port"), "3");
    assert_eq!(client.firmware().await, Ok(FIRMWARE.into()));
    assert_eq!(client.configuration().await, Ok(CONFIGURATION.into()));
}

/// Verifies: tricontinent_c3000mp.initialising
#[tokio::test]
async fn initialising_empties_the_syringe_into_the_waste() {
    let run = start(Physics::default()).await;
    let mut pump = ready(&run).await;
    pump.move_to_volume(ml(2.0), ml_per_min(90))
        .await
        .expect("the move starts");
    settled(&mut pump).await;
    pump.move_to_port(2).await.expect("the valve turns");
    settled(&mut pump).await;
    pump.initialise().await.expect("initialising starts");
    assert_close(settled(&mut pump).await, 0.0);
    assert_eq!(run.state("port"), CONFIG.waste.to_string());
}

/// Verifies: tricontinent_c3000mp.initialising
#[tokio::test]
async fn a_small_syringe_is_initialised_with_less_force() {
    for (syringe, line) in [
        (Syringe::Ul100, "/1N0Z2,1,6R"),
        (Syringe::Ul500, "/1N0Z1,1,6R"),
        (Syringe::Ml1, "/1N0Z0,1,6R"),
    ] {
        let run = start(Physics::default()).await;
        let config = C3000mpConfig { syringe, ..CONFIG };
        let mut pump = C3000mpDriver::new(run.connect().await, config)
            .await
            .expect("the pump is set up as configured");
        pump.initialise().await.expect("initialising starts");
        assert_eq!(runs(&run), [line]);
    }
}

/// Verifies: tricontinent_c3000mp.flow_rate
#[tokio::test]
async fn a_dispense_takes_the_time_its_flow_rate_says() {
    let run = start(Physics::default()).await;
    let mut pump = ready(&run).await;
    pump.move_to_volume(ml(2.5), ml_per_min(90))
        .await
        .expect("the syringe fills");
    assert_close(settled(&mut pump).await, 2.5);

    let before = run.clock.now();
    pump.move_to_volume(ml(0.0), ml_per_min(10))
        .await
        .expect("the dispense starts");
    assert_close(settled(&mut pump).await, 0.0);
    let took = run.clock.now() - before;
    // 2.5 mL at 10 mL/min.
    let expected = Duration::from_secs(15);
    assert!(
        took + run.scheduling() >= expected && took <= expected + 4 * run.scheduling(),
        "took {took:?}"
    );
    assert_eq!(
        runs(&run).last().map(String::as_str),
        Some("/1V200A0R"),
        "one line, with its own velocity"
    );
}

/// Verifies: tricontinent_c3000mp.volume_measured
#[tokio::test]
async fn a_move_stopped_part_way_reports_the_volume_really_held() {
    let run = start(Physics::default()).await;
    let mut pump = ready(&run).await;
    pump.move_to_volume(ml(5.0), ml_per_min(10))
        .await
        .expect("the move starts");
    run.clock.sleep(Duration::from_secs(10)).await;
    pump.stop_move().await.expect("the move stops");
    let held = settled(&mut pump).await;
    assert!(0.0 < held && held < 5.0, "holds {held}");
    let position: f64 = run.state("position").parse().expect("a position");
    assert_close(held, position * 5.0 / 3000.0);

    // From there, a move still ends at the volume it names, whatever the one before did.
    pump.move_to_volume(ml(1.0), ml_per_min(90))
        .await
        .expect("the move starts");
    assert_close(settled(&mut pump).await, 1.0);
}

/// Verifies: tricontinent_c3000mp.overload_reported, tricontinent_c3000mp.initialising
#[tokio::test]
async fn an_overload_during_a_move_is_reported_until_initialised() {
    let run = start(Physics {
        blocked_at: Some(1000),
        ..Physics::default()
    })
    .await;
    let mut pump = ready(&run).await;
    pump.move_to_volume(ml(5.0), ml_per_min(90))
        .await
        .expect("the move is accepted, since nothing blocks it yet");
    let error = loop {
        match volume(&mut pump).await {
            Ok(state) => assert!(state.busy, "the move ended without an error: {state:?}"),
            Err(error) => break error,
        }
    };
    let overload = |error: &CapabilityError| matches!(error, CapabilityError::Device(why) if why.contains("plunger overload"));
    assert!(overload(&error), "{error:?}");
    let valve: Result<ValvePositioningState, _> = read(&mut pump).await;
    let error = valve.expect_err("the overload is the whole pump's");
    assert!(overload(&error), "{error:?}");
    let state: InitialisingState = read(&mut pump).await.expect("the state reads");
    assert_eq!(
        state,
        InitialisingState {
            initialised: false,
            busy: false
        }
    );
    let result = pump.move_to_volume(ml(0.0), ml_per_min(90)).await;
    assert!(
        matches!(result, Err(CapabilityError::Device(_))),
        "{result:?}"
    );

    // A new connection can still be made, and the pump recovered on it.
    drop(pump);
    let mut pump = reconnect_driver(&run).await;
    pump.initialise().await.expect("initialising starts");
    assert_close(settled(&mut pump).await, 0.0);
    pump.move_to_volume(ml(5.0), ml_per_min(90))
        .await
        .expect("the pump moves again");
    assert_close(settled(&mut pump).await, 5.0);
}

/// Verifies: tricontinent_c3000mp.busy
#[tokio::test]
async fn a_busy_pump_refuses_every_other_move() {
    let run = start(Physics::default()).await;
    let mut pump = ready(&run).await;
    pump.move_to_volume(ml(5.0), ml_per_min(10))
        .await
        .expect("the move starts");
    for result in [
        pump.move_to_volume(ml(0.0), ml_per_min(90)).await,
        pump.move_to_port(2).await,
        pump.initialise().await,
    ] {
        assert!(matches!(result, Err(CapabilityError::Busy)), "{result:?}");
    }
    let state = volume(&mut pump).await.expect("the state reads");
    assert!(state.busy, "the first move goes on: {state:?}");
    assert_eq!(run.state("port"), CONFIG.waste.to_string());
}

/// Verifies: tricontinent_c3000mp.move_not_resent, tricontinent_c3000mp.new_connection
#[tokio::test]
async fn a_move_whose_reply_is_lost_is_not_sent_again() {
    let run = start(Physics::default()).await;
    let mut pump = ready(&run).await;
    let before = runs(&run).len();
    // The pump gets the move and starts it, and its reply comes too late.
    run.fault(FaultKind::Slow(run.timeout() * 2), Span::Once);
    let result = pump.move_to_volume(ml(2.5), ml_per_min(10)).await;
    assert!(
        matches!(result, Err(CapabilityError::Unavailable(_))),
        "{result:?}"
    );
    // The old driver is still held: its connection is closed.
    let mut fresh = reconnect_driver(&run).await;
    assert_eq!(runs(&run)[before..], ["/1V200A1500R"]);
    let state = volume(&mut fresh).await.expect("the state reads");
    assert!(state.busy, "the move goes on: {state:?}");
    assert_close(settled(&mut fresh).await, 2.5);
    // Asking for the same move again moves nothing.
    fresh
        .move_to_volume(ml(2.5), ml_per_min(10))
        .await
        .expect("the move is accepted");
    assert_close(settled(&mut fresh).await, 2.5);
    drop(pump);
}

/// Verifies: tricontinent_c3000mp.faults, tricontinent_c3000mp.new_connection
#[tokio::test]
async fn every_fault_fails_the_pump_call_and_a_new_connection_works() {
    let faults = [
        FaultKind::Drop,
        FaultKind::NoReply,
        FaultKind::Garbage,
        FaultKind::Offline,
    ];
    for kind in faults {
        let run = start(Physics::default()).await;
        let mut client = run.connect().await;
        let span = match kind {
            FaultKind::Offline => Span::For(Duration::from_secs(2)),
            _ => Span::Once,
        };
        run.fault(kind, span);
        let result = client.position().await;
        let Err(C3000mpError::Transport(error)) = result else {
            panic!("{kind:?} gave {result:?}");
        };
        let expected = match kind {
            FaultKind::NoReply => matches!(error, TransportError::Timeout),
            FaultKind::Garbage => matches!(error, TransportError::Malformed(_)),
            _ => matches!(error, TransportError::Disconnected(_)),
        };
        assert!(expected, "{kind:?} gave {error:?}");
        if kind == FaultKind::Garbage {
            // The connection carries on.
            assert_eq!(client.position().await, Ok(0));
            drop(client);
        }
        let mut fresh = reconnect(&run).await;
        assert_eq!(fresh.position().await, Ok(0));
    }
}

/// Verifies: tricontinent_c3000mp.calls_end
#[tokio::test]
async fn every_call_on_a_silent_pump_ends_within_the_timeout() {
    let calls = [
        "volume",
        "port",
        "initialised",
        "move_to_volume",
        "stop_move",
        "move_to_port",
        "initialise",
    ];
    for call in calls {
        let run = start(Physics::default()).await;
        let mut pump = driver(&run).await;
        run.fault(FaultKind::NoReply, Span::For(Duration::from_secs(3600)));
        let before = run.clock.now();
        let result = match call {
            "volume" => volume(&mut pump).await.map(drop),
            "port" => read::<ValvePositioningState>(&mut pump).await.map(drop),
            "initialised" => read::<InitialisingState>(&mut pump).await.map(drop),
            "move_to_volume" => pump.move_to_volume(ml(1.0), ml_per_min(60)).await,
            "stop_move" => pump.stop_move().await,
            "move_to_port" => pump.move_to_port(2).await,
            _ => pump.initialise().await,
        };
        let elapsed = run.clock.now() - before;
        assert!(
            matches!(result, Err(CapabilityError::Unavailable(_))),
            "{call} gave {result:?}"
        );
        // The gap the pump needs between two commands comes before the timeout starts.
        let gap = format(Address::FIRST).min_gap;
        assert!(
            elapsed <= run.timeout() + gap + run.scheduling(),
            "{call} failed after {elapsed:?}"
        );
    }
}
