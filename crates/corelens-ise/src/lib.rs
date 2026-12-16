//! Cisco ISE, read only: why an endpoint or a user was refused, the
//! sessions up now, the endpoint record and the policy-set names.
//!
//! **GET only, by construction.** [`Ise::get`] is the one request this
//! crate makes; there is no code here that could send any other method,
//! so nothing built on it can change an ISE however it is called.
//!
//! **One host.** A client is made for the host and port the person
//! entered and builds every URL from them; a path is a fixed shape with
//! the person's MAC address or user name checked and escaped into it.
//!
//! **The certificate is pinned** the way an SSH host key is: an ISE node's
//! admin certificate is often signed by a private authority, so the leaf's
//! SHA-256 is recorded on first sight and must match after that. A
//! mismatch fails the handshake before the login is sent.
//!
//! The paths are from Cisco's ISE Monitoring (MnT) REST API, External
//! RESTful Services (ERS) and OpenAPI documentation. **Not yet met on an
//! ISE**: the XML element names are read where present and left blank where
//! not.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use serde::Serialize;
use sha2::{Digest, Sha256};
use thiserror::Error;

pub fn verified_against_hardware() -> bool {
    false
}

/// The ERS port, where ERS is served apart from the admin portal.
pub const ERS_PORT: u16 = 9060;

#[derive(Debug, Error)]
pub enum IseError {
    #[error("the certificate changed: it was {was}, it is now {now}; refusing to send the login")]
    PinMismatch { was: String, now: String },
    #[error("not signed in: {0}")]
    Auth(String),
    #[error("HTTP {0}: {1}")]
    Status(u16, String),
    #[error("{0}")]
    Transport(String),
    #[error("{0}")]
    Body(String),
    #[error("{0}")]
    Input(String),
}

// ------------------------------------------------------------------ pinning

/// What a connection accepts: whatever it is shown the first time, or one
/// known fingerprint (lower-case hex SHA-256 of the DER leaf).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pin {
    FirstUse,
    Known(String),
}

#[derive(Debug)]
struct Verifier {
    pin: Pin,
    seen: Mutex<Option<String>>,
}

fn fingerprint(der: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(der);
    h.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

impl ServerCertVerifier for Verifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let fp = fingerprint(end_entity.as_ref());
        if let Pin::Known(want) = &self.pin {
            if !want.eq_ignore_ascii_case(&fp) {
                return Err(rustls::Error::General(format!(
                    "certificate changed: pinned {want}, presented {fp}"
                )));
            }
        }
        *self.seen.lock().unwrap_or_else(|e| e.into_inner()) = Some(fp);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(
            message,
            cert,
            dss,
            &rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(
            message,
            cert,
            dss,
            &rustls::crypto::aws_lc_rs::default_provider().signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        rustls::crypto::aws_lc_rs::default_provider()
            .signature_verification_algorithms
            .supported_schemes()
    }
}

// ------------------------------------------------------------------- client

/// A host name or address, with an optional port: letters, digits, dots,
/// hyphens, and the brackets and colons of an IPv6 address.
pub fn host_ok(host: &str) -> bool {
    !host.is_empty()
        && host.len() <= 255
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | ':' | '[' | ']'))
}

/// One ISE node at one port, with the login it sends.
pub struct Ise {
    http: reqwest::Client,
    authority: String,
    username: String,
    password: String,
    verifier: Arc<Verifier>,
}

impl std::fmt::Debug for Ise {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ise")
            .field("authority", &self.authority)
            .finish_non_exhaustive()
    }
}

