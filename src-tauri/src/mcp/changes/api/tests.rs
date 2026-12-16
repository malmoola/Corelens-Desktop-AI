//! The API change path against a fake Meraki Dashboard on loopback: the
//! approval, the steps sent each once, the rollback last step first, and a
//! downloaded proposal. Every value is invented; the one secret is the test
//! vault's fixture password.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

use super::*;
use crate::mcp::fake_device::PASSWORD;
use crate::mcp::roundtrip::app_state_as;

/// One request: its method, its path under the API, its body.
type Seen = (String, String, Value);

/// The Dashboard's objects by path, what it was asked, and the paths whose
/// PUT it refuses.
#[derive(Default)]
struct Dashboard {
    objects: HashMap<String, Value>,
    seen: Vec<Seen>,
    refuse: Vec<String>,
}

async fn dashboard(d: Dashboard) -> (String, Arc<Mutex<Dashboard>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let shared = Arc::new(Mutex::new(d));
    let state = Arc::clone(&shared);
    tokio::spawn(async move {
        while let Ok((mut socket, _)) = listener.accept().await {
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            let (method, path, body) = loop {
                let n = socket.read(&mut chunk).await.unwrap_or(0);
                if n == 0 {
                    break (String::new(), String::new(), Value::Null);
                }
                buf.extend_from_slice(&chunk[..n]);
                let Some(end) = buf.windows(4).position(|w| w == b"\r\n\r\n") else {
                    continue;
                };
                let head = String::from_utf8_lossy(&buf[..end]).to_string();
                let len = head
                    .lines()
                    .filter_map(|l| l.split_once(':'))
                    .find(|(k, _)| k.trim().eq_ignore_ascii_case("content-length"))
                    .and_then(|(_, v)| v.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if buf.len() < end + 4 + len {
                    continue;
                }
                let mut first = head.lines().next().unwrap_or("").split_whitespace();
                let method = first.next().unwrap_or("").to_string();
                let path = first
                    .next()
                    .unwrap_or("")
                    .trim_start_matches("/api/v1")
                    .to_string();
                let body =
                    serde_json::from_slice(&buf[end + 4..end + 4 + len]).unwrap_or(Value::Null);
                break (method, path, body);
            };
            if method.is_empty() {
                continue;
            }
            let (status, answer) = {
                let mut d = state.lock().unwrap();
                d.seen.push((method.clone(), path.clone(), body.clone()));
                match method.as_str() {
                    "GET" => match d.objects.get(&path) {
                        Some(v) => (200, v.clone()),
                        None => (404, json!({"errors": ["Not found"]})),
                    },
                    "PUT" if d.refuse.contains(&path) => {
                        (400, json!({"errors": ["Invalid value for allowedVlans"]}))
                    }
                    "PUT" => {
                        let o = d.objects.entry(path.clone()).or_insert(json!({}));
                        if let (Some(o), Some(b)) = (o.as_object_mut(), body.as_object()) {
                            for (k, v) in b {
                                o.insert(k.clone(), v.clone());
                            }
                        }
                        (200, o.clone())
                    }
                    _ => (405, json!({"errors": ["Method not allowed"]})),
                }
            };
            let text = answer.to_string();
            let out = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{text}",
                text.len()
            );
            let _ = socket.write_all(out.as_bytes()).await;
        }
    });
    (format!("http://127.0.0.1:{port}/api/v1"), shared)
}

fn proposal(steps: Value) -> Proposal {
    serde_json::from_value(json!({
        "target": "meraki",
        "credentialId": "cred-1",
        "touches": { "network": "Branch Office", "name": "Branch Office" },
        "title": "Allow VLAN 30 to the lobby access point",
        "why": "Its clients get no address.",
        "steps": steps,
    }))
    .unwrap()
}

fn proposed(state: &AppState, hub: &ApiHub, steps: Value) -> ApiChange {
    propose_api(
        state,
        hub,
        "p1",
        &Source::Mcp {
            client: Some("test".into()),
        },
        proposal(steps),
    )
    .unwrap()
}

fn steps_of(hub: &ApiHub, c: &ApiChange) -> Vec<ApiStep> {
    hub.proposed.lock().unwrap().get(&c.id).cloned().unwrap()
}

fn sent(d: &Arc<Mutex<Dashboard>>) -> Vec<(String, String)> {
    d.lock()
        .unwrap()
        .seen
        .iter()
        .map(|(m, p, _)| (m.clone(), p.clone()))
        .collect()
}

