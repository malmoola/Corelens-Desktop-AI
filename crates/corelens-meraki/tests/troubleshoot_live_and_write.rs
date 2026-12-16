//! The troubleshooting reads, the live tools and the change module against
//! a fake Dashboard on loopback.
//!
//! The answers are shaped on the Dashboard API v1 documentation's examples,
//! with invented identifiers, names and documentation addresses; every key
//! and secret in them is an obviously fake string.

use std::sync::{Arc, Mutex};

use corelens_meraki::live::{ApprovedRun, LiveClient, LiveTool};
use corelens_meraki::troubleshoot::{ClientQuery, FailureFilter};
use corelens_meraki::write::{self, Approved, Method};
use corelens_meraki::{Client, Error};
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// One request as the fake Dashboard received it.
#[derive(Debug, Clone)]
struct Seen {
    method: String,
    target: String,
    headers: Vec<(String, String)>,
    body: String,
}

impl Seen {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

type Log = Arc<Mutex<Vec<Seen>>>;
type Answer = Box<dyn Fn(&Seen, usize) -> String + Send + Sync>;

fn reply(status: u16, extra: &str, body: &str) -> String {
    format!(
        "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\n{extra}Content-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    )
}

fn ok(v: Value) -> String {
    reply(200, "", &v.to_string())
}

/// A fake Dashboard: every request is logged, then answered by `answer`,
/// which is given the request and how many came before it.
async fn dashboard(answer: Answer) -> (String, Log) {
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
    let port = listener.local_addr().expect("addr").port();
    let base = format!("http://127.0.0.1:{port}/api/v1");
    let log: Log = Arc::default();
    let seen = Arc::clone(&log);
    let answer = Arc::new(answer);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let request = loop {
                let n = socket.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    break None;
                }
                buf.extend_from_slice(&chunk[..n]);
                let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let head = String::from_utf8_lossy(&buf[..end]).to_string();
                let mut lines = head.lines();
                let first: Vec<String> = lines
                    .next()
                    .unwrap_or("")
                    .split_whitespace()
                    .map(str::to_string)
                    .collect();
                let headers: Vec<(String, String)> = lines
                    .filter_map(|l| l.split_once(':'))
                    .map(|(k, v)| (k.trim().to_string(), v.trim().to_string()))
                    .collect();
                let len = headers
                    .iter()
                    .find(|(k, _)| k.eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, v)| v.parse::<usize>().ok())
                    .unwrap_or(0);
                if buf.len() < end + 4 + len {
                    continue;
                }
                break Some(Seen {
                    method: first.first().cloned().unwrap_or_default(),
                    target: first.get(1).cloned().unwrap_or_default(),
                    headers,
                    body: String::from_utf8_lossy(&buf[end + 4..end + 4 + len]).to_string(),
                });
            };
            let Some(request) = request else { continue };
            let n = {
                let mut l = seen.lock().expect("log");
                l.push(request.clone());
                l.len() - 1
            };
            let out = answer(&request, n);
            let _ = socket.write_all(out.as_bytes()).await;
            let _ = socket.flush().await;
        }
    });
    (base, log)
}

fn seen(log: &Log) -> Vec<Seen> {
    log.lock().expect("log").clone()
}

// ------------------------------------------------------------ the reads

