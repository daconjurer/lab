//! The cell API over TLS on a free port, against handles made by hand, as a client on the network uses it.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

mod common;

use std::collections::BTreeMap;
use std::error::Error;
use std::net::SocketAddr;
use std::time::{Duration, SystemTime};

use lab_capabilities::{Capability, HeatingLimits};
use lab_clock::Clock;
use lab_gateway::cell::{Availability, DeviceHandle, DeviceId, DeviceState};
use lab_gateway::servers::cell_api::proto::cell_client::CellClient;
use lab_gateway::servers::cell_api::proto::{self, DescribeRequest};
use lab_gateway::servers::cell_api::{Tls, serve};
use lab_quantities::{Limits, Temperature};
use tokio::net::TcpListener;
use tokio::sync::{oneshot, watch};
use tokio::task::JoinHandle;
use tonic::transport::{Certificate, ClientTlsConfig, Endpoint};

use common::Pki;

/// Generous real time for a connection or a call, so slow CI machines do not flake, and a refusal cannot hang.
const EVENTUALLY: Duration = Duration::from_secs(10);

/// The name the server's certificate is for, and that clients dial.
const NAME: &str = "localhost";

/// A cell API serving one device, `rct-1`, on a free port of loopback.
struct Running {
    addr: SocketAddr,
    /// Publishes the device's state, as its actor would.
    publisher: watch::Sender<DeviceState>,
    stop: oneshot::Sender<()>,
    server: JoinHandle<Result<(), tonic::transport::Error>>,
}

fn state(availability: Availability) -> DeviceState {
    DeviceState {
        at: SystemTime::UNIX_EPOCH,
        availability,
        states: Vec::new(),
    }
}

async fn start(pki: &Pki) -> Running {
    let listener = TcpListener::bind("127.0.0.1:0")
        .await
        .expect("a free port on loopback");
    let addr = listener.local_addr().expect("the listener has an address");
    let (publisher, states) = watch::channel(state(Availability::Available));
    let id: DeviceId = "rct-1".parse().expect("a valid ID");
    let heating = Capability::Heating(HeatingLimits {
        target: Limits {
            min: Temperature::from_whole_celsius(25),
            max: Temperature::from_whole_celsius(310),
            step: Some(Temperature::from_whole_celsius(1)),
        },
    });
    let handle = DeviceHandle::new(id.clone(), "ika_rct_digital", vec![heating], states);
    let tls = Tls {
        certificate: pki.certificate.clone().into_bytes(),
        key: pki.key.clone().into_bytes(),
    };
    let (stop, stopped) = oneshot::channel::<()>();
    let server = tokio::spawn(serve(
        listener,
        tls,
        "demo".into(),
        BTreeMap::from([(id, handle)]),
        async {
            // A dropped sender stops the server too.
            let _ = stopped.await;
        },
    ));
    Running {
        addr,
        publisher,
        stop,
        server,
    }
}

/// Calls `Describe` at `addr`, over TLS trusting `ca` and dialling `name`, or in plaintext without either.
async fn describe(
    addr: SocketAddr,
    tls: Option<(&str, &str)>,
) -> Result<proto::CellDescription, Box<dyn Error>> {
    let call = async {
        let scheme = if tls.is_some() { "https" } else { "http" };
        let mut endpoint = Endpoint::from_shared(format!("{scheme}://{addr}"))?;
        if let Some((ca, name)) = tls {
            endpoint = endpoint.tls_config(
                ClientTlsConfig::new()
                    .ca_certificate(Certificate::from_pem(ca))
                    .domain_name(name),
            )?;
        }
        let mut client = CellClient::new(endpoint.connect().await?);
        let response = client.describe(DescribeRequest {}).await?;
        response
            .into_inner()
            .cell
            .ok_or_else(|| "a response without a cell".into())
    };
    Clock::real().timeout(EVENTUALLY, call).await?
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
