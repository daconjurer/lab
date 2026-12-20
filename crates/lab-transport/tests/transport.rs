//! The transport against the simulator's `echo` device over TCP, both on one virtual clock: framing, pacing and every
//! fault kind.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::io::ErrorKind;
use std::net::SocketAddr;
use std::time::Duration;

use lab_clock::Clock;
use lab_transport::TransportError;
use lab_transport::line::LineTransport;
use lab_transport_specs::line::LineFormat;
use labsim::echo::{self, Echo};
use labsim::{Device, Fault, FaultKind, Simulator, Span};
use tokio::io::{AsyncBufReadExt, AsyncReadExt, BufReader};
use tokio::net::TcpListener;

/// The fastest speed a run may use, so these timings hold for any.
const SPEED: f64 = 20.0;
/// The client's timeout, in virtual time: 100 ms of real time.
const TIMEOUT: Duration = Duration::from_secs(2);
/// How late a timeout may fire, in virtual time: 25 ms of real time, as the driver tests allow.
const SCHEDULING: Duration = Duration::from_millis(500);
/// Generous bound, in virtual time, for things that must happen, so slow CI machines do not flake: 5 s of real time.
const EVENTUALLY: Duration = Duration::from_secs(100);

/// A simulator hosting one `echo` device, and the clock it shares with the transport.
struct Run {
    /// The run's clock, virtual at `SPEED`.
    clock: Clock,
    /// Kept for the test's length: dropping it stops the simulator.
    sim: Simulator,
    /// The `echo` device's port.
    addr: SocketAddr,
}

async fn start() -> Run {
    let clock = Clock::new(SPEED).expect("the test speed is valid");
    let sim = Simulator::start(0, clock, vec![Device::new("echo", 0, Echo)])
        .await
        .expect("the simulator starts on free ports");
    let addr = sim.device_addr("echo").expect("device echo is hosted");
    Run { clock, sim, addr }
}

impl Run {
    async fn try_connect(&self, format: LineFormat) -> Result<LineTransport, TransportError> {
        LineTransport::connect_tcp(self.addr, format, TIMEOUT, self.clock).await
    }

    async fn connect(&self) -> LineTransport {
        self.try_connect(echo::FORMAT)
            .await
            .expect("the device port accepts a connection")
    }

    fn fault(&self, kind: FaultKind, span: Span) {
        self.sim
            .control()
            .inject_fault("echo", Fault { kind, span })
            .expect("the fault is valid");
    }

    fn actions(&self) -> Vec<String> {
        self.sim
            .control()
            .actions("echo")
            .expect("device echo has an action log")
    }
}

#[tokio::test]
async fn requests_are_framed_by_the_format() {
    let run = start().await;
    let mut transport = run.connect().await;
    assert_eq!(
        transport.request("IN_PV_1", &[]).await,
        Ok("IN_PV_1".into())
    );
    assert_eq!(
        transport.request("OUT_SP_1", &["80"]).await,
        Ok("OUT_SP_1 80".into())
    );
    assert_eq!(run.actions(), ["IN_PV_1", "OUT_SP_1 80"]);
}

#[tokio::test]
async fn a_reply_to_send_is_discarded_before_the_next_request() {
    let run = start().await;
    let mut transport = run.connect().await;
    transport
        .send("START_1", &[])
        .await
        .expect("the command is sent");
    // Let the echo of START_1 arrive: it is waiting when the request starts.
    run.clock.sleep(Duration::from_secs(4)).await;
    assert_eq!(
        transport.request("IN_NAME", &[]).await,
        Ok("IN_NAME".into())
    );
    assert_eq!(run.actions(), ["START_1", "IN_NAME"]);
}

#[tokio::test]
async fn commands_are_paced_on_the_shared_clock() {
    let run = start().await;
    let gap = Duration::from_secs(2);
    let mut transport = run
        .try_connect(LineFormat {
            min_gap: gap,
            ..echo::FORMAT
        })
        .await
        .expect("the device port accepts a connection");
    let before = run.clock.now();
    for _ in 0..2 {
        transport
            .request("IN_PV_1", &[])
            .await
            .expect("the device replies");
    }
    // Two exchanges on localhost take milliseconds; the gap between them takes 100 ms of real time.
    assert!(run.clock.now() - before >= gap);
}

/// Verifies: line_transport.refuses_after_close
#[tokio::test]
async fn no_reply_times_out_and_closes_the_connection() {
    let run = start().await;
    let mut transport = run.connect().await;
    run.fault(FaultKind::NoReply, Span::Once);
    assert_eq!(
        transport.request("IN_PV_1", &[]).await,
        Err(TransportError::Timeout)
    );
    assert_eq!(
        transport.request("IN_PV_2", &[]).await,
        Err(TransportError::Disconnected(ErrorKind::NotConnected))
    );
    assert_eq!(
        run.actions(),
        ["IN_PV_1"],
        "a closed transport sends nothing"
    );
}

