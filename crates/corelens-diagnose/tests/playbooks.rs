//! Every check of every playbook, on recorded output: silent on the
//! healthy fixture, firing on the broken one. The fixtures are
//! reconstructed from the vendors' command references, not captured from
//! devices (resources/diagnose/fixtures/README.md).

use std::path::{Path, PathBuf};

use corelens_diagnose::model::{DeviceInput, Output, Scope, Stored};
use corelens_diagnose::parse::Templates;
use corelens_diagnose::playbook::{Depth, Severity};
use corelens_diagnose::{diagnose, Library, Run};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources")
}

fn templates() -> Templates {
    Templates::load(&root().join("templates/ntc")).unwrap()
}

/// When the fixtures' first command was answered.
const ANSWERED_MS: i64 = 1_764_000_000_000;

fn read(dir: &Path, id: &str) -> Option<String> {
    std::fs::read_to_string(dir.join(format!("{id}.txt"))).ok()
}

/// The device as a run would have read it, from one fixture set (the
/// broken set falls back to the healthy file where it has none).
fn device(lib: &Library, platform: &str, broken: bool) -> DeviceInput {
    device_from(lib, platform, if broken { "broken" } else { "healthy" })
}

/// The broken fixture sets of a platform: `broken/`, and any other folder
/// beside it but `healthy/`, for checks that cannot fire on one device
/// together.
fn broken_sets(platform: &str) -> Vec<String> {
    let base = root().join("diagnose/fixtures").join(platform);
    let mut sets: Vec<String> = std::fs::read_dir(&base)
        .unwrap()
        .flatten()
        .filter(|e| e.path().is_dir())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "healthy")
        .collect();
    sets.sort();
    sets
}

/// The device from the fixture set `set` (any set but `healthy` falls
/// back to the healthy file where it has none).
fn device_from(lib: &Library, platform: &str, set: &str) -> DeviceInput {
    let pb = lib.playbook(platform).unwrap();
    let base = root().join("diagnose/fixtures").join(platform);
    let mut outputs = Vec::new();
    for c in pb.commands_for(Depth::Full, true) {
        let text = if set != "healthy" {
            read(&base.join(set), &c.id).or_else(|| read(&base.join("healthy"), &c.id))
        } else {
            read(&base.join("healthy"), &c.id)
        };
        let text = text.unwrap_or_else(|| panic!("{platform}: no healthy fixture for {}", c.id));
        // Each answer a second after the one before, so a citation can be told apart.
        let at_ms = ANSWERED_MS + 1_000 * outputs.len() as i64;
        outputs.push(Output {
            command_id: c.id.clone(),
            command: c
                .line(Some(&Default::default()))
                .unwrap_or_else(|| c.command.clone()),
            text: Some(text),
            error: None,
            at_ms,
        });
    }
    let stored = pb
        .drift
        .as_ref()
        .and_then(|d| read(&base.join("healthy"), &d.running))
        .map(|text| Stored {
            name: "SW1-running.txt".into(),
            text,
        });
    DeviceInput {
        name: "SW1".into(),
        address: "192.0.2.1".into(),
        platform: platform.into(),
        outputs,
        stored,
        ..Default::default()
    }
}

fn run<'a>(
    devices: &'a [DeviceInput],
    t: &'a Templates,
    redact: corelens_diagnose::rules::Redact<'a>,
) -> Run<'a> {
    Run {
        id: "t".into(),
        scope: Scope::Project,
        depth: Depth::Full,
        symptom: None,
        started_ms: 0,
        finished_ms: 0,
        cancelled: false,
        devices,
        links: &[],
        previous: None,
        templates: Some(t),
        redact,
        path: Some(corelens_diagnose::PathPlan {
            src: "a".into(),
            dst: "b".into(),
            chain: vec![("SW1".to_string(), String::new(), String::new()).into()],
            ..Default::default()
        }),
        path_note: String::new(),
        probe: Vec::new(),
        patterns: &[],
        specialists: None,
        targeted: false,
        budget: None,
        online_advisories: None,
        newer_releases: None,
        beside: None,
    }
}

/// A newer release the firewall itself named is told of, for what it is and
/// as no fault, while the firewall runs the release it was compared with.
#[test]
fn a_newer_release_is_told_of_while_the_firewall_runs_the_older() {
    use corelens_diagnose::advisories::NewerRelease;
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let devices = [device(&lib, "paloalto_panos", false)];
    let running = devices[0]
        .outputs
        .iter()
        .filter_map(|o| o.text.as_deref())
        .flat_map(str::lines)
        .find_map(|l| l.trim().strip_prefix("sw-version:"))
        .expect("the fixture's version")
        .trim()
        .to_string();
    let told = |was: &str| {
        let named = [(
            "SW1".to_string(),
            NewerRelease {
                running: was.to_string(),
                newest: "99.0.1".into(),
                means: "the release preferred for it".into(),
                asked: "2026-01-01".into(),
            },
        )]
        .into();
        let mut r = run(&devices, &t, &same);
        r.newer_releases = Some(&named);
        diagnose(&lib, &r)
            .findings
            .into_iter()
            .map(|f| (f.check, f.severity.word(), f.says))
            .collect::<Vec<_>>()
    };
    let found = told(&running);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(
        (found[0].0.as_str(), found[0].1),
        ("x.newer_release", "info")
    );
    assert!(
        found[0].2.contains(&running) && found[0].2.contains("99.0.1"),
        "{found:?}"
    );
    assert!(told("1.0.0").is_empty(), "it was upgraded since");
}

