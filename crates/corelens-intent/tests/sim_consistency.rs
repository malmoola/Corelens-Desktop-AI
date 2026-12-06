//! The consistency kinds over collection runs of the simulated campus.

mod common;

use common::{collect, network, with_scenario};
use corelens_diagnose::analyses::canon_port;
use corelens_intent::{
    evaluate, Assertion, Check, Compare, Condition, Count, Coverage, Document, Evaluated, Match,
    Run, Verdict, VERSION,
};
use serde_json::json;

fn one(run: &Run, check: Check) -> Evaluated {
    evaluate(
        run,
        &[Assertion {
            id: "a1".into(),
            name: None,
            check,
        }],
    )
    .remove(0)
}

fn all() -> Vec<String> {
    Vec::new()
}

fn campus() -> Run {
    collect(&network("campus"), "col-base")
}

fn scenario(name: &str) -> Run {
    collect(&with_scenario(&network("campus"), name), "col-fault")
}

/// Every cite names the run, the device, the command and the time, and a
/// row that carried its hash gives its handle.
fn assert_cited(e: &Evaluated) {
    for c in e.verdict.cites() {
        assert_eq!(c.run, e.run);
        assert!(
            !c.device.is_empty()
                && c.name.as_deref().is_some_and(|n| !n.is_empty())
                && !c.table.is_empty(),
            "{c:?}"
        );
        assert!(
            c.command.as_deref().is_some_and(|x| x.starts_with("show ")),
            "{c:?}"
        );
        assert!(c.at.is_some_and(|t| t > 0) && c.seq.is_some(), "{c:?}");
        let h = c.handle.as_str();
        assert!(!h.is_empty(), "no handle: {c:?}");
        assert!(
            h.starts_with(&format!(
                "ev:{}/{}/{}/{}/",
                c.run,
                c.device,
                c.seq.unwrap(),
                c.table
            )),
            "{h}"
        );
    }
}

#[test]
fn a_vlan_missing_on_one_end_of_a_trunk_fails_trunk_ends_agree_on_dist_1_po13() {
    let run = scenario("vlan-missing-on-trunk");
    let e = one(&run, Check::TrunkEndsAgree { devices: all() });
    let Verdict::Fail { failures } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    let po13 = failures
        .iter()
        .find(|f| {
            f.device == "DIST-1" && (f.says.contains("Po13") || f.says.contains("Port-channel13"))
        })
        .unwrap_or_else(|| panic!("{failures:#?}"));
    assert!(
        po13.says.contains("VLAN 30") && po13.says.contains("ACC-3"),
        "{}",
        po13.says
    );
    // Both ends' switchport rows, and VLAN 30 on both switches.
    let at = |name: &str, table: &str| {
        po13.cites
            .iter()
            .filter(|c| c.name.as_deref() == Some(name) && c.table == table)
            .count()
    };
    assert!(
        at("DIST-1", "interface") + at("DIST-1", "trunk") > 0,
        "{:#?}",
        po13.cites
    );
    assert!(
        at("ACC-3", "interface") + at("ACC-3", "trunk") > 0,
        "{:#?}",
        po13.cites
    );
    assert!(
        at("DIST-1", "vlan") == 1 && at("ACC-3", "vlan") == 1,
        "{:#?}",
        po13.cites
    );
    assert!(
        po13.cites
            .iter()
            .any(|c| c.name.as_deref() == Some("DIST-1")
                && c.command.as_deref() == Some("show interfaces switchport")),
        "{:#?}",
        po13.cites
    );
    // Every failure is that trunk, VLAN 30, on DIST-1.
    assert!(
        failures
            .iter()
            .all(|f| f.device == "DIST-1" && f.says.contains("VLAN 30")),
        "{failures:#?}"
    );
    assert_cited(&e);
}

