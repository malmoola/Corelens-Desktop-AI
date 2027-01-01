//! Diagnose reaches a device with no login of its own the way it can: an
//! FTD through the FMC that manages it, a FortiAP through its FortiGate, a
//! switch over SNMP; and one it cannot reach at all says what to set up.

use std::collections::BTreeMap;

use corelens_diagnose::model::Report;
use serde_json::{json, Value};

use super::*;
use crate::mcp::changes::Change;
use crate::mcp::fake_device::{FakeDevice, FakeKind, COMMUNITY};

fn node(id: &str, data: Value) -> Value {
    json!({ "id": id, "type": "device", "position": { "x": 0, "y": 0 }, "data": data })
}

/// The application with an unlocked vault and a project of these devices.
/// `ssh` keeps the project's login (`cred-1`); `snmp` saves an SNMP
/// credential for the project.
fn app(nodes: Vec<Value>, ssh: bool, snmp: bool) -> AppState {
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    {
        let conn = state.db.lock().unwrap();
        if !ssh {
            conn.execute("DELETE FROM credentials", []).unwrap();
        }
        if snmp {
            let key = state.vault_key.lock().unwrap();
            let sealed = corelens_discover::vault::seal(key.as_ref().unwrap(), COMMUNITY).unwrap();
            let c = db::StoredCredential {
                id: "snmp-1".into(),
                label: "read-only community".into(),
                kind: "snmp".into(),
                username: String::new(),
                secret: (sealed.nonce, sealed.ciphertext),
                extra: None,
                detail: String::new(),
                workspace_key: None,
            };
            db::save_credential(&conn, "p1", &c, 1).unwrap();
        }
        let package: db::ProjectPackage = serde_json::from_value(json!({
            "meta": { "id": "p1", "name": "Example project", "customer": "Example Co", "site": "HQ", "created_at": 1, "updated_at": 1 },
            "document_version": 1,
            "document": { "pages": [{ "id": "p", "name": "Site", "nodes": nodes, "edges": [] }] }
        }))
        .unwrap();
        db::upsert_project(&conn, &package).unwrap();
    }
    state
}

async fn diagnose(state: &AppState, port: u16, args: Value) -> Report {
    static NOOP: fn(&Activity) = |_| {};
    let hub = ChangeHub::default();
    let emit_change = |_: &Change| {};
    let host = Host {
        state,
        templates: None,
        ssh_port: port,
        emit: &NOOP,
        changes: Some(&hub),
        emit_change: &emit_change,
        source: Source::Operator,
        app: None,
    };
    let progress = |_: &Progress| {};
    let args: RunArgs = serde_json::from_value(args).unwrap();
    run(
        &host,
        "p1",
        &args,
        &new_run_id(),
        &progress,
        watch::channel(false).1,
    )
    .await
    .unwrap()
}

fn result<'a>(r: &'a Report, name: &str) -> &'a corelens_diagnose::model::DeviceResult {
    r.devices
        .iter()
        .find(|d| d.name == name)
        .unwrap_or_else(|| panic!("{name} not in {:?}", r.devices))
}

fn unchecked(r: &Report, name: &str) -> Vec<String> {
    r.not_checked
        .iter()
        .filter(|n| n.device == name && n.check == "*")
        .map(|n| n.why.clone())
        .collect()
}

fn credential_uses(state: &AppState) -> Vec<Value> {
    let conn = state.db.lock().unwrap();
    crate::mcp::ledger::records(&conn, &crate::mcp::ledger::project_chain("p1"))
        .unwrap()
        .into_iter()
        .filter(|(_, kind, _, _)| kind == crate::device_ledger::CREDENTIAL_USED)
        .map(|(_, _, _, body)| body)
        .collect()
}

const FTD_RECORDS: &str = r#"[{"id":"0000aaaa-0000-4000-8000-000000000041","name":"FTD-1","hostName":"127.0.0.41","model":"Cisco Firepower 1120 Threat Defense","sw_version":"7.4.1","healthStatus":"green","deploymentStatus":"DEPLOYED","isConnected":true}]"#;