#[test]
fn every_check_is_silent_on_healthy_output_and_fires_on_broken() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let mut problems = Vec::new();
    for pb in &lib.playbooks {
        let healthy = [device(&lib, &pb.platform, false)];
        let r = diagnose(&lib, &run(&healthy, &t, &same));
        for f in &r.findings {
            problems.push(format!(
                "{} healthy: {} fired: {}",
                pb.platform, f.check, f.says
            ));
        }
        for n in &r.not_checked {
            problems.push(format!(
                "{} healthy: {} not checked: {}",
                pb.platform, n.check, n.why
            ));
        }
        let broken = [device(&lib, &pb.platform, true)];
        let r = diagnose(&lib, &run(&broken, &t, &same));
        let mut fired: Vec<String> = r.findings.iter().map(|f| f.check.clone()).collect();
        for set in broken_sets(&pb.platform)
            .into_iter()
            .filter(|s| s != "broken")
        {
            let other = [device_from(&lib, &pb.platform, &set)];
            fired.extend(
                diagnose(&lib, &run(&other, &t, &same))
                    .findings
                    .into_iter()
                    .map(|f| f.check),
            );
        }
        for c in &pb.checks {
            if !fired.contains(&c.id) {
                problems.push(format!("{} broken: {} did not fire", pb.platform, c.id));
            }
        }
        if let Some(d) = &pb.drift {
            for id in ["drift.since_backup"]
                .iter()
                .chain(d.startup.as_ref().map(|_| &"drift.unsaved"))
            {
                if !r.findings.iter().any(|f| f.check == *id) {
                    problems.push(format!("{} broken: {id} did not fire", pb.platform));
                }
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// A path run over the broken switch, entered on Gi0/1 and left by Gi0/2
/// with VLAN 10, and a second equal-cost path through it.
/// A count and its noun agree in everything a report says in its own
/// words: the summary, each finding, each cause and what was ruled out.
/// (What supports a cause repeats the findings and quotes the devices'
/// answers, which stay as the device wrote them.) Run over every
/// playbook's broken answers, which include a configuration that drifted
/// by some lines and ports with CRC errors.
#[test]
fn nothing_a_report_says_leaves_a_noun_s_number_open() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let mut open = Vec::new();
    let mut counted = 0;
    for pb in &lib.playbooks {
        for set in broken_sets(&pb.platform) {
            let devices = [device_from(&lib, &pb.platform, &set)];
            let mut r = diagnose(&lib, &run(&devices, &t, &same));
            r.summary = corelens_diagnose::report::summary(&r);
            let said = r
                .summary
                .iter()
                .chain(r.findings.iter().map(|f| &f.says))
                .chain(
                    r.causes
                        .iter()
                        .flat_map(|c| [&c.title, &c.why].into_iter().chain(&c.ruling_out)),
                );
            for line in said {
                if line.contains("(s)") {
                    open.push(format!("{} {set}: {line}", pb.platform));
                }
            }
            counted += r
                .findings
                .iter()
                .filter(|f| f.check.starts_with("drift."))
                .count();
        }
    }
    assert!(counted > 0, "no drift finding was among the broken answers");
    assert!(open.is_empty(), "\n{}", open.join("\n"));
}

fn path_run<'a>(
    devices: &'a [DeviceInput],
    t: &'a Templates,
    redact: corelens_diagnose::rules::Redact<'a>,
) -> Run<'a> {
    let mut r = run(devices, t, redact);
    r.scope = Scope::Path {
        src: "SW1".into(),
        dst: "192.0.2.200".into(),
    };
    r.path = Some(corelens_diagnose::PathPlan {
        src: "SW1".into(),
        dst: "192.0.2.200".into(),
        chain: vec![(
            "SW1".to_string(),
            "GigabitEthernet0/1".to_string(),
            "GigabitEthernet0/2".to_string(),
        )
            .into()],
        others: vec![vec![(
            "SW1".to_string(),
            "GigabitEthernet0/1".to_string(),
            "GigabitEthernet0/1".to_string(),
        )
            .into()]],
        vlan: corelens_diagnose::path::StartVlan {
            id: Some(10),
            all_the_way: false,
        },
        ..Default::default()
    });
    r
}

#[test]
fn findings_and_hops_cite_the_command_they_were_read_from_and_when() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let pb = lib.playbook("cisco_ios").unwrap();
    let devices = [device(&lib, "cisco_ios", true)];
    let r = diagnose(&lib, &path_run(&devices, &t, &same));
    let answered = |id: &str| {
        devices[0]
            .outputs
            .iter()
            .find(|o| o.command_id == id)
            .map(|o| (o.command.clone(), o.at_ms))
            .unwrap()
    };
    // Every finding a playbook's check made cites that check's answer.
    let mut cited = 0;
    for f in &r.findings {
        let Some(check) = pb.checks.iter().find(|c| c.id == f.check) else {
            continue;
        };
        assert_eq!(
            (f.command.clone(), f.asked_ms),
            answered(&check.command),
            "{}",
            f.id
        );
        cited += 1;
    }
    assert!(cited > 10, "{cited} findings from the playbook's checks");
    // A configuration compared line by line cites each configuration asked,
    // and one compared with a kept backup cites the one it asked.
    let d = pb.drift.as_ref().unwrap();
    let cites = |check: &str| -> (Vec<(String, i64)>, String, i64) {
        let f = r
            .findings
            .iter()
            .find(|f| f.check == check)
            .unwrap_or_else(|| panic!("{check} did not fire"));
        assert!(
            f.cites
                .iter()
                .all(|c| c.device == "SW1" && c.run.is_empty()),
            "{:?}",
            f.cites
        );
        (
            f.cites
                .iter()
                .map(|c| (c.command.clone(), c.at_ms))
                .collect(),
            f.command.clone(),
            f.asked_ms,
        )
    };
    assert_eq!(
        cites("drift.unsaved"),
        (
            vec![
                answered(&d.running),
                answered(d.startup.as_deref().unwrap())
            ],
            String::new(),
            0
        )
    );
    let (running, at) = answered(&d.running);
    assert_eq!(
        cites("drift.since_backup"),
        (vec![(running.clone(), at)], running, at)
    );
    // The answers behind each table are kept, for the next run to cite.
    assert!(
        r.sources
            .get("SW1")
            .and_then(|s| s.get("counters"))
            .is_some_and(|c| c
                .iter()
                .all(|s| s.asked_ms >= ANSWERED_MS && !s.command.is_empty())),
        "{:?}",
        r.sources.get("SW1")
    );
    let path = r.path.as_ref().unwrap();
    let hop = &path.hops[0];
    let errors = hop
        .checks
        .iter()
        .find(|c| c.what == "GigabitEthernet0/2 errors")
        .unwrap();
    assert!(errors.ok && errors.warn, "{errors:?}");
    let counters = pb
        .commands
        .iter()
        .find(|c| c.tables.iter().any(|m| m.name == "counters"))
        .unwrap();
    assert_eq!(
        (errors.command.clone(), errors.asked_ms),
        answered(&counters.id)
    );
    let up = hop
        .checks
        .iter()
        .find(|c| c.what == "GigabitEthernet0/1 (in) up")
        .unwrap();
    assert!(
        !up.command.is_empty() && up.asked_ms >= ANSWERED_MS,
        "{up:?}"
    );
    let no_route = hop
        .checks
        .iter()
        .find(|c| c.finding == "path.no_route|sw1")
        .unwrap();
    assert!(
        !no_route.ok && !no_route.warn && no_route.command.contains("route"),
        "{no_route:?}"
    );
    // The hop's faults are the switch's findings in the forwarding layers.
    assert!(
        hop.faults
            .contains(&"l1.crc_errors|sw1|gigabitethernet0/2".to_string()),
        "{:?}",
        hop.faults
    );
    assert!(
        hop.faults
            .contains(&"l2.err_disabled|sw1|gi0/3".to_string()),
        "{:?}",
        hop.faults
    );
    assert!(
        !hop.faults.iter().any(|f| f.starts_with("health.")
            || f.starts_with("services.")
            || f.starts_with("drift.")
            || f.starts_with("path.")),
        "{:?}",
        hop.faults
    );
    assert!(
        hop.faults.iter().all(|id| r
            .finding(id)
            .is_some_and(|f| f.severity >= Severity::Warning)),
        "{:?}",
        hop.faults
    );
    // The break is where it was, and each path is its own leg.
    assert_eq!(path.first_break, Some(0));
    assert_eq!(path.legs.len(), 2);
    assert_eq!(path.legs[0].hops.len(), 1);
    assert_eq!(path.legs[0].first_break, path.first_break);
    assert_eq!(path.legs[1].hops[0].out_port, "GigabitEthernet0/1");
    assert_eq!(path.legs[1].first_break, Some(0));
}

/// A report stored by a build from before the hops cited their answers
/// still opens, every new field empty.
#[test]
fn a_report_stored_before_hops_cited_their_answers_still_opens() {
    let body = std::fs::read_to_string(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/stored/path-report.json"),
    )
    .unwrap();
    let r: corelens_diagnose::model::Report = serde_json::from_str(&body).unwrap();
    let path = r.path.as_ref().unwrap();
    assert_eq!((path.hops.len(), path.first_break), (1, Some(0)));
    assert!(path.legs.is_empty());
    assert!(path.hops.iter().all(|h| h.faults.is_empty()));
    assert!(path
        .hops
        .iter()
        .flat_map(|h| &h.checks)
        .all(|c| !c.warn && c.finding.is_empty() && c.command.is_empty() && c.asked_ms == 0));
    assert!(
        !r.findings.is_empty()
            && r.findings
                .iter()
                .all(|f| f.command.is_empty() && f.asked_ms == 0 && f.cites.is_empty())
    );
    assert!(r.sources.is_empty());
    // And it is written back with the new fields.
    let again: serde_json::Value = serde_json::to_value(&r).unwrap();
    assert_eq!(again["path"]["legs"], serde_json::json!([]));
    assert_eq!(again["path"]["hops"][0]["checks"][0]["warn"], false);
}

