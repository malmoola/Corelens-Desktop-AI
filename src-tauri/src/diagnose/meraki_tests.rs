//! Diagnose and the assistant on a project's Meraki devices, against a fake
//! Dashboard on loopback: a device is placed in its organisation by its
//! serial, read through the API when that organisation is chosen for the
//! project and never over SSH, named and left unread when it is not, and
//! read once the person allows it. Every name, serial and address is
//! invented.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::watch;

use crate::db;
use crate::mcp::changes::ChangeHub;
use crate::mcp::{Activity, Host, Source};

const AP_ONE: &str = "Q2XX-0000-0001";
const SWITCH_ONE: &str = "Q2XX-0000-0002";
const AP_TWO: &str = "Q2XX-0000-0003";

/// A Dashboard answering GETs from a table of paths, the query left off,
/// and keeping every path it was asked.
async fn dashboard(objects: HashMap<String, Value>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let asked = Arc::clone(&seen);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            loop {
                let n = socket.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    break;
                }
                buf.extend_from_slice(&chunk[..n]);
                if buf.windows(4).any(|w| w == b"\r\n\r\n") {
                    break;
                }
            }
            let head = String::from_utf8_lossy(&buf).to_string();
            let mut first = head.lines().next().unwrap_or("").split_whitespace();
            let method = first.next().unwrap_or("").to_string();
            let path = first
                .next()
                .unwrap_or("")
                .trim_start_matches("/api/v1")
                .split('?')
                .next()
                .unwrap_or("")
                .to_string();
            asked.lock().unwrap().push(format!("{method} {path}"));
            let (status, body) = match (method.as_str(), objects.get(&path)) {
                ("GET", Some(v)) => (200, v.clone()),
                ("GET", None) => (404, json!({ "errors": ["Not found"] })),
                _ => (405, json!({ "errors": ["Method not allowed"] })),
            };
            let text = body.to_string();
            let out = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
            let _ = socket.write_all(out.as_bytes()).await;
        }
    });
    (format!("http://127.0.0.1:{port}/api/v1"), seen)
}

fn net(id: &str, name: &str, org: &str) -> Value {
    json!({ "id": id, "name": name, "organizationId": org, "productTypes": ["switch", "wireless"] })
}

/// Two customers: one with a branch of an access point and its switch,
/// the other with a warehouse access point. The branch's access point has
/// clients failing to associate, and its switch port reports errors.
fn estate() -> HashMap<String, Value> {
    let failed: Vec<Value> = (0..12)
        .map(|i| json!({ "ssidNumber": 0, "serial": AP_ONE, "failureStep": "assoc", "type": "802.11 association failure", "clientMac": format!("00:00:5e:00:53:{:02x}", i + 16) }))
        .collect();
    let mut o = HashMap::new();
    o.insert(
        "/organizations/O1".into(),
        json!({ "id": "O1", "name": "Example Org One" }),
    );
    o.insert(
        "/organizations/O2".into(),
        json!({ "id": "O2", "name": "Example Org Two" }),
    );
    o.insert(
        "/organizations".into(),
        json!([{ "id": "O1", "name": "Example Org One" }, { "id": "O2", "name": "Example Org Two" }]),
    );
    o.insert(
        "/organizations/O1/networks".into(),
        json!([net("L_100", "Branch One", "O1")]),
    );
    o.insert(
        "/organizations/O2/networks".into(),
        json!([net("L_200", "Warehouse Two", "O2")]),
    );
    o.insert("/networks/L_100".into(), net("L_100", "Branch One", "O1"));
    o.insert(
        "/networks/L_200".into(),
        net("L_200", "Warehouse Two", "O2"),
    );
    o.insert(
        format!("/devices/{AP_ONE}"),
        json!({ "serial": AP_ONE, "networkId": "L_100" }),
    );
    o.insert(
        format!("/devices/{SWITCH_ONE}"),
        json!({ "serial": SWITCH_ONE, "networkId": "L_100" }),
    );
    o.insert(
        format!("/devices/{AP_TWO}"),
        json!({ "serial": AP_TWO, "networkId": "L_200" }),
    );
    o.insert(
        "/networks/L_100/devices".into(),
        json!([
            { "serial": AP_ONE, "name": "Lobby AP", "model": "CW9176I", "mac": "00:00:5e:00:53:01", "networkId": "L_100" },
            { "serial": SWITCH_ONE, "name": "Branch Switch", "model": "MS120-8FP", "mac": "00:00:5e:00:53:02", "networkId": "L_100" }
        ]),
    );
    o.insert(
        "/networks/L_200/devices".into(),
        json!([{ "serial": AP_TWO, "name": "Warehouse AP", "model": "MR46", "networkId": "L_200" }]),
    );
    o.insert(
        "/networks/L_100/wireless/ssids".into(),
        json!([{ "number": 0, "name": "Staff", "enabled": true, "authMode": "psk", "wpaEncryptionMode": "WPA2 only", "bandSelection": "Dual band operation with Band Steering" }]),
    );
    o.insert(
        "/networks/L_200/wireless/ssids".into(),
        json!([{ "number": 0, "name": "Staff", "enabled": true, "authMode": "psk" }]),
    );
    o.insert(
        "/networks/L_100/wireless/failedConnections".into(),
        json!(failed),
    );
    o.insert(
        "/networks/L_200/wireless/failedConnections".into(),
        json!([]),
    );
    o.insert(
        format!("/devices/{SWITCH_ONE}/switch/ports/statuses"),
        json!([
            { "portId": "3", "status": "Connected", "errors": ["CRC align errors"], "warnings": [], "poe": { "isAllocated": true }, "clientCount": 4,
              "lldp": { "systemName": "Lobby AP", "portId": "0" } },
            { "portId": "4", "status": "Disconnected", "errors": [], "warnings": [] }
        ]),
    );
    o
}

