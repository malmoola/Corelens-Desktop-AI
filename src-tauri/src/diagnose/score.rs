//! Diagnose network scored against every scenario of the simulated
//! networks (`crates/corelens-sim/networks/`): for each fault, does the
//! report's top cause name it, on the device the scenario says, and how many
//! commands did it take. The score is printed and held to a floor so that it
//! only goes up; the mission's progress file keeps it.
//!
//! A scenario's cause is the simulator's name for the fault; `ACCEPTED`
//! maps it to the causes Diagnose can name for it. A fault Diagnose has no
//! cause for scores zero, which is the point of scoring it.

use std::collections::BTreeSet;
use std::path::PathBuf;

use serde_json::{json, Value};
use tokio::sync::watch;

use super::{new_run_id, run, Progress, RunArgs};
use crate::db;
use crate::mcp::changes::ChangeHub;
use crate::mcp::fake_device::PASSWORD;
use crate::mcp::{Activity, Host, Source};
use corelens_diagnose::model::Report;
use corelens_sim::network::slug;
use corelens_sim::{Network, Scenario, Simulator};

/// The Diagnose causes that count as naming each simulated fault.
const ACCEPTED: &[(&str, &[&str])] = &[
    ("vlan-missing-on-trunk", &["trunk_vlan_pruned"]),
    ("mtu-mismatch", &["mtu_mismatch"]),
    // The adjacency is stuck because of an MTU mismatch, which is the deeper cause.
    ("ospf-exstart", &["ospf_not_full", "mtu_mismatch"]),
    ("err-disabled", &["err_disabled"]),
    ("duplicate-ip", &["duplicate_ip", "duplicate_ip_logged", "ip_twice"]),
    ("native-vlan-mismatch", &["native_vlan_mismatch"]),
    ("port-channel-member-suspended", &["bundle_member_out"]),
    ("wrong-vrf-route-target", &["vrf_rt_mismatch"]),
    ("bgp-bad-password", &["bgp_down", "evpn_bgp_down"]),
    ("asymmetric-routing-firewall", &["fw_sessions", "fw_no_reply"]),
    ("acl-drop", &["path_denied", "acl_deny_above_permit"]),
    ("nat-miss", &["dnat_misses"]),
    ("radius-unreachable", &["aaa_down"]),
    ("ha-out-of-sync", &["fw_ha_unsynced"]),
    ("duplex-mismatch", &["duplex_mismatch"]),
    // The link flaps because its optic receives too little light.
    ("flapping-uplink", &["flapping", "optic_low"]),
    ("default-gateway-missing", &["no_default"]),
    ("default-route-missing", &["no_default"]),
    // NX-OS reports a failed fan as such; Junos raises it as a chassis alarm.
    ("fan-failure", &["fan_fault", "env_fault"]),
    ("power-supply-failed", &["env_fault"]),
    ("cable-errors", &["cable_fault"]),
    ("ipsec-tunnel-down", &["fw_vpn"]),
    ("sdwan-member-dead", &["sdwan_member_dead"]),
    ("conserve-mode", &["conserve_mode"]),
    // The tunnel is down: seen as a configured peer without an IKE SA, or as a tunnel without its selectors.
    ("vpn-peer-down", &["vpn_peer_down", "fw_vpn"]),
    ("interface-down", &["interface_down"]),
    ("session-table-full", &["session_table_full"]),
    ("ap-not-joined", &["ap_not_joined"]),
    ("wlan-disabled", &["wlan_down"]),
    ("ap-poe-denied", &["poe_fault"]),
];

fn networks_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../crates/corelens-sim/networks")
}

fn ntc() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../resources/templates/ntc")
}

fn network_named(name: &str) -> Network {
    network(name)
}

/// The network with every device taking the test vault's login.
fn network(name: &str) -> Network {
    let mut net = Network::load(networks_dir().join(name)).unwrap();
    for d in &mut net.devices {
        d.login = corelens_sim::network::Login { username: "reader".into(), password: PASSWORD.into(), enable: None };
    }
    net
}

fn role(name: &str) -> &'static str {
    let n = name.to_ascii_uppercase();
    if n.starts_with("CORE") || n.starts_with("SPINE") {
        "core"
    } else if n.starts_with("DIST") {
        "distribution"
    } else {
        "access"
    }
}

