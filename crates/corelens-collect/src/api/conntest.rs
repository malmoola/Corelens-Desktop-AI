//! A connection test for a manager (an FMC, a cloud-delivered FMC, an ISE
//! node), run by hand from Settings.
//!
//! It goes in two steps, and the login is sent only in the second:
//!
//! 1. **Reach.** The name is looked up, a TCP connection is made and a TLS
//!    handshake is completed, and nothing else is sent: no request, no
//!    login. Each of the three can fail, and each failure is told apart in
//!    plain words. The certificate the server presents is read: its
//!    subject, issuer, validity and SHA-256 fingerprint.
//! 2. **Sign in, once.** Only when the certificate is the one kept for the
//!    connection, or the one the person has just accepted after seeing its
//!    fingerprint. The client is pinned to that fingerprint, so a
//!    certificate that changes between the two steps still stops the
//!    login. A refused login is reported and never tried again: a manager
//!    may lock an account out after a few failures.
//!
//! [`gate`] is the first step; the second is the caller's, because what
//! is signed in to differs ([`fmc_after_gate`] for an FMC; ISE in its own
//! crate). [`test_fmc`] is both, for an FMC.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde::Serialize;

use super::fmc_troubleshoot::Fmc;
use super::{ApiClient, ApiError, CertPin, PinPolicy};

/// How long each of the name lookup, the connection and the handshake may take.
pub const REACH_TIMEOUT: Duration = Duration::from_secs(10);

/// The certificate a server presented.
#[derive(Debug, Clone, Default, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CertInfo {
    /// Lower-case hex SHA-256 of the DER leaf, as a pin is kept.
    pub fingerprint: String,
    pub subject: String,
    pub issuer: String,
    /// `YYYY-MM-DD HH:MM UTC`, or empty where it could not be read.
    pub valid_from: String,
    pub valid_until: String,
    /// The validity has ended.
    pub expired: bool,
}

/// What a connection test found. It never holds the login.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TestReport {
    pub reachable: bool,
    /// Where reaching it failed: `dns`, `tcp` or `tls`.
    pub failed_at: Option<String>,
    /// Why it could not be reached, in plain words.
    pub reach_message: Option<String>,
    pub certificate: Option<CertInfo>,
    /// `kept` (the one kept), `trusted` (accepted now and kept), `new`
    /// (none kept yet), `changed` (not the one kept) or, for a Cisco cloud
    /// host, `public` (signed for that name by a public authority).
    pub certificate_state: Option<String>,
    /// The fingerprint kept before this test, where there was one.
    pub kept_fingerprint: Option<String>,
    /// The login waits for the person to trust the certificate shown.
    pub needs_trust: bool,
    /// `None` where no login was sent.
    pub signed_in: Option<bool>,
    pub sign_in_message: Option<String>,
    /// The manager's software version.
    pub version: Option<String>,
    /// An FMC's domains.
    pub domains: Vec<String>,
    /// An ISE node's answer about itself (product and role).
    pub node: Option<String>,
    /// Anything else worth saying: a read after sign-in that failed.
    pub notes: Vec<String>,
}

/// The outcome of the first step.
#[derive(Debug)]
pub enum Gate {
    /// The certificate is kept or accepted: sign in, pinned to `pin`.
    Go { report: TestReport, pin: String },
    /// Nothing more is sent: unreachable, or the certificate waits to be trusted.
    Stop(TestReport),
}

/// Host and port of `host`, `host:port`, an IPv6 address or `[v6]:port`.
pub fn split_authority(authority: &str) -> (String, u16) {
    let a = authority.trim();
    if let Some(rest) = a.strip_prefix('[') {
        // Only a port may follow: what a URL would read as the host after
        // the brackets is not what stands in them.
        if let Some((h, tail)) = rest.split_once(']') {
            if tail.is_empty() {
                return (h.to_string(), 443);
            }
            if let Some(port) = tail.strip_prefix(':').and_then(|p| p.parse().ok()) {
                return (h.to_string(), port);
            }
        }
    }
    match a.rsplit_once(':') {
        Some((h, p)) if !h.contains(':') => (h.to_string(), p.parse().unwrap_or(443)),
        _ => (a.to_string(), 443),
    }
}