/// An FTD with no login anywhere is read through the FMC that lists it:
/// not "no login", but reached, with the FMC's answers in the run.
#[tokio::test]
async fn an_ftd_with_no_login_is_diagnosed_through_the_fmc_that_manages_it() {
    let fmc = crate::managers::tests::fake_serving(FTD_RECORDS);
    let state = app(
        vec![node(
            "n1",
            json!({ "label": "FTD-1", "deviceType": "firewall", "vendor": "Cisco", "model": "Cisco Firepower 1120 Threat Defense", "addresses": [{ "label": "mgmt", "address": "127.0.0.41", "isPrimary": true }] }),
        )],
        false,
        false,
    );
    crate::managers::tests::save_fmc(&state, "Lab FMC", &fmc.host, &fmc.fingerprint);
    let r = diagnose(&state, 1, json!({ "scope": "project" })).await;
    assert!(unchecked(&r, "FTD-1").is_empty(), "{:?}", r.not_checked);
    let ftd = result(&r, "FTD-1");
    assert!(ftd.reached, "{ftd:?}");
    assert!(
        ftd.via.as_deref().unwrap_or("").contains("Lab FMC (FMC)"),
        "{ftd:?}"
    );
    let manager = result(&r, "Lab FMC (FMC)");
    assert!(manager.reached && manager.commands_run > 0, "{manager:?}");
    assert!(fmc
        .asked
        .lock()
        .unwrap()
        .iter()
        .any(|p| p.contains("/devices/devicerecords")));
    let md = corelens_diagnose::report::markdown("Example project", &r);
    assert!(
        md.contains("**FTD-1**: read through the FMC that manages it"),
        "{md}"
    );
}

/// A FortiAP with no login of its own, which refuses the project's login
/// (nothing answers there), is read through the FortiGate that manages
/// it: the FortiGate's list of its access points, cut down to this one.
#[tokio::test]
async fn a_fortiap_with_no_login_is_diagnosed_through_its_fortigate() {
    let fgt = FakeDevice::start_on(FakeKind::FortiOs, "127.0.0.51", 0).await;
    let list = include_str!(
        "../../../crates/corelens-discover/fixtures/fortigate_site/diagnose_wireless_controller_wlac_c_wtp.txt"
    )
    .replacen(
        "connection state : Connected (0-192.0.2.41:5246)",
        "connection state : Disconnected",
        1,
    );
    fgt.answer("diagnose wireless-controller wlac -c wtp", &list);
    let state = app(
        vec![
            node(
                "n1",
                json!({ "label": "FGT-1", "deviceType": "firewall", "vendor": "Fortinet", "model": "FortiGate 60F", "sshCredentialId": "cred-1", "addresses": [{ "label": "mgmt", "address": "127.0.0.51", "isPrimary": true }] }),
            ),
            node(
                "n2",
                json!({ "label": "LAB-AP-LOBBY", "deviceType": "access-point", "vendor": "Fortinet", "model": "FortiAP 231F", "managedBy": "FGT-1", "addresses": [{ "label": "mgmt", "address": "127.0.0.52", "isPrimary": true }] }),
            ),
        ],
        true,
        false,
    );
    let r = diagnose(
        &state,
        fgt.port,
        json!({ "scope": "devices", "targets": ["LAB-AP-LOBBY"] }),
    )
    .await;
    let ap = result(&r, "LAB-AP-LOBBY");
    assert!(ap.reached, "{ap:?} {:?}", r.not_checked);
    assert_eq!(ap.via.as_deref(), Some("its FortiGate FGT-1"));
    assert!(
        r.findings
            .iter()
            .any(|f| f.check == "wireless.fortiap_not_connected" && f.device == "LAB-AP-LOBBY"),
        "{:?}",
        r.findings
    );
    assert!(fgt
        .asked()
        .iter()
        .any(|c| c == "diagnose wireless-controller wlac -c wtp"));
    // Every command typed on the FortiGate was a read.
    assert!(fgt
        .asked()
        .iter()
        .all(|c| corelens_catalog::allowlist::verdict(c).is_ok()));
    assert!(
        credential_uses(&state)
            .iter()
            .any(|u| u.to_string().contains("read through its FortiGate")),
        "{:?}",
        credential_uses(&state)
    );
}

// ------------------------------------------------------------ SNMP agent

fn tlv(tag: u8, body: &[u8]) -> Vec<u8> {
    let mut out = vec![tag];
    let n = body.len();
    if n < 128 {
        out.push(n as u8);
    } else {
        let bytes: Vec<u8> = n
            .to_be_bytes()
            .iter()
            .copied()
            .skip_while(|b| *b == 0)
            .collect();
        out.push(0x80 | bytes.len() as u8);
        out.extend(bytes);
    }
    out.extend_from_slice(body);
    out
}

