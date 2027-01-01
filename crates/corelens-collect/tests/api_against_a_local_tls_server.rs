//! The API collectors against a local TLS server with
//! two throwaway certificates (made here, never committed). The server
//! answers as an FMC, a FortiGate and a PAN-OS firewall would, in the
//! shapes of their vendors' API documentation — not captured from the lab.
//! Invented names and documentation addresses; obviously fake secrets.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use base64::Engine as _;
use corelens_collect::api::{run_device, run_fmc, ApiKind, ApiLogin, PinPolicy};
use corelens_collect::tables::normalise_all;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TOKEN: &str = "fake-token-not-a-secret";
const DOMAIN: &str = "d-fake-domain";
const PANOS_KEY: &str = "fake-panos-key-not-a-secret";

/// Every PAN-OS request's type and command, as each server (by its port)
/// received them. Kept per server: the tests run side by side, and one
/// test's requests must not show up in another's.
static PANOS_ASKED: std::sync::Mutex<BTreeMap<u16, Vec<(String, String)>>> =
    std::sync::Mutex::new(BTreeMap::new());
/// Every PAN-OS request line's method and target, which a web server's
/// access log keeps, per server.
static PANOS_LINES: std::sync::Mutex<BTreeMap<u16, Vec<String>>> =
    std::sync::Mutex::new(BTreeMap::new());

fn panos_lines(port: u16) -> Vec<String> {
    PANOS_LINES
        .lock()
        .unwrap()
        .get(&port)
        .cloned()
        .unwrap_or_default()
}

fn panos_asked(port: u16) -> Vec<(String, String)> {
    PANOS_ASKED
        .lock()
        .unwrap()
        .get(&port)
        .cloned()
        .unwrap_or_default()
}

/// A query string's `name=value` pairs, percent-decoded.
fn query_pairs(q: &str) -> BTreeMap<String, String> {
    let decode = |s: &str| {
        let b = s.as_bytes();
        let mut out = Vec::new();
        let mut i = 0;
        while i < b.len() {
            match b[i] {
                b'%' if i + 2 < b.len() => {
                    out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap_or(b'?'));
                    i += 3;
                }
                b'+' => {
                    out.push(b' ');
                    i += 1;
                }
                c => {
                    out.push(c);
                    i += 1;
                }
            }
        }
        String::from_utf8_lossy(&out).to_string()
    };
    q.split('&')
        .filter_map(|kv| kv.split_once('='))
        .map(|(k, v)| (decode(k), decode(v)))
        .collect()
}

/// A PAN-OS firewall's XML API: keygen, then op commands with the key.
/// The parameters come from the query and a form body alike; keygen is
/// answered only over POST, and the key only from the `X-PAN-KEY` header.
fn panos_answer(
    method: &str,
    target: &str,
    body: &str,
    headers: &BTreeMap<String, String>,
    port: u16,
) -> (u16, String) {
    PANOS_LINES
        .lock()
        .unwrap()
        .entry(port)
        .or_default()
        .push(format!("{method} {target}"));
    let mut q = query_pairs(target.split_once('?').map(|(_, q)| q).unwrap_or(""));
    if !body.is_empty() {
        q.extend(query_pairs(body));
    }
    let kind = q.get("type").cloned().unwrap_or_default();
    PANOS_ASKED
        .lock()
        .unwrap()
        .entry(port)
        .or_default()
        .push((kind.clone(), q.get("cmd").cloned().unwrap_or_default()));
    let ok =
        |inner: &str| format!("<response status=\"success\"><result>{inner}</result></response>");
    if kind == "keygen" {
        if method != "POST" {
            return (
                405,
                "<response status=\"error\"><msg>keygen over POST</msg></response>".into(),
            );
        }
        return if q.get("user").map(String::as_str) == Some("reader")
            && q.get("password").map(String::as_str) == Some("not-a-real-password")
        {
            (200, ok(&format!("<key>{PANOS_KEY}</key>")))
        } else {
            (403, "<response status=\"error\" code=\"403\"><result><msg>Invalid Credential</msg></result></response>".into())
        };
    }
    if headers.get("x-pan-key").map(String::as_str) != Some(PANOS_KEY) {
        return (403, "<response status=\"error\" code=\"403\"><result><msg>Invalid Credential</msg></result></response>".into());
    }
    if kind != "op" {
        return (
            400,
            "<response status=\"error\"><msg>not an op request</msg></response>".into(),
        );
    }
    let body = match q.get("cmd").map(String::as_str).unwrap_or("") {
        "<show><vpn><flow></flow></vpn></show>" => ok("<total>1</total><num_ipsec>1</num_ipsec><IPSec><entry><name>TUN-HQ</name><id>1</id><gwid>1</gwid><inner-if>tunnel.1</inner-if><outer-if>ethernet1/1</outer-if><localip>203.0.113.10</localip><peerip>192.0.2.30</peerip><state>active</state><mon>off</mon></entry></IPSec><SSL-VPN/>"),
        "<show><vpn><ike-sa></ike-sa></vpn></show>" => ok("<entry><gwid>1</gwid><name>GW-HQ</name><peer>192.0.2.30</peer><role>Init</role><algo>PSK/DH14/A256/SHA256</algo><stat>Established</stat><version>v2</version></entry>"),
        "<show><vlan>all</vlan></show>" => ok("<entry name=\"VL-LAB\"><vif>vlan.30</vif><members><member>ethernet1/5.30</member></members></entry>"),
        "<show><routing><protocol><bgp><peer></peer></bgp></protocol></routing></show>" => ok("<entry peer=\"ISP-A\" vr=\"default\"><peer-router-id>198.51.100.1</peer-router-id><remote-as>64500</remote-as><status>Established</status><peer-address>198.51.100.1:179</peer-address></entry>"),
        // OSPF off: the firewall answers an error, which is that command's alone.
        "<show><routing><protocol><ospf><neighbor></neighbor></ospf></protocol></routing></show>" => "<response status=\"error\"><msg><line>OSPF is not enabled</line></msg></response>".into(),
        _ => ok(""),
    };
    (200, body)
}

