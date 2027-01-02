//! The investigation's planner on the shipped playbooks and recorded
//! output: which hypotheses are open on which devices, and what each probe
//! asks. A device answered the quick commands from the healthy fixtures;
//! a command with no output is one not asked yet. The fixtures are
//! reconstructed from the vendors' command references
//! (resources/diagnose/fixtures/README.md).

use std::collections::BTreeSet;
use std::path::PathBuf;

use corelens_diagnose::investigate::{self, Ctx, DevState, Standing};
use corelens_diagnose::model::{
    Cause, DeviceInput, Finding, HypothesisStatus, Output, Report, Scope, TopoLink,
};
use corelens_diagnose::playbook::{Depth, Layer, Severity};
use corelens_diagnose::{diagnose, Library, Run};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../resources")
}

fn lib() -> &'static Library {
    Library::embedded()
}

/// An IOS device that answered every quick command, as the healthy
/// fixtures have it.
fn quick(name: &str, class: &str) -> DeviceInput {
    let pb = lib().playbook("cisco_ios").unwrap();
    let dir = root().join("diagnose/fixtures/cisco_ios/healthy");
    let outputs = pb
        .commands_for(Depth::Quick, false)
        .map(|c| Output {
            command_id: c.id.clone(),
            command: c.command.clone(),
            text: Some(std::fs::read_to_string(dir.join(format!("{}.txt", c.id))).unwrap()),
            error: None,
            at_ms: 0,
        })
        .collect();
    DeviceInput {
        name: name.into(),
        address: "192.0.2.1".into(),
        platform: "cisco_ios".into(),
        class: class.into(),
        outputs,
        ..Default::default()
    }
}

/// The same device with one more command answered, or its answer replaced.
fn answered(mut d: DeviceInput, id: &str, text: &str) -> DeviceInput {
    let pb = lib().playbook("cisco_ios").unwrap();
    let line = pb.command(id).unwrap().command.clone();
    d.outputs.retain(|o| o.command_id != id);
    d.outputs.push(Output {
        command_id: id.into(),
        command: line,
        text: Some(text.into()),
        error: None,
        at_ms: 0,
    });
    d
}

fn healthy(id: &str) -> String {
    std::fs::read_to_string(
        root()
            .join("diagnose/fixtures/cisco_ios/healthy")
            .join(format!("{id}.txt")),
    )
    .unwrap()
}

/// A run's judgement, as a targeted stage makes it.
fn judge(
    devices: &[DeviceInput],
    symptom: &str,
    links: &[TopoLink],
    budget: Option<usize>,
) -> Report {
    let templates = corelens_diagnose::parse::templates(&root().join("templates/ntc"));
    let same = |s: &str| s.to_string();
    diagnose(
        lib(),
        &Run {
            id: "t".into(),
            scope: Scope::Project,
            depth: Depth::Full,
            symptom: Some(symptom.into()),
            started_ms: 0,
            finished_ms: 0,
            cancelled: false,
            devices,
            links,
            previous: None,
            templates,
            redact: &same,
            path: None,
            path_note: String::new(),
            probe: Vec::new(),
            patterns: &[],
            specialists: None,
            targeted: true,
            budget,
            online_advisories: None,
            newer_releases: None,
            beside: None,
        },
    )
}

struct Case {
    devices: Vec<DeviceInput>,
    links: Vec<TopoLink>,
    symptom: String,
    report: Report,
    budget: Option<usize>,
    specialists: Option<Vec<String>>,
    lost: BTreeSet<String>,
    chain: Vec<String>,
}

impl Case {
    fn new(devices: Vec<DeviceInput>, symptom: &str) -> Case {
        Case::with(devices, symptom, Vec::new(), None)
    }

    fn with(
        devices: Vec<DeviceInput>,
        symptom: &str,
        links: Vec<TopoLink>,
        budget: Option<usize>,
    ) -> Case {
        let report = judge(&devices, symptom, &links, budget);
        Case {
            devices,
            links,
            symptom: symptom.into(),
            report,
            budget,
            specialists: None,
            lost: BTreeSet::new(),
            chain: Vec::new(),
        }
    }

