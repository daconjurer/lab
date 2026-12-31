//! The cell API: the gRPC services in `proto/lab`, the cell's own and one per capability, translated onto the gateway's
//! core and served only over TLS.
//!
//! It holds no state of its own: every call goes to the core's [`Cell`], through its methods.

mod heating;
mod status;
mod stirring;

use std::error::Error;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use lab_capabilities::Capability;
use lab_capabilities::heating::v1 as heating_v1;
use lab_capabilities::stirring::v1 as stirring_v1;
use tokio::net::TcpListener;
use tonic::transport::server::TcpIncoming;
use tonic::transport::{Identity, Server, ServerTlsConfig};
use tonic::{Request, Response, Status};

use crate::actor::Availability;
use crate::cell::Cell;
use crate::cell::description::CellDescription;
use heating::HeatingService;
use proto::cell::v1 as cell_proto;
use proto::heating::v1::heating_server::HeatingServer;
use proto::stirring::v1::stirring_server::StirringServer;
use status::failed;
use stirring::StirringService;

/// The port the cell API listens on unless configured otherwise.
pub const DEFAULT_PORT: u16 = 50051;

/// The server's side of TLS: its certificate chain and private key, checked to make a server.
///
/// It has no `Debug`, so the key cannot reach a log by accident.
pub struct Tls(ServerTlsConfig);

impl Tls {
    /// The server's `certificate`, then any intermediates, and its `key`, both PEM; fails, saying why, unless they
    /// make a TLS server, so a bad file stops the gateway before [`serve`] runs.
    pub fn from_pem(certificate: Vec<u8>, key: Vec<u8>) -> Result<Self, String> {
        let config = ServerTlsConfig::new().identity(Identity::from_pem(certificate, key));
        Server::builder()
            .tls_config(config.clone())
            .map_err(|e| with_sources(&e))?;
        Ok(Self(config))
    }
}

/// Where the cell API listens: `address` and `port`, the values of `GATEWAY_CELL_API_ADDR` and
/// `GATEWAY_CELL_API_PORT`, each defaulting to loopback and [`DEFAULT_PORT`], so only a deliberate setting exposes it.
///
/// The address must be an IP, so a typo cannot turn into a name lookup; the error names the variable at fault.
pub fn listen_address(address: Option<&str>, port: Option<&str>) -> Result<SocketAddr, String> {
    let ip = match address {
        Some(address) => address
            .parse()
            .map_err(|_| format!("GATEWAY_CELL_API_ADDR: {address:?} is not an IP address"))?,
        None => IpAddr::V4(Ipv4Addr::LOCALHOST),
    };
    let port = match port {
        Some(port) => port
            .parse()
            .map_err(|_| format!("GATEWAY_CELL_API_PORT: {port:?} is not a port"))?,
        None => DEFAULT_PORT,
    };
    Ok(SocketAddr::new(ip, port))
}

/// Serves the cell API of `cell` on `listener` over TLS, until `shutdown` completes; calls
/// in flight then finish before it returns, and the listener is closed.
///
/// There is no plaintext mode: a connection that does not complete a TLS handshake with `tls` gets no answer.
/// The error says why the server stopped.
pub async fn serve(
    listener: TcpListener,
    tls: Tls,
    cell: Cell,
    shutdown: impl Future<Output = ()>,
) -> Result<(), String> {
    Server::builder()
        .tls_config(tls.0)
        .map_err(|e| with_sources(&e))?
        .add_service(HeatingServer::new(HeatingService { cell: cell.clone() }))
        .add_service(StirringServer::new(StirringService { cell: cell.clone() }))
        .add_service(cell_proto::cell_server::CellServer::new(CellService {
            cell,
        }))
        .serve_with_incoming_shutdown(TcpIncoming::from(listener), shutdown)
        .await
        .map_err(|e| with_sources(&e))
}

/// `error` and each error under it, since `tonic`'s own say only which part failed.
fn with_sources(error: &(dyn Error + 'static)) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(error) = source {
        text = format!("{text}: {error}");
        source = error.source();
    }
    text
}

/// The `Cell` service, which reaches the cell only through its methods.
struct CellService {
    cell: Cell,
}