/// The project: the branch's access point, as a crawl drew it, with an
/// address and the project's login on it; the warehouse access point as Add
/// to diagram drew it.
fn project(state: &crate::AppState) {
    let package: db::ProjectPackage = serde_json::from_value(json!({
        "meta": { "id": "p1", "name": "Example project", "customer": "Example Co", "site": "HQ", "created_at": 1, "updated_at": 1 },
        "document_version": 1,
        "document": { "pages": [{ "id": "p", "name": "Wireless", "edges": [], "nodes": [
            { "id": "ap1", "type": "device", "position": { "x": 0, "y": 0 }, "data": {
                "label": "Lobby AP", "deviceType": "accessPoint", "vendor": "Cisco", "model": "CW9176I",
                "osVersion": "wireless-32-2-5", "serial": AP_ONE, "sshCredentialId": "cred-1",
                "addresses": [{ "label": "mgmt", "address": "127.0.0.1", "isPrimary": true }] } },
            { "id": "ap2", "type": "device", "position": { "x": 0, "y": 0 }, "data": {
                "label": "Warehouse AP", "deviceType": "accessPoint", "model": "MR46", "serial": AP_TWO,
                "evidence": { "class": { "source": "meraki:dashboard" } }, "addresses": [] } }
        ] }] }
    }))
    .unwrap();
    db::upsert_project(&state.db.lock().unwrap(), &package).unwrap();
}

/// A port that counts every connection made to it: SSH would come here.
async fn ssh_trap() -> (u16, Arc<AtomicUsize>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let count = Arc::new(AtomicUsize::new(0));
    let c = Arc::clone(&count);
    tokio::spawn(async move {
        while let Ok((_s, _)) = listener.accept().await {
            c.fetch_add(1, Ordering::SeqCst);
        }
    });
    (port, count)
}

struct Lab {
    state: crate::AppState,
    hub: ChangeHub,
    ssh_port: u16,
    ssh: Arc<AtomicUsize>,
    asked: Arc<Mutex<Vec<String>>>,
}

async fn lab(key: &str, with_key: bool) -> Lab {
    let state = crate::mcp::roundtrip::app_state_as("SW1", true);
    project(&state);
    let (base, asked) = dashboard(estate()).await;
    if with_key {
        crate::meraki::test_dashboard::save_key(&state, key, &base);
    }
    let (ssh_port, ssh) = ssh_trap().await;
    Lab {
        state,
        hub: ChangeHub::default(),
        ssh_port,
        ssh,
        asked,
    }
}

