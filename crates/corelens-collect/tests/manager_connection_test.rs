//! The connection test of an FMC against a local TLS server with a
//! throwaway certificate (made here, never committed): what is sent, and
//! what is not, at each step. The answers are shaped on Cisco's FMC REST
//! API documentation; ids and names are invented and every secret is
//! obviously fake.

use std::sync::{Arc, Mutex};

use base64::Engine as _;
use corelens_collect::api::conntest::{self, Gate};
use corelens_collect::api::CertPin;
use serde_json::json;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const PASSWORD: &str = "not-a-real-password";
const TOKEN: &str = "fake-token-not-a-secret";
const DOMAIN: &str = "0000aaaa-1111-2222-3333-444455556666";

/// The method and path of each HTTP request the server received.
type Log = Arc<Mutex<Vec<(String, String)>>>;

/// An FMC on a local port: its address, what it was asked, and the
/// fingerprint of its certificate.
async fn fmc() -> (String, Log, String) {
    let key = rcgen::KeyPair::generate().unwrap();
    let mut params = rcgen::CertificateParams::new(vec!["fmc-test.invalid".to_string()]).unwrap();
    params.distinguished_name = rcgen::DistinguishedName::new();
    // Most general first, as certificates are usually written.
    params
        .distinguished_name
        .push(rcgen::DnType::OrganizationName, "Example Lab");
    params
        .distinguished_name
        .push(rcgen::DnType::CommonName, "fmc-test.invalid");
    let cert = params.self_signed(&key).unwrap();
    let fingerprint = CertPin::fingerprint(cert.der());
    let der = rustls_pki_types::CertificateDer::from(cert.der().to_vec());
    let key_der = rustls_pki_types::PrivateKeyDer::try_from(key.serialize_der()).unwrap();
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ServerConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![der], key_der)
        .unwrap();
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(config));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = listener.local_addr().unwrap().port();
    let log: Log = Arc::default();
    let seen = Arc::clone(&log);
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let seen = Arc::clone(&seen);
            tokio::spawn(async move {
                let Ok(mut tls) = acceptor.accept(tcp).await else {
                    return;
                };
                let mut buf = Vec::new();
                loop {
                    let mut chunk = [0u8; 4096];
                    let n = match tls.read(&mut chunk).await {
                        Ok(0) | Err(_) => return,
                        Ok(n) => n,
                    };
                    buf.extend_from_slice(&chunk[..n]);
                    while let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
                        let head = String::from_utf8_lossy(&buf[..end]).to_string();
                        buf.drain(..end + 4);
                        let mut lines = head.lines();
                        let mut first = lines.next().unwrap_or("").split_whitespace();
                        let method = first.next().unwrap_or("").to_string();
                        let path = first.next().unwrap_or("").to_string();
                        let header = |name: &str| {
                            head.lines()
                                .filter_map(|l| l.split_once(':'))
                                .find(|(k, _)| k.trim().eq_ignore_ascii_case(name))
                                .map(|(_, v)| v.trim().to_string())
                        };
                        seen.lock().unwrap().push((method.clone(), path.clone()));
                        let basic = format!(
                            "Basic {}",
                            base64::engine::general_purpose::STANDARD
                                .encode(format!("reader:{PASSWORD}"))
                        );
                        let (status, extra, body) = match path.as_str() {
                            "/api/fmc_platform/v1/auth/generatetoken" => {
                                if method == "POST"
                                    && header("authorization").as_deref() == Some(&basic)
                                {
                                    (
                                        204,
                                        format!(
                                            "X-auth-access-token: {TOKEN}\r\nDOMAIN_UUID: {DOMAIN}\r\n"
                                        ),
                                        String::new(),
                                    )
                                } else {
                                    (401, String::new(), String::new())
                                }
                            }
                            _ if header("x-auth-access-token").as_deref() != Some(TOKEN) => {
                                (401, String::new(), String::new())
                            }
                            "/api/fmc_platform/v1/info/serverversion" => (
                                200,
                                String::new(),
                                json!({"items": [{"serverVersion": "7.7.0 (build 91)", "vdbVersion": "build 400", "type": "ServerVersion"}]}).to_string(),
                            ),
                            "/api/fmc_platform/v1/info/domain" => (
                                200,
                                String::new(),
                                json!({"items": [
                                    {"uuid": DOMAIN, "name": "Global", "type": "Domain"},
                                    {"uuid": "0000aaaa-1111-2222-3333-444455550002", "name": "Global/Lab", "type": "Domain"}
                                ]})
                                .to_string(),
                            ),
                            _ => (404, String::new(), String::new()),
                        };
                        let out = format!(
                            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/json\r\n{extra}\r\n{body}",
                            body.len()
                        );
                        if tls.write_all(out.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    (format!("127.0.0.1:{port}"), log, fingerprint)
}

fn asked(log: &Log) -> Vec<(String, String)> {
    log.lock().unwrap().clone()
}

/// A kept certificate: one sign-in, then the version and the domains.
#[tokio::test]
async fn a_reachable_fmc_with_its_kept_certificate_signs_in_and_says_its_version() {
    let (host, log, fp) = fmc().await;
    let r = conntest::test_fmc(&host, false, "reader", PASSWORD, Some(&fp), None).await;
    assert!(r.reachable && r.failed_at.is_none(), "{r:?}");
    let cert = r.certificate.as_ref().unwrap();
    assert_eq!(cert.fingerprint, fp);
    assert_eq!(cert.subject, "CN=fmc-test.invalid, O=Example Lab");
    assert_eq!(cert.issuer, cert.subject, "self-signed");
    assert!(
        cert.valid_until.ends_with(" UTC") && !cert.expired,
        "{cert:?}"
    );
    assert_eq!(r.certificate_state.as_deref(), Some("kept"));
    assert!(!r.needs_trust);
    assert_eq!(r.signed_in, Some(true), "{r:?}");
    assert_eq!(r.version.as_deref(), Some("7.7.0 (build 91)"));
    assert_eq!(r.domains, ["Global", "Global/Lab"]);
    let sent = asked(&log);
    assert_eq!(
        sent.iter()
            .filter(|(_, p)| p.ends_with("/generatetoken"))
            .count(),
        1
    );
    assert!(sent.iter().skip(1).all(|(m, _)| m == "GET"), "{sent:?}");
    let shown = serde_json::to_string(&r).unwrap();
    assert!(
        !shown.contains(PASSWORD) && !shown.contains(TOKEN),
        "{shown}"
    );
}

/// A refused login is reported in plain words and sent exactly once.
#[tokio::test]
async fn a_refused_sign_in_is_sent_once_and_said_plainly() {
    let (host, log, fp) = fmc().await;
    let r = conntest::test_fmc(
        &host,
        false,
        "reader",
        "wrong-fake-password",
        Some(&fp),
        None,
    )
    .await;
    assert!(r.reachable);
    assert_eq!(r.signed_in, Some(false), "{r:?}");
    let said = r.sign_in_message.clone().unwrap();
    assert!(
        said.contains("refused the login") && said.contains("HTTP 401") && said.contains("once"),
        "{said}"
    );
    assert!(r.version.is_none() && r.domains.is_empty());
    let sent = asked(&log);
    assert_eq!(
        sent,
        [(
            "POST".to_string(),
            "/api/fmc_platform/v1/auth/generatetoken".to_string()
        )],
        "one attempt, nothing after it"
    );
}

/// No certificate kept: the test stops after the handshake, shows the
/// certificate and sends nothing until that fingerprint is trusted.
#[tokio::test]
async fn an_unknown_certificate_stops_before_the_login_until_it_is_trusted() {
    let (host, log, fp) = fmc().await;
    let r = conntest::test_fmc(&host, false, "reader", PASSWORD, None, None).await;
    assert!(r.reachable && r.needs_trust, "{r:?}");
    assert_eq!(r.certificate_state.as_deref(), Some("new"));
    assert_eq!(r.certificate.as_ref().unwrap().fingerprint, fp);
    assert_eq!(r.signed_in, None);
    // A handshake only: no request at all reached the server.
    assert!(asked(&log).is_empty(), "{:?}", asked(&log));
    // A fingerprint other than the one presented is no acceptance.
    let other = "ab".repeat(32);
    let r = conntest::test_fmc(&host, false, "reader", PASSWORD, None, Some(&other)).await;
    assert!(r.needs_trust && r.signed_in.is_none() && !r.notes.is_empty());
    assert!(asked(&log).is_empty());
    // Trusted: one sign-in.
    let r = conntest::test_fmc(&host, false, "reader", PASSWORD, None, Some(&fp)).await;
    assert_eq!(r.certificate_state.as_deref(), Some("trusted"));
    assert_eq!(r.signed_in, Some(true), "{r:?}");
    assert_eq!(
        asked(&log)
            .iter()
            .filter(|(_, p)| p.ends_with("/generatetoken"))
            .count(),
        1
    );
}

/// A certificate other than the one kept: both fingerprints, nothing sent.
#[tokio::test]
async fn a_changed_certificate_is_refused_with_both_fingerprints() {
    let (host, log, fp) = fmc().await;
    let was = "cd".repeat(32);
    match conntest::gate(&host, Some(&was), None, conntest::REACH_TIMEOUT).await {
        Gate::Stop(r) => {
            assert_eq!(r.certificate_state.as_deref(), Some("changed"));
            assert!(r.needs_trust);
            assert_eq!(r.kept_fingerprint.as_deref(), Some(was.as_str()));
            assert_eq!(r.certificate.as_ref().unwrap().fingerprint, fp);
        }
        Gate::Go { .. } => panic!("a changed certificate let the login through"),
    }
    let r = conntest::test_fmc(&host, false, "reader", PASSWORD, Some(&was), None).await;
    assert!(r.signed_in.is_none());
    assert!(asked(&log).is_empty(), "{:?}", asked(&log));
}

/// Unreachable at each step, said in plain words.
#[tokio::test]
async fn an_unreachable_host_says_where_it_failed() {
    let closed = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = closed.local_addr().unwrap().port();
    drop(closed);
    let r = conntest::test_fmc(
        &format!("127.0.0.1:{port}"),
        false,
        "reader",
        PASSWORD,
        None,
        None,
    )
    .await;
    assert!(!r.reachable);
    assert_eq!(r.failed_at.as_deref(), Some("tcp"));
    let said = r.reach_message.unwrap();
    assert!(
        said.contains("refused the connection") && said.contains(&format!("port {port}")),
        "{said}"
    );
    let r = conntest::test_fmc("no-such-fmc.invalid", false, "reader", PASSWORD, None, None).await;
    assert_eq!(r.failed_at.as_deref(), Some("dns"), "{r:?}");
    assert!(r.reach_message.unwrap().contains("could not be looked up"));
    // Something that answers, but not with TLS.
    let plain = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let port = plain.local_addr().unwrap().port();
    tokio::spawn(async move {
        while let Ok((mut s, _)) = plain.accept().await {
            let _ = s
                .write_all(b"HTTP/1.1 400 Bad Request\r\nContent-Length: 0\r\n\r\n")
                .await;
        }
    });
    let r = conntest::test_fmc(
        &format!("127.0.0.1:{port}"),
        false,
        "reader",
        PASSWORD,
        None,
        None,
    )
    .await;
    assert_eq!(r.failed_at.as_deref(), Some("tls"), "{r:?}");
    assert!(r
        .reach_message
        .unwrap()
        .contains("secure (TLS) connection failed"));
}