fn login() -> ApiLogin {
    ApiLogin {
        username: "reader".into(),
        secret: "not-a-real-password".into(),
        port: None,
        kind: ApiKind::Rest,
    }
}

/// What the person's approval comes to: the policy that holds `host` to the
/// certificate it shows now, read without sending anything.
async fn approved(host: &str) -> PinPolicy {
    let seen = corelens_collect::api::conntest::reach(host, std::time::Duration::from_secs(10))
        .await
        .expect("the certificate");
    PinPolicy::Pinned(seen.fingerprint)
}

/// The fingerprint a person approved for `host`, as `collect_for` asks for it.
async fn kept(host: &str) -> Option<String> {
    match approved(host).await {
        PinPolicy::Pinned(f) => Some(f),
        _ => None,
    }
}

struct Server {
    port: u16,
    /// Requests that carried a credential (Basic or bearer).
    credentialed: Arc<AtomicUsize>,
}

fn answer(
    method: &str,
    path: &str,
    headers: &BTreeMap<String, String>,
    body: &str,
    port: u16,
) -> (u16, Vec<(String, String)>, String) {
    let basic = format!(
        "Basic {}",
        base64::engine::general_purpose::STANDARD.encode("reader:not-a-real-password")
    );
    let base = format!("/api/fmc_config/v1/domain/{DOMAIN}");
    let items = |v: Value| {
        json!({"items": v, "paging": {"offset": 0, "limit": 1000, "count": 1, "pages": 1}})
            .to_string()
    };
    if method == "POST" && path == "/api/fmc_platform/v1/auth/generatetoken" {
        return if headers.get("authorization") == Some(&basic) {
            (
                204,
                vec![
                    ("X-auth-access-token".into(), TOKEN.into()),
                    ("DOMAIN_UUID".into(), DOMAIN.into()),
                ],
                String::new(),
            )
        } else {
            (401, vec![], String::new())
        };
    }
    if let Some(rest) = path.strip_prefix(&base) {
        if headers.get("x-auth-access-token").map(String::as_str) != Some(TOKEN) {
            return (401, vec![], String::new());
        }
        let (p, q) = rest.split_once('?').unwrap_or((rest, ""));
        return (
            200,
            vec![],
            match p {
                "/devices/devicerecords" => items(json!([{"id": "dev-9", "name": "OTHER-FTD", "hostName": "198.51.100.9"}, {"id": "dev-1", "name": "FTD1", "hostName": "192.0.2.60"}])),
                "/assignment/policyassignments" => items(json!([{"policy": {"type": "AccessPolicy", "id": "pol-1", "name": "EDGE-POLICY"}, "targets": [{"id": "dev-1", "type": "Device", "name": "FTD1"}]}])),
                "/policy/accesspolicies/pol-1" => json!({"id": "pol-1", "defaultAction": {"action": "BLOCK"}}).to_string(),
                // Two pages, so paging is followed.
                "/policy/accesspolicies/pol-1/accessrules" if !q.contains("offset=1") => json!({
                    "items": [{"name": "web-in", "action": "ALLOW", "enabled": true, "metadata": {"ruleIndex": 1},
                        "sourceZones": {"objects": [{"name": "OUTSIDE"}]}, "destinationZones": {"objects": [{"name": "INSIDE"}]},
                        "destinationNetworks": {"objects": [{"name": "WEB-01"}]}, "destinationPorts": {"objects": [{"name": "HTTPS"}]}}],
                    "paging": {"offset": 0, "limit": 1, "count": 2, "pages": 2, "next": [format!("https://127.0.0.1:{port}{base}/policy/accesspolicies/pol-1/accessrules?expanded=true&limit=1&offset=1")]}
                }).to_string(),
                "/policy/accesspolicies/pol-1/accessrules" => items(json!([{"name": "ssh-admin", "action": "BLOCK", "enabled": true, "metadata": {"ruleIndex": 2},
                    "destinationPorts": {"literals": [{"type": "PortLiteral", "port": "22", "protocol": "6"}]}}])),
                // As an FMC 7.7 answers: an interface names its zone by id
                // alone, and a subinterface's name is its parent's.
                "/devices/devicerecords/dev-1/physicalinterfaces" => items(json!([
                    {"type": "PhysicalInterface", "name": "GigabitEthernet0/0", "ifname": "outside", "securityZone": {"id": "zone-out", "type": "SecurityZone"}},
                    {"type": "PhysicalInterface", "name": "GigabitEthernet0/1", "ifname": "inside", "securityZone": {"id": "zone-in", "type": "SecurityZone"}}])),
                "/devices/devicerecords/dev-1/subinterfaces" => items(json!([
                    {"type": "SubInterface", "name": "GigabitEthernet0/1", "subIntfId": 46, "vlanId": 46, "ifname": "lab", "securityZone": {"id": "zone-in", "type": "SecurityZone"}}])),
                "/object/securityzones" => items(json!([
                    {"id": "zone-out", "name": "OUTSIDE", "type": "SecurityZone", "interfaceMode": "ROUTED"},
                    {"id": "zone-in", "name": "INSIDE", "type": "SecurityZone", "interfaceMode": "ROUTED"}])),
                "/object/networkaddresses" => items(json!([{"name": "WEB-01", "value": "10.9.9.20", "type": "Host"}])),
                "/object/networkgroups" => items(json!([])),
                "/object/protocolportobjects" => items(json!([{"name": "HTTPS", "protocol": "TCP", "port": "443"}])),
                "/object/portobjectgroups" => items(json!([])),
                _ => return (404, vec![], String::new()),
            },
        );
    }
    if path == "/api/" || path.starts_with("/api/?") {
        let (status, body) = panos_answer(method, path, body, headers, port);
        return (status, vec![], body);
    }
    // AOS-CX REST: a login for a session cookie. A switch with no VSF or
    // VSX answers those resources with HTTP 400 and this text, as a
    // virtual AOS-CX 10.16 does.
    if let Some(rest) = path.strip_prefix("/rest/v10.13/") {
        let p = rest.split('?').next().unwrap_or(rest);
        if method == "POST" && p == "login" {
            return if path.contains("password=not-a-real-password") {
                (
                    200,
                    vec![(
                        "Set-Cookie".into(),
                        "id=cx-session; Path=/; HttpOnly".into(),
                    )],
                    String::new(),
                )
            } else {
                (401, vec![], String::new())
            };
        }
        if method == "POST" && p == "logout" {
            return (200, vec![], String::new());
        }
        if headers.get("cookie").map(String::as_str) != Some("id=cx-session") {
            return (401, vec![], String::new());
        }
        return match p {
            "firmware" => (200, vec![], json!({"current_version": "Virtual.10.16.1006"}).to_string()),
            "system" => (200, vec![], json!({"hostname": "cxa", "platform_name": "X86-64"}).to_string()),
            "system/interfaces" => (200, vec![], json!({"1/1/1": {"name": "1/1/1", "admin_state": "up"}}).to_string()),
            "system/vsf" | "system/vsx" => (400, vec![], format!("resource or attribute: {} not found\n", p.trim_start_matches("system/"))),
            "system/vlans" => (200, vec![], json!({"1": {"id": 1, "name": "DEFAULT_VLAN_1"}, "10": {"id": 10, "name": "VLAN10"}}).to_string()),
            "system/vrfs" => (200, vec![], json!({"default": {"name": "default"}, "mgmt": {"name": "mgmt"}}).to_string()),
            _ => (404, vec![], String::new()),
        };
    }
    // FortiOS REST, with a bearer token.
    if path.starts_with("/api/v2/") {
        if headers.get("authorization").map(String::as_str)
            != Some(&format!("Bearer {}", "not-a-real-password"))
        {
            return (401, vec![], String::new());
        }
        let p = path.split('?').next().unwrap_or(path);
        return match p {
            "/api/v2/cmdb/system/zone" => (200, vec![], json!({"results": [{"name": "lan", "interface": [{"interface-name": "port2"}]}]}).to_string()),
            // FortiOS answers 424 or 500 for a feature that is off.
            "/api/v2/cmdb/firewall/vip" => (500, vec![], json!({"error": -3}).to_string()),
            "/api/v2/monitor/router/ipv4" => (200, vec![], json!({"results": [{"ip_version": 4, "type": "static", "ip_mask": "0.0.0.0/0", "gateway": "203.0.113.1", "interface": "wan1"}]}).to_string()),
            _ => (404, vec![], String::new()),
        };
    }
    (404, vec![], String::new())
}