#[tonic::async_trait]
impl cell_proto::cell_server::Cell for CellService {
    async fn describe(
        &self,
        _: Request<cell_proto::DescribeRequest>,
    ) -> Result<Response<cell_proto::DescribeResponse>, Status> {
        let cell = to_proto(&self.cell.describe());
        Ok(Response::new(cell_proto::DescribeResponse {
            cell: Some(cell),
        }))
    }

    async fn confirm_safe(
        &self,
        request: Request<cell_proto::ConfirmSafeRequest>,
    ) -> Result<Response<cell_proto::ConfirmSafeResponse>, Status> {
        self.cell
            .confirm_safe(&request.into_inner().device_id)
            .await
            .map_err(failed)?;
        Ok(Response::new(cell_proto::ConfirmSafeResponse {}))
    }
}

/// The types generated from the protos, for the server and for Rust clients, one module per package.
#[allow(
    clippy::all,
    clippy::pedantic,
    missing_docs,
    reason = "generated, not our code"
)]
pub mod proto {
    pub mod cell {
        pub mod v1 {
            tonic::include_proto!("lab.cell.v1");
        }
    }
    pub mod heating {
        pub mod v1 {
            tonic::include_proto!("lab.heating.v1");
        }
    }
    pub mod stirring {
        pub mod v1 {
            tonic::include_proto!("lab.stirring.v1");
        }
    }
}

