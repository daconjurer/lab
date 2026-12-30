//! The simulated C3000MP over real TCP, from a `labsim.toml`, through the driver's line transport.

use std::time::Duration;

use lab_clock::Clock;
use lab_device_specs::dt::{Address, Reply, Status};
use lab_device_specs::tricontinent::c3000mp::format;
use lab_transport::line::LineTransport;
use labsim::Simulator;
use labsim::config::Config;

/// Long enough for a reply on localhost: 5 s on the run's clock, a quarter of a second at speed 20.
const TIMEOUT: Duration = Duration::from_secs(5);

#[tokio::test]
async fn the_configured_kind_initializes_and_moves_over_tcp() {
    let config = Config::from_toml(
        "control_port = 0\nspeed = 20\n[[device]]\nid = \"pump-1\"\nkind = \"tricontinent_c3000mp\"\nport = 0",
    )
    .expect("the config parses");
    let clock = Clock::new(config.speed).expect("speed 20 is valid");
    let sim = Simulator::start(config.control_port, clock, config.build_devices())
        .await
        .expect("the simulator starts on free ports");
    let addr = sim.device_addr("pump-1").expect("pump-1 is hosted");
    let mut pump = LineTransport::connect_tcp(addr, format(Address::FIRST), TIMEOUT, clock)
        .await
        .expect("the device port accepts a connection");
    let idle = Status {
        busy: false,
        error: None,
    };
    let reply = |status, data: &str| {
        let data = data.into();
        Ok(Reply { status, data }.line())
    };

    assert_eq!(pump.request("Z0,6,1R", &[]).await, reply(idle, ""));
    // 60 s at full speed: long enough that the pump is still busy when asked, however slow the machine is.
    assert_eq!(pump.request("V100A3000R", &[]).await, reply(idle, ""));
    let busy = Status { busy: true, ..idle };
    assert_eq!(pump.request("Q", &[]).await, reply(busy, ""));
    clock.sleep(Duration::from_secs(61)).await;
    assert_eq!(pump.request("Q", &[]).await, reply(idle, ""));
    assert_eq!(pump.request("?", &[]).await, reply(idle, "3000"));
    let state = sim.control().state("pump-1").expect("the pump's state");
    assert!(state.contains(&("position", "3000".into())), "{state:?}");
}