#[tokio::test]
async fn ssid_settings_are_read_without_their_key_or_radius_secret() {
    let (base, log) = dashboard(Box::new(|_, _| {
        ok(json!([
            {
                "number": 0, "name": "Staff", "enabled": true,
                "authMode": "8021x-radius", "encryptionMode": "wpa-eap",
                "wpaEncryptionMode": "WPA2 only",
                "radiusServers": [
                    {"host": "192.0.2.40", "port": 1812, "secret": "fake-radius-secret-not-real", "radsecEnabled": false}
                ],
                "radiusAccountingServers": [
                    {"host": "192.0.2.41", "port": 1813, "secret": "fake-accounting-secret-not-real"}
                ],
                "radiusFailoverPolicy": "Deny access",
                "ipAssignmentMode": "Bridge mode", "useVlanTagging": true, "defaultVlanId": 20,
                "bandSelection": "Dual band operation with Band Steering",
                "dot11r": {"enabled": true, "adaptive": false}
            },
            {
                "number": 1, "name": "Guest", "enabled": true,
                "authMode": "psk", "encryptionMode": "wpa",
                "psk": "fake-psk-not-a-real-key",
                "wpaEncryptionMode": "WPA3 Transition Mode",
                "splashPage": "Click-through splash page"
            },
            {"number": 2, "name": "Lab", "authMode": "8021x-localradius"}
        ]))
    }))
    .await;
    let client = Client::for_testing(&base, "fake-key-for-tests").expect("client");
    let ssids = client.ssid_auth("N_1234").await.expect("ssids");

    assert_eq!(ssids.len(), 3);
    assert_eq!(ssids[0].name.as_deref(), Some("Staff"));
    assert_eq!(
        ssids[0].radius_servers[0].host.as_deref(),
        Some("192.0.2.40")
    );
    assert_eq!(ssids[0].radius_servers[0].port, Some(1812));
    assert_eq!(ssids[0].default_vlan_id, Some(20));
    assert!(ssids[0].needs_radius());
    assert!(!ssids[1].needs_radius());
    // A local RADIUS on the access point needs no server named.
    assert!(!ssids[2].needs_radius());

    // The key and the secrets were never read into anything: nothing that
    // is kept, shown or sent on carries them.
    let kept = serde_json::to_string(&ssids).expect("json");
    for secret in [
        "fake-psk-not-a-real-key",
        "fake-radius-secret-not-real",
        "fake-accounting-secret-not-real",
    ] {
        assert!(!kept.contains(secret), "{secret} kept: {kept}");
        assert!(!format!("{ssids:?}").contains(secret), "{secret} in Debug");
    }
    let asked = seen(&log);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].method, "GET");
    assert_eq!(asked[0].target, "/api/v1/networks/N_1234/wireless/ssids");
}

#[tokio::test]
async fn a_vlan_keeps_how_many_fixed_assignments_it_has_and_not_who_they_are() {
    let (base, _log) = dashboard(Box::new(|_, _| {
        ok(json!([{
            "id": 20, "name": "Staff", "subnet": "192.0.2.0/24", "applianceIp": "192.0.2.1",
            "dhcpHandling": "Run a DHCP server", "dhcpLeaseTime": "1 day",
            "reservedIpRanges": [{"start": "192.0.2.200", "end": "192.0.2.209", "comment": "printers"}],
            "fixedIpAssignments": {
                "00:00:5e:00:53:01": {"ip": "192.0.2.50", "name": "reception-printer-named"},
                "00:00:5e:00:53:02": {"ip": "192.0.2.51", "name": "director-laptop-named"}
            }
        }]))
    }))
    .await;
    let client = Client::for_testing(&base, "fake-key-for-tests").expect("client");
    let vlans = client.appliance_vlans("N_1234").await.expect("vlans");
    assert_eq!(vlans[0].vlan_id(), "20");
    assert_eq!(vlans[0].fixed_assignments, 2);
    assert_eq!(vlans[0].pool_size(), Some(253));
    assert_eq!(vlans[0].reserved(), 10);
    let kept = serde_json::to_string(&vlans).expect("json");
    assert!(!kept.contains("named"), "{kept}");
    assert!(!kept.contains("00:00:5e:00:53:01"), "{kept}");
}

