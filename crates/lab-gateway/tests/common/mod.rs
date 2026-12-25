//! What more than one test binary needs.

#![allow(
    clippy::expect_used,
    reason = "test helpers outside #[test] functions panic on failure, as tests do"
)]

use rcgen::{BasicConstraints, CertificateParams, CertifiedIssuer, IsCa, KeyPair};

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
