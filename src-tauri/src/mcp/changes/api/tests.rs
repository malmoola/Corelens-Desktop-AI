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
    /// Paths whose PUT is made and then answered with nothing: the
    /// connection closes before the answer.
    drop_after: Vec<String>,
    /// Paths that cannot be read once a PUT has reached them.
    unreadable_after_put: Vec<String>,
    /// What the Dashboard does to an object it keeps after a PUT: adds
    /// its own fields, leaves out what it never returns.
    shape: Option<fn(&mut Value)>,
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
                let put_seen = d.seen.iter().any(|(m, p, _)| m == "PUT" && *p == path);
                match method.as_str() {
                    "GET" if put_seen && d.unreadable_after_put.contains(&path) => {
                        (503, json!({"errors": ["Service unavailable"]}))
                    }
                    "GET" => match d.objects.get(&path) {
                        Some(v) => (200, v.clone()),
                        None => (404, json!({"errors": ["Not found"]})),
                    },
                    "PUT" if d.refuse.contains(&path) => {
                        (400, json!({"errors": ["Invalid value for allowedVlans"]}))
                    }
                    "PUT" => {
                        let shape = d.shape;
                        // Once: what is sent again is answered.
                        let drop = d.drop_after.contains(&path);
                        d.drop_after.retain(|p| *p != path);
                        let o = d.objects.entry(path.clone()).or_insert(json!({}));
                        if let (Some(o), Some(b)) = (o.as_object_mut(), body.as_object()) {
                            for (k, v) in b {
                                o.insert(k.clone(), v.clone());
                            }
                        }
                        if let Some(f) = shape {
                            f(o);
                        }
                        if drop {
                            (0, Value::Null)
                        } else {
                            (200, o.clone())
                        }
                    }
                    _ => (405, json!({"errors": ["Method not allowed"]})),
                }
            };
            if status == 0 {
                // Made, and never answered.
                drop(socket);
                continue;
            }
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

