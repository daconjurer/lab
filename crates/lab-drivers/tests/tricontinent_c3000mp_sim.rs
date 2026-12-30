//! The C3000MP's client against the simulated pump, on one virtual clock: what the commands do on the pump, every fault
//! kind the simulator injects, and recovery on a new connection.
//!
//! These verify the device's requirements in `requirements/devices/tricontinent-c3000mp.md`.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use std::io::ErrorKind;
use std::time::Duration;

use common::Run;
use common::tricontinent_c3000mp::start;
use lab_device_specs::dt::{ErrorCode, Status};
use lab_device_specs::tricontinent::c3000mp::TOP_VELOCITY_WHILE_BUSY;
use lab_drivers::tricontinent::c3000mp::{C3000mpDeviceClient, C3000mpError};
use lab_transport::TransportError;
use labsim::tricontinent::c3000mp::{CONFIGURATION, FIRMWARE, Physics};
use labsim::{FaultKind, Span};

type PumpRun = Run<C3000mpDeviceClient>;

/// Every call's error after the transport closed its connection on a failure.
const CLOSED: C3000mpError =
    C3000mpError::Transport(TransportError::Disconnected(ErrorKind::NotConnected));

/// A valve slow enough that a turn is still under way when the next command arrives, even on a slow machine.
const SLOW_VALVE: Physics = Physics {
    valve_step: Duration::from_secs(10),
    blocked_at: None,
};

/// Waits for the pump behind `client` to be idle, without an error.
async fn idle(client: &mut C3000mpDeviceClient) {
    loop {
        let status = client.status().await.expect("the status reads");
        assert_eq!(status.error, None);
        if !status.busy {
            return;
        }
    }
}

