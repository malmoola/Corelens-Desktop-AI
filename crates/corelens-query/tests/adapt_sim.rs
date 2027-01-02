//! Diagnose's analyses over a collection run of the simulated campus, read
//! from its replies with no session and no device, against Diagnose's own
//! run over the same replies.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;

use corelens_catalog::load_dir;
use corelens_catalog::textfsm::Engine;
use corelens_collect::reply::device_run_from_replies;
use corelens_collect::run::RunOptions;
use corelens_collect::tables::{across_commands, rows_for_step, rows_of};
use corelens_diagnose::analyses::canon_port;
use corelens_diagnose::model::{DeviceInput, Finding, Output, Report, Scope, TopoLink};
use corelens_diagnose::playbook::Depth;
use corelens_diagnose::Library;
use corelens_query::{adapt, analyse, Adapted, Analysed, State, DIAGRAM};
use corelens_sim::network::slug;
use corelens_sim::Network;
use corelens_topology::{DeviceIn, Row};

/// When the campus's first device answered; each next one a second later.
const RAN_AT: i64 = 1_767_225_600_000;

fn repo() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn campus() -> Network {
    Network::load(repo().join("crates/corelens-sim/networks/campus")).unwrap()
}

fn with_scenario(net: &Network, name: &str) -> Network {
    net.with(&net.scenario(name).unwrap()).unwrap()
}

/// The role a project would give each campus device.
fn role(name: &str) -> &'static str {
    if name.starts_with("CORE") {
        "core"
    } else if name.starts_with("DIST") {
        "distribution"
    } else {
        "access"
    }
}

/// The network as a collection reads it: each device's rows as the run
/// stores them, with the command line and time behind each, and the links
/// the topology builder finds in them, named as the run's links are.
fn collected(net: &Network) -> (Vec<DeviceIn>, Vec<TopoLink>) {
    let catalog = load_dir(&repo().join("resources/catalog"))
        .unwrap()
        .into_iter()
        .find(|c| c.os == "cisco_ios")
        .unwrap();
    let options = RunOptions {
        engine: Some(Arc::new(Engine::new(
            repo().join("resources/templates/ntc"),
        ))),
        ..RunOptions::default()
    };
    let mut inputs = Vec::new();
    for (i, d) in net.devices.iter().enumerate() {
        let at = RAN_AT + i as i64 * 1000;
        let run = device_run_from_replies(
            &catalog,
            &d.spec.address,
            &format!("{}#", d.spec.name),
            |cmd: &str| d.replies.get(&slug(cmd)).cloned(),
            &options,
            at as u64,
        );
        let mut stored = Vec::new();
        for (seq, r) in run
            .results
            .iter()
            .enumerate()
            .filter(|(_, r)| r.outcome.status == "ok")
        {
            stored.extend(
                rows_for_step(&r.step, &rows_of(&r.step.parser, &r.outcome))
                    .into_iter()
                    .map(|n| ((r.step.id.clone(), r.step.cmd.clone(), seq as i64), n)),
            );
        }
        across_commands(&mut stored, |s| s.0.as_str());
        let mut tables: BTreeMap<String, Vec<Row>> = BTreeMap::new();
        for ((step, cmd, seq), n) in stored {
            let mut columns = n.columns;
            columns.insert("_cmd".into(), cmd);
            let mut extra = n.extra;
            extra.insert("_seq".into(), seq.into());
            tables.entry(n.table).or_default().push(Row {
                command: step,
                columns,
                extra,
                at: Some(at),
            });
        }
        inputs.push(DeviceIn {
            device_id: format!("dev-{i}"),
            host: d.spec.address.clone(),
            os: run.os.clone(),
            role: run.role.clone(),
            prompt: run.prompt.clone(),
            version_text: run.version_text.clone(),
            tables,
        });
    }
    let graph = corelens_topology::build(&inputs);
    let name = |id: &str| {
        graph
            .node(id)
            .map(|n| n.name.clone())
            .unwrap_or_else(|| id.to_string())
    };
    let links = graph
        .links
        .iter()
        .map(|l| TopoLink {
            a: name(&l.a.node),
            a_port: l.a.port.clone().unwrap_or_default(),
            b: name(&l.b.node),
            b_port: l.b.port.clone().unwrap_or_default(),
        })
        .collect();
    (inputs, links)
}

/// The run adapted, with the project's roles, and every analysis over it.
fn over_run(net: &Network) -> (Adapted, Analysed) {
    let (inputs, links) = collected(net);
    let mut adapted = adapt(&inputs, &links);
    for (name, r) in adapted.roles.iter_mut() {
        *r = role(name).to_string();
    }
    let analysed = analyse(&Library::embedded().analyses, &adapted, None);
    (adapted, analysed)
}