/// The steps as the approval sends them: each slot filled with the value
/// typed for the field at its pointer in the first step.
fn typed(hub: &ApiHub, c: &ApiChange, values: &[(&str, &str)]) -> Vec<ApiStep> {
    let values: Vec<SecretSlotValue> = values
        .iter()
        .map(|(pointer, value)| SecretSlotValue {
            step: 0,
            pointer: pointer.to_string(),
            value: value.to_string(),
        })
        .collect();
    fill_slots(&steps_of(hub, c), &c.secret_slots, &values).unwrap()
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
    // The two steps that went through were made, and both were undone.
    assert_eq!(
        c.exchanges
            .iter()
            .filter(|e| e.phase == "apply" && e.ok)
            .count(),
        2
    );
    assert_eq!(c.applied, 0, "no step is left standing");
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
    // The vault's own value an assistant put into a field no name marks as
    // a secret would be sent without the engineer seeing it: refused, and
    // the refusal does not say it.
    let hidden = propose_api(
        &state,
        &hub,
        "p1",
        &Source::Mcp { client: None },
        proposal(json!([{
            "method": "PUT",
            "path": "/networks/N_1/wireless/ssids/0",
            "body": { "name": PASSWORD },
        }])),
    )
    .unwrap_err();
    assert!(!hidden.contains(PASSWORD), "{hidden}");
    // Beside it, the slot for the RADIUS secret the engineer types.
    let c = proposed(
        &state,
        &hub,
        json!([{
            "method": "PUT",
            "path": "/networks/N_1/wireless/ssids/0",
            "body": { "name": "Guest", "radiusServers": [{ "host": "192.0.2.40", "port": 1812, "secret": SLOT }] },
            "what": "Point the SSID at the new RADIUS server"
        }]),
    );
    assert!(c.touches_secret);
    let kept = serde_json::to_string(&c).unwrap();
    assert!(!kept.contains(PASSWORD), "the record holds the secret");
    // The steps as proposed are kept in memory for the approval.
    assert!(serde_json::to_string(&steps_of(&hub, &c))
        .unwrap()
        .contains(SLOT));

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

/// Signs in to the fake Dashboard and approves `c`.
fn meraki_session(base: &str, c: &ApiChange) -> (Session, Approval) {
    let expected = c.confirm_name();
    let ok = approval(c, &expected, &expected).unwrap();
    let session = Session::Meraki(corelens_meraki::Client::for_testing(base, "fake-key").unwrap());
    (session, ok)
}

/// The Dashboard keeps a RADIUS server with an id of its own and never
/// returns its secret.
fn radius_shape(o: &mut Value) {
    if let Some(list) = o.get_mut("radiusServers").and_then(Value::as_array_mut) {
        for (i, s) in list.iter_mut().enumerate() {
            if let Some(m) = s.as_object_mut() {
                m.remove("secret");
                m.insert("id".into(), json!(format!("rs-{i}")));
            }
        }
    }
}

const PSK_AFTER: &str = "Example-Psk-After-123";
const PSK_BEFORE: &str = "Example-Psk-Before-456";
const RADIUS: &str = "Example-Radius-Secret-789";

#[tokio::test(flavor = "multi_thread")]
async fn secrets_named_by_their_field_never_reach_the_record_the_ledger_or_the_document() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, _d) = dashboard(Dashboard {
        objects: HashMap::from([(
            "/networks/N_1/wireless/ssids/0".into(),
            json!({"number": 0, "name": "Lobby", "psk": PSK_BEFORE, "radiusServers": []}),
        )]),
        shape: Some(radius_shape),
        ..Default::default()
    })
    .await;
    // Each secret field waits for the engineer, who types its value at
    // approval.
    let c = proposed(
        &state,
        &hub,
        json!([{
            "method": "PUT",
            "path": "/networks/N_1/wireless/ssids/0",
            "body": {
                "psk": SLOT,
                "radiusServers": [{ "host": "192.0.2.40", "port": 1812, "secret": SLOT }],
                "sharedSecret": SLOT, "preSharedKey": SLOT,
                "password": SLOT, "token": SLOT,
                "apiKey": SLOT, "key": SLOT
            }
        }]),
    );
    assert_eq!(c.secret_slots.len(), 8, "{:?}", c.secret_slots);
    let (session, ok) = meraki_session(&base, &c);
    let steps = typed(
        &hub,
        &c,
        &[
            ("/psk", PSK_AFTER),
            ("/radiusServers/0/secret", RADIUS),
            ("/sharedSecret", "Example-Shared-1"),
            ("/preSharedKey", "Example-Pre-2"),
            ("/password", "Example-Pass-3"),
            ("/token", "Example-Token-4"),
            ("/apiKey", "Example-ApiKey-5"),
            ("/key", "Example-Key-6"),
        ],
    );
    let c = carry_out(&state, &hub, &session, &ok, c, &steps, &|_| {}).await;
    assert!(
        c.before_touches_secret,
        "the PSK read before is held in memory only"
    );

    let secrets = crate::mcp::vault_secrets(&state);
    let md = document::markdown("Example project", &c, &secrets);
    let conn = state.db.lock().unwrap();
    let row: String = conn
        .query_row("SELECT body FROM api_changes WHERE id = ?1", [&c.id], |r| {
            r.get(0)
        })
        .unwrap_or_else(|_| serde_json::to_string(&c).unwrap());
    let records = ledger::records(&conn, &ledger::project_chain("p1")).unwrap();
    let ledger_text: String = records.iter().map(|r| r.3.to_string()).collect();
    for secret in [
        PSK_AFTER,
        PSK_BEFORE,
        RADIUS,
        "Example-Shared-1",
        "Example-Pre-2",
        "Example-Pass-3",
        "Example-Token-4",
        "Example-ApiKey-5",
        "Example-Key-6",
    ] {
        assert!(!row.contains(secret), "the record holds {secret}");
        assert!(
            !serde_json::to_string(&c).unwrap().contains(secret),
            "the record holds {secret}"
        );
        assert!(!ledger_text.contains(secret), "the ledger holds {secret}");
        assert!(!md.contains(secret), "the document holds {secret}");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_read_back_with_fields_the_api_adds_or_withholds_is_verified() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, d) = dashboard(Dashboard {
        objects: HashMap::from([(
            "/networks/N_1/wireless/ssids/0".into(),
            json!({"number": 0, "name": "Lobby", "radiusServers": []}),
        )]),
        shape: Some(radius_shape),
        ..Default::default()
    })
    .await;
    let c = proposed(
        &state,
        &hub,
        json!([{
            "method": "PUT",
            "path": "/networks/N_1/wireless/ssids/0",
            "body": { "radiusServers": [{ "host": "192.0.2.40", "port": 1812, "secret": SLOT }] }
        }]),
    );
    let (session, ok) = meraki_session(&base, &c);
    let steps = typed(&hub, &c, &[("/radiusServers/0/secret", RADIUS)]);
    let c = carry_out(&state, &hub, &session, &ok, c, &steps, &|_| {}).await;
    assert_eq!(c.status, ApiStatus::Verified, "{}", c.note);
    assert_eq!(
        sent(&d).iter().filter(|(m, _)| m == "PUT").count(),
        1,
        "a good change is not rolled back"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_read_back_that_cannot_be_read_is_unverified_and_not_rolled_back() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, d) = dashboard(Dashboard {
        objects: HashMap::from([("/networks/N_1/a".into(), json!({"value": "a-before"}))]),
        unreadable_after_put: vec!["/networks/N_1/a".into()],
        ..Default::default()
    })
    .await;
    let c = proposed(
        &state,
        &hub,
        json!([{ "method": "PUT", "path": "/networks/N_1/a", "body": { "value": "a-after" } }]),
    );
    let (session, ok) = meraki_session(&base, &c);
    let steps = steps_of(&hub, &c);
    let c = carry_out(&state, &hub, &session, &ok, c, &steps, &|_| {}).await;
    assert_eq!(c.status.as_str(), "unverified", "{}", c.note);
    assert!(c.note.contains("could not be read back"), "{}", c.note);
    assert_eq!(sent(&d).iter().filter(|(m, _)| m == "PUT").count(), 1);
    assert_eq!(
        d.lock().unwrap().objects["/networks/N_1/a"]["value"],
        "a-after"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn a_step_with_no_clear_answer_is_put_back_too() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, d) = dashboard(Dashboard {
        objects: HashMap::from([
            ("/networks/N_1/a".into(), json!({"value": "a-before"})),
            ("/networks/N_1/b".into(), json!({"value": "b-before"})),
        ]),
        drop_after: vec!["/networks/N_1/b".into()],
        ..Default::default()
    })
    .await;
    let c = proposed(
        &state,
        &hub,
        json!([
            { "method": "PUT", "path": "/networks/N_1/a", "body": { "value": "a-after" } },
            { "method": "PUT", "path": "/networks/N_1/b", "body": { "value": "b-after" } }
        ]),
    );
    let (session, ok) = meraki_session(&base, &c);
    let steps = steps_of(&hub, &c);
    let c = carry_out(&state, &hub, &session, &ok, c, &steps, &|_| {}).await;
    let dash = d.lock().unwrap();
    assert_eq!(
        dash.objects["/networks/N_1/b"]["value"], "b-before",
        "{}",
        c.note
    );
    assert_eq!(
        dash.objects["/networks/N_1/a"]["value"], "a-before",
        "{}",
        c.note
    );
    assert_eq!(c.status, ApiStatus::Failed, "{}", c.note);
    assert!(c.note.contains("put back"), "{}", c.note);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_second_rollback_sends_only_the_steps_not_yet_undone() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, d) = dashboard(Dashboard {
        objects: HashMap::from([
            ("/networks/N_1/a".into(), json!({"value": "a-before"})),
            ("/networks/N_1/b".into(), json!({"value": "b-before"})),
        ]),
        ..Default::default()
    })
    .await;
    let c = proposed(
        &state,
        &hub,
        json!([
            { "method": "PUT", "path": "/networks/N_1/a", "body": { "value": "a-after" } },
            { "method": "PUT", "path": "/networks/N_1/b", "body": { "value": "b-after" } }
        ]),
    );
    let (session, ok) = meraki_session(&base, &c);
    let steps = steps_of(&hub, &c);
    let mut c = carry_out(&state, &hub, &session, &ok, c, &steps, &|_| {}).await;
    assert_eq!(c.status, ApiStatus::Verified, "{}", c.note);
    let before = hub.before.lock().unwrap().get(&c.id).cloned().unwrap();

    // The first rollback puts b back and is refused at a.
    d.lock().unwrap().refuse = vec!["/networks/N_1/a".into()];
    assert!(
        put_back(&state, &session, &ok, &mut c, &steps, &before, &|_| {})
            .await
            .is_err()
    );
    assert_eq!(c.applied, 1, "b is undone");
    // The second sends only what the first did not put back.
    d.lock().unwrap().refuse.clear();
    let n = d.lock().unwrap().seen.len();
    put_back(&state, &session, &ok, &mut c, &steps, &before, &|_| {})
        .await
        .unwrap();
    assert_eq!(c.applied, 0);
    assert_eq!(sent(&d)[n..], [s("PUT", "/networks/N_1/a")]);
}