fn int_body(n: i64) -> Vec<u8> {
    let mut b = n.to_be_bytes().to_vec();
    while b.len() > 1 && ((b[0] == 0 && b[1] & 0x80 == 0) || (b[0] == 0xff && b[1] & 0x80 != 0)) {
        b.remove(0);
    }
    b
}

fn oid_body(o: &[u64]) -> Vec<u8> {
    let mut out = vec![(o[0] * 40 + o[1]) as u8];
    for &arc in &o[2..] {
        let mut stack = vec![(arc & 0x7f) as u8];
        let mut a = arc >> 7;
        while a > 0 {
            stack.push(0x80 | (a & 0x7f) as u8);
            a >>= 7;
        }
        stack.reverse();
        out.extend(stack);
    }
    out
}

fn oid(s: &str) -> Vec<u64> {
    s.split('.')
        .filter(|x| !x.is_empty())
        .map(|x| x.parse().unwrap())
        .collect()
}

/// A read-only v2c agent on `at` that answers GET and GETNEXT from `mib`
/// (OID to an encoded value) and nothing else; a SET is never answered.
/// Returns its port.
async fn snmp_agent(at: &str, mib: BTreeMap<Vec<u64>, Vec<u8>>) -> u16 {
    use snmp2::{MessageType, Pdu};
    let sock = tokio::net::UdpSocket::bind((at, 0)).await.unwrap();
    let port = sock.local_addr().unwrap().port();
    tokio::spawn(async move {
        let mut buf = vec![0u8; 65_535];
        loop {
            let Ok((n, from)) = sock.recv_from(&mut buf).await else {
                return;
            };
            let Ok(pdu) = Pdu::from_bytes(&buf[..n]) else {
                continue;
            };
            if pdu.community != COMMUNITY.as_bytes() {
                continue;
            }
            let next = match pdu.message_type {
                MessageType::GetRequest => false,
                MessageType::GetNextRequest => true,
                _ => continue,
            };
            let mut binds = Vec::new();
            for (o, _) in pdu.varbinds.clone() {
                let asked = oid(&o.to_string());
                let (name, value) = if next {
                    match mib.range(asked.clone()..).find(|(k, _)| **k != asked) {
                        Some((k, v)) => (k.clone(), v.clone()),
                        None => (asked, tlv(0x82, &[])),
                    }
                } else {
                    match mib.get(&asked) {
                        Some(v) => (asked, v.clone()),
                        None => (asked, tlv(0x81, &[])),
                    }
                };
                let mut vb = tlv(0x06, &oid_body(&name));
                vb.extend(value);
                binds.extend(tlv(0x30, &vb));
            }
            let mut body = tlv(0x02, &int_body(i64::from(pdu.req_id)));
            body.extend(tlv(0x02, &[0]));
            body.extend(tlv(0x02, &[0]));
            body.extend(tlv(0x30, &binds));
            let mut msg = tlv(0x02, &[1]);
            msg.extend(tlv(0x04, COMMUNITY.as_bytes()));
            msg.extend(tlv(0xa2, &body));
            let _ = sock.send_to(&tlv(0x30, &msg), from).await;
        }
    });
    port
}

