//! The TLS a WinRM session over HTTPS is made in, and what ties a login
//! to it.
//!
//! The server's certificate is checked the way this computer checks any
//! server's: it has to chain to an authority the computer trusts and be
//! valid, now, for the name or address that was connected to. Nothing
//! here turns that check off, and nothing is sent to a server that fails
//! it: the check is part of the handshake, which ends before the first
//! request is written.
//!
//! The channel binding is RFC 5929's `tls-server-end-point`, as MS-NLMP
//! takes it. It is built from those documents and has not been checked
//! against a server that enforces it.

use std::sync::Arc;
use std::time::Duration;

use rustls::pki_types::{CertificateDer, ServerName};
use rustls::CertificateError;
use sha2::{Digest, Sha256, Sha384, Sha512};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::client::TlsStream;

use crate::ntlm::{self, Bound};
use crate::WinRmError;

/// The authorities a server's certificate may chain to: this computer's.
#[derive(Debug, Clone, Default)]
pub struct Trust {
    extra: Vec<CertificateDer<'static>>,
}

impl Trust {
    /// The authorities this computer trusts, and no other.
    pub fn system() -> Trust {
        Trust::default()
    }

    /// The computer's authorities and those given, as DER. The check
    /// itself is the same. It is what a test names its own authority
    /// with; the application gives none.
    pub fn system_and(authorities: Vec<Vec<u8>>) -> Trust {
        Trust {
            extra: authorities.into_iter().map(CertificateDer::from).collect(),
        }
    }
}

/// Why a server's certificate was not accepted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CertProblem {
    UntrustedIssuer,
    WrongName,
    Expired,
    NotYetValid,
    Revoked,
    Other(String),
}

impl std::fmt::Display for CertProblem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CertProblem::UntrustedIssuer => f.write_str(
                "it was issued by an authority this computer does not trust, or by the server itself",
            ),
            CertProblem::WrongName => {
                f.write_str("it was issued for another name than the one connected to")
            }
            CertProblem::Expired => f.write_str("it has expired"),
            CertProblem::NotYetValid => f.write_str("it is not valid yet"),
            CertProblem::Revoked => f.write_str("it has been revoked"),
            CertProblem::Other(what) => {
                write!(f, "it did not pass this computer's check ({what})")
            }
        }
    }
}

fn problem(e: &CertificateError) -> CertProblem {
    match e {
        CertificateError::UnknownIssuer => CertProblem::UntrustedIssuer,
        CertificateError::NotValidForName | CertificateError::NotValidForNameContext { .. } => {
            CertProblem::WrongName
        }
        CertificateError::Expired | CertificateError::ExpiredContext { .. } => CertProblem::Expired,
        CertificateError::NotValidYet | CertificateError::NotValidYetContext { .. } => {
            CertProblem::NotYetValid
        }
        CertificateError::Revoked => CertProblem::Revoked,
        other => CertProblem::Other(format!("{other:?}")),
    }
}

fn config(trust: &Trust) -> Result<rustls::ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    // The system's verifier, which checks the chain, the dates and the
    // name. It is the only verifier a session is ever given.
    let verifier = if trust.extra.is_empty() {
        rustls_platform_verifier::Verifier::new(provider.clone())
    } else {
        rustls_platform_verifier::Verifier::new_with_extra_roots(
            trust.extra.iter().cloned(),
            provider.clone(),
        )
    }
    .map_err(|e| format!("this computer's trusted certificates could not be read: {e}"))?;
    Ok(rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth())
}

/// TLS over `tcp` to `host`, its certificate checked, and what a login
/// made inside it is bound to.
pub(crate) async fn open(
    tcp: TcpStream,
    host: &str,
    port: u16,
    trust: &Trust,
    within: Duration,
) -> Result<(TlsStream<TcpStream>, Bound), WinRmError> {
    let failed = |why: String| WinRmError::Tls(host.to_string(), port, why);
    let config = config(trust).map_err(failed)?;
    let name = ServerName::try_from(host.to_string())
        .map_err(|_| failed("its name is not one a certificate can be checked against".into()))?;
    let connector = tokio_rustls::TlsConnector::from(Arc::new(config));
    let stream = timeout(within, connector.connect(name, tcp))
        .await
        .map_err(|_| failed("the server did not finish the TLS handshake in time".into()))?
        .map_err(|e| {
            match e
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<rustls::Error>())
            {
                Some(rustls::Error::InvalidCertificate(why)) => WinRmError::Certificate {
                    host: host.to_string(),
                    why: problem(why),
                },
                Some(other) => failed(other.to_string()),
                None => failed(e.to_string()),
            }
        })?;
    let leaf = stream
        .get_ref()
        .1
        .peer_certificates()
        .and_then(|chain| chain.first())
        .ok_or_else(|| failed("the server showed no certificate".into()))?;
    let bound = Bound {
        channel: Some(ntlm::bindings_hash(&end_point(leaf.as_ref()))),
        target: format!("HTTP/{host}"),
    };
    Ok((stream, bound))
}

/// RFC 5929's channel binding for a server's certificate:
/// `tls-server-end-point:` and the certificate's hash.
pub fn end_point(certificate: &[u8]) -> Vec<u8> {
    let mut data = b"tls-server-end-point:".to_vec();
    match signature_hash(certificate) {
        Hash::Sha256 => data.extend_from_slice(&Sha256::digest(certificate)),
        Hash::Sha384 => data.extend_from_slice(&Sha384::digest(certificate)),
        Hash::Sha512 => data.extend_from_slice(&Sha512::digest(certificate)),
    }
    data
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Hash {
    Sha256,
    Sha384,
    Sha512,
}

const RSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0c];
const RSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0d];
const RSA_PSS: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0a];
const ECDSA_SHA384: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x03];
const ECDSA_SHA512: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x04, 0x03, 0x04];
const SHA384: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x02];
const SHA512: &[u8] = &[0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x02, 0x03];

