//! The RCT digital protocol client against the simulated RCT digital, on one virtual clock: every command, every fault
//! kind the simulator injects, and recovery on a new connection.
//!
//! These verify the device's requirements in `requirements/devices/ika-rct-digital.md`, which link to the transport's
//! they refine and the assumptions they rely on; the capability traits' contracts are the conformance suites'.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use std::io::ErrorKind;
use std::time::Duration;

use common::Run;
use common::ika_rct_digital::start;
use lab_capabilities::heating::v1::Heating;
use lab_capabilities::stirring::v1::Stirring;
use lab_capabilities::{CapabilityError, CommsWatchdog};
use lab_drivers::ika::rct_digital::{
    RctDigitalDeviceClient, RctDigitalDriver, RctDigitalError, TemperatureSensor,
};
use lab_quantities::{RotationalSpeed, Temperature, Time};
use lab_transport::TransportError;
use labsim::ika::rct_digital::NAME;
use labsim::{FaultKind, Span};

/// The error every call gives after the transport closed its connection on a failure.
const POISONED: RctDigitalError =
    RctDigitalError::Transport(TransportError::Disconnected(ErrorKind::NotConnected));

/// Reads the medium temperature on `client`, and how long the call took on the run's clock.
async fn timed_read(
    run: &Run<RctDigitalDeviceClient>,
    client: &mut RctDigitalDeviceClient,
) -> (Result<f64, RctDigitalError>, Duration) {
    let before = run.clock.now();
    let result = client.medium_temperature().await;
    (result, run.clock.now() - before)
}

/// The call failed within the timeout: no later than the timeout (the RCT digital's `min_gap` is zero), allowing for
/// the runtime's latency on the run's clock.
fn within_timeout(run: &Run<RctDigitalDeviceClient>, elapsed: Duration) {
    assert!(
        elapsed <= run.timeout() + run.scheduling(),
        "failed after {elapsed:?}"
    );
}

/// A call timed out: it waited the whole timeout, and no more than [`within_timeout`] allows.
fn timed_out(run: &Run<RctDigitalDeviceClient>, elapsed: Duration) {
    assert!(
        elapsed >= run.timeout(),
        "timed out early, after {elapsed:?}"
    );
    within_timeout(run, elapsed);
}

/// A new connection eventually works once the fault is over, while the old client is still held: the transport closed
/// its connection on the failure, so the device port, which serves one client at a time like a serial device server,
/// frees itself once it sees the close (for a slow reply, after the reply is due), and connecting succeeds from then on.
async fn reconnects(run: &Run<RctDigitalDeviceClient>, _old: &RctDigitalDeviceClient) {
    loop {
        if let Ok(mut fresh) = run.try_connect().await
            && fresh.name().await == Ok(NAME.to_owned())
        {
            return;
        }
        assert!(
            run.clock.now().since_start() < run.eventually(),
            "never reconnected"
        );
        run.clock.sleep(Duration::from_millis(200)).await;
    }
}

/// Verifies: ika_rct_digital.reads
#[tokio::test]
async fn reads_return_what_the_device_holds() {
    let run = start().await;
    let mut client = run.connect().await;
    client
        .set_temperature_setpoint(80)
        .await
        .expect("the setpoint is sent");
    client
        .set_speed_setpoint(500)
        .await
        .expect("the setpoint is sent");
    assert_eq!(client.name().await, Ok(NAME.to_owned()));
    assert_eq!(client.temperature_setpoint().await, Ok(80.0));
    assert_eq!(client.speed_setpoint().await, Ok(500.0));
    // Heating and stirring are off, so the temperatures and the speed hold still between the read and `state`.
    let medium = client
        .medium_temperature()
        .await
        .expect("the medium temperature is read");
    assert_eq!(format!("{medium:.2}"), run.state("medium"));
    let plate = client
        .plate_temperature()
        .await
        .expect("the plate temperature is read");
    assert_eq!(format!("{plate:.2}"), run.state("plate"));
    let speed = client.speed().await.expect("the speed is read");
    assert_eq!(format!("{speed:.0}"), run.state("speed"));
}