/// Initialises the pump, through the port its valve is at, so nothing turns.
async fn initialise(client: &mut C3000mpDeviceClient) {
    client.initialise(0, 6, 1).await.expect("it initialises");
    idle(client).await;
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

/// Verifies: tricontinent_c3000mp.reads
#[tokio::test]
async fn reads_return_what_the_pump_holds() {
    let run = start(Physics::default()).await;
    let mut client = run.connect().await;
    assert_eq!(client.initialised().await, Ok(false));
    initialise(&mut client).await;
    assert_eq!(client.initialised().await, Ok(true));
    client.move_to(600, 6000).await.expect("the plunger moves");
    assert!(client.status().await.expect("the status reads").busy);
    idle(&mut client).await;
    client.turn_clockwise(3).await.expect("the valve turns");
    idle(&mut client).await;
    assert_eq!(client.position().await, Ok(600));
    assert_eq!(run.state("position"), "600");
    assert_eq!(client.port().await, Ok(3));
    assert_eq!(run.state("port"), "3");
    assert_eq!(client.firmware().await, Ok(FIRMWARE.into()));
    assert_eq!(client.configuration().await, Ok(CONFIGURATION.into()));
}

/// Verifies: tricontinent_c3000mp.writes
#[tokio::test]
async fn initialising_empties_the_syringe_through_the_output() {
    let run = start(Physics::default()).await;
    let mut client = run.connect().await;
    initialise(&mut client).await;
    client.move_to(600, 6000).await.expect("the plunger moves");
    idle(&mut client).await;
    client.initialise(0, 1, 2).await.expect("it initialises");
    idle(&mut client).await;
    assert_eq!(run.state("position"), "0");
    assert_eq!(run.state("port"), "2");
    assert_eq!(run.state("initialized"), "yes");
}

/// Verifies: tricontinent_c3000mp.writes
#[tokio::test]
async fn the_valve_turns_the_way_it_is_told() {
    let run = start(SLOW_VALVE).await;
    let mut client = run.connect().await;
    // One port on takes 10 s, and the other way round takes five, 50 s.
    let short_way = Duration::from_secs(30);

    let before = run.clock.now();
    client.turn_clockwise(2).await.expect("the valve turns");
    idle(&mut client).await;
    assert_eq!(run.state("port"), "2");
    assert!(run.clock.now() - before < short_way, "it went round");

    let before = run.clock.now();
    client
        .turn_counterclockwise(1)
        .await
        .expect("the valve turns back");
    idle(&mut client).await;
    assert_eq!(run.state("port"), "1");
    assert!(run.clock.now() - before < short_way, "it went round");
}

/// Verifies: tricontinent_c3000mp.writes
#[tokio::test]
async fn a_new_top_velocity_changes_the_move_under_way_only() {
    let run = start(Physics::default()).await;
    let mut client = run.connect().await;
    initialise(&mut client).await;

    // 60 s at 100, and 3 s at 2000.
    let before = run.clock.now();
    client.move_to(3000, 100).await.expect("the plunger moves");
    client
        .set_top_velocity(2000)
        .await
        .expect("the move speeds up");
    idle(&mut client).await;
    assert_eq!(run.state("position"), "3000");
    let elapsed = run.clock.now() - before;
    assert!(elapsed < Duration::from_secs(30), "took {elapsed:?}");

    // At rest it is accepted, and the next move still runs at its own velocity: 6 s at 1000, and 1 s at 6000.
    client.set_top_velocity(6000).await.expect("it is accepted");
    let before = run.clock.now();
    client.move_to(0, 1000).await.expect("the plunger moves");
    idle(&mut client).await;
    assert_eq!(run.state("position"), "0");
    let elapsed = run.clock.now() - before;
    assert!(elapsed >= Duration::from_secs(6), "took {elapsed:?}");
}

/// Verifies: tricontinent_c3000mp.writes
#[tokio::test]
async fn a_stop_halts_the_plunger() {
    let run = start(Physics::default()).await;
    let mut client = run.connect().await;
    initialise(&mut client).await;
    // 60 s, stopped after about one.
    client.move_to(3000, 100).await.expect("the plunger moves");
    run.clock.sleep(Duration::from_secs(1)).await;
    client.stop().await.expect("the plunger stops");
    idle(&mut client).await;
    let stopped = client.position().await.expect("the position reads");
    assert!(0 < stopped && stopped < 3000, "stopped at {stopped}");
    run.clock.sleep(Duration::from_secs(2)).await;
    assert_eq!(client.position().await, Ok(stopped));
}

/// Verifies: tricontinent_c3000mp.writes
#[tokio::test]
async fn a_stop_lets_a_turning_valve_finish() {
    let run = start(SLOW_VALVE).await;
    let mut client = run.connect().await;
    client.turn_clockwise(2).await.expect("the valve turns");
    client.stop().await.expect("the stop is accepted");
    assert!(client.status().await.expect("the status reads").busy);
    idle(&mut client).await;
    assert_eq!(run.state("port"), "2");
}

/// Verifies: tricontinent_c3000mp.out_of_range
#[tokio::test]
async fn the_pump_refuses_a_velocity_too_high_for_a_move_under_way() {
    let run = start(Physics::default()).await;
    let mut client = run.connect().await;
    initialise(&mut client).await;
    client.move_to(3000, 100).await.expect("the plunger moves");
    let above = TOP_VELOCITY_WHILE_BUSY.end() + 1;
    assert_eq!(
        client.set_top_velocity(above).await,
        Err(C3000mpError::Pump(ErrorCode::InvalidOperand))
    );
}

/// Verifies: tricontinent_c3000mp.returns_on_acceptance, tricontinent_c3000mp.initialise_clears_errors
#[tokio::test]
async fn an_overload_shows_after_the_move_was_accepted_until_the_pump_is_initialised() {
    let run = start(Physics {
        blocked_at: Some(1000),
        ..Physics::default()
    })
    .await;
    let mut client = run.connect().await;
    initialise(&mut client).await;

    // Blocked 10 s into the move, so the call returns before that.
    assert_eq!(client.move_to(1500, 200).await, Ok(()));
    let moving = Status {
        busy: true,
        error: None,
    };
    assert_eq!(client.status().await, Ok(moving));
    let overload = ErrorCode::PlungerOverload;
    let ended = loop {
        let status = client.status().await.expect("the status reads");
        if !status.busy {
            break status;
        }
    };
    assert_eq!(ended.error, Some(overload));
    assert_eq!(client.position().await, Err(C3000mpError::Pump(overload)));

    // Initialising clears it, and the pump moves again.
    initialise(&mut client).await;
    assert_eq!(client.move_to(1500, 6000).await, Ok(()));
    idle(&mut client).await;
    assert_eq!(client.position().await, Ok(1500));
}

/// Verifies: tricontinent_c3000mp.faults, tricontinent_c3000mp.new_connection
#[tokio::test]
async fn a_fault_that_closes_the_pumps_connection_fails_every_call_until_a_new_one() {
    let faults = [FaultKind::Drop, FaultKind::NoReply, FaultKind::Offline];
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
            _ => matches!(error, TransportError::Disconnected(_)),
        };
        assert!(expected, "{kind:?} gave {error:?}");
        // The old client is still held, and stays closed.
        let mut fresh = reconnect(&run).await;
        assert_eq!(fresh.position().await, Ok(0));
        assert_eq!(client.position().await, Err(CLOSED), "{kind:?}");
    }
}

/// Verifies: tricontinent_c3000mp.faults
#[tokio::test]
async fn a_junk_reply_fails_the_pump_call_and_the_connection_carries_on() {
    let run = start(Physics::default()).await;
    let mut client = run.connect().await;
    run.fault(FaultKind::Garbage, Span::Once);
    let result = client.position().await;
    assert!(
        matches!(
            result,
            Err(C3000mpError::Transport(TransportError::Malformed(_)))
        ),
        "{result:?}"
    );
    assert_eq!(client.position().await, Ok(0));
}