/// The project Diagnose reads: a node per device at its simulated address,
/// and the links its CDP neighbours give, drawn as an engineer would have
/// them after a crawl.
pub(crate) fn project_of(net: &Network) -> Value {
    let nodes: Vec<Value> = net
        .devices
        .iter()
        .enumerate()
        .map(|(i, d)| json!({ "id": format!("n{i}"), "type": "device", "position": { "x": i * 120, "y": 0 }, "data": { "label": d.spec.name, "hostname": d.spec.name, "deviceType": "switch", "vendor": "Cisco", "role": role(&d.spec.name), "site": "HQ", "sshCredentialId": "cred-1", "addresses": [{ "label": "mgmt", "address": d.spec.address, "isPrimary": true }] } }))
        .collect();
    let index = |name: &str| net.devices.iter().position(|d| d.spec.name.eq_ignore_ascii_case(name));
    let mut seen = BTreeSet::new();
    let mut edges = Vec::new();
    for (i, d) in net.devices.iter().enumerate() {
        let Some(cdp) = d.replies.get(&slug("show cdp neighbors detail")) else { continue };
        for n in corelens_discover::cdp::parse_cdp_detail(cdp) {
            let Some(j) = index(&n.short_name) else { continue };
            let (local, remote) = (n.local_interface.unwrap_or_default(), n.remote_interface.unwrap_or_default());
            let key = if i < j { (i, j, local.clone(), remote.clone()) } else { (j, i, remote.clone(), local.clone()) };
            if seen.insert(key) {
                edges.push(json!({ "id": format!("e{}", edges.len()), "source": format!("n{i}"), "target": format!("n{j}"), "data": { "sourcePortLabel": local, "targetPortLabel": remote } }));
            }
        }
    }
    json!({ "pages": [{ "id": "p", "name": "Network", "nodes": nodes, "edges": edges }] })
}

struct Scored {
    scenario: String,
    right_cause: bool,
    right_device: bool,
    top: String,
    commands: usize,
    /// The stages the run went through, by title.
    stages: Vec<String>,
}

async fn diagnose(net: &Network, scenario: &Scenario) -> (Report, usize) {
    diagnose_with(net, Some(scenario), &scenario.symptom).await
}

/// A run over the network as it is, or with a fault laid over it.
async fn diagnose_with(net: &Network, scenario: Option<&Scenario>, symptom: &str) -> (Report, usize) {
    let args = json!({ "scope": "project", "depth": std::env::var("DIAGNOSE_DEPTH").unwrap_or_else(|_| "auto".into()), "symptom": symptom });
    diagnose_args(net, scenario, args).await
}

async fn diagnose_args(net: &Network, scenario: Option<&Scenario>, args: Value) -> (Report, usize) {
    let sim = Simulator::start(net, scenario, 0).await.unwrap();
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    let package: db::ProjectPackage = serde_json::from_value(json!({
        "meta": { "id": "p1", "name": "Simulated", "customer": "", "site": "HQ", "created_at": 1, "updated_at": 1 },
        "document_version": 1,
        "document": project_of(net)
    }))
    .unwrap();
    db::upsert_project(&state.db.lock().unwrap(), &package).unwrap();
    let hub = ChangeHub::default();
    static NOOP: fn(&Activity) = |_| {};
    let emit_change = |_: &crate::mcp::changes::Change| {};
    let host = Host { state: &state, templates: Some(ntc()), ssh_port: sim.port(), emit: &NOOP, changes: Some(&hub), emit_change: &emit_change, source: Source::Operator, app: None };
    let progress = |_: &Progress| {};
    let args: RunArgs = serde_json::from_value(args).unwrap();
    let report = run(&host, "p1", &args, &new_run_id(), &progress, watch::channel(false).1).await.unwrap();
    let asked = sim.asked().len();
    (report, asked)
}

