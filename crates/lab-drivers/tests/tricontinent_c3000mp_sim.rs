//! The C3000MP's client against the simulated pump, on one virtual clock: what the commands do on the pump, every fault
//! kind the simulator injects, and recovery on a new connection.
//!
//! These verify the device's requirements in `requirements/devices/tricontinent-c3000mp.md`.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use std::time::Duration;

use common::Run;
use common::tricontinent_c3000mp::start;
use lab_drivers::tricontinent::c3000mp::{C3000mpDeviceClient, C3000mpError};
use lab_transport::TransportError;
use labsim::tricontinent::c3000mp::{CONFIGURATION, FIRMWARE, Physics};
use labsim::{FaultKind, Span};

type PumpRun = Run<C3000mpDeviceClient>;

/// Waits for the pump behind `client` to be idle.
async fn idle(client: &mut C3000mpDeviceClient) {
    while client.status().await.expect("the status reads").busy {}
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

/// Verifies: tricontinent_c3000mp.faults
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