/// The difference between the two kinds: VLAN 30 is still defined on
/// DIST-1, and every trunk carries only VLANs its switch defines, so
/// `vlan_defined_where_carried` passes on the same fault that fails
/// `trunk_ends_agree`. One asks whether a switch knows the VLANs its trunks
/// carry; the other whether the two ends of a trunk carry the same ones.
#[test]
fn the_same_fault_passes_vlan_defined_where_carried() {
    let run = scenario("vlan-missing-on-trunk");
    let e = one(&run, Check::VlanDefinedWhereCarried { devices: all() });
    let Verdict::Pass { evidence, .. } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    // It read DIST-1's VLAN table, which still holds VLAN 30.
    let dist1 = run
        .devices
        .iter()
        .find(|d| d.device_id == "dev-dist-1")
        .unwrap();
    assert!(dist1
        .rows("vlan")
        .iter()
        .any(|r| r.get("vlan_id") == Some("30")));
    assert!(
        evidence
            .iter()
            .any(|c| c.name.as_deref() == Some("DIST-1") && c.table == "vlan"),
        "{evidence:#?}"
    );
    assert!(
        evidence.iter().any(|c| c.name.as_deref() == Some("DIST-1")
            && (c.table == "trunk" || c.table == "interface")),
        "{evidence:#?}"
    );
    assert_cited(&e);
}

#[test]
fn the_campus_as_built_passes_every_consistency_kind() {
    let run = campus();
    for check in [
        Check::TrunkEndsAgree { devices: all() },
        Check::NativeVlanAgrees { devices: all() },
        Check::VlanDefinedWhereCarried { devices: all() },
        Check::NoHalfDuplex { devices: all() },
        Check::LinkEndsAgree { devices: all() },
    ] {
        let e = one(&run, check);
        assert!(e.verdict.is_pass(), "{}: {:?}", e.kind, e.verdict);
        assert!(!e.verdict.cites().is_empty(), "{}", e.kind);
        assert_cited(&e);
    }
}

#[test]
fn a_port_forced_to_half_duplex_fails_both_duplex_kinds() {
    let run = scenario("duplex-mismatch");
    let e = one(&run, Check::NoHalfDuplex { devices: all() });
    let Verdict::Fail { failures } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    assert!(
        failures.iter().any(|f| f.device == "CORE-2"
            && (f.says.contains("Gi0/0") || f.says.contains("GigabitEthernet0/0"))),
        "{failures:#?}"
    );
    assert_cited(&e);
    let e = one(&run, Check::LinkEndsAgree { devices: all() });
    let Verdict::Fail { failures } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    let f = &failures[0];
    assert!(
        f.cites.iter().any(|c| c.name.as_deref() == Some("ACC-1"))
            && f.cites.iter().any(|c| c.name.as_deref() == Some("CORE-2")),
        "{f:#?}"
    );
    assert_cited(&e);
    // Narrowed to devices the link does not reach, it passes.
    let e = one(
        &run,
        Check::LinkEndsAgree {
            devices: vec!["DIST-1".into()],
        },
    );
    assert!(e.verdict.is_pass(), "{:?}", e.verdict);
}

#[test]
fn a_table_that_was_not_collected_is_unjudged_with_its_coverage() {
    let mut run = scenario("vlan-missing-on-trunk");
    for d in &mut run.devices {
        d.tables.remove("vlan");
        run.coverage.insert(
            (d.device_id.clone(), "vlan".into()),
            Coverage::NotRun {
                command: Some("show vlan brief".into()),
                status: "refused".into(),
                reason: Some("not allowed".into()),
            },
        );
    }
    let e = one(&run, Check::TrunkEndsAgree { devices: all() });
    let Verdict::Unjudged { reason, gaps } = &e.verdict else {
        panic!("never passed or failed without the VLANs: {:?}", e.verdict)
    };
    assert!(reason.contains("vlan not collected"), "{reason}");
    assert!(
        gaps.iter().any(|g| g.name == "DIST-1"
            && g.table == "vlan"
            && matches!(&g.coverage, Coverage::NotRun { status, .. } if status == "refused")),
        "{gaps:#?}"
    );
    let e = one(&run, Check::VlanDefinedWhereCarried { devices: all() });
    assert!(e.verdict.is_unjudged(), "{:?}", e.verdict);

    // A fact over a table no device holds: each device's state says why.
    let e = one(
        &run,
        Check::Fact {
            table: "vlan".into(),
            devices: all(),
            conditions: vec![],
            count: Count {
                op: Compare::Ge,
                n: 1,
            },
        },
    );
    let Verdict::Unjudged { gaps, .. } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    assert_eq!(gaps.len(), run.devices.len());
}