async fn score(network_name: &str) -> Vec<Scored> {
    let net = network(network_name);
    let mut out = Vec::new();
    for s in net.scenarios().unwrap() {
        let (report, commands) = diagnose(&net, &s).await;
        // `DIAGNOSE_DETAIL=<scenario>` prints every finding and cause of that one.
        if std::env::var("DIAGNOSE_DETAIL").is_ok_and(|d| d == s.name) {
            for f in &report.findings {
                eprintln!("    finding {} {} {:?}: {}", f.check, f.device, f.severity, f.says);
            }
            for c in &report.causes {
                eprintln!("    cause {} {:.2}", c.id, c.confidence);
            }
        }
        let accepted: &[&str] = ACCEPTED.iter().find(|(c, _)| *c == s.expect.cause).map(|(_, a)| *a).unwrap_or(&[]);
        let top = report.causes.first();
        // A cause's id is `<cause>|<check>|<device>|…`; the first part names it.
        let named_cause = |c: &corelens_diagnose::model::Cause| c.id.split('|').next().unwrap_or_default().to_string();
        let right_cause = top.is_some_and(|c| accepted.contains(&named_cause(c).as_str()));
        let named: Vec<&str> = top.map(|c| c.findings.iter().filter_map(|f| report.finding(f)).map(|f| f.device.as_str()).collect()).unwrap_or_default();
        let right_device = right_cause && s.expect.devices.iter().any(|d| named.iter().any(|n| n.eq_ignore_ascii_case(d)));
        // An automatic run says how it went: the quick stage first, and
        // "Deeper" only where it went on.
        assert!(report.timeline.first().is_some_and(|t| t.title.starts_with("Quick") || t.title.starts_with("Full")), "{}: {:#?}", s.name, report.timeline);
        // The complaint's playbook considered the real cause and says it was found.
        let considered = report.hypotheses.iter().any(|h| accepted.contains(&h.cause.as_str()) && h.status == corelens_diagnose::model::HypothesisStatus::Found);
        assert!(considered || !right_cause, "{}: the playbook {:?} does not show the cause it found: {:#?}", s.name, report.symptom_playbook, report.hypotheses);
        out.push(Scored { scenario: s.name.clone(), right_cause, right_device, top: top.map(|c| c.id.clone()).unwrap_or_else(|| "none".into()), commands, stages: report.timeline.iter().map(|t| t.title.split(" on ").next().unwrap_or_default().to_string()).collect() });
    }
    out
}