impl Ise {
    /// A client for `host` at `port` (443 when `None`).
    pub fn new(
        host: &str,
        port: Option<u16>,
        username: &str,
        password: &str,
        pin: Pin,
    ) -> Result<Ise, IseError> {
        let host = host.trim();
        if !host_ok(host) || host.contains('/') {
            return Err(IseError::Input(
                "the ISE address is not an address or a host name".into(),
            ));
        }
        let authority = match port {
            Some(p) if p != 443 && !host.contains(':') => format!("{host}:{p}"),
            _ => host.to_string(),
        };
        let verifier = Arc::new(Verifier {
            pin,
            seen: Mutex::new(None),
        });
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let mut config = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(|e| IseError::Transport(e.to_string()))?
            .dangerous()
            .with_custom_certificate_verifier(verifier.clone())
            .with_no_client_auth();
        config.alpn_protocols = vec![b"http/1.1".to_vec()];
        let http = reqwest::Client::builder()
            .use_preconfigured_tls(config)
            .timeout(std::time::Duration::from_secs(45))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent("Corelens")
            .build()
            .map_err(|e| IseError::Transport(e.to_string()))?;
        Ok(Ise {
            http,
            authority,
            username: username.to_string(),
            password: password.to_string(),
            verifier,
        })
    }

    /// The certificate fingerprint presented, once a request was made.
    pub fn seen(&self) -> Option<String> {
        self.verifier.seen.lock().ok().and_then(|s| s.clone())
    }

    /// The host and port, as the pin is kept under.
    pub fn authority(&self) -> &str {
        &self.authority
    }

    /// The one request this crate makes: a GET of a path on this node.
    async fn get(&self, path: &str, accept: &str) -> Result<String, IseError> {
        let url = format!("https://{}{}", self.authority, path);
        let resp = self
            .http
            .get(&url)
            .basic_auth(&self.username, Some(&self.password))
            .header("Accept", accept)
            .send()
            .await
            .map_err(|e| self.transport(e))?;
        let status = resp.status().as_u16();
        let text = resp
            .text()
            .await
            .map_err(|e| IseError::Body(e.without_url().to_string()))?;
        if status == 401 || status == 403 {
            return Err(IseError::Auth(format!("HTTP {status}")));
        }
        if status >= 400 {
            return Err(IseError::Status(status, text.chars().take(200).collect()));
        }
        Ok(text)
    }

    fn transport(&self, e: reqwest::Error) -> IseError {
        let e = e.without_url();
        let mut text = e.to_string();
        let mut cur = std::error::Error::source(&e);
        while let Some(s) = cur {
            let t = s.to_string();
            if !text.contains(&t) {
                text.push_str(": ");
                text.push_str(&t);
            }
            cur = s.source();
        }
        if let (Some(pos), Pin::Known(was)) = (text.find("presented "), &self.verifier.pin) {
            let now = text[pos + "presented ".len()..]
                .split([' ', ':', ')'])
                .next()
                .unwrap_or("")
                .to_string();
            return IseError::PinMismatch {
                was: was.clone(),
                now,
            };
        }
        IseError::Transport(text)
    }

    // ------------------------------------------------------------ MnT

    /// Authentications of one MAC address over the last `seconds` (at
    /// most five days), newest first, at most `records`.
    pub async fn auth_status(
        &self,
        mac: &str,
        seconds: u32,
        records: u32,
    ) -> Result<Vec<AuthRecord>, IseError> {
        let mac = mac_colons(mac)
            .ok_or_else(|| IseError::Input(format!("{mac} is not a MAC address")))?;
        let xml = self
            .get(
                &format!(
                    "/admin/API/mnt/AuthStatus/MACAddress/{mac}/{}/{}/All",
                    seconds.clamp(60, 432_000),
                    records.clamp(1, 100)
                ),
                "application/xml",
            )
            .await?;
        Ok(records_of(&xml, "authStatusElements")
            .into_iter()
            .map(AuthRecord::from_fields)
            .collect())
    }

    /// The sessions of one MAC address.
    pub async fn sessions_by_mac(&self, mac: &str) -> Result<Vec<Session>, IseError> {
        let mac = mac_colons(mac)
            .ok_or_else(|| IseError::Input(format!("{mac} is not a MAC address")))?;
        let xml = self
            .get(
                &format!("/admin/API/mnt/Session/MACAddress/{mac}"),
                "application/xml",
            )
            .await?;
        Ok(sessions_in(&xml))
    }