#[test]
fn a_read_path_other_than_the_path_a_put_or_delete_changes_is_refused() {
    let mut p = proposal(json!([{
        "method": "PUT", "path": "/networks/N_1/a", "body": { "v": 1 }, "read": "/networks/N_1/b"
    }]));
    assert!(
        check(&p).is_err(),
        "another object's state is not what a rollback puts back"
    );
    p.steps[0].read = Some("/networks/N_1/a?fields=all".into());
    assert!(check(&p).is_ok(), "the same object, with a query");
    p.steps[0].method = Method::Delete;
    p.steps[0].read = Some("/networks/N_1/c".into());
    assert!(check(&p).is_err());
}

#[test]
fn percent_encoded_paths_are_refused() {
    for bad in [
        "/networks/N_1/%2e%2e/organizations",
        "/networks/%2E%2E/x",
        "/networks/N_1/%2fadmin",
    ] {
        assert!(!path_ok(bad), "{bad}");
    }
    assert!(path_ok("/networks/N_1/wireless/ssids/0"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_put_on_what_an_earlier_post_creates_is_refused_with_its_reason() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let (base, d) = dashboard(Dashboard::default()).await;
    let c = proposed(
        &state,
        &hub,
        json!([
            { "method": "POST", "path": "/networks/N_1/appliance/vlans", "body": { "id": "40", "name": "Lab" } },
            { "method": "PUT", "path": "/networks/N_1/appliance/vlans/40", "body": { "dhcpLeaseTime": "4 hours" } }
        ]),
    );
    let (session, ok) = meraki_session(&base, &c);
    let steps = steps_of(&hub, &c);
    let c = carry_out(&state, &hub, &session, &ok, c, &steps, &|_| {}).await;
    assert_eq!(c.status, ApiStatus::Failed);
    assert!(c.note.starts_with("Nothing was sent"), "{}", c.note);
    assert!(c.note.contains("separate changes"), "{}", c.note);
    assert!(sent(&d).iter().all(|(m, _)| m == "GET"));
}

#[test]
fn a_decision_waits_for_the_record_as_it_is_once_the_change_is_taken() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let c = proposed(
        &state,
        &hub,
        json!([{ "method": "PUT", "path": "/networks/N_1/a", "body": { "v": 1 } }]),
    );
    let pending = |c: &ApiChange| {
        if c.status == ApiStatus::Pending {
            Ok(())
        } else {
            Err("decided".to_string())
        }
    };
    // Another decision went through while this one was being typed.
    let mut moved = c.clone();
    moved.status = ApiStatus::Verified;
    store::put(&state.db.lock().unwrap(), &moved).unwrap();
    assert!(claim(&state, &hub, &c.id, pending).is_err());
    // And the change is not left taken.
    assert!(hub.take_busy(&c.id).is_ok());
}

fn fmc_proposed(state: &AppState, hub: &ApiHub, steps: Value) -> ApiChange {
    let p: Proposal = serde_json::from_value(json!({
        "target": "fmc",
        "host": "fmc.example.invalid",
        "credentialId": "cred-1",
        "touches": { "name": "EDGE-POLICY" },
        "title": "Remove a rule",
        "why": "It is shadowed.",
        "steps": steps,
        "deployTo": [{ "id": "dev-0001", "name": "FTD-EXAMPLE-1" }],
    }))
    .unwrap();
    propose_api(
        state,
        hub,
        "p1",
        &Source::Mcp {
            client: Some("test".into()),
        },
        p,
    )
    .unwrap()
}

#[tokio::test(flavor = "multi_thread")]
async fn a_rule_deleted_from_an_ordered_list_is_not_promised_back_by_a_rollback() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let path = "/policy/accesspolicies/AP-0001/accessrules/R-0001";
    let c = fmc_proposed(&state, &hub, json!([{ "method": "DELETE", "path": path }]));
    assert!(
        c.rollback_limits
            .iter()
            .any(|l| l.contains("Step 1") && l.contains("ordered list")),
        "{:?}",
        c.rollback_limits
    );
    let secrets = crate::mcp::vault_secrets(&state);
    let md = document::markdown("Example project", &c, &secrets);
    assert!(md.contains("ordered list"), "{md}");

    // A rollback refuses it rather than add the rule at the list's end.
    let (base, d) = dashboard(Dashboard::default()).await;
    let mut c = c;
    c.applied = 1;
    let (session, ok) = {
        let mut m = c.clone();
        m.proposal.target = ApiTarget::Meraki;
        meraki_session(&base, &m)
    };
    let steps = steps_of(&hub, &c);
    let before = vec![(0usize, json!({"name": "allow-web", "action": "ALLOW"}))];
    let e = put_back(&state, &session, &ok, &mut c, &steps, &before, &|_| {})
        .await
        .unwrap_err();
    assert!(e.contains("by hand"), "{e}");
    assert!(sent(&d).is_empty(), "nothing was sent");
    assert_eq!(c.applied, 1);
}

