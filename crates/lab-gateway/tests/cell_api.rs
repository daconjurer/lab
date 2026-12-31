//! The cell API over TLS on a free port, against handles made by hand, as a client on the network uses it.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use std::net::SocketAddr;
use std::time::{Duration, SystemTime};

use lab_capabilities::heating::v1::{HeatingLimits, HeatingState};
use lab_capabilities::{Capability, CapabilityState};
use lab_clock::Clock;
use lab_gateway::actor::{Availability, DeviceHandle, DeviceState};
use lab_gateway::cell::Cell;
use lab_gateway::servers::cell_api::proto::cell::v1 as proto;
use lab_gateway::servers::cell_api::proto::cell::v1::cell_client::CellClient;
use lab_gateway::servers::cell_api::proto::heating::v1::heating_client::HeatingClient;
use lab_gateway::servers::cell_api::proto::heating::v1::{
    GetHeatingStateRequest, GetHeatingStateResponse, SetTargetTemperatureRequest,
    StopHeatingRequest,
};
use lab_gateway::servers::cell_api::proto::stirring::v1::stirring_client::StirringClient;
use lab_gateway::servers::cell_api::proto::stirring::v1::{
    GetStirringStateRequest, SetTargetSpeedRequest, StopStirringRequest,
};
use lab_gateway::servers::cell_api::{Tls, serve};
use lab_quantities::{Limits, Temperature};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tonic::{Code, Status};
use tonic_types::StatusExt;

use common::{Pki, connect, describe};

/// Generous real time for the server to stop, so slow CI machines do not flake.
const EVENTUALLY: Duration = Duration::from_secs(10);

/// The name the server's certificate is for, and that clients dial.
const NAME: &str = "localhost";

/// A cell API serving one device, `rct-1`, on a free port of loopback.
struct Running {
    addr: SocketAddr,
    /// Publishes the device's state, as its actor would.
    publisher: watch::Sender<DeviceState>,
    stop: oneshot::Sender<()>,
    server: JoinHandle<Result<(), String>>,
}

fn state(availability: Availability) -> DeviceState {
    DeviceState {
        at: SystemTime::UNIX_EPOCH,
        availability,
        needs_confirmation: false,
        states: Vec::new(),
    }
}

async fn start(pki: &Pki) -> Running {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a free port on loopback");
    let addr = listener.local_addr().expect("the listener has an address");
    let (publisher, states) = watch::channel(state(Availability::Available));
    let heating = Capability::Heating(HeatingLimits {
        target: Limits {
            min: Temperature::from_whole_celsius(25),
            max: Temperature::from_whole_celsius(310),
            step: Some(Temperature::from_whole_celsius(1)),
        },
    });
    let handle = DeviceHandle::new(
        "rct-1".parse().expect("a valid ID"),
        "ika_rct_digital",
        vec![heating],
        states,
    );
    let cell = Cell::new("demo", [handle]).expect("one device");
    let tls = Tls::from_pem(
        pki.certificate.clone().into_bytes(),
        pki.key.clone().into_bytes(),
    )
    .expect("the certificate and key make a server");
    let (stop, stopped) = oneshot::channel::<()>();
    let server = tokio::spawn(serve(listener, tls, cell, async {
        // A dropped sender stops the server too.
        let _ = stopped.await;
    }));
    Running {
        addr,
        publisher,
        stop,
        server,
    }
}

fn availability(cell: &proto::CellDescription) -> proto::Availability {
    cell.devices[0].availability()
}

#[tokio::test]
async fn a_client_that_trusts_the_cell_s_authority_reads_its_description() {
    let pki = Pki::new(&[NAME]);
    let running = start(&pki).await;

    let cell = describe(running.addr, Some((&pki.ca, NAME)))
        .await
        .expect("the description");

    assert_eq!(cell.id, "demo");
    assert_eq!(cell.devices.len(), 1);
    let device = &cell.devices[0];
    assert_eq!(device.id, "rct-1");
    assert_eq!(device.kind, "ika_rct_digital");
    assert_eq!(device.availability(), proto::Availability::Available);
    let heating = device
        .capabilities
        .expect("capabilities")
        .heating
        .expect("heating");
    assert_eq!(
        (
            heating.min_celsius,
            heating.max_celsius,
            heating.step_celsius
        ),
        (25.0, 310.0, Some(1.0))
    );
}