/// A switch with no login, only an SNMP credential for the project, is
/// diagnosed over SNMP: a recent restart, a described port down and a
/// port counting input errors, each on that switch.
#[tokio::test]
async fn an_snmp_only_switch_is_diagnosed_over_snmp() {
    let text = |s: &str| tlv(0x04, s.as_bytes());
    let int = |n: i64| tlv(0x02, &int_body(n));
    let counter = |n: i64| tlv(0x41, &int_body(n));
    let mut mib: BTreeMap<Vec<u64>, Vec<u8>> = BTreeMap::new();
    mib.insert(
        oid("1.3.6.1.2.1.1.1.0"),
        text("Example switch software 1.0"),
    );
    mib.insert(
        oid("1.3.6.1.2.1.1.3.0"),
        tlv(0x43, &int_body(70 * 60 * 100)),
    );
    mib.insert(oid("1.3.6.1.2.1.1.5.0"), text("SW-SNMP"));
    for (i, name, admin, oper, in_err, alias) in [
        (1, "Port1", 1, 1, 4512, ""),
        (2, "Port2", 1, 2, 0, "Uplink to core"),
        (3, "Port3", 2, 2, 0, ""),
    ] {
        mib.insert(oid(&format!("1.3.6.1.2.1.2.2.1.2.{i}")), text(name));
        mib.insert(oid(&format!("1.3.6.1.2.1.2.2.1.7.{i}")), int(admin));
        mib.insert(oid(&format!("1.3.6.1.2.1.2.2.1.8.{i}")), int(oper));
        mib.insert(oid(&format!("1.3.6.1.2.1.2.2.1.14.{i}")), counter(in_err));
        mib.insert(oid(&format!("1.3.6.1.2.1.2.2.1.20.{i}")), counter(0));
        mib.insert(oid(&format!("1.3.6.1.2.1.31.1.1.1.1.{i}")), text(name));
        mib.insert(oid(&format!("1.3.6.1.2.1.31.1.1.1.18.{i}")), text(alias));
    }
    let port = snmp_agent("127.0.0.61", mib).await;
    through::SNMP_PORTS
        .lock()
        .unwrap()
        .insert("127.0.0.61".into(), port);
    let state = app(
        vec![node(
            "n1",
            json!({ "label": "SW-SNMP", "deviceType": "access-switch", "vendor": "Example", "addresses": [{ "label": "mgmt", "address": "127.0.0.61", "isPrimary": true }] }),
        )],
        false,
        true,
    );
    let r = diagnose(&state, 1, json!({ "scope": "project" })).await;
    let sw = result(&r, "SW-SNMP");
    assert!(sw.reached, "{sw:?} {:?}", r.not_checked);
    assert_eq!(sw.via.as_deref(), Some("SNMP"));
    let found = |check: &str, says: &str| {
        r.findings
            .iter()
            .any(|f| f.check == check && f.device == "SW-SNMP" && f.says.contains(says))
    };
    assert!(
        found("health.snmp_recent_reload", "1:10:00"),
        "{:?}",
        r.findings
    );
    assert!(
        found("l1.snmp_port_down", "Port2 (Uplink to core)"),
        "{:?}",
        r.findings
    );
    assert!(found("l1.snmp_input_errors", "4512"), "{:?}", r.findings);
    assert!(
        !r.findings.iter().any(|f| f.says.contains("Port3")),
        "a port shut by hand is not a fault: {:?}",
        r.findings
    );
    assert!(credential_uses(&state)
        .iter()
        .any(|u| u.to_string().contains("Diagnose: SNMP reads")));
}

/// A device nothing can reach says which ways were looked for and what to
/// set up, never only that no login is saved.
#[tokio::test]
async fn a_device_nothing_reaches_says_what_to_set_up() {
    let state = app(
        vec![
            node(
                "n1",
                json!({ "label": "FTD-9", "deviceType": "firewall", "vendor": "Cisco", "model": "Cisco Firepower 2110 Threat Defense", "addresses": [{ "label": "mgmt", "address": "127.0.0.71", "isPrimary": true }] }),
            ),
            node(
                "n2",
                json!({ "label": "SW-9", "deviceType": "access-switch", "vendor": "Example", "addresses": [{ "label": "mgmt", "address": "127.0.0.72", "isPrimary": true }] }),
            ),
        ],
        false,
        false,
    );
    let r = diagnose(&state, 1, json!({ "scope": "project" })).await;
    let ftd = unchecked(&r, "FTD-9").join(" ");
    for must in [
        "Add the FMC that manages FTD-9 under Settings > FMC and ISE",
        "Save an SNMP credential for the project",
        "Save a login for FTD-9",
    ] {
        assert!(ftd.contains(must), "{must}: {ftd}");
    }
    let sw = unchecked(&r, "SW-9").join(" ");
    assert!(
        sw.contains("Save a login for SW-9")
            && sw.contains("Save an SNMP credential for the project"),
        "{sw}"
    );
    assert!(
        !sw.contains("FMC"),
        "a switch is not told about an FMC: {sw}"
    );
}

