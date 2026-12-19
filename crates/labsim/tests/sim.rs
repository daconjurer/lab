//! The simulator over real TCP: device ports, the control port and every fault kind.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::io::ErrorKind;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use lab_clock::{Clock, ClockTime};
use lab_transport::line::LineCodec;
use labsim::{Device, GARBAGE, SimDevice, Simulator, echo};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};

/// Long enough for a reply on localhost, short enough to keep the suite fast.
const REPLY_TIMEOUT: Duration = Duration::from_millis(100);
/// Generous bound for things that must happen, so slow CI machines do not flake.
const EVENTUALLY: Duration = Duration::from_secs(5);

/// A test device whose whole state is the last time it was stepped to: replies with that time in seconds, and `QUIET`
/// gets no reply, as some device commands do.
struct VirtualTime(ClockTime);

impl SimDevice for VirtualTime {
    type Request = String;
    type Reply = String;
    type Codec = LineCodec;

    fn codec(&self) -> LineCodec {
        LineCodec::device(echo::FORMAT)
    }

    fn step(&mut self, now: ClockTime) {
        self.0 = now;
    }

    fn handle(&mut self, command: String) -> Option<String> {
        (command != "QUIET").then(|| format!("{:.3}", self.0.since_start().as_secs_f64()))
    }

    fn state(&self) -> Vec<(&'static str, String)> {
        vec![("time", format!("{:.3}", self.0.since_start().as_secs_f64()))]
    }
}

/// Echoes every command but panics on `PANIC`: a model with a bug.
struct Buggy;

impl SimDevice for Buggy {
    type Request = String;
    type Reply = String;
    type Codec = LineCodec;

    fn codec(&self) -> LineCodec {
        LineCodec::device(echo::FORMAT)
    }

    fn step(&mut self, _now: ClockTime) {}

    fn handle(&mut self, command: String) -> Option<String> {
        assert_ne!(command, "PANIC", "a bug in the model, on purpose");
        Some(command)
    }
}

async fn start(speed: f64) -> Simulator {
    let clock = Clock::new(speed).expect("the test speed is valid");
    let device = Device::new("dev", 0, VirtualTime(ClockTime::START));
    Simulator::start(0, clock, vec![device])
        .await
        .expect("the simulator starts on free ports")
}

/// Real time, for the test's own waits.
fn real() -> Clock {
    Clock::real()
}

/// A line-based client, as a driver would use.
struct Client {
    /// Replies, read a line at a time.
    read: BufReader<OwnedReadHalf>,
    /// Commands, written with their line end.
    write: OwnedWriteHalf,
}

impl Client {
    async fn connect(addr: SocketAddr) -> Self {
        let (read, write) = TcpStream::connect(addr)
            .await
            .expect("the port accepts a connection")
            .into_split();
        Self {
            read: BufReader::new(read),
            write,
        }
    }

    async fn send(&mut self, line: &str) {
        self.write
            .write_all(format!("{line} \r\n").as_bytes())
            .await
            .expect("the command is written");
    }

    /// The next line as raw bytes, `None` if nothing arrives within `wait`, empty on EOF.
    async fn read_bytes(&mut self, wait: Duration) -> Option<Vec<u8>> {
        let mut line = Vec::new();
        match real()
            .timeout(wait, self.read.read_until(b'\n', &mut line))
            .await
        {
            Ok(Ok(_)) => Some(line),
            Ok(Err(e)) if e.kind() == ErrorKind::ConnectionReset => Some(Vec::new()),
            Ok(Err(e)) => panic!("{e}"),
            Err(_) => None,
        }
    }

    async fn read_line(&mut self, wait: Duration) -> Option<String> {
        let bytes = self.read_bytes(wait).await?;
        Some(String::from_utf8(bytes).expect("the reply is UTF-8"))
    }

    async fn request(&mut self, line: &str) -> Option<String> {
        self.send(line).await;
        self.read_line(REPLY_TIMEOUT).await
    }

    async fn closed(&mut self) -> bool {
        self.read_bytes(EVENTUALLY).await == Some(Vec::new())
    }
}

async fn control(sim: &Simulator, command: &str) -> String {
    let mut client = Client::connect(sim.control_addr()).await;
    client
        .write
        .write_all(format!("{command}\n").as_bytes())
        .await
        .expect("the control command is written");
    let mut reply = client
        .read_line(EVENTUALLY)
        .await
        .expect("the control port replies");
    if let Some(count) = reply.strip_prefix("ok ") {
        for _ in 0..count
            .trim()
            .parse()
            .expect("`ok` is followed by a line count")
        {
            reply += &client
                .read_line(EVENTUALLY)
                .await
                .expect("every counted line arrives");
        }
    }
    reply
}

fn device(sim: &Simulator) -> SocketAddr {
    sim.device_addr("dev").expect("device dev is hosted")
}

