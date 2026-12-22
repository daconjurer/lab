//! The RCT digital protocol client against a scripted device over TCP: every command's wire bytes, reply parsing and
//! argument checks.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::net::SocketAddr;
use std::time::Duration;

use lab_clock::Clock;
use lab_device_specs::ika::rct_digital::{SPEED_SETPOINT, TEMPERATURE_SETPOINT, WATCHDOG};
use lab_drivers::ika::rct_digital::{RctDigitalDeviceClient, RctDigitalError};
use lab_transport::TransportError;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_millis(500);

/// A device that answers from a script: a command found in `replies` gets that reply, any other gets none.
/// Its task returns every line it received, raw, once the client disconnects.
async fn device(
    replies: &'static [(&'static str, &'static str)],
) -> (SocketAddr, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a free port is available");
    let addr = listener.local_addr().expect("the listener has an address");
    let task = tokio::spawn(async move {
        let (stream, _) = listener.accept().await.expect("the client connects");
        let (read, mut write) = stream.into_split();
        let mut read = BufReader::new(read);
        let mut received = Vec::new();
        loop {
            let mut line = Vec::new();
            let n = read
                .read_until(b'\n', &mut line)
                .await
                .expect("the client's lines can be read");
            if n == 0 {
                return received;
            }
            let line = String::from_utf8(line).expect("the client sends ASCII");
            if let Some((_, reply)) = replies.iter().find(|(command, _)| *command == line.trim()) {
                write
                    .write_all(reply.as_bytes())
                    .await
                    .expect("the reply is written");
            }
            received.push(line);
        }
    });
    (addr, task)
}

async fn connect(addr: SocketAddr) -> RctDigitalDeviceClient {
    RctDigitalDeviceClient::connect(addr, TIMEOUT, Clock::real())
        .await
        .expect("the scripted device accepts a connection")
}

/// Disconnects the client and returns what the device received.
async fn received(client: RctDigitalDeviceClient, device: JoinHandle<Vec<String>>) -> Vec<String> {
    drop(client);
    device.await.expect("the scripted device does not panic")
}

/// Verifies: ika_rct_digital.reads, ika_rct_digital.writes
#[tokio::test]
async fn every_command_has_its_wire_bytes_and_reads_parse() {
    let (addr, device) = device(&[
        ("IN_NAME", "RCT digital \r\n"),
        // With and without a trailing channel number.
        ("IN_PV_1", "25.3 1 \r\n"),
        ("IN_PV_2", "80.5 2 \r\n"),
        ("IN_PV_4", "500 4 \r\n"),
        ("IN_SP_1", "80 \r\n"),
        ("IN_SP_4", "500\n"),
        ("OUT_WD1@60", "OUT_WD1@60 \r\n"),
    ])
    .await;
    let mut client = connect(addr).await;
    assert_eq!(client.name().await, Ok("RCT digital".into()));
    assert_eq!(client.medium_temperature().await, Ok(25.3));
    assert_eq!(client.plate_temperature().await, Ok(80.5));
    assert_eq!(client.speed().await, Ok(500.0));
    assert_eq!(client.temperature_setpoint().await, Ok(80.0));
    assert_eq!(client.speed_setpoint().await, Ok(500.0));
    let writes = async {
        client.set_temperature_setpoint(80).await?;
        client.set_speed_setpoint(500).await?;
        client.start_heating().await?;
        client.stop_heating().await?;
        client.start_stirring().await?;
        client.stop_stirring().await?;
        client.set_mode_a().await?;
        client.arm_watchdog(60).await
    };
    writes.await.expect("every write is sent");
    assert_eq!(
        received(client, device).await,
        [
            "IN_NAME \r\n",
            "IN_PV_1 \r\n",
            "IN_PV_2 \r\n",
            "IN_PV_4 \r\n",
            "IN_SP_1 \r\n",
            "IN_SP_4 \r\n",
            "OUT_SP_1 80 \r\n",
            "OUT_SP_4 500 \r\n",
            "START_1 \r\n",
            "STOP_1 \r\n",
            "START_4 \r\n",
            "STOP_4 \r\n",
            "SET_MODE_A \r\n",
            "OUT_WD1@60 \r\n",
        ]
    );
}