/// The assistant's device tool says how a device is reached, and a device
/// with no login but another way says run_diagnostic reads it that way.
#[test]
fn the_assistant_s_device_tool_says_how_a_device_is_reached() {
    let state = app(
        vec![
            node(
                "n1",
                json!({ "label": "FGT-1", "deviceType": "firewall", "vendor": "Fortinet", "model": "FortiGate 60F", "sshCredentialId": "cred-1", "addresses": [{ "label": "mgmt", "address": "192.0.2.51", "isPrimary": true }] }),
            ),
            node(
                "n2",
                json!({ "label": "FAP-1", "deviceType": "access-point", "vendor": "Fortinet", "model": "FortiAP 231F", "managedBy": "FGT-1", "addresses": [{ "label": "mgmt", "address": "192.0.2.52", "isPrimary": true }] }),
            ),
        ],
        true,
        true,
    );
    let conn = state.db.lock().unwrap();
    let package = db::load_project(&conn, "p1").unwrap().unwrap();
    let ctx = tools::Ctx {
        conn: &conn,
        project: &package,
        backup_root: None,
        vault: tools::Vault::Unlocked,
        secrets: &Default::default(),
    };
    let fap = tools::run(&ctx, "get_device", &json!({ "target": "FAP-1" })).unwrap();
    assert!(
        fap.contains("Reached by: the project's saved login, then its FortiGate FGT-1, then SNMP with the project's SNMP credential"),
        "{fap}"
    );
    conn.execute("DELETE FROM credentials WHERE kind = 'ssh'", [])
        .unwrap();
    let fap = tools::run(&ctx, "get_device", &json!({ "target": "FAP-1" })).unwrap();
    assert!(
        fap.contains("Reached by: SNMP with the project's SNMP credential")
            && fap.contains("run_diagnostic reads it the way above"),
        "{fap}"
    );
}

// ------------------------------------------------- wireless controllers

/// A project of a controller with a login and an access point it manages
/// (recorded as `managedBy`), the access point with none of its own.
fn wlc_project(model: &str, ap_label: &str, ap_address: &str) -> AppState {
    app(
        vec![
            node(
                "n1",
                json!({ "label": "WLC-1", "deviceType": "wireless-controller", "vendor": "Cisco", "model": model, "sshCredentialId": "cred-1", "addresses": [{ "label": "mgmt", "address": "127.0.0.81", "isPrimary": true }] }),
            ),
            node(
                "n2",
                json!({ "label": ap_label, "deviceType": "access-point", "vendor": "Cisco", "model": "C9120AXI-B", "managedBy": "WLC-1", "addresses": [{ "label": "mgmt", "address": ap_address, "isPrimary": true }] }),
            ),
        ],
        true,
        false,
    )
}

fn found(r: &Report, device: &str, check: &str) -> bool {
    r.findings
        .iter()
        .any(|f| f.check == check && f.device == device)
}

/// An access point with no login of its own (nothing answers at its
/// address) is read through the Catalyst 9800 that manages it: the
/// controller's list, then its reads about that one access point.
#[tokio::test]
async fn an_access_point_with_no_login_is_diagnosed_through_its_9800() {
    use super::wlc::samples::*;
    let wlc = FakeDevice::start_on(FakeKind::Ios, "127.0.0.81", 0).await;
    for (c, t) in [
        ("show ap summary", SUMMARY_9800),
        ("show ap name LAB-AP-1 config general", GENERAL_9800),
        ("show ap name LAB-AP-1 auto-rf dot11 5ghz", RF_5_9800),
        ("show ap name LAB-AP-1 auto-rf dot11 24ghz", RF_24_9800),
        ("show ap dot11 5ghz summary", RADIO_5_9800),
        ("show ap dot11 24ghz summary", RADIO_24_9800),
    ] {
        wlc.answer(c, t);
    }
    let state = wlc_project("C9800-CL-K9", "LAB-AP-1", "127.0.0.82");
    let r = diagnose(
        &state,
        wlc.port,
        json!({ "scope": "devices", "targets": ["LAB-AP-1"], "depth": "full" }),
    )
    .await;
    let ap = result(&r, "LAB-AP-1");
    assert!(ap.reached, "{ap:?} {:?}", r.not_checked);
    assert_eq!(ap.via.as_deref(), Some("its wireless controller WLC-1"));
    for check in [
        "wireless.ap_recent_restart",
        "wireless.ap_recent_rejoin",
        "wireless.ap_channel_busy",
        "wireless.ap_interference",
        "wireless.ap_radio_disabled_24ghz",
    ] {
        assert!(found(&r, "LAB-AP-1", check), "{check}: {:?}", r.findings);
    }
    for quiet in [
        "wireless.ap_not_joined",
        "wireless.ap_radio_down",
        "wireless.ap_many_clients",
        "wireless.ap_channel_busy_24ghz",
    ] {
        assert!(!found(&r, "LAB-AP-1", quiet), "{quiet}: {:?}", r.findings);
    }
    let asked = wlc.asked();
    assert!(
        asked
            .iter()
            .any(|c| c == "show ap name LAB-AP-1 config general"),
        "{asked:?}"
    );
    // Every command typed on the controller was a read.
    assert!(
        asked
            .iter()
            .all(|c| corelens_catalog::allowlist::verdict(c).is_ok()),
        "{asked:?}"
    );
    assert!(
        credential_uses(&state).iter().any(|u| u
            .to_string()
            .contains("read through its wireless controller")),
        "{:?}",
        credential_uses(&state)
    );
}