#[test]
fn a_secret_a_rollback_cannot_put_back_is_said_in_the_proposal() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let c = proposed(
        &state,
        &hub,
        json!([{
            "method": "PUT",
            "path": "/networks/N_1/wireless/ssids/0",
            "body": { "radiusServers": [{ "host": "192.0.2.40", "port": 1812, "secret": SLOT }] }
        }]),
    );
    assert!(
        c.rollback_limits
            .iter()
            .any(|l| l.contains("radiusServers[].secret")),
        "{:?}",
        c.rollback_limits
    );
    let secrets = crate::mcp::vault_secrets(&state);
    let md = document::markdown("Example project", &c, &secrets);
    assert!(md.contains("radiusServers[].secret"), "{md}");
    assert!(!md.contains(RADIUS));
}

#[test]
fn a_check_of_a_secret_field_is_refused() {
    let mut p = proposal(
        json!([{ "method": "PUT", "path": "/networks/N_1/wireless/ssids/0", "body": { "name": "Lobby" } }]),
    );
    p.expect = vec![Expect {
        path: "/networks/N_1/wireless/ssids/0".into(),
        pointer: "/psk".into(),
        value: json!("Example-Psk-123"),
    }];
    assert!(check(&p).is_err());
    p.expect[0].pointer = String::new();
    p.expect[0].value = json!({ "psk": "Example-Psk-123" });
    assert!(check(&p).is_err());
    p.expect[0].value = json!({ "name": "Lobby" });
    assert!(check(&p).is_ok());
}

