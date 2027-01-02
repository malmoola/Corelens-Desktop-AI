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
use corelens_diagnose::model::{HypothesisStatus, Report};
use corelens_diagnose::playbook::Depth;
use corelens_sim::console::Asked;
use corelens_sim::network::{slug, Override};
use corelens_sim::{Network, Scenario, Simulator};

/// The Diagnose causes that count as naming each simulated fault.
const ACCEPTED: &[(&str, &[&str])] = &[
    ("vlan-missing-on-trunk", &["trunk_vlan_pruned"]),
    ("mtu-mismatch", &["mtu_mismatch"]),
    // The adjacency is stuck because of an MTU mismatch, which is the deeper cause.
    ("ospf-exstart", &["ospf_not_full", "mtu_mismatch"]),
    ("err-disabled", &["err_disabled"]),
    (
        "duplicate-ip",
        &["duplicate_ip", "duplicate_ip_logged", "ip_twice"],
    ),
    ("native-vlan-mismatch", &["native_vlan_mismatch"]),
    ("port-channel-member-suspended", &["bundle_member_out"]),
    ("wrong-vrf-route-target", &["vrf_rt_mismatch"]),
    ("bgp-bad-password", &["bgp_down", "evpn_bgp_down"]),
    (
        "asymmetric-routing-firewall",
        &["fw_sessions", "fw_no_reply"],
    ),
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
    ("bridging-loop", &["bridging_loop"]),
];

