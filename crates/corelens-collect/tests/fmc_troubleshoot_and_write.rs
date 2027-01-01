//! The FMC troubleshooting reads and the FMC change module against a local
//! TLS server with a throwaway certificate (made here, never committed).
//! The answers are shaped on Cisco's FMC REST API documentation; ids,
//! names and addresses are invented, and every secret is obviously fake.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine as _;
use corelens_collect::api::fmc_troubleshoot::{cdfmc_host, Fmc, Objects};
use corelens_collect::api::fmc_write::{self, Approved, Auth, Method};
use corelens_collect::api::{fmc, ApiClient, ApiError, PinPolicy};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const TOKEN: &str = "fake-token-not-a-secret";
const DOMAIN: &str = "0000aaaa-1111-2222-3333-444455556666";
const DEV1: &str = "1111aaaa-0000-0000-0000-000000000001";
const DEV2: &str = "1111aaaa-0000-0000-0000-000000000002";
const POLICY: &str = "5555eeee-0000-0000-0000-000000000001";

/// One request as the server received it.
#[derive(Debug, Clone)]
struct Req {
    method: String,
    path: String,
    headers: BTreeMap<String, String>,
    body: String,
}

type Log = Arc<Mutex<Vec<Req>>>;
type Handler = Arc<dyn Fn(&Req) -> (u16, String) + Send + Sync>;

/// What the person's approval comes to: the policy that holds `host` to the
/// certificate it shows now, read without sending anything.
async fn approved(host: &str) -> PinPolicy {
    let seen = corelens_collect::api::conntest::reach(host, std::time::Duration::from_secs(10))
        .await
        .expect("the certificate");
    PinPolicy::Pinned(seen.fingerprint)
}