#[tokio::test]
async fn failed_connections_are_counted_by_step_ssid_access_point_and_vlan() {
    let (base, log) = dashboard(Box::new(|_, _| {
        ok(json!([
            {"ssidNumber": 0, "vlan": 20, "clientMac": "00:00:5e:00:53:01", "serial": "Q2AA-FAKE-0001", "failureStep": "auth", "type": "802.1X auth fail", "ts": "2099-01-01T10:00:00Z"},
            {"ssidNumber": 0, "vlan": 20, "clientMac": "00:00:5e:00:53:02", "serial": "Q2AA-FAKE-0001", "failureStep": "auth", "type": "802.1X auth fail"},
            {"ssidNumber": 1, "vlan": "30", "clientMac": "00:00:5e:00:53:03", "serial": "Q2AA-FAKE-0002", "failureStep": "dhcp", "type": "dhcp no offers"}
        ]))
    }))
    .await;
    let client = Client::for_testing(&base, "fake-key-for-tests").expect("client");
    let s = client
        .wireless_failures(
            "N_1234",
            &FailureFilter {
                ssid: Some(0),
                serial: Some("Q2AA-FAKE-0001".into()),
                ..Default::default()
            },
        )
        .await
        .expect("failures");
    assert_eq!(s.total, 3);
    assert_eq!(s.by_step.get("auth"), Some(&2));
    assert_eq!(s.by_step.get("dhcp"), Some(&1));
    assert_eq!(s.by_ssid.get("0"), Some(&2));
    assert_eq!(s.by_ap.get("Q2AA-FAKE-0001"), Some(&2));
    assert_eq!(s.by_vlan.get("30"), Some(&1));
    let target = &seen(&log)[0].target;
    assert!(
        target.starts_with("/api/v1/networks/N_1234/wireless/failedConnections?"),
        "{target}"
    );
    assert!(target.contains("ssid=0") && target.contains("serial=Q2AA-FAKE-0001"));

    // An SSID number the Dashboard does not have is refused before asking.
    let err = client
        .wireless_failures(
            "N_1234",
            &FailureFilter {
                ssid: Some(15),
                ..Default::default()
            },
        )
        .await
        .expect_err("ssid 15");
    assert!(matches!(err, Error::Refused(_)), "{err}");
    assert_eq!(seen(&log).len(), 1);
}

#[tokio::test]
async fn what_a_person_typed_never_changes_which_endpoint_is_asked() {
    let (base, log) = dashboard(Box::new(|_, _| ok(json!([])))).await;
    let client = Client::for_testing(&base, "fake-key-for-tests").expect("client");
    for bad in [
        "../organizations",
        "N_1/../../x",
        "N 1",
        "",
        "N_1?x=1",
        "N_1#x",
    ] {
        let err = client
            .find_clients(bad, &ClientQuery::Mac("00:00:5e:00:53:01".into()), None)
            .await
            .expect_err(bad);
        assert!(matches!(err, Error::Refused(_)), "{bad}: {err}");
    }
    for bad in ["not-a-mac", "00:00:5e:00:53", "00:00:5e:00:53:01:02"] {
        let err = client
            .find_clients("N_1", &ClientQuery::Mac(bad.into()), None)
            .await
            .expect_err(bad);
        assert!(matches!(err, Error::Refused(_)), "{bad}: {err}");
    }
    assert!(seen(&log).is_empty(), "nothing was asked");

    // A MAC in any spelling is asked for in the Dashboard's, and a name is
    // percent-encoded into its query value.
    client
        .find_clients("N_1", &ClientQuery::Mac("0000.5E00.5301".into()), None)
        .await
        .expect("by mac");
    client
        .find_clients("N_1", &ClientQuery::Name("front desk & co".into()), None)
        .await
        .expect("by name");
    let asked = seen(&log);
    assert!(
        asked[0].target.contains("mac=00%3A00%3A5e%3A00%3A53%3A01"),
        "{}",
        asked[0].target
    );
    assert!(
        asked[1]
            .target
            .contains("description=front%20desk%20%26%20co"),
        "{}",
        asked[1].target
    );
    assert!(asked.iter().all(|s| s.method == "GET"));
}

// ------------------------------------------------------------ live tools