const SEQUENCE: u8 = 0x30;
const OID: u8 = 0x06;
const FIRST_OF_CONTEXT: u8 = 0xa0;

/// One DER element at the start of `b`: its tag, its content, and what
/// follows it.
fn element(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let tag = *b.first()?;
    let first = *b.get(1)?;
    let (len, head) = if first < 0x80 {
        (usize::from(first), 2)
    } else {
        let n = usize::from(first & 0x7f);
        if n == 0 || n > 4 {
            return None;
        }
        let len = b
            .get(2..2 + n)?
            .iter()
            .fold(0usize, |len, x| (len << 8) | usize::from(*x));
        (len, 2 + n)
    };
    let end = head.checked_add(len)?;
    Some((tag, b.get(head..end)?, b.get(end..)?))
}

fn inside(b: &[u8], tag: u8) -> Option<(&[u8], &[u8])> {
    let (found, content, rest) = element(b)?;
    (found == tag).then_some((content, rest))
}

/// The hash RFC 5929 (4.1) names for a certificate: that of its signature
/// algorithm, with SHA-256 in place of MD5 and SHA-1, and SHA-256 too
/// where the algorithm names no single hash or cannot be read.
fn signature_hash(certificate: &[u8]) -> Hash {
    let read = || {
        let (certificate, _) = inside(certificate, SEQUENCE)?;
        // The signed part, then the algorithm it was signed with.
        let (_, after) = inside(certificate, SEQUENCE)?;
        let (algorithm, _) = inside(after, SEQUENCE)?;
        let (oid, parameters) = inside(algorithm, OID)?;
        Some(match oid {
            RSA_SHA384 | ECDSA_SHA384 => Hash::Sha384,
            RSA_SHA512 | ECDSA_SHA512 => Hash::Sha512,
            // The hash is the first of its parameters, where it is not
            // the default (SHA-1).
            RSA_PSS => {
                let named = || {
                    let (parameters, _) = inside(parameters, SEQUENCE)?;
                    let (hash, _) = inside(parameters, FIRST_OF_CONTEXT)?;
                    let (hash, _) = inside(hash, SEQUENCE)?;
                    Some(inside(hash, OID)?.0)
                };
                match named() {
                    Some(SHA384) => Hash::Sha384,
                    Some(SHA512) => Hash::Sha512,
                    _ => Hash::Sha256,
                }
            }
            _ => Hash::Sha256,
        })
    };
    read().unwrap_or(Hash::Sha256)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A certificate's outline: a signed part, the algorithm, a signature.
    fn outline(algorithm: &[u8]) -> Vec<u8> {
        let wrap = |tag: u8, content: &[u8]| {
            let mut out = vec![tag, content.len() as u8];
            out.extend_from_slice(content);
            out
        };
        let mut inner = wrap(SEQUENCE, &[0x02, 0x01, 0x01]);
        inner.extend_from_slice(&wrap(SEQUENCE, algorithm));
        inner.extend_from_slice(&[0x03, 0x02, 0x00, 0x00]);
        wrap(SEQUENCE, &inner)
    }

    fn oid(bytes: &[u8]) -> Vec<u8> {
        let mut out = vec![OID, bytes.len() as u8];
        out.extend_from_slice(bytes);
        out
    }

    #[test]
    fn the_hash_is_the_signatures_and_never_weaker_than_sha256() {
        // sha1WithRSAEncryption and sha256WithRSAEncryption.
        for weak in [
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x05],
            [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x0b],
        ] {
            assert_eq!(signature_hash(&outline(&oid(&weak))), Hash::Sha256);
        }
        assert_eq!(signature_hash(&outline(&oid(RSA_SHA384))), Hash::Sha384);
        assert_eq!(signature_hash(&outline(&oid(ECDSA_SHA512))), Hash::Sha512);
        // RSA-PSS says its hash in its parameters.
        let mut pss = oid(RSA_PSS);
        let hash = oid(SHA384);
        let hash = [&[SEQUENCE, hash.len() as u8][..], &hash].concat();
        let first = [&[FIRST_OF_CONTEXT, hash.len() as u8][..], &hash].concat();
        pss.extend_from_slice(&[&[SEQUENCE, first.len() as u8][..], &first].concat());
        assert_eq!(signature_hash(&outline(&pss)), Hash::Sha384);
        // What is no certificate is hashed all the same.
        assert_eq!(signature_hash(b"not a certificate"), Hash::Sha256);
        assert_eq!(signature_hash(&[]), Hash::Sha256);
    }

    #[test]
    fn the_binding_is_the_label_and_the_hash() {
        let certificate = outline(&oid(ECDSA_SHA384));
        let data = end_point(&certificate);
        assert!(data.starts_with(b"tls-server-end-point:"));
        assert_eq!(data[21..], Sha384::digest(&certificate)[..]);
        assert_eq!(end_point(b"x").len(), 21 + 32);
    }

    #[test]
    fn a_long_length_is_read_and_a_cut_one_is_not() {
        let mut long = vec![SEQUENCE, 0x82, 0x01, 0x00];
        long.extend_from_slice(&[0u8; 256]);
        long.push(0xff);
        let (tag, content, rest) = element(&long).unwrap();
        assert_eq!((tag, content.len(), rest), (SEQUENCE, 256, &[0xffu8][..]));
        assert!(element(&long[..100]).is_none());
        assert!(element(&[SEQUENCE, 0x80]).is_none());
    }
}