/// Diagnose's own run over the same replies: every command of the IOS
/// playbook at full depth asked of every device, its links those the
/// devices' neighbour tables show.
fn diagnosed(net: &Network) -> Report {
    let lib = Library::embedded();
    let pb = lib.playbook("cisco_ios").unwrap();
    let devices: Vec<DeviceInput> = net
        .devices
        .iter()
        .map(|d| {
            let outputs = pb
                .commands_for(Depth::Full, false)
                .map(|c| {
                    let text = d.replies.get(&slug(&c.command)).cloned();
                    let error = text.is_none().then(|| "not answered".to_string());
                    Output {
                        command_id: c.id.clone(),
                        command: c.command.clone(),
                        text,
                        error,
                        at_ms: RAN_AT,
                    }
                })
                .collect();
            DeviceInput {
                name: d.spec.name.clone(),
                address: d.spec.address.clone(),
                platform: "cisco_ios".into(),
                role: role(&d.spec.name).into(),
                site: "HQ".into(),
                unreachable: None,
                outputs,
                stored: None,
                class: "switch".into(),
                via: None,
            }
        })
        .collect();
    let redact = |s: &str| s.to_string();
    let run = corelens_diagnose::Run {
        id: "diag-1".into(),
        scope: Scope::Project,
        depth: Depth::Full,
        symptom: None,
        started_ms: RAN_AT,
        finished_ms: RAN_AT,
        cancelled: false,
        devices: &devices,
        links: &[],
        previous: None,
        templates: corelens_diagnose::parse::templates(&repo().join("resources/templates/ntc")),
        redact: &redact,
        path: None,
        path_note: String::new(),
        probe: Vec::new(),
        patterns: &[],
        specialists: None,
        targeted: false,
        budget: None,
        online_advisories: None,
        newer_releases: None,
        beside: None,
    };
    corelens_diagnose::diagnose(lib, &run)
}

fn of<'a>(findings: &'a [Finding], check: &str) -> Vec<&'a Finding> {
    findings.iter().filter(|f| f.check == check).collect()
}

/// A finding by its check, device and port, the port as one name however
/// the reply it was read from spells it (`Po13`, `Port-channel13`).
fn describe(f: &Finding) -> String {
    format!(
        "{} {} {}",
        f.check,
        f.device,
        f.fields
            .get("port")
            .map(|p| canon_port(p))
            .or_else(|| f.fields.get("vlan").cloned())
            .unwrap_or_default()
    )
}

/// A finding's fields with every port in them as one name.
fn fields_by_port(f: &Finding) -> BTreeMap<String, String> {
    f.fields
        .iter()
        .map(|(k, v)| {
            let v = match k.as_str() {
                "port" | "peer_port" => canon_port(v),
                "bundle_members" => v.split(", ").map(canon_port).collect::<Vec<_>>().join(", "),
                _ => v.clone(),
            };
            (k.clone(), v)
        })
        .collect()
}

#[test]
fn a_vlan_missing_on_one_end_of_a_trunk_is_the_finding_diagnose_gives() {
    let net = with_scenario(&campus(), "vlan-missing-on-trunk");
    let (adapted, over) = over_run(&net);
    let found = of(&over.findings, "x.trunk_vlan_mismatch");
    // DIST-1's port-channel to ACC-3, VLAN 30: the trunk the fault is on.
    let po13 = found
        .iter()
        .find(|f| f.device == "DIST-1" && canon_port(&f.fields["port"]) == canon_port("Po13"))
        .unwrap_or_else(|| {
            panic!(
                "no finding on DIST-1 Po13: {:?}",
                found.iter().map(|f| describe(f)).collect::<Vec<_>>()
            )
        });
    assert_eq!(po13.fields["vlan"], "30");
    assert_eq!(po13.fields["peer"], "ACC-3");
    assert!(
        po13.says.contains("does not carry VLAN 30"),
        "{}",
        po13.says
    );
    // One fault, said once: on the port-channel, whose two member ports
    // only carry what it carries and are named as evidence.
    assert_eq!(
        found.iter().map(|f| describe(f)).collect::<Vec<_>>(),
        ["x.trunk_vlan_mismatch DIST-1 po13"]
    );
    assert_eq!(po13.fields["bundle_members"], "Twe1/0/5, Twe1/0/6");
    assert!(
        po13.evidence.iter().any(
            |e| e.starts_with("Member ports of DIST-1 ") && e.ends_with(": Twe1/0/5, Twe1/0/6")
        ),
        "{:?}",
        po13.evidence
    );
    assert_eq!(
        over.outcome("x.trunk_vlan_mismatch").unwrap().state,
        State::Found { findings: 1 }
    );
    // Diagnose's own run over the same replies finds the same one thing:
    // the same trunk, VLAN, far end and members. The run's tables spell
    // the port-channel in full where Diagnose's reply abbreviates it, so
    // the ports are compared as ports and the sentences by what they say.
    let own = diagnosed(&net);
    let theirs = of(&own.findings, "x.trunk_vlan_mismatch");
    assert_eq!(
        theirs.iter().map(|f| describe(f)).collect::<Vec<_>>(),
        ["x.trunk_vlan_mismatch DIST-1 po13"]
    );
    assert_eq!(fields_by_port(po13), fields_by_port(theirs[0]));
    assert_eq!(po13.evidence.len(), theirs[0].evidence.len());
    assert!(
        theirs[0].says.contains("does not carry VLAN 30"),
        "{}",
        theirs[0].says
    );
    // The bundle's finding rests on the rows of the run it was read from.
    let rows = &adapted.sources["DIST-1"]["switchport"];
    let i = adapted.now["DIST-1"]["switchport"]
        .iter()
        .position(|r| canon_port(&r["port"]) == canon_port("Po13"))
        .unwrap();
    assert!(
        rows[i]
            .iter()
            .any(|s| s.command == "show interfaces switchport"
                && s.seq.is_some()
                && s.at.is_some()),
        "{:?}",
        rows[i]
    );
    // And it cites that answer, by device, command and the time it came.
    assert!(
        po13.cites.iter().any(|c| c.device == "DIST-1"
            && c.command == "show interfaces switchport"
            && c.at_ms > 0
            && c.run.is_empty()),
        "{:?}",
        po13.cites
    );
}