/// Verifies: ika_rct_digital.out_of_range
#[tokio::test]
async fn out_of_range_arguments_send_nothing() {
    let (addr, device) = device(&[("OUT_WD1@20", "20 \r\n"), ("OUT_WD1@1500", "1500 \r\n")]).await;
    let mut client = connect(addr).await;
    let out_of_range = |value, range| Err(RctDigitalError::OutOfRange { value, range });
    assert_eq!(
        client.set_temperature_setpoint(311).await,
        out_of_range(311, TEMPERATURE_SETPOINT)
    );
    assert_eq!(
        client.set_speed_setpoint(1501).await,
        out_of_range(1501, SPEED_SETPOINT)
    );
    assert_eq!(client.arm_watchdog(19).await, out_of_range(19, WATCHDOG));
    assert_eq!(
        client.arm_watchdog(1501).await,
        out_of_range(1501, WATCHDOG)
    );
    // The ends of each range are accepted.
    let ends = async {
        client.set_temperature_setpoint(0).await?;
        client.set_temperature_setpoint(310).await?;
        client.set_speed_setpoint(0).await?;
        client.set_speed_setpoint(1500).await?;
        client.arm_watchdog(20).await?;
        client.arm_watchdog(1500).await
    };
    ends.await.expect("the ends of each range are sent");
    assert_eq!(
        received(client, device).await,
        [
            "OUT_SP_1 0 \r\n",
            "OUT_SP_1 310 \r\n",
            "OUT_SP_4 0 \r\n",
            "OUT_SP_4 1500 \r\n",
            "OUT_WD1@20 \r\n",
            "OUT_WD1@1500 \r\n",
        ]
    );
}

/// Verifies: ika_rct_digital.watchdog_echo
#[tokio::test]
async fn the_watchdog_echo_must_carry_the_time() {
    let (addr, _device) = device(&[
        ("OUT_WD1@60", "OUT_WD1@600 \r\n"),
        ("OUT_WD1@30", "30 \r\n"),
    ])
    .await;
    let mut client = connect(addr).await;
    assert_eq!(
        client.arm_watchdog(60).await,
        Err(RctDigitalError::Malformed(
            r#"OUT_WD1@60 replied "OUT_WD1@600", without echoing its argument"#.into()
        ))
    );
    assert_eq!(client.arm_watchdog(30).await, Ok(()));
}

/// Verifies: ika_rct_digital.faults
#[tokio::test]
async fn unreadable_replies_are_malformed_and_transport_errors_surface() {
    let (addr, _device) = device(&[
        ("IN_PV_1", "abc \r\n"),
        ("IN_PV_2", "inf \r\n"),
        ("IN_PV_4", "\u{fe} \r\n"),
        ("IN_SP_1", "80 \r\n"),
    ])
    .await;
    let mut client = connect(addr).await;
    assert_eq!(
        client.medium_temperature().await,
        Err(RctDigitalError::Malformed(
            r#"IN_PV_1 replied "abc""#.into()
        ))
    );
    assert_eq!(
        client.plate_temperature().await,
        Err(RctDigitalError::Malformed(
            r#"IN_PV_2 replied "inf""#.into()
        ))
    );
    assert!(matches!(
        client.speed().await,
        Err(RctDigitalError::Transport(TransportError::Malformed(_)))
    ));
    assert_eq!(client.temperature_setpoint().await, Ok(80.0));
    // Not in the script: no reply.
    assert_eq!(
        client.speed_setpoint().await,
        Err(RctDigitalError::Transport(TransportError::Timeout))
    );
}