#[test]
fn devices_to_deploy_to_must_be_the_ones_the_fmc_names() {
    let at = |named: Option<&str>| DeployCheck {
        id: "dev-0001".into(),
        shown: "FTD-EXAMPLE-1".into(),
        named: named.map(str::to_string),
        listed: true,
        pending: vec![],
        step: None,
    };
    assert!(deploy_mismatch(&[at(Some("FTD-EXAMPLE-1"))]).is_none());
    let wrong = deploy_mismatch(&[at(Some("FTD-EXAMPLE-2"))]).unwrap();
    assert!(
        wrong.contains("FTD-EXAMPLE-2") && wrong.contains("FTD-EXAMPLE-1"),
        "{wrong}"
    );
    assert!(deploy_mismatch(&[at(None)])
        .unwrap()
        .contains("no device dev-0001"));
}

#[test]
fn a_setting_that_is_a_secret_by_its_name_shows_neither_value() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    let mut p = proposal(
        json!([{ "method": "PUT", "path": "/networks/N_1/wireless/ssids/0", "body": { "psk": SLOT } }]),
    );
    p.settings = vec![Setting {
        name: "psk".into(),
        before: PSK_BEFORE.into(),
        after: PSK_AFTER.into(),
    }];
    let c = propose_api(
        &state,
        &hub,
        "p1",
        &Source::Mcp {
            client: Some("test".into()),
        },
        p,
    )
    .unwrap();
    let kept = serde_json::to_string(&c).unwrap();
    assert!(
        !kept.contains(PSK_BEFORE) && !kept.contains(PSK_AFTER),
        "{kept}"
    );
}