#[test]
fn the_campus_as_built_has_no_trunk_missing_a_vlan() {
    let (_, over) = over_run(&campus());
    assert!(
        of(&over.findings, "x.trunk_vlan_mismatch").is_empty(),
        "{:?}",
        over.findings
    );
    assert!(matches!(
        over.outcome("x.trunk_vlan_mismatch").unwrap().state,
        State::Passed { .. }
    ));
    assert!(of(&diagnosed(&campus()).findings, "x.trunk_vlan_mismatch").is_empty());
}

#[test]
fn a_run_without_the_vlan_table_cannot_judge_the_trunks() {
    let net = with_scenario(&campus(), "vlan-missing-on-trunk");
    let (mut inputs, links) = collected(&net);
    for d in &mut inputs {
        d.tables.remove("vlan");
    }
    let over = analyse(&Library::embedded().analyses, &adapt(&inputs, &links), None);
    let trunk = over.outcome("x.trunk_vlan_mismatch").unwrap();
    match &trunk.state {
        State::NotAvailable { reason } => {
            assert_eq!(reason, "not available over this run: vlan not collected")
        }
        other => panic!("not passed, not found: {other:?}"),
    }
    assert!(of(&over.findings, "x.trunk_vlan_mismatch").is_empty());
    // The native VLAN reads the trunks only, which the run still holds.
    assert!(!matches!(
        over.outcome("x.native_vlan_mismatch").unwrap().state,
        State::NotAvailable { .. }
    ));
}

#[test]
fn what_a_collection_keeps_no_table_of_is_never_passed() {
    let (_, over) = over_run(&campus());
    for id in [
        "x.mtu_mismatch",
        "x.link_errors_both_ends",
        "x.acl_deny_before_permit",
        "x.vpn_peer_no_sa",
        "x.dhcp_helper_missing",
        "x.stp_root_moved",
        "x.ospf_neighbor_lost",
    ] {
        let o = over.outcome(id).unwrap();
        assert!(
            matches!(&o.state, State::NotAvailable { reason } if reason.starts_with("not available over this run: ")),
            "{id}: {o:?}"
        );
    }
    assert_eq!(
        over.outcome("x.mtu_mismatch").unwrap().state,
        State::NotAvailable {
            reason:
                "not available over this run: a collection keeps no per-port error counters or MTU"
                    .into()
        }
    );
    for id in DIAGRAM {
        assert!(
            matches!(over.outcome(id).unwrap().state, State::NotAvailable { .. }),
            "{id}"
        );
    }
    assert!(over.findings.iter().all(|f| !matches!(
        over.outcome(&f.check).map(|o| &o.state),
        Some(State::NotAvailable { .. })
    )));
}

/// Every analysis the run can answer agrees with Diagnose's own run over
/// the same replies, on the campus as built and with the fault laid over
/// it.
#[test]
fn the_run_and_diagnose_agree_on_every_analysis_both_can_answer() {
    let lib = Library::embedded();
    for net in [campus(), with_scenario(&campus(), "vlan-missing-on-trunk")] {
        let (_, over) = over_run(&net);
        let own = diagnosed(&net);
        let answerable: BTreeSet<&str> = over
            .outcomes
            .iter()
            .filter(|o| !matches!(o.state, State::NotAvailable { .. }))
            .map(|o| o.id.as_str())
            .collect();
        assert!(
            answerable.contains("x.trunk_vlan_mismatch")
                && answerable.contains("x.duplicate_ip")
                && answerable.contains("x.fhrp_split"),
            "{answerable:?}"
        );
        let theirs: BTreeSet<String> = own
            .findings
            .iter()
            .filter(|f| answerable.contains(f.check.as_str()))
            .map(describe)
            .collect();
        let ours: BTreeSet<String> = over.findings.iter().map(describe).collect();
        assert_eq!(ours, theirs, "the run and Diagnose differ");
        // What Diagnose passed, the run passed or found nothing to compare.
        for p in own.passed.iter().filter(|p| {
            answerable.contains(p.check.as_str()) && lib.analyses.get(&p.check).is_some()
        }) {
            let state = &over.outcome(&p.check).unwrap().state;
            assert!(
                matches!(state, State::Passed { .. }),
                "{} passed in Diagnose, over the run: {state:?}",
                p.check
            );
        }
    }
}