    fn ctx(&self) -> Ctx<'_> {
        Ctx {
            lib: lib(),
            report: &self.report,
            devices: &self.devices,
            links: &self.links,
            symptom: &self.symptom,
            chain: &self.chain,
            path: false,
            specialists: self.specialists.as_deref(),
            budget: self.budget,
            lost: &self.lost,
        }
    }

    fn state(&self, check: &str, device: &str) -> DevState {
        let d = self.devices.iter().find(|d| d.name == device).unwrap();
        investigate::check_state(&self.ctx(), check, d, &[])
    }

    fn view(&self, cause: &str) -> investigate::View {
        investigate::views(&self.ctx())
            .into_iter()
            .find(|v| v.cause == cause)
            .unwrap_or_else(|| {
                panic!(
                    "{cause} is not a hypothesis of {:?}",
                    self.report.symptom_playbook
                )
            })
    }

    fn probe(&self, check: &str) -> Option<investigate::Probe> {
        let plan = investigate::plan(&self.ctx());
        plan.fitting
            .into_iter()
            .chain(plan.blocked)
            .find(|p| p.check == check)
    }
}

fn lines(s: &DevState) -> Vec<String> {
    match s {
        DevState::Pending(l) | DevState::Blocked(_, l) => {
            l.iter().map(|(_, x)| x.clone()).collect()
        }
        _ => Vec::new(),
    }
}

/// An analysis asks only for the tables a device has no rows of, by the
/// first command that fills them and has not been asked: the access-point
/// check, with every switch's neighbours already read, asks the controller
/// its access points and nothing else; and a gateway table one command left
/// empty is asked of the next.
#[test]
fn an_analysis_asks_only_for_the_tables_still_empty() {
    let case = Case::new(
        vec![
            quick("SW1", "switch"),
            quick("WLC-1", "wireless_controller"),
        ],
        "clients cannot see the wifi ssid",
    );
    assert_eq!(
        case.report.symptom_playbook.as_deref(),
        Some("wifi-cannot-connect@2")
    );
    let p = case
        .probe("x.ap_not_joined")
        .expect("the access-point check is open");
    assert_eq!(p.devices(), ["WLC-1"]);
    assert_eq!(p.commands(), ["WLC-1: show ap summary"]);
    let plan = investigate::plan(&case.ctx());
    for p in plan.fitting.iter().chain(&plan.blocked) {
        assert!(
            !p.commands().iter().any(|c| c.contains("lldp")),
            "{} asks LLDP although CDP filled the neighbours: {:?}",
            p.check,
            p.commands()
        );
    }
    let empty = Case::new(
        vec![
            answered(quick("SW1", "switch"), "standby", ""),
            quick("SW2", "switch"),
        ],
        "clients cannot see the wifi ssid",
    );
    assert_eq!(
        lines(&empty.state("x.fhrp_split", "SW1")),
        ["show vrrp brief"]
    );
    assert_eq!(
        empty.state("x.fhrp_split", "SW2"),
        DevState::Passed,
        "SW2's standby table has rows"
    );
}

/// A command limited to a class is not asked of a device known to be
/// another; a device of unknown class is asked everything; a hypothesis's
/// limit is dropped, and said, when no device reached has the class.
#[test]
fn a_command_is_asked_only_of_the_classes_that_have_it() {
    let case = Case::new(
        vec![
            quick("SW1", "switch"),
            quick("WLC-1", "wireless_controller"),
            quick("X", ""),
        ],
        "clients cannot see the wifi ssid",
    );
    for (check, device, asked) in [
        ("wireless.wlan_down", "SW1", false),
        ("wireless.wlan_down", "WLC-1", true),
        ("wireless.wlan_down", "X", true),
        ("l1.poe_fault", "WLC-1", false),
        ("l1.poe_fault", "SW1", true),
        ("l1.poe_fault", "X", true),
    ] {
        let s = case.state(check, device);
        match (asked, &s) {
            (true, DevState::Pending(_)) => {}
            (false, DevState::NotApplicable(why)) => assert!(
                why.starts_with("only asked of a "),
                "{check} on {device}: {why}"
            ),
            _ => panic!("{check} on {device}: {s:?}"),
        }
    }
    let aaa = case.view("aaa_down");
    assert!(
        matches!(aaa.states["SW1"], DevState::NotApplicable(_))
            && matches!(aaa.states["WLC-1"], DevState::Pending(_)),
        "{:?}",
        aaa.states
    );
    let switches = Case::new(
        vec![quick("SW1", "switch"), quick("SW2", "switch")],
        "clients cannot see the wifi ssid",
    );
    let aaa = switches.view("aaa_down");
    assert!(
        aaa.note
            .contains("No device reached is a wireless controller"),
        "{}",
        aaa.note
    );
    assert!(
        aaa.states
            .values()
            .all(|s| matches!(s, DevState::Pending(_))),
        "{:?}",
        aaa.states
    );
}