impl Lab {
    fn host<'a>(&'a self, source: Source) -> Host<'a> {
        static NOOP: fn(&Activity) = |_| {};
        static NOCHANGE: fn(&crate::mcp::changes::Change) = |_| {};
        Host {
            state: &self.state,
            templates: None,
            ssh_port: self.ssh_port,
            emit: &NOOP,
            changes: Some(&self.hub),
            emit_change: &NOCHANGE,
            source,
            app: None,
        }
    }

    async fn diagnose(&self, targets: &[&str]) -> corelens_diagnose::model::Report {
        let host = self.host(Source::Operator);
        let args: crate::diagnose::RunArgs =
            serde_json::from_value(json!({ "scope": "devices", "targets": targets })).unwrap();
        crate::diagnose::run(
            &host,
            "p1",
            &args,
            &crate::diagnose::new_run_id(),
            &|_| {},
            watch::channel(false).1,
        )
        .await
        .unwrap()
    }

    fn sent(&self) -> Vec<String> {
        self.asked.lock().unwrap().clone()
    }

    fn forget_sent(&self) {
        self.asked.lock().unwrap().clear();
    }

    async fn allow(&self, org: &str) {
        let client =
            crate::meraki::client_for(&self.state, crate::meraki::APP_KEY_ID, "test").unwrap();
        crate::meraki_scope::allow(&self.state, "p1", &client, org)
            .await
            .unwrap();
    }

    async fn tool(&self, tool: &str, args: Value) -> Result<String, String> {
        let host = self.host(Source::Chat {
            provider: "test".into(),
            model: "fake".into(),
        });
        crate::mcp::meraki_tools::tool(&host, "p1", tool, &args)
            .await
            .result
    }
}

fn device<'a>(
    r: &'a corelens_diagnose::model::Report,
    name: &str,
) -> &'a corelens_diagnose::model::DeviceResult {
    r.devices
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("{name} is not in the report: {:?}", r.devices))
}

fn checks_on(r: &corelens_diagnose::model::Report, name: &str) -> Vec<String> {
    r.findings
        .iter()
        .filter(|f| f.device == name)
        .map(|f| f.check.clone())
        .collect()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_meraki_access_point_in_an_organisation_not_chosen_is_named_and_read_no_further() {
    let lab = lab("fakekey0000000000000000000000001", true).await;
    let r = lab.diagnose(&["Lobby AP"]).await;
    let ap = device(&r, "Lobby AP");
    assert!(!ap.reached, "{ap:?}");
    let why = ap.error.clone().unwrap_or_default();
    assert!(
        why.contains(
            "Lobby AP is in Example Org One, which this project has not been allowed to use"
        ),
        "{why}"
    );
    assert!(!why.contains("No login is saved"), "{why}");
    assert_eq!(
        lab.sent(),
        [
            format!("GET /devices/{AP_ONE}"),
            "GET /networks/L_100".to_string(),
            "GET /organizations/O1".to_string()
        ],
        "nothing but where the device is"
    );
    assert_eq!(
        lab.ssh.load(Ordering::SeqCst),
        0,
        "no SSH to a Meraki device"
    );
    // The window offers it.
    let asked = crate::meraki_scope::asked(&lab.state.db.lock().unwrap(), "p1").unwrap();
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0].organization_name, "Example Org One");
    assert_eq!(asked[0].devices, ["Lobby AP"]);
}