#[test]
fn a_live_run_needs_an_approval_and_a_device_that_is_an_identifier() {
    let ping = || LiveTool::parse("ping", Some("192.0.2.1"), Some(3), None, &[]).unwrap();
    assert!(ApprovedRun::granted("", "Q2XX-FAKE-0001", ping()).is_err());
    assert!(ApprovedRun::granted("  ", "Q2XX-FAKE-0001", ping()).is_err());
    assert!(ApprovedRun::granted("approval-1", "../x", ping()).is_err());
    assert!(ApprovedRun::granted("approval-1", "Q2XX/FAKE", ping()).is_err());
    let run = ApprovedRun::granted("approval-1", "Q2XX-FAKE-0001", ping()).unwrap();
    assert_eq!(run.approval_id(), "approval-1");

    // What each tool takes is checked as it is named.
    assert!(LiveTool::parse("ping", None, None, None, &[]).is_err());
    assert!(LiveTool::parse("ping", Some("a b"), None, None, &[]).is_err());
    assert_eq!(
        LiveTool::parse("ping", Some("192.0.2.1"), Some(50), None, &[]).unwrap(),
        LiveTool::Ping {
            target: "192.0.2.1".into(),
            count: 5
        }
    );
    assert_eq!(
        LiveTool::parse("macTable", None, None, Some("0000.5E00.5301"), &[]).unwrap(),
        LiveTool::MacTable {
            mac: Some("00:00:5e:00:53:01".into())
        }
    );
    let nine: Vec<String> = (1..=9).map(|p| p.to_string()).collect();
    assert!(LiveTool::parse("cableTest", None, None, None, &nine).is_err());
    assert!(LiveTool::parse("cableTest", None, None, None, &[]).is_err());
    let cable = LiveTool::parse("cable_test", None, None, None, &["3".into()]).unwrap();
    assert!(cable.disruptive());
    assert!(LiveTool::parse("reboot", None, None, None, &[]).is_err());
    assert!(LiveTool::parse("blinkLeds", None, None, None, &[]).is_err());
}

#[tokio::test]
async fn an_approved_ping_is_one_post_to_its_path_then_reads_of_its_result() {
    let (base, log) = dashboard(Box::new(|s, n| {
        if s.method == "POST" {
            return reply(
                201,
                "",
                &json!({"pingId": "1284392014819", "status": "new"}).to_string(),
            );
        }
        // Running on the first read, complete on the second.
        let status = if n < 2 { "running" } else { "complete" };
        ok(json!({
            "pingId": "1284392014819",
            "status": status,
            "results": {"sent": 3, "received": 3, "loss": {"percentage": 0}}
        }))
    }))
    .await;
    let live = LiveClient::for_testing(&base, "fake-key-for-tests").expect("client");
    let tool = LiveTool::parse("ping", Some("192.0.2.1"), Some(3), None, &[]).unwrap();
    let run = ApprovedRun::granted("approval-7", "Q2XX-FAKE-0001", tool).unwrap();
    let result = live.run(run).await.expect("run");

    assert_eq!(result.approval_id, "approval-7");
    assert_eq!(result.run_id, "1284392014819");
    assert_eq!(result.status, "complete");
    assert!(result.finished);
    assert_eq!(result.result["results"]["received"], 3);

    let asked = seen(&log);
    let posts: Vec<&Seen> = asked.iter().filter(|s| s.method == "POST").collect();
    assert_eq!(posts.len(), 1, "started once: {asked:?}");
    assert_eq!(
        posts[0].target,
        "/api/v1/devices/Q2XX-FAKE-0001/liveTools/ping"
    );
    let body: Value = serde_json::from_str(&posts[0].body).expect("body");
    assert_eq!(body, json!({"target": "192.0.2.1", "count": 3}));
    assert_eq!(
        posts[0].header("X-Cisco-Meraki-API-Key"),
        Some("fake-key-for-tests")
    );
    for s in &asked[1..] {
        assert_eq!(s.method, "GET");
        assert_eq!(
            s.target,
            "/api/v1/devices/Q2XX-FAKE-0001/liveTools/ping/1284392014819"
        );
    }
    // The key travels in a header and never in the URL.
    assert!(asked.iter().all(|s| !s.target.contains("fake-key")));
}