/// The devices a complaint names, by a whole name or an address in one of
/// their subnets, are asked first; the rest only when they are done. An
/// analysis compares every device, so it is never narrowed.
#[test]
fn the_devices_a_complaint_names_are_asked_first() {
    let devs = || {
        vec![
            quick("ACC-2", "switch"),
            quick("ACC-21", "switch"),
            quick("CORE", "switch"),
        ]
    };
    let named = Case::new(devs(), "phones on ACC-2 have no power");
    let ring = investigate::ring(&named.ctx());
    assert_eq!(ring.into_iter().collect::<Vec<_>>(), ["ACC-2"]);
    assert_eq!(named.probe("l1.poe_fault").unwrap().devices(), ["ACC-2"]);
    // With ACC-2 answered, the others are asked next, at half the worth.
    let mut done = devs();
    done[0] = answered(done[0].clone(), "poe", &healthy("poe"));
    done[0] = answered(done[0].clone(), "poe_budget", &healthy("poe_budget"));
    let next = Case::new(done, "phones on ACC-2 have no power");
    let p = next.probe("l1.poe_fault").unwrap();
    assert_eq!(p.devices(), ["ACC-21", "CORE"]);
    let v = next.view("poe_fault");
    assert_eq!(
        p.value,
        v.weight >> 1,
        "outside the devices named, half the worth"
    );
    // An address in a device's subnet names that device.
    let by_address = Case::new(devs(), "phones behind 192.0.2.70 have no power");
    assert_eq!(
        investigate::ring(&by_address.ctx()).len(),
        0,
        "every device holds that subnet: one ring"
    );
    let mut one = devs();
    for d in one.iter_mut().skip(1) {
        d.outputs.retain(|o| o.command_id != "ip_interface");
    }
    let by_address = Case::new(one, "phones behind 192.0.2.70 have no power");
    assert_eq!(
        investigate::ring(&by_address.ctx())
            .into_iter()
            .collect::<Vec<_>>(),
        ["ACC-2"]
    );
    // An analysis is asked of every device that can answer it.
    let wireless = Case::new(
        vec![
            quick("WLC-A", "wireless_controller"),
            quick("WLC-B", "wireless_controller"),
        ],
        "the wifi on WLC-A drops clients",
    );
    assert_eq!(
        wireless.probe("services.aaa_down").unwrap().devices(),
        ["WLC-A"]
    );
    assert_eq!(
        wireless.probe("x.ap_not_joined").unwrap().devices(),
        ["WLC-A", "WLC-B"]
    );
}

/// A device the complaint names that is over its budget leaves the check
/// to the devices that still have room for it; only when every device is
/// over is the named one kept, as the check to ask next.
#[test]
fn a_named_device_over_its_budget_leaves_the_check_to_the_others() {
    let budget = quick("ACC-2", "switch")
        .outputs
        .iter()
        .map(|o| o.command.clone())
        .collect::<BTreeSet<_>>()
        .len();
    // One quick answer lost to a timeout: one command of room left.
    let roomy = |mut d: DeviceInput| {
        let o = d
            .outputs
            .iter_mut()
            .find(|o| o.command_id == "clock")
            .unwrap();
        o.text = None;
        o.error = Some("timed out".into());
        d
    };
    let case = Case::with(
        vec![
            quick("ACC-2", "switch"),
            roomy(quick("ACC-21", "switch")),
            roomy(quick("CORE", "switch")),
        ],
        "phones on ACC-2 have no power",
        Vec::new(),
        Some(budget),
    );
    assert_eq!(
        investigate::ring(&case.ctx())
            .into_iter()
            .collect::<Vec<_>>(),
        ["ACC-2"]
    );
    assert!(
        matches!(case.state("l1.poe_fault", "ACC-2"), DevState::Blocked(..)),
        "{:?}",
        case.state("l1.poe_fault", "ACC-2")
    );
    let plan = investigate::plan(&case.ctx());
    let p = plan
        .fitting
        .iter()
        .find(|p| p.check == "l1.poe_fault")
        .unwrap_or_else(|| {
            panic!(
                "the others are not offered the PoE check: fitting {:?} blocked {:?}",
                plan.fitting, plan.blocked
            )
        });
    assert_eq!(p.devices(), ["ACC-21", "CORE"]);
    assert_eq!(
        p.value,
        case.view("poe_fault").weight >> 1,
        "outside the devices named, half the worth"
    );
    // Every device over its budget: the named one is the next check.
    let all = Case::with(
        vec![
            quick("ACC-2", "switch"),
            quick("ACC-21", "switch"),
            quick("CORE", "switch"),
        ],
        "phones on ACC-2 have no power",
        Vec::new(),
        Some(budget),
    );
    let plan = investigate::plan(&all.ctx());
    assert!(
        !plan.fitting.iter().any(|p| p.check == "l1.poe_fault"),
        "{:?}",
        plan.fitting
    );
    let blocked = plan
        .blocked
        .iter()
        .find(|p| p.check == "l1.poe_fault")
        .expect("the PoE check is still named");
    assert_eq!(blocked.devices(), ["ACC-2"]);
}