    /// The sessions of one user name.
    pub async fn sessions_by_user(&self, user: &str) -> Result<Vec<Session>, IseError> {
        let user = user_segment(user).ok_or_else(|| {
            IseError::Input("that user name is not one Corelens will put into a request".into())
        })?;
        let xml = self
            .get(
                &format!("/admin/API/mnt/Session/UserName/{user}"),
                "application/xml",
            )
            .await?;
        Ok(sessions_in(&xml))
    }

    /// Every active session. ISE releases name this call `ActiveList` or
    /// `ActiveSessionsList`; the second is asked when the first is not found.
    pub async fn active_sessions(&self) -> Result<Vec<Session>, IseError> {
        let xml = match self
            .get("/admin/API/mnt/Session/ActiveList", "application/xml")
            .await
        {
            Err(IseError::Status(404, _)) => {
                self.get(
                    "/admin/API/mnt/Session/ActiveSessionsList",
                    "application/xml",
                )
                .await?
            }
            other => other?,
        };
        Ok(sessions_in(&xml))
    }

    /// ISE's own list of failure reasons: code, cause and resolution.
    pub async fn failure_reasons(&self) -> Result<Vec<BTreeMap<String, String>>, IseError> {
        let xml = self
            .get("/admin/API/mnt/FailureReasons", "application/xml")
            .await?;
        Ok(records_of(&xml, "failureReason"))
    }

    /// The node's own answer about itself: the MnT `Version` call, which
    /// Cisco documents as the way to test the REST service and a node's
    /// credentials. Harmless: it reads nothing about any endpoint.
    pub async fn version(&self) -> Result<NodeVersion, IseError> {
        let xml = self
            .get("/admin/API/mnt/Version", "application/xml")
            .await?;
        NodeVersion::from_xml(&xml)
    }

    // ----------------------------------------------- ERS and OpenAPI

    /// The endpoint record for a MAC address, from ERS: whether ISE knows
    /// it, and its identity group's id. Asked of a client made for the ERS
    /// port.
    pub async fn endpoint(&self, mac: &str) -> Result<Option<Endpoint>, IseError> {
        let mac = mac_colons(mac)
            .ok_or_else(|| IseError::Input(format!("{mac} is not a MAC address")))?;
        let body = self
            .get(
                &format!("/ers/config/endpoint?filter=mac.EQ.{mac}"),
                "application/json",
            )
            .await?;
        let v: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| IseError::Body(e.to_string()))?;
        let Some(id) = v
            .pointer("/SearchResult/resources/0/id")
            .and_then(|x| x.as_str())
            .filter(|id| id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') && !id.is_empty())
        else {
            return Ok(None);
        };
        let body = self
            .get(&format!("/ers/config/endpoint/{id}"), "application/json")
            .await?;
        let e: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| IseError::Body(e.to_string()))?;
        let field = |k: &str| {
            e.pointer(&format!("/ERSEndPoint/{k}"))
                .map(|x| match x {
                    serde_json::Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .unwrap_or_default()
        };
        let group_id = field("groupId");
        let group = if !group_id.is_empty()
            && group_id.chars().all(|c| c.is_ascii_hexdigit() || c == '-')
        {
            self.get(
                &format!("/ers/config/endpointgroup/{group_id}"),
                "application/json",
            )
            .await
            .ok()
            .and_then(|b| serde_json::from_str::<serde_json::Value>(&b).ok())
            .and_then(|g| {
                g.pointer("/EndPointGroup/name")
                    .and_then(|n| n.as_str())
                    .map(str::to_string)
            })
            .unwrap_or_default()
        } else {
            String::new()
        };
        Ok(Some(Endpoint {
            mac: field("mac"),
            group,
            static_group: field("staticGroupAssignment") == "true",
            profile_id: field("profileId"),
        }))
    }

    /// The network access policy sets' names, from the OpenAPI (ISE 3.1 on).
    pub async fn policy_sets(&self) -> Result<Vec<String>, IseError> {
        let body = self
            .get(
                "/api/v1/policy/network-access/policy-set",
                "application/json",
            )
            .await?;
        let v: serde_json::Value =
            serde_json::from_str(&body).map_err(|e| IseError::Body(e.to_string()))?;
        Ok(v.get("response")
            .and_then(|r| r.as_array())
            .map(|a| {
                a.iter()
                    .filter_map(|p| p.get("name").and_then(|n| n.as_str()).map(str::to_string))
                    .collect()
            })
            .unwrap_or_default())
    }
}

// ------------------------------------------------------------- the answers

/// One authentication, as the AuthStatus call reports it.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AuthRecord {
    pub at: String,
    pub passed: bool,
    pub mac: String,
    pub user: String,
    pub failure_reason: String,
    /// The authentication rule matched.
    pub authentication_rule: String,
    /// The authorization rule matched.
    pub authorization_rule: String,
    pub profile: String,
    pub identity_group: String,
    pub method: String,
    pub protocol: String,
    pub network_device: String,
    pub nas_ip: String,
    pub server: String,
    /// What kind of failure it is (see [`hint`]), and what to do about it.
    pub category: String,
    pub hint: String,
}

