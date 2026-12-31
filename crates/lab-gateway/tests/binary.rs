//! The gateway's binary, as an operator runs it: configured by the environment, reporting on stderr.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

#[cfg(all(feature = "sim", feature = "cell-api"))]
mod common;

use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::time::Duration;

use lab_clock::Clock;
#[cfg(feature = "sim")]
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
#[cfg(feature = "sim")]
use tokio::process::ChildStderr;
use tokio::process::Command;

const ID: &str = "rct-1";

/// Generous real time for the gateway to start, or to report a change, so slow CI machines do not flake.
const EVENTUALLY: Duration = Duration::from_secs(10);

/// A cell with the RCT digital at `addr`, and `extra` after its device table.
fn cell(addr: &str, extra: &str) -> String {
    format!(
        "id = \"test\"\n[[device]]\nid = \"{ID}\"\nkind = \"ika_rct_digital\"\naddr = \"{addr}\"\nsensor = \"medium\"\n{extra}"
    )
}

/// Writes `text` to a file of its own for the test `name`, and returns its path.
fn cell_file(name: &str, text: &str) -> PathBuf {
    temporary_file(&format!("{name}.toml"), text)
}

/// Writes `text` to a file named `name`, of this test run's own, and returns its path.
fn temporary_file(name: &str, text: &str) -> PathBuf {
    let path = std::env::temp_dir().join(format!("lab-gateway-{}-{name}", std::process::id()));
    std::fs::write(&path, text).expect("the temporary directory is writable");
    path
}

/// The cell API's certificate and key for the test `name`, in files of their own, and the authority that signed them.
#[cfg(all(feature = "sim", feature = "cell-api"))]
struct CellApi {
    pki: common::Pki,
    certificate: String,
    key: String,
}

#[cfg(all(feature = "sim", feature = "cell-api"))]
impl CellApi {
    fn new(name: &str) -> Self {
        let pki = common::Pki::new(&["localhost"]);
        let path = |file: &str, text: &str| {
            let path = temporary_file(&format!("{name}-{file}"), text);
            path.to_str().expect("the path is UTF-8").to_owned()
        };
        Self {
            certificate: path("cert.pem", &pki.certificate),
            key: path("key.pem", &pki.key),
            pki,
        }
    }

    /// The gateway's settings for it, on a free port.
    fn vars(&self) -> [(&str, &str); 3] {
        [
            ("GATEWAY_TLS_CERT", &self.certificate),
            ("GATEWAY_TLS_KEY", &self.key),
            ("GATEWAY_CELL_API_PORT", "0"),
        ]
    }
}

/// The gateway, with `vars` set and nothing else of the test's environment that it reads.
fn gateway(vars: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lab-gateway"));
    command
        .env_remove("GATEWAY_CELL")
        .env_remove("GATEWAY_CLOCK")
        .env_remove("GATEWAY_TLS_CERT")
        .env_remove("GATEWAY_TLS_KEY")
        .env_remove("GATEWAY_CELL_API_ADDR")
        .env_remove("GATEWAY_CELL_API_PORT")
        .envs(vars.iter().copied())
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    command
}

/// Runs the gateway, which must fail to start, and returns its stderr.
async fn refused(vars: &[(&str, &str)]) -> String {
    let run = gateway(vars).output();
    let Output { status, stderr, .. } = Clock::real()
        .timeout(EVENTUALLY, run)
        .await
        .expect("the gateway exits")
        .expect("the gateway runs");
    assert!(!status.success(), "the gateway started");
    String::from_utf8(stderr).expect("stderr is UTF-8")
}

/// Reads stderr until a line is `line`, and fails on its end or after [`EVENTUALLY`].
#[cfg(feature = "sim")]
async fn expect_line(stderr: &mut Lines<BufReader<ChildStderr>>, line: &str) {
    line_starting(stderr, line, true).await;
}