#[tokio::test(flavor = "multi_thread")]
async fn once_allowed_a_meraki_access_point_is_diagnosed_through_the_api_and_never_over_ssh() {
    let lab = lab("fakekey0000000000000000000000002", true).await;
    let _ = lab.diagnose(&["Lobby AP"]).await;
    lab.allow("O1").await;
    assert!(
        crate::meraki_scope::asked(&lab.state.db.lock().unwrap(), "p1")
            .unwrap()
            .is_empty(),
        "allowed, no longer offered"
    );
    lab.forget_sent();
    let r = lab.diagnose(&["Lobby AP"]).await;
    let ap = device(&r, "Lobby AP");
    assert!(ap.reached, "{ap:?}");
    let found = checks_on(&r, "Lobby AP");
    assert!(
        found.iter().any(|c| c == "meraki.wireless_assoc_failures"),
        "{found:?}"
    );
    assert!(
        found.iter().any(|c| c == "meraki.port_errors"),
        "its switch port: {found:?}"
    );
    let sent = lab.sent();
    assert!(
        sent.contains(&"GET /networks/L_100/wireless/failedConnections".to_string()),
        "{sent:?}"
    );
    assert!(
        sent.iter()
            .all(|s| !s.contains("L_200") && !s.contains("/organizations/O2")),
        "nothing of the other customer: {sent:?}"
    );
    assert_eq!(
        lab.ssh.load(Ordering::SeqCst),
        0,
        "no SSH to a Meraki device"
    );
    assert!(
        r.summary
            .iter()
            .any(|s| s.starts_with("Lobby AP checked (")),
        "{:?}",
        r.summary
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn two_organisations_chosen_for_one_project_are_both_diagnosed() {
    let lab = lab("fakekey0000000000000000000000003", true).await;
    lab.allow("O1").await;
    lab.allow("O2").await;
    let r = lab.diagnose(&["Lobby AP", "Warehouse AP"]).await;
    assert!(device(&r, "Lobby AP").reached);
    assert!(device(&r, "Warehouse AP").reached, "{:?}", r.devices);
    assert_eq!(lab.ssh.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn without_a_meraki_key_diagnose_says_to_save_one_rather_than_a_login() {
    let lab = lab("unused", false).await;
    let r = lab.diagnose(&["Lobby AP"]).await;
    let why = device(&r, "Lobby AP").error.clone().unwrap_or_default();
    assert!(
        why.starts_with("Save the Meraki API key in Settings"),
        "{why}"
    );
    assert!(lab.sent().is_empty());
    assert_eq!(lab.ssh.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn the_assistant_reads_a_meraki_device_by_its_name_once_its_organisation_is_allowed() {
    let lab = lab("fakekey0000000000000000000000004", true).await;
    // Not allowed yet: named, nothing more read, and the assistant cannot
    // change that.
    let e = lab
        .tool("meraki_wireless_failures", json!({ "target": "Lobby AP" }))
        .await
        .unwrap_err();
    assert!(
        e.contains(
            "Lobby AP is in Example Org One, which this project has not been allowed to use"
        ),
        "{e}"
    );
    assert_eq!(lab.sent().len(), 3, "{:?}", lab.sent());
    assert!(crate::meraki_scope::of_project(&lab.state, "p1")
        .unwrap()
        .is_none());
    for t in corelens_mcp::tools::TOOLS {
        assert!(
            !t.name.contains("scope") && !t.name.contains("allow"),
            "no tool lets an assistant widen a project's Meraki scope: {}",
            t.name
        );
    }
    lab.allow("O1").await;
    lab.forget_sent();
    let out = lab
        .tool("meraki_wireless_failures", json!({ "target": "Lobby AP" }))
        .await
        .unwrap();
    assert!(out.contains("Branch One"), "{out}");
    assert!(out.contains("12 failed connections"), "{out}");
    assert!(
        lab.sent()
            .contains(&"GET /networks/L_100/wireless/failedConnections".to_string()),
        "{:?}",
        lab.sent()
    );
    // By serial, too.
    assert!(lab
        .tool("meraki_ssid_auth", json!({ "target": AP_ONE }))
        .await
        .is_ok());
}

#[tokio::test(flavor = "multi_thread")]
async fn the_assistant_is_kept_to_the_chosen_organisations() {
    let lab = lab("fakekey0000000000000000000000005", true).await;
    // Nothing chosen and no device named: refused before any key is used.
    let e = lab
        .tool("meraki_uplinks", json!({ "network": "Branch One" }))
        .await
        .unwrap_err();
    assert!(e.contains("No Meraki organisation has been chosen"), "{e}");
    assert!(lab.sent().is_empty());
    lab.allow("O1").await;
    // A network of an organisation that is not chosen.
    let e = lab
        .tool("meraki_uplinks", json!({ "network": "Warehouse Two" }))
        .await
        .unwrap_err();
    assert!(e.contains("limited to Example Org One"), "{e}");
    // A device of the project in the other organisation.
    let e = lab
        .tool("meraki_events", json!({ "target": "Warehouse AP" }))
        .await
        .unwrap_err();
    assert!(e.contains("Warehouse AP is in Example Org Two"), "{e}");
    // Both, once both are chosen.
    lab.allow("O2").await;
    assert!(lab
        .tool(
            "meraki_wireless_failures",
            json!({ "target": "Warehouse AP" })
        )
        .await
        .is_ok());
    assert!(lab
        .tool("meraki_wireless_failures", json!({ "target": "Lobby AP" }))
        .await
        .is_ok());
}

#[test]
fn the_assistant_is_told_to_read_a_meraki_device_itself() {
    let p = crate::ai::chat::SYSTEM_PROMPT;
    assert!(p.contains("with target set to its name or"), "{p}");
    assert!(p.contains("without asking for the network"));
}