#[tokio::test]
async fn each_tool_starts_at_its_own_path_and_nowhere_else() {
    let (base, log) = dashboard(Box::new(|s, _| {
        let id_field = if s.target.ends_with("/arpTable") {
            "arpTableId"
        } else if s.target.ends_with("/macTable") {
            "macTableId"
        } else {
            "cableTestId"
        };
        ok(json!({id_field: "900", "status": "complete", "entries": []}))
    }))
    .await;
    let live = LiveClient::for_testing(&base, "fake-key-for-tests").expect("client");
    for (name, ports) in [
        ("arpTable", vec![]),
        ("macTable", vec![]),
        ("cableTest", vec!["3".to_string(), "4".to_string()]),
    ] {
        let tool = LiveTool::parse(name, None, None, None, &ports).unwrap();
        let run = ApprovedRun::granted("approval-1", "Q2XX-FAKE-0001", tool).unwrap();
        let r = live.run(run).await.expect(name);
        assert!(r.finished, "{name}");
    }
    let asked = seen(&log);
    let targets: Vec<(&str, &str)> = asked
        .iter()
        .map(|s| (s.method.as_str(), s.target.as_str()))
        .collect();
    assert_eq!(
        targets,
        [
            ("POST", "/api/v1/devices/Q2XX-FAKE-0001/liveTools/arpTable"),
            ("POST", "/api/v1/devices/Q2XX-FAKE-0001/liveTools/macTable"),
            ("POST", "/api/v1/devices/Q2XX-FAKE-0001/liveTools/cableTest"),
        ],
        "complete at once: no reads"
    );
    let cable: Value = serde_json::from_str(&asked[2].body).unwrap();
    assert_eq!(cable, json!({"ports": ["3", "4"]}));
}

#[tokio::test]
async fn a_redirect_away_from_the_live_tool_path_is_not_followed() {
    let (base, log) = dashboard(Box::new(|_, _| {
        reply(
            307,
            "Location: /api/v1/devices/Q2XX-FAKE-0001/reboot\r\n",
            "",
        )
    }))
    .await;
    let live = LiveClient::for_testing(&base, "fake-key-for-tests").expect("client");
    let tool = LiveTool::parse("arp", None, None, None, &[]).unwrap();
    let run = ApprovedRun::granted("approval-1", "Q2XX-FAKE-0001", tool).unwrap();
    let err = live.run(run).await.expect_err("redirected");
    assert!(matches!(err, Error::Refused(_)), "{err}");
    assert_eq!(seen(&log).len(), 1, "nothing was sent to the redirect");

    // And a live client is loopback-only when made for a test.
    assert!(LiveClient::for_testing("https://api.meraki.com/api/v1", "k").is_err());
}

// ------------------------------------------------------------ the changes

#[test]
fn an_approval_is_made_only_with_the_name_typed_as_shown() {
    assert!(Approved::after_approval("api-1", "Branch Office", "Branch Office").is_some());
    assert!(Approved::after_approval("api-1", "  Branch Office ", "Branch Office").is_some());
    assert!(Approved::after_approval("api-1", "branch office", "Branch Office").is_none());
    assert!(Approved::after_approval("api-1", "Branch", "Branch Office").is_none());
    assert!(Approved::after_approval("api-1", "", "").is_none());
    assert!(Approved::after_approval("", "Branch Office", "Branch Office").is_none());
    assert_eq!(
        Approved::after_approval("api-1", "x", "x")
            .unwrap()
            .change(),
        "api-1"
    );
}

