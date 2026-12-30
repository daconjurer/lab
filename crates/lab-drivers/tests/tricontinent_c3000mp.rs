//! The C3000MP protocol client against a scripted device over TCP: every command's wire bytes, reply parsing and argument
//! checks.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::net::SocketAddr;
use std::time::Duration;

use lab_capabilities::CapabilityError;
use lab_capabilities::volume_control::v1::VolumeControl;
use lab_clock::Clock;
use lab_device_specs::dt::{Address, ErrorCode, Status};
use lab_device_specs::tricontinent::c3000mp::{DRIVE, PORT, POSITION, TOP_VELOCITY};
use lab_drivers::tricontinent::c3000mp::{
    C3000mpConfig, C3000mpDeviceClient, C3000mpDriver, C3000mpError, Syringe,
};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

const TIMEOUT: Duration = Duration::from_millis(500);

/// A device that answers from a script: a line found in `replies` gets that status and data, any other an idle status.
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
                .read_until(b'\r', &mut line)
                .await
                .expect("the client's lines can be read");
            if n == 0 {
                return received;
            }
            let line = String::from_utf8(line).expect("the client sends ASCII");
            let reply = replies
                .iter()
                .find_map(|(command, reply)| (*command == line.trim()).then_some(*reply))
                .unwrap_or("`");
            write
                .write_all(format!("/0{reply}\u{3}\r\n").as_bytes())
                .await
                .expect("the reply is written");
            received.push(line);
        }
    });
    (addr, task)
}

async fn connect(addr: SocketAddr, address: u8) -> Result<C3000mpDeviceClient, C3000mpError> {
    let address = Address::new(address).expect("an address the protocol has");
    C3000mpDeviceClient::connect(addr, address, TIMEOUT, Clock::real()).await
}

/// Verifies: tricontinent_c3000mp.reads, tricontinent_c3000mp.writes
#[tokio::test]
async fn every_pump_command_has_its_wire_bytes_and_reads_parse() {
    let (addr, device) = device(&[
        ("/2Q", "@"),
        ("/2?", "`1500"),
        ("/2?6", "`3"),
        ("/2?19", "`1"),
        ("/2?23", "`C3000MP: 010126"),
        ("/2?76", "`6WD/9600/100K"),
    ])
    .await;
    let mut client = connect(addr, 2).await.expect("the pump accepts");
    let busy = Status {
        busy: true,
        error: None,
    };
    assert_eq!(client.status().await, Ok(busy));
    assert_eq!(client.position().await, Ok(1500));
    assert_eq!(client.port().await, Ok(3));
    assert_eq!(client.initialised().await, Ok(true));
    assert_eq!(client.firmware().await, Ok("C3000MP: 010126".into()));
    assert_eq!(client.configuration().await, Ok("6WD/9600/100K".into()));
    assert_eq!(client.initialise(0, 1, 6).await, Ok(()));
    assert_eq!(client.turn_clockwise(2).await, Ok(()));
    assert_eq!(client.turn_counterclockwise(3).await, Ok(()));
    assert_eq!(client.set_top_velocity(1000).await, Ok(()));
    assert_eq!(client.move_to(1500, 1000).await, Ok(()));
    assert_eq!(client.stop().await, Ok(()));
    drop(client);
    assert_eq!(
        device.await.expect("the scripted device does not panic"),
        [
            "/2Q\r",
            "/2?\r",
            "/2?6\r",
            "/2?19\r",
            "/2?23\r",
            "/2?76\r",
            "/2N0Z0,1,6R\r",
            "/2I2R\r",
            "/2O3R\r",
            "/2V1000R\r",
            "/2V1000A1500R\r",
            "/2T\r",
        ]
    );
}

/// Verifies: tricontinent_c3000mp.out_of_range
#[tokio::test]
async fn a_pump_argument_outside_its_range_is_refused_before_it_is_sent() {
    let (addr, device) = device(&[]).await;
    let mut client = connect(addr, 1).await.expect("the pump accepts");
    let refused = |value, range| Err(C3000mpError::OutOfRange { value, range });
    assert_eq!(client.initialise(41, 1, 6).await, refused(41, DRIVE));
    assert_eq!(client.initialise(0, 0, 6).await, refused(0, PORT));
    assert_eq!(client.initialise(0, 1, 7).await, refused(7, PORT));
    assert_eq!(client.turn_clockwise(7).await, refused(7, PORT));
    assert_eq!(client.turn_counterclockwise(0).await, refused(0, PORT));
    assert_eq!(client.set_top_velocity(0).await, refused(0, TOP_VELOCITY));
    let too_fast = refused(6001, TOP_VELOCITY);
    assert_eq!(client.set_top_velocity(6001).await, too_fast);
    assert_eq!(client.move_to(3001, 1000).await, refused(3001, POSITION));
    assert_eq!(client.move_to(0, 6001).await, refused(6001, TOP_VELOCITY));
    drop(client);
    assert!(
        device
            .await
            .expect("the scripted device does not panic")
            .is_empty()
    );
}

/// Verifies: tricontinent_c3000mp.pump_error
#[tokio::test]
async fn the_error_in_a_reply_fails_the_call() {
    let (addr, _device) = device(&[("/1?", "i1500"), ("/1T", "i"), ("/1I2R", "o")]).await;
    let mut client = connect(addr, 1).await.expect("the pump accepts");
    let overload = C3000mpError::Pump(ErrorCode::PlungerOverload);
    assert_eq!(client.position().await, Err(overload.clone()));
    assert_eq!(client.stop().await, Err(overload));
    let overflow = C3000mpError::Pump(ErrorCode::CommandOverflow);
    assert_eq!(client.turn_clockwise(2).await, Err(overflow));
}