async fn start(cert_seed: &str) -> Server {
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = rcgen::CertificateParams::new(vec![format!("{cert_seed}.invalid")])
        .unwrap()
        .self_signed(&key)
        .unwrap();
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
    let credentialed = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&credentialed);
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let counter = Arc::clone(&counter);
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
                        let mut lines = head.lines();
                        let first = lines.next().unwrap_or("");
                        let mut parts = first.split_whitespace();
                        let (method, path) = (
                            parts.next().unwrap_or("").to_string(),
                            parts.next().unwrap_or("").to_string(),
                        );
                        let headers: BTreeMap<String, String> = lines
                            .filter_map(|l| l.split_once(':'))
                            .map(|(k, v)| (k.trim().to_ascii_lowercase(), v.trim().to_string()))
                            .collect();
                        let len = headers
                            .get("content-length")
                            .and_then(|v| v.parse::<usize>().ok())
                            .unwrap_or(0);
                        if buf.len() < end + 4 + len {
                            break;
                        }
                        buf.drain(..end + 4);
                        let request_body = String::from_utf8_lossy(&buf[..len]).to_string();
                        buf.drain(..len);
                        if headers.contains_key("authorization")
                            || headers.contains_key("x-auth-access-token")
                            || headers.contains_key("x-pan-key")
                            || request_body.contains("password=")
                        {
                            counter.fetch_add(1, Ordering::SeqCst);
                        }
                        let (status, extra, body) =
                            answer(&method, &path, &headers, &request_body, port);
                        let mut out = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/json\r\n", body.len());
                        for (k, v) in extra {
                            out.push_str(&format!("{k}: {v}\r\n"));
                        }
                        out.push_str("\r\n");
                        out.push_str(&body);
                        if tls.write_all(out.as_bytes()).await.is_err() {
                            return;
                        }
                    }
                }
            });
        }
    });
    Server { port, credentialed }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_ftds_policy_is_read_from_its_fmc_and_a_changed_certificate_is_refused_before_the_password(
) {
    let a = start("fmc-a").await;
    let host = format!("127.0.0.1:{}", a.port);
    let names = vec!["192.0.2.60".to_string(), "ftd1".to_string()];
    // First contact: the certificate is read to be shown, and no login goes
    // out until the person has approved it.
    let met = run_fmc(&host, &login(), PinPolicy::Unapproved, &names).await;
    assert_eq!(
        met.failure.as_deref(),
        Some("tls_unapproved"),
        "{:?}",
        met.log
    );
    assert!(met.results.is_empty());
    assert_eq!(
        a.credentialed.load(Ordering::SeqCst),
        0,
        "a credential reached a server nobody had approved"
    );
    let shown = met.unapproved.clone().expect("the certificate to show");
    assert_eq!(met.fingerprint.as_deref(), Some(shown.fingerprint.as_str()));
    // Approved: read with that certificate, and no other.
    let run = run_fmc(
        &host,
        &login(),
        PinPolicy::Pinned(shown.fingerprint),
        &names,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    let fp = run.fingerprint.clone().expect("the certificate seen");
    assert_eq!(fp.len(), 64);
    assert!(
        run.log[0].contains("FTD1 matched, access policy EDGE-POLICY"),
        "{:?}",
        run.log
    );
    let by = |id: &str| run.results.iter().find(|r| r.id == id).unwrap();
    let rules = &by("fmc_access_rules").outcome.rows;
    assert_eq!(
        rules.len(),
        3,
        "both pages and the default action: {rules:?}"
    );
    assert_eq!(rules[0]["name"], "web-in");
    assert_eq!(rules[1]["service"], "tcp/22");
    assert_eq!(
        (rules[2]["name"].as_str(), rules[2]["action"].as_str()),
        (Some("default action"), Some("deny"))
    );
    // The rows land in the tables the way a collection writes them.
    let policy = normalise_all(&["fw_policy".to_string()], rules);
    assert_eq!(
        policy[0].columns.get("src_zones").map(String::as_str),
        Some("OUTSIDE")
    );
    assert_eq!(
        policy[0].columns.get("dst_addr").map(String::as_str),
        Some("WEB-01")
    );
    assert_eq!(
        policy[0].columns.get("services").map(String::as_str),
        Some("HTTPS")
    );
    let zones = normalise_all(&["fw_zone".to_string()], &by("fmc_interfaces").outcome.rows);
    assert_eq!(
        zones[0].columns.get("interfaces").map(String::as_str),
        Some("GigabitEthernet0/0, outside")
    );
    assert_eq!(
        zones[0].columns.get("name").map(String::as_str),
        Some("OUTSIDE")
    );
    // A subinterface is named with its number, in the zone its id names.
    assert!(
        zones.iter().any(
            |z| z.columns.get("name").map(String::as_str) == Some("INSIDE")
                && z.columns.get("interfaces").map(String::as_str)
                    == Some("GigabitEthernet0/1.46, lab")
        ),
        "{zones:?}"
    );
    let objects = normalise_all(&["fw_object".to_string()], &by("fmc_objects").outcome.rows);
    assert!(objects.iter().any(
        |o| o.columns.get("name").map(String::as_str) == Some("HTTPS")
            && o.columns.get("port_start").map(String::as_str) == Some("443")
    ));

    // Pinned to what was seen: accepted again.
    let again = run_fmc(&host, &login(), PinPolicy::Pinned(fp.clone()), &names).await;
    assert_eq!(again.failure, None, "{:?}", again.log);

    // Another certificate at an address pinned to the first: refused, and no credential sent.
    let b = start("fmc-b").await;
    let other = format!("127.0.0.1:{}", b.port);
    let refused = run_fmc(&other, &login(), PinPolicy::Pinned(fp.clone()), &names).await;
    assert_eq!(
        refused.failure.as_deref(),
        Some("tls_pin"),
        "{:?}",
        refused.log
    );
    assert!(
        refused
            .log
            .iter()
            .any(|l| l.contains("certificate changed") && l.contains(&fp)),
        "{:?}",
        refused.log
    );
    assert_eq!(
        b.credentialed.load(Ordering::SeqCst),
        0,
        "a credential reached a server whose certificate changed"
    );

    // A device the FMC does not manage is said, not guessed.
    let missing = run_fmc(
        &host,
        &login(),
        PinPolicy::Pinned(fp),
        &["192.0.2.99".to_string()],
    )
    .await;
    assert_eq!(missing.failure.as_deref(), Some("not_found"));
    // A wrong password is an auth failure, not a transport one.
    let wrong = run_fmc(
        &host,
        &ApiLogin {
            username: "reader".into(),
            secret: "wrong-password-fixture".into(),
            port: None,
            kind: ApiKind::Rest,
        },
        approved(&host).await,
        &names,
    )
    .await;
    assert_eq!(wrong.failure.as_deref(), Some("auth"), "{:?}", wrong.log);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fortigates_catalog_api_commands_run_over_rest_with_its_token() {
    let s = start("fortigate").await;
    let catalogs = corelens_catalog::load_dir(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
    )
    .unwrap();
    let fortios = catalogs.iter().find(|c| c.os == "fortios").unwrap();
    let token = ApiLogin {
        username: String::new(),
        secret: "not-a-real-password".into(),
        port: None,
        kind: ApiKind::Rest,
    };
    let run = run_device(
        fortios,
        &format!("127.0.0.1:{}", s.port),
        &token,
        approved(&format!("127.0.0.1:{}", s.port)).await,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(run.fingerprint.is_some());
    let zone = run
        .results
        .iter()
        .find(|r| r.cmd == "/api/v2/cmdb/system/zone")
        .expect("the zone command was sent");
    assert_eq!(zone.outcome.status, "ok");
    assert_eq!(zone.outcome.rows[0]["name"], "lan");
    // Paths the device does not answer are recorded as such, not fatal.
    assert!(run
        .results
        .iter()
        .any(|r| r.outcome.status == "unsupported"));
    // One endpoint's 500 is that endpoint's row; the ones after it are still asked.
    let vip = run
        .results
        .iter()
        .find(|r| r.cmd == "/api/v2/cmdb/firewall/vip")
        .expect("the vip endpoint was sent");
    assert_eq!(vip.outcome.status, "error", "{:?}", vip.outcome.error);
    let routes = run
        .results
        .iter()
        .find(|r| r.cmd == "/api/v2/monitor/router/ipv4")
        .expect("an endpoint after the failing one was still asked");
    assert_eq!(routes.outcome.status, "ok");
}

/// An AOS-CX switch with no VSF and no VSX answers those resources with
/// HTTP 400: that is those endpoints' own answer, and the resources after
/// them are still asked, each under the version the login was taken on.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_aruba_cx_s_rest_api_goes_on_past_a_resource_the_switch_does_not_have() {
    let s = start("aoscx").await;
    let catalogs = corelens_catalog::load_dir(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
    )
    .unwrap();
    let aoscx = catalogs.iter().find(|c| c.os == "aoscx").unwrap();
    let run = run_device(
        aoscx,
        &format!("127.0.0.1:{}", s.port),
        &login(),
        approved(&format!("127.0.0.1:{}", s.port)).await,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    let of = |path: &str| {
        run.results
            .iter()
            .find(|r| r.cmd == path)
            .unwrap_or_else(|| panic!("{path} was not asked: {:?}", run.log))
    };
    let vsf = of("/rest/v10.13/system/vsf");
    assert_eq!(vsf.outcome.status, "unsupported", "{:?}", vsf.outcome.error);
    let vlans = of("/rest/v10.13/system/vlans");
    assert_eq!(vlans.outcome.status, "ok");
    assert_eq!(vlans.outcome.rows.len(), 2);
}

/// As a collection runs it: an FTD reached over SSH, then its
/// FMC asked, the answers appended to the device's run as steps with their
/// tables, and the certificate returned to be remembered — then refused.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_collected_ftd_gets_its_fmc_policy_as_steps_and_its_certificate_remembered() {
    use corelens_collect::api::{collect_for, pin_id};
    use corelens_collect::run::{DeviceRun, Quiet};
    let s = start("fmc-c").await;
    let fmc = format!("127.0.0.1:{}", s.port);
    let catalogs = corelens_catalog::load_dir(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
    )
    .unwrap();
    let ftd = || DeviceRun {
        host: "192.0.2.60".into(),
        os: Some("cisco_asa".into()),
        version_text: "Cisco Firepower Threat Defense for VMware v7.4".into(),
        prompt: "FTD1#".into(),
        ..Default::default()
    };
    let mut run = ftd();
    let first = collect_for(
        &mut run,
        &catalogs,
        &login(),
        Some(&fmc),
        |_, _| None,
        &Quiet,
    )
    .await
    .expect("a certificate to approve");
    assert_eq!(
        (first.host.as_str(), first.port),
        (pin_id(&fmc).0.as_str(), s.port)
    );
    assert!(first.host.starts_with("tls:"));
    // Nobody has approved it: no login went out and nothing was read.
    assert_eq!(s.credentialed.load(Ordering::SeqCst), 0);
    assert!(run.results.is_empty());
    assert!(
        run.log
            .iter()
            .any(|l| l.contains("first contact. The login was not sent")),
        "{:?}",
        run.log
    );
    // Approved: read, and nothing more to approve.
    let fp = first.certificate.fingerprint.clone();
    let mut run = ftd();
    assert_eq!(
        collect_for(
            &mut run,
            &catalogs,
            &login(),
            Some(&fmc),
            |_, _| Some(fp.clone()),
            &Quiet
        )
        .await,
        None
    );
    let steps: Vec<(&str, &str)> = run
        .results
        .iter()
        .map(|r| (r.step.id.as_str(), r.step.feeds[0].as_str()))
        .collect();
    assert_eq!(
        steps,
        vec![
            ("fmc_access_rules", "fw_policy"),
            ("fmc_interfaces", "fw_zone"),
            ("fmc_objects", "fw_object")
        ]
    );
    // Remembered: accepted again, nothing new to remember.
    let mut again = ftd();
    assert_eq!(
        collect_for(
            &mut again,
            &catalogs,
            &login(),
            Some(&fmc),
            |_, _| Some(fp.clone()),
            &Quiet
        )
        .await,
        None
    );
    assert_eq!(again.results.len(), 3);
    // Another certificate behind a remembered one: nothing sent, nothing added, said in the log.
    let b = start("fmc-d").await;
    let mut refused = ftd();
    let other = format!("127.0.0.1:{}", b.port);
    assert_eq!(
        collect_for(
            &mut refused,
            &catalogs,
            &login(),
            Some(&other),
            |_, _| Some(fp.clone()),
            &Quiet
        )
        .await,
        None
    );
    assert!(refused.results.is_empty());
    assert!(
        refused
            .log
            .iter()
            .any(|l| l.contains("the certificate changed; nothing was sent")),
        "{:?}",
        refused.log
    );
    assert_eq!(b.credentialed.load(Ordering::SeqCst), 0);
    // An FTD with no FMC named says so; an IOS switch has no API side at all.
    let mut lone = ftd();
    assert_eq!(
        collect_for(&mut lone, &catalogs, &login(), None, |_, _| None, &Quiet).await,
        None
    );
    assert!(lone.log.iter().any(|l| l.contains("no FMC was named")));
    let mut ios = DeviceRun {
        host: "192.0.2.1".into(),
        os: Some("cisco_ios".into()),
        ..Default::default()
    };
    assert_eq!(
        collect_for(
            &mut ios,
            &catalogs,
            &login(),
            Some(&fmc),
            |_, _| None,
            &Quiet
        )
        .await,
        None
    );
    assert!(ios.results.is_empty());
}

/// A hardware FTD names itself `Cisco Firepower 1120 Threat Defense`, not
/// `Firepower Threat Defense`; the SSH side opens it as an FTD, and its FMC is
/// asked just as a virtual one's is.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_hardware_ftd_gets_its_fmc_policy_too() {
    use corelens_collect::api::collect_for;
    use corelens_collect::run::{DeviceRun, Quiet};
    let s = start("fmc-hw").await;
    let fmc = format!("127.0.0.1:{}", s.port);
    let catalogs = corelens_catalog::load_dir(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
    )
    .unwrap();
    let version = "-------------------[ FTD-1 ]--------------------\nModel                     : Cisco Firepower 1120 Threat Defense (77) Version 7.4.1 (Build 172)\n";
    let asa = catalogs.iter().find(|c| c.os == "cisco_asa").unwrap();
    assert_eq!(
        asa.session_for(version).0,
        "cisco_ftd",
        "the SSH side opens it as an FTD"
    );
    let mut run = DeviceRun {
        host: "192.0.2.60".into(),
        os: Some("cisco_asa".into()),
        version_text: version.into(),
        prompt: "FTD1>".into(),
        ..Default::default()
    };
    let fp = kept(&fmc).await;
    let waiting = collect_for(
        &mut run,
        &catalogs,
        &login(),
        Some(&fmc),
        |_, _| fp.clone(),
        &Quiet,
    )
    .await;
    assert_eq!(waiting, None);
    let steps: Vec<&str> = run.results.iter().map(|r| r.step.id.as_str()).collect();
    assert_eq!(
        steps,
        vec!["fmc_access_rules", "fmc_interfaces", "fmc_objects"],
        "{:?}",
        run.log
    );
    // With no FMC named, the run says why nothing was read.
    let mut lone = DeviceRun {
        host: "192.0.2.60".into(),
        os: Some("cisco_asa".into()),
        version_text: version.into(),
        ..Default::default()
    };
    assert_eq!(
        collect_for(&mut lone, &catalogs, &login(), None, |_, _| None, &Quiet).await,
        None
    );
    assert!(
        lone.log.iter().any(|l| l.contains("no FMC was named")),
        "{:?}",
        lone.log
    );
}

/// A FortiGate collected over SSH whose admin HTTPS is not on 443 —
/// the lab's is on 13443. The saved login names the port, and the REST side
/// is reached there and pinned against it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_fortigate_whose_api_is_not_on_443_is_reached_on_the_port_its_login_names() {
    use corelens_collect::api::collect_for;
    use corelens_collect::run::{DeviceRun, Quiet};
    let s = start("fortigate-port").await;
    let catalogs = corelens_catalog::load_dir(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
    )
    .unwrap();
    let mut run = DeviceRun {
        host: "127.0.0.1".into(),
        os: Some("fortios".into()),
        ..Default::default()
    };
    let token = ApiLogin {
        username: "api-user".into(),
        secret: "not-a-real-password".into(),
        port: Some(s.port),
        kind: ApiKind::Rest,
    };
    let first = collect_for(&mut run, &catalogs, &token, None, |_, _| None, &Quiet)
        .await
        .expect("reached, and a certificate to approve");
    assert_eq!((first.host.as_str(), first.port), ("tls:127.0.0.1", s.port));
    assert_eq!(s.credentialed.load(Ordering::SeqCst), 0);
    let fp = first.certificate.fingerprint;
    let waiting = collect_for(
        &mut run,
        &catalogs,
        &token,
        None,
        |_, _| Some(fp.clone()),
        &Quiet,
    )
    .await;
    assert_eq!(waiting, None);
    assert!(
        run.results
            .iter()
            .any(|r| r.step.cmd == "/api/v2/cmdb/system/zone" && r.outcome.status == "ok"),
        "{:?}",
        run.log
    );
}

