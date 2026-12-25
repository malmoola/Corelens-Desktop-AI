//! The signature checks of a TLS handshake, for a verifier that decides
//! about the certificate itself (pinned, captured, first use) but still
//! wants the server proved to hold the certificate's key.

use rustls::client::danger::HandshakeSignatureValid;
use rustls::pki_types::CertificateDer;
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};

fn algorithms() -> rustls::crypto::WebPkiSupportedAlgorithms {
    rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms
}

/// A TLS 1.2 handshake signature, checked against the certificate.
pub fn verify_tls12(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, rustls::Error> {
    rustls::crypto::verify_tls12_signature(message, cert, dss, &algorithms())
}

/// A TLS 1.3 handshake signature, checked against the certificate.
pub fn verify_tls13(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, rustls::Error> {
    rustls::crypto::verify_tls13_signature(message, cert, dss, &algorithms())
}

/// The signature schemes those checks accept.
pub fn schemes() -> Vec<SignatureScheme> {
    algorithms().supported_schemes()
}

/// A certificate's fingerprint: the lower-case hex SHA-256 of its DER.
pub fn fingerprint(der: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(der);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fingerprint_is_lower_case_sha256_hex() {
        // SHA-256 of the empty input, the published test vector.
        assert_eq!(
            fingerprint(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        let fp = fingerprint(b"not really a certificate");
        assert_eq!(fp.len(), 64);
        assert!(fp
            .chars()
            .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
    }

    #[test]
    fn the_schemes_offered_are_the_providers() {
        let s = schemes();
        assert!(s.contains(&SignatureScheme::ECDSA_NISTP256_SHA256), "{s:?}");
        assert!(s.contains(&SignatureScheme::RSA_PSS_SHA256), "{s:?}");
    }
}