/// One port of an IOS `show interfaces switchport`, in the layout of the
/// healthy fixture.
fn ios_switchport(name: &str, mode: &str, allowed: &str) -> String {
    format!(
        "Name: {name}\nSwitchport: Enabled\nAdministrative Mode: trunk\nOperational Mode: {mode}\nAdministrative Trunking Encapsulation: dot1q\nOperational Trunking Encapsulation: dot1q\nNegotiation of Trunking: Off\nAccess Mode VLAN: 1 (default)\nTrunking Native Mode VLAN: 1 (default)\nAdministrative Native VLAN tagging: enabled\nVoice VLAN: none\nTrunking VLANs Enabled: {allowed}\nPruning VLANs Enabled: 2-1001\nCapture Mode Disabled\nCapture VLANs Allowed: ALL\n\nProtected: false\nAppliance trust: none\n\n"
    )
}

/// Which ports a port-channel is made of reaches the analyses as one
/// table, whichever way the platform says it: IOS in each member's own
/// operational mode, NX-OS in its port-channel summary.
#[test]
fn a_switch_s_port_channels_are_read_into_one_table() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let bundles = |d: DeviceInput| {
        let devices = [d];
        let r = diagnose(&lib, &run(&devices, &t, &same));
        r.tables["SW1"]
            .get("bundles")
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .map(|r| (r["bundle"].clone(), r["members"].clone()))
            .collect::<Vec<_>>()
    };
    let mut ios = device(&lib, "cisco_ios", false);
    assert!(
        bundles(ios.clone()).is_empty(),
        "a port in no bundle is no row"
    );
    let text = [
        ios_switchport("Gi1/0/1", "trunk", "1,10,20"),
        ios_switchport("Twe1/0/5", "trunk (member of bundle Po13)", "10,20"),
        ios_switchport(
            "Twe1/0/6",
            "down (suspended member of bundle Po13)",
            "10,20",
        ),
        ios_switchport("Po13", "trunk", "10,20"),
    ]
    .concat();
    ios.outputs
        .iter_mut()
        .find(|o| o.command_id == "switchport")
        .unwrap()
        .text = Some(text);
    assert_eq!(
        bundles(ios),
        [
            ("Po13".to_string(), "Twe1/0/5".to_string()),
            ("Po13".to_string(), "Twe1/0/6".to_string())
        ]
    );
    assert_eq!(
        bundles(device(&lib, "cisco_nxos", false)),
        [("Po10".to_string(), "Eth1/47,Eth1/48".to_string())]
    );
}

/// A table's capture names one of its fields and has a group to keep.
#[test]
fn a_table_capture_that_keeps_nothing_is_refused() {
    let lib = Library::load().unwrap();
    let ios = lib.playbook("cisco_ios").unwrap();
    ios.validate().unwrap();
    let edit = |f: &dyn Fn(&mut corelens_diagnose::playbook::TableMap)| {
        let mut pb = ios.clone();
        let table = pb
            .commands
            .iter_mut()
            .flat_map(|c| &mut c.tables)
            .find(|t| t.name == "bundles")
            .unwrap();
        f(table);
        pb.validate()
    };
    for bad in [
        edit(&|t| {
            t.capture.insert("bundle".into(), "member of bundle".into());
        }),
        edit(&|t| {
            t.capture.insert("port".into(), "(.+)".into());
        }),
        edit(&|t| {
            t.capture.insert("bundle".into(), "(".into());
        }),
    ] {
        assert!(bad.is_err(), "{bad:?}");
    }
}

/// The playbooks read over a manager's API: each validates, and says so.
#[test]
fn the_api_playbooks_validate_and_read_over_their_api() {
    let lib = Library::load().unwrap();
    for platform in [
        "meraki",
        "cisco_fmc",
        "cisco_ise",
        "fortinet_fortiap",
        "fortinet_fortiswitch",
        "cisco_9800_ap",
        "cisco_aireos_ap",
        "snmp",
    ] {
        let pb = lib.playbook(platform).unwrap();
        assert_eq!(pb.validate(), Ok(()), "{platform}");
        assert!(pb.reads_over_api(), "{platform}");
    }
    assert_eq!(
        lib.playbook("meraki").unwrap().api.as_deref(),
        Some("meraki")
    );
    assert!(!lib.playbook("cisco_ios").unwrap().reads_over_api());
}

fn plan_of(platform: &str) -> Vec<corelens_diagnose::model::PlanStep> {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let broken = [device(&lib, platform, true)];
    diagnose(&lib, &run(&broken, &t, &same)).plan
}

fn step<'a>(
    plan: &'a [corelens_diagnose::model::PlanStep],
    fix: &str,
) -> &'a corelens_diagnose::model::PlanStep {
    plan.iter()
        .find(|s| s.cause.starts_with(&format!("{fix}|")))
        .unwrap_or_else(|| panic!("no step for {fix}: {plan:#?}"))
}

#[test]
fn a_meraki_fix_becomes_a_put_to_its_path_with_the_values_filled() {
    use corelens_diagnose::model::StepStatus;
    let plan = plan_of("meraki");
    let lease = step(&plan, "meraki_dhcp_pool_exhausted");
    assert_eq!(lease.status, StepStatus::Ready);
    let api = lease.api.as_ref().unwrap();
    assert_eq!(
        (api.target.as_str(), api.method.as_str(), api.path.as_str()),
        (
            "meraki",
            "PUT",
            "/networks/L_100000000000000001/appliance/vlans/20"
        )
    );
    assert_eq!(
        api.body,
        Some(serde_json::json!({"dhcpLeaseTime": "4 hours"}))
    );
    assert_eq!(
        api.before.get("dhcpLeaseTime").map(String::as_str),
        Some("1 day")
    );
    assert!(api.then.is_none(), "a Dashboard change needs no deployment");

    let port = step(&plan, "meraki_vlan_not_on_ap_uplink")
        .api
        .as_ref()
        .unwrap();
    assert_eq!(port.path, "/devices/Q2SW-FAKE-0001/switch/ports/5");
    assert_eq!(
        port.body,
        Some(serde_json::json!({"allowedVlans": "1,20,30"}))
    );

    // Every request the plan writes is whole: no placeholder is left.
    for s in &plan {
        if let Some(a) = &s.api {
            assert!(!a.path.contains('{'), "{}: {}", s.cause, a.path);
            assert_eq!(a.target, "meraki", "{}", s.cause);
        }
    }
}