/// A PAN-OS firewall over its XML API: a key made from the login, then
/// op show commands only, each answer read by the command's reader into
/// the rows the CLI's text gives — tunnels, VLANs, BGP peers. A feature
/// that is off is that command's error, not the run's; the key is never
/// in the log.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_palo_alto_s_xml_api_fills_the_tables_its_cli_does() {
    let s = start("panos").await;
    let catalogs = corelens_catalog::load_dir(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
    )
    .unwrap();
    let panos = catalogs.iter().find(|c| c.os == "panos").unwrap();
    let run = run_device(
        panos,
        &format!("127.0.0.1:{}", s.port),
        &login(),
        approved(&format!("127.0.0.1:{}", s.port)).await,
    )
    .await;
    assert_eq!(run.failure, None, "{:?}", run.log);
    assert!(run.fingerprint.is_some());
    let by = |id: &str| {
        run.results.iter().find(|r| r.id == id).unwrap_or_else(|| {
            panic!(
                "{id} was not asked: {:?}",
                run.results.iter().map(|r| &r.id).collect::<Vec<_>>()
            )
        })
    };
    let flow = normalise_all(
        &by("show_vpn_flow").feeds,
        &by("show_vpn_flow").outcome.rows,
    );
    assert_eq!(flow.len(), 1, "{flow:?}");
    let t = &flow[0].columns;
    assert_eq!(
        (
            t["name"].as_str(),
            t["state"].as_str(),
            t["local_ip"].as_str(),
            t["remote_ip"].as_str()
        ),
        ("TUN-HQ", "active", "203.0.113.10", "192.0.2.30")
    );
    let ike = normalise_all(
        &by("show_vpn_ike_sa").feeds,
        &by("show_vpn_ike_sa").outcome.rows,
    );
    assert_eq!(
        (
            ike[0].columns["name"].as_str(),
            ike[0].columns["kind"].as_str(),
            ike[0].columns["state"].as_str()
        ),
        ("GW-HQ", "ike", "up")
    );
    let vlan = normalise_all(
        &by("show_vlan_all").feeds,
        &by("show_vlan_all").outcome.rows,
    );
    assert_eq!(
        (
            vlan[0].columns["vlan_id"].as_str(),
            vlan[0].columns["ports"].as_str()
        ),
        ("30", "ethernet1/5.30")
    );
    let bgp = normalise_all(
        &by("show_routing_protocol_bgp_peer").feeds,
        &by("show_routing_protocol_bgp_peer").outcome.rows,
    );
    assert_eq!(
        (
            bgp[0].columns["neighbor_ip"].as_str(),
            bgp[0].columns["state"].as_str(),
            bgp[0].columns["area_or_as"].as_str()
        ),
        ("198.51.100.1", "Established", "64500")
    );
    let ospf = by("show_routing_protocol_ospf_neighbor");
    assert_eq!(ospf.outcome.status, "unsupported", "{:?}", ospf.outcome);
    assert!(ospf.outcome.rows.is_empty());
    // Asked after the error: the run went on.
    assert!(run.results.iter().any(|r| r.id == "show_vpn_tunnel"));
    let asked = panos_asked(s.port);
    assert_eq!(
        asked.first().map(|a| a.0.as_str()),
        Some("keygen"),
        "{asked:?}"
    );
    assert!(
        asked
            .iter()
            .skip(1)
            .all(|(kind, cmd)| kind == "op" && cmd.starts_with("<show>")),
        "only op show commands: {asked:?}"
    );
    assert!(
        run.log
            .iter()
            .all(|l| !l.contains(PANOS_KEY) && !l.contains("not-a-real-password")),
        "{:?}",
        run.log
    );
    // Neither the password nor the key is in a request line, which the
    // firewall's web server and any proxy before it write down: keygen is a
    // POST with a form body, and the key travels in the X-PAN-KEY header.
    let lines = panos_lines(s.port);
    assert!(lines.iter().any(|l| l.starts_with("POST ")), "{lines:?}");
    assert!(
        lines.iter().all(|l| !l.contains(PANOS_KEY)
            && !l.contains("not-a-real-password")
            && !l.contains("password=")),
        "{lines:?}"
    );

    // A wrong password stops at keygen, as an auth failure.
    let wrong = run_device(
        panos,
        &format!("127.0.0.1:{}", s.port),
        &ApiLogin {
            username: "reader".into(),
            secret: "wrong-password-fixture".into(),
            port: None,
            kind: ApiKind::Rest,
        },
        approved(&format!("127.0.0.1:{}", s.port)).await,
    )
    .await;
    assert_eq!(wrong.failure.as_deref(), Some("auth"), "{:?}", wrong.log);
    assert!(wrong.results.is_empty());
}