fn s(m: &str, p: &str) -> (String, String) {
    (m.to_string(), p.to_string())
}

#[test]
fn an_approval_is_made_only_with_the_name_typed_as_shown() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let c = proposed(
        &state,
        &hub,
        json!([{ "method": "PUT", "path": "/networks/N_1/x", "body": { "a": 1 } }]),
    );
    let expected = c.confirm_name();
    assert_eq!(expected, "Branch Office");
    assert!(approval(&c, "", &expected).is_none());
    assert!(approval(&c, "branch office", &expected).is_none());
    assert!(approval(&c, "Branch", &expected).is_none());
    assert!(matches!(
        approval(&c, "Branch Office", &expected),
        Some(Approval::Meraki(_))
    ));
    // An FMC change's approval is the FMC module's, and only its own.
    let mut fmc = c.clone();
    fmc.proposal.target = ApiTarget::Fmc;
    assert!(matches!(
        approval(&fmc, "Branch Office", &expected),
        Some(Approval::Fmc(_))
    ));
    assert!(approval(&fmc, "Branch Offic", &expected).is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn an_approved_change_is_sent_once_step_by_step_and_read_back() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, d) = dashboard(Dashboard {
        objects: HashMap::from([
            (
                "/devices/Q2SW-FAKE-0001/switch/ports/5".into(),
                json!({"portId": "5", "allowedVlans": "1,20"}),
            ),
            (
                "/networks/N_1/appliance/vlans/30".into(),
                json!({"id": "30", "dhcpLeaseTime": "1 day"}),
            ),
        ]),
        ..Default::default()
    })
    .await;
    let c = proposed(
        &state,
        &hub,
        json!([
            { "method": "PUT", "path": "/devices/Q2SW-FAKE-0001/switch/ports/5", "body": { "allowedVlans": "1,20,30" } },
            { "method": "PUT", "path": "/networks/N_1/appliance/vlans/30", "body": { "dhcpLeaseTime": "4 hours" } }
        ]),
    );
    let steps = steps_of(&hub, &c);
    let expected = c.confirm_name();
    let ok = approval(&c, &expected, &expected).unwrap();
    let session = Session::Meraki(corelens_meraki::Client::for_testing(&base, "fake-key").unwrap());
    let kept = Mutex::new(0usize);
    let keep = |_: &mut ApiChange| *kept.lock().unwrap() += 1;
    let c = carry_out(&state, &hub, &session, &ok, c, &steps, &keep).await;

    assert_eq!(c.status, ApiStatus::Verified, "{}", c.note);
    assert_eq!(c.applied, 2);
    assert!(c.verification.iter().all(|v| v.ok));
    assert_eq!(
        sent(&d),
        [
            s("GET", "/devices/Q2SW-FAKE-0001/switch/ports/5"),
            s("GET", "/networks/N_1/appliance/vlans/30"),
            s("PUT", "/devices/Q2SW-FAKE-0001/switch/ports/5"),
            s("PUT", "/networks/N_1/appliance/vlans/30"),
            s("GET", "/devices/Q2SW-FAKE-0001/switch/ports/5"),
            s("GET", "/networks/N_1/appliance/vlans/30"),
        ],
        "the state before, each step once, the read-back"
    );
    assert_eq!(c.before[0].body["allowedVlans"], "1,20");
    assert!(*kept.lock().unwrap() >= 3, "the record is kept as it moves");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_refused_step_puts_back_the_steps_before_it_last_first_and_sends_nothing_twice() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, d) = dashboard(Dashboard {
        objects: HashMap::from([
            ("/networks/N_1/a".into(), json!({"value": "a-before"})),
            ("/networks/N_1/b".into(), json!({"value": "b-before"})),
            ("/networks/N_1/c".into(), json!({"value": "c-before"})),
        ]),
        refuse: vec!["/networks/N_1/c".into()],
        ..Default::default()
    })
    .await;
    let c = proposed(
        &state,
        &hub,
        json!([
            { "method": "PUT", "path": "/networks/N_1/a", "body": { "value": "a-after" } },
            { "method": "PUT", "path": "/networks/N_1/b", "body": { "value": "b-after" } },
            { "method": "PUT", "path": "/networks/N_1/c", "body": { "value": "c-after" } }
        ]),
    );
    let steps = steps_of(&hub, &c);
    let expected = c.confirm_name();
    let ok = approval(&c, &expected, &expected).unwrap();
    let session = Session::Meraki(corelens_meraki::Client::for_testing(&base, "fake-key").unwrap());
    let c = carry_out(&state, &hub, &session, &ok, c, &steps, &|_| {}).await;

    assert_eq!(c.status, ApiStatus::Failed, "{}", c.note);
    assert!(c.note.contains("step 3"), "{}", c.note);
    assert!(c.note.contains("put back"), "{}", c.note);
    assert_eq!(c.applied, 2);
    assert_eq!(
        sent(&d),
        [
            s("GET", "/networks/N_1/a"),
            s("GET", "/networks/N_1/b"),
            s("GET", "/networks/N_1/c"),
            s("PUT", "/networks/N_1/a"),
            s("PUT", "/networks/N_1/b"),
            s("PUT", "/networks/N_1/c"),
            // The rollback: the last step that went through first.
            s("PUT", "/networks/N_1/b"),
            s("PUT", "/networks/N_1/a"),
        ]
    );
    let dash = d.lock().unwrap();
    assert_eq!(dash.seen[6].2, json!({"value": "b-before"}));
    assert_eq!(dash.seen[7].2, json!({"value": "a-before"}));
    assert_eq!(dash.objects["/networks/N_1/a"]["value"], "a-before");
    assert_eq!(dash.objects["/networks/N_1/b"]["value"], "b-before");
    assert_eq!(dash.objects["/networks/N_1/c"]["value"], "c-before");
    let phases: Vec<&str> = c.exchanges.iter().map(|e| e.phase.as_str()).collect();
    assert_eq!(
        phases,
        ["before", "before", "before", "apply", "apply", "apply", "rollback", "rollback"]
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_state_before_that_cannot_be_read_stops_the_change_before_anything_is_sent() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, d) = dashboard(Dashboard::default()).await;
    let c = proposed(
        &state,
        &hub,
        json!([{ "method": "PUT", "path": "/networks/N_1/missing", "body": { "value": 1 } }]),
    );
    let steps = steps_of(&hub, &c);
    let expected = c.confirm_name();
    let ok = approval(&c, &expected, &expected).unwrap();
    let session = Session::Meraki(corelens_meraki::Client::for_testing(&base, "fake-key").unwrap());
    let c = carry_out(&state, &hub, &session, &ok, c, &steps, &|_| {}).await;
    assert_eq!(c.status, ApiStatus::Failed);
    assert!(c.note.starts_with("Nothing was sent"), "{}", c.note);
    assert_eq!(sent(&d), [s("GET", "/networks/N_1/missing")]);
}