/// The commands every network's scenarios took in all before automatic runs
/// asked one check at a time: no network may take more, and together they
/// take fewer.
const CEILING: &[(&str, usize)] = &[
    ("campus", 1260),
    ("fabric", 445),
    ("branch-fortigate", 300),
    ("site-asa", 196),
    ("edge-paloalto", 130),
    ("wireless-9800", 288),
    ("access-junos", 186),
];
/// Faults added since, each with the commands its own run took then: a run
/// that finds it may take no more.
const ADDED: &[(&str, &str, usize)] = &[("campus", "bridging-loop", 133)];
/// The sum of the ceilings, the faults added since left out.
const BASELINE_TOTAL: usize = 2805;
/// The networks with a fault the quick checks do not settle: there the
/// checks chosen one at a time must take fewer commands than before, so the
/// sum over every scenario is below the baseline.
const SAVES: &[&str] = &[
    "fabric",
    "branch-fortigate",
    "site-asa",
    "edge-paloalto",
    "wireless-9800",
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
pub(crate) fn network(name: &str) -> Network {
    let mut net = Network::load(networks_dir().join(name)).unwrap();
    for d in &mut net.devices {
        d.login = corelens_sim::network::Login {
            username: "reader".into(),
            password: PASSWORD.into(),
            enable: None,
            enable_asks_user: false,
        };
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
    let index = |name: &str| {
        net.devices
            .iter()
            .position(|d| d.spec.name.eq_ignore_ascii_case(name))
    };
    let mut seen = BTreeSet::new();
    let mut edges = Vec::new();
    for (i, d) in net.devices.iter().enumerate() {
        let Some(cdp) = d.replies.get(&slug("show cdp neighbors detail")) else {
            continue;
        };
        for n in corelens_discover::cdp::parse_cdp_detail(cdp) {
            let Some(j) = index(&n.short_name) else {
                continue;
            };
            let (local, remote) = (
                n.local_interface.unwrap_or_default(),
                n.remote_interface.unwrap_or_default(),
            );
            let key = if i < j {
                (i, j, local.clone(), remote.clone())
            } else {
                (j, i, remote.clone(), local.clone())
            };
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
    /// What was sent after the quick checks, `DEVICE: command`.
    after_quick: Vec<String>,
    /// The findings compared across devices, each of which cites every
    /// device it names.
    across: usize,
}

/// Whether `name` stands in `text` as a word of its own: `SW1` in
/// "SW1 Gi1/0/2", not in "SW10".
fn names(text: &str, name: &str) -> bool {
    let (text, name) = (text.to_ascii_lowercase(), name.to_ascii_lowercase());
    let part = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '_';
    text.match_indices(&name).any(|(i, _)| {
        !text[..i].chars().next_back().is_some_and(part)
            && !text[i + name.len()..].chars().next().is_some_and(part)
    })
}

/// The reached devices a finding names: the one it is on, and any its
/// wording, its fields or its evidence name. A port's description is the
/// device's own text, not a claim about another device.
fn named_devices(report: &Report, f: &corelens_diagnose::model::Finding) -> BTreeSet<String> {
    let texts: Vec<&str> = [f.says.as_str()]
        .into_iter()
        .chain(
            f.fields
                .iter()
                .filter(|(k, _)| k.as_str() != "description")
                .map(|(_, v)| v.as_str()),
        )
        .chain(f.evidence.iter().map(String::as_str))
        .collect();
    report
        .devices
        .iter()
        .filter(|d| d.reached)
        .filter(|d| {
            d.name.eq_ignore_ascii_case(&f.device) || texts.iter().any(|t| names(t, &d.name))
        })
        .map(|d| d.name.clone())
        .collect()
}

/// Each finding of an analysis (compared across devices, or across a
/// device's answers) that does not cite every device it names with a
/// command answered during the run; and how many such findings there were.
fn uncited(report: &Report) -> (usize, Vec<String>) {
    let lib = corelens_diagnose::Library::embedded();
    let mut checked = 0;
    let mut missing = Vec::new();
    for f in report
        .findings
        .iter()
        .filter(|f| lib.analyses.get(&f.check).is_some())
    {
        checked += 1;
        for c in &f.cites {
            if c.command.is_empty() || c.at_ms < report.started_ms || c.at_ms > report.finished_ms {
                missing.push(format!(
                    "{}: cites {c:?} outside the run ({}..{})",
                    f.id, report.started_ms, report.finished_ms
                ));
            }
        }
        for d in named_devices(report, f) {
            if !f.cites.iter().any(|c| c.device.eq_ignore_ascii_case(&d)) {
                missing.push(format!("{}: names {d} but cites {:?}", f.id, f.cites));
            }
        }
    }
    (checked, missing)
}

async fn diagnose(net: &Network, scenario: &Scenario) -> (Report, Vec<Asked>) {
    diagnose_with(net, Some(scenario), &scenario.symptom).await
}

/// A run over the network as it is, or with a fault laid over it.
async fn diagnose_with(
    net: &Network,
    scenario: Option<&Scenario>,
    symptom: &str,
) -> (Report, Vec<Asked>) {
    let args = json!({ "scope": "project", "depth": std::env::var("DIAGNOSE_DEPTH").unwrap_or_else(|_| "auto".into()), "symptom": symptom });
    diagnose_args(net, scenario, args).await
}

/// What every SSH login sends to turn paging off, before any command of the
/// run's: a platform that has no such command records it as asked.
const LOGIN: &[&str] = &["terminal length 0", "no page"];

/// What a run sent after the quick checks: every command neither a
/// spelling that identifies a device nor one of its playbook's quick ones.
fn after_quick(report: &Report, asked: &[Asked]) -> Vec<(String, String)> {
    let lib = corelens_diagnose::Library::embedded();
    asked
        .iter()
        .filter(|a| !LOGIN.contains(&a.command.as_str()))
        .filter(|a| {
            let platform = report
                .devices
                .iter()
                .find(|d| d.name.eq_ignore_ascii_case(&a.device))
                .map(|d| d.platform.as_str())
                .unwrap_or("");
            let quick = lib
                .playbook(platform)
                .map(|pb| {
                    super::session::plan(pb, Depth::Quick, None)
                        .into_iter()
                        .any(|(_, l)| l == a.command)
                })
                .unwrap_or(false);
            !quick && !corelens_discover::dialect::VERSION_COMMANDS.contains(&a.command.as_str())
        })
        .map(|a| (a.device.clone(), a.command.clone()))
        .collect()
}

/// Every (device, command) of the run's own sent more than once.
fn sent_twice(asked: &[Asked]) -> Vec<String> {
    let mut seen = BTreeSet::new();
    asked
        .iter()
        .filter(|a| !LOGIN.contains(&a.command.as_str()))
        .filter(|a| !seen.insert((a.device.clone(), a.command.clone())))
        .map(|a| format!("{}: {}", a.device, a.command))
        .collect()
}

async fn diagnose_args(
    net: &Network,
    scenario: Option<&Scenario>,
    args: Value,
) -> (Report, Vec<Asked>) {
    diagnose_stopped_at(net, scenario, args, None).await
}

/// A run the engineer stops as its check numbered `stop_at` starts.
async fn diagnose_stopped_at(
    net: &Network,
    scenario: Option<&Scenario>,
    args: Value,
    stop_at: Option<usize>,
) -> (Report, Vec<Asked>) {
    let sim = Simulator::start(net, scenario, 0).await.unwrap();
    crate::mcp::fake_keys::approve_all(&sim);
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    let package: db::ProjectPackage = serde_json::from_value(json!({
        "meta": { "id": "p1", "name": "Simulated", "customer": "", "site": "HQ", "created_at": 1, "updated_at": 1 },
        "document_version": 1,
        "document": project_of(net)
    }))
    .unwrap();
    db::upsert_project(&state.db.lock().unwrap(), &package).unwrap();
    let report = run_on(&state, sim.port(), args, stop_at).await;
    (report, sim.asked())
}

/// A run over a project already in `state`, its devices answering on
/// `port`, stopped by the engineer as its check numbered `stop_at` starts.
pub(crate) async fn run_on(
    state: &crate::AppState,
    port: u16,
    args: Value,
    stop_at: Option<usize>,
) -> Report {
    let hub = ChangeHub::default();
    static NOOP: fn(&Activity) = |_| {};
    let emit_change = |_: &crate::mcp::changes::Change| {};
    let host = Host {
        state,
        templates: Some(ntc()),
        ssh_port: port,
        emit: &NOOP,
        changes: Some(&hub),
        emit_change: &emit_change,
        source: Source::Operator,
        app: None,
    };
    let (stop, cancel) = watch::channel(false);
    let check = stop_at.map(|n| format!("Check {n}:"));
    let progress = move |p: &Progress| {
        if p.kind == "deeper"
            && check
                .as_deref()
                .is_some_and(|c| p.summary.first().is_some_and(|s| s.starts_with(c)))
        {
            let _ = stop.send(true);
        }
    };
    let args: RunArgs = serde_json::from_value(args).unwrap();
    run(&host, "p1", &args, &new_run_id(), &progress, cancel)
        .await
        .unwrap()
}

async fn score(network_name: &str) -> Vec<Scored> {
    let net = network(network_name);
    let mut out = Vec::new();
    for s in net.scenarios().unwrap() {
        let (report, asked) = diagnose(&net, &s).await;
        // An automatic run asks no device the same command twice: it does
        // not identify a device again, nor ask what it has answered.
        if std::env::var("DIAGNOSE_DEPTH").is_err() {
            let twice = sent_twice(&asked);
            assert!(
                twice.is_empty(),
                "{}: sent more than once: {twice:?}",
                s.name
            );
        }
        // `DIAGNOSE_DETAIL=<scenario>` prints every finding and cause of that one.
        if std::env::var("DIAGNOSE_DETAIL").is_ok_and(|d| d == s.name) {
            for f in &report.findings {
                eprintln!(
                    "    finding {} {} {:?}: {}",
                    f.check, f.device, f.severity, f.says
                );
            }
            for c in &report.causes {
                eprintln!("    cause {} {:.2}", c.id, c.confidence);
            }
        }
        // Every finding read across devices cites each device it names.
        let (across, missing) = uncited(&report);
        assert!(
            missing.is_empty(),
            "{}: findings without their cites:\n{}",
            s.name,
            missing.join("\n")
        );
        let accepted: &[&str] = ACCEPTED
            .iter()
            .find(|(c, _)| *c == s.expect.cause)
            .map(|(_, a)| *a)
            .unwrap_or(&[]);
        let top = report.causes.first();
        // A cause's id is `<cause>|<check>|<device>|…`; the first part names it.
        let named_cause = |c: &corelens_diagnose::model::Cause| {
            c.id.split('|').next().unwrap_or_default().to_string()
        };
        let right_cause = top.is_some_and(|c| accepted.contains(&named_cause(c).as_str()));
        let named: Vec<&str> = top
            .map(|c| {
                c.findings
                    .iter()
                    .filter_map(|f| report.finding(f))
                    .map(|f| f.device.as_str())
                    .collect()
            })
            .unwrap_or_default();
        let right_device = right_cause
            && s.expect
                .devices
                .iter()
                .any(|d| named.iter().any(|n| n.eq_ignore_ascii_case(d)));
        // An automatic run says how it went: the quick stage first, and
        // "Deeper" only where it went on.
        assert!(
            report
                .timeline
                .first()
                .is_some_and(|t| t.title.starts_with("Quick") || t.title.starts_with("Full")),
            "{}: {:#?}",
            s.name,
            report.timeline
        );
        // The complaint's playbook considered the real cause and says it was found.
        let considered = report.hypotheses.iter().any(|h| {
            accepted.contains(&h.cause.as_str())
                && h.status == corelens_diagnose::model::HypothesisStatus::Found
        });
        assert!(
            considered || !right_cause,
            "{}: the playbook {:?} does not show the cause it found: {:#?}",
            s.name,
            report.symptom_playbook,
            report.hypotheses
        );
        out.push(Scored {
            scenario: s.name.clone(),
            right_cause,
            right_device,
            top: top.map(|c| c.id.clone()).unwrap_or_else(|| "none".into()),
            commands: asked.len(),
            stages: report
                .timeline
                .iter()
                .map(|t| t.title.split(" on ").next().unwrap_or_default().to_string())
                .collect(),
            after_quick: after_quick(&report, &asked)
                .into_iter()
                .map(|(d, c)| format!("{d}: {c}"))
                .collect(),
            across,
        });
    }
    out
}

/// Scores one network and holds it to its floor: Diagnose as it was when
/// the score was first taken. Raise a floor when the engine improves; never
/// lower one.
async fn held_to(network: &str, floor: usize) -> Vec<Scored> {
    let scored = score(network).await;
    let right = scored
        .iter()
        .filter(|s| s.right_cause && s.right_device)
        .count();
    let total = scored.iter().map(|s| s.commands).sum::<usize>();
    let added: usize = ADDED
        .iter()
        .filter(|(n, ..)| *n == network)
        .map(|(.., c)| c)
        .sum();
    let ceiling = CEILING
        .iter()
        .find(|(n, _)| *n == network)
        .map(|(_, c)| c + added);
    eprintln!(
        "{network} score: {right} of {} right (cause and device), {total} commands in all{}; {} findings compared across devices, each citing every device it names",
        scored.len(),
        ceiling.map(|c| format!(" ({} fewer than the {c} before)", c as i64 - total as i64)).unwrap_or_default(),
        scored.iter().map(|s| s.across).sum::<usize>()
    );
    for s in &scored {
        eprintln!(
            "  {:<32} top {:<20} cause {:<5} device {:<5} commands {} stages {}",
            s.scenario,
            s.top,
            s.right_cause,
            s.right_device,
            s.commands,
            s.stages.join(" > ")
        );
        if !s.after_quick.is_empty() {
            eprintln!(
                "  {:<32} after the quick checks: {}",
                "",
                s.after_quick.join("; ")
            );
        }
    }
    assert!(!scored.is_empty(), "{network} has no scenarios");
    assert!(
        right >= floor,
        "{network}: {right} right, below its floor of {floor}"
    );
    // An automatic run settles every simulated fault with the quick checks
    // or with the commands its open hypotheses need, never by asking the
    // whole playbook.
    if std::env::var("DIAGNOSE_DEPTH").is_err() {
        for s in &scored {
            assert!(
                !s.stages.iter().any(|t| t == "Full checks"),
                "{network}/{}: went to the full run: {}",
                s.scenario,
                s.stages.join(" > ")
            );
        }
        // Never more commands than before the checks were chosen one at a
        // time, and fewer where they are.
        let ceiling = ceiling.unwrap_or_else(|| panic!("{network} has no ceiling"));
        assert!(
            total <= ceiling,
            "{network}: {total} commands, above its ceiling of {ceiling}"
        );
        if SAVES.contains(&network) {
            assert!(
                total < ceiling,
                "{network}: {total} commands, no fewer than the {ceiling} before"
            );
        }
    }
    scored
}

/// The ceilings are the baseline, network by network.
#[test]
fn the_ceilings_add_up_to_the_baseline() {
    assert_eq!(
        CEILING.iter().map(|(_, c)| c).sum::<usize>(),
        BASELINE_TOTAL
    );
    assert!(SAVES.iter().all(|n| CEILING.iter().any(|(c, _)| c == n)));
    // Each fault added is one its network has.
    for (n, fault, _) in ADDED {
        assert!(
            network(n)
                .scenarios()
                .unwrap()
                .iter()
                .any(|s| s.name == *fault),
            "{n} has no {fault}"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn diagnose_is_scored_against_every_campus_fault() {
    let scored = held_to("campus", 11).await;
    // The faults found by comparing two switches are each cited on both.
    for name in [
        "vlan-missing-on-trunk",
        "mtu-mismatch",
        "native-vlan-mismatch",
        "duplex-mismatch",
        "bridging-loop",
    ] {
        assert!(
            scored.iter().any(|s| s.scenario == name && s.across > 0),
            "{name}: no finding compared across devices"
        );
    }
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
    healthy_alarms_with(network, "").await
}

/// The same, with a complaint the network gives no reason for.
async fn healthy_alarms_with(network: &str, symptom: &str) -> Vec<String> {
    let net = network_named(network);
    let (report, _) = diagnose_with(&net, None, symptom).await;
    let mut out: Vec<String> = report
        .causes
        .iter()
        .filter(|c| c.severity >= corelens_diagnose::playbook::Severity::Warning)
        .map(|c| format!("cause {:?} {:.2} {}", c.severity, c.confidence, c.title))
        .collect();
    // A published vulnerability in the version a device runs is a risk it
    // really has, not a fault of the network: reported, and not an alarm here.
    out.extend(
        report
            .findings
            .iter()
            .filter(|f| {
                f.severity >= corelens_diagnose::playbook::Severity::Warning
                    && f.check != "x.known_advisory"
            })
            .map(|f| {
                format!(
                    "finding {:?} {} {}: {}",
                    f.severity, f.check, f.device, f.says
                )
            }),
    );
    out
}

/// A budget holds on every device, the commands it leaves out are listed
/// as not asked, and fewer commands reach the network than without it.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_command_budget_holds_on_every_device() {
    let net = network_named("campus");
    let (free, free_asked) =
        diagnose_args(&net, None, json!({ "scope": "project", "depth": "full" })).await;
    let (capped, capped_asked) = diagnose_args(
        &net,
        None,
        json!({ "scope": "project", "depth": "full", "budget": 5 }),
    )
    .await;
    let (free_asked, capped_asked) = (free_asked.len(), capped_asked.len());
    assert!(
        free.devices.iter().any(|d| d.commands_run > 5),
        "the playbook asks more than five: {:?}",
        free.devices
    );
    for d in capped.devices.iter().filter(|d| d.reached) {
        assert!(
            d.commands_run <= 5,
            "{} answered {} commands with a budget of 5",
            d.name,
            d.commands_run
        );
    }
    assert!(
        capped
            .not_checked
            .iter()
            .any(|n| n.why.contains("over this run's budget of 5")),
        "{:#?}",
        capped.not_checked
    );
    assert!(
        capped_asked < free_asked,
        "{capped_asked} commands sent with the budget, {free_asked} without"
    );
    // An automatic run that has spent its budget stops there and says so.
    let (auto, _) = diagnose_args(
        &net,
        None,
        json!({ "scope": "project", "depth": "auto", "budget": 3 }),
    )
    .await;
    assert!(
        auto.timeline
            .iter()
            .any(|t| t.title == "Stopped at the budget")
            || auto.causes.first().is_some_and(|c| c.confidence >= 0.8),
        "{:#?}",
        auto.timeline
    );
}

/// The simulated Palo Alto runs 11.1.4-h7, which two of PAN-OS's
/// management-interface vulnerabilities affect (both fixed for 11.1 in
/// 11.1.6-h1, by their CVE records): the report names each, with the
/// vendor's advisory as its link, from the version the device reports.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_known_advisory_is_reported_from_the_device_s_own_version() {
    let net = network_named("edge-paloalto");
    let (report, _) = diagnose_with(&net, None, "").await;
    let known: Vec<&corelens_diagnose::model::Finding> = report
        .findings
        .iter()
        .filter(|f| f.check == "x.known_advisory")
        .collect();
    let ids: std::collections::BTreeSet<&str> = known
        .iter()
        .filter_map(|f| f.fields.get("advisory").map(String::as_str))
        .collect();
    assert_eq!(
        ids,
        ["CVE-2025-0108", "CVE-2025-0111"].into_iter().collect(),
        "{known:#?}"
    );
    assert!(
        known.iter().all(|f| f.device == "PA-EDGE-1"
            && f.fields.get("version").map(String::as_str) == Some("11.1.4-h7")
            && f.says.contains("https://security.paloaltonetworks.com/")
            && f.says.contains("Fixed in 11.1.6-h1")),
        "{known:#?}"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_healthy_network_raises_no_alarm() {
    let mut all = Vec::new();
    for n in [
        "campus",
        "fabric",
        "branch-fortigate",
        "site-asa",
        "edge-paloalto",
        "wireless-9800",
        "access-junos",
        "campus-quiet",
    ] {
        for a in healthy_alarms(n).await {
            all.push(format!("{n}: {a}"));
        }
    }
    assert!(
        all.is_empty(),
        "false alarms on healthy networks:\n{}",
        all.join("\n")
    );
}

/// The complaint each simulated fault comes with matches a symptom
/// playbook, and that playbook considers the fault's real cause.
#[test]
fn every_simulated_complaint_finds_a_playbook_that_considers_its_cause() {
    let lib = corelens_diagnose::Library::embedded();
    let mut missed = Vec::new();
    for e in std::fs::read_dir(networks_dir())
        .unwrap()
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join("network.yaml").is_file())
    {
        for s in Network::load(e.path()).unwrap().scenarios().unwrap() {
            let accepted: &[&str] = ACCEPTED
                .iter()
                .find(|(c, _)| *c == s.expect.cause)
                .map(|(_, a)| *a)
                .unwrap_or(&[]);
            match lib.symptom_for(&s.symptom) {
                None => missed.push(format!("{}: no playbook for \"{}\"", s.name, s.symptom)),
                Some(b)
                    if !b
                        .hypotheses
                        .iter()
                        .any(|h| accepted.contains(&h.cause.as_str())) =>
                {
                    missed.push(format!(
                        "{}: {} does not consider {accepted:?}",
                        s.name, b.id
                    ))
                }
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
    crate::mcp::fake_keys::approve_all(&sim);
    let logins = vec![Credentials {
        username: "reader".into(),
        password: Secret::new(PASSWORD),
        enable_password: None,
    }];
    let store = || std::sync::Arc::new(std::sync::Mutex::new(HostKeyStore::default()));
    let ran = crate::mcp::show::run(
        "DIST-1",
        "127.31.1.11",
        sim.port(),
        &logins,
        "show standby brief",
        store(),
        Some(&ntc()),
        &crate::mcp::redact::Secrets::default(),
    )
    .await
    .unwrap();
    assert!(
        ran.text
            .contains("Parsed with cisco_ios_show_standby_brief.textfsm (4 rows)"),
        "{}",
        ran.text
    );
    assert!(crate::mcp::show::run(
        "DIST-1",
        "127.31.1.11",
        sim.port(),
        &logins,
        "configure terminal",
        store(),
        None,
        &crate::mcp::redact::Secrets::default(),
    )
    .await
    .is_err());
    let asked: Vec<String> = sim.asked().into_iter().map(|a| a.command).collect();
    assert!(
        asked.contains(&"show standby brief".to_string()),
        "{asked:?}"
    );
    assert!(!asked.iter().any(|c| c.starts_with("conf")), "{asked:?}");
}

/// The form's preview lists, per platform, exactly what a depth sends:
/// for `auto` the quick commands and then the rest, each once.
#[test]
fn the_preview_is_what_a_depth_sends() {
    let auto = super::preview("auto", None).unwrap();
    let full = super::preview("full", None).unwrap();
    let ios = |v: &[super::PreviewPlatform]| {
        v.iter()
            .find(|p| p.platform == "cisco_ios")
            .map(|p| (p.first.clone(), p.then.clone()))
            .unwrap()
    };
    let ((first, then), (all, none)) = (ios(&auto), ios(&full));
    assert!(!first.is_empty() && !then.is_empty() && none.is_empty());
    let mut both: Vec<String> = first.iter().chain(then.iter()).cloned().collect();
    let mut every = all.clone();
    both.sort();
    every.sort();
    assert_eq!(both, every, "auto's two stages together are the full run");
    assert!(
        first.iter().all(|c| !then.contains(c)),
        "nothing is listed twice"
    );
    assert!(super::preview("everything", None).is_err());
}

/// A run can call on some specialists alone. On the campus fault of a VLAN
/// missing from a trunk, switching and gateways still name it with fewer
/// commands than the whole engine; routing alone does not name it; and the
/// report says which specialists were called on and what each found.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_diagnosis_can_call_on_some_specialists_alone() {
    let net = network_named("campus");
    let scenario = net
        .scenarios()
        .unwrap()
        .into_iter()
        .find(|s| s.name == "vlan-missing-on-trunk")
        .unwrap();
    let base = json!({ "scope": "project", "depth": "full", "symptom": scenario.symptom.clone() });
    let mut focused = base.clone();
    focused["specialists"] = json!(["switching", "gateways"]);
    let mut wrong = base.clone();
    wrong["specialists"] = json!(["routing"]);
    let (all, all_asked) = diagnose_args(&net, Some(&scenario), base).await;
    let (some, some_asked) = diagnose_args(&net, Some(&scenario), focused).await;
    let (all_asked, some_asked) = (all_asked.len(), some_asked.len());
    let (none, _) = diagnose_args(&net, Some(&scenario), wrong).await;
    let top = |r: &Report| {
        r.causes
            .first()
            .map(|c| c.id.split('|').next().unwrap_or_default().to_string())
            .unwrap_or_default()
    };
    assert_eq!(top(&all), "trunk_vlan_pruned");
    assert_eq!(top(&some), "trunk_vlan_pruned", "{:?}", some.causes.first());
    assert!(
        some_asked < all_asked,
        "{some_asked} commands focused, {all_asked} without"
    );
    assert_ne!(
        top(&none),
        "trunk_vlan_pruned",
        "routing alone cannot see a trunk"
    );
    let called: Vec<&str> = some
        .specialists
        .iter()
        .filter(|s| s.called)
        .map(|s| s.id.as_str())
        .collect();
    assert_eq!(called, ["gateways", "switching"]);
    let switching = some
        .specialists
        .iter()
        .find(|s| s.id == "switching")
        .unwrap();
    assert!(
        switching.findings > 0 && switching.causes.iter().any(|c| c.contains("VLAN")),
        "{switching:?}"
    );
    // Routing was not called on; what it read came from commands the
    // called specialists asked anyway.
    assert!(
        some.specialists
            .iter()
            .filter(|s| s.id == "routing")
            .all(|s| !s.called),
        "{:?}",
        some.specialists
    );
    let lines = |p: Vec<super::PreviewPlatform>| {
        p.into_iter()
            .find(|p| p.platform == "cisco_ios")
            .map(|p| p.first.len() + p.then.len())
            .unwrap()
    };
    assert!(
        lines(super::preview("full", Some(vec!["routing".into()])).unwrap())
            < lines(super::preview("full", None).unwrap())
    );
    assert!(super::preview("full", Some(vec!["astrology".into()])).is_err());
}

fn scenario(net: &Network, name: &str) -> Scenario {
    net.scenarios()
        .unwrap()
        .into_iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no scenario {name}"))
}

/// On the wireless site the controller's commands go to the controller
/// alone, PoE to the switches alone, and no run reads LLDP when CDP has
/// already named every neighbour. RADIUS down takes one command after the
/// quick checks: the controller's AAA servers.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn wireless_checks_go_only_to_the_devices_that_have_them() {
    let net = network("wireless-9800");
    for s in net.scenarios().unwrap() {
        let (report, asked) = diagnose(&net, &s).await;
        let after = after_quick(&report, &asked);
        for (device, command) in &after {
            if command == "show ap summary" || command == "show wlan summary" {
                assert_eq!(device, "WLC-1", "{}: {command} went to {device}", s.name);
            }
        }
        assert!(
            !asked
                .iter()
                .any(|a| a.device == "WLC-1" && a.command == "show power inline"),
            "{}: PoE asked of the controller",
            s.name
        );
        assert!(
            !asked
                .iter()
                .any(|a| a.command == "show lldp neighbors detail"),
            "{}: LLDP asked: {after:?}",
            s.name
        );
        if s.name == "radius-unreachable" {
            assert_eq!(
                after,
                [("WLC-1".to_string(), "show aaa servers".to_string())],
                "{:#?}",
                report.timeline
            );
        }
    }
}

/// A deny above a permit on the firewall takes one command after the quick
/// checks, the firewall's access lists, and no device's whole configuration
/// is read (the firewall's tunnel groups are a quick command of their own).
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_acl_drop_takes_one_command_after_the_quick_checks() {
    let net = network("site-asa");
    let (report, asked) = diagnose(&net, &scenario(&net, "acl-drop")).await;
    assert_eq!(
        after_quick(&report, &asked),
        [("FW-1".to_string(), "show access-list".to_string())],
        "{:#?}",
        report.timeline
    );
    assert!(
        !asked
            .iter()
            .any(|a| a.command == "show running-config" || a.command == "show startup-config"),
        "{:?}",
        asked.iter().map(|a| &a.command).collect::<Vec<_>>()
    );
}

/// A run settled by its checks says so: no check to do by hand, even where
/// its symptom playbook has some, and no "no further check"; and its
/// summary calls it what it was, the quick checks and the ones after, not
/// a full run.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_settled_investigation_says_it_settled() {
    let lib = corelens_diagnose::Library::embedded();
    for (network_name, name) in [
        ("site-asa", "acl-drop"),
        ("branch-fortigate", "conserve-mode"),
    ] {
        let net = network(network_name);
        let (report, _) = diagnose(&net, &scenario(&net, name)).await;
        assert!(
            report.timeline.iter().any(|t| t.title == "Settled"),
            "{name}: {:#?}",
            report.timeline
        );
        let inv = report.investigation.as_ref().expect("an investigation");
        assert!(
            inv.settled && inv.next.is_none() && inv.by_hand.is_empty(),
            "{name}: {inv:#?}"
        );
        let md = corelens_diagnose::report::markdown("Simulated", &report);
        assert!(
            !md.contains("no further check") && md.contains("Nothing more to ask"),
            "{name}: {md}"
        );
        let n = inv.rounds.len();
        assert!(
            report.summary[0].contains(&format!(
                "(quick checks and {n} targeted check{})",
                if n == 1 { "" } else { "s" }
            )),
            "{name}: {:?}",
            report.summary
        );
        if name == "conserve-mode" {
            let book = report
                .symptom_playbook
                .as_deref()
                .and_then(|p| p.split('@').next())
                .and_then(|id| lib.symptoms.iter().find(|b| b.id == id));
            assert!(
                book.is_some_and(|b| !b.notes.is_empty()),
                "{name}: its playbook {:?} has notes to check by hand",
                report.symptom_playbook
            );
        }
    }
}

/// A run the engineer stops during a check names that check as the one to
/// ask next, on the devices it did not finish.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_stopped_investigation_names_the_check_it_was_asking() {
    let net = network("wireless-9800");
    let s = scenario(&net, "radius-unreachable");
    let (report, _) = diagnose_stopped_at(
        &net,
        Some(&s),
        json!({ "scope": "project", "depth": "auto", "symptom": s.symptom }),
        Some(1),
    )
    .await;
    assert!(report.cancelled, "{:#?}", report.timeline);
    let inv = report.investigation.as_ref().expect("an investigation");
    assert_eq!(inv.stopped, "Stopped by the engineer.");
    let next = inv
        .next
        .as_ref()
        .unwrap_or_else(|| panic!("no next check: {inv:#?}"));
    assert_eq!(
        (
            next.check.as_str(),
            next.devices.as_slice(),
            next.commands.as_slice(),
            next.blocked.as_deref()
        ),
        (
            "services.aaa_down",
            ["WLC-1".to_string()].as_slice(),
            ["WLC-1: show aaa servers".to_string()].as_slice(),
            None
        ),
        "{next:#?}"
    );
    assert!(inv.by_hand.is_empty(), "{inv:#?}");
    assert!(!corelens_diagnose::report::markdown("Simulated", &report).contains("no further check"));
}

/// The same fault diagnosed twice asks the same checks, says the same, and
/// sends the same commands.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_investigation_chooses_the_same_checks_every_time() {
    let net = network("wireless-9800");
    let s = scenario(&net, "ap-not-joined");
    let (a, a_asked) = diagnose(&net, &s).await;
    let (b, b_asked) = diagnose(&net, &s).await;
    let rounds = |r: &Report| {
        r.investigation
            .as_ref()
            .map(|i| {
                i.rounds
                    .iter()
                    .map(|x| (x.check.clone(), x.devices.clone(), x.commands.clone()))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default()
    };
    assert!(!rounds(&a).is_empty(), "{:#?}", a.timeline);
    assert_eq!(rounds(&a), rounds(&b));
    let steps = |r: &Report| {
        r.timeline
            .iter()
            .map(|t| (t.title.clone(), t.detail.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(steps(&a), steps(&b));
    let pairs = |v: &[Asked]| {
        let mut p: Vec<(String, String)> = v
            .iter()
            .map(|x| (x.device.clone(), x.command.clone()))
            .collect();
        p.sort();
        p
    };
    assert_eq!(pairs(&a_asked), pairs(&b_asked));
}

/// A budget the quick checks spend stops the investigation there, and the
/// report names the check it would have asked next.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn at_the_budget_the_report_names_the_next_check() {
    let net = network("wireless-9800");
    let s = scenario(&net, "radius-unreachable");
    let ios = corelens_diagnose::Library::embedded()
        .playbook("cisco_ios")
        .unwrap();
    let budget = super::session::plan(ios, Depth::Quick, None)
        .into_iter()
        .map(|(_, l)| l)
        .collect::<BTreeSet<_>>()
        .len();
    let (report, _) = diagnose_args(
        &net,
        Some(&s),
        json!({ "scope": "project", "depth": "auto", "symptom": s.symptom, "budget": budget }),
    )
    .await;
    assert!(
        report
            .timeline
            .iter()
            .any(|t| t.title == "Stopped at the budget"),
        "{:#?}",
        report.timeline
    );
    let inv = report.investigation.as_ref().expect("an investigation");
    let next = inv.next.as_ref().expect("a next check");
    assert_eq!(
        (next.check.as_str(), next.devices.as_slice(), next.cost),
        ("services.aaa_down", ["WLC-1".to_string()].as_slice(), 1),
        "{next:#?}"
    );
    assert!(
        next.blocked
            .as_deref()
            .is_some_and(|b| b.contains("over this run's budget")),
        "{next:#?}"
    );
    let aaa = inv
        .unknown
        .iter()
        .find(|u| u.cause == "aaa_down")
        .expect("RADIUS is still unknown");
    assert!(aaa.why.contains("over this run's budget"), "{aaa:#?}");
    assert!(
        report.summary.iter().any(|l| l.contains("Next check")),
        "{:?}",
        report.summary
    );
    for d in report.devices.iter().filter(|d| d.reached) {
        assert!(
            d.commands_run <= budget,
            "{} answered {} with a budget of {budget}",
            d.name,
            d.commands_run
        );
    }
}

/// With the controller out of reach, what only it can answer is not
/// checked, and the report says it was not reached.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_only_an_unreachable_controller_can_answer_is_not_checked() {
    let net = network("wireless-9800");
    let mut s = scenario(&net, "radius-unreachable");
    s.overrides.push(Override {
        device: "WLC-1".into(),
        refuse_login: true,
        ..Default::default()
    });
    let (report, _) = diagnose(&net, &s).await;
    for cause in ["aaa_down", "wlan_down", "ap_not_joined"] {
        let h = report
            .hypotheses
            .iter()
            .find(|h| h.cause == cause)
            .unwrap_or_else(|| panic!("{cause} is not considered"));
        assert_eq!(h.status, HypothesisStatus::NotChecked, "{h:#?}");
        let unknown = report
            .investigation
            .as_ref()
            .and_then(|i| i.unknown.iter().find(|u| u.cause == cause));
        let named = h
            .left
            .iter()
            .chain(unknown.into_iter().flat_map(|u| u.devices.iter()))
            .any(|g| g.device == "WLC-1" && g.why.starts_with("not reached"));
        assert!(named, "{cause}: {h:#?} {unknown:#?}");
    }
}

/// A complaint over a network with nothing wrong raises no alarm: the
/// checks it leads to find nothing. Every scenario's complaint is put to the
/// healthy network it belongs to.
async fn complaints_over_the_healthy(name: &str) {
    let mut all = Vec::new();
    for s in network(name).scenarios().unwrap() {
        for a in healthy_alarms_with(name, &s.symptom).await {
            all.push(format!("{name} with \"{}\": {a}", s.symptom));
        }
    }
    assert!(
        all.is_empty(),
        "false alarms on a healthy network given a complaint:\n{}",
        all.join("\n")
    );
}

/// One test per simulated network, so they run side by side instead of one
/// after another inside a single test.
macro_rules! healthy_network_with_complaints {
    ($($test:ident => $network:literal),* $(,)?) => {
        $(
            #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
            async fn $test() {
                complaints_over_the_healthy($network).await;
            }
        )*
        /// Every simulated network has its test above: one added later is
        /// not left out without notice.
        #[test]
        fn every_simulated_network_is_given_the_complaints_when_healthy() {
            let listed: std::collections::BTreeSet<&str> = [$($network),*].into_iter().collect();
            let present: std::collections::BTreeSet<String> = std::fs::read_dir(networks_dir())
                .unwrap()
                .filter_map(|e| e.ok())
                .filter(|e| e.path().join("network.yaml").is_file())
                .map(|e| e.file_name().to_string_lossy().to_string())
                .collect();
            let missing: Vec<&String> = present.iter().filter(|n| !listed.contains(n.as_str())).collect();
            assert!(missing.is_empty(), "no healthy-network complaint test for {missing:?}");
        }
    };
}

healthy_network_with_complaints! {
    complaints_over_a_healthy_access_junos_raise_no_alarm => "access-junos",
    complaints_over_a_healthy_branch_fortigate_raise_no_alarm => "branch-fortigate",
    complaints_over_a_healthy_campus_raise_no_alarm => "campus",
    complaints_over_a_healthy_campus_flood_raise_no_alarm => "campus-flood",
    complaints_over_a_healthy_campus_quiet_raise_no_alarm => "campus-quiet",
    complaints_over_a_healthy_chain_quiet_raise_no_alarm => "chain-quiet",
    complaints_over_a_healthy_datacenter_rack_raise_no_alarm => "datacenter-rack",
    complaints_over_a_healthy_edge_and_rack_raise_no_alarm => "edge-and-rack",
    complaints_over_a_healthy_edge_paloalto_raise_no_alarm => "edge-paloalto",
    complaints_over_a_healthy_fabric_raise_no_alarm => "fabric",
    complaints_over_a_healthy_multivendor_campus_raise_no_alarm => "multivendor-campus",
    complaints_over_a_healthy_office_mixed_raise_no_alarm => "office-mixed",
    complaints_over_a_healthy_firewall_contexts_raise_no_alarm => "firewall-contexts",
    complaints_over_a_healthy_site_asa_raise_no_alarm => "site-asa",
    complaints_over_a_healthy_site_ftd_eos_raise_no_alarm => "site-ftd-eos",
    complaints_over_a_healthy_wireless_9800_raise_no_alarm => "wireless-9800",
}

/// The project with a port-channel between two switches drawn as one link,
/// named by the bundle at each end: what a discovery draws for one.
fn with_bundle_drawn(
    net: &Network,
    mut document: Value,
    a: (&str, &str),
    b: (&str, &str),
) -> Value {
    let node = |name: &str| {
        let i = net
            .devices
            .iter()
            .position(|d| d.spec.name.eq_ignore_ascii_case(name))
            .unwrap();
        format!("n{i}")
    };
    document["pages"][0]["edges"]
        .as_array_mut()
        .unwrap()
        .push(json!({ "id": format!("bundle-{}-{}", a.1, b.1), "source": node(a.0), "target": node(b.0), "data": { "sourcePortLabel": a.1, "targetPortLabel": b.1 } }));
    document
}

/// A simulated network with a fault, its project in a database, and what a
/// proposal shows the engineer.
struct Faulted {
    sim: Simulator,
    state: crate::AppState,
    hub: ChangeHub,
    shown: std::sync::Arc<std::sync::Mutex<Vec<crate::mcp::changes::Change>>>,
}

impl Faulted {
    async fn start(net: &Network, scenario: &Scenario, document: Value) -> Self {
        let sim = Simulator::start(net, Some(scenario), 0).await.unwrap();
        crate::mcp::fake_keys::approve_all(&sim);
        let state = crate::mcp::roundtrip::app_state_as("unused", true);
        let package: db::ProjectPackage = serde_json::from_value(json!({
            "meta": { "id": "p1", "name": "Simulated", "customer": "", "site": "HQ", "created_at": 1, "updated_at": 1 },
            "document_version": 1,
            "document": document
        }))
        .unwrap();
        db::upsert_project(&state.db.lock().unwrap(), &package).unwrap();
        Self {
            sim,
            state,
            hub: ChangeHub::default(),
            shown: Default::default(),
        }
    }

    fn host<'a>(
        &'a self,
        emit_change: &'a (dyn Fn(&crate::mcp::changes::Change) + Send + Sync),
    ) -> Host<'a> {
        static NOOP: fn(&Activity) = |_| {};
        Host {
            state: &self.state,
            templates: Some(ntc()),
            ssh_port: self.sim.port(),
            emit: &NOOP,
            changes: Some(&self.hub),
            emit_change,
            source: Source::Operator,
            app: None,
        }
    }

    /// Every configuration line any session typed on any device.
    fn configured(&self) -> Vec<(String, Vec<String>)> {
        self.sim
            .configured()
            .into_iter()
            .filter(|(_, lines)| !lines.is_empty())
            .collect()
    }
}

// One fault, VLAN 30 taken off DIST-1's port-channel to ACC-3, was listed as
// three root causes (the bundle and each of its two member ports, which
// only follow it), each with a high-risk fix step of its own.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_vlan_taken_off_a_port_channel_is_one_cause_and_one_step_that_still_asks_for_the_name() {
    use crate::mcp::changes::risk;
    use crate::mcp::changes::{decide_as_operator, Change, ChangeStatus};
    use corelens_diagnose::model::StepStatus;
    use corelens_diagnose::playbook::FixKind;

    let net = network("campus");
    let s = scenario(&net, "vlan-missing-on-trunk");
    // The bundle drawn as a discovery draws it, beside the cables the
    // switches' neighbour tables show; and the cables alone.
    for drawn in [true, false] {
        let document = if drawn {
            with_bundle_drawn(&net, project_of(&net), ("DIST-1", "Po13"), ("ACC-3", "Po1"))
        } else {
            project_of(&net)
        };
        let lab = Faulted::start(&net, &s, document).await;
        let seen = std::sync::Arc::clone(&lab.shown);
        let emit_change = move |c: &Change| seen.lock().unwrap().push(c.clone());
        let host = lab.host(&emit_change);
        let (_stop, cancel) = watch::channel(false);
        let args: RunArgs = serde_json::from_value(
            json!({ "scope": "project", "depth": "auto", "symptom": s.symptom.clone() }),
        )
        .unwrap();
        let report = run(
            &host,
            "p1",
            &args,
            &new_run_id(),
            &|_: &Progress| {},
            cancel,
        )
        .await
        .unwrap();

        // One finding, on the bundle, its members named as evidence.
        let found: Vec<_> = report
            .findings
            .iter()
            .filter(|f| f.check == "x.trunk_vlan_mismatch")
            .collect();
        assert_eq!(found.len(), 1, "drawn {drawn}: {found:#?}");
        let f = found[0];
        assert_eq!(
            (
                f.device.as_str(),
                f.fields["port"].as_str(),
                f.fields["vlan"].as_str(),
                f.fields["peer"].as_str(),
                f.fields["peer_port"].as_str(),
            ),
            ("DIST-1", "Po13", "30", "ACC-3", "Po1"),
            "drawn {drawn}"
        );
        assert!(
            f.evidence.iter().any(|e| e
                == "Member ports of DIST-1 Po13, which take the VLANs it carries from it: Twe1/0/5, Twe1/0/6"),
            "drawn {drawn}: {:?}",
            f.evidence
        );
        for d in ["DIST-1", "ACC-3"] {
            assert!(
                f.cites
                    .iter()
                    .any(|c| c.device == d && c.command == "show interfaces switchport"),
                "drawn {drawn}: {d} not cited: {:?}",
                f.cites
            );
        }

        // One cause, and it is the first.
        let causes: Vec<_> = report
            .causes
            .iter()
            .filter(|c| c.id.starts_with("trunk_vlan_pruned|"))
            .collect();
        assert_eq!(causes.len(), 1, "drawn {drawn}: {:#?}", report.causes);
        assert_eq!(report.causes[0].id, causes[0].id);
        assert_eq!(
            causes[0].title,
            "VLAN 30 is not allowed on DIST-1 Po13 (the trunk to ACC-3)"
        );
        assert!(
            causes[0]
                .supporting
                .iter()
                .any(|e| e.contains("Twe1/0/5, Twe1/0/6")),
            "drawn {drawn}: {:?}",
            causes[0].supporting
        );

        // One step: the bundle's own lines, and nothing for the members,
        // which the switch configures from the bundle itself.
        let steps: Vec<_> = report
            .plan
            .iter()
            .filter(|p| p.cause.starts_with("trunk_vlan_pruned|"))
            .collect();
        assert_eq!(steps.len(), 1, "drawn {drawn}: {:#?}", report.plan);
        let step = steps[0];
        assert_eq!(
            (step.device.as_str(), step.kind, step.status),
            ("DIST-1", FixKind::Change, StepStatus::Ready)
        );
        assert_eq!(
            step.commands,
            ["interface Po13", " switchport trunk allowed vlan add 30"]
        );
        assert_eq!(step.verify, ["show interfaces Po13 switchport"]);
        assert!(
            step.impact
                .contains("its member ports (Twe1/0/5, Twe1/0/6)"),
            "{}",
            step.impact
        );
        assert!(!step.rollback.is_empty());
        // Its risk is no lower than that of any step it stands for.
        let dist1 = net
            .devices
            .iter()
            .find(|d| d.spec.name == "DIST-1")
            .unwrap();
        let running = dist1.replies[&slug("show running-config")].clone();
        let path = risk::management_path(&running, &dist1.spec.address);
        let class_of = |port: &str| {
            risk::assess(
                crate::mcp::changes::platform::Platform::CiscoIos,
                &[
                    format!("interface {port}"),
                    " switchport trunk allowed vlan add 30".to_string(),
                ],
                &path,
            )
            .class
        };
        let replaced = ["Po13", "TwentyFiveGigE1/0/5", "TwentyFiveGigE1/0/6"]
            .into_iter()
            .map(class_of)
            .max()
            .unwrap();
        assert_eq!(replaced, risk::Class::High);
        assert!(step.risk.starts_with("High:"), "{}", step.risk);

        // Proposed, it waits like any change: high risk, so a tick alone
        // is refused and the device's name has to be typed; denied,
        // nothing was typed on any device.
        let proposing = super::propose_step(&host, "p1", &report.id, step.seq);
        tokio::pin!(proposing);
        let c = crate::test_wait::while_running(&mut proposing, "the proposal to be shown", || {
            lab.shown
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|c| c.status == ChangeStatus::Pending && lab.hub.is_waiting(&c.id))
                .cloned()
        })
        .await;
        assert_eq!(c.targets.len(), 1, "{:?}", c.targets);
        let target = &c.targets[0];
        assert_eq!(target.device, "DIST-1");
        assert_eq!(
            target.commands,
            ["interface Po13", " switchport trunk allowed vlan add 30"]
        );
        assert_eq!(target.assessment.class, risk::Class::High);
        assert!(
            !target.rollback_plan.is_empty(),
            "what undoes it is said: {target:?}"
        );
        assert!(
            decide_as_operator(&lab.state, &lab.hub, &c.id, vec![0], &["".into()], None)
                .unwrap_err()
                .contains("type its name"),
            "a tick alone approves nothing"
        );
        assert!(lab.hub.is_waiting(&c.id), "a refused click decides nothing");
        decide_as_operator(
            &lab.state,
            &lab.hub,
            &c.id,
            vec![],
            &[],
            Some("not now".into()),
        )
        .unwrap();
        proposing.await.unwrap();
        assert!(
            lab.configured().is_empty(),
            "denied, so nothing was typed: {:?}",
            lab.configured()
        );
    }
}

/// The causes of a scenario's report that are of `kind`, by title.
async fn causes_of(network_name: &str, scenario_name: &str, kind: &str) -> Vec<String> {
    let net = network(network_name);
    let s = scenario(&net, scenario_name);
    let (report, _) = diagnose(&net, &s).await;
    report
        .causes
        .iter()
        .filter(|c| c.id.split('|').next() == Some(kind))
        .map(|c| c.title.clone())
        .collect()
}

// An MTU set on a port-channel was a cause for each of its member cables.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_mtu_set_on_a_port_channel_is_one_cause() {
    assert_eq!(
        causes_of("campus", "mtu-mismatch", "mtu_mismatch").await,
        ["MTU 9198 on DIST-1 Port-channel12 but 1500 on ACC-2 Port-channel1"]
    );
}

// What the two members of a firewall pair both said was a cause for each.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_both_members_of_a_firewall_pair_report_is_one_cause() {
    assert_eq!(
        causes_of("branch-fortigate", "ha-out-of-sync", "fw_ha_unsynced").await,
        ["The HA peers of FGT-1 are out of sync"]
    );
    assert_eq!(
        causes_of("branch-fortigate", "ipsec-tunnel-down", "fw_vpn").await,
        ["VPN tunnel HQ-VPN on FGT-1 is down"]
    );
}

/// Every simulated fault, asked in full: each cause's title is whole (no
/// `?` where a value was not given) and no two causes of one report are
/// titled alike, which is one cause listed twice.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn no_report_lists_a_cause_twice_or_leaves_a_title_open() {
    let mut problems = Vec::new();
    for entry in std::fs::read_dir(networks_dir()).unwrap().flatten() {
        if !entry.path().is_dir() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let net = network(&name);
        for s in net.scenarios().unwrap() {
            let args = json!({ "scope": "project", "depth": "full", "symptom": s.symptom });
            let (report, _) = diagnose_args(&net, Some(&s), args).await;
            let mut seen = BTreeSet::new();
            for c in &report.causes {
                if c.title.contains('?') || c.why.contains('?') {
                    problems.push(format!("{name}/{}: open: {} {}", s.name, c.title, c.why));
                }
                if !seen.insert(c.title.clone()) {
                    problems.push(format!("{name}/{}: listed twice: {}", s.name, c.title));
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

// A link that flaps, and a session that is down, are logged by the devices
// at both ends, and were a cause at each.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn what_both_ends_of_a_link_or_a_session_report_is_one_cause() {
    assert_eq!(
        causes_of("campus", "flapping-uplink", "flapping").await,
        ["TenGigabitEthernet1/1/1 on ACC-3 is flapping"]
    );
    assert_eq!(
        causes_of("fabric", "bgp-bad-password", "evpn_bgp_down").await,
        ["LEAF-2's EVPN BGP session to 10.32.0.1 is Active"]
    );
}

/// A ring of switches with nothing blocked is one cause, which takes in
/// what every switch of it logged, names the ring and the cable whose BPDUs
/// are not heard, and cites all three switches.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_bridging_loop_is_one_cause_with_its_ring_named() {
    let net = network("campus");
    let (report, _) = diagnose(&net, &scenario(&net, "bridging-loop")).await;
    assert_eq!(report.causes.len(), 1, "{:#?}", report.causes);
    let c = &report.causes[0];
    assert!(
        ["DIST-1", "DIST-2", "ACC-3"]
            .iter()
            .all(|d| names(&c.title, d))
            && !names(&c.title, "ACC-1"),
        "{}",
        c.title
    );
    let f = report.finding(&c.findings[0]).unwrap();
    assert_eq!(
        (
            f.device.as_str(),
            f.fields["port"].as_str(),
            f.fields["peer"].as_str(),
            f.fields["peer_port"].as_str()
        ),
        (
            "ACC-3",
            "TenGigabitEthernet1/1/3",
            "DIST-2",
            "TwentyFiveGigE1/0/3"
        )
    );
    assert!(f.says.contains("VLANs 10, 20, 30 and 99"), "{}", f.says);
    assert_eq!(
        report
            .findings
            .iter()
            .filter(|f| f.check == "l2.mac_flapping")
            .count(),
        3,
        "each switch of the ring logged it: {:#?}",
        report.findings
    );
    assert!(
        report
            .hypotheses
            .iter()
            .any(|h| h.cause == "bridging_loop" && h.status == HypothesisStatus::Found),
        "{:#?}",
        report.hypotheses
    );
}

/// A loop is ruled out over the whole healthy campus, and not over a part
/// of it whose switches both lead to one that was left out: the report says
/// which ports leave it open.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_loop_is_ruled_out_only_where_every_way_round_was_read() {
    let net = network("campus");
    let of = |args: Value| {
        let net = &net;
        async move {
            let (report, _) = diagnose_args(net, None, args).await;
            let h = report
                .hypotheses
                .iter()
                .find(|h| h.cause == "bridging_loop")
                .unwrap()
                .clone();
            (h.status, h.left)
        }
    };
    let symptom = "there is a broadcast storm, I think somebody made a loop";
    let whole = json!({ "scope": "project", "depth": "full", "symptom": symptom });
    assert_eq!(of(whole).await, (HypothesisStatus::RuledOut, Vec::new()));
    let (status, left) = of(json!({
        "scope": "devices", "targets": ["DIST-1", "ACC-1", "ACC-3"], "depth": "full", "symptom": symptom
    }))
    .await;
    assert_eq!(status, HypothesisStatus::NotChecked, "{left:#?}");
    assert!(
        left.iter().any(|g| g.device == "DIST-1"
            && g.why
                .contains("leads to DIST-2, a switch that was not read")),
        "{left:#?}"
    );
}

/// A project with no collection run, its devices answering.
async fn uncollected(net: &Network) -> (Simulator, crate::AppState) {
    let sim = Simulator::start(net, None, 0).await.unwrap();
    crate::mcp::fake_keys::approve_all(&sim);
    let state = crate::mcp::roundtrip::app_state_as("unused", true);
    let package: db::ProjectPackage = serde_json::from_value(json!({
        "meta": { "id": "p1", "name": "Simulated", "customer": "", "site": "HQ", "created_at": 1, "updated_at": 1 },
        "document_version": 1,
        "document": project_of(net)
    }))
    .unwrap();
    db::upsert_project(&state.db.lock().unwrap(), &package).unwrap();
    (sim, state)
}

/// No collection was ever run. A diagnosis of the project in full reads
/// each switch's MAC address table, so a path from a host begins at the
/// switch port the host is on, and ends at the server's, and says so.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_path_from_a_host_begins_at_its_switch_port_without_a_collection() {
    let net = network("campus");
    let (sim, state) = uncollected(&net).await;
    run_on(
        &state,
        sim.port(),
        json!({ "scope": "project", "depth": "full" }),
        None,
    )
    .await;
    let r = run_on(
        &state,
        sim.port(),
        json!({ "scope": "path", "src": "10.30.0.25", "dst": "10.100.0.20", "depth": "quick" }),
        None,
    )
    .await;
    let p = r.path.as_ref().unwrap();
    assert!(!p.modeled, "{}", p.note);
    let (first, last) = (&p.hops[0], p.hops.last().unwrap());
    assert_eq!(
        (first.device.as_str(), first.in_port.as_str()),
        ("ACC-3", "Gi1/0/5"),
        "{p:#?}"
    );
    assert_eq!(
        (last.device.as_str(), last.out_port.as_str()),
        ("CORE-1", "Twe1/0/10"),
        "{p:#?}"
    );
    assert!(p.open_ends.is_empty(), "{:?}", p.open_ends);
    assert!(
        first
            .checks
            .iter()
            .any(|c| c.what == "Gi1/0/5 (in) up" && c.ok),
        "the host's own port is checked: {first:#?}"
    );
    // With whose tables say so, and when they were read.
    let said = p
        .note
        .split_once("10.30.0.25 is plugged into ACC-3 Gi1/0/5: the switch learned its MAC address 0230.0305.0001 there, as the diagnosis of ")
        .unwrap_or_else(|| panic!("{}", p.note))
        .1;
    assert!(
        said.contains("`show ip arp` at 20")
            && said.contains("ACC-3 `show mac address-table` at 20"),
        "{}",
        p.note
    );
    // An address another device holds is that device's, not a host's on the
    // switch that learned it: CORE-2 is managed on another.
    let r = run_on(
        &state,
        sim.port(),
        json!({ "scope": "path", "src": "10.30.0.25", "dst": "10.0.1.6", "depth": "full" }),
        None,
    )
    .await;
    let p = r.path.as_ref().unwrap();
    assert_eq!(p.hops.last().unwrap().device, "CORE-2", "{p:#?}");
    assert!(p.open_ends.is_empty(), "{:?}", p.open_ends);
}

/// Only the quick checks were asked before: the path begins at a gateway,
/// and the run's own tables say which way the host is, naming the switch
/// that was not read, or place it where the path has its switch.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_path_in_full_reads_where_its_hosts_are() {
    let net = network("campus");
    let (sim, state) = uncollected(&net).await;
    run_on(
        &state,
        sim.port(),
        json!({ "scope": "project", "depth": "quick" }),
        None,
    )
    .await;
    let r = run_on(
        &state,
        sim.port(),
        json!({ "scope": "path", "src": "10.30.0.25", "dst": "CORE-1", "depth": "full" }),
        None,
    )
    .await;
    let p = r.path.as_ref().unwrap();
    assert_eq!(p.open_ends.len(), 1, "{p:#?}");
    assert!(
        p.open_ends[0].contains("leads to ACC-3. That switch was not checked."),
        "{:?}",
        p.open_ends
    );
    let r = run_on(
        &state,
        sim.port(),
        json!({ "scope": "path", "src": "ACC-3", "dst": "10.30.0.25", "depth": "quick" }),
        None,
    )
    .await;
    let p = r.path.as_ref().unwrap();
    assert!(
        p.open_ends
            .iter()
            .any(|o| o.contains("is plugged into is not known")),
        "the quick checks read no MAC address table: {p:#?}"
    );
}