fn other_attribute(text: &str, name: &str) -> String {
    // `other_attributes` is `Name=value:!:Name=value…`.
    text.split(":!:")
        .find_map(|kv| {
            kv.split_once('=')
                .filter(|(k, _)| k.trim() == name)
                .map(|(_, v)| v.trim().to_string())
        })
        .unwrap_or_default()
}

impl AuthRecord {
    fn from_fields(f: BTreeMap<String, String>) -> AuthRecord {
        let g = |k: &str| f.get(k).cloned().unwrap_or_default();
        let others = g("other_attributes");
        let passed = g("passed").eq_ignore_ascii_case("true");
        let authorization_rule = {
            let a = g("azn_exp_pol_matched_rule");
            if a.is_empty() {
                other_attribute(&others, "AuthorizationPolicyMatchedRule")
            } else {
                a
            }
        };
        let authentication_rule = {
            let a = g("identity_policy_matched_rule");
            if a.is_empty() {
                other_attribute(&others, "AuthenticationPolicyMatchedRule")
            } else {
                a
            }
        };
        let failure_reason = g("failure_reason");
        let (category, hint) = if passed {
            (String::new(), String::new())
        } else {
            let (c, h) = hint(
                &failure_reason,
                &authorization_rule,
                &g("calling_station_id"),
            );
            (c.to_string(), h)
        };
        AuthRecord {
            at: g("acs_timestamp"),
            passed,
            mac: g("calling_station_id"),
            user: g("user_name"),
            failure_reason,
            authentication_rule,
            authorization_rule,
            profile: g("selected_azn_profiles"),
            identity_group: g("identity_group"),
            method: g("authentication_method"),
            protocol: g("authentication_protocol"),
            network_device: g("network_device_name"),
            nas_ip: g("nas_ip_address"),
            server: g("acs_server"),
            category,
            hint,
        }
    }
}

/// One session, as the Session calls report it.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub user: String,
    pub mac: String,
    pub ip: String,
    pub nas_ip: String,
    pub server: String,
    pub audit_session_id: String,
    pub profile: String,
    pub posture: String,
}

fn sessions_in(xml: &str) -> Vec<Session> {
    let mut rows = records_of(xml, "activeSession");
    if rows.is_empty() {
        rows = records_of(xml, "sessionParameters");
    }
    rows.into_iter()
        .map(|f| {
            let g = |k: &str| f.get(k).cloned().unwrap_or_default();
            Session {
                user: g("user_name"),
                mac: g("calling_station_id"),
                ip: {
                    let ip = g("framed_ip_address");
                    if ip.is_empty() {
                        g("framed_ipv6_address")
                    } else {
                        ip
                    }
                },
                nas_ip: g("nas_ip_address"),
                server: g("server"),
                audit_session_id: g("audit_session_id"),
                profile: g("selected_azn_profiles"),
                posture: g("posture_status"),
            }
        })
        .collect()
}

