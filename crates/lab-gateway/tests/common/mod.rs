//! What more than one test binary needs.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use lab_clock::Clock;
use lab_gateway::servers::cell_api::proto::cell_client::CellClient;
use lab_gateway::servers::cell_api::proto::{self, DescribeRequest};
use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};
use tonic::transport::{Certificate, ClientTlsConfig, Endpoint};

/// Generous real time for a connection or a call, so slow CI machines do not flake, and a refusal cannot hang.
const CALL: Duration = Duration::from_secs(10);

/// A certificate authority of its own, and a server certificate it signed: ECDSA P-256, PEM.
pub struct Pki {
    /// The authority's certificate, which a client trusts.
    pub ca: String,
    /// The server's certificate.
    pub certificate: String,
    /// The server's private key.
    pub key: String,
}

impl Pki {
    /// A new authority, and a certificate it signed for `names`.
    pub fn new(names: &[&str]) -> Self {
        let mut params = CertificateParams::new(Vec::new()).expect("no names are valid names");
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        let key = KeyPair::generate().expect("a key is generated");
        let ca = CertifiedIssuer::self_signed(params, key).expect("the authority signs itself");
        let names: Vec<String> = names.iter().map(|&name| name.to_owned()).collect();
        let key = KeyPair::generate().expect("a key is generated");
        let certificate = CertificateParams::new(names)
            .expect("the names are valid")
            .signed_by(&key, &ca)
            .expect("the authority signs the certificate");
        Self {
            ca: ca.pem(),
            certificate: certificate.pem(),
            key: key.serialize_pem(),
        }
    }
}

/// Calls `Describe` at `addr`, over TLS trusting `ca` and dialling `name`, or in plaintext without either.
pub async fn describe(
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
    Clock::real().timeout(CALL, call).await?
}