// Whoever proposes never sees a secret, so a value in a field that is a
// secret by its name was made up: sent, it would become the SSID's key.
#[test]
fn a_secret_given_with_a_proposal_is_refused() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    for body in [
        json!({ "name": "LAB", "psk": "invented-psk-1" }),
        json!({ "radiusServers": [{ "host": "192.0.2.40", "port": 1812, "secret": "invented-2" }] }),
        json!({ "psk": 12345678 }),
        json!({ "psk": PASSWORD }),
    ] {
        let refused = propose_api(
            &state,
            &hub,
            "p1",
            &Source::Mcp {
                client: Some("test".into()),
            },
            proposal(json!([{ "method": "PUT", "path": "/networks/N_1/wireless/ssids/0", "body": body }])),
        )
        .unwrap_err();
        assert!(refused.contains("may be made up"), "{refused}");
        assert!(
            !refused.contains("invented") && !refused.contains(PASSWORD),
            "{refused}"
        );
    }
    assert!(hub.proposed.lock().unwrap().is_empty());
    // A field left out, null or a yes/no is no secret given.
    for body in [
        json!({ "name": "LAB" }),
        json!({ "name": "LAB", "psk": null }),
        json!({ "name": "LAB", "pskEnabled": true }),
    ] {
        propose_api(
            &state,
            &hub,
            "p1",
            &Source::Mcp { client: None },
            proposal(json!([{ "method": "PUT", "path": "/networks/N_1/wireless/ssids/0", "body": body }])),
        )
        .unwrap();
    }
    // The slot takes the engineer's value, and only in a secret field.
    let c = proposed(
        &state,
        &hub,
        json!([{ "method": "PUT", "path": "/networks/N_1/wireless/ssids/0", "body": { "name": "LAB", "psk": SLOT } }]),
    );
    assert_eq!(
        c.secret_slots,
        vec![SecretSlot {
            step: 0,
            pointer: "/psk".into(),
            field: "psk".into()
        }]
    );
    let refused = propose_api(
        &state,
        &hub,
        "p1",
        &Source::Mcp { client: None },
        proposal(json!([{ "method": "PUT", "path": "/networks/N_1/wireless/ssids/0", "body": { "name": SLOT } }])),
    )
    .unwrap_err();
    assert!(refused.contains("not a secret"), "{refused}");
    let value = |v: &str| SecretSlotValue {
        step: 0,
        pointer: "/psk".into(),
        value: v.into(),
    };
    let steps = steps_of(&hub, &c);
    assert!(fill_slots(&steps, &c.secret_slots, &[])
        .unwrap_err()
        .contains("only you type"));
    assert!(fill_slots(&steps, &c.secret_slots, &[value("")]).is_err());
    assert!(fill_slots(&steps, &c.secret_slots, &[value("<removed-by-corelens>")]).is_err());
    let filled = fill_slots(&steps, &c.secret_slots, &[value("Example-Typed-1")]).unwrap();
    assert_eq!(filled[0].body.as_ref().unwrap()["psk"], "Example-Typed-1");
    assert!(!serde_json::to_string(&c)
        .unwrap()
        .contains("Example-Typed-1"));
}

// An assistant sees every secret as the mark and may hand it back in a
// body: sent, the SSID's key would become the mark itself.
#[test]
fn a_step_that_holds_the_mark_is_refused() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    for mark in ["<removed-by-corelens>", "&lt;removed-by-corelens&gt;"] {
        let refused = propose_api(
            &state,
            &hub,
            "p1",
            &Source::Mcp {
                client: Some("test".into()),
            },
            proposal(json!([{
                "method": "PUT",
                "path": "/networks/N_1/wireless/ssids/0",
                "body": { "name": "LAB", "psk": mark },
                "what": "Rename the SSID"
            }])),
        )
        .unwrap_err();
        assert!(refused.contains("the mark"), "{refused}");
    }
    assert!(hub.proposed.lock().unwrap().is_empty());
}