#[test]
fn every_coverage_state_reads_as_unjudged() {
    let base = campus();
    let states = [
        Coverage::RanEmpty {
            command: "show standby brief".into(),
            at: Some(1),
            at_kind: corelens_intent::AtKind::Reply,
        },
        Coverage::Failed {
            command: "show standby brief".into(),
            status: "timeout".into(),
            error: None,
        },
        Coverage::NotRun {
            command: Some("show standby brief".into()),
            status: "skipped".into(),
            reason: Some("not on this platform version".into()),
        },
        Coverage::NotPlanned,
    ];
    for state in states {
        let mut run = base.clone();
        let d = &mut run.devices[0];
        d.tables.remove("fhrp");
        run.coverage
            .insert((d.device_id.clone(), "fhrp".into()), state.clone());
        let id = d.device_id.clone();
        let e = one(
            &run,
            Check::Fact {
                table: "fhrp".into(),
                devices: vec![id],
                conditions: vec![],
                count: Count {
                    op: Compare::Eq,
                    n: 0,
                },
            },
        );
        let Verdict::Unjudged { gaps, .. } = &e.verdict else {
            panic!("{state:?}: {:?}", e.verdict)
        };
        assert_eq!(gaps[0].coverage, state);
    }
}

/// A count of trunk rows reads the trunk table itself: a switch whose
/// trunk command timed out holds its ports' switchport settings, and is
/// still a device the count could not read, never one counted as none.
#[test]
fn a_count_of_a_table_a_device_lacks_lists_it_whatever_else_it_holds() {
    let mut run = campus();
    let i = run
        .devices
        .iter()
        .position(|d| d.device_id == "dev-acc-3")
        .unwrap();
    assert!(!run.devices[i].rows("interface").is_empty());
    run.devices[i].tables.remove("trunk");
    let failed = Coverage::Failed {
        command: "show interfaces trunk".into(),
        status: "timeout".into(),
        error: None,
    };
    run.coverage
        .insert(("dev-acc-3".into(), "trunk".into()), failed.clone());
    let e = one(
        &run,
        Check::Fact {
            table: "trunk".into(),
            devices: vec!["ACC-3".into()],
            conditions: vec![],
            count: Count {
                op: Compare::Eq,
                n: 0,
            },
        },
    );
    let Verdict::Unjudged { gaps, .. } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    assert_eq!(
        (gaps[0].name.as_str(), &gaps[0].coverage),
        ("ACC-3", &failed)
    );
    let e = one(
        &run,
        Check::Fact {
            table: "trunk".into(),
            devices: all(),
            conditions: vec![],
            count: Count {
                op: Compare::Ge,
                n: 1,
            },
        },
    );
    assert!(e.verdict.is_pass(), "{:?}", e.verdict);
    assert!(
        e.not_judged
            .iter()
            .any(|g| g.name == "ACC-3" && g.table == "trunk" && g.coverage == failed),
        "{:?}",
        e.not_judged
    );
}