/// Verifies: ika_rct_digital.writes
#[tokio::test]
async fn writes_reach_the_device() {
    let run = start().await;
    let mut client = run.connect().await;
    client
        .set_temperature_setpoint(80)
        .await
        .expect("the setpoint is sent");
    assert_eq!(client.temperature_setpoint().await, Ok(80.0));
    client
        .set_speed_setpoint(500)
        .await
        .expect("the setpoint is sent");
    assert_eq!(client.speed_setpoint().await, Ok(500.0));
    for (on, write, key) in [
        (true, "heating", "heating"),
        (false, "heating", "heating"),
        (true, "stirring", "stirring"),
        (false, "stirring", "stirring"),
    ] {
        let sent = match (on, write) {
            (true, "heating") => client.start_heating().await,
            (false, "heating") => client.stop_heating().await,
            (true, _) => client.start_stirring().await,
            (false, _) => client.stop_stirring().await,
        };
        sent.expect("the command is sent");
        // A request after the write: the device has handled the write once it answers.
        client.name().await.expect("the device answers");
        assert_eq!(
            run.state(key),
            if on { "on" } else { "off" },
            "{write} on: {on}"
        );
    }
    client.set_mode_a().await.expect("the command is sent");
    client
        .arm_watchdog(60)
        .await
        .expect("the device echoes the watchdog's time");
    let actions = run.actions();
    assert!(
        actions.iter().any(|action| action == "SET_MODE_A"),
        "{actions:?}"
    );
    assert!(
        actions.iter().any(|action| action == "OUT_WD1@60"),
        "{actions:?}"
    );
}

/// Verifies: ika_rct_digital.faults, ika_rct_digital.new_connection
#[tokio::test]
async fn a_dropped_connection_fails_the_call_and_a_new_one_works() {
    let run = start().await;
    let mut client = run.connect().await;
    run.fault(FaultKind::Drop, Span::Once);
    let (result, elapsed) = timed_read(&run, &mut client).await;
    assert!(
        matches!(
            result,
            Err(RctDigitalError::Transport(TransportError::Disconnected(_)))
        ),
        "{result:?}"
    );
    within_timeout(&run, elapsed);
    assert_eq!(client.name().await, Err(POISONED));
    reconnects(&run, &client).await;
}

/// Verifies: ika_rct_digital.faults, ika_rct_digital.new_connection
#[tokio::test]
async fn no_reply_times_out_and_a_new_connection_works() {
    let run = start().await;
    let mut client = run.connect().await;
    run.fault(FaultKind::NoReply, Span::Once);
    let (result, elapsed) = timed_read(&run, &mut client).await;
    assert_eq!(
        result,
        Err(RctDigitalError::Transport(TransportError::Timeout))
    );
    timed_out(&run, elapsed);
    assert_eq!(client.name().await, Err(POISONED));
    reconnects(&run, &client).await;
}

/// Verifies: ika_rct_digital.faults, ika_rct_digital.new_connection
#[tokio::test]
async fn a_reply_after_the_timeout_times_out_and_a_new_connection_works() {
    let run = start().await;
    let mut client = run.connect().await;
    run.fault(FaultKind::Slow(2 * run.timeout()), Span::Once);
    let (result, elapsed) = timed_read(&run, &mut client).await;
    assert_eq!(
        result,
        Err(RctDigitalError::Transport(TransportError::Timeout))
    );
    timed_out(&run, elapsed);
    assert_eq!(client.name().await, Err(POISONED));
    reconnects(&run, &client).await;
}

/// A control for the one above: a slow reply within the timeout is a reply.
/// Verifies: ika_rct_digital.reads
#[tokio::test]
async fn a_reply_within_the_timeout_is_read() {
    let run = start().await;
    let mut client = run.connect().await;
    run.fault(FaultKind::Slow(run.timeout() / 2), Span::Once);
    let (result, _) = timed_read(&run, &mut client).await;
    let medium = result.expect("a reply within the timeout is read");
    assert_eq!(format!("{medium:.2}"), run.state("medium"));
}

/// Verifies: ika_rct_digital.faults
#[tokio::test]
async fn a_junk_reply_is_malformed_and_the_connection_carries_on() {
    let run = start().await;
    let mut client = run.connect().await;
    run.fault(FaultKind::Garbage, Span::Once);
    let (result, elapsed) = timed_read(&run, &mut client).await;
    assert!(
        matches!(
            result,
            Err(RctDigitalError::Transport(TransportError::Malformed(_)))
        ),
        "{result:?}"
    );
    within_timeout(&run, elapsed);
    assert_eq!(client.name().await, Ok(NAME.to_owned()));
}