/// Why a server could not be reached.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Unreached {
    /// `dns`, `tcp` or `tls`.
    pub stage: &'static str,
    pub message: String,
}

#[derive(Debug, Default)]
struct Capture {
    leaf: Mutex<Option<Vec<u8>>>,
}

impl ServerCertVerifier for Capture {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        // Accepted only to be read: this connection carries nothing.
        *self.leaf.lock().unwrap_or_else(|e| e.into_inner()) = Some(end_entity.to_vec());
        Ok(ServerCertVerified::assertion())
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

/// Looks the name up, connects and completes a TLS handshake, sending
/// nothing over it, and reads the certificate presented.
pub async fn reach(authority: &str, timeout: Duration) -> Result<CertInfo, Unreached> {
    let (host, port) = split_authority(authority);
    let secs = timeout.as_secs().max(1);
    let addrs: Vec<std::net::SocketAddr> = match host.parse::<std::net::IpAddr>() {
        Ok(ip) => vec![std::net::SocketAddr::new(ip, port)],
        Err(_) => match tokio::time::timeout(
            timeout,
            tokio::net::lookup_host((host.as_str(), port)),
        )
        .await
        {
            Err(_) => {
                return Err(Unreached {
                    stage: "dns",
                    message: format!(
                        "The name {host} could not be looked up: the DNS server did not answer within {secs} seconds."
                    ),
                })
            }
            Ok(Err(e)) => {
                return Err(Unreached {
                    stage: "dns",
                    message: format!(
                        "The name {host} could not be looked up: no DNS server knows it ({e}). Check the spelling, or use its address."
                    ),
                })
            }
            Ok(Ok(found)) => found.collect(),
        },
    };
    if addrs.is_empty() {
        return Err(Unreached {
            stage: "dns",
            message: format!("The name {host} has no address."),
        });
    }
    let mut last = None;
    let mut tcp = None;
    for addr in &addrs {
        match tokio::time::timeout(timeout, tokio::net::TcpStream::connect(addr)).await {
            Ok(Ok(s)) => {
                tcp = Some(s);
                break;
            }
            Ok(Err(e)) => last = Some(Err(e)),
            Err(_) => last = Some(Ok(())),
        }
    }
    let Some(tcp) = tcp else {
        let message = match last {
            Some(Err(e)) if e.kind() == std::io::ErrorKind::ConnectionRefused => format!(
                "{host} refused the connection on port {port}: nothing listens there, or a firewall turns it away."
            ),
            Some(Err(e)) => format!("Could not connect to {host} on port {port}: {e}."),
            _ => format!(
                "Nothing answered at {host} on port {port} within {secs} seconds: the address may be wrong, or a firewall drops the connection."
            ),
        };
        return Err(Unreached {
            stage: "tcp",
            message,
        });
    };
    let tls_failed = |why: String| {
        Unreached {
        stage: "tls",
        message: format!(
            "{host} answered on port {port}, but the secure (TLS) connection failed: {why}. Check that this is the HTTPS port."
        ),
    }
    };
    let std_tcp = tcp.into_std().map_err(|e| tls_failed(e.to_string()))?;
    let name = ServerName::try_from(host.clone()).map_err(|e| tls_failed(e.to_string()))?;
    let leaf = tokio::task::spawn_blocking(move || handshake(std_tcp, name, timeout))
        .await
        .map_err(|e| tls_failed(e.to_string()))?
        .map_err(tls_failed)?;
    Ok(cert_info(&leaf))
}

fn handshake(
    mut sock: std::net::TcpStream,
    name: ServerName<'static>,
    timeout: Duration,
) -> Result<Vec<u8>, String> {
    sock.set_nonblocking(false).map_err(|e| e.to_string())?;
    sock.set_read_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    sock.set_write_timeout(Some(timeout))
        .map_err(|e| e.to_string())?;
    let capture = Arc::new(Capture::default());
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let config = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(capture.clone())
        .with_no_client_auth();
    let mut conn =
        rustls::ClientConnection::new(Arc::new(config), name).map_err(|e| e.to_string())?;
    let mut failed = None;
    while conn.is_handshaking() {
        if let Err(e) = conn.complete_io(&mut sock) {
            failed = Some(match e.kind() {
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut => format!(
                    "the handshake did not finish within {} seconds",
                    timeout.as_secs().max(1)
                ),
                std::io::ErrorKind::UnexpectedEof => "the server closed the connection".into(),
                _ => e.to_string(),
            });
            break;
        }
    }
    if failed.is_none() {
        conn.send_close_notify();
        let _ = conn.complete_io(&mut sock);
    }
    let leaf = capture
        .leaf
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .take();
    // A certificate read before a later failure is still the one presented.
    match (leaf, failed) {
        (Some(l), _) => Ok(l),
        (None, Some(why)) => Err(why),
        (None, None) => Err("no certificate was presented".into()),
    }
}

/// The first step: reach the server and decide whether the login may follow.
///
/// `kept` is the fingerprint kept for the connection; `trusted` the one the
/// person accepted after it was shown, which counts only if it is the one
/// presented now.
pub async fn gate(
    authority: &str,
    kept: Option<&str>,
    trusted: Option<&str>,
    timeout: Duration,
) -> Gate {
    let mut report = TestReport {
        kept_fingerprint: kept.map(str::to_string),
        ..Default::default()
    };
    let cert = match reach(authority, timeout).await {
        Ok(c) => c,
        Err(u) => {
            report.failed_at = Some(u.stage.into());
            report.reach_message = Some(u.message);
            return Gate::Stop(report);
        }
    };
    report.reachable = true;
    let fp = cert.fingerprint.clone();
    report.certificate = Some(cert);
    let same = |a: Option<&str>| a.is_some_and(|a| a.trim().eq_ignore_ascii_case(&fp));
    if same(kept) {
        report.certificate_state = Some("kept".into());
        return Gate::Go { report, pin: fp };
    }
    if same(trusted) {
        report.certificate_state = Some("trusted".into());
        return Gate::Go { report, pin: fp };
    }
    report.certificate_state = Some(if kept.is_some() { "changed" } else { "new" }.into());
    report.needs_trust = true;
    if trusted.is_some() {
        report.notes.push(
            "The certificate presented now is not the one that was accepted: it changed again. Check this one before trusting it.".into(),
        );
    }
    Gate::Stop(report)
}

/// The first step for a public site, such as Cisco's cloud: reached, and its
/// certificate read to be shown. There is nothing for the person to accept
/// and no kept fingerprint is looked at; the sign-in that follows checks the
/// certificate against the public authorities and the host's name.
pub async fn gate_public(authority: &str, timeout: Duration) -> Gate {
    let mut report = TestReport::default();
    match reach(authority, timeout).await {
        Ok(cert) => {
            report.reachable = true;
            let pin = cert.fingerprint.clone();
            report.certificate = Some(cert);
            Gate::Go { report, pin }
        }
        Err(u) => {
            report.failed_at = Some(u.stage.into());
            report.reach_message = Some(u.message);
            Gate::Stop(report)
        }
    }
}

/// A refused or failed sign-in, in plain words. `who` is "The FMC" or the like.
pub fn sign_in_words(who: &str, e: &ApiError) -> String {
    match e {
        ApiError::Auth(why) if why.contains("401") => format!(
            "{who} refused the login ({why}): the user name, password or token is not accepted. It was sent once and not again, so this test cannot lock the account out."
        ),
        ApiError::Auth(why) if why.contains("403") => format!(
            "{who} refused this user ({why}): the login is known, but it may not use the REST API. Check the user's role and that the REST API is turned on. It was sent once and not again."
        ),
        ApiError::Auth(why) => format!("{who} did not complete the sign-in: {why}."),
        ApiError::PinMismatch { was, now } => format!(
            "The certificate changed between the check and the sign-in (it was {was}, it is now {now}), so the login was not sent."
        ),
        ApiError::NotApproved { now } => format!(
            "The certificate (SHA-256 {now}) has not been approved, so the login was not sent."
        ),
        ApiError::Status(code, _) => format!("{who} answered the sign-in with HTTP {code}."),
        ApiError::Tls(t) | ApiError::Transport(t) | ApiError::Body(t) => {
            format!("The sign-in did not complete: {t}.")
        }
    }
}

/// The second step for an FMC: one sign-in pinned to `pin`, then its version
/// and domains. `cloud` is a cloud-delivered FMC, `secret` its API token.
pub async fn fmc_after_gate(
    mut report: TestReport,
    host: &str,
    cloud: bool,
    username: &str,
    secret: &str,
    pin: &str,
) -> TestReport {
    let who = if cloud {
        "The cloud-delivered FMC"
    } else {
        "The FMC"
    };
    let policy = PinPolicy::Pinned(pin.to_string());
    let signed = if cloud {
        Fmc::cloud(host, secret).await
    } else {
        match ApiClient::new(host, policy, 30) {
            Ok(client) => match super::fmc::login(&client, username, secret).await {
                Ok(session) => Fmc::from_session(&client, session),
                Err(e) => Err(e),
            },
            Err(e) => Err(e),
        }
    };
    let fmc = match signed {
        Ok(f) => f,
        // The handshake failed: no login was sent, so none was refused.
        Err(e @ ApiError::Tls(_)) => {
            report.sign_in_message = Some(sign_in_words(who, &e));
            return report;
        }
        Err(e) => {
            report.signed_in = Some(false);
            report.sign_in_message = Some(sign_in_words(who, &e));
            return report;
        }
    };
    if cloud {
        report.certificate_state = Some("public".into());
    }
    report.signed_in = Some(true);
    report.sign_in_message = Some(format!("{who} accepted the login."));
    match fmc.about().await {
        Ok((version, domains)) => {
            report.version = version;
            report.domains = domains;
        }
        Err(e) => report
            .notes
            .push(format!("{who} did not say its version or domains: {e}.")),
    }
    report
}

/// Both steps for an FMC.
pub async fn test_fmc(
    host: &str,
    cloud: bool,
    username: &str,
    secret: &str,
    kept: Option<&str>,
    trusted: Option<&str>,
) -> TestReport {
    let first = if cloud {
        gate_public(host, REACH_TIMEOUT).await
    } else {
        gate(host, kept, trusted, REACH_TIMEOUT).await
    };
    match first {
        Gate::Stop(r) => r,
        Gate::Go { report, pin } => {
            fmc_after_gate(report, host, cloud, username, secret, &pin).await
        }
    }
}

// ------------------------------------------------------------ certificate

/// Reads a DER tag-length-value: the tag, the content, what follows.
fn tlv(b: &[u8]) -> Option<(u8, &[u8], &[u8])> {
    let (&tag, rest) = b.split_first()?;
    let (&first, rest) = rest.split_first()?;
    let (len, rest) = if first < 0x80 {
        (first as usize, rest)
    } else {
        let n = (first & 0x7f) as usize;
        if n == 0 || n > 4 || rest.len() < n {
            return None;
        }
        let len = rest[..n].iter().fold(0usize, |a, &x| (a << 8) | x as usize);
        (len, &rest[n..])
    };
    if rest.len() < len {
        return None;
    }
    Some((tag, &rest[..len], &rest[len..]))
}

/// What a certificate says about itself, from its DER. Fields that cannot
/// be read are left empty; the fingerprint is always there.
pub fn cert_info(der: &[u8]) -> CertInfo {
    let mut info = CertInfo {
        fingerprint: CertPin::fingerprint(der),
        ..Default::default()
    };
    let parsed = (|| {
        let (_, cert, _) = tlv(der)?;
        let (_, tbs, _) = tlv(cert)?;
        let mut rest = tbs;
        let (tag, _, r) = tlv(rest)?;
        if tag == 0xa0 {
            rest = r;
        }
        let (_, _, r) = tlv(rest)?; // serial number
        let (_, _, r) = tlv(r)?; // signature algorithm
        let (_, issuer, r) = tlv(r)?;
        let (_, validity, r) = tlv(r)?;
        let (_, subject, _) = tlv(r)?;
        let (t1, from, vr) = tlv(validity)?;
        let (t2, until, _) = tlv(vr)?;
        Some((name(issuer), name(subject), time(t1, from), time(t2, until)))
    })();
    if let Some((issuer, subject, from, until)) = parsed {
        info.issuer = issuer;
        info.subject = subject;
        info.valid_from = from.as_ref().map(|t| t.0.clone()).unwrap_or_default();
        if let Some((text, ms)) = until {
            info.valid_until = text;
            info.expired = ms < now_ms();
        }
    }
    info
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// A distinguished name as `CN=…, O=…, C=…`, most specific first.
fn name(mut b: &[u8]) -> String {
    let mut parts = Vec::new();
    while let Some((_, set, rest)) = tlv(b) {
        let mut s = set;
        while let Some((_, atv, r)) = tlv(s) {
            if let Some((0x06, oid, vr)) = tlv(atv) {
                if let Some((vt, value, _)) = tlv(vr) {
                    let key = match oid {
                        [0x55, 0x04, 0x03] => "CN".to_string(),
                        [0x55, 0x04, 0x06] => "C".into(),
                        [0x55, 0x04, 0x07] => "L".into(),
                        [0x55, 0x04, 0x08] => "ST".into(),
                        [0x55, 0x04, 0x0a] => "O".into(),
                        [0x55, 0x04, 0x0b] => "OU".into(),
                        [0x55, 0x04, 0x05] => "serialNumber".into(),
                        [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x09, 0x01] => {
                            "emailAddress".into()
                        }
                        other => other.iter().map(|x| format!("{x:02x}")).collect::<String>(),
                    };
                    let text = match vt {
                        0x1e => {
                            let units: Vec<u16> = value
                                .as_chunks::<2>()
                                .0
                                .iter()
                                .map(|c| u16::from_be_bytes(*c))
                                .collect();
                            String::from_utf16_lossy(&units)
                        }
                        _ => String::from_utf8_lossy(value).to_string(),
                    };
                    let text: String = text.chars().filter(|c| !c.is_control()).collect();
                    parts.push(format!("{key}={text}"));
                }
            }
            s = r;
        }
        b = rest;
    }
    parts.reverse();
    parts.join(", ")
}

/// A UTCTime (`0x17`) or GeneralizedTime (`0x18`) as text and milliseconds.
fn time(tag: u8, b: &[u8]) -> Option<(String, i64)> {
    let s = std::str::from_utf8(b).ok()?;
    let (year, rest) = match tag {
        0x17 => {
            let yy: i64 = s.get(0..2)?.parse().ok()?;
            (if yy < 50 { 2000 + yy } else { 1900 + yy }, s.get(2..)?)
        }
        0x18 => (s.get(0..4)?.parse().ok()?, s.get(4..)?),
        _ => return None,
    };
    let num = |r: std::ops::Range<usize>| rest.get(r).and_then(|x| x.parse::<i64>().ok());
    let (month, day, hour, minute) = (num(0..2)?, num(2..4)?, num(4..6)?, num(6..8)?);
    let second = num(8..10).unwrap_or(0);
    let days = days_from_civil(year, month, day);
    let ms = (((days * 24 + hour) * 60 + minute) * 60 + second) * 1000;
    Some((
        format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02} UTC"),
        ms,
    ))
}

/// Days since 1970-01-01 of a calendar date (Howard Hinnant's algorithm).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_authority_is_split_into_host_and_port() {
        assert_eq!(
            split_authority("fmc.example.net"),
            ("fmc.example.net".into(), 443)
        );
        assert_eq!(
            split_authority("192.0.2.1:8443"),
            ("192.0.2.1".into(), 8443)
        );
        assert_eq!(
            split_authority("[2001:db8::1]:9443"),
            ("2001:db8::1".into(), 9443)
        );
        assert_eq!(split_authority("2001:db8::1"), ("2001:db8::1".into(), 443));
    }

    #[test]
    fn dates_are_read_from_both_time_forms() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 3, 1), 11_017);
        let (t, ms) = time(0x17, b"271216093000Z").unwrap();
        assert_eq!(t, "2027-12-16 09:30 UTC");
        assert_eq!(ms, 1_828_949_400_000);
        assert_eq!(
            time(0x18, b"20501231235959Z").unwrap().0,
            "2050-12-31 23:59 UTC"
        );
        assert!(time(0x17, b"garbage").is_none());
    }

    #[test]
    fn something_that_is_not_a_certificate_still_has_a_fingerprint() {
        let info = cert_info(b"not a certificate");
        assert_eq!(info.fingerprint.len(), 64);
        assert!(info.subject.is_empty() && info.valid_until.is_empty());
    }
}