#[tokio::test]
async fn replies_end_with_blank_cr_lf_and_quiet_commands_get_none() {
    let sim = start(1.0).await;
    let mut client = Client::connect(device(&sim)).await;
    let reply = client.request("TIME").await.expect("TIME gets a reply");
    assert!(reply.ends_with(" \r\n"), "{reply:?}");
    assert_eq!(client.request("QUIET").await, None);
    // Bare LF, extra whitespace and blank lines are accepted, as the manual's terminator is ambiguous.
    client
        .write
        .write_all(b"\r\n  TIME\n")
        .await
        .expect("the lines are written");
    assert!(client.read_line(REPLY_TIMEOUT).await.is_some());
}

#[tokio::test]
async fn over_long_lines_are_discarded() {
    let sim = start(1.0).await;
    let mut client = Client::connect(device(&sim)).await;
    // The longest accepted line: max_len bytes before its LF.
    let longest = "A".repeat(echo::FORMAT.max_len);
    client
        .write
        .write_all(format!("{longest}\n").as_bytes())
        .await
        .expect("the longest line is written");
    assert!(client.read_line(REPLY_TIMEOUT).await.is_some());
    // One byte more is dropped up to its LF; the next line is handled.
    let too_long = "B".repeat(echo::FORMAT.max_len * 3);
    client
        .write
        .write_all(format!("{too_long}\nTIME\n").as_bytes())
        .await
        .expect("the over-long line is written");
    assert!(client.read_line(REPLY_TIMEOUT).await.is_some());
    assert_eq!(client.read_line(REPLY_TIMEOUT).await, None);
    assert_eq!(
        sim.control()
            .actions("dev")
            .expect("device dev has an action log"),
        [longest.as_str(), "TIME"]
    );
}

#[tokio::test]
async fn action_log_records_every_command_in_order() {
    let sim = start(1.0).await;
    let mut client = Client::connect(device(&sim)).await;
    client.request("OUT_SP_1 80").await;
    client.request("QUIET").await;
    control(&sim, "fault dev no_reply once").await;
    client.request("START_1").await;
    assert_eq!(
        control(&sim, "actions dev").await,
        "ok 3\nOUT_SP_1 80\nQUIET\nSTART_1\n"
    );
    assert_eq!(
        sim.control()
            .actions("dev")
            .expect("device dev has an action log"),
        ["OUT_SP_1 80", "QUIET", "START_1"]
    );
}

#[tokio::test]
async fn one_client_at_a_time() {
    let sim = start(1.0).await;
    let mut first = Client::connect(device(&sim)).await;
    assert!(first.request("TIME").await.is_some());
    let mut second = Client::connect(device(&sim)).await;
    assert!(second.closed().await);
    assert!(first.request("TIME").await.is_some());
    drop(first);
    // Once the first client is gone, a new one is served.
    let mut third = Client::connect(device(&sim)).await;
    assert!(third.request("TIME").await.is_some());
}

#[tokio::test]
async fn drop_closes_the_connection() {
    let sim = start(1.0).await;
    let mut client = Client::connect(device(&sim)).await;
    assert_eq!(control(&sim, "fault dev drop").await, "ok\n");
    client.send("TIME").await;
    assert!(client.closed().await);
    let mut client = Client::connect(device(&sim)).await;
    assert!(client.request("TIME").await.is_some(), "once is used up");
}

#[tokio::test]
async fn garbage_sends_junk_bytes_once() {
    let sim = start(1.0).await;
    let mut client = Client::connect(device(&sim)).await;
    control(&sim, "fault dev garbage once").await;
    client.send("TIME").await;
    assert_eq!(
        client.read_bytes(REPLY_TIMEOUT).await.as_deref(),
        Some(GARBAGE)
    );
    let reply = client.request("TIME").await.expect("TIME gets a reply");
    assert!(reply.trim().parse::<f64>().is_ok(), "{reply:?}");
}

#[tokio::test]
async fn slow_replies_after_the_client_timeout() {
    let sim = start(1.0).await;
    let mut client = Client::connect(device(&sim)).await;
    control(&sim, "fault dev slow 0.3").await;
    assert_eq!(client.request("TIME").await, None);
    // The reply comes later, on the same connection.
    assert!(client.read_line(EVENTUALLY).await.is_some());
    assert!(client.request("TIME").await.is_some());
}

#[tokio::test]
async fn no_reply_keeps_the_connection_open_for_its_duration() {
    let sim = start(1.0).await;
    let mut client = Client::connect(device(&sim)).await;
    control(&sim, "fault dev no_reply for 0.3").await;
    assert_eq!(client.request("TIME").await, None);
    assert_eq!(client.request("TIME").await, None);
    real().sleep(Duration::from_millis(300)).await;
    assert!(
        client.request("TIME").await.is_some(),
        "same connection, fault over"
    );
}

#[tokio::test]
async fn offline_refuses_connections_then_recovers() {
    let sim = start(1.0).await;
    let addr = device(&sim);
    let mut client = Client::connect(addr).await;
    control(&sim, "fault dev offline for 0.5").await;
    assert!(client.closed().await);
    let refused = TcpStream::connect(addr)
        .await
        .expect_err("an offline device refuses connections");
    assert_eq!(refused.kind(), ErrorKind::ConnectionRefused);
    let clock = real();
    let mut client = loop {
        if let Ok(stream) = TcpStream::connect(addr).await {
            drop(stream);
            break Client::connect(addr).await;
        }
        assert!(clock.now().since_start() < EVENTUALLY, "still offline");
        clock.sleep(Duration::from_millis(20)).await;
    };
    assert!(client.request("TIME").await.is_some());
}