/// An endpoint as ERS has it.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Endpoint {
    pub mac: String,
    pub group: String,
    pub static_group: bool,
    pub profile_id: String,
}

/// What a node says about itself through the MnT `Version` call:
/// `<product name="…"><version>…</version><type_of_node>…</type_of_node></product>`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct NodeVersion {
    pub product: String,
    pub version: String,
    /// The MnT role as documented: 0 standalone, 1 active, 2 standby,
    /// 3 not a Monitoring node.
    pub type_of_node: Option<u8>,
}

impl NodeVersion {
    pub fn from_xml(xml: &str) -> Result<NodeVersion, IseError> {
        let doc = roxmltree::Document::parse(xml)
            .map_err(|e| IseError::Body(format!("the Version answer is not XML: {e}")))?;
        let root = doc.root_element();
        if root.tag_name().name() != "product" {
            return Err(IseError::Body(format!(
                "the Version answer is a <{}>, not a <product>",
                root.tag_name().name()
            )));
        }
        let child = |name: &str| {
            root.children()
                .find(|c| c.tag_name().name() == name)
                .and_then(|c| c.text())
                .map(|t| t.trim().to_string())
                .unwrap_or_default()
        };
        Ok(NodeVersion {
            product: root.attribute("name").unwrap_or("").trim().to_string(),
            version: child("version"),
            type_of_node: child("type_of_node").parse().ok(),
        })
    }

    /// The node's Monitoring role in words.
    pub fn role(&self) -> &'static str {
        match self.type_of_node {
            Some(0) => "a standalone Monitoring node",
            Some(1) => "the active Monitoring node",
            Some(2) => "the standby Monitoring node",
            Some(3) => "not a Monitoring node: authentication status and sessions are read from the node with the Monitoring persona",
            _ => "a node of unknown role",
        }
    }
}

/// Every element named `tag`, as its children's names and texts.
pub fn records_of(xml: &str, tag: &str) -> Vec<BTreeMap<String, String>> {
    let Ok(doc) = roxmltree::Document::parse(xml) else {
        return Vec::new();
    };
    doc.descendants()
        .filter(|n| n.is_element() && n.tag_name().name() == tag)
        .map(|n| {
            let mut m = BTreeMap::new();
            for a in n.attributes() {
                m.insert(a.name().to_string(), a.value().to_string());
            }
            for c in n.children().filter(|c| c.is_element()) {
                let text: String = c
                    .descendants()
                    .filter(|d| d.is_text())
                    .filter_map(|d| d.text())
                    .collect::<Vec<_>>()
                    .join(" ");
                m.insert(c.tag_name().name().to_string(), text.trim().to_string());
            }
            m
        })
        .collect()
}

/// `aabb.ccdd.eeff`, `AA-BB-CC-DD-EE-FF` or `aabbccddeeff` as
/// `AA:BB:CC:DD:EE:FF`, the form the MnT paths take; `None` for anything
/// that is not a MAC address.
pub fn mac_colons(mac: &str) -> Option<String> {
    let hex: String = mac
        .chars()
        .filter(|c| !matches!(c, ':' | '-' | '.'))
        .collect();
    if hex.len() != 12 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let up = hex.to_ascii_uppercase();
    Some(
        (0..6)
            .map(|i| &up[i * 2..i * 2 + 2])
            .collect::<Vec<_>>()
            .join(":"),
    )
}

/// A user name as one path segment: printable, no separators, escaped.
fn user_segment(user: &str) -> Option<String> {
    let u = user.trim();
    if u.is_empty()
        || u.len() > 128
        || u.chars()
            .any(|c| c.is_control() || matches!(c, '/' | '?' | '#'))
    {
        return None;
    }
    Some(
        u.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'@' | b'~') {
                    (b as char).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect(),
    )
}