/// Answers the token request, refuses anything without the token, and
/// hands the rest to `handler` with the path under the domain.
async fn start(handler: Handler) -> (String, Log) {
    let key = rcgen::KeyPair::generate().unwrap();
    let cert = rcgen::CertificateParams::new(vec!["fmc-test.invalid".to_string()])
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
    let log: Log = Arc::default();
    let seen = Arc::clone(&log);
    tokio::spawn(async move {
        while let Ok((tcp, _)) = listener.accept().await {
            let acceptor = acceptor.clone();
            let seen = Arc::clone(&seen);
            let handler = Arc::clone(&handler);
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
                        let mut first = lines.next().unwrap_or("").split_whitespace();
                        let (method, path) = (
                            first.next().unwrap_or("").to_string(),
                            first.next().unwrap_or("").to_string(),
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
                        let body = String::from_utf8_lossy(&buf[..len]).to_string();
                        buf.drain(..len);
                        let req = Req {
                            method,
                            path,
                            headers,
                            body,
                        };
                        seen.lock().unwrap().push(req.clone());
                        let (status, extra, body) = answer(&req, &handler);
                        let mut out = format!(
                            "HTTP/1.1 {status} X\r\nContent-Length: {}\r\nContent-Type: application/json\r\n",
                            body.len()
                        );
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
    (format!("127.0.0.1:{port}"), log)
}

fn answer(req: &Req, handler: &Handler) -> (u16, Vec<(String, String)>, String) {
    if req.path == "/api/fmc_platform/v1/auth/generatetoken" {
        let basic = format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode("reader:not-a-real-password")
        );
        return if req.method == "POST" && req.headers.get("authorization") == Some(&basic) {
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
    if req.headers.get("x-auth-access-token").map(String::as_str) != Some(TOKEN) {
        return (401, vec![], String::new());
    }
    let (status, body) = handler(req);
    (status, vec![], body)
}

/// The path under the domain, without the query.
fn under_domain(req: &Req) -> Option<(&str, &str)> {
    let rest = req
        .path
        .strip_prefix(&format!("/api/fmc_config/v1/domain/{DOMAIN}"))?;
    Some(rest.split_once('?').unwrap_or((rest, "")))
}

fn items(v: Value) -> String {
    let n = v.as_array().map(Vec::len).unwrap_or(0);
    json!({"items": v, "paging": {"offset": 0, "limit": 1000, "count": n, "pages": 1}}).to_string()
}

fn requests(log: &Log) -> Vec<Req> {
    log.lock().unwrap().clone()
}

// ------------------------------------------------------------ the reads

fn reads(req: &Req) -> (u16, String) {
    let Some((p, q)) = under_domain(req) else {
        return (404, String::new());
    };
    let body = match p {
        "/devices/devicerecords" => items(json!([
            {"id": DEV1, "name": "FTD-EDGE-1", "hostName": "192.0.2.60", "model": "Cisco Secure Firewall 1120",
             "sw_version": "7.4.1", "healthStatus": "red", "deploymentStatus": "DEPLOYMENT_PENDING", "ftdMode": "ROUTED"},
            {"id": DEV2, "name": "FTD-EDGE-2", "hostName": "192.0.2.61", "model": "Cisco Secure Firewall 1120",
             "sw_version": "7.4.1", "healthStatus": "green", "deploymentStatus": "DEPLOYED", "ftdMode": "ROUTED"}
        ])),
        "/deployment/deployabledevices" => items(json!([{
            "device": {"id": DEV1, "name": "FTD-EDGE-1"},
            "upToDate": false, "canBeDeployed": true, "version": "1700000000001",
            "trafficInterruption": "NO",
            "policyStatusList": [
                {"policy": {"name": "EDGE-POLICY", "type": "AccessPolicy"}, "upToDate": false},
                {"policy": {"name": "EDGE-PLATFORM", "type": "FTDPlatformSettingsPolicy"}, "upToDate": true}
            ]
        }])),
        "/devicehapairs/ftddevicehapairs" => items(json!([{
            "id": "3333cccc-0000-0000-0000-000000000001", "name": "EDGE-HA",
            "primary": {"name": "FTD-EDGE-1"}, "secondary": {"name": "FTD-EDGE-2"},
            "metadata": {"primaryStatus": {"currentStatus": "Standby"}, "secondaryStatus": {"currentStatus": "Active"}}
        }])),
        "/policy/ftds2svpns" => items(json!([
            {"id": "4444dddd-0000-0000-0000-000000000001", "name": "HQ-BRANCH", "topologyType": "POINT_TO_POINT",
             "routeBased": false, "ikeV1Enabled": false, "ikeV2Enabled": true},
            {"id": "4444dddd-0000-0000-0000-000000000002", "name": "HQ-LAB", "topologyType": "POINT_TO_POINT",
             "routeBased": true, "ikeV1Enabled": false, "ikeV2Enabled": true}
        ])),
        // The listing filtered by topology. A topology with no tunnels is
        // answered as an FMC 7.7 answers an empty listing: no `items`.
        "/health/tunnelstatuses"
            if q.contains("filter=vpnTopologyId:4444dddd-0000-0000-0000-000000000001") =>
        {
            items(json!([{
                "peerA": {"device": {"name": "FTD-EDGE-1"}, "ipAddresses": {"v4": ["203.0.113.1"]}},
                "peerB": {"device": {"name": "BRANCH-1"}, "ipAddresses": {"v4": ["198.51.100.1"]}},
                "state": "tunnel_down", "message": "IKE negotiation failed", "lastChange": 4070944800u64
            }]))
        }
        "/health/tunnelstatuses" => {
            json!({"links": {}, "paging": {"count": 0, "limit": 0, "offset": 0, "pages": 0}})
                .to_string()
        }
        "/assignment/policyassignments" => items(json!([
            {"policy": {"type": "AccessPolicy", "id": POLICY, "name": "EDGE-POLICY"}, "targets": [{"id": DEV1, "type": "Device"}]}
        ])),
        p if p == format!("/policy/accesspolicies/{POLICY}/accessrules") => items(json!([
            {"id": "6666ffff-0000-0000-0000-000000000001", "name": "web-in", "action": "ALLOW", "enabled": true,
             "metadata": {"ruleIndex": 1},
             "destinationNetworks": {"objects": [{"name": "WEB-01"}]},
             "destinationPorts": {"literals": [{"type": "PortLiteral", "port": "443", "protocol": "6"}]}},
            {"id": "6666ffff-0000-0000-0000-000000000002", "name": "deny-rest", "action": "BLOCK", "enabled": false,
             "metadata": {"ruleIndex": 2}}
        ])),
        p if p == format!("/policy/accesspolicies/{POLICY}/operational/hitcounts") => {
            assert!(q.contains(&format!("filter=deviceId:{DEV1}")), "{q}");
            items(json!([
                {"rule": {"id": "6666ffff-0000-0000-0000-000000000001"}, "hitCount": 4821, "lastHitTimeStamp": "2099-01-01T10:00:00Z"}
            ]))
        }
        _ => return (404, String::new()),
    };
    (200, body)
}

async fn signed_in() -> (Fmc, Log) {
    let (host, log) = start(Arc::new(reads)).await;
    let fmc = Fmc::on_prem(
        &host,
        "reader",
        "not-a-real-password",
        approved(&host).await,
    )
    .await
    .expect("signed in");
    (fmc, log)
}

#[tokio::test]
async fn device_health_and_what_waits_to_deploy_are_read() {
    let (fmc, log) = signed_in().await;
    assert_eq!(fmc.domain, DOMAIN);
    assert_eq!(
        fmc.seen().map(|f| f.len()),
        Some(64),
        "the certificate seen"
    );

    let devices = fmc.devices().await.expect("devices");
    assert_eq!(devices.len(), 2);
    assert_eq!(devices[0]["name"], "FTD-EDGE-1");
    assert_eq!(devices[0]["health"], "red");
    assert_eq!(devices[0]["version"], "7.4.1");
    assert_eq!(devices[0]["deploy"], "DEPLOYMENT_PENDING");

    let deployable = fmc.deployable().await.expect("deployable");
    assert_eq!(deployable.len(), 1);
    let d = &deployable[0];
    assert_eq!(d["device_id"], DEV1);
    assert_eq!(d["device"], "FTD-EDGE-1");
    assert_eq!(d["up_to_date"], "no");
    assert_eq!(d["can_deploy"], "yes");
    assert_eq!(d["version"], "1700000000001");
    // Only the policies not up to date are named as waiting.
    assert_eq!(d["pending"], "EDGE-POLICY (AccessPolicy)");

    // After the token request, every request was a GET.
    let asked = requests(&log);
    assert_eq!(asked[0].method, "POST");
    assert!(asked[1..].iter().all(|r| r.method == "GET"), "{asked:?}");
}

#[tokio::test]
async fn ha_pairs_and_vpn_tunnels_are_read_with_their_state() {
    let (fmc, _log) = signed_in().await;
    let ha = fmc.ha_pairs().await.expect("ha");
    assert_eq!(ha.len(), 1);
    assert_eq!(ha[0]["name"], "EDGE-HA");
    assert_eq!(ha[0]["primary"], "FTD-EDGE-1");
    assert_eq!(ha[0]["primary_status"], "Standby");
    assert_eq!(ha[0]["secondary_status"], "Active");

    let vpn = fmc.vpn().await.expect("vpn");
    assert_eq!(vpn.len(), 2, "{vpn:?}");
    assert_eq!(vpn[0]["topology"], "HQ-BRANCH");
    assert_eq!(vpn[0]["peer_a"], "FTD-EDGE-1");
    assert_eq!(vpn[0]["peer_a_ip"], "203.0.113.1");
    assert_eq!(vpn[0]["peer_b_ip"], "198.51.100.1");
    assert_eq!(vpn[0]["state"], "TUNNEL_DOWN");
    assert_eq!(vpn[0]["last_change"], "4070944800");
    assert_eq!(vpn[0]["message"], "IKE negotiation failed");
    assert_eq!(vpn[0]["ike_v2"], "true");
    // A topology the FMC reports no status for is unknown, not up.
    assert_eq!(vpn[1]["topology"], "HQ-LAB");
    assert_eq!(vpn[1]["state"], "UNKNOWN");
}

// ------------------------------------------------ an FMC 7.7's own shapes

const ZONE_OUT: &str = "9999aaaa-0000-0000-0000-000000000001";
const ZONE_IN: &str = "9999aaaa-0000-0000-0000-000000000002";
const NAT: &str = "5555eeee-0000-0000-0000-000000000002";

/// Answers shaped on what an FMC 7.7 answered, reduced, with invented
/// names, ids and addresses: an interface names its zone by id alone, a
/// subinterface's name is its parent's, an alert has no name or
/// description and its details are HTML, a NAT rule's section is in its
/// metadata and an interface PAT names no translated object, a listing
/// longer than a page names the next one, the audit writes `subSystem`,
/// and the first hit-count read while the FMC is still fetching them is
/// refused with HTTP 400.
fn fmc77(busy: Arc<std::sync::atomic::AtomicUsize>) -> Handler {
    Arc::new(move |req: &Req| {
        if req.path.starts_with(&format!(
            "/api/fmc_platform/v1/domain/{DOMAIN}/audit/auditrecords"
        )) {
            return (
                200,
                items(
                    json!([{"time": 4070944800u64, "subSystem": "Login", "source": "192.0.2.5",
                "username": "api-reader", "message": "Login Success"}]),
                ),
            );
        }
        let Some((p, q)) = under_domain(req) else {
            return (404, String::new());
        };
        let page2 = format!(
            "https://{}/api/fmc_config/v1/domain/{DOMAIN}/policy/ftdnatpolicies/{NAT}/manualnatrules?offset=1&limit=1&expanded=true",
            req.headers.get("host").cloned().unwrap_or_default()
        );
        let body = match p {
            "/object/securityzones" => items(json!([
                {"id": ZONE_OUT, "name": "OUTSIDE", "type": "SecurityZone", "interfaceMode": "ROUTED",
                 "interfaces": [{"id": "2222bbbb-0000-0000-0000-000000000001", "name": "GigabitEthernet0/0", "type": "PhysicalInterface"}]},
                {"id": ZONE_IN, "name": "LAB", "type": "SecurityZone", "interfaceMode": "ROUTED",
                 "interfaces": [{"id": "2222bbbb-0000-0000-0000-000000000003", "name": "GigabitEthernet0/1.46", "type": "SubInterface"}]}
            ])),
            p if p == format!("/devices/devicerecords/{DEV1}/physicalinterfaces") => items(json!([
                {"type": "PhysicalInterface", "id": "2222bbbb-0000-0000-0000-000000000001", "name": "GigabitEthernet0/0",
                 "ifname": "OUTSIDE", "enabled": true, "MTU": 1500, "mode": "NONE", "managementOnly": false,
                 "ipv4": {"static": {"address": "203.0.113.2", "netmask": "30"}}, "ipv6": {},
                 "securityZone": {"id": ZONE_OUT, "type": "SecurityZone"}},
                {"type": "PhysicalInterface", "id": "2222bbbb-0000-0000-0000-000000000002", "name": "GigabitEthernet0/2",
                 "enabled": false, "MTU": 1500, "mode": "NONE", "ipv4": {}, "ipv6": {}}
            ])),
            p if p == format!("/devices/devicerecords/{DEV1}/subinterfaces") => items(json!([
                {"type": "SubInterface", "id": "2222bbbb-0000-0000-0000-000000000003", "name": "GigabitEthernet0/1",
                 "subIntfId": 46, "vlanId": 46, "ifname": "LAB", "enabled": true, "MTU": 1500, "mode": "NONE",
                 "ipv4": {"static": {"address": "198.51.100.1", "netmask": "29"}}, "ipv6": {},
                 "securityZone": {"id": ZONE_IN, "type": "SecurityZone"}}
            ])),
            p if p == format!("/devices/devicerecords/{DEV1}/etherchannelinterfaces") => {
                json!({"links": {}, "paging": {"count": 0, "limit": 0, "offset": 0, "pages": 0}}).to_string()
            }
            "/health/alerts" => {
                assert!(q.contains(&format!("filter=deviceUUIDs:{DEV1}")), "{q}");
                items(json!([
                    {"type": "Alert", "deviceUUID": DEV1, "moduleID": "INTERFACE", "moduleUUID": "0000aaaa-0000-0000-0000-00000000000a",
                     "status": "RED", "timestamp": 4070944800u64,
                     "details": "Interface 'GigabitEthernet0/0' is not receiving any packets<br>1 subinterfaces of 'GigabitEthernet0/1' are not receiving any packets"},
                    {"type": "Alert", "deviceUUID": DEV1, "moduleID": "FXOS_HEALTH", "moduleUUID": "0000aaaa-0000-0000-0000-00000000000b",
                     "status": "GREEN", "timestamp": 4070944800u64, "details": "FXOS health check passed."}
                ]))
            }
            "/assignment/policyassignments" => items(json!([
                {"policy": {"type": "FTDNatPolicy", "id": NAT, "name": "EDGE-NAT"}, "targets": [{"id": DEV1, "type": "Device"}]}
            ])),
            p if p == format!("/policy/ftdnatpolicies/{NAT}/manualnatrules") && !q.contains("offset=1") => json!({
                "items": [{"type": "FTDManualNatRule", "id": "6666ffff-0000-0000-0000-000000000011", "natType": "STATIC", "enabled": false,
                    "metadata": {"index": 1, "section": "BEFORE_AUTO", "parentType": "FTDNatRule"},
                    "sourceInterface": {"id": ZONE_IN, "name": "LAB", "type": "SecurityZone"},
                    "destinationInterface": {"id": ZONE_OUT, "name": "OUTSIDE", "type": "SecurityZone"},
                    "originalSource": {"id": "7777aaaa-0000-0000-0000-000000000011", "name": "SRV-WEB", "type": "Host"},
                    "translatedSource": {"id": "7777aaaa-0000-0000-0000-000000000012", "name": "SRV-WEB-PUBLIC", "type": "Host"},
                    "interfaceInTranslatedSource": false, "interfaceInOriginalDestination": false}],
                "paging": {"offset": 0, "limit": 1, "count": 2, "pages": 2, "next": [page2]}
            }).to_string(),
            p if p == format!("/policy/ftdnatpolicies/{NAT}/manualnatrules") => items(json!([
                {"type": "FTDManualNatRule", "id": "6666ffff-0000-0000-0000-000000000012", "natType": "DYNAMIC", "enabled": true,
                 "metadata": {"index": 2, "section": "AFTER_AUTO", "parentType": "FTDNatRule"},
                 "sourceInterface": {"id": ZONE_IN, "name": "LAB", "type": "SecurityZone"},
                 "destinationInterface": {"id": ZONE_OUT, "name": "OUTSIDE", "type": "SecurityZone"},
                 "originalSource": {"id": "7777aaaa-0000-0000-0000-000000000013", "name": "LAB-NET", "type": "Network"},
                 "interfaceInTranslatedSource": true, "interfaceInOriginalDestination": false, "unidirectional": true}
            ])),
            p if p == format!("/policy/ftdnatpolicies/{NAT}/autonatrules") => {
                json!({"links": {}, "paging": {"count": 0, "limit": 0, "offset": 0, "pages": 0}}).to_string()
            }
            p if p == format!("/policy/accesspolicies/{POLICY}/operational/hitcounts")
                && busy.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 =>
            {
                return (400, json!({"error": {"category": "OTHER", "messages": [{"description": "Hit count operation is already under process."}], "severity": "ERROR"}}).to_string());
            }
            p if p == format!("/policy/accesspolicies/{POLICY}/operational/hitcounts") => items(json!([
                {"type": "HitCount", "hitCount": 0, "firstHitTimeStamp": " ", "lastHitTimeStamp": " ",
                 "rule": {"id": "6666ffff-0000-0000-0000-000000000001", "name": "web-in", "type": "AccessRule"},
                 "metadata": {"ruleIndex": 1}},
                {"type": "HitCount", "hitCount": 0, "firstHitTimeStamp": " ", "lastHitTimeStamp": " ",
                 "rule": {"id": "5555eeee-0000-0000-0000-0000000000ff", "name": "Default Action", "type": "AccessPolicyDefaultAction"},
                 "metadata": {"ruleIndex": 3}}
            ])),
            _ => return reads(req),
        };
        (200, body)
    })
}

#[tokio::test]
async fn an_fmc_7_7_is_read_as_it_answers() {
    let busy = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let (host, log) = start(fmc77(Arc::clone(&busy))).await;
    let fmc = Fmc::on_prem(
        &host,
        "reader",
        "not-a-real-password",
        approved(&host).await,
    )
    .await
    .expect("signed in");

    // Zones by id, subinterfaces by their own name.
    let ifaces = fmc.interfaces(DEV1).await.expect("interfaces");
    let by = |name: &str| {
        ifaces
            .iter()
            .find(|i| i["name"] == name)
            .cloned()
            .unwrap_or(Value::Null)
    };
    assert_eq!(by("GigabitEthernet0/0")["zone"], "OUTSIDE");
    assert_eq!(by("GigabitEthernet0/0")["ip"], "203.0.113.2/30");
    assert_eq!(by("GigabitEthernet0/2")["zone"], "");
    assert_eq!(by("GigabitEthernet0/2")["enabled"], "no");
    let sub = by("GigabitEthernet0/1.46");
    assert_eq!(
        (
            sub["kind"].as_str(),
            sub["zone"].as_str(),
            sub["vlan"].as_str()
        ),
        (Some("subinterface"), Some("LAB"), Some("46"))
    );
    assert_eq!(ifaces.len(), 3, "an empty listing has no items: {ifaces:?}");

    // An alert is named by its module and described by its details, as text.
    let alerts = fmc.alerts(Some(DEV1)).await.expect("alerts");
    assert_eq!(alerts[0]["name"], "INTERFACE");
    assert_eq!(alerts[0]["status"], "RED");
    assert_eq!(
        alerts[0]["description"],
        "Interface 'GigabitEthernet0/0' is not receiving any packets; 1 subinterfaces of 'GigabitEthernet0/1' are not receiving any packets"
    );
    assert_eq!(alerts[1]["description"], "FXOS health check passed.");

    // Both pages of NAT rules; the section from the metadata; an interface PAT.
    let (_, policy, nat) = fmc
        .nat(DEV1, &Objects::default(), None)
        .await
        .expect("nat")
        .expect("a NAT policy");
    assert_eq!(policy, "EDGE-NAT");
    assert_eq!(nat.len(), 2, "{nat:?}");
    assert_eq!(
        (
            nat[0]["section"].as_str(),
            nat[0]["enabled"].as_str(),
            nat[0]["trans_src"].as_str()
        ),
        (Some("BEFORE_AUTO"), Some("no"), Some("SRV-WEB-PUBLIC"))
    );
    assert_eq!(
        (
            nat[1]["section"].as_str(),
            nat[1]["trans_src"].as_str(),
            nat[1]["src_if"].as_str()
        ),
        (Some("AFTER_AUTO"), Some("interface"), Some("LAB"))
    );

    // The audit's subsystem.
    let audit = fmc.audit(5).await.expect("audit");
    assert_eq!(
        (audit[0]["subsystem"].as_str(), audit[0]["user"].as_str()),
        (Some("Login"), Some("api-reader"))
    );

    // A hit-count read refused while the FMC fetches is made again; a rule
    // never hit has no last hit.
    let assigned = fmc77_with_access_policy(Arc::clone(&busy)).await;
    let (_, _, rules) = assigned
        .access_rules(DEV1, &Objects::default(), None)
        .await
        .expect("rules")
        .expect("a policy");
    assert_eq!(
        (rules[0]["hits"].as_str(), rules[0]["last_hit"].as_str()),
        (Some("0"), Some(""))
    );
    assert_eq!(
        busy.load(std::sync::atomic::Ordering::SeqCst),
        2,
        "refused once, read again once"
    );

    // Every request after the token request was a GET.
    let asked = requests(&log);
    assert!(asked[1..].iter().all(|r| r.method == "GET"), "{asked:?}");
}

/// The FMC of [`fmc77`] where the access policy is assigned (the shared
/// reads' assignment), for the hit counts.
async fn fmc77_with_access_policy(busy: Arc<std::sync::atomic::AtomicUsize>) -> Fmc {
    let inner = fmc77(busy);
    let handler: Handler = Arc::new(move |req: &Req| match under_domain(req) {
        Some(("/assignment/policyassignments", _)) => reads(req),
        _ => inner(req),
    });
    let (host, _log) = start(handler).await;
    Fmc::on_prem(
        &host,
        "reader",
        "not-a-real-password",
        approved(&host).await,
    )
    .await
    .expect("signed in")
}

#[test]
fn an_fmc_health_message_reads_as_text() {
    use corelens_collect::api::fmc_troubleshoot::plain_text;
    assert_eq!(
        plain_text("2 System feeds failed:<p><ul><li>* DNS Feed &quot;<b>Feed-A</b>&quot; failed</li><li>* URL Feed failed</li></ul>"),
        "2 System feeds failed:; * DNS Feed \"Feed-A\" failed; * URL Feed failed"
    );
    assert_eq!(
        plain_text("lina exited 1 time(s).<BR>"),
        "lina exited 1 time(s)."
    );
    assert_eq!(
        plain_text("no tags &amp; one entity"),
        "no tags & one entity"
    );
}

#[tokio::test]
async fn access_rules_carry_their_hit_counts_on_the_device() {
    let (fmc, _log) = signed_in().await;
    let (policy_id, policy, rules) = fmc
        .access_rules(DEV1, &Objects::default(), None)
        .await
        .expect("rules")
        .expect("a policy assigned");
    assert_eq!(
        (policy_id.as_str(), policy.as_str()),
        (POLICY, "EDGE-POLICY")
    );
    assert_eq!(rules.len(), 2);
    assert_eq!(rules[0]["name"], "web-in");
    assert_eq!(rules[0]["index"], "1");
    assert_eq!(rules[0]["hits"], "4821");
    assert_eq!(rules[0]["last_hit"], "2099-01-01T10:00:00Z");
    assert_eq!(rules[0]["ports"], "tcp/443");
    // A rule the hit counts do not name is unknown, not zero.
    assert_eq!(rules[1]["hits"], "unknown");
    assert_eq!(rules[1]["action"], "BLOCK");
    assert_eq!(rules[1]["enabled"], "no");
    // A device with no access policy assigned has none to read.
    assert!(fmc
        .access_rules(DEV2, &Objects::default(), None)
        .await
        .expect("read")
        .is_none());
}

#[tokio::test]
async fn a_cloud_delivered_fmc_is_reached_only_at_ciscos_regional_hosts() {
    assert_eq!(cdfmc_host("us"), Some("api.us.security.cisco.com"));
    assert_eq!(
        cdfmc_host("API.EU.SECURITY.CISCO.COM"),
        Some("api.eu.security.cisco.com")
    );
    assert_eq!(cdfmc_host("api.us.security.cisco.com.example.net"), None);
    assert_eq!(cdfmc_host("127.0.0.1"), None);
    let refused = Fmc::cloud("fmc.example.net", "fake-token").await;
    assert!(refused.is_err());
    let blank = Fmc::cloud("us", " ").await;
    assert!(blank.is_err());
}

/// A server with a certificate no public authority signed gets nothing from
/// a client that checks it as a public site, whoever it says it is.
#[tokio::test]
async fn a_public_site_s_certificate_is_checked_before_anything_is_sent() {
    let (host, log) = start(Arc::new(|_: &Req| (200, "{}".to_string()))).await;
    let client = ApiClient::new(&host, PinPolicy::PublicCa, 30).expect("client");
    let said = corelens_collect::api::fmc_write::cloud_auth(&client, "fake-token")
        .await
        .expect_err("a self-signed certificate passed for a public one");
    assert!(matches!(said, ApiError::Tls(_)), "{said:?}");
    assert!(log.lock().unwrap().is_empty(), "nothing was sent");
}

/// However a client for a Cisco cloud host is made, a kept fingerprint does
/// not stand in for the public check, and a look-alike name is not one.
#[test]
fn a_cisco_cloud_host_is_always_checked_as_a_public_site() {
    for (_, host) in corelens_collect::api::fmc_troubleshoot::CDFMC_HOSTS {
        for named in [
            host.to_string(),
            host.to_uppercase(),
            format!("{host}."),
            format!("{host}:443"),
        ] {
            for asked in [
                PinPolicy::Pinned("ab".repeat(32)),
                PinPolicy::Unapproved,
                PinPolicy::PublicCa,
            ] {
                let client = ApiClient::new(&named, asked, 30).expect("client");
                assert_eq!(*client.pin.policy_ref(), PinPolicy::PublicCa, "{named}");
            }
        }
    }
    for other in [
        "fmc.example.net",
        "api.us.security.cisco.com.example.net",
        "notsecurity.cisco.com.invalid",
        "xdefenseorchestrator.com",
        "192.0.2.10:8443",
    ] {
        let client = ApiClient::new(other, PinPolicy::Unapproved, 30).expect("client");
        assert_eq!(*client.pin.policy_ref(), PinPolicy::Unapproved, "{other}");
    }
}

// ------------------------------------------------------------ the changes

/// The state of one network object and of the deployment, as the fake FMC
/// keeps them.
#[derive(Default)]
struct World {
    object_value: String,
    task_reads: usize,
    /// The task statuses answered in turn; the last repeats.
    task_statuses: Vec<&'static str>,
    deployable: Vec<Value>,
}

fn changes(world: Arc<Mutex<World>>) -> Handler {
    Arc::new(move |req: &Req| {
        let Some((p, _q)) = under_domain(req) else {
            return (404, String::new());
        };
        let mut w = world.lock().unwrap();
        match (req.method.as_str(), p) {
            ("GET", "/object/networks/7777aaaa-0000-0000-0000-000000000001") => (
                200,
                json!({"id": "7777aaaa-0000-0000-0000-000000000001", "name": "WEB-NET", "value": w.object_value, "type": "Network",
                       "links": {"self": "https://fmc.example.net/x"}, "metadata": {"domain": {"id": DOMAIN}}})
                .to_string(),
            ),
            ("PUT", "/object/networks/7777aaaa-0000-0000-0000-000000000001") => {
                let v: Value = serde_json::from_str(&req.body).unwrap_or(Value::Null);
                w.object_value = v["value"].as_str().unwrap_or_default().to_string();
                (200, v.to_string())
            }
            ("GET", "/deployment/deployabledevices") => (200, items(Value::Array(w.deployable.clone()))),
            ("POST", "/deployment/deploymentrequests") => (
                202,
                json!({"type": "DeploymentRequest", "metadata": {"task": {"id": "8888", "taskType": "DEVICE_DEPLOYMENT"}}})
                    .to_string(),
            ),
            ("GET", "/job/taskstatuses/8888") => {
                let i = w.task_reads.min(w.task_statuses.len().saturating_sub(1));
                w.task_reads += 1;
                let status = w.task_statuses.get(i).copied().unwrap_or("Running");
                (200, json!({"id": "8888", "status": status, "message": "Deploying to FTD-EDGE-1"}).to_string())
            }
            _ => (404, json!({"error": {"messages": [{"description": "Not found"}]}}).to_string()),
        }
    })
}

async fn change_session(world: Arc<Mutex<World>>) -> (ApiClient, Auth, Log) {
    let (host, log) = start(changes(world)).await;
    let client = ApiClient::new(&host, approved(&host).await, 30).expect("client");
    let session = fmc::login(&client, "reader", "not-a-real-password")
        .await
        .expect("token");
    (client, Auth::Token(session), log)
}

fn deployable(ids: &[(&str, &str)]) -> Vec<Value> {
    ids.iter()
        .map(|(id, version)| json!({"device": {"id": id, "name": id}, "version": version, "upToDate": false}))
        .collect()
}

#[tokio::test]
async fn an_approved_change_is_sent_once_under_the_fmcs_own_domain() {
    let world = Arc::new(Mutex::new(World {
        object_value: "192.0.2.0/24".into(),
        ..Default::default()
    }));
    let (client, auth, log) = change_session(Arc::clone(&world)).await;
    let ok = Approved::after_approval("api-1", "WEB-NET", "WEB-NET").unwrap();
    let path = "/object/networks/7777aaaa-0000-0000-0000-000000000001";
    let before = fmc_write::read(&client, &auth, path).await.expect("before");
    assert_eq!(before["value"], "192.0.2.0/24");
    let body = json!({"id": "7777aaaa-0000-0000-0000-000000000001", "name": "WEB-NET", "value": "198.51.100.0/24", "type": "Network"});
    // The whole path with its placeholder is the same path.
    fmc_write::send(
        &client,
        &auth,
        &ok,
        Method::Put,
        &format!("/api/fmc_config/v1/domain/{{domainUUID}}{path}"),
        Some(&body),
    )
    .await
    .expect("put");
    assert_eq!(world.lock().unwrap().object_value, "198.51.100.0/24");
    let puts: Vec<Req> = requests(&log)
        .into_iter()
        .filter(|r| r.method == "PUT")
        .collect();
    assert_eq!(puts.len(), 1);
    assert_eq!(
        puts[0].path,
        format!("/api/fmc_config/v1/domain/{DOMAIN}{path}")
    );
    assert_eq!(serde_json::from_str::<Value>(&puts[0].body).unwrap(), body);

    // Another domain, a climb out or another host is refused before sending.
    let before_count = requests(&log).len();
    for bad in [
        format!("/api/fmc_config/v1/domain/9999ffff-0000-0000-0000-000000000000{path}"),
        "/object/../../fmc_platform/v1/x".to_string(),
        "https://example.invalid/api".to_string(),
        "object/networks".to_string(),
    ] {
        let r = fmc_write::send(&client, &auth, &ok, Method::Put, &bad, Some(&body)).await;
        assert!(r.is_err(), "{bad} was sent");
    }
    assert_eq!(requests(&log).len(), before_count);

    // A refused change is reported as the FMC said it, and not sent again.
    let gone = "/object/networks/7777aaaa-0000-0000-0000-00000000dead";
    let err = fmc_write::send(&client, &auth, &ok, Method::Delete, gone, None)
        .await
        .expect_err("404");
    assert!(err.to_string().contains("Not found"), "{err}");
    assert_eq!(
        requests(&log)
            .iter()
            .filter(|r| r.method == "DELETE")
            .count(),
        1
    );
}

#[tokio::test]
async fn a_deployment_goes_to_the_changed_devices_once_and_is_followed_to_its_end() {
    let world = Arc::new(Mutex::new(World {
        task_statuses: vec!["Running", "Running", "Deployed"],
        deployable: deployable(&[
            (DEV1, "1700000000001"),
            (DEV2, "1700000000005"),
            ("other", "1700000000009"),
        ]),
        ..Default::default()
    }));
    let (client, auth, log) = change_session(Arc::clone(&world)).await;
    let ok = Approved::after_approval("api-1", "EDGE", "EDGE").unwrap();
    let d = fmc_write::deploy_polling(
        &client,
        &auth,
        &ok,
        &[DEV1.to_string(), DEV2.to_string()],
        Duration::from_secs(30),
        Duration::from_millis(5),
    )
    .await
    .expect("deployed");
    assert!(d.ok, "{d:?}");
    assert_eq!(d.task.as_deref(), Some("8888"));
    assert_eq!(d.status, "Deployed");
    let asked = requests(&log);
    let posts: Vec<&Req> = asked
        .iter()
        .filter(|r| r.path.ends_with("/deployment/deploymentrequests"))
        .collect();
    assert_eq!(posts.len(), 1, "requested once");
    let body: Value = serde_json::from_str(&posts[0].body).unwrap();
    // Only the devices the change reaches, at the newest version listed.
    assert_eq!(body["deviceList"], json!([DEV1, DEV2]));
    assert_eq!(body["version"], "1700000000005");
    assert_eq!(body["type"], "DeploymentRequest");
    assert_eq!(world.lock().unwrap().task_reads, 3);
}

#[tokio::test]
async fn a_deployment_that_does_not_end_is_followed_only_as_long_as_the_wait() {
    let world = Arc::new(Mutex::new(World {
        task_statuses: vec!["Running"],
        deployable: deployable(&[(DEV1, "1700000000001")]),
        ..Default::default()
    }));
    let (client, auth, log) = change_session(Arc::clone(&world)).await;
    let ok = Approved::after_approval("api-1", "EDGE", "EDGE").unwrap();
    let started = std::time::Instant::now();
    let d = fmc_write::deploy_polling(
        &client,
        &auth,
        &ok,
        &[DEV1.to_string()],
        Duration::from_millis(200),
        Duration::from_millis(20),
    )
    .await
    .expect("followed");
    assert!(started.elapsed() < Duration::from_secs(10), "bounded");
    assert!(!d.ok);
    assert_eq!(d.status, "Running");
    assert!(d.said.contains("still Running"), "{}", d.said);
    let reads = world.lock().unwrap().task_reads;
    assert!((1..=20).contains(&reads), "{reads} reads");
    assert_eq!(
        requests(&log)
            .iter()
            .filter(|r| r.method == "POST" && r.path.contains("/deployment/"))
            .count(),
        1,
        "the deployment is never requested twice"
    );
}

#[tokio::test]
async fn a_failed_deployment_says_so_and_nothing_waiting_requests_none() {
    let world = Arc::new(Mutex::new(World {
        task_statuses: vec!["Failed"],
        deployable: deployable(&[(DEV1, "1700000000001")]),
        ..Default::default()
    }));
    let (client, auth, _log) = change_session(Arc::clone(&world)).await;
    let ok = Approved::after_approval("api-1", "EDGE", "EDGE").unwrap();
    let d = fmc_write::deploy_polling(
        &client,
        &auth,
        &ok,
        &[DEV1.to_string()],
        Duration::from_secs(30),
        Duration::from_millis(5),
    )
    .await
    .expect("followed");
    assert!(!d.ok);
    assert_eq!(d.status, "Failed");
    assert!(d.said.contains("Deploying to FTD-EDGE-1"), "{}", d.said);

    // The devices the change reaches have nothing waiting: no request.
    let world = Arc::new(Mutex::new(World {
        deployable: deployable(&[("other", "1700000000001")]),
        ..Default::default()
    }));
    let (client, auth, log) = change_session(Arc::clone(&world)).await;
    let d = fmc_write::deploy_polling(
        &client,
        &auth,
        &ok,
        &[DEV1.to_string()],
        Duration::from_secs(30),
        Duration::from_millis(5),
    )
    .await
    .expect("nothing to do");
    assert!(d.ok && d.task.is_none(), "{d:?}");
    assert!(requests(&log)
        .iter()
        .all(|r| !r.path.contains("deploymentrequests")));
}

#[tokio::test]
async fn a_percent_encoded_path_is_refused_before_sending() {
    let world = Arc::new(Mutex::new(World::default()));
    let (client, auth, log) = change_session(Arc::clone(&world)).await;
    let ok = Approved::after_approval("api-1", "WEB-NET", "WEB-NET").unwrap();
    let n = requests(&log).len();
    for bad in [
        "/object/%2e%2e/%2e%2e/fmc_platform/v1/x",
        "/object/networks/%2E%2E",
        "/object/networks%2fx",
    ] {
        assert!(fmc_write::url_for(&client, &auth, bad).is_err(), "{bad}");
        let r = fmc_write::send(&client, &auth, &ok, Method::Delete, bad, None).await;
        assert!(r.is_err(), "{bad} was sent");
        assert!(
            fmc_write::read(&client, &auth, bad).await.is_err(),
            "{bad} was read"
        );
    }
    assert_eq!(requests(&log).len(), n);
}

#[tokio::test]
async fn a_deployment_heeds_the_fmcs_warnings_and_nothing_pending_is_not_called_deployed() {
    let world = Arc::new(Mutex::new(World {
        task_statuses: vec!["Deployed"],
        deployable: deployable(&[(DEV1, "1700000000001")]),
        ..Default::default()
    }));
    let (client, auth, log) = change_session(Arc::clone(&world)).await;
    let ok = Approved::after_approval("api-1", "EDGE", "EDGE").unwrap();
    fmc_write::deploy_polling(
        &client,
        &auth,
        &ok,
        &[DEV1.to_string()],
        Duration::from_secs(30),
        Duration::from_millis(5),
    )
    .await
    .expect("deployed");
    let asked = requests(&log);
    let post = asked
        .iter()
        .find(|r| r.path.ends_with("/deployment/deploymentrequests"))
        .expect("requested");
    let body: Value = serde_json::from_str(&post.body).unwrap();
    assert_eq!(body["ignoreWarning"], false, "warnings are not ignored");

    // The devices named have nothing pending: the answer says so, and
    // does not say deployed.
    let world = Arc::new(Mutex::new(World {
        deployable: deployable(&[("other", "1700000000001")]),
        ..Default::default()
    }));
    let (client, auth, _log) = change_session(Arc::clone(&world)).await;
    let d = fmc_write::deploy_polling(
        &client,
        &auth,
        &ok,
        &[DEV1.to_string()],
        Duration::from_secs(30),
        Duration::from_millis(5),
    )
    .await
    .expect("nothing to do");
    assert!(d.said.contains("no pending change"), "{}", d.said);
    assert!(d.said.contains(DEV1), "{}", d.said);
    assert!(!d.said.to_lowercase().contains(" deployed"), "{}", d.said);
    assert!(d.nothing_pending && d.task.is_none(), "{d:?}");
}

#[tokio::test]
async fn the_devices_a_change_deploys_to_are_named_by_the_fmc_with_what_waits_on_them() {
    let handler: Handler = Arc::new(|req: &Req| {
        let Some((p, _q)) = under_domain(req) else {
            return (404, String::new());
        };
        match (req.method.as_str(), p) {
            ("GET", p) if p == format!("/devices/devicerecords/{DEV1}") => {
                (200, json!({"id": DEV1, "name": "FTD-EDGE-1"}).to_string())
            }
            ("GET", "/deployment/deployabledevices") => (
                200,
                items(json!([{
                    "device": {"id": DEV1, "name": "FTD-EDGE-1"},
                    "upToDate": false, "version": "1700000000001",
                    "policyStatusList": [
                        {"policy": {"name": "EDGE-POLICY", "type": "AccessPolicy"}, "upToDate": false},
                        {"policy": {"name": "EDGE-PLATFORM", "type": "FTDPlatformSettingsPolicy"}, "upToDate": true}
                    ]
                }])),
            ),
            _ => (
                404,
                json!({"error": {"messages": [{"description": "Not found"}]}}).to_string(),
            ),
        }
    });
    let (host, log) = start(handler).await;
    let client = ApiClient::new(&host, approved(&host).await, 30).expect("client");
    let auth = Auth::Token(
        fmc::login(&client, "reader", "not-a-real-password")
            .await
            .expect("token"),
    );
    let checked = fmc_write::deploy_check(&client, &auth, &[DEV1.to_string(), DEV2.to_string()])
        .await
        .expect("read");
    assert_eq!(checked.len(), 2);
    assert_eq!(checked[0].named.as_deref(), Some("FTD-EDGE-1"));
    assert!(checked[0].listed);
    assert_eq!(checked[0].pending, ["EDGE-POLICY (AccessPolicy)"]);
    // An id the FMC does not know has no name, and nothing waits on it.
    assert_eq!(checked[1].named, None);
    assert!(!checked[1].listed);
    // Reads only.
    assert!(requests(&log)
        .iter()
        .all(|r| r.method == "GET" || r.path.ends_with("/generatetoken")));
    // An id that is not one is refused before anything is read.
    assert!(
        fmc_write::deploy_check(&client, &auth, &["../x".to_string()])
            .await
            .is_err()
    );
}

/// The shape an FMC 7.7 gives an interface edit waiting to deploy: the
/// device's own settings carry a type but no name, once on their own and
/// again under a nameless `DeviceConfiguration`, and say who changed them.
#[tokio::test]
async fn a_device_settings_edit_waiting_to_deploy_is_named_once_with_who_made_it() {
    let handler: Handler = Arc::new(|req: &Req| {
        let Some((p, _q)) = under_domain(req) else {
            return (404, String::new());
        };
        match (req.method.as_str(), p) {
            ("GET", p) if p == format!("/devices/devicerecords/{DEV1}") => {
                (200, json!({"id": DEV1, "name": "FTD-EDGE-1"}).to_string())
            }
            ("GET", "/deployment/deployabledevices") => {
                let iface = json!({
                    "modifiedUserInfoList": [{"lastModifiedTime": 1700000000001u64, "userName": "api-writer"}],
                    "policy": {"id": "5555eeee-0000-0000-0000-000000000001", "type": "PG.PLATFORM.PixInterface"},
                    "trafficInterrupting": false, "upToDate": false
                });
                let routes = json!({
                    "policy": {"id": "5555eeee-0000-0000-0000-000000000002", "type": "PG.PLATFORM.PixStaticRouteTablePage"},
                    "upToDate": true
                });
                (
                    200,
                    items(json!([{
                        "device": {"id": DEV1, "name": "FTD-EDGE-1"},
                        "upToDate": false, "version": "1700000000001",
                        "policyStatusList": [
                            {"policy": {"id": "5555eeee-0000-0000-0000-000000000003", "name": "EDGE-POLICY",
                                        "type": "PG.FIREWALL.NGFWAccessControlPolicy"},
                             "referredPolicyList": [
                                 {"policy": {"id": "5555eeee-0000-0000-0000-000000000004", "type": "NetworkDiscovery"}, "upToDate": true}
                             ],
                             "upToDate": true},
                            iface,
                            routes,
                            {"policy": {"name": "Build 1 - 2000-01-01", "type": "VDB"}, "upToDate": true},
                            {"policy": {"id": "deviceConfigurationId", "type": "DeviceConfiguration"},
                             "referredPolicyList": [iface, routes],
                             "upToDate": false, "versionTimeStamp": 0}
                        ]
                    }])),
                )
            }
            _ => (
                404,
                json!({"error": {"messages": [{"description": "Not found"}]}}).to_string(),
            ),
        }
    });
    let (host, _log) = start(handler).await;
    let client = ApiClient::new(&host, approved(&host).await, 30).expect("client");
    let auth = Auth::Token(
        fmc::login(&client, "reader", "not-a-real-password")
            .await
            .expect("token"),
    );
    let checked = fmc_write::deploy_check(&client, &auth, &[DEV1.to_string()])
        .await
        .expect("read");
    assert_eq!(
        checked[0].pending,
        ["Interfaces (PG.PLATFORM.PixInterface), changed by api-writer"]
    );
    // The troubleshooting listing names it the same way.
    let fmc_ro = Fmc::from_session(
        &client,
        fmc::login(&client, "reader", "not-a-real-password")
            .await
            .expect("token"),
    )
    .expect("session");
    let rows = fmc_ro.deployable().await.expect("deployable");
    assert_eq!(
        rows[0]["pending"],
        "Interfaces (PG.PLATFORM.PixInterface), changed by api-writer"
    );
}