/// A hypothesis limited to a class is not ruled out by devices of another
/// class: not where a device of unknown class, which could be the one it
/// is about, was not reached, and not by a device of another class that
/// happened to answer its command.
#[test]
fn only_devices_of_a_hypothesis_class_settle_it() {
    let aaa = healthy("aaa");
    let unreached = || DeviceInput {
        name: "WLC-1".into(),
        address: "192.0.2.9".into(),
        unreachable: Some("the login was refused".into()),
        ..Default::default()
    };
    let case = Case::new(
        vec![
            answered(quick("SW1", "switch"), "aaa", &aaa),
            answered(quick("SW2", "switch"), "aaa", &aaa),
            unreached(),
        ],
        "clients cannot see the wifi ssid",
    );
    let v = case.view("aaa_down");
    assert_eq!(
        v.status(),
        HypothesisStatus::NotChecked,
        "{:?} {:?}",
        v.standing,
        v.states
    );
    assert!(!v.note.contains("No device reached"), "{}", v.note);
    for sw in ["SW1", "SW2"] {
        assert!(
            matches!(v.states[sw], DevState::NotApplicable(ref w) if w.starts_with("only asked of a ")),
            "{sw}: {:?}",
            v.states[sw]
        );
    }
    assert!(
        v.left
            .iter()
            .any(|g| g.device == "WLC-1" && g.why.starts_with("not reached")),
        "{:?}",
        v.left
    );
    // Unasked, the switches are not offered it either.
    let unasked = Case::new(
        vec![quick("SW1", "switch"), unreached()],
        "clients cannot see the wifi ssid",
    );
    assert!(
        unasked.probe("services.aaa_down").is_none(),
        "the switches are asked what only the controller can answer: {:?}",
        unasked.probe("services.aaa_down")
    );
    // A switch that answered, beside a controller that does not have the command.
    let refused = "% Invalid input detected at '^' marker.";
    let both = Case::new(
        vec![
            answered(quick("SW1", "switch"), "aaa", &aaa),
            answered(quick("WLC-1", "wireless_controller"), "aaa", refused),
        ],
        "clients cannot see the wifi ssid",
    );
    let v = both.view("aaa_down");
    assert!(
        matches!(v.states["SW1"], DevState::NotApplicable(ref w) if w.starts_with("only asked of a ")),
        "{:?}",
        v.states["SW1"]
    );
    assert_ne!(v.standing, Standing::RuledOut, "{:?}", v.states);
    // A command's class: the controller's PoE answer does not rule PoE out
    // while the switch has not been asked.
    let poe = answered(
        answered(
            quick("WLC-1", "wireless_controller"),
            "poe",
            &healthy("poe"),
        ),
        "poe_budget",
        &healthy("poe_budget"),
    );
    let power = Case::new(vec![poe, quick("SW1", "switch")], "phones have no power");
    assert_eq!(
        power.report.symptom_playbook.as_deref(),
        Some("phones-no-power@1")
    );
    assert!(
        matches!(power.state("l1.poe_fault", "WLC-1"), DevState::NotApplicable(ref w) if w.starts_with("only asked of a ")),
        "{:?}",
        power.state("l1.poe_fault", "WLC-1")
    );
    assert_eq!(power.view("poe_fault").standing, Standing::Open);
}