/// Verifies: line_transport.closes_on_failure
#[tokio::test]
async fn a_timeout_closes_the_socket() {
    // A fake device that takes the command and never replies, then reads until the client's end closes; on the real
    // clock, as the simulator cannot show its end of the socket.
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a free port on localhost");
    let addr = listener.local_addr().expect("the listener has an address");
    let device = tokio::spawn(async move {
        let (socket, _) = listener.accept().await.expect("the client connects");
        let mut socket = BufReader::new(socket);
        let mut command = String::new();
        socket
            .read_line(&mut command)
            .await
            .expect("the command arrives");
        let mut rest = Vec::new();
        socket
            .read_to_end(&mut rest)
            .await
            .expect("the device reads until the client closes");
        (command, rest)
    });
    let timeout = Duration::from_millis(100);
    let mut transport = LineTransport::connect_tcp(addr, echo::FORMAT, timeout, Clock::real())
        .await
        .expect("the fake device accepts");
    assert_eq!(
        transport.request("IN_PV_1", &[]).await,
        Err(TransportError::Timeout)
    );
    // The device's end reads end of stream while the transport is still held: closed, not just abandoned.
    let (command, rest) = Clock::real()
        .timeout(Duration::from_secs(5), device)
        .await
        .expect("the device sees the close while the transport is held")
        .expect("the device task finishes");
    assert_eq!(command.trim_end(), "IN_PV_1");
    assert!(
        rest.is_empty(),
        "nothing is sent after the timeout: {rest:?}"
    );
    drop(transport);
}

/// Each way a link is lost fails the request within the timeout plus the format's `min_gap`; one that times out waits
/// the whole timeout first.
/// Verifies: line_transport.fails_in_time
#[tokio::test]
async fn a_lost_link_fails_the_request_within_the_timeout() {
    for (kind, times_out) in [
        (FaultKind::NoReply, true),
        (FaultKind::Slow(2 * TIMEOUT), true),
        (FaultKind::Drop, false),
    ] {
        let run = start().await;
        let mut transport = run.connect().await;
        run.fault(kind, Span::Once);
        let before = run.clock.now();
        let result = transport.request("IN_PV_1", &[]).await;
        let elapsed = run.clock.now() - before;
        assert!(result.is_err(), "{kind:?} gave {result:?}");
        assert!(
            elapsed <= TIMEOUT + echo::FORMAT.min_gap + SCHEDULING,
            "{kind:?} failed after {elapsed:?}"
        );
        if times_out {
            assert!(
                elapsed >= TIMEOUT,
                "{kind:?} timed out early, after {elapsed:?}"
            );
        }
    }
}

/// Verifies: line_transport.fails_in_time
#[tokio::test]
async fn a_slow_reply_times_out() {
    let run = start().await;
    let mut transport = run.connect().await;
    run.fault(FaultKind::Slow(2 * TIMEOUT), Span::Once);
    assert_eq!(
        transport.request("IN_PV_1", &[]).await,
        Err(TransportError::Timeout)
    );
}

/// Verifies: line_transport.junk_reply
#[tokio::test]
async fn garbage_is_malformed_and_the_transport_carries_on() {
    let run = start().await;
    let mut transport = run.connect().await;
    run.fault(FaultKind::Garbage, Span::Once);
    let Err(TransportError::Malformed(why)) = transport.request("IN_PV_1", &[]).await else {
        panic!("a garbage reply is malformed");
    };
    assert!(why.contains("not ASCII"), "{why}");
    assert_eq!(
        transport.request("IN_PV_1", &[]).await,
        Ok("IN_PV_1".into())
    );
}

/// Verifies: line_transport.junk_reply
#[tokio::test]
async fn an_over_long_reply_is_malformed() {
    let run = start().await;
    let mut transport = run
        .try_connect(LineFormat {
            max_len: 20,
            ..echo::FORMAT
        })
        .await
        .expect("the device port accepts a connection");
    assert_eq!(
        transport.request(&"A".repeat(30), &[]).await,
        Err(TransportError::Malformed(
            "line longer than 20 bytes".into()
        ))
    );
    assert_eq!(
        transport.request("IN_PV_1", &[]).await,
        Ok("IN_PV_1".into())
    );
}

/// Verifies: line_transport.fails_in_time, line_transport.refuses_after_close, line_transport.reconnect
#[tokio::test]
async fn drop_disconnects_and_closes_the_connection() {
    let run = start().await;
    let mut transport = run.connect().await;
    run.fault(FaultKind::Drop, Span::Once);
    assert!(matches!(
        transport.request("IN_PV_1", &[]).await,
        Err(TransportError::Disconnected(_))
    ));
    assert_eq!(
        transport.send("START_1", &[]).await,
        Err(TransportError::Disconnected(ErrorKind::NotConnected))
    );
    let mut fresh = run.connect().await;
    assert_eq!(fresh.request("IN_PV_1", &[]).await, Ok("IN_PV_1".into()));
}

/// Verifies: line_transport.fails_in_time, line_transport.reconnect
#[tokio::test]
async fn offline_refuses_connections_until_the_fault_ends() {
    let run = start().await;
    let mut transport = run.connect().await;
    run.fault(FaultKind::Offline, Span::For(Duration::from_secs(10)));
    assert!(matches!(
        transport.request("IN_PV_1", &[]).await,
        Err(TransportError::Disconnected(_))
    ));
    // The device port closes once the simulator sees the fault.
    loop {
        match run.try_connect(echo::FORMAT).await {
            Err(TransportError::Disconnected(ErrorKind::ConnectionRefused)) => break,
            other => assert!(
                run.clock.now().since_start() < EVENTUALLY,
                "still accepting: {other:?}"
            ),
        }
        run.clock.sleep(Duration::from_millis(200)).await;
    }
    // A fresh connection works once it is back.
    loop {
        if let Ok(mut fresh) = run.try_connect(echo::FORMAT).await
            && fresh.request("IN_PV_1", &[]).await == Ok("IN_PV_1".into())
        {
            break;
        }
        assert!(run.clock.now().since_start() < EVENTUALLY, "still offline");
        run.clock.sleep(Duration::from_millis(200)).await;
    }
}