/// In a collection a Palo Alto's XML API is asked only what its plan holds
/// and SSH gave no rows for: a VPN flow read over SSH is not asked again,
/// and a command the plan left out is not asked at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_collected_palo_alto_is_asked_over_its_api_only_what_ssh_did_not_give() {
    use corelens_collect::api::collect_for;
    use corelens_collect::run::{CommandOutcome, DeviceRun, Quiet, StepResult};
    let s = start("panos-collect").await;
    let catalogs = corelens_catalog::load_dir(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
    )
    .unwrap();
    let panos = catalogs.iter().find(|c| c.os == "panos").unwrap();
    // A firewall with IPsec and static routes only, no OSPF and no BGP, as
    // its running configuration says in the `set` format a session can
    // leave it printing.
    let config = "set network ike gateway GW-HQ peer-address ip 192.0.2.30
set network tunnel ipsec TUN-HQ tunnel-interface tunnel.1
set network virtual-router default routing-table ip static-route to-hq destination 10.50.0.0/16
set network virtual-router default protocol bgp enable no
";
    let mut facts = corelens_collect::capabilities::initial_facts(
        panos,
        "model: PA-440\nsw-version: 11.1.4\n",
        None,
    );
    corelens_collect::capabilities::apply_probe(panos, "show_config_running", config, &mut facts);
    let plan = corelens_catalog::plan(panos, &facts);
    assert!(
        plan.steps.iter().any(|st| st.id == "show_vpn_ike_sa")
            && plan.steps.iter().any(|st| st.id == "show_vpn_gateway"),
        "{:?}",
        plan.steps.iter().map(|s| &s.id).collect::<Vec<_>>()
    );
    assert!(
        plan.steps.iter().any(|st| st.id == "show_vpn_flow")
            && !plan
                .steps
                .iter()
                .any(|st| st.id == "show_routing_protocol_bgp_peer")
    );
    let flow_step = plan
        .steps
        .iter()
        .find(|st| st.id == "show_vpn_flow")
        .unwrap()
        .clone();
    let mut run = DeviceRun {
        host: "127.0.0.1".into(),
        os: Some("panos".into()),
        plan: Some(plan),
        ..Default::default()
    };
    run.results.push(StepResult {
        step: flow_step,
        outcome: CommandOutcome {
            status: "ok".into(),
            rows: vec![json!({"name": "TUN-HQ", "state": "active"})],
            ..Default::default()
        },
    });
    let login = ApiLogin {
        username: String::new(),
        secret: PANOS_KEY.into(),
        port: Some(s.port),
        kind: ApiKind::PanosKey,
    };
    let first = collect_for(&mut run, &catalogs, &login, None, |_, _| None, &Quiet)
        .await
        .expect("reached, and a certificate to approve");
    assert_eq!(first.port, s.port);
    let fp = first.certificate.fingerprint;
    let waiting = collect_for(
        &mut run,
        &catalogs,
        &login,
        None,
        |_, _| Some(fp.clone()),
        &Quiet,
    )
    .await;
    assert_eq!(waiting, None);
    let api: Vec<&str> = run
        .results
        .iter()
        .filter(|r| r.outcome.engine.as_deref() == Some("api"))
        .map(|r| r.step.id.as_str())
        .collect();
    assert!(
        api.contains(&"show_vpn_ike_sa") && api.contains(&"show_vlan_all"),
        "{api:?} {:?}",
        run.log
    );
    assert!(
        !api.contains(&"show_vpn_flow"),
        "read over SSH already: {api:?}"
    );
    assert!(
        !api.contains(&"show_routing_protocol_bgp_peer")
            && !api.contains(&"show_routing_protocol_ospf_neighbor"),
        "not in the plan: {api:?}"
    );
    let ike = run
        .results
        .iter()
        .find(|r| r.step.id == "show_vpn_ike_sa" && r.outcome.engine.as_deref() == Some("api"))
        .unwrap();
    assert_eq!(
        (ike.step.cmd.as_str(), ike.step.feeds.as_slice()),
        ("show vpn ike-sa", &["tunnel".to_string()][..])
    );
    assert_eq!(ike.outcome.rows[0]["name"], "GW-HQ");
}