/// The same through an AireOS controller, which asks for the login again
/// in its shell before it draws its prompt.
#[tokio::test]
async fn an_access_point_with_no_login_is_diagnosed_through_its_aireos_controller() {
    use super::wlc::samples::*;
    let wlc = FakeDevice::start_on(FakeKind::AireOs, "127.0.0.81", 0).await;
    for (c, t) in [
        ("show ap summary", SUMMARY_AIREOS),
        ("show ap config general LAB-AP-1", GENERAL_AIREOS),
        ("show ap auto-rf 802.11a LAB-AP-1", RF_A_AIREOS),
        ("show ap auto-rf 802.11b LAB-AP-1", RF_B_AIREOS),
        ("show advanced 802.11a summary", RADIO_A_AIREOS),
        ("show advanced 802.11b summary", RADIO_B_AIREOS),
    ] {
        wlc.answer(c, t);
    }
    let state = wlc_project("AIR-CT3504-K9", "LAB-AP-1", "127.0.0.82");
    let r = diagnose(
        &state,
        wlc.port,
        json!({ "scope": "devices", "targets": ["LAB-AP-1"], "depth": "full" }),
    )
    .await;
    let ap = result(&r, "LAB-AP-1");
    assert!(ap.reached, "{ap:?} {:?}", r.not_checked);
    assert_eq!(ap.via.as_deref(), Some("its wireless controller WLC-1"));
    for check in [
        "wireless.ap_radio_down",
        "wireless.ap_noise",
        "wireless.ap_many_clients",
        "wireless.ap_recent_rejoin",
    ] {
        assert!(found(&r, "LAB-AP-1", check), "{check}: {:?}", r.findings);
    }
    assert!(
        !found(&r, "LAB-AP-1", "wireless.ap_recent_restart"),
        "{:?}",
        r.findings
    );
    let asked = wlc.asked();
    assert!(
        asked
            .iter()
            .any(|c| c == "show ap auto-rf 802.11a LAB-AP-1"),
        "{asked:?}"
    );
    assert!(
        asked
            .iter()
            .all(|c| corelens_catalog::allowlist::verdict(c).is_ok()),
        "{asked:?}"
    );
}

/// An access point whose name on the controller has characters a command
/// line could act on is found in the list, but no command is typed with
/// that name: each read says why it was not asked.
#[tokio::test]
async fn an_access_point_name_with_odd_characters_is_never_typed() {
    use super::wlc::samples::*;
    let wlc = FakeDevice::start_on(FakeKind::Ios, "127.0.0.81", 0).await;
    wlc.answer(
        "show ap summary",
        &SUMMARY_9800.replacen("LAB-AP-1   ", "AP;reload|x", 1),
    );
    let state = wlc_project("C9800-CL-K9", "ODD-AP", "127.0.0.82");
    let r = diagnose(
        &state,
        wlc.port,
        json!({ "scope": "devices", "targets": ["ODD-AP"], "depth": "full" }),
    )
    .await;
    let asked = wlc.asked();
    assert!(
        asked.iter().all(|c| !c.contains("AP;reload")),
        "the name reached the controller: {asked:?}"
    );
    assert!(asked.iter().any(|c| c == "show ap summary"), "{asked:?}");
    let ap = result(&r, "ODD-AP");
    let said = format!("{ap:?} {:?}", r.not_checked);
    assert!(
        said.contains("has characters other than letters, digits"),
        "{said}"
    );
}