#[test]
fn a_fact_counts_matching_rows_and_cites_them() {
    let run = campus();
    let up = Condition {
        column: "vlan_id".into(),
        op: Match::Eq,
        value: Some("30".into()),
    };
    let e = one(
        &run,
        Check::Fact {
            table: "d_vlan".into(),
            devices: vec!["DIST-1".into(), "acc-3".into()],
            conditions: vec![up.clone()],
            count: Count {
                op: Compare::Eq,
                n: 2,
            },
        },
    );
    let Verdict::Pass { evidence, says } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    assert_eq!(evidence.len(), 2, "{evidence:#?}");
    assert!(
        says.starts_with("2 rows of vlan where vlan_id is 30"),
        "{says}"
    );
    assert_cited(&e);
    let e = one(
        &run,
        Check::Fact {
            table: "vlan".into(),
            devices: vec!["DIST-1".into()],
            conditions: vec![up],
            count: Count {
                op: Compare::Eq,
                n: 0,
            },
        },
    );
    let Verdict::Fail { failures } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    assert_eq!(failures[0].device, "DIST-1");
    assert_eq!(failures[0].cites.len(), 1);
}

#[test]
fn an_unknown_device_is_unjudged_with_the_real_names() {
    let run = campus();
    let e = one(
        &run,
        Check::NoHalfDuplex {
            devices: vec!["CORE-9".into()],
        },
    );
    let Verdict::Unjudged { reason, .. } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    assert!(
        reason.contains("CORE-9") && reason.contains("CORE-1") && reason.contains("CORE-2"),
        "{reason}"
    );
}

#[test]
fn the_document_is_versioned_json_and_an_unknown_kind_is_kept_unjudged() {
    let doc = Document::from_value(&json!({
        "version": 1,
        "assertions": [
            {"id": "t", "kind": "trunk_ends_agree"},
            {"id": "f", "name": "no shut ports on DIST-1", "kind": "fact", "table": "interface", "devices": ["DIST-1"], "where": [{"column": "admin", "op": "contains", "value": "down"}], "count": {"op": "eq", "n": 0}},
            {"id": "z", "kind": "from_a_later_build", "anything": 1},
        ]
    }))
    .unwrap();
    assert_eq!(doc.version, VERSION);
    assert_eq!(doc.assertions.len(), 3);
    // What this build knows writes back as it was read.
    let back = serde_json::to_value(&doc.assertions[..2]).unwrap();
    assert_eq!(back[0], json!({"id": "t", "kind": "trunk_ends_agree"}));
    assert_eq!(back[1]["where"][0]["op"], "contains");
    assert_eq!(
        Document::from_value(&json!({"version": 1, "assertions": back}))
            .unwrap()
            .assertions,
        doc.assertions[..2]
    );
    let out = evaluate(&campus(), &doc.assertions);
    assert!(
        out[2].verdict.is_unjudged() && out[2].kind == "from_a_later_build",
        "{:?}",
        out[2]
    );
    // A newer document is refused, and a known kind with a stray field is an error.
    assert!(Document::from_value(&json!({"version": 2, "assertions": []})).is_err());
    assert!(Document::from_value(
        &json!({"version": 1, "assertions": [{"id": "x", "kind": "no_half_duplex", "devise": []}]})
    )
    .is_err());
}

#[test]
fn a_trunk_s_port_names_its_port_channel() {
    // The finding is on DIST-1's port-channel, by whatever name the run gives it.
    let run = scenario("vlan-missing-on-trunk");
    let e = one(
        &run,
        Check::TrunkEndsAgree {
            devices: vec!["DIST-1".into()],
        },
    );
    let Verdict::Fail { failures } = &e.verdict else {
        panic!("{:?}", e.verdict)
    };
    assert!(failures.iter().any(
        |f| f.cites.iter().any(|c| c.name.as_deref() == Some("DIST-1")
            && run
                .devices
                .iter()
                .find(|d| d.device_id == c.device)
                .unwrap()
                .tables
                .get(&c.table)
                .unwrap()
                .iter()
                .any(|r| r
                    .get("name")
                    .or(r.get("interface"))
                    .is_some_and(
                        |n| canon_port(n.split('(').next().unwrap()) == canon_port("Po13")
                    )))
    ));
}