/// A cause found without certainty is supported by the checks it
/// explains, asked only where they would join it: an MTU mismatch's unsaved
/// configuration, on the two ends of the link.
#[test]
fn a_found_cause_is_supported_only_where_its_explanations_join() {
    let mut case = Case::new(
        vec![
            quick("SW1", "switch"),
            quick("SW2", "switch"),
            quick("SW3", "switch"),
        ],
        "large file transfers stall",
    );
    let fields = [
        ("port", "Gi0/1"),
        ("peer", "SW2"),
        ("peer_port", "Gi0/2"),
        ("mtu", "9000"),
        ("peer_mtu", "1500"),
    ]
    .iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect();
    case.report.findings.push(Finding {
        id: "x.mtu_mismatch|sw1|gi0/1".into(),
        check: "x.mtu_mismatch".into(),
        title: "MTU differs across a link".into(),
        layer: Layer::L1,
        severity: Severity::Critical,
        device: "SW1".into(),
        says: "MTU differs".into(),
        fields,
        evidence: Vec::new(),
        fix: None,
        command: String::new(),
        asked_ms: 0,
        cites: Vec::new(),
    });
    case.report.causes.insert(
        0,
        Cause {
            id: "mtu_mismatch|x.mtu_mismatch|sw1|gi0/1".into(),
            risk: false,
            title: "MTU 9000 on SW1".into(),
            severity: Severity::Critical,
            confidence: 0.6,
            why: String::new(),
            findings: vec!["x.mtu_mismatch|sw1|gi0/1".into()],
            supporting: Vec::new(),
            ruling_out: Vec::new(),
        },
    );
    let v = case.view("mtu_mismatch");
    assert!(
        v.uncertain && v.standing == Standing::Found && v.rank == 0,
        "{v:?}"
    );
    let p = case
        .probe("drift.unsaved")
        .expect("its unsaved configuration is asked");
    assert_eq!(p.devices(), ["SW1", "SW2"]);
    assert!(
        p.commands()
            .iter()
            .all(|c| c.ends_with("show running-config") || c.ends_with("show startup-config")),
        "{:?}",
        p.commands()
    );
    assert_eq!(
        p.bearings
            .iter()
            .map(|b| (b.cause.as_str(), b.weight))
            .collect::<Vec<_>>(),
        [("mtu_mismatch", investigate::W >> 1)]
    );
}

/// Where a hypothesis stands: ruled out only where its check passed on
/// every device that could answer it; a device that does not have the
/// command does not count, one that refused a command it should have says
/// so, and a path check outside a path run cannot be checked at all. An
/// analysis that ran with nothing left to ask is ruled out.
#[test]
fn a_hypothesis_is_ruled_out_only_where_every_device_answered() {
    let both = Case::new(
        vec![
            answered(quick("SW1", ""), "aaa", &healthy("aaa")),
            quick("SW2", ""),
        ],
        "clients cannot see the wifi ssid",
    );
    let aaa = both.view("aaa_down");
    assert_eq!(aaa.standing, Standing::Open);
    assert_eq!(aaa.status(), HypothesisStatus::NotChecked);
    assert!(
        aaa.left
            .iter()
            .any(|g| g.device == "SW2" && g.why.contains("show aaa servers"))
            && !aaa.left.iter().any(|g| g.device == "SW1"),
        "{:?}",
        aaa.left
    );
    let refused = "% Invalid input detected at '^' marker.";
    let one_lacks = Case::new(
        vec![
            answered(quick("SW1", ""), "aaa", &healthy("aaa")),
            answered(quick("SW2", ""), "aaa", refused),
        ],
        "clients cannot see the wifi ssid",
    );
    assert!(
        matches!(one_lacks.state("services.aaa_down", "SW2"), DevState::NotApplicable(ref w) if w.contains("does not have"))
    );
    assert_eq!(one_lacks.view("aaa_down").standing, Standing::RuledOut);
    // A path that stops before the far end: what is past there was not
    // looked at, and may be where the fault is.
    let mut short = one_lacks;
    short.report.path = Some(corelens_diagnose::model::PathResult {
        legs: vec![corelens_diagnose::model::PathLeg {
            ends_at: Some("SW1".into()),
            ..Default::default()
        }],
        ..Default::default()
    });
    assert_eq!(short.view("aaa_down").standing, Standing::NotChecked);
    let fails = Case::new(
        vec![answered(quick("SW1", ""), "interfaces", refused)],
        "large file transfers stall",
    );
    assert!(
        matches!(fails.state("l1.crc_errors", "SW1"), DevState::Unanswerable(ref w) if w.contains("refused"))
    );
    let path = Case::new(vec![quick("SW1", "")], "users cannot reach the server");
    let route = path.view("path_no_route");
    assert_eq!(route.standing, Standing::Unanswerable);
    assert!(
        route.note.contains("asked only when diagnosing a path"),
        "{}",
        route.note
    );
    let as_reported = investigate::hypotheses(&path.ctx())
        .into_iter()
        .find(|h| h.cause == "path_no_route")
        .unwrap();
    assert!(as_reported.status == HypothesisStatus::NotChecked && as_reported.note == route.note);
    // An analysis that ran, with nothing left to ask anywhere.
    let ruled: Vec<investigate::View> = investigate::views(&both.ctx())
        .into_iter()
        .filter(|v| v.analysis && v.standing == Standing::RuledOut)
        .collect();
    assert!(
        !ruled.is_empty(),
        "some analysis of the complaint ran on the quick answers"
    );
    for v in ruled {
        assert!(
            both.report.passed.iter().any(|p| p.check == v.anchor),
            "{}",
            v.anchor
        );
        assert!(
            !v.states.values().any(|s| matches!(
                s,
                DevState::Pending(_) | DevState::Blocked(..) | DevState::Unanswerable(_)
            )),
            "{}: {:?}",
            v.anchor,
            v.states
        );
    }
}