/// Reads stderr until a line starts with `prefix`, or is it if `whole`, and returns the rest of that line; fails on
/// its end or after [`EVENTUALLY`].
#[cfg(feature = "sim")]
async fn line_starting(
    stderr: &mut Lines<BufReader<ChildStderr>>,
    prefix: &str,
    whole: bool,
) -> String {
    let found = async {
        while let Some(next) = stderr.next_line().await.expect("stderr reads") {
            if let Some(rest) = next.strip_prefix(prefix)
                && (rest.is_empty() || !whole)
            {
                return rest.to_owned();
            }
        }
        panic!("stderr ended before {prefix:?}");
    };
    Clock::real()
        .timeout(EVENTUALLY, found)
        .await
        .unwrap_or_else(|_| panic!("stderr never showed {prefix:?}"))
}

/// The simulator, with the RCT digital `ID`, on its own clock at the demo's speed, so an outage takes half a second of
/// real time; and the gateway's settings to run that device on that clock, for the test `name`.
#[cfg(feature = "sim")]
async fn simulated(name: &str) -> (labsim::Simulator, PathBuf, String) {
    use labsim::ika::rct_digital::RctDigitalSim;
    use labsim::{Device, Simulator};

    let clock = Clock::new(20.0).expect("the speed is valid");
    let device = Device::new(ID, 0, RctDigitalSim::default());
    let sim = Simulator::start(0, clock, vec![device])
        .await
        .expect("the simulator starts on free ports");
    let addr = sim
        .device_addr(ID)
        .expect("the device is hosted")
        .to_string();
    let path = cell_file(name, &cell(&addr, ""));
    let control = sim.control_addr().to_string();
    (sim, path, control)
}

/// Takes the RCT digital offline for `outage` of the simulator's time.
#[cfg(feature = "sim")]
fn take_offline(sim: &labsim::Simulator, outage: Duration) {
    use labsim::{Fault, FaultKind, Span};

    sim.control()
        .inject_fault(
            ID,
            Fault {
                kind: FaultKind::Offline,
                span: Span::For(outage),
            },
        )
        .expect("the device is hosted");
}

/// Confirms that the RCT digital is safe to start, as a person does after every start of the gateway.
#[cfg(all(feature = "sim", feature = "cell-api"))]
async fn confirm_safe(channel: tonic::transport::Channel) {
    use lab_gateway::servers::cell_api::proto::cell::v1::ConfirmSafeRequest;
    use lab_gateway::servers::cell_api::proto::cell::v1::cell_client::CellClient;

    CellClient::new(channel)
        .confirm_safe(ConfirmSafeRequest {
            device_id: ID.to_owned(),
        })
        .await
        .expect("the confirmation is taken");
}

/// The demo's run: the simulator on its own clock, the gateway on that clock, and an offline device that comes back.
#[cfg(feature = "sim")]
#[tokio::test]
async fn a_device_offline_for_10_s_is_reported_unavailable_and_back() {
    let (sim, path, control) = simulated("offline").await;
    let mut vars = vec![
        ("GATEWAY_CELL", path.to_str().expect("the path is UTF-8")),
        ("GATEWAY_CLOCK", &control),
    ];
    #[cfg(feature = "cell-api")]
    let api = CellApi::new("offline");
    #[cfg(feature = "cell-api")]
    vars.extend(api.vars());
    let mut child = gateway(&vars).spawn().expect("the gateway runs");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();

    expect_line(&mut stderr, "lab-gateway: cell test, speed 20").await;
    expect_line(
        &mut stderr,
        &format!("lab-gateway: device {ID} is available"),
    )
    .await;
    take_offline(&sim, Duration::from_secs(10));
    for availability in ["recovering", "unavailable", "available"] {
        expect_line(
            &mut stderr,
            &format!("lab-gateway: device {ID} is {availability}"),
        )
        .await;
    }
}