#[tokio::test]
async fn speed_scales_virtual_time() {
    let sim = start(20.0).await;
    let mut client = Client::connect(device(&sim)).await;
    let time = async |client: &mut Client| -> f64 {
        client
            .request("TIME")
            .await
            .expect("TIME gets a reply")
            .trim()
            .parse()
            .expect("TIME replies with seconds")
    };
    let before = time(&mut client).await;
    real().sleep(Duration::from_millis(100)).await;
    let elapsed = time(&mut client).await - before;
    // At least 100 ms of real time at speed 20, give or take the replies' millisecond rounding.
    assert!((1.9..100.0).contains(&elapsed), "{elapsed}");
}

#[tokio::test]
async fn a_model_panic_closes_its_port_for_good_and_fails_the_test() {
    let device = Device::new("buggy", 0, Buggy);
    let sim = Simulator::start(0, real(), vec![device])
        .await
        .expect("the simulator starts on free ports");
    let addr = sim.device_addr("buggy").expect("device buggy is hosted");
    let mut client = Client::connect(addr).await;
    assert!(client.request("PING").await.is_some());
    client.send("PANIC").await;
    assert!(client.closed().await);
    let clock = real();
    while TcpStream::connect(addr).await.is_ok() {
        assert!(
            clock.now().since_start() < EVENTUALLY,
            "the port still accepts connections"
        );
        clock.sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        sim.control()
            .actions("buggy")
            .expect("device buggy has an action log"),
        ["PING", "PANIC"]
    );
    assert_eq!(
        sim.control().state("buggy"),
        Err("device buggy panicked, a bug in its model".into())
    );
    let dropped = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| drop(sim)));
    assert!(
        dropped.is_err(),
        "dropping the simulator re-raises the model's panic"
    );
}

#[tokio::test]
async fn control_port_reports_errors() {
    let sim = start(1.0).await;
    for (command, error) in [
        ("fault nope drop", "error unknown device nope\n"),
        (
            "fault dev offline",
            "error offline needs a duration: offline for <secs>\n",
        ),
        (
            "fault dev garbage for 1e20",
            "error not a duration in seconds: 1e20\n",
        ),
        ("actions nope", "error unknown device nope\n"),
        ("state nope", "error unknown device nope\n"),
    ] {
        assert_eq!(control(&sim, command).await, error, "{command}");
    }
    assert!(control(&sim, "help").await.starts_with("error expected: "));
}

#[tokio::test]
async fn state_steps_the_model_to_now_without_a_command() {
    let sim = start(20.0).await;
    let time = |reply: String| -> f64 {
        reply
            .strip_prefix("ok 1\ntime ")
            .and_then(|secs| secs.trim().parse().ok())
            .unwrap_or_else(|| panic!("{reply:?} is not `ok 1` and the model's time"))
    };
    let before = time(control(&sim, "state dev").await);
    real().sleep(Duration::from_millis(100)).await;
    let after = time(control(&sim, "state dev").await);
    // No command reached the device, yet its model moved on 2 s of the run's clock.
    assert!(after - before >= 2.0, "{before} then {after}");
}

/// The run's clock as the control port's `time` command gives it: its timestamp and its speed.
async fn read_time(sim: &Simulator) -> (SystemTime, f64) {
    let reply = control(sim, "time").await;
    reply
        .strip_prefix("ok 2\ntimestamp ")
        .and_then(|rest| rest.trim_end().split_once("\nspeed "))
        .and_then(|(timestamp, speed)| {
            let since_epoch = Duration::try_from_secs_f64(timestamp.parse().ok()?).ok()?;
            Some((UNIX_EPOCH + since_epoch, speed.parse().ok()?))
        })
        .unwrap_or_else(|| panic!("{reply:?} is not `ok 2`, a timestamp and a speed"))
}

#[tokio::test]
async fn a_clock_anchored_to_the_control_port_keeps_the_run_s_time() {
    let sim = start(20.0).await;
    let stopwatch = Clock::new(20.0).expect("speed 20 is valid");
    let (timestamp, speed) = read_time(&sim).await;
    let clock = Clock::anchored(timestamp, speed).expect("the run's speed is valid");
    // The anchor is late by no more than the reading took; replies are rounded to the millisecond.
    let late = stopwatch.now().since_start();
    let rounding = Duration::from_millis(1);
    assert_eq!(speed, 20.0);

    real().sleep(Duration::from_millis(100)).await;
    let before = clock.timestamp();
    let (run, _) = read_time(&sim).await;
    let after = clock.timestamp();
    // 0.1 s of real time is 2 s on the run's clock at speed 20.
    assert!(
        run >= timestamp + Duration::from_secs(2) - rounding,
        "{timestamp:?} then {run:?}"
    );
    assert!(
        before <= run + rounding && run <= after + late + rounding,
        "the run's clock shows {run:?}, the anchored one {before:?} to {after:?}, late by at most {late:?}"
    );
}
