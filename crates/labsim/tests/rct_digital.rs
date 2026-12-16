//! The simulated RCT digital over real TCP, from a `labsim.toml`, through the driver's line transport.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::time::Duration;

use lab_clock::Clock;
use lab_device_specs::ika::rct_digital::FORMAT;
use lab_transport::line::LineTransport;
use labsim::Simulator;
use labsim::config::Config;

/// Long enough for a reply on localhost: 5 s on the run's clock, a quarter of a second at speed 20.
const TIMEOUT: Duration = Duration::from_secs(5);

/// Starts the sample configuration's RCT digital at speed 20 and connects to it.
async fn connect() -> (Simulator, LineTransport, Clock) {
    let config = Config::from_toml(
        "control_port = 0\nspeed = 20\n[[device]]\nid = \"rct-1\"\nkind = \"ika_rct_digital\"\nport = 0",
    )
    .expect("the config parses");
    let clock = Clock::new(config.speed).expect("speed 20 is valid");
    let sim = Simulator::start(config.control_port, clock, config.build_devices())
        .await
        .expect("the simulator starts on free ports");
    let addr = sim.device_addr("rct-1").expect("rct-1 is hosted");
    let transport = LineTransport::connect_tcp(addr, FORMAT, TIMEOUT, clock)
        .await
        .expect("the device port accepts a connection");
    (sim, transport, clock)
}

#[tokio::test]
async fn the_configured_kind_answers_its_name() {
    let (_sim, mut device, _clock) = connect().await;
    assert_eq!(
        device.request("IN_NAME", &[]).await,
        Ok("RCT digital".into())
    );
}

#[tokio::test]
async fn silence_past_the_watchdog_time_stops_the_stirrer_for_good() {
    let (_sim, mut device, clock) = connect().await;
    device
        .send("OUT_SP_4", &["600"])
        .await
        .expect("the setpoint is sent");
    device.send("START_4", &[]).await.expect("stirring starts");
    // 20 s on the run's clock: one second of real time at speed 20.
    assert_eq!(device.request("OUT_WD1@20", &[]).await, Ok("20".into()));
    clock.sleep(Duration::from_secs(4)).await;
    assert_eq!(device.request("IN_PV_4", &[]).await, Ok("600 4".into()));
    // Silent past the deadline, then long enough for the stirrer to slow to a stop.
    clock.sleep(Duration::from_secs(30)).await;
    assert_eq!(device.request("IN_PV_4", &[]).await, Ok("0 4".into()));
    // Er02: the stirrer does not start again.
    device
        .send("START_4", &[])
        .await
        .expect("the start is sent");
    clock.sleep(Duration::from_secs(4)).await;
    assert_eq!(device.request("IN_PV_4", &[]).await, Ok("0 4".into()));
}