#[tokio::test]
async fn a_change_of_availability_shows_in_the_next_call() {
    let pki = Pki::new(&[NAME]);
    let running = start(&pki).await;
    let tls = Some((pki.ca.as_str(), NAME));

    let before = describe(running.addr, tls).await.expect("the description");
    running
        .publisher
        .send_replace(state(Availability::Unavailable));
    let after = describe(running.addr, tls).await.expect("the description");

    assert_eq!(availability(&before), proto::Availability::Available);
    assert_eq!(availability(&after), proto::Availability::Unavailable);
}

#[tokio::test]
async fn clients_that_do_not_complete_the_tls_handshake_are_refused_and_the_server_carries_on() {
    let pki = Pki::new(&[NAME]);
    let running = start(&pki).await;
    let stranger = Pki::new(&[NAME]);

    let other_authority = describe(running.addr, Some((&stranger.ca, NAME))).await;
    let other_name = describe(running.addr, Some((&pki.ca, "gateway.invalid"))).await;
    let plaintext = describe(running.addr, None).await;

    // The client refuses the server's certificate itself, so the reason is in its error.
    let other_authority = format!("{other_authority:?}");
    assert!(
        other_authority.contains("InvalidCertificate"),
        "{other_authority}"
    );
    let other_name = format!("{other_name:?}");
    assert!(other_name.contains("NotValidForName"), "{other_name}");
    // The server hangs up on anything that is not TLS, which the client sees as a broken HTTP/2 connection.
    assert!(plaintext.is_err(), "{plaintext:?}");
    describe(running.addr, Some((&pki.ca, NAME)))
        .await
        .expect("a trusted client is still served");
}

#[tokio::test]
async fn a_device_that_needs_confirmation_is_described_as_such_and_confirmed_by_id() {
    let pki = Pki::new(&[NAME]);
    let running = start(&pki).await;
    let tls = Some((pki.ca.as_str(), NAME));

    for needs_confirmation in [true, false] {
        running.publisher.send_replace(DeviceState {
            needs_confirmation,
            ..state(Availability::Available)
        });
        let cell = describe(running.addr, tls).await.expect("the description");
        assert_eq!(cell.devices[0].needs_confirmation, needs_confirmation);
    }

    let channel = connect(running.addr, tls)
        .await
        .expect("the server answers");
    let mut cell = CellClient::new(channel);
    for (device, code, reason) in [
        ("rct-9", Code::NotFound, "UNKNOWN_DEVICE"),
        // The handle has no actor behind it.
        ("rct-1", Code::Unavailable, "DEVICE_UNAVAILABLE"),
    ] {
        let request = proto::ConfirmSafeRequest {
            device_id: device.into(),
        };
        let refused = refusal(cell.confirm_safe(request).await);
        assert_eq!(refused, (code, reason.into()), "{device}");
    }
}

/// The status code and the `ErrorInfo` reason a call was refused with.
fn refusal<T: std::fmt::Debug>(result: Result<T, Status>) -> (Code, String) {
    let status = result.expect_err("the call is refused");
    let details = status.get_error_details();
    let info = details.error_info().expect("an ErrorInfo");
    assert_eq!(info.domain, "lab.cell");
    (status.code(), info.reason.clone())
}