#[test]
fn an_fmc_fix_carries_the_deployment_that_makes_it_take_effect() {
    let plan = plan_of("cisco_fmc");
    let nat = step(&plan, "fmc_nat_disabled").api.as_ref().unwrap();
    assert_eq!((nat.target.as_str(), nat.method.as_str()), ("fmc", "PUT"));
    assert_eq!(
        nat.path,
        "/api/fmc_config/v1/domain/0000aaaa-1111-2222-3333-444455556666/policy/ftdnatpolicies/7777aaaa-0000-0000-0000-000000000001/manualnatrules/8888bbbb-0000-0000-0000-000000000001"
    );
    assert!(
        nat.merge,
        "the object is read, laid over and put back whole"
    );
    let deploy = nat.then.as_ref().expect("a deployment after the change");
    assert_eq!(deploy.method, "POST");
    assert_eq!(
        deploy.path,
        "/api/fmc_config/v1/domain/0000aaaa-1111-2222-3333-444455556666/deployment/deploymentrequests"
    );
    assert_eq!(
        deploy.body.as_ref().unwrap()["deviceList"],
        serde_json::json!(["1111aaaa-0000-0000-0000-000000000001"])
    );

    let rule = step(&plan, "fmc_rule_blocks").api.as_ref().unwrap();
    assert_eq!(rule.method, "POST");
    assert!(
        rule.path.ends_with("/accessrules?insertBefore=3"),
        "{}",
        rule.path
    );
    assert!(rule.then.is_some());

    for s in &plan {
        if let Some(a) = &s.api {
            assert!(!a.path.contains('{'), "{}: {}", s.cause, a.path);
            assert_eq!(a.target, "fmc", "{}", s.cause);
        }
    }
}

/// Each validator holds its own kind of fix: a Meraki fix in the FMC's
/// playbook is refused, and an FMC fix in the Meraki playbook or in a
/// device's playbook is refused, while each is accepted where it belongs.
#[test]
fn a_meraki_fix_is_refused_by_the_fmc_playbook_and_the_reverse() {
    let lib = Library::load().unwrap();
    let meraki = lib.playbook("meraki").unwrap();
    let fmc = lib.playbook("cisco_fmc").unwrap();
    let ios = lib.playbook("cisco_ios").unwrap();
    let meraki_fix = meraki.fix("meraki_dhcp_lease").unwrap().clone();
    let fmc_fix = fmc.fix("fmc_nat_enable").unwrap().clone();

    let mut wrong = fmc.clone();
    wrong.fixes.push(meraki_fix.clone());
    assert!(
        wrong.validate().is_err(),
        "a Meraki fix in the FMC playbook"
    );

    let mut wrong = meraki.clone();
    wrong.fixes.push(fmc_fix.clone());
    let err = wrong.validate().unwrap_err();
    assert!(err.contains("fmc_nat_enable"), "{err}");

    let mut wrong = ios.clone();
    wrong.fixes.push(fmc_fix.clone());
    assert!(
        wrong.validate().is_err(),
        "an FMC fix in a device's playbook"
    );
    let mut wrong = ios.clone();
    wrong.fixes.push(meraki_fix.clone());
    assert!(
        wrong.validate().is_err(),
        "a Meraki fix in a device's playbook"
    );

    // A Meraki fix that is not a PUT to a network or device path, and an
    // FMC fix outside the FMC's configuration API, are refused too.
    let mut wrong = meraki.clone();
    let mut f = meraki_fix.clone();
    f.id = "meraki_elsewhere".into();
    f.api.as_mut().unwrap().path = "/organizations/{network_id}/admins".into();
    wrong.fixes.push(f);
    assert!(wrong.validate().is_err());
    let mut wrong = fmc.clone();
    let mut f = fmc_fix;
    f.id = "fmc_elsewhere".into();
    f.api.as_mut().unwrap().path = "/api/fmc_platform/v1/auth/generatetoken".into();
    wrong.fixes.push(f);
    assert!(wrong.validate().is_err());
}

/// The healthy FortiGate's findings with some of its answers replaced.
fn fortigate_findings(replace: &[(&str, &str)]) -> Vec<corelens_diagnose::model::Finding> {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let mut d = device(&lib, "fortinet", false);
    for (id, text) in replace {
        let o = d.outputs.iter_mut().find(|o| o.command_id == *id).unwrap();
        o.text = Some(text.to_string());
    }
    let devices = [d];
    diagnose(&lib, &run(&devices, &t, &same)).findings
}

const STAT_2611: &str = "misc info:              session_count=1234 setup_rate=12 exp_count=0 clash=0\n        memory_tension_drop=2611 ephemeral=0/65536 removeable=0\n";

fn uptime(text: &str) -> String {
    format!("Memory: 3999684k total, 1400000k used (35.0%), 2000000k free, 0k freeable\nUptime: {text}\n")
}

/// FortiOS's memory_tension_drop counts from boot. A large total over a
/// long uptime is no warning: it is said as since boot, at info.
#[test]
fn a_fortigate_s_old_memory_drops_are_information_not_a_warning() {
    let f = fortigate_findings(&[
        ("sessions", STAT_2611),
        ("performance", &uptime("200 days,  4 hours,  10 minutes")),
    ]);
    assert!(
        !f.iter()
            .any(|f| f.severity >= Severity::Warning && f.says.contains("2611")),
        "{f:#?}"
    );
    let since = f
        .iter()
        .find(|f| f.check == "health.memory_drops_since_boot")
        .unwrap_or_else(|| panic!("{f:#?}"));
    assert_eq!(since.severity, Severity::Info);
    assert!(since.says.contains("since it started"), "{}", since.says);
    assert!(since.says.contains("200 days"), "{}", since.says);
}

/// The same total over a short uptime is a high rate: a warning that says
/// the rate and the time it covers.
#[test]
fn a_fortigate_s_memory_drops_at_a_high_rate_are_a_warning() {
    let f = fortigate_findings(&[
        ("sessions", STAT_2611),
        ("performance", &uptime("0 days,  3 hours,  0 minutes")),
    ]);
    let rate = f
        .iter()
        .find(|f| f.check == "health.memory_drops_rate")
        .unwrap_or_else(|| panic!("{f:#?}"));
    assert_eq!(rate.severity, Severity::Warning);
    assert!(rate.says.contains("about 870 an hour"), "{}", rate.says);
    assert!(rate.says.contains("3 hours"), "{}", rate.says);
    assert!(!f
        .iter()
        .any(|f| f.check == "health.memory_drops_since_boot"));
}

/// No uptime to divide by: the total is still said, as since boot, and is
/// not a warning.
#[test]
fn a_fortigate_s_memory_drops_without_an_uptime_are_said_as_since_boot() {
    let f = fortigate_findings(&[
        ("sessions", STAT_2611),
        (
            "performance",
            "CPU states: 8% user 2% system 0% nice 90% idle\n",
        ),
    ]);
    assert!(
        f.iter()
            .any(|f| f.check == "health.memory_drops_since_boot"),
        "{f:#?}"
    );
    assert!(
        !f.iter().any(|f| f.check == "health.memory_drops_rate"),
        "{f:#?}"
    );
}