#[test]
fn a_downloaded_proposal_is_recorded_as_not_applied_and_holds_no_secret() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    // A RADIUS secret an assistant put into a body: the vault's own value.
    let c = proposed(
        &state,
        &hub,
        json!([{
            "method": "PUT",
            "path": "/networks/N_1/wireless/ssids/0",
            "body": { "radiusServers": [{ "host": "192.0.2.40", "port": 1812, "secret": PASSWORD }] },
            "what": "Point the SSID at the new RADIUS server"
        }]),
    );
    assert!(c.touches_secret);
    let kept = serde_json::to_string(&c).unwrap();
    assert!(!kept.contains(PASSWORD), "the record holds the secret");
    // The steps as proposed, secret and all, are in memory only.
    assert!(serde_json::to_string(&steps_of(&hub, &c))
        .unwrap()
        .contains(PASSWORD));

    let secrets = crate::mcp::vault_secrets(&state);
    let md = document::markdown("Example project", &c, &secrets);
    assert!(!md.contains(PASSWORD), "{md}");
    assert!(md.contains("/networks/N_1/wireless/ssids/0"), "{md}");

    record_download(&state, &secrets, "p1", &c.id, "md").unwrap();
    let conn = state.db.lock().unwrap();
    let records = ledger::records(&conn, &ledger::project_chain("p1")).unwrap();
    let download = records
        .iter()
        .find(|(_, kind, _, _)| kind == "proposal_downloaded")
        .expect("the download is recorded");
    assert_eq!(download.3["id"], c.id.as_str());
    assert_eq!(download.3["note"], "proposal downloaded, not applied");
    assert_eq!(download.2, ledger::ENGINEER);
    for (_, kind, _, body) in &records {
        assert!(
            !body.to_string().contains(PASSWORD),
            "{kind} holds the secret"
        );
    }
    // Downloading decides nothing: the change still waits.
    let still = store::get(&conn, &c.id).unwrap().unwrap();
    assert_eq!(still.status, ApiStatus::Pending);
}
