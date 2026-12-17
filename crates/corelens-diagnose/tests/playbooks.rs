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
            chain: vec![("SW1".into(), String::new(), String::new())],
            others: Vec::new(),
            vlan: None,
        }),
        path_note: String::new(),
        probe: Vec::new(),
        patterns: &[],
        specialists: None,
        targeted: false,
        budget: None,
        online_advisories: None,
    }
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
            "SW1".into(),
            "GigabitEthernet0/1".into(),
            "GigabitEthernet0/2".into(),
        )],
        others: vec![vec![(
            "SW1".into(),
            "GigabitEthernet0/1".into(),
            "GigabitEthernet0/1".into(),
        )]],
        vlan: Some(10),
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