/// Conserve mode is critical and names its thresholds; memory above green
/// with conserve mode off is a warning; a process holding much of the
/// memory is named.
#[test]
fn a_fortigate_in_conserve_mode_is_critical_and_says_its_thresholds() {
    let base = root().join("diagnose/fixtures/fortinet");
    let conserve = std::fs::read_to_string(base.join("broken/conserve.txt")).unwrap();
    let f = fortigate_findings(&[("conserve", &conserve)]);
    let c = f
        .iter()
        .find(|f| f.check == "health.conserve_mode")
        .unwrap_or_else(|| panic!("{f:#?}"));
    assert_eq!(c.severity, Severity::Critical);
    assert!(
        c.says.contains("89% of memory used, red threshold 88%"),
        "{}",
        c.says
    );
    assert!(!f.iter().any(|f| f.check == "health.memory_above_green"));

    let near = std::fs::read_to_string(base.join("near-red/conserve.txt")).unwrap();
    let f = fortigate_findings(&[("conserve", &near)]);
    let g = f
        .iter()
        .find(|f| f.check == "health.memory_above_green")
        .unwrap_or_else(|| panic!("{f:#?}"));
    assert_eq!(g.severity, Severity::Warning);
    assert!(
        g.says.contains("85%") && g.says.contains("(82%)"),
        "{}",
        g.says
    );

    let top = std::fs::read_to_string(base.join("broken/top_mem.txt")).unwrap();
    let f = fortigate_findings(&[("top_mem", &top)]);
    let p: Vec<_> = f
        .iter()
        .filter(|f| f.check == "health.process_memory_high")
        .collect();
    assert_eq!(p.len(), 1, "{f:#?}");
    assert!(p[0].says.starts_with("wad (pid 198)"), "{}", p[0].says);
}

/// FortiOS 7.4's HA status, read by Corelens's own reader: a secondary
/// out of sync is named by its host name and serial, its heartbeat ports
/// that are down are named, and a cluster left with one member is the
/// secondary missing, ranked as its own cause.
#[test]
fn a_fortigate_on_7_4_finds_ha_out_of_sync_and_the_secondary_missing() {
    let base = root().join("diagnose/fixtures/fortinet");
    let broken = std::fs::read_to_string(base.join("broken/ha.txt")).unwrap();
    let f = fortigate_findings(&[("ha", &broken)]);
    let unsynced: Vec<_> = f
        .iter()
        .filter(|f| f.check == "fw.ha_config_unsynced")
        .collect();
    assert_eq!(unsynced.len(), 1, "{f:#?}");
    assert_eq!(
        unsynced[0].says,
        "HA member FW1-B (FGT100FTKFAKE002) of SW1 is out-of-sync."
    );
    assert_eq!(unsynced[0].severity, Severity::Critical);
    let hb: Vec<_> = f
        .iter()
        .filter(|f| f.check == "fw.ha_heartbeat_down")
        .map(|f| f.says.clone())
        .collect();
    assert_eq!(hb.len(), 2, "{hb:#?}");
    assert!(
        hb.iter().any(|s| s.contains("ha2 of HA member FW1-B")),
        "{hb:#?}"
    );
    let unhealthy = f
        .iter()
        .find(|f| f.check == "fw.ha_unhealthy")
        .unwrap_or_else(|| panic!("{f:#?}"));
    assert!(
        unhealthy
            .says
            .contains("WARNING: FGT100FTKFAKE001 has hbdev down;"),
        "{}",
        unhealthy.says
    );
    assert!(!f.iter().any(|f| f.check == "fw.ha_member_missing"));

    let lost = std::fs::read_to_string(base.join("ha-lost/ha.txt")).unwrap();
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let mut d = device(&lib, "fortinet", false);
    d.outputs
        .iter_mut()
        .find(|o| o.command_id == "ha")
        .unwrap()
        .text = Some(lost);
    let devices = [d];
    let r = diagnose(&lib, &run(&devices, &t, &same));
    let missing = r
        .findings
        .iter()
        .find(|f| f.check == "fw.ha_member_missing")
        .unwrap_or_else(|| panic!("{:#?}", r.findings));
    assert_eq!(
        missing.says,
        "SW1 is set for HA (HA A-P) but its cluster has 1 member: the secondary is missing, so nothing takes over if SW1 fails."
    );
    assert!(!r
        .findings
        .iter()
        .any(|f| f.check == "fw.ha_config_unsynced"));
    let top = r
        .causes
        .first()
        .unwrap_or_else(|| panic!("{:#?}", r.causes));
    assert_eq!(top.id.split('|').next(), Some("fw_ha_member_missing"));
    assert_eq!(top.title, "SW1's HA peer is missing");
}

/// One device whose own routing answers say it has a way on, on a path
/// modeled over a collection run that stops at it for `kind`.
fn stops_at_sw1(
    devices: &[DeviceInput],
    t: &Templates,
    kind: corelens_diagnose::model::EndKind,
    why: &str,
) -> corelens_diagnose::model::Report {
    let lib = Library::load().unwrap();
    let same = |s: &str| s.to_string();
    let mut run = path_run(devices, t, &same);
    let plan = run.path.as_mut().unwrap();
    plan.modeled = true;
    plan.others.clear();
    plan.ends = vec![Some(corelens_diagnose::model::PathEnd {
        device: "SW1".into(),
        kind,
        why: why.into(),
        evidence: vec!["192.0.2.0/24 goes to 198.51.100.2 in its routing table".into()],
        cites: vec![corelens_diagnose::model::Cite {
            device: "SW1".into(),
            command: "show ip route".into(),
            at_ms: 1_000,
            run: "col-1".into(),
            collected: true,
            ..Default::default()
        }],
    })];
    diagnose(&lib, &run)
}

/// A device that has a route now disproves that it had none, and nothing
/// else: one that denies the flow, or sends it round in a loop, has a route
/// all the same, and the fault stands.
#[test]
fn a_route_there_now_answers_only_for_a_route_that_was_missing() {
    use corelens_diagnose::model::EndKind;
    let lib = Library::load().unwrap();
    let t = templates();
    let devices = [device(&lib, "cisco_ios", false)];
    for why in [
        "the packet comes back to SW1, which it had already passed: a routing loop",
        "its policy 7 denies the flow",
    ] {
        let r = stops_at_sw1(&devices, &t, EndKind::Dropped, why);
        let f = r.findings.iter().find(|f| f.check == "path.ends").unwrap();
        assert_eq!(f.severity, Severity::Critical, "{f:#?}");
        assert!(!f.says.contains("collect the network again"), "{}", f.says);
        assert!(r.causes.iter().any(|c| c.id.starts_with("path_ends|")));
        assert!(r.summary.join(" ").contains("does not reach 192.0.2.200"));
    }
    let r = stops_at_sw1(&devices, &t, EndKind::NoRoute, "SW1 has no route to it");
    let f = r
        .findings
        .iter()
        .find(|f| f.check == "path.not_followed")
        .unwrap_or_else(|| panic!("{:#?}", r.findings));
    assert!(
        f.says.contains("asked now it does have a route there"),
        "{}",
        f.says
    );
    assert!(!r.causes.iter().any(|c| c.id.starts_with("path_ends|")));
}

/// Where a path stops is read from a collection run's answer, and the
/// finding, the hop's check and the written report all name it.
#[test]
fn where_a_path_stops_cites_the_collected_answer() {
    let lib = Library::load().unwrap();
    let t = templates();
    let devices = [device(&lib, "cisco_ios", false)];
    let r = stops_at_sw1(
        &devices,
        &t,
        corelens_diagnose::model::EndKind::Dropped,
        "its policy 7 denies the flow",
    );
    let f = r.findings.iter().find(|f| f.check == "path.ends").unwrap();
    assert_eq!(f.cites.len(), 1, "{f:#?}");
    let said = corelens_diagnose::report::read_from(f);
    assert_eq!(
        said,
        "SW1 `show ip route` at 1970-01-01 00:00:01 UTC (in the collection run, not asked again)"
    );
    assert!(corelens_diagnose::report::markdown("x", &r).contains(&said));
    let hop = &r.path.as_ref().unwrap().hops[0];
    let c = hop.checks.iter().find(|c| !c.ok).unwrap();
    assert_eq!(
        (c.command.as_str(), c.asked_ms, c.collected),
        ("show ip route", 1_000, true)
    );
}