/// What kind of failure a reason is, and what to change, in plain words.
/// The categories: `unknown_endpoint`, `certificate`, `credentials`,
/// `policy_rule`, `unknown_device`, `supplicant`, `other`.
pub fn hint(reason: &str, authorization_rule: &str, mac: &str) -> (&'static str, String) {
    let r = reason.to_ascii_lowercase();
    let code = reason.split_whitespace().next().unwrap_or("");
    let rule = if authorization_rule.is_empty() {
        "the authorization rule it matched"
    } else {
        authorization_rule
    };
    let mac = if mac.is_empty() { "the endpoint" } else { mac };
    if code == "22056"
        || r.contains("subject not found")
        || r.contains("unknown endpoint")
        || r.contains("could not find") && r.contains("identity")
    {
        return ("unknown_endpoint", format!("ISE does not know {mac} in the identity store the authentication rule uses. Add the endpoint ({mac}) to the endpoint identity group the authorization rule expects (Context Visibility > Endpoints > Add, or an import), or set the authentication rule's \"If user not found\" option to Continue for MAB."));
    }
    if r.contains("certificate")
        || r.contains("ssl/tls handshake")
        || r.contains("unknown ca")
        || ["12514", "12516", "12520", "12321", "12935"].contains(&code)
    {
        return ("certificate", "The TLS handshake of the EAP method failed on a certificate. Check that the client's certificate chain is in ISE's Trusted Certificates with \"Trust for client authentication\" ticked, that the client's certificate has not expired and has the EKU for client authentication, and that the client trusts the CA of ISE's EAP certificate (Administration > Certificates > System Certificates, usage EAP Authentication).".into());
    }
    if code == "15039"
        || r.contains("rejected per authorization profile")
        || r.contains("authorization profile") && r.contains("deny")
    {
        return ("policy_rule", format!("The authorization rule \"{rule}\" matched and its result is DenyAccess. Change that rule's result to the permit profile this endpoint should get, or put a rule above it that matches this endpoint (by identity group, profile or attribute)."));
    }
    if r.contains("wrong password")
        || r.contains("authentication failed") && r.contains("password")
        || ["24408", "22040", "24344"].contains(&code)
    {
        return ("credentials", "The identity store refused the password. Reset or correct the user's password, check the account is not locked or expired in the directory, and that the supplicant's saved credentials were updated.".into());
    }
    if code == "11007" || r.contains("could not locate network device") || r.contains("aaa client")
    {
        return ("unknown_device", "ISE has no network device for the switch or controller that sent the request. Add it under Administration > Network Resources > Network Devices with the address it sends from and the same RADIUS shared secret.".into());
    }
    if code == "5440" || r.contains("abandoned") || r.contains("supplicant") {
        return ("supplicant", "The endpoint stopped answering partway through EAP. Check the supplicant's configuration (EAP method, trusted server certificate) or, for a device without one, that MAB is enabled on the port.".into());
    }
    ("other", "Look the reason up under Operations > RADIUS > Live Logs for this endpoint; its resolution text names the setting to change.".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An AuthStatus answer shaped on the MnT API documentation's example,
    /// with invented names, a documentation MAC and documentation addresses.
    const AUTH_STATUS: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<authStatusOutputList xmlns:xs="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance">
  <authStatusList key="00:00:5E:00:53:01">
    <authStatusElements>
      <passed xsi:type="xs:boolean">false</passed>
      <failed_count>1</failed_count>
      <user_name>00-00-5E-00-53-01</user_name>
      <nas_ip_address>192.0.2.2</nas_ip_address>
      <failure_reason>15039 Rejected per authorization profile</failure_reason>
      <calling_station_id>00:00:5E:00:53:01</calling_station_id>
      <nas_port>50101</nas_port>
      <identity_group>Endpoint Identity Groups:Unknown</identity_group>
      <network_device_name>SW-ACCESS-1</network_device_name>
      <acs_server>ise-node-1</acs_server>
      <authentication_method>Lookup</authentication_method>
      <authentication_protocol>Lookup</authentication_protocol>
      <selected_azn_profiles>DenyAccess</selected_azn_profiles>
      <other_attributes>ConfigVersionId=12:!:AuthenticationPolicyMatchedRule=MAB:!:AuthorizationPolicyMatchedRule=Default</other_attributes>
      <acs_timestamp>2099-01-01T10:00:00.000+00:00</acs_timestamp>
    </authStatusElements>
    <authStatusElements>
      <passed xsi:type="xs:boolean">true</passed>
      <user_name>00-00-5E-00-53-01</user_name>
      <calling_station_id>00:00:5E:00:53:01</calling_station_id>
      <azn_exp_pol_matched_rule>Corp-Printers</azn_exp_pol_matched_rule>
      <identity_policy_matched_rule>MAB</identity_policy_matched_rule>
      <selected_azn_profiles>PermitAccess</selected_azn_profiles>
      <acs_timestamp>2099-01-01T09:00:00.000+00:00</acs_timestamp>
    </authStatusElements>
  </authStatusList>
</authStatusOutputList>"#;

    #[test]
    fn an_auth_status_answer_becomes_records_with_a_category_and_a_hint() {
        let records: Vec<AuthRecord> = records_of(AUTH_STATUS, "authStatusElements")
            .into_iter()
            .map(AuthRecord::from_fields)
            .collect();
        assert_eq!(records.len(), 2);
        let refused = &records[0];
        assert!(!refused.passed);
        assert_eq!(refused.mac, "00:00:5E:00:53:01");
        assert_eq!(refused.nas_ip, "192.0.2.2");
        assert_eq!(refused.network_device, "SW-ACCESS-1");
        assert_eq!(
            refused.failure_reason,
            "15039 Rejected per authorization profile"
        );
        // The rules come from `other_attributes` where the fields are absent.
        assert_eq!(refused.authorization_rule, "Default");
        assert_eq!(refused.authentication_rule, "MAB");
        assert_eq!(refused.profile, "DenyAccess");
        assert_eq!(refused.category, "policy_rule");
        assert!(refused.hint.contains("\"Default\""), "{}", refused.hint);

        let accepted = &records[1];
        assert!(accepted.passed);
        assert_eq!(accepted.authorization_rule, "Corp-Printers");
        assert_eq!(accepted.authentication_rule, "MAB");
        // A pass needs no hint.
        assert!(accepted.category.is_empty() && accepted.hint.is_empty());
    }

    #[test]
    fn the_failure_reasons_list_is_read_with_its_codes() {
        let xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<failureReasonList>
  <failureReason id="15039">
    <code>15039</code>
    <cause>Selected Authorization Profile is DenyAccess</cause>
    <resolution>Check the authorization policy rules.</resolution>
  </failureReason>
  <failureReason id="22056">
    <code>22056</code>
    <cause>Subject not found in the applicable identity store(s).</cause>
    <resolution>Check the identity store.</resolution>
  </failureReason>
</failureReasonList>"#;
        let reasons = records_of(xml, "failureReason");
        assert_eq!(reasons.len(), 2);
        assert_eq!(reasons[0].get("id").map(String::as_str), Some("15039"));
        assert_eq!(reasons[1].get("code").map(String::as_str), Some("22056"));
        assert_eq!(
            reasons[1].get("cause").map(String::as_str),
            Some("Subject not found in the applicable identity store(s).")
        );
        // Not XML: nothing, rather than a panic.
        assert!(records_of("<unclosed", "failureReason").is_empty());
    }

    #[test]
    fn each_kind_of_failure_names_its_category() {
        let mac = "00:00:5E:00:53:01";
        for (reason, category) in [
            ("22056 Subject not found in the applicable identity store(s)", "unknown_endpoint"),
            ("12514 EAP-TLS failed SSL/TLS handshake because of an unknown CA", "certificate"),
            ("15039 Rejected per authorization profile", "policy_rule"),
            ("24408 User authentication against Active Directory failed since user has entered the wrong password", "credentials"),
            ("11007 Could not locate Network Device or AAA Client", "unknown_device"),
            ("5440 Endpoint abandoned EAP session and started new", "supplicant"),
            ("12345 Something else entirely", "other"),
        ] {
            let (c, h) = hint(reason, "Corp-Wired", mac);
            assert_eq!(c, category, "{reason}");
            assert!(!h.is_empty(), "{reason}");
        }
        assert!(hint("22056 Subject not found", "", mac).1.contains(mac));
    }

    #[test]
    fn a_mac_and_a_user_go_into_a_path_only_in_a_safe_form() {
        assert_eq!(
            mac_colons("0000.5e00.5301").as_deref(),
            Some("00:00:5E:00:53:01")
        );
        assert_eq!(
            mac_colons("00-00-5E-00-53-01").as_deref(),
            Some("00:00:5E:00:53:01")
        );
        assert_eq!(
            mac_colons("00005e005301").as_deref(),
            Some("00:00:5E:00:53:01")
        );
        assert_eq!(mac_colons("00:00:5E:00:53"), None);
        assert_eq!(mac_colons("00:00:5E:00:53:0G"), None);
        assert_eq!(mac_colons("../../admin"), None);
        assert_eq!(user_segment("CORP\\jdoe").as_deref(), Some("CORP%5Cjdoe"));
        assert_eq!(user_segment("j doe").as_deref(), Some("j%20doe"));
        for bad in ["", "a/b", "a?b", "a#b", "a\nb"] {
            assert_eq!(user_segment(bad), None, "{bad:?}");
        }
        assert!(Ise::new("ise.example.net/admin", None, "u", "p", Pin::FirstUse).is_err());
        assert!(Ise::new("ise.example.net@evil", None, "u", "p", Pin::FirstUse).is_err());
        let ise = Ise::new("ise.example.net", Some(9060), "u", "p", Pin::FirstUse).unwrap();
        assert_eq!(ise.authority(), "ise.example.net:9060");
    }

    /// The Version answer as the MnT API documentation shows it, and the
    /// role each documented value names.
    #[test]
    fn the_version_answer_is_read_with_its_role() {
        let xml = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n<product name=\"Cisco Identity Services Engine\">\n<version>3.2.0.542</version>\n<type_of_node>1</type_of_node>\n</product>";
        let v = NodeVersion::from_xml(xml).unwrap();
        assert_eq!(
            v,
            NodeVersion {
                product: "Cisco Identity Services Engine".into(),
                version: "3.2.0.542".into(),
                type_of_node: Some(1),
            }
        );
        assert_eq!(v.role(), "the active Monitoring node");
        let not_mnt = NodeVersion {
            type_of_node: Some(3),
            ..v
        };
        assert!(not_mnt.role().starts_with("not a Monitoring node"));
        assert!(NodeVersion::from_xml("<html><body>Login</body></html>").is_err());
        assert!(NodeVersion::from_xml("not xml").is_err());
    }

    /// The crate can send a GET and nothing else: the one request it makes
    /// is [`Ise::get`], and no other method appears anywhere in its code.
    #[test]
    fn no_method_but_get_is_ever_sent() {
        let source = include_str!("lib.rs");
        let code = &source[..source.find("#[cfg(test)]").expect("the tests")];
        for method in [
            ".post(",
            ".put(",
            ".patch(",
            ".delete(",
            ".head(",
            ".request(",
            "Method::",
        ] {
            assert!(!code.contains(method), "{method} in the client");
        }
        assert_eq!(code.matches(".get(&url)").count(), 1, "one request, a GET");
    }
}
