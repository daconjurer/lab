//! The simulator over real TCP: device ports, the control port and every fault kind.

use std::io::ErrorKind;
use std::net::SocketAddr;
use std::time::Duration;

use labsim::{Device, GARBAGE, MAX_LINE, SimDevice, Simulator};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::time::{sleep, timeout};

/// Long enough for a reply on localhost, short enough to keep the suite fast.
const REPLY_TIMEOUT: Duration = Duration::from_millis(100);
/// Generous bound for things that must happen, so slow CI machines do not flake.
const EVENTUALLY: Duration = Duration::from_secs(5);

/// Replies with the virtual time in seconds; `QUIET` gets no reply, as some device commands do.
struct VirtualTime(Duration);

impl SimDevice for VirtualTime {
    fn step(&mut self, now: Duration) {
        self.0 = now;
    }

    fn handle(&mut self, command: &str) -> Option<String> {
        (command != "QUIET").then(|| format!("{:.3}", self.0.as_secs_f64()))
    }
}

/// Echoes every command but panics on `PANIC`: a model with a bug.
struct Buggy;

impl SimDevice for Buggy {
    fn step(&mut self, _now: Duration) {}

    fn handle(&mut self, command: &str) -> Option<String> {
        assert_ne!(command, "PANIC", "a bug in the model, on purpose");
        Some(command.to_owned())
    }
}

async fn start(speed: f64) -> Simulator {
    let device = Device {
        id: "dev".into(),
        port: 0,
        model: Box::new(VirtualTime(Duration::ZERO)),
    };
    Simulator::start(0, speed, vec![device])
        .await
        .expect("the simulator starts on free ports")
}

/// A line-based client, as a driver would use.
struct Client {
    read: BufReader<OwnedReadHalf>,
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
        match timeout(wait, self.read.read_until(b'\n', &mut line)).await {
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
    // The longest accepted line: MAX_LINE bytes with its LF.
    let longest = "A".repeat(MAX_LINE - 1);
    client
        .write
        .write_all(format!("{longest}\n").as_bytes())
        .await
        .expect("the longest line is written");
    assert!(client.read_line(REPLY_TIMEOUT).await.is_some());
    // One byte more is dropped up to its LF; the next line is handled.
    let too_long = "B".repeat(MAX_LINE * 3);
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
    sleep(Duration::from_millis(300)).await;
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
    let deadline = tokio::time::Instant::now() + EVENTUALLY;
    let mut client = loop {
        if let Ok(stream) = TcpStream::connect(addr).await {
            drop(stream);
            break Client::connect(addr).await;
        }
        assert!(tokio::time::Instant::now() < deadline, "still offline");
        sleep(Duration::from_millis(20)).await;
    };
    assert!(client.request("TIME").await.is_some());
}

#[tokio::test]
async fn speed_scales_virtual_time() {
    let sim = start(1000.0).await;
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
    sleep(Duration::from_millis(100)).await;
    let elapsed = time(&mut client).await - before;
    assert!((100.0..5000.0).contains(&elapsed), "{elapsed}");

    assert_eq!(control(&sim, "speed 0.001").await, "ok\n");
    let before = time(&mut client).await;
    sleep(Duration::from_millis(100)).await;
    let elapsed = time(&mut client).await - before;
    assert!(elapsed < 0.01, "{elapsed}");
}

#[tokio::test]
async fn a_model_panic_closes_its_port_for_good_and_fails_the_test() {
    let device = Device {
        id: "buggy".into(),
        port: 0,
        model: Box::new(Buggy),
    };
    let sim = Simulator::start(0, 1.0, vec![device])
        .await
        .expect("the simulator starts on free ports");
    let addr = sim.device_addr("buggy").expect("device buggy is hosted");
    let mut client = Client::connect(addr).await;
    assert!(client.request("PING").await.is_some());
    client.send("PANIC").await;
    assert!(client.closed().await);
    let deadline = tokio::time::Instant::now() + EVENTUALLY;
    while TcpStream::connect(addr).await.is_ok() {
        assert!(
            tokio::time::Instant::now() < deadline,
            "the port still accepts connections"
        );
        sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(
        sim.control()
            .actions("buggy")
            .expect("device buggy has an action log"),
        ["PING", "PANIC"]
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
            "speed 0",
            "error speed must be above 0 and at most 86400, got 0\n",
        ),
        (
            "speed 86401",
            "error speed must be above 0 and at most 86400, got 86401\n",
        ),
        (
            "fault dev garbage for 1.5e19",
            "error fault duration too long\n",
        ),
        ("actions nope", "error unknown device nope\n"),
    ] {
        assert_eq!(control(&sim, command).await, error, "{command}");
    }
    assert!(control(&sim, "help").await.starts_with("error expected: "));
}