/// The description as the cell API sends it: the one place that knows both the core's types and the proto's.
pub fn to_proto(description: &CellDescription) -> cell_proto::CellDescription {
    cell_proto::CellDescription {
        id: description.id.clone(),
        devices: description
            .devices
            .iter()
            .map(|device| {
                let availability = match device.availability {
                    Availability::Available => cell_proto::Availability::Available,
                    Availability::Recovering => cell_proto::Availability::Recovering,
                    Availability::Unavailable => cell_proto::Availability::Unavailable,
                };
                let mut capabilities = cell_proto::Capabilities::default();
                for capability in &device.capabilities {
                    match *capability {
                        Capability::Heating(limits) => {
                            capabilities.heating = Some(cell_proto::HeatingCapability {
                                version: heating_v1::VERSION,
                                min_celsius: limits.target.min.as_celsius(),
                                max_celsius: limits.target.max.as_celsius(),
                                step_celsius: limits.target.step.map(|step| step.as_celsius()),
                            });
                        }
                        Capability::Stirring(limits) => {
                            capabilities.stirring = Some(cell_proto::StirringCapability {
                                version: stirring_v1::VERSION,
                                min_rpm: limits.target.min.as_rpm(),
                                max_rpm: limits.target.max.as_rpm(),
                                step_rpm: limits.target.step.map(|step| step.as_rpm()),
                            });
                        }
                    }
                }
                cell_proto::DeviceDescription {
                    id: device.id.to_string(),
                    kind: device.kind.to_owned(),
                    availability: availability.into(),
                    capabilities: Some(capabilities),
                    needs_confirmation: device.needs_confirmation,
                }
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use lab_capabilities::heating::v1::HeatingLimits;
    use lab_capabilities::stirring::v1::StirringLimits;
    use lab_quantities::{Limits, RotationalSpeed, Temperature};

    use super::*;
    use crate::cell::description::DeviceDescription;

    fn cell(devices: Vec<DeviceDescription>) -> CellDescription {
        CellDescription {
            id: "demo".into(),
            devices,
        }
    }

    fn device(availability: Availability, capabilities: Vec<Capability>) -> DeviceDescription {
        DeviceDescription {
            id: "rct-1".parse().expect("a valid ID"),
            kind: "ika_rct_digital",
            availability,
            needs_confirmation: true,
            capabilities,
        }
    }

    #[cfg(feature = "ika-rct-digital")]
    #[test]
    fn the_rct_digital_is_sent_with_every_field_of_its_description() {
        use crate::actor::Driver;
        use lab_drivers::ika::rct_digital::RctDigitalDriver;

        let description = cell(vec![device(
            Availability::Available,
            RctDigitalDriver::capabilities(),
        )]);

        assert_eq!(
            to_proto(&description),
            cell_proto::CellDescription {
                id: "demo".into(),
                devices: vec![cell_proto::DeviceDescription {
                    id: "rct-1".into(),
                    kind: "ika_rct_digital".into(),
                    availability: cell_proto::Availability::Available.into(),
                    capabilities: Some(cell_proto::Capabilities {
                        heating: Some(cell_proto::HeatingCapability {
                            version: 1,
                            min_celsius: 25.0,
                            max_celsius: 310.0,
                            step_celsius: Some(1.0),
                        }),
                        stirring: Some(cell_proto::StirringCapability {
                            version: 1,
                            min_rpm: 0.0,
                            max_rpm: 1500.0,
                            step_rpm: Some(1.0),
                        }),
                    }),
                    needs_confirmation: true,
                }],
            }
        );
    }

    #[test]
    fn each_capability_s_package_is_named_after_its_version() {
        use proto::heating::v1::heating_server::SERVICE_NAME as HEATING;
        use proto::stirring::v1::stirring_server::SERVICE_NAME as STIRRING;

        let heating = format!("lab.heating.v{}.Heating", heating_v1::VERSION);
        assert_eq!(HEATING, heating);
        let stirring = format!("lab.stirring.v{}.Stirring", stirring_v1::VERSION);
        assert_eq!(STIRRING, stirring);
    }

    #[test]
    fn limits_without_a_step_leave_it_unset() {
        let heating = Capability::Heating(HeatingLimits {
            target: Limits {
                min: Temperature::from_whole_celsius(25),
                max: Temperature::from_whole_celsius(100),
                step: None,
            },
        });
        let stirring = Capability::Stirring(StirringLimits {
            target: Limits {
                min: RotationalSpeed::from_whole_rpm(0),
                max: RotationalSpeed::from_whole_rpm(1000),
                step: None,
            },
        });

        let sent = to_proto(&cell(vec![device(
            Availability::Available,
            vec![heating, stirring],
        )]));

        let capabilities = sent.devices[0].capabilities.expect("capabilities");
        assert_eq!(capabilities.heating.expect("heating").step_celsius, None);
        assert_eq!(capabilities.stirring.expect("stirring").step_rpm, None);
    }

    #[test]
    fn a_device_without_a_capability_is_sent_without_it() {
        let stirring = Capability::Stirring(StirringLimits {
            target: Limits {
                min: RotationalSpeed::from_whole_rpm(0),
                max: RotationalSpeed::from_whole_rpm(1000),
                step: None,
            },
        });

        let sent = to_proto(&cell(vec![device(Availability::Available, vec![stirring])]));

        let capabilities = sent.devices[0].capabilities.expect("capabilities");
        assert_eq!(capabilities.heating, None);
        assert!(capabilities.stirring.is_some());
    }

    #[test]
    fn the_cell_api_listens_on_loopback_unless_configured_otherwise() {
        let address = |address, port| listen_address(address, port);
        assert_eq!(
            address(None, None),
            Ok("127.0.0.1:50051".parse().expect("an address"))
        );
        assert_eq!(
            address(Some("0.0.0.0"), None),
            Ok("0.0.0.0:50051".parse().expect("an address"))
        );
        assert_eq!(
            address(Some("::1"), Some("7000")),
            Ok("[::1]:7000".parse().expect("an address"))
        );
        let error = address(Some("localhost"), None).expect_err("a name, not an IP");
        assert!(error.starts_with("GATEWAY_CELL_API_ADDR:"), "{error}");
        for port in ["70000", "-1", "http"] {
            let error = address(None, Some(port)).expect_err("not a port");
            assert!(error.starts_with("GATEWAY_CELL_API_PORT:"), "{error}");
        }
    }

    #[test]
    fn each_availability_is_sent_as_its_own_value() {
        for (availability, sent) in [
            (Availability::Available, cell_proto::Availability::Available),
            (
                Availability::Recovering,
                cell_proto::Availability::Recovering,
            ),
            (
                Availability::Unavailable,
                cell_proto::Availability::Unavailable,
            ),
        ] {
            let description = to_proto(&cell(vec![device(availability, Vec::new())]));
            assert_eq!(
                description.devices[0].availability(),
                sent,
                "{availability}"
            );
        }
    }
}