/// What a client on the network sees: the description over TLS, with the device's availability as it changes.
#[cfg(all(feature = "sim", feature = "cell-api"))]
#[tokio::test]
async fn the_gateway_serves_its_cell_s_description_over_tls() {
    use lab_gateway::servers::cell_api::proto::cell::v1::Availability;

    let (sim, path, control) = simulated("cell-api").await;
    let api = CellApi::new("cell-api");
    let mut vars = vec![
        ("GATEWAY_CELL", path.to_str().expect("the path is UTF-8")),
        ("GATEWAY_CLOCK", &control),
    ];
    vars.extend(api.vars());
    let mut child = gateway(&vars).spawn().expect("the gateway runs");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();
    let addr = line_starting(&mut stderr, "lab-gateway: cell API on ", false)
        .await
        .parse()
        .expect("the cell API's address");
    let tls = Some((api.pki.ca.as_str(), "localhost"));
    let available = format!("lab-gateway: device {ID} is available");
    expect_line(&mut stderr, &available).await;

    let cell = common::describe(addr, tls).await.expect("the description");
    assert_eq!(cell.id, "test");
    let ids: Vec<_> = cell
        .devices
        .iter()
        .map(|device| device.id.as_str())
        .collect();
    assert_eq!(ids, [ID]);
    assert_eq!(cell.devices[0].kind, "ika_rct_digital");
    assert_eq!(cell.devices[0].availability(), Availability::Available);

    take_offline(&sim, Duration::from_secs(10));
    expect_line(
        &mut stderr,
        &format!("lab-gateway: device {ID} is unavailable"),
    )
    .await;
    let cell = common::describe(addr, tls).await.expect("the description");
    assert_eq!(cell.devices[0].availability(), Availability::Unavailable);
}

/// What a client does to a device: heats and stirs it by its ID, reads it back, and stops it, all reaching the device.
#[cfg(all(feature = "sim", feature = "cell-api"))]
#[tokio::test]
async fn a_client_heats_and_stirs_a_device_by_its_id() {
    use lab_gateway::servers::cell_api::proto::heating::v1::heating_client::HeatingClient;
    use lab_gateway::servers::cell_api::proto::heating::v1::{
        GetHeatingStateRequest, SetTargetTemperatureRequest, StopHeatingRequest,
    };
    use lab_gateway::servers::cell_api::proto::stirring::v1::stirring_client::StirringClient;
    use lab_gateway::servers::cell_api::proto::stirring::v1::{
        GetStirringStateRequest, SetTargetSpeedRequest, StopStirringRequest,
    };

    let (sim, path, control) = simulated("commands").await;
    let api = CellApi::new("commands");
    let mut vars = vec![
        ("GATEWAY_CELL", path.to_str().expect("the path is UTF-8")),
        ("GATEWAY_CLOCK", &control),
    ];
    vars.extend(api.vars());
    let mut child = gateway(&vars).spawn().expect("the gateway runs");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();
    let addr = line_starting(&mut stderr, "lab-gateway: cell API on ", false)
        .await
        .parse()
        .expect("the cell API's address");
    expect_line(
        &mut stderr,
        &format!("lab-gateway: device {ID} is available"),
    )
    .await;
    let channel = common::connect(addr, Some((&api.pki.ca, "localhost")))
        .await
        .expect("the gateway answers");
    confirm_safe(channel.clone()).await;
    let mut heating = HeatingClient::new(channel.clone());
    let mut stirring = StirringClient::new(channel);
    let device_id = || ID.to_owned();
    let shows = |key: &str, value: &str| {
        let state = sim.control().state(ID).expect("the device is hosted");
        state.iter().any(|(k, v)| *k == key && v == value)
    };

    heating
        .set_target_temperature(SetTargetTemperatureRequest {
            device_id: device_id(),
            target_celsius: Some(60.0),
        })
        .await
        .expect("the target is set");
    stirring
        .set_target_speed(SetTargetSpeedRequest {
            device_id: device_id(),
            target_rpm: Some(300.0),
        })
        .await
        .expect("the speed is set");
    let read_back = async {
        loop {
            let heated = heating
                .get_heating_state(GetHeatingStateRequest {
                    device_id: device_id(),
                })
                .await
                .expect("the heating state")
                .into_inner();
            let stirred = stirring
                .get_stirring_state(GetStirringStateRequest {
                    device_id: device_id(),
                })
                .await
                .expect("the stirring state")
                .into_inner();
            if heated.target_celsius == 60.0 && stirred.target_rpm == 300.0 {
                break;
            }
            // The gateway reads the device once a poll, not after a command.
            Clock::real().sleep(Duration::from_millis(10)).await;
        }
    };
    Clock::real()
        .timeout(EVENTUALLY, read_back)
        .await
        .expect("both targets show in the state");
    assert!(shows("heating", "on") && shows("stirring", "on"));

    let too_hot = heating
        .set_target_temperature(SetTargetTemperatureRequest {
            device_id: device_id(),
            target_celsius: Some(400.0),
        })
        .await
        .expect_err("400 °C is above the limit");
    assert_eq!(too_hot.code(), tonic::Code::OutOfRange);

    heating
        .stop_heating(StopHeatingRequest {
            device_id: device_id(),
        })
        .await
        .expect("heating stops");
    stirring
        .stop_stirring(StopStirringRequest {
            device_id: device_id(),
        })
        .await
        .expect("stirring stops");
    // A stop has no reply, so it may still be on its way.
    let stopped = async {
        while !(shows("heating", "off") && shows("stirring", "off")) {
            Clock::real().sleep(Duration::from_millis(10)).await;
        }
    };
    Clock::real()
        .timeout(EVENTUALLY, stopped)
        .await
        .expect("the device stops");
}