/// Verifies: ika_rct_digital.faults, ika_rct_digital.new_connection
#[tokio::test]
async fn an_offline_device_refuses_connections_until_it_is_back() {
    let run = start().await;
    let mut client = run.connect().await;
    run.fault(FaultKind::Offline, Span::For(Duration::from_secs(10)));
    assert!(matches!(
        client.medium_temperature().await,
        Err(RctDigitalError::Transport(TransportError::Disconnected(_)))
    ));
    // The device port closes once the simulator sees the fault.
    loop {
        match run.try_connect().await {
            Err(RctDigitalError::Transport(TransportError::Disconnected(
                ErrorKind::ConnectionRefused,
            ))) => break,
            other => assert!(
                run.clock.now().since_start() < run.eventually(),
                "still accepting: {other:?}"
            ),
        }
        run.clock.sleep(Duration::from_millis(200)).await;
    }
    // A new connection works once it is back.
    loop {
        if let Ok(mut fresh) = run.try_connect().await
            && fresh.name().await == Ok(NAME.to_owned())
        {
            break;
        }
        assert!(
            run.clock.now().since_start() < run.eventually(),
            "still offline"
        );
        run.clock.sleep(Duration::from_millis(200)).await;
    }
}

/// The watchdog is the one write that waits for a reply, so a fault shows on its own call.
/// Verifies: ika_rct_digital.faults
#[tokio::test]
async fn arming_the_watchdog_fails_on_no_reply_and_on_a_junk_reply() {
    let run = start().await;
    let mut client = run.connect().await;
    run.fault(FaultKind::Garbage, Span::Once);
    assert!(matches!(
        client.arm_watchdog(60).await,
        Err(RctDigitalError::Transport(TransportError::Malformed(_)))
    ));
    client
        .arm_watchdog(60)
        .await
        .expect("the connection carries on after a junk reply");
    run.fault(FaultKind::NoReply, Span::Once);
    assert_eq!(
        client.arm_watchdog(60).await,
        Err(RctDigitalError::Transport(TransportError::Timeout))
    );
    assert_eq!(client.arm_watchdog(60).await, Err(POISONED));
}

/// Verifies: ika_rct_digital.unconfirmed_write
#[tokio::test]
async fn a_write_the_device_never_gets_still_succeeds() {
    let run = start().await;
    let mut client = run.connect().await;
    let before = client
        .temperature_setpoint()
        .await
        .expect("the setpoint is read");
    run.fault(FaultKind::NoReply, Span::Once);
    assert_eq!(client.set_temperature_setpoint(80).await, Ok(()));
    assert_eq!(
        client.temperature_setpoint().await,
        Ok(before),
        "the device did not apply it"
    );
}

/// Verifies: ika_rct_digital.unconfirmed_write
#[tokio::test]
async fn a_write_on_a_dropped_connection_succeeds_and_the_next_request_fails() {
    let run = start().await;
    let mut client = run.connect().await;
    run.fault(FaultKind::Drop, Span::Once);
    assert_eq!(client.set_temperature_setpoint(80).await, Ok(()));
    assert!(matches!(
        client.temperature_setpoint().await,
        Err(RctDigitalError::Transport(TransportError::Disconnected(_)))
    ));
}

/// Verifies: ika_rct_digital.temperature_held
#[tokio::test]
async fn a_temperature_the_device_did_not_take_fails_and_changes_nothing() {
    let run = start().await;
    let mut device = RctDigitalDriver::new(run.connect().await, TemperatureSensor::Plate);
    let celsius = Temperature::from_whole_celsius;

    // Heating off: it stays off.
    run.fault(FaultKind::NoReply, Span::Once);
    let result = device.set_target_temperature(celsius(80)).await;
    assert!(
        matches!(result, Err(CapabilityError::Device(_))),
        "{result:?}"
    );
    assert_eq!(run.state("heating"), "off");
    assert!(
        !run.actions().iter().any(|action| action == "START_1"),
        "nothing is started"
    );

    // Heating on: it carries on at the target the device holds, and nothing more is sent.
    device
        .set_target_temperature(celsius(200))
        .await
        .expect("heating starts at 200 °C");
    // A read after the start: the device has handled it once it answers.
    device
        .target_temperature()
        .await
        .expect("the target is read");
    assert_eq!(run.state("heating"), "on");
    let before = run.actions().len();
    run.fault(FaultKind::NoReply, Span::Once);
    let result = device.set_target_temperature(celsius(80)).await;
    assert!(
        matches!(result, Err(CapabilityError::Device(_))),
        "{result:?}"
    );
    assert_eq!(
        device
            .target_temperature()
            .await
            .expect("the target is read"),
        celsius(200)
    );
    assert_eq!(run.state("heating"), "on");
    starts_or_stops_nothing(&run.actions()[before..]);
}