/// A device at its budget is not asked; the check that would settle the
/// most is still named, with why it was not asked.
#[test]
fn at_the_budget_the_next_check_is_still_named() {
    let devices = vec![
        quick("SW1", "switch"),
        quick("WLC-1", "wireless_controller"),
    ];
    let budget = devices[0]
        .outputs
        .iter()
        .map(|o| o.command.as_str())
        .collect::<BTreeSet<_>>()
        .len();
    let case = Case::with(
        devices,
        "clients cannot see the wifi ssid",
        Vec::new(),
        Some(budget),
    );
    assert!(
        matches!(case.state("services.aaa_down", "WLC-1"), DevState::Blocked(ref w, _) if w.contains(&format!("over this run's budget of {budget} commands per device")))
    );
    let plan = investigate::plan(&case.ctx());
    assert!(plan.fitting.is_empty(), "{:?}", plan.fitting);
    let best = plan.blocked.first().expect("a blocked check");
    assert_eq!(
        (best.check.as_str(), best.devices(), best.cost),
        ("services.aaa_down", vec!["WLC-1".to_string()], 1)
    );
    let next = investigate::next_check(best, Some("over the budget".into()));
    assert_eq!(next.commands, ["WLC-1: show aaa servers"]);
}

/// A run focused on some specialists asks nothing another one owns.
#[test]
fn a_focused_run_asks_only_its_specialists_checks() {
    let mut case = Case::new(
        vec![
            quick("SW1", "switch"),
            quick("WLC-1", "wireless_controller"),
        ],
        "clients cannot see the wifi ssid",
    );
    case.specialists = Some(vec!["switching".into()]);
    assert!(
        matches!(case.state("services.aaa_down", "WLC-1"), DevState::NotApplicable(ref w) if w.contains("outside the specialists"))
    );
    let plan = investigate::plan(&case.ctx());
    assert!(!plan.fitting.is_empty());
    for p in plan.fitting.iter().chain(&plan.blocked) {
        assert_eq!(
            lib().specialists.owner(&p.check).map(|s| s.id.as_str()),
            Some("switching"),
            "{}",
            p.check
        );
    }
}

/// The same report and devices give the same plan, whatever order the
/// devices come in.
#[test]
fn the_plan_does_not_depend_on_the_order_of_the_devices() {
    let forward = Case::new(
        vec![
            quick("SW1", "switch"),
            quick("SW2", "switch"),
            quick("WLC-1", "wireless_controller"),
        ],
        "clients cannot see the wifi ssid",
    );
    let backward = Case::new(
        vec![
            quick("WLC-1", "wireless_controller"),
            quick("SW2", "switch"),
            quick("SW1", "switch"),
        ],
        "clients cannot see the wifi ssid",
    );
    let a = investigate::plan(&forward.ctx());
    let b = investigate::plan(&backward.ctx());
    assert_eq!(a.fitting, b.fitting);
    assert_eq!(a.blocked, b.blocked);
}