/// A gateway that just started cannot know what happened to its devices meanwhile, so it starts none until a person
/// confirms it; reads work all along.
#[cfg(all(feature = "sim", feature = "cell-api"))]
#[tokio::test]
async fn after_the_gateway_starts_a_client_is_refused_a_start_until_a_person_confirms_the_device() {
    use lab_gateway::servers::cell_api::proto::heating::v1::heating_client::HeatingClient;
    use lab_gateway::servers::cell_api::proto::heating::v1::{
        GetHeatingStateRequest, SetTargetTemperatureRequest,
    };
    use tonic_types::StatusExt;

    let (sim, path, control) = simulated("confirm").await;
    let api = CellApi::new("confirm");
    let mut vars = vec![
        ("GATEWAY_CELL", path.to_str().expect("the path is UTF-8")),
        ("GATEWAY_CLOCK", &control),
    ];
    vars.extend(api.vars());
    let mut child = gateway(&vars).spawn().expect("the gateway runs");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();
    let addr = line_starting(&mut stderr, "lab-gateway: cell API on ", false)
        .await
        .parse()
        .expect("the cell API's address");
    expect_line(
        &mut stderr,
        &format!("lab-gateway: device {ID} is available"),
    )
    .await;
    let channel = common::connect(addr, Some((&api.pki.ca, "localhost")))
        .await
        .expect("the gateway answers");
    let cell = common::describe(addr, Some((&api.pki.ca, "localhost")))
        .await
        .expect("the description");
    assert!(cell.devices[0].needs_confirmation);

    let mut heating = HeatingClient::new(channel.clone());
    let target = || SetTargetTemperatureRequest {
        device_id: ID.to_owned(),
        target_celsius: Some(60.0),
    };
    let heats = || {
        let state = sim.control().state(ID).expect("the device is hosted");
        state.contains(&("heating", "on".to_owned()))
    };
    let status = heating
        .set_target_temperature(target())
        .await
        .expect_err("the start is refused");
    assert_eq!(status.code(), tonic::Code::FailedPrecondition);
    let details = status.get_error_details();
    let reason = details.error_info().map(|info| info.reason.as_str());
    assert_eq!(reason, Some("DEVICE_NEEDS_CONFIRMATION"));
    assert!(!heats(), "a refused start reached the device");
    heating
        .get_heating_state(GetHeatingStateRequest {
            device_id: ID.to_owned(),
        })
        .await
        .expect("the state is read");

    confirm_safe(channel).await;
    heating
        .set_target_temperature(target())
        .await
        .expect("the target is set once the device is confirmed");
    assert!(heats(), "the device does not heat");
}