/// Verifies: tricontinent_c3000mp.status_error
#[tokio::test]
async fn the_status_is_returned_with_its_error() {
    let (addr, _device) = device(&[("/1Q", "i")]).await;
    let mut client = connect(addr, 1).await.expect("the pump accepts");
    let status = Status {
        busy: false,
        error: Some(ErrorCode::PlungerOverload),
    };
    assert_eq!(client.status().await, Ok(status));
}

/// Verifies: tricontinent_c3000mp.initialise_clears_errors
#[tokio::test]
async fn initialising_ignores_only_the_errors_it_clears() {
    // The output port tells the cases apart.
    let (addr, _device) = device(&[
        ("/1N0Z0,1,1R", "i"),
        ("/1N0Z0,1,2R", "j"),
        ("/1N0Z0,1,3R", "a"),
        ("/1N0Z0,1,4R", "o"),
        ("/1N0Z0,1,5R", "c"),
    ])
    .await;
    let mut client = connect(addr, 1).await.expect("the pump accepts");
    let refused = |error| Err(C3000mpError::Pump(error));
    let cases = [
        // A plunger overload, a valve overload and a failed initialisation.
        (1, Ok(())),
        (2, Ok(())),
        (3, Ok(())),
        (4, refused(ErrorCode::CommandOverflow)),
        (5, refused(ErrorCode::InvalidOperand)),
    ];
    for (output, expected) in cases {
        let result = client.initialise(0, 1, output).await;
        assert_eq!(result, expected, "output {output}");
    }
}

/// Verifies: tricontinent_c3000mp.malformed_reply
#[tokio::test]
async fn a_reply_with_the_wrong_data_is_malformed() {
    let (addr, _device) = device(&[
        // Neither idle nor busy: not a status.
        ("/1Q", "0"),
        ("/1?", "`12x"),
        // Port 9 does not exist.
        ("/1?6", "`9"),
        // Neither yes nor no.
        ("/1?19", "`2"),
    ])
    .await;
    let mut client = connect(addr, 1).await.expect("the pump accepts");
    let results = [
        ("status", client.status().await.map(drop)),
        ("position", client.position().await.map(drop)),
        ("port", client.port().await.map(drop)),
        ("initialised", client.initialised().await.map(drop)),
    ];
    for (call, result) in results {
        assert!(
            matches!(result, Err(C3000mpError::Malformed(_))),
            "{call} gave {result:?}"
        );
    }
}

/// Verifies: tricontinent_c3000mp.setup_checked
#[tokio::test]
async fn a_setup_the_pump_does_not_have_is_refused() {
    let config = |input, waste| C3000mpConfig {
        syringe: Syringe::Ml5,
        input,
        waste,
    };
    for (input, waste) in [(0, 6), (1, 7)] {
        let (addr, device) = device(&[]).await;
        let client = connect(addr, 1).await.expect("the pump accepts");
        let result = C3000mpDriver::new(client, config(input, waste)).await;
        assert!(
            matches!(result, Err(CapabilityError::NoSuchPort(_))),
            "{result:?}"
        );
        assert!(
            device
                .await
                .expect("the scripted device does not panic")
                .is_empty()
        );
    }
    // A Y valve.
    let (addr, _device) = device(&[("/1?76", "`3P-Y/9600/100K")]).await;
    let client = connect(addr, 1).await.expect("the pump accepts");
    let result = C3000mpDriver::new(client, config(1, 6)).await;
    assert!(
        matches!(result, Err(CapabilityError::Device(_))),
        "{result:?}"
    );
}

/// Verifies: tricontinent_c3000mp.stop_after_overload
#[tokio::test]
async fn a_stop_fails_only_on_an_error_that_did_not_end_the_move() {
    const VALVE: (&str, &str) = ("/1?76", "`6WD/9600/100K");
    // A plunger overload, a valve overload, a failed initialisation, and an invalid command.
    let cases: [(&'static [(&str, &str)], bool); 4] = [
        (&[VALVE, ("/1T", "i")], true),
        (&[VALVE, ("/1T", "j")], true),
        (&[VALVE, ("/1T", "a")], true),
        (&[VALVE, ("/1T", "b")], false),
    ];
    for (script, stops) in cases {
        let (addr, _device) = device(script).await;
        let client = connect(addr, 1).await.expect("the pump accepts");
        let config = C3000mpConfig {
            syringe: Syringe::Ml5,
            input: 1,
            waste: 6,
        };
        let mut pump = C3000mpDriver::new(client, config)
            .await
            .expect("the pump is set up as configured");
        let result = pump.stop_move().await;
        let expected = match result {
            Ok(()) => stops,
            Err(CapabilityError::Device(_)) => !stops,
            Err(_) => false,
        };
        assert!(expected, "{script:?} gave {result:?}");
    }
}

/// Verifies: tricontinent_c3000mp.flow_rate
#[test]
fn limits_come_from_the_syringe_and_the_valve() {
    let limits = |syringe: Syringe| {
        let limits = syringe.limits().expect("the syringe's limits are valid");
        (limits.volume.to_string(), limits.rate.to_string())
    };
    // The manual's own example: 1 mL at the top velocity is 1000 µL/s.
    assert_eq!(
        limits(Syringe::Ml1),
        ("0 mL to 1 mL".into(), "0.01 mL/min to 60 mL/min".into())
    );
    // 5 mL could move at 5000 µL/s, but the valve should not see more than 1500.
    assert_eq!(
        limits(Syringe::Ml5),
        ("0 mL to 5 mL".into(), "0.05 mL/min to 90 mL/min".into())
    );
}