/// Scores one network and holds it to its floor: Diagnose as it was when
/// the score was first taken. Raise a floor when the engine improves; never
/// lower one.
async fn held_to(network: &str, floor: usize) {
    let scored = score(network).await;
    let right = scored.iter().filter(|s| s.right_cause && s.right_device).count();
    eprintln!("{network} score: {right} of {} right (cause and device), {} commands in all", scored.len(), scored.iter().map(|s| s.commands).sum::<usize>());
    for s in &scored {
        eprintln!("  {:<32} top {:<20} cause {:<5} device {:<5} commands {} stages {}", s.scenario, s.top, s.right_cause, s.right_device, s.commands, s.stages.join(" > "));
    }
    assert!(!scored.is_empty(), "{network} has no scenarios");
    assert!(right >= floor, "{network}: {right} right, below its floor of {floor}");
    // An automatic run settles every simulated fault with the quick checks
    // or with the commands its open hypotheses need, never by asking the
    // whole playbook.
    if std::env::var("DIAGNOSE_DEPTH").is_err() {
        for s in &scored {
            assert!(!s.stages.iter().any(|t| t == "Full checks"), "{network}/{}: went to the full run: {}", s.scenario, s.stages.join(" > "));
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnose_is_scored_against_every_campus_fault() {
    held_to("campus", 10).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnose_is_scored_against_every_fabric_fault() {
    held_to("fabric", 5).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnose_is_scored_against_every_fortigate_branch_fault() {
    held_to("branch-fortigate", 5).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnose_is_scored_against_every_asa_site_fault() {
    held_to("site-asa", 4).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnose_is_scored_against_every_palo_alto_edge_fault() {
    held_to("edge-paloalto", 4).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnose_is_scored_against_every_wireless_fault() {
    held_to("wireless-9800", 4).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnose_is_scored_against_every_junos_access_fault() {
    held_to("access-junos", 3).await;
}

/// A healthy network, checked with no complaint: what Diagnose raises there
/// is a false alarm, unless it is a risk the network really has.
async fn healthy_alarms(network: &str) -> Vec<String> {
    let net = network_named(network);
    let (report, _) = diagnose_with(&net, None, "").await;
    let mut out: Vec<String> = report.causes.iter().filter(|c| c.severity >= corelens_diagnose::playbook::Severity::Warning).map(|c| format!("cause {:?} {:.2} {}", c.severity, c.confidence, c.title)).collect();
    // A published vulnerability in the version a device runs is a risk it
    // really has, not a fault of the network: reported, and not an alarm here.
    out.extend(report.findings.iter().filter(|f| f.severity >= corelens_diagnose::playbook::Severity::Warning && f.check != "x.known_advisory").map(|f| format!("finding {:?} {} {}: {}", f.severity, f.check, f.device, f.says)));
    out
}

/// A budget holds on every device, the commands it leaves out are listed
/// as not asked, and fewer commands reach the network than without it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_budget_holds_on_every_device() {
    let net = network_named("campus");
    let (free, free_asked) = diagnose_args(&net, None, json!({ "scope": "project", "depth": "full" })).await;
    let (capped, capped_asked) = diagnose_args(&net, None, json!({ "scope": "project", "depth": "full", "budget": 5 })).await;
    assert!(free.devices.iter().any(|d| d.commands_run > 5), "the playbook asks more than five: {:?}", free.devices);
    for d in capped.devices.iter().filter(|d| d.reached) {
        assert!(d.commands_run <= 5, "{} answered {} commands with a budget of 5", d.name, d.commands_run);
    }
    assert!(capped.not_checked.iter().any(|n| n.why.contains("over this run's budget of 5")), "{:#?}", capped.not_checked);
    assert!(capped_asked < free_asked, "{capped_asked} commands sent with the budget, {free_asked} without");
    // An automatic run that has spent its budget stops there and says so.
    let (auto, _) = diagnose_args(&net, None, json!({ "scope": "project", "depth": "auto", "budget": 3 })).await;
    assert!(auto.timeline.iter().any(|t| t.title == "Stopped at the budget") || auto.causes.first().is_some_and(|c| c.confidence >= 0.8), "{:#?}", auto.timeline);
}

/// The simulated Palo Alto runs 11.1.4-h7, which two of PAN-OS's
/// management-interface advisories affect (both fixed in 11.1.4-h13): the
/// report names each, with its source, from the version the device reports.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_known_advisory_is_reported_from_the_device_s_own_version() {
    let net = network_named("edge-paloalto");
    let (report, _) = diagnose_with(&net, None, "").await;
    let known: Vec<&corelens_diagnose::model::Finding> = report.findings.iter().filter(|f| f.check == "x.known_advisory").collect();
    let ids: std::collections::BTreeSet<&str> = known.iter().filter_map(|f| f.fields.get("advisory").map(String::as_str)).collect();
    assert_eq!(ids, ["CVE-2025-0108", "CVE-2025-0111"].into_iter().collect(), "{known:#?}");
    assert!(known.iter().all(|f| f.device == "PA-EDGE-1" && f.fields.get("version").map(String::as_str) == Some("11.1.4-h7") && f.says.contains("https://security.paloaltonetworks.com/") && f.says.contains("Fixed in 11.1.4-h13")), "{known:#?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_healthy_network_raises_no_alarm() {
    let mut all = Vec::new();
    for n in ["campus", "fabric", "branch-fortigate", "site-asa", "edge-paloalto", "wireless-9800", "access-junos", "campus-quiet"] {
        for a in healthy_alarms(n).await {
            all.push(format!("{n}: {a}"));
        }
    }
    assert!(all.is_empty(), "false alarms on healthy networks:\n{}", all.join("\n"));
}

/// The complaint each simulated fault comes with matches a symptom
/// playbook, and that playbook considers the fault's real cause.
#[test]
fn every_simulated_complaint_finds_a_playbook_that_considers_its_cause() {
    let lib = corelens_diagnose::Library::embedded();
    let mut missed = Vec::new();
    for e in std::fs::read_dir(networks_dir()).unwrap().filter_map(|e| e.ok()).filter(|e| e.path().join("network.yaml").is_file()) {
        for s in Network::load(e.path()).unwrap().scenarios().unwrap() {
            let accepted: &[&str] = ACCEPTED.iter().find(|(c, _)| *c == s.expect.cause).map(|(_, a)| *a).unwrap_or(&[]);
            match corelens_diagnose::symptoms::best(&lib.symptoms, &s.symptom) {
                None => missed.push(format!("{}: no playbook for \"{}\"", s.name, s.symptom)),
                Some(b) if !b.hypotheses.iter().any(|h| accepted.contains(&h.cause.as_str())) => missed.push(format!("{}: {} does not consider {accepted:?}", s.name, b.id)),
                Some(_) => {}
            }
        }
    }
    assert!(missed.is_empty(), "{missed:#?}");
}

#[test]
fn every_simulated_fault_has_an_entry_in_the_answer_map() {
    let causes: BTreeSet<String> = std::fs::read_dir(networks_dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("network.yaml").is_file())
        .flat_map(|e| Network::load(e.path()).unwrap().scenarios().unwrap())
        .map(|s| s.expect.cause)
        .collect();
    for c in causes {
        assert!(ACCEPTED.iter().any(|(k, _)| *k == c), "no entry for `{c}`");
    }
}


/// The AI's show command, as the chat and MCP clients reach it, against a
/// simulated device: a read comes back parsed, and a command outside the
/// read-only allowlist never reaches the device at all.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_ai_s_show_command_reads_a_simulated_switch_and_never_configures_it() {
    use corelens_discover::hostkeys::HostKeyStore;
    use corelens_discover::ssh::{Credentials, Secret};
    let net = network("campus");
    let sim = Simulator::start(&net, None, 0).await.unwrap();
    let logins = vec![Credentials { username: "reader".into(), password: Secret::new(PASSWORD), enable_password: None }];
    let store = || std::sync::Arc::new(std::sync::Mutex::new(HostKeyStore::default()));
    let ran = crate::mcp::show::run("DIST-1", "127.31.1.11", sim.port(), &logins, "show standby brief", store(), Some(&ntc())).await.unwrap();
    assert!(ran.text.contains("Parsed with cisco_ios_show_standby_brief.textfsm (4 row(s))"), "{}", ran.text);
    assert!(crate::mcp::show::run("DIST-1", "127.31.1.11", sim.port(), &logins, "configure terminal", store(), None).await.is_err());
    let asked: Vec<String> = sim.asked().into_iter().map(|a| a.command).collect();
    assert!(asked.contains(&"show standby brief".to_string()), "{asked:?}");
    assert!(!asked.iter().any(|c| c.starts_with("conf")), "{asked:?}");
}

/// The form's preview lists, per platform, exactly what a depth sends:
/// for `auto` the quick commands and then the rest, each once.
#[test]
fn the_preview_is_what_a_depth_sends() {
    let auto = super::preview("auto", None).unwrap();
    let full = super::preview("full", None).unwrap();
    let ios = |v: &[super::PreviewPlatform]| v.iter().find(|p| p.platform == "cisco_ios").map(|p| (p.first.clone(), p.then.clone())).unwrap();
    let ((first, then), (all, none)) = (ios(&auto), ios(&full));
    assert!(!first.is_empty() && !then.is_empty() && none.is_empty());
    let mut both: Vec<String> = first.iter().chain(then.iter()).cloned().collect();
    let mut every = all.clone();
    both.sort();
    every.sort();
    assert_eq!(both, every, "auto's two stages together are the full run");
    assert!(first.iter().all(|c| !then.contains(c)), "nothing is listed twice");
    assert!(super::preview("everything", None).is_err());
}

/// A run can call on some specialists alone. On the campus fault of a VLAN
/// missing from a trunk, switching and gateways still name it with fewer
/// commands than the whole engine; routing alone does not name it; and the
/// report says which specialists were called on and what each found.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_diagnosis_can_call_on_some_specialists_alone() {
    let net = network_named("campus");
    let scenario = net.scenarios().unwrap().into_iter().find(|s| s.name == "vlan-missing-on-trunk").unwrap();
    let base = json!({ "scope": "project", "depth": "full", "symptom": scenario.symptom.clone() });
    let mut focused = base.clone();
    focused["specialists"] = json!(["switching", "gateways"]);
    let mut wrong = base.clone();
    wrong["specialists"] = json!(["routing"]);
    let (all, all_asked) = diagnose_args(&net, Some(&scenario), base).await;
    let (some, some_asked) = diagnose_args(&net, Some(&scenario), focused).await;
    let (none, _) = diagnose_args(&net, Some(&scenario), wrong).await;
    let top = |r: &Report| r.causes.first().map(|c| c.id.split('|').next().unwrap_or_default().to_string()).unwrap_or_default();
    assert_eq!(top(&all), "trunk_vlan_pruned");
    assert_eq!(top(&some), "trunk_vlan_pruned", "{:?}", some.causes.first());
    assert!(some_asked < all_asked, "{some_asked} commands focused, {all_asked} without");
    assert_ne!(top(&none), "trunk_vlan_pruned", "routing alone cannot see a trunk");
    let called: Vec<&str> = some.specialists.iter().filter(|s| s.called).map(|s| s.id.as_str()).collect();
    assert_eq!(called, ["gateways", "switching"]);
    let switching = some.specialists.iter().find(|s| s.id == "switching").unwrap();
    assert!(switching.findings > 0 && switching.causes.iter().any(|c| c.contains("VLAN")), "{switching:?}");
    // Routing was not called on; what it read came from commands the
    // called specialists asked anyway.
    assert!(some.specialists.iter().filter(|s| s.id == "routing").all(|s| !s.called), "{:?}", some.specialists);
    let lines = |p: Vec<super::PreviewPlatform>| p.into_iter().find(|p| p.platform == "cisco_ios").map(|p| p.first.len() + p.then.len()).unwrap();
    assert!(lines(super::preview("full", Some(vec!["routing".into()])).unwrap()) < lines(super::preview("full", None).unwrap()));
    assert!(super::preview("full", Some(vec!["astrology".into()])).is_err());
}