/// An outage longer than the device's watchdog: it switched itself off, which it cannot report, so starting it must not
/// look accepted while the plate stays cold; confirming it lets starts through again.
#[cfg(all(feature = "sim", feature = "cell-api"))]
#[tokio::test]
async fn after_an_outage_past_the_watchdog_a_client_is_refused_a_start() {
    use lab_gateway::servers::cell_api::proto::heating::v1::SetTargetTemperatureRequest;
    use lab_gateway::servers::cell_api::proto::heating::v1::heating_client::HeatingClient;
    use tonic_types::StatusExt;

    let (sim, path, control) = simulated("tripped").await;
    let api = CellApi::new("tripped");
    let mut vars = vec![
        ("GATEWAY_CELL", path.to_str().expect("the path is UTF-8")),
        ("GATEWAY_CLOCK", &control),
    ];
    vars.extend(api.vars());
    let mut child = gateway(&vars).spawn().expect("the gateway runs");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();
    let addr = line_starting(&mut stderr, "lab-gateway: cell API on ", false)
        .await
        .parse()
        .expect("the cell API's address");
    let available = format!("lab-gateway: device {ID} is available");
    expect_line(&mut stderr, &available).await;
    let channel = common::connect(addr, Some((&api.pki.ca, "localhost")))
        .await
        .expect("the gateway answers");
    confirm_safe(channel.clone()).await;
    let mut heating = HeatingClient::new(channel.clone());
    let target = || SetTargetTemperatureRequest {
        device_id: ID.to_owned(),
        target_celsius: Some(60.0),
    };
    heating
        .set_target_temperature(target())
        .await
        .expect("the target is set");

    take_offline(&sim, Duration::from_secs(40));
    expect_line(
        &mut stderr,
        &format!("lab-gateway: device {ID} is unavailable"),
    )
    .await;
    expect_line(&mut stderr, &available).await;

    let result = heating.set_target_temperature(target()).await;
    let state = sim.control().state(ID).expect("the device is hosted");
    let Err(status) = result else {
        panic!("the target was accepted, and the device shows {state:?}");
    };
    assert_eq!(status.code(), tonic::Code::FailedPrecondition);
    let details = status.get_error_details();
    let reason = details.error_info().map(|info| info.reason.as_str());
    assert_eq!(reason, Some("DEVICE_NEEDS_CONFIRMATION"));
    assert!(
        state.contains(&("er02", "on".to_owned())),
        "the device did not trip: {state:?}"
    );

    confirm_safe(channel).await;
    heating
        .set_target_temperature(target())
        .await
        .expect("the target is set once the device is confirmed");
}

#[cfg(feature = "cell-api")]
#[tokio::test]
async fn without_a_certificate_the_gateway_does_not_start() {
    let path = cell_file("no-tls", &cell("127.0.0.1:9", ""));
    let stderr = refused(&[("GATEWAY_CELL", path.to_str().expect("the path is UTF-8"))]).await;
    assert!(stderr.contains("GATEWAY_TLS_CERT"), "{stderr}");
    assert!(stderr.contains("only over TLS"), "{stderr}");
}

#[tokio::test]
async fn a_watchdog_timeout_beyond_the_driver_s_limits_stops_startup_naming_the_device() {
    // Nothing listens there: the gateway must refuse the file before it connects.
    let path = cell_file(
        "timeout",
        &cell("127.0.0.1:9", "[device.watchdog]\ntimeout = 10\n"),
    );
    let stderr = refused(&[("GATEWAY_CELL", path.to_str().expect("the path is UTF-8"))]).await;
    assert!(stderr.contains(ID), "{stderr}");
    assert!(stderr.contains("timeout: 10 s is outside"), "{stderr}");
}

#[tokio::test]
async fn without_a_cell_the_gateway_does_not_start() {
    let stderr = refused(&[]).await;
    assert!(stderr.contains("GATEWAY_CELL"), "{stderr}");
}

/// A production build has no simulator, so it must not run on one's clock.
#[cfg(not(feature = "sim"))]
#[tokio::test]
async fn without_the_sim_feature_the_gateway_refuses_a_simulator_s_clock() {
    let path = cell_file("no-sim", &cell("127.0.0.1:9", ""));
    let stderr = refused(&[
        ("GATEWAY_CELL", path.to_str().expect("the path is UTF-8")),
        ("GATEWAY_CLOCK", "127.0.0.1:9"),
    ])
    .await;
    assert!(stderr.contains("without the sim feature"), "{stderr}");
}