/// A Cisco wireless controller of the project with no login anywhere: the
/// access point behind it says which controller wants a login, not only
/// that the access point has none.
#[tokio::test]
async fn an_access_point_whose_controller_has_no_login_says_to_save_one_for_the_controller() {
    let state = app(
        vec![
            node(
                "n1",
                json!({ "label": "WLC-1", "deviceType": "wireless-controller", "vendor": "Cisco", "model": "C9800-CL-K9", "addresses": [{ "label": "mgmt", "address": "127.0.0.91", "isPrimary": true }] }),
            ),
            node(
                "n2",
                json!({ "label": "LAB-AP-1", "deviceType": "access-point", "vendor": "Cisco", "model": "C9120AXI-B", "managedBy": "WLC-1", "addresses": [{ "label": "mgmt", "address": "127.0.0.92", "isPrimary": true }] }),
            ),
        ],
        false,
        false,
    );
    let r = diagnose(
        &state,
        1,
        json!({ "scope": "devices", "targets": ["LAB-AP-1"] }),
    )
    .await;
    let ap = unchecked(&r, "LAB-AP-1").join(" ");
    for must in [
        "its wireless controller WLC-1 (no login is saved for it)",
        "Save a login for the wireless controller WLC-1",
    ] {
        assert!(ap.contains(must), "{must}: {ap}");
    }
    assert!(
        !ap.contains("checked on the controller itself"),
        "the access point is read through its controller, not sent there: {ap}"
    );
}

// ------------------------------------------------- a port of its own

/// Two switches behind one address, each on its own port, and nothing at
/// the usual one: each is logged in to on the port it keeps, and what each
/// answered is its own.
#[tokio::test]
async fn each_device_is_diagnosed_on_the_port_it_keeps() {
    let (one, two) = (FakeDevice::start().await, FakeDevice::start().await);
    let sw = |id: &str, label: &str, port: u16| {
        node(
            id,
            json!({ "label": label, "hostname": label, "deviceType": "switch", "vendor": "Cisco", "sshPort": port, "sshCredentialId": "cred-1", "addresses": [{ "label": "mgmt", "address": "127.0.0.1", "isPrimary": true }] }),
        )
    };
    let state = app(
        vec![sw("n1", "EDGE-A", one.port), sw("n2", "EDGE-B", two.port)],
        true,
        false,
    );
    // Port 1 answers nothing: what a device with no port of its own would
    // be dialled on.
    let r = diagnose(
        &state,
        1,
        json!({ "scope": "devices", "targets": ["EDGE-A", "EDGE-B"] }),
    )
    .await;
    for name in ["EDGE-A", "EDGE-B"] {
        assert!(result(&r, name).reached, "{name}: {:?}", r.not_checked);
    }
    assert!(!one.asked().is_empty() && !two.asked().is_empty());
    // Asked alone, only its own box is spoken to.
    let before = one.connections();
    diagnose(
        &state,
        1,
        json!({ "scope": "devices", "targets": ["EDGE-B"] }),
    )
    .await;
    assert_eq!(one.connections(), before);
}

/// A device read through another is read on that other's port.
#[tokio::test]
async fn an_access_point_is_read_through_its_controller_on_the_controllers_port() {
    use super::wlc::samples::*;
    let wlc = FakeDevice::start_on(FakeKind::Ios, "127.0.0.81", 0).await;
    for (c, t) in [
        ("show ap summary", SUMMARY_9800),
        ("show ap name LAB-AP-1 config general", GENERAL_9800),
    ] {
        wlc.answer(c, t);
    }
    let state = wlc_project("C9800-CL-K9", "LAB-AP-1", "127.0.0.82");
    {
        let conn = state.db.lock().unwrap();
        let mut package = db::load_project(&conn, "p1").unwrap().unwrap();
        package.document["pages"][0]["nodes"][0]["data"]["sshPort"] = json!(wlc.port);
        db::upsert_project(&conn, &package).unwrap();
    }
    let r = diagnose(
        &state,
        1,
        json!({ "scope": "devices", "targets": ["LAB-AP-1"] }),
    )
    .await;
    let ap = result(&r, "LAB-AP-1");
    assert!(ap.reached, "{ap:?} {:?}", r.not_checked);
    assert_eq!(ap.via.as_deref(), Some("its wireless controller WLC-1"));
}