// A personal identifier held back is shown as a placeholder: sent back in
// a body, a name would become the placeholder itself.
#[test]
fn a_step_that_holds_the_personal_placeholder_is_refused() {
    let state = app_state_as("SW1", true);
    let hub = ApiHub::default();
    for placeholder in ["<person>#3fa9c1", "&lt;person&gt;#3fa9c1"] {
        let refused = propose_api(
            &state,
            &hub,
            "p1",
            &Source::Mcp {
                client: Some("test".into()),
            },
            proposal(json!([{
                "method": "PUT",
                "path": "/networks/N_1/wireless/ssids/0",
                "body": { "name": placeholder },
                "what": "Rename the SSID"
            }])),
        )
        .unwrap_err();
        assert!(refused.contains("placeholder"), "{refused}");
    }
    assert!(hub.proposed.lock().unwrap().is_empty());
}

#[test]
fn a_step_the_dialog_could_not_show_as_sent_is_refused() {
    let step = |path: &str, body: Value| {
        proposal(json!([{ "method": "PUT", "path": path, "body": body }]))
    };
    assert!(check(&step("/networks/L_1/vlans/10", json!({ "name": "Guest" }))).is_ok());
    for body in [
        json!({ "name": "Guest\nallow all" }),
        json!({ "name": "a\u{202e}b" }),
        json!({ "name": "a\u{200b}b" }),
        json!({ "name": format!("Guest{}allow", " ".repeat(40)) }),
    ] {
        assert!(
            check(&step("/networks/L_1/vlans/10", body.clone())).is_err(),
            "{body}"
        );
    }
    assert!(check(&step("/networks/L_1/vlans/10#x", json!({}))).is_err());
}

#[test]
fn an_fmc_deployment_is_not_a_step() {
    let mut p = proposal(
        json!([{ "method": "POST", "path": "/deployment/deploymentrequests", "body": { "deviceList": ["dev-1"] } }]),
    );
    p.target = ApiTarget::Fmc;
    p.host = Some("fmc.example.com".into());
    let e = check(&p).unwrap_err();
    assert!(e.contains("deploy_to"), "{e}");
}

#[test]
fn an_fmc_change_names_a_host_and_nothing_else() {
    let mut p = proposal(
        json!([{ "method": "PUT", "path": "/object/networks/n-1", "body": { "name": "x" } }]),
    );
    p.target = ApiTarget::Fmc;
    let host = |p: &mut super::Proposal, h: &str| {
        p.host = Some(h.into());
        super::host_ok(p)
    };
    for h in [
        "fmc.example.com",
        "192.0.2.5:8443",
        "[2001:db8::5]:443",
        "2001:db8::5",
    ] {
        assert!(host(&mut p, h).is_ok(), "{h}");
    }
    for h in [
        "[api.us.security.cisco.com]@192.0.2.66",
        "fmc.example.com@192.0.2.66",
        "fmc.example.com/x",
        "fmc.example.com#",
        "fmc.example.com:443:1",
        "[fmc.example.com]",
        "fmc example.com",
        "",
    ] {
        assert!(host(&mut p, h).is_err(), "{h}");
        assert!(check(&p).is_err(), "{h}");
    }
    p.target = ApiTarget::Cdfmc;
    assert!(host(&mut p, "fmc.example.com").is_err());
}

#[test]
fn a_step_that_would_hide_part_of_itself_is_refused() {
    let given =
        proposal(json!([{ "method": "PUT", "path": "/networks/L_1/a", "body": { "name": "x" } }]))
            .steps;
    assert_eq!(hidden_in(&given, &given), None);
    let mut shown = given.clone();
    shown[0].body = Some(json!({ "name": "<removed-by-corelens>" }));
    assert_eq!(hidden_in(&given, &shown), Some(0));
}

#[test]
fn the_vendors_own_names_for_a_secret_are_known() {
    for k in ["v3AuthPass", "v3PrivPass", "regKey", "keyString", "authPwd"] {
        assert!(super::secret_key(k), "{k}");
    }
    for k in ["bypass", "enabled", "keyId", "name"] {
        assert!(!super::secret_key(k), "{k}");
    }
}

#[test]
fn a_path_holds_no_part_that_is_dropped_on_the_way() {
    for p in ["/a/./b", "/a//b", "//a", "/a/b#c", "/./a"] {
        assert!(!super::path_ok(p), "{p}");
    }
    for p in ["/a/b", "/a/b/", "/a/b?x=1&y=//z"] {
        assert!(super::path_ok(p), "{p}");
    }
}
