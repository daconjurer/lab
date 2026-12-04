//! Spike: a SiLA 2 server on tonic and rustls that implements only `SiLAService`,
//! to check that the official Python `sila2` client works over TLS with our certificates.
//!
//! Environment: `SPIKE_PORT` (default 50052), `SPIKE_UUID`, and `SPIKE_CERT` with `SPIKE_KEY`
//! (PEM files) for TLS; without them the server runs in plaintext.

use std::sync::Mutex;

use tonic::transport::{Identity, Server, ServerTlsConfig};
use tonic::{Request, Response, Status};

pub mod sila2 {
    pub mod org {
        pub mod silastandard {
            tonic::include_proto!("sila2.org.silastandard");
            pub mod core {
                pub mod silaservice {
                    pub mod v1 {
                        tonic::include_proto!("sila2.org.silastandard.core.silaservice.v1");
                    }
                }
            }
        }
    }
}

use sila2::org::silastandard as fw;
use sila2::org::silastandard::core::silaservice::v1 as ss;
use ss::si_la_service_server::{SiLaService, SiLaServiceServer};

const FEATURE_ID: &str = "org.silastandard/core/SiLAService/v1";
const FDL: &str = include_str!("../../proto/SiLAService-v1_0.sila.xml");
const DEFAULT_UUID: &str = "2f8e7a52-6f1c-4c43-9d0e-5b1a3c7d9e01";

struct Spike {
    name: Mutex<String>,
    uuid: String,
}

fn s(value: impl Into<String>) -> Option<fw::String> {
    Some(fw::String {
        value: value.into(),
    })
}

type Reply<T> = Result<Response<T>, Status>;

#[tonic::async_trait]
impl SiLaService for Spike {
    async fn get_feature_definition(
        &self,
        req: Request<ss::GetFeatureDefinitionParameters>,
    ) -> Reply<ss::GetFeatureDefinitionResponses> {
        let id = req
            .into_inner()
            .feature_identifier
            .map(|v| v.value)
            .unwrap_or_default();
        if id != FEATURE_ID {
            // ponytail: not encoded as a SiLA defined execution error; sila2-rs does that.
            return Err(Status::aborted(format!("unimplemented feature {id}")));
        }
        Ok(Response::new(ss::GetFeatureDefinitionResponses {
            feature_definition: s(FDL),
        }))
    }

    async fn set_server_name(
        &self,
        req: Request<ss::SetServerNameParameters>,
    ) -> Reply<ss::SetServerNameResponses> {
        let name = req
            .into_inner()
            .server_name
            .map(|v| v.value)
            .unwrap_or_default();
        *self.name.lock().unwrap() = name;
        Ok(Response::new(ss::SetServerNameResponses {}))
    }

    async fn get_server_name(
        &self,
        _: Request<ss::GetServerNameParameters>,
    ) -> Reply<ss::GetServerNameResponses> {
        let name = self.name.lock().unwrap().clone();
        Ok(Response::new(ss::GetServerNameResponses {
            server_name: s(name),
        }))
    }

    async fn get_server_type(
        &self,
        _: Request<ss::GetServerTypeParameters>,
    ) -> Reply<ss::GetServerTypeResponses> {
        Ok(Response::new(ss::GetServerTypeResponses {
            server_type: s("LabSpike"),
        }))
    }

    async fn get_server_uuid(
        &self,
        _: Request<ss::GetServerUuidParameters>,
    ) -> Reply<ss::GetServerUuidResponses> {
        Ok(Response::new(ss::GetServerUuidResponses {
            server_uuid: s(&self.uuid),
        }))
    }

    async fn get_server_description(
        &self,
        _: Request<ss::GetServerDescriptionParameters>,
    ) -> Reply<ss::GetServerDescriptionResponses> {
        let description = s("TLS spike for lab: SiLAService only");
        Ok(Response::new(ss::GetServerDescriptionResponses {
            server_description: description,
        }))
    }

    async fn get_server_version(
        &self,
        _: Request<ss::GetServerVersionParameters>,
    ) -> Reply<ss::GetServerVersionResponses> {
        Ok(Response::new(ss::GetServerVersionResponses {
            server_version: s("0.1"),
        }))
    }

    async fn get_server_vendor_url(
        &self,
        _: Request<ss::GetServerVendorUrlParameters>,
    ) -> Reply<ss::GetServerVendorUrlResponses> {
        let url = s("https://github.com/daconjurer/lab");
        Ok(Response::new(ss::GetServerVendorUrlResponses {
            server_vendor_url: url,
        }))
    }

    async fn get_implemented_features(
        &self,
        _: Request<ss::GetImplementedFeaturesParameters>,
    ) -> Reply<ss::GetImplementedFeaturesResponses> {
        let features = vec![fw::String {
            value: FEATURE_ID.into(),
        }];
        Ok(Response::new(ss::GetImplementedFeaturesResponses {
            implemented_features: features,
        }))
    }
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let var = |k: &str| std::env::var(k).ok();
    let port = var("SPIKE_PORT").unwrap_or_else(|| "50052".into());
    let addr = format!("127.0.0.1:{port}").parse()?;
    let spike = Spike {
        name: Mutex::new("lab spike".into()),
        uuid: var("SPIKE_UUID").unwrap_or_else(|| DEFAULT_UUID.into()),
    };

    let mut server = Server::builder();
    let mode = match (var("SPIKE_CERT"), var("SPIKE_KEY")) {
        (Some(cert), Some(key)) => {
            let identity = Identity::from_pem(std::fs::read(cert)?, std::fs::read(key)?);
            server = server.tls_config(ServerTlsConfig::new().identity(identity))?;
            "tls"
        }
        _ => "plaintext",
    };
    eprintln!("listening on {addr} ({mode})");
    server
        .add_service(SiLaServiceServer::new(spike))
        .serve(addr)
        .await?;
    Ok(())
}
