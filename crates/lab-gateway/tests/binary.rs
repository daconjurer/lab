//! The gateway's binary, as an operator runs it: configured by the environment, reporting on stderr.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::time::Duration;

use lab_clock::Clock;
use tokio::io::{AsyncBufReadExt, BufReader, Lines};
use tokio::process::{ChildStderr, Command};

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
    let path = std::env::temp_dir().join(format!("lab-gateway-{}-{name}.toml", std::process::id()));
    std::fs::write(&path, text).expect("the temporary directory is writable");
    path
}

/// The gateway, with `vars` set and nothing else of the test's environment that it reads.
fn gateway(vars: &[(&str, &str)]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_lab-gateway"));
    command
        .env_remove("GATEWAY_CELL")
        .env_remove("GATEWAY_CLOCK")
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
async fn expect_line(stderr: &mut Lines<BufReader<ChildStderr>>, line: &str) {
    let found = async {
        while let Some(next) = stderr.next_line().await.expect("stderr reads") {
            if next == line {
                return;
            }
        }
        panic!("stderr ended before {line:?}");
    };
    Clock::real()
        .timeout(EVENTUALLY, found)
        .await
        .unwrap_or_else(|_| panic!("stderr never showed {line:?}"));
}

/// The demo's run: the simulator on its own clock, the gateway on that clock, and an offline device that comes back.
#[cfg(feature = "sim")]
#[tokio::test]
async fn a_device_offline_for_10_s_is_reported_unavailable_and_back() {
    use labsim::ika::rct_digital::RctDigitalSim;
    use labsim::{Device, Fault, FaultKind, Simulator, Span};

    // The demo's speed, so the outage takes half a second of real time.
    let clock = Clock::new(20.0).expect("the speed is valid");
    let device = Device::new(ID, 0, RctDigitalSim::default());
    let sim = Simulator::start(0, clock, vec![device])
        .await
        .expect("the simulator starts on free ports");
    let addr = sim
        .device_addr(ID)
        .expect("the device is hosted")
        .to_string();
    let path = cell_file("offline", &cell(&addr, ""));
    let control = sim.control_addr().to_string();
    let mut child = gateway(&[
        ("GATEWAY_CELL", path.to_str().expect("the path is UTF-8")),
        ("GATEWAY_CLOCK", &control),
    ])
    .spawn()
    .expect("the gateway runs");
    let mut stderr = BufReader::new(child.stderr.take().expect("stderr is piped")).lines();

    expect_line(&mut stderr, "lab-gateway: cell test, speed 20").await;
    expect_line(
        &mut stderr,
        &format!("lab-gateway: device {ID} is available"),
    )
    .await;
    sim.control()
        .inject_fault(
            ID,
            Fault {
                kind: FaultKind::Offline,
                span: Span::For(Duration::from_secs(10)),
            },
        )
        .expect("the device is hosted");
    for availability in ["recovering", "unavailable", "available"] {
        expect_line(
            &mut stderr,
            &format!("lab-gateway: device {ID} is {availability}"),
        )
        .await;
    }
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
