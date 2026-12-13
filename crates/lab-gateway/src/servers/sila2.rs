//! The SiLA 2 server, on `sila_rust` (D53): the only module that uses it, so replacing it changes nothing elsewhere.
//!
//! SiLA 2 requires TLS, so a server is always built with a certificate and key; there is no plaintext mode.
//! The certificate follows the rules the TLS spike found (`spikes/sila-tls/README.md`): a SAN for every name clients
//! dial, and extension `1.3.6.1.4.1.58583` holding [`ServerInfo::uuid`] as raw ASCII bytes.

use std::error::Error;
use std::fmt;

pub use sila2_server::server::Server;
use uuid::Uuid;

/// What the server reports through SiLAService, checked against the constraints of the SiLAService feature definition
/// before anything is served, so a misconfigured gateway fails at startup, not in a client.
#[derive(Clone, Debug)]
pub struct ServerInfo {
    /// At most 255 characters.
    pub name: String,
    /// An uppercase letter, then letters and digits, as in `LabGateway`.
    pub server_type: String,
    /// Fixed for the gateway's lifetime, and the same value as in its certificate.
    pub uuid: Uuid,
    pub description: String,
    /// `major.minor`, an optional `.patch`, and an optional `_suffix`, as in `0.1.0`.
    pub version: String,
    /// Starts with `http://` or `https://`.
    pub vendor_url: String,
}

/// The server's TLS certificate and private key, as PEM.
pub struct Tls {
    pub cert_pem: String,
    pub key_pem: String,
}

/// Builds the gateway's SiLA 2 server, configured and with TLS, ready for its features.
///
/// # Errors
///
/// Fails when a field of `info` breaks its SiLAService constraint, or when the TLS configuration is rejected.
pub fn server(info: &ServerInfo, tls: Tls) -> Result<Server, ConfigError> {
    info.check()?;
    let uuid = info.uuid.to_string(); // lowercase and hyphenated, as SiLAService's UUID constraint requires
    Server::builder()
        .configure(|config| {
            config.set_name(&info.name);
            config.set_server_type(&info.server_type);
            config.set_uuid(&uuid);
            config.set_description(&info.description);
            config.set_version(&info.version);
            config.set_vendor_url(&info.vendor_url);
        })
        .tls_identity(tls.cert_pem, tls.key_pem)
        .map_err(ConfigError::Tls)
}

impl ServerInfo {
    fn check(&self) -> Result<(), ConfigError> {
        if self.name.chars().count() > 255 {
            return Err(ConfigError::Invalid {
                field: "name",
                value: self.name.clone(),
            });
        }
        if !is_server_type(&self.server_type) {
            return Err(ConfigError::Invalid {
                field: "server_type",
                value: self.server_type.clone(),
            });
        }
        if !is_version(&self.version) {
            return Err(ConfigError::Invalid {
                field: "version",
                value: self.version.clone(),
            });
        }
        if !is_vendor_url(&self.vendor_url) {
            return Err(ConfigError::Invalid {
                field: "vendor_url",
                value: self.vendor_url.clone(),
            });
        }
        Ok(())
    }
}

/// `[A-Z][a-zA-Z0-9]*`
fn is_server_type(value: &str) -> bool {
    let mut chars = value.chars();
    chars.next().is_some_and(|first| first.is_ascii_uppercase())
        && chars.all(|c| c.is_ascii_alphanumeric())
}

/// `(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)(\.(0|[1-9][0-9]*))?(_[_a-zA-Z0-9]+)?`
fn is_version(value: &str) -> bool {
    let (numbers, suffix) = match value.split_once('_') {
        Some((numbers, suffix)) => (numbers, Some(suffix)),
        None => (value, None),
    };
    let suffix_ok = suffix.is_none_or(|suffix| {
        !suffix.is_empty()
            && suffix
                .chars()
                .all(|c| c == '_' || c.is_ascii_alphanumeric())
    });
    let parts: Vec<&str> = numbers.split('.').collect();
    suffix_ok && (2..=3).contains(&parts.len()) && parts.iter().all(|part| is_number(part))
}

/// `0|[1-9][0-9]*`
fn is_number(value: &str) -> bool {
    !value.is_empty()
        && value.chars().all(|c| c.is_ascii_digit())
        && (value == "0" || !value.starts_with('0'))
}

/// `https?://.+`
fn is_vendor_url(value: &str) -> bool {
    ["http://", "https://"].iter().any(|scheme| {
        value
            .strip_prefix(scheme)
            .is_some_and(|rest| !rest.is_empty())
    })
}

/// Why the SiLA 2 server could not be built.
#[derive(Debug)]
pub enum ConfigError {
    /// A [`ServerInfo`] field breaks its SiLAService constraint.
    Invalid { field: &'static str, value: String },
    /// The TLS configuration was rejected.
    Tls(tonic::transport::Error),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Invalid { field, value } => write!(f, "invalid SiLA server {field}: {value:?}"),
            Self::Tls(error) => write!(f, "invalid TLS configuration for the SiLA server: {error}"),
        }
    }
}

impl Error for ConfigError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Invalid { .. } => None,
            Self::Tls(error) => Some(error),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn server_type_is_an_uppercase_letter_then_letters_and_digits() {
        for valid in ["LabGateway", "L", "Gateway2"] {
            assert!(is_server_type(valid), "{valid}");
        }
        for invalid in ["", "labGateway", "Lab-Gateway", "Lab Gateway", "2Gateway"] {
            assert!(!is_server_type(invalid), "{invalid}");
        }
    }

    #[test]
    fn version_is_major_minor_optional_patch_and_suffix() {
        for valid in ["0.1", "0.1.0", "1.20.300", "0.1.0_rc1", "1.0_a_b"] {
            assert!(is_version(valid), "{valid}");
        }
        for invalid in [
            "", "1", "1.2.3.4", "01.0", "1.00", "1.0_", "1.0-rc1", "1.0_rc-1", "v1.0", "1..0",
        ] {
            assert!(!is_version(invalid), "{invalid}");
        }
    }

    #[test]
    fn vendor_url_needs_a_scheme_and_something_after_it() {
        for valid in ["https://github.com/daconjurer/lab", "http://x"] {
            assert!(is_vendor_url(valid), "{valid}");
        }
        for invalid in ["", "https://", "github.com", "ftp://x"] {
            assert!(!is_vendor_url(invalid), "{invalid}");
        }
    }

    #[test]
    fn info_check_names_the_field_that_breaks_its_constraint() {
        let valid = ServerInfo {
            name: "x".repeat(255),
            server_type: "LabGateway".into(),
            uuid: Uuid::nil(),
            description: String::new(),
            version: "0.1.0".into(),
            vendor_url: "https://github.com/daconjurer/lab".into(),
        };
        assert!(
            valid.check().is_ok(),
            "255 characters is the limit, not past it"
        );
        let cases = [
            (
                "name",
                ServerInfo {
                    name: "x".repeat(256),
                    ..valid.clone()
                },
            ),
            (
                "server_type",
                ServerInfo {
                    server_type: "lab".into(),
                    ..valid.clone()
                },
            ),
            (
                "version",
                ServerInfo {
                    version: "1".into(),
                    ..valid.clone()
                },
            ),
            (
                "vendor_url",
                ServerInfo {
                    vendor_url: "github.com".into(),
                    ..valid.clone()
                },
            ),
        ];
        for (expected, info) in cases {
            match info.check() {
                Err(ConfigError::Invalid { field, .. }) => assert_eq!(field, expected),
                other => panic!("{expected}: expected an invalid field, got {other:?}"),
            }
        }
    }
}