#[tokio::test]
async fn a_command_that_cannot_be_carried_out_is_refused_with_its_reason() {
    let pki = Pki::new(&[NAME]);
    let running = start(&pki).await;
    let channel = connect(running.addr, Some((&pki.ca, NAME)))
        .await
        .expect("the server answers");
    let mut heating = HeatingClient::new(channel.clone());
    // The device can only heat.
    let mut stirring = StirringClient::new(channel);

    for (device, target, code, reason) in [
        ("rct-9", Some(80.0), Code::NotFound, "UNKNOWN_DEVICE"),
        ("", Some(80.0), Code::NotFound, "UNKNOWN_DEVICE"),
        ("rct-1", None, Code::InvalidArgument, "MISSING_VALUE"),
        (
            "rct-1",
            Some(-300.0),
            Code::InvalidArgument,
            "INVALID_VALUE",
        ),
        (
            "rct-1",
            Some(f64::NAN),
            Code::InvalidArgument,
            "INVALID_VALUE",
        ),
        ("rct-1", Some(311.0), Code::OutOfRange, "OUT_OF_RANGE"),
        ("rct-1", Some(80.5), Code::InvalidArgument, "OFF_STEP"),
        // The handle has no actor behind it.
        ("rct-1", Some(80.0), Code::Unavailable, "DEVICE_UNAVAILABLE"),
    ] {
        let request = SetTargetTemperatureRequest {
            device_id: device.into(),
            target_celsius: target,
        };
        let refused = refusal(heating.set_target_temperature(request).await);
        assert_eq!(refused, (code, reason.into()), "{device:?} {target:?}");
    }
    let stop = StopHeatingRequest {
        device_id: "rct-9".into(),
    };
    let unknown = (Code::NotFound, "UNKNOWN_DEVICE".to_owned());
    assert_eq!(refusal(heating.stop_heating(stop).await), unknown);

    let device_id = || "rct-1".to_owned();
    let speed = |target_rpm| SetTargetSpeedRequest {
        device_id: device_id(),
        target_rpm,
    };
    let missing = (Code::InvalidArgument, "MISSING_VALUE".to_owned());
    assert_eq!(
        refusal(stirring.set_target_speed(speed(None)).await),
        missing
    );
    let lacks = (
        Code::FailedPrecondition,
        "CAPABILITY_NOT_OFFERED".to_owned(),
    );
    let set = stirring.set_target_speed(speed(Some(300.0))).await;
    assert_eq!(refusal(set), lacks);
    let stop = StopStirringRequest {
        device_id: device_id(),
    };
    assert_eq!(refusal(stirring.stop_stirring(stop).await), lacks);
    let get = GetStirringStateRequest {
        device_id: device_id(),
    };
    assert_eq!(refusal(stirring.get_stirring_state(get).await), lacks);
}

#[tokio::test]
async fn the_state_is_the_latest_reading_until_the_device_is_unavailable() {
    let pki = Pki::new(&[NAME]);
    let running = start(&pki).await;
    let channel = connect(running.addr, Some((&pki.ca, NAME)))
        .await
        .expect("the server answers");
    let mut heating = HeatingClient::new(channel);
    let request = || GetHeatingStateRequest {
        device_id: "rct-1".into(),
    };
    let at = SystemTime::UNIX_EPOCH + Duration::from_millis(1500);

    // Recovering keeps the last reading, with its time.
    for availability in [Availability::Available, Availability::Recovering] {
        running.publisher.send_replace(DeviceState {
            at,
            availability,
            needs_confirmation: false,
            states: vec![CapabilityState::Heating(HeatingState {
                target: Temperature::from_whole_celsius(80),
                temperature: Temperature::from_whole_celsius(22),
            })],
        });
        let state = heating.get_heating_state(request()).await;
        assert_eq!(
            state.expect("the state").into_inner(),
            GetHeatingStateResponse {
                target_celsius: 80.0,
                temperature_celsius: 22.0,
                measured_at: Some(at.into()),
            },
            "{availability}"
        );
    }

    running
        .publisher
        .send_replace(state(Availability::Unavailable));
    let gone = refusal(heating.get_heating_state(request()).await);
    assert_eq!(gone, (Code::Unavailable, "DEVICE_UNAVAILABLE".into()));
}

#[test]
fn a_certificate_and_key_that_do_not_make_a_server_are_refused() {
    let pki = Pki::new(&[NAME]);
    let other = Pki::new(&[NAME]);
    let tls = |certificate: &str, key: &str| {
        Tls::from_pem(certificate.as_bytes().to_vec(), key.as_bytes().to_vec()).map(|_| ())
    };

    assert_eq!(tls(&pki.certificate, &pki.key), Ok(()));
    for (certificate, key) in [
        ("", pki.key.as_str()),
        (pki.certificate.as_str(), ""),
        (pki.key.as_str(), pki.certificate.as_str()),
        (pki.certificate.as_str(), other.key.as_str()),
    ] {
        let error = tls(certificate, key).expect_err("not a server's certificate and key");
        assert!(error.len() > "transport error".len(), "{error}");
    }
}

#[tokio::test]
async fn on_shutdown_the_server_returns_and_frees_its_port() {
    let pki = Pki::new(&[NAME]);
    let running = start(&pki).await;
    describe(running.addr, Some((&pki.ca, NAME)))
        .await
        .expect("the description");

    running.stop.send(()).expect("the server is running");
    Clock::real()
        .timeout(EVENTUALLY, running.server)
        .await
        .expect("the server returns")
        .expect("the server does not panic")
        .expect("the server stops cleanly");

    TcpListener::bind(running.addr)
        .await
        .expect("the port is free again");
}