/// A path to an address nobody collected ends at the last device that was:
/// nothing is wrong there, so it is no cause, and nothing past it is ruled
/// out either.
#[test]
fn a_path_that_leaves_what_was_collected_is_no_fault() {
    let lib = Library::load().unwrap();
    let t = templates();
    let devices = [device(&lib, "cisco_ios", false)];
    let r = stops_at_sw1(
        &devices,
        &t,
        corelens_diagnose::model::EndKind::Unknown,
        "it hands the packet to 203.0.113.1, which was not collected",
    );
    assert!(r.causes.is_empty(), "{:#?}", r.causes);
    assert!(
        r.findings.iter().all(|f| f.severity == Severity::Info),
        "{:#?}",
        r.findings
    );
    let summary = r.summary.join("\n");
    assert!(
        summary.contains("Nothing wrong found on the one device read")
            && summary.contains("could be followed only to SW1")
            && !summary.contains("Most likely cause"),
        "{summary}"
    );
}

/// A fault is resolved only where its check was made again: a command the
/// device refused this time, or answered with nothing readable, says
/// nothing of it.
#[test]
fn a_refused_or_unreadable_answer_resolves_nothing() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let broken = [device(&lib, "cisco_ios", true)];
    let before = diagnose(&lib, &run(&broken, &t, &same));
    let ospf = "l3.ospf_not_full";
    let command = lib
        .playbook("cisco_ios")
        .unwrap()
        .checks
        .iter()
        .find(|c| c.id == ospf)
        .unwrap()
        .command
        .clone();
    let was = before.findings.iter().find(|f| f.check == ospf).unwrap();
    let again = |text: Option<&str>| {
        let mut d = device(&lib, "cisco_ios", false);
        if let Some(text) = text {
            d.outputs
                .iter_mut()
                .find(|o| o.command_id == command)
                .unwrap()
                .text = Some(text.into());
        }
        let devices = [d];
        let mut run = run(&devices, &t, &same);
        run.previous = Some(&before);
        diagnose(&lib, &run).diff.unwrap()
    };
    let line = format!("{} — {}", was.device, was.says);
    let read = again(None);
    assert!(read.resolved.contains(&line), "{read:#?}");
    for text in [
        "% Invalid input detected at '^' marker.\n",
        "Command authorization failed.\n",
    ] {
        let d = again(Some(text));
        assert!(
            d.not_checked.contains(&line) && !d.resolved.contains(&line),
            "{text}: {d:#?}"
        );
    }
}

/// Where a path stopped is resolved only by a run that modeled the path
/// again and followed it on.
#[test]
fn where_a_path_stopped_is_resolved_only_by_a_path_followed_further() {
    use corelens_diagnose::model::EndKind;
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let devices = [device(&lib, "cisco_ios", false)];
    let before = stops_at_sw1(
        &devices,
        &t,
        EndKind::Dropped,
        "its policy 7 denies the flow",
    );
    let again = |devices: &[DeviceInput], modeled: bool, end: Option<EndKind>| {
        let mut run = path_run(devices, &t, &same);
        run.previous = Some(&before);
        let plan = run.path.as_mut().unwrap();
        plan.modeled = modeled;
        plan.ends = vec![end.map(|kind| corelens_diagnose::model::PathEnd {
            device: "SW1".into(),
            kind,
            why: "SW1 has no route to it".into(),
            evidence: Vec::new(),
            cites: Vec::new(),
        })];
        let d = diagnose(&lib, &run).diff.unwrap();
        (d.resolved.len(), d.not_checked.len(), d.unchanged)
    };
    assert_eq!(again(&devices, true, None), (1, 0, 0), "it arrives now");
    assert_eq!(
        again(&devices, false, None),
        (0, 1, 0),
        "along the drawn links, nothing looked at where it stops"
    );
    // The device itself says now that it drops the packet.
    let mut d = device(&lib, "cisco_ios", false);
    d.outputs
        .iter_mut()
        .find(|o| o.command_id == "route_to_dst")
        .unwrap()
        .text = Some("% Network not in table\n".into());
    assert_eq!(again(&[d], true, Some(EndKind::NoRoute)), (0, 0, 1));
}

/// A FortiGate and an AOS-CX switch whose route to the far end drops the
/// packet are where the path stops. A blackhole that is not the route in
/// use, or that has a next hop beside it carrying the traffic, is not.
#[test]
fn a_blackhole_route_in_use_is_where_the_path_stops() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let found = |platform: &str, text: &str| {
        let mut d = device(&lib, platform, false);
        d.outputs
            .iter_mut()
            .find(|o| o.command_id == "route_to_dst")
            .unwrap()
            .text = Some(text.into());
        let r = diagnose(&lib, &run(&[d], &t, &same));
        r.findings
            .iter()
            .filter(|f| f.check.starts_with("path."))
            .map(|f| (f.check.clone(), f.says.clone()))
            .collect::<Vec<_>>()
    };
    let null = |says: &str| vec![("path.null_route".to_string(), says.to_string())];
    let fgt = |known: &str, hops: &str| {
        format!("\nRouting table for VRF=0\nRouting entry for 198.51.100.0/24\n  Known via \"static\", distance 10, metric 0{known}\n{hops}\n")
    };
    let drops =
        null("SW1 sends the destination to Null, a blackhole route: the packet is dropped there.");
    assert_eq!(
        found("fortinet", &fgt(", best", "  * directly connected, Null")),
        drops
    );
    for hops in [
        "  * directly connected, Null\n  * vrf 0 192.0.2.1, via wan1",
        "  * directly connected, Null\n  * directly connected, Netops",
        "  * directly connected, wan1",
    ] {
        assert!(found("fortinet", &fgt(", best", hops)).is_empty(), "{hops}");
    }
    // The tunnel's own route in use, the blackhole kept behind it.
    let behind =
        fgt(", best", "  * directly connected, HQ-VPN") + &fgt("", "    directly connected, Null");
    assert!(found("fortinet", &behind).is_empty(), "{behind}");
    let cx = |hops: &str| {
        format!("Displaying ipv4 routes selected for forwarding\n\n198.51.100.0/24, vrf default\n{hops}\n")
    };
    for kind in ["nullroute", "reject route"] {
        assert_eq!(
            found("aruba_aoscx", &cx(&format!("\t{kind},  [1/0],  static"))),
            null(&format!(
                "SW1's route to the destination is a {kind}: the packet is dropped there."
            ))
        );
    }
    assert!(found("aruba_aoscx", &cx("\tvia  192.0.2.193,  [1/0],  static")).is_empty());
    // As PAN-OS 10.2 prints them: a discard route, a next hop, and a network
    // the firewall is connected to, which has no `via`.
    let pan = |result: &str| {
        let bar = "-".repeat(80);
        format!("{bar}\nruntime route lookup\n{bar}\nvirtual-router:   default\ndestination:      198.51.100.200\nresult:           {result}\n{bar}\n")
    };
    assert_eq!(
        found("paloalto_panos", &pan("\n  discard packet")),
        null("SW1's route to the destination is a discard route: the packet is dropped there.")
    );
    for hop in [
        "\n  via 192.0.2.1 interface ethernet1/1, source 192.0.2.2, metric 10",
        "\n  interface ethernet1/2.88, source 198.51.100.1",
    ] {
        assert!(found("paloalto_panos", &pan(hop)).is_empty(), "{hop}");
    }
    assert_eq!(
        found("paloalto_panos", &pan("no route"))[0].0,
        "path.no_route"
    );
}