/// A login goes only to the API it was saved for. A FortiGate's token or
/// an AOS-CX switch's username and password, the run's REST login, never
/// reaches a Palo Alto, where a password would be a failed administrator
/// login on every collection; a Palo Alto's key never reaches a FortiGate.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_api_login_reaches_only_the_devices_whose_api_it_is_for() {
    use corelens_collect::api::collect_for;
    use corelens_collect::run::{DeviceRun, Quiet};
    let s = start("panos-vendor").await;
    let catalogs = corelens_catalog::load_dir(
        &std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources/catalog"),
    )
    .unwrap();
    for rest in [
        ApiLogin {
            username: String::new(),
            secret: "fake-fortigate-token".into(),
            port: Some(s.port),
            kind: ApiKind::Rest,
        },
        ApiLogin {
            username: "reader".into(),
            secret: "not-a-real-password".into(),
            port: Some(s.port),
            kind: ApiKind::Rest,
        },
    ] {
        let mut pa = DeviceRun {
            host: "127.0.0.1".into(),
            os: Some("panos".into()),
            ..Default::default()
        };
        assert_eq!(
            collect_for(&mut pa, &catalogs, &rest, None, |_, _| None, &Quiet).await,
            None
        );
        assert!(pa.results.is_empty(), "{:?}", pa.log);
        assert!(
            pa.log
                .iter()
                .any(|l| l.contains("not for this device's API")),
            "{:?}",
            pa.log
        );
    }
    let lines = panos_lines(s.port);
    assert!(
        lines.is_empty(),
        "a REST login reached the Palo Alto: {lines:?}"
    );
    let key = ApiLogin {
        username: String::new(),
        secret: PANOS_KEY.into(),
        port: Some(s.port),
        kind: ApiKind::PanosKey,
    };
    for os in ["fortios", "aoscx"] {
        let mut other = DeviceRun {
            host: "127.0.0.1".into(),
            os: Some(os.into()),
            ..Default::default()
        };
        assert_eq!(
            collect_for(&mut other, &catalogs, &key, None, |_, _| None, &Quiet).await,
            None
        );
        assert!(other.results.is_empty(), "{os}: {:?}", other.log);
    }
    let mut ftd = DeviceRun {
        host: "192.0.2.60".into(),
        os: Some("cisco_asa".into()),
        version_text: "Cisco Firepower Threat Defense".into(),
        ..Default::default()
    };
    let fmc = format!("127.0.0.1:{}", s.port);
    assert_eq!(
        collect_for(&mut ftd, &catalogs, &key, Some(&fmc), |_, _| None, &Quiet).await,
        None
    );
    assert_eq!(
        s.credentialed.load(Ordering::SeqCst),
        0,
        "a login reached a device whose API it is not for"
    );
}