#[tokio::test]
async fn an_approved_put_is_sent_once_with_its_body_and_the_key_in_a_header() {
    let (base, log) = dashboard(Box::new(|s, _| {
        let mut v: Value = serde_json::from_str(&s.body).unwrap_or(json!({}));
        v["number"] = json!(3);
        ok(v)
    }))
    .await;
    let client = Client::for_testing(&base, "fake-key-for-tests").expect("client");
    let ok_ = Approved::after_approval("api-1", "Staff", "Staff").unwrap();
    let body = json!({"bandSelection": "Dual band operation with Band Steering"});
    let answer = write::send(
        &client,
        &ok_,
        Method::Put,
        "/networks/N_1234/wireless/ssids/3",
        Some(&body),
    )
    .await
    .expect("put");
    assert_eq!(answer["bandSelection"], body["bandSelection"]);
    let asked = seen(&log);
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].method, "PUT");
    assert_eq!(asked[0].target, "/api/v1/networks/N_1234/wireless/ssids/3");
    assert_eq!(serde_json::from_str::<Value>(&asked[0].body).unwrap(), body);
    assert_eq!(
        asked[0].header("X-Cisco-Meraki-API-Key"),
        Some("fake-key-for-tests")
    );
    assert_eq!(asked[0].header("Content-Type"), Some("application/json"));
}

#[tokio::test]
async fn a_failed_change_is_reported_and_never_sent_again() {
    let (base, log) = dashboard(Box::new(|_, _| {
        reply(
            500,
            "",
            &json!({"errors": ["Something went wrong"]}).to_string(),
        )
    }))
    .await;
    let client = Client::for_testing(&base, "fake-key-for-tests").expect("client");
    let ok_ = Approved::after_approval("api-1", "Staff", "Staff").unwrap();
    let err = write::send(
        &client,
        &ok_,
        Method::Put,
        "/networks/N_1234/wireless/ssids/3",
        Some(&json!({"enabled": false})),
    )
    .await
    .expect_err("500");
    assert!(err.to_string().contains("Something went wrong"), "{err}");
    assert_eq!(seen(&log).len(), 1, "sent once");
}

#[tokio::test]
async fn a_rate_limit_is_waited_out_because_it_processed_nothing() {
    let (base, log) = dashboard(Box::new(|_, n| {
        if n == 0 {
            reply(429, "Retry-After: 0\r\n", "")
        } else {
            reply(204, "", "")
        }
    }))
    .await;
    let client = Client::for_testing(&base, "fake-key-for-tests").expect("client");
    let ok_ = Approved::after_approval("api-1", "Staff", "Staff").unwrap();
    let answer = write::send(
        &client,
        &ok_,
        Method::Delete,
        "/networks/N_1234/appliance/staticRoutes/d7fa4948",
        Some(&json!({"ignored": true})),
    )
    .await
    .expect("delete");
    assert_eq!(answer, Value::Null, "a 204 has no body");
    let asked = seen(&log);
    assert_eq!(asked.len(), 2);
    assert!(asked
        .iter()
        .all(|s| s.method == "DELETE" && s.body.is_empty()));
}

#[tokio::test]
async fn a_path_that_could_leave_the_api_is_refused_before_anything_is_sent() {
    let (base, log) = dashboard(Box::new(|_, _| ok(json!({})))).await;
    let client = Client::for_testing(&base, "fake-key-for-tests").expect("client");
    let ok_ = Approved::after_approval("api-1", "Staff", "Staff").unwrap();
    for bad in [
        "networks/N_1",
        "/networks/../organizations/1",
        "https://example.invalid/x",
        "/networks/N_1 /x",
        "/networks/N_1\r\nX-Injected: 1",
    ] {
        let r = write::send(&client, &ok_, Method::Put, bad, Some(&json!({}))).await;
        assert!(r.is_err(), "{bad:?} was sent");
    }
    assert!(seen(&log).is_empty(), "{:?}", seen(&log));
}