/// "Not in the table" is no route: it passes no check that speaks of one.
#[test]
fn no_route_is_not_said_to_go_to_an_interface() {
    let lib = Library::load().unwrap();
    for p in [
        "cisco_ios",
        "cisco_nxos",
        "juniper_junos",
        "fortinet",
        "aruba_aoscx",
        "paloalto_panos",
    ] {
        let pb = lib.playbook(p).unwrap();
        let c = pb
            .checks
            .iter()
            .find(|c| c.id == "path.null_route")
            .unwrap();
        assert_eq!(
            c.passed.as_deref(),
            Some("No null route to the destination."),
            "{p}"
        );
    }
}

/// Every `{name}` of a sentence a cause says, but `{device}`.
fn placeholders(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = text;
    while let Some(a) = rest.find('{') {
        let Some(b) = rest[a..].find('}') else { break };
        let name = &rest[a + 1..a + b];
        // `{name|words}` reads whole without the field.
        if name != "device" && !name.contains('|') {
            out.push(name.to_string());
        }
        rest = &rest[a + b + 1..];
    }
    out
}

/// The fields a cause reads from a finding of `check`: what its sentences
/// name where the finding anchors it, and what a join compares where the
/// finding is the anchor or the one explained.
fn fields_read(c: &corelens_diagnose::correlate::CauseSpec, check: &str) -> Vec<String> {
    let mut want = Vec::new();
    let joins = c
        .explains
        .iter()
        .map(|e| (&e.check, &e.join, e.across_link))
        .chain(c.contradicted_by.iter().map(|x| (&x.check, &x.join, false)));
    for (other, join, across_link) in joins {
        if across_link && (c.anchor == check || other == check) {
            want.push("port".into());
        }
        if c.anchor == check {
            want.extend(join.values().cloned());
        }
        if other == check {
            want.extend(join.keys().cloned());
        }
    }
    if c.anchor == check {
        want.extend(c.once.iter().cloned());
        if c.same_tree {
            want.push("vlan".into());
        }
        if let Some(e) = &c.both_ends {
            want.extend(e.port.iter().chain(&e.address).chain(&e.alike).cloned());
        }
        for said in [&c.title, &c.why]
            .into_iter()
            .chain(c.contradicted_by.iter().map(|x| &x.says))
            .chain(c.rules_out.iter().map(|x| &x.says))
            .chain(c.everywhere.iter().map(|x| &x.says))
        {
            want.extend(placeholders(said));
        }
    }
    want.retain(|w| w != "device");
    want.sort();
    want.dedup();
    want
}