/// Verifies: ika_rct_digital.speed_held
#[tokio::test]
async fn a_speed_the_device_did_not_take_fails_and_changes_nothing() {
    let run = start().await;
    let mut device = RctDigitalDriver::new(run.connect().await, TemperatureSensor::Medium);
    let rpm = RotationalSpeed::from_whole_rpm;

    // Stirring off: it stays off.
    run.fault(FaultKind::NoReply, Span::Once);
    let result = device.set_target_speed(rpm(500)).await;
    assert!(
        matches!(result, Err(CapabilityError::Device(_))),
        "{result:?}"
    );
    assert_eq!(run.state("stirring"), "off");
    assert!(
        !run.actions().iter().any(|action| action == "START_4"),
        "nothing is started"
    );

    // Stirring on: it carries on at the speed the device holds, and nothing more is sent.
    device
        .set_target_speed(rpm(800))
        .await
        .expect("stirring starts at 800 rpm");
    device.target_speed().await.expect("the target is read");
    assert_eq!(run.state("stirring"), "on");
    let before = run.actions().len();
    run.fault(FaultKind::NoReply, Span::Once);
    let result = device.set_target_speed(rpm(300)).await;
    assert!(
        matches!(result, Err(CapabilityError::Device(_))),
        "{result:?}"
    );
    assert_eq!(
        device.target_speed().await.expect("the target is read"),
        rpm(800)
    );
    assert_eq!(run.state("stirring"), "on");
    starts_or_stops_nothing(&run.actions()[before..]);
}

/// After a failed setpoint change, the driver sent no start and no stop: what was running carries on.
fn starts_or_stops_nothing(actions: &[String]) {
    assert!(
        !actions
            .iter()
            .any(|action| action.starts_with("START_") || action.starts_with("STOP_")),
        "{actions:?}"
    );
}

/// Verifies: ika_rct_digital.calls_end
#[tokio::test]
async fn every_call_on_a_silent_device_ends_within_the_timeout() {
    let run = start().await;
    run.fault(FaultKind::NoReply, Span::For(Duration::from_secs(3600)));
    let calls = [
        "temperature",
        "target_temperature",
        "set_target_temperature",
        "stop_heating",
        "speed",
        "target_speed",
        "set_target_speed",
        "stop_stirring",
        "arm",
    ];
    for call in calls {
        // A connection of its own, so each call meets the silence rather than a connection an earlier one closed.
        let client = loop {
            if let Ok(client) = run.try_connect().await {
                break client;
            }
            run.clock.sleep(Duration::from_millis(200)).await;
        };
        let mut device = RctDigitalDriver::new(client, TemperatureSensor::Medium);
        let before = run.clock.now();
        let result = match call {
            "temperature" => device.temperature().await.map(drop),
            "target_temperature" => device.target_temperature().await.map(drop),
            "set_target_temperature" => {
                let target = Temperature::from_whole_celsius(80);
                device.set_target_temperature(target).await
            }
            "stop_heating" => device.stop_heating().await,
            "speed" => device.speed().await.map(drop),
            "target_speed" => device.target_speed().await.map(drop),
            "set_target_speed" => {
                let target = RotationalSpeed::from_whole_rpm(500);
                device.set_target_speed(target).await
            }
            "stop_stirring" => device.stop_stirring().await,
            _ => {
                let timeout = Time::from_seconds(30.0).expect("a time");
                device.arm(timeout).await
            }
        };
        within_timeout(&run, run.clock.now() - before);
        if call.starts_with("stop_") {
            assert!(
                result.is_ok(),
                "{call} waits on no reply, yet gave {result:?}"
            );
        } else {
            assert!(
                matches!(result, Err(CapabilityError::Unavailable(_))),
                "{call} gave {result:?}"
            );
        }
    }
}