/// In every simulated network, a host placed by a full diagnosis's own
/// tables is on the port the network's answer key has it on, and enough of
/// them are placed for that to say something. None of the networks has a
/// loop, so none is found in one.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_host_is_never_placed_on_a_port_that_is_not_its_own() {
    // `  - [0210.0101.0001, ACC-1, GigabitEthernet1/0/1]`, after `endpoints:`.
    let line = regex::Regex::new(r#"^\s*- \["?([0-9a-fA-F.:]{14,17})"?, ([^,\s]+), ([^,\]\s]+)\]"#)
        .unwrap();
    let hex = |m: &str| -> String {
        m.chars()
            .filter(char::is_ascii_hexdigit)
            .collect::<String>()
            .to_lowercase()
    };
    let mut placed = Vec::new();
    let mut wrong = Vec::new();
    for entry in std::fs::read_dir(networks_dir()).unwrap().flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path().join("truth.yaml")) else {
            continue;
        };
        let name = entry.file_name().to_string_lossy().into_owned();
        let endpoints: Vec<(String, String, String)> = text
            .lines()
            .skip_while(|l| !l.starts_with("endpoints:"))
            .filter_map(|l| line.captures(l))
            .map(|c| (c[1].to_string(), c[2].to_string(), c[3].to_string()))
            .collect();
        let net = network(&name);
        let (report, _) =
            diagnose_args(&net, None, json!({ "scope": "project", "depth": "full" })).await;
        // Healthy, and read in full: nothing there is a loop.
        for f in &report.findings {
            assert!(
                !["x.bridging_loop", "l2.mac_flapping", "l2.storm"].contains(&f.check.as_str()),
                "{name}: {f:#?}"
            );
        }
        for (mac, switch, port) in &endpoints {
            let read = corelens_diagnose::host::Read {
                tables: &report.tables,
                sources: &report.sources,
                links: &[],
            };
            let place = corelens_diagnose::host::place_mac(&read, mac, &[]);
            let corelens_diagnose::host::Place::Plugged(at) = place else {
                continue;
            };
            assert_eq!(hex(&at.mac), hex(mac));
            let same = at.device.eq_ignore_ascii_case(switch)
                && corelens_diagnose::analyses::canon_port(&at.port).trim_end_matches(".0")
                    == corelens_diagnose::analyses::canon_port(port).trim_end_matches(".0");
            if same {
                placed.push(format!("{name}: {mac}"));
            } else {
                wrong.push(format!(
                    "{name}: {mac} is on {switch} {port}, not {} {}",
                    at.device, at.port
                ));
            }
        }
    }
    eprintln!("{} hosts placed", placed.len());
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    assert!(placed.len() >= 20, "{placed:#?}");
}