/// Every field a cause names is one the check it is anchored on fills, on
/// every platform that has the check: a title never reads "? is
/// err-disabled (?)", and a join never compares a field that is not there.
#[test]
fn every_playbook_fills_what_the_causes_name() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let mut problems = std::collections::BTreeSet::new();
    for pb in &lib.playbooks {
        for set in broken_sets(&pb.platform) {
            let devices = [device_from(&lib, &pb.platform, &set)];
            let r = diagnose(&lib, &run(&devices, &t, &same));
            for f in &r.findings {
                // What the check itself says is whole too, unless the
                // device's own words have the mark.
                if f.says.contains('?') && !f.fields.values().any(|v| v.contains('?')) {
                    problems.insert(format!("{}: {}", pb.platform, f.says));
                }
                for c in &lib.causes.causes {
                    for want in fields_read(c, &f.check) {
                        if f.fields.get(&want).is_none_or(|v| v.trim().is_empty()) {
                            problems.insert(format!(
                                "{}: {} gives no {want}, which the cause {} reads",
                                pb.platform, f.check, c.id
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(
        problems.is_empty(),
        "\n{}",
        problems.into_iter().collect::<Vec<_>>().join("\n")
    );
}

/// The same of the analyses across devices, whose fields are set in code:
/// the function that raises a finding sets every field its sentence and
/// the causes read from it.
#[test]
fn every_analysis_fills_what_the_causes_name() {
    let lib = Library::load().unwrap();
    // Where a path stops is raised where the paths are walked.
    let functions: Vec<String> = [
        include_str!("../src/analyses.rs"),
        include_str!("../src/lib.rs"),
    ]
    .iter()
    .flat_map(|source| {
        source
            .split("#[cfg(test)]")
            .next()
            .unwrap()
            .split("\nfn ")
            .collect::<Vec<_>>()
    })
    // The two ends of a path are named by constants there.
    .map(|f| {
        f.split_whitespace()
            .collect::<String>()
            .replace("path::ENDS", "\"path.ends\"")
            .replace("path::NOT_FOLLOWED", "\"path.not_followed\"")
    })
    .collect();
    let mut problems = Vec::new();
    let mut read = 0;
    for a in lib.analyses.analyses.iter().filter(|a| {
        // Raised where the versions and the configurations are read, and
        // fired by the fixtures.
        a.id != "x.known_advisory" && a.id != "x.newer_release" && !a.id.starts_with("drift.")
    }) {
        let raises: Vec<&String> = functions
            .iter()
            .filter(|f| f.contains(&format!("\"{}\"", a.id)))
            .collect();
        assert!(!raises.is_empty(), "nothing raises {}", a.id);
        let mut want = placeholders(&a.says);
        want.extend(a.key.iter().cloned());
        for c in &lib.causes.causes {
            want.extend(fields_read(c, &a.id));
        }
        want.sort();
        want.dedup();
        for field in want {
            read += 1;
            if !raises.iter().any(|f| f.contains(&format!("(\"{field}\""))) {
                problems.push(format!("{} sets no {field}", a.id));
            }
        }
    }
    assert!(read > 60, "{read} fields were looked for");
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// Two findings of one check are never two causes under one title: what
/// tells them apart is in the title, or the cause is listed once for all
/// that are alike in what the title does name.
#[test]
fn a_cause_s_title_tells_its_findings_apart() {
    /// A key that is an identifier, and the name a title shows for it.
    const NAMED: &[(&str, &[&str])] = &[
        ("ap", &["ap_name"]),
        ("ssid", &["ssid_name"]),
        ("switch_serial", &["switch"]),
        ("device_id", &["ftd"]),
        ("iface_id", &["port", "ifname"]),
        ("rule_id", &["rule", "orig_src"]),
        ("topology_id", &["topology"]),
        ("pair_id", &["pair"]),
    ];
    /// Checks of a manager's or a network's own table, whose key already
    /// says which of its devices.
    const OF_A_MANAGER: &[&str] = &["cisco_fmc", "cisco_ise", "meraki"];
    let lib = Library::load().unwrap();
    let mut problems = Vec::new();
    for c in &lib.causes.causes {
        let title: Vec<String> = corelens_diagnose::playbook::placeholders(&c.title)
            .into_iter()
            .map(|p| p.split('|').next().unwrap_or_default().to_string())
            .collect();
        for pb in &lib.playbooks {
            let Some(check) = pb.checks.iter().find(|k| k.id == c.anchor) else {
                continue;
            };
            let named = |k: &String| {
                title.contains(k)
                    || NAMED
                        .iter()
                        .any(|(id, by)| id == k && by.iter().any(|b| title.iter().any(|t| t == b)))
                    || check.names.iter().any(|(shared, own)| {
                        title.contains(shared) && own.contains(&format!("{{{k}}}"))
                    })
            };
            let told = if c.once.is_empty() {
                check.key.iter().all(named)
                    && (title.iter().any(|t| t == "device")
                        || OF_A_MANAGER.contains(&pb.platform.as_str()))
            } else {
                c.once.iter().all(named)
            };
            if !told {
                problems.push(format!(
                    "{}: {} is titled \"{}\", which does not tell findings apart that differ in {:?}",
                    pb.platform, c.id, c.title, check.key
                ));
            }
        }
    }
    assert!(problems.is_empty(), "\n{}", problems.join("\n"));
}

/// A neighbour's port is its port id: the LLDP description beside it is
/// whatever a person wrote there, and joined to nothing.
#[test]
fn an_lldp_neighbour_s_port_is_its_port_id_not_its_description() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let mut d = device(&lib, "cisco_ios", false);
    let lldp = d
        .outputs
        .iter_mut()
        .find(|o| o.command_id == "lldp")
        .unwrap();
    let text = lldp.text.as_mut().unwrap();
    assert!(text.contains("Port Description: "));
    *text = text
        .lines()
        .map(|l| match l.starts_with("Port Description:") {
            true => "Port Description: TO-THE-CORE",
            false => l,
        })
        .collect::<Vec<_>>()
        .join("\n");
    let r = diagnose(&lib, &run(&[d], &t, &same));
    let ports: Vec<&str> = r.tables["SW1"]["neighbors"]
        .iter()
        .map(|n| n["remote_port"].as_str())
        .collect();
    assert!(ports.contains(&"Gi1/0/1"), "{ports:?}");
    assert!(!ports.contains(&"TO-THE-CORE"), "{ports:?}");
}

/// Some makers send an interface index or a MAC address as the port id and
/// name the port in the description: captured from a Catalyst with a Junos
/// switch, a ProCurve and an access point beside it.
#[test]
fn an_lldp_neighbour_whose_port_id_is_no_name_is_known_by_its_description() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let mut d = device(&lib, "cisco_ios", false);
    d.outputs.retain(|o| o.command_id != "cdp");
    d.outputs
        .iter_mut()
        .find(|o| o.command_id == "lldp")
        .unwrap()
        .text = Some(
        std::fs::read_to_string(root().join(
            "templates/tests/cisco_ios/show_lldp_neighbors_detail/cisco_ios_show_lldp_neighbors_detail1.raw",
        ))
        .unwrap(),
    );
    let r = diagnose(&lib, &run(&[d], &t, &same));
    let ports: Vec<(&str, &str)> = r.tables["SW1"]["neighbors"]
        .iter()
        .map(|n| (n["local_port"].as_str(), n["remote_port"].as_str()))
        .collect();
    assert_eq!(
        ports,
        [
            ("Gi1/0/2", "ge-0/0/0.0"),
            ("Gi1/0/1", "13"),
            ("Gi1/0/9", "eth0")
        ]
    );
}

/// A spine whose every EVPN session is down is the cause, although each
/// leaf that lost its session to it comes before it by name; and a leaf is,
/// although the spines do.
#[test]
fn a_fabrics_broken_device_is_named_and_not_its_peers() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let titles = |leaf: &str, spine: &str, broken: &str| {
        let leaves: Vec<String> = (1..=3).map(|n| format!("{leaf}-{n}")).collect();
        let spines: Vec<String> = (1..=2).map(|n| format!("{spine}-{n}")).collect();
        let all: Vec<&String> = leaves.iter().chain(&spines).collect();
        let address = |d: &str| {
            let at = all.iter().position(|x| x.as_str() == d).unwrap();
            format!("192.0.2.{}", at + 1)
        };
        let devices: Vec<DeviceInput> = all
            .iter()
            .map(|d| {
                let peers = if leaves.contains(d) { &spines } else { &leaves };
                let mut text = format!(
                    "BGP summary information for VRF default, address family L2VPN EVPN\nBGP router identifier {}, local AS number 65001\n\nNeighbor        V    AS    MsgRcvd    MsgSent   TblVer  InQ OutQ Up/Down  State/PfxRcd\n",
                    address(d)
                );
                for p in peers {
                    let down = d.as_str() == broken || p == broken;
                    text.push_str(&format!(
                        "{}       4 65001      62555      59455      148    0    0     {}\n",
                        address(p),
                        if down { "00:04:10 Idle" } else { "5w2d 24" }
                    ));
                }
                let mut input = device(&lib, "cisco_nxos", false);
                input.name = d.to_string();
                input.address = address(d);
                input.stored = None;
                input.outputs.retain(|o| o.command_id == "evpn");
                input.outputs[0].text = Some(text);
                input
            })
            .collect();
        let mut run = run(&devices, &t, &same);
        run.path = None;
        diagnose(&lib, &run)
            .causes
            .into_iter()
            .filter(|c| c.id.starts_with("evpn_bgp_down"))
            .map(|c| c.title)
            .collect::<Vec<_>>()
    };
    for (leaf, spine, broken) in [
        ("LEAF", "SPINE", "SPINE-1"),
        ("LEAF", "CORE", "CORE-2"),
        ("LEAF", "CORE", "LEAF-2"),
    ] {
        let found = titles(leaf, spine, broken);
        assert_eq!(found.len(), 1, "{broken}: {found:?}");
        assert!(found[0].starts_with(&format!("{broken}'s ")), "{found:?}");
    }
}

/// A NAT rule that translates to the interface or to a PAT pool names no
/// translated object: nothing is claimed of what it translates to.
#[test]
fn a_nat_rule_whose_translation_was_not_read_says_so() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let mut d = device(&lib, "cisco_fmc", true);
    let nat = d
        .outputs
        .iter_mut()
        .find(|o| o.command_id == "nat")
        .unwrap();
    let text = nat.text.as_mut().unwrap();
    assert!(text.contains("trans_src=OUTSIDE-PAT\ttrans_dst=\t"));
    *text = text.replace("trans_src=OUTSIDE-PAT", "trans_src=");
    let r = diagnose(&lib, &run(&[d], &t, &same));
    let says = &r
        .findings
        .iter()
        .find(|f| f.check == "fw.fmc_nat_disabled")
        .unwrap()
        .says;
    let step = r
        .plan
        .iter()
        .find(|s| s.cause.contains("fmc_nat_disabled"))
        .unwrap();
    for said in [says, &step.impact] {
        assert!(!said.contains("same"), "{said}");
        assert!(
            said.contains("Translated source: not read")
                && said.contains("translated destination: not read"),
            "{said}"
        );
    }
}

/// The lines proposed for a port at half duplex on AOS-CX, which are the
/// ones proposed there for a duplex mismatch.
#[test]
fn a_half_duplex_port_on_aos_cx_is_set_back_to_auto_and_nothing_else() {
    let lib = Library::load().unwrap();
    let t = templates();
    let same = |s: &str| s.to_string();
    let d = device(&lib, "aruba_aoscx", true);
    let r = diagnose(&lib, &run(&[d], &t, &same));
    let port = &r
        .findings
        .iter()
        .find(|f| f.check == "l1.half_duplex")
        .unwrap()
        .fields["interface"];
    let steps: Vec<_> = r
        .plan
        .iter()
        .filter(|s| s.cause.starts_with("half_duplex|"))
        .collect();
    assert_eq!(steps.len(), 1);
    assert_eq!(
        steps[0].commands,
        [format!("interface {port}"), " speed auto".to_string()]
    );
    assert_eq!(steps[0].verify, [format!("show interface {port}")]);
    assert_eq!(steps[0].status, corelens_diagnose::model::StepStatus::Ready);
    let analysis = lib.analyses.get("x.duplex_mismatch").unwrap();
    assert_eq!(analysis.fix.as_deref(), Some("duplex_auto"));
}
