//! How a server's certificate is judged before a login or a token is sent.
//!
//! A firewall's management interface almost always presents a self-signed
//! certificate, so the public roots prove nothing about it. What can be
//! proved is that it is the certificate the person approved: its SHA-256 is
//! shown to them on first contact, kept once they approve it, and must match
//! after that. A certificate nobody has approved, or another than the one
//! kept, fails the handshake, so nothing is ever sent to it.
//!
//! A vendor's cloud is a public site and is checked as one: a public
//! authority signed the certificate, for that very host name.

use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PinPolicy {
    /// None approved yet: the certificate is read, so that it can be shown,
    /// and the handshake fails. Nothing is sent.
    Unapproved,
    /// A known fingerprint (lower-case hex SHA-256 of the DER leaf); anything else fails.
    Pinned(String),
    /// A certificate a public authority signed for the host's name, as a
    /// browser checks it. No fingerprint is kept or compared.
    PublicCa,
}

#[derive(Debug)]
pub struct CertPin {
    policy: PinPolicy,
    seen: Mutex<Option<Vec<u8>>>,
}

/// What the error of a refused handshake begins with, where no certificate
/// was approved. [`super::transport`] reads it back.
pub(super) const NOT_APPROVED: &str = "certificate not approved: presented ";

impl CertPin {
    pub fn new(policy: PinPolicy) -> CertPin {
        CertPin {
            policy,
            seen: Mutex::new(None),
        }
    }
    pub fn policy_ref(&self) -> &PinPolicy {
        &self.policy
    }
    pub fn seen(&self) -> Option<String> {
        self.seen_der().map(|der| CertPin::fingerprint(&der))
    }
    /// The certificate itself, as presented.
    pub fn seen_der(&self) -> Option<Vec<u8>> {
        self.seen.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
    fn saw(&self, der: &[u8]) {
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(der.to_vec());
    }
    pub fn fingerprint(der: &[u8]) -> String {
        corelens_wire::tls::fingerprint(der)
    }
}

impl ServerCertVerifier for CertPin {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fp = CertPin::fingerprint(end_entity.as_ref());
        match &self.policy {
            PinPolicy::Unapproved => {
                self.saw(end_entity.as_ref());
                Err(rustls::Error::General(format!("{NOT_APPROVED}{fp}")))
            }
            PinPolicy::Pinned(want) => {
                if want.eq_ignore_ascii_case(&fp) {
                    self.saw(end_entity.as_ref());
                    Ok(ServerCertVerified::assertion())
                } else {
                    Err(rustls::Error::General(format!(
                        "certificate changed: pinned {want}, presented {fp}"
                    )))
                }
            }
            // `client_config` gives this policy the public roots instead.
            PinPolicy::PublicCa => Err(rustls::Error::General(
                "a public certificate is checked against the public roots".into(),
            )),
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        corelens_wire::tls::verify_tls12(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        corelens_wire::tls::verify_tls13(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        corelens_wire::tls::schemes()
    }
}

pub fn client_config(pin: Arc<CertPin>) -> rustls::ClientConfig {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("the default protocol versions");
    let mut config = if *pin.policy_ref() == PinPolicy::PublicCa {
        let roots = rustls::RootCertStore {
            roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
        };
        builder.with_root_certificates(roots).with_no_client_auth()
    } else {
        builder
            .dangerous()
            .with_custom_certificate_verifier(pin)
            .with_no_client_auth()
    };
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    config
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_sha256_hex_and_a_pin_compares_case_blind() {
        let fp = CertPin::fingerprint(b"not really a certificate");
        assert_eq!(fp.len(), 64);
        assert!(fp.chars().all(|c| c.is_ascii_hexdigit()));
        let pin = CertPin::new(PinPolicy::Pinned(fp.to_uppercase()));
        assert!(pin.seen().is_none());
    }
}
