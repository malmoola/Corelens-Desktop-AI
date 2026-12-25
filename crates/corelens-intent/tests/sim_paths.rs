//! The path kinds over a collection run of the simulated site behind an
//! ASA: FW-1 between the user VLANs routed on CORE-SW and the DMZ web
//! server 172.20.50.10.

mod common;

use common::{collect, network};
use corelens_intent::{
    evaluate, evaluate_with, Assertion, Check, Endpoint, Evaluated, Run, Stands, Verdict, Via,
    WhatIf, HOSTS_PER_PREFIX,
};
use serde_json::json;

fn site() -> Run {
    collect(&network("site-asa"), "col-site")
}

fn one(run: &Run, check: Check, what_if: &WhatIf) -> Evaluated {
    evaluate_with(
        run,
        &[Assertion {
            id: "p1".into(),
            name: None,
            check,
        }],
        what_if,
    )
    .remove(0)
}

fn only_through(from: Endpoint, to: Endpoint, via: Via) -> Check {
    Check::OnlyThrough {
        from,
        to,
        vrf: None,
        protocol: None,
        port: None,
        via,
    }
}

fn web() -> Endpoint {
    Endpoint::Address("172.20.50.10".into())
}

fn fw1() -> Via {
    Via::Device("FW-1".into())
}

fn fw1_down() -> WhatIf {
    WhatIf {
        down_devices: vec!["FW-1".into()],
        down_links: Vec::new(),
    }
}

/// Every cite names the run, the device, the command and the time.
fn assert_cited(e: &Evaluated) {
    let cites = e.verdict.cites();
    assert!(!cites.is_empty(), "{:?}", e.verdict);
    for c in cites {
        assert_eq!(c.run, e.run);
        assert!(
            c.command.as_deref().is_some_and(|x| x.starts_with("show "))
                && c.at.is_some_and(|t| t > 0)
                && !c.handle.is_empty(),
            "{c:?}"
        );
    }
}

#[test]
fn vlan_10_reaches_the_dmz_web_server_only_through_fw_1() {
    let run = site();
    let e = one(
        &run,
        only_through(Endpoint::Vlan(10), web(), fw1()),
        &WhatIf::default(),
    );
    let Verdict::Pass { says, evidence } = &e.verdict else {
        panic!("{:#?}", e)
    };
    // VLAN 10 is its SVI on CORE-SW and the first three hosts CORE-SW's ARP
    // table places in 10.50.10.0/24; each is listed, and the pass says so.
    let from: Vec<(&str, Stands)> = e
        .representatives
        .iter()
        .filter(|r| r.stands_for == "VLAN 10")
        .map(|r| (r.target.as_str(), r.what))
        .collect();
    assert_eq!(
        from,
        vec![
            ("10.50.10.1", Stands::Svi),
            ("10.50.10.21", Stands::Host),
            ("10.50.10.22", Stands::Host),
            ("10.50.10.23", Stands::Host)
        ]
    );
    assert_eq!(
        e.representatives
            .iter()
            .filter(|r| r.what == Stands::Host)
            .count(),
        HOSTS_PER_PREFIX
    );
    assert!(
        e.representatives
            .iter()
            .filter(|r| r.stands_for == "VLAN 10")
            .all(|r| r.device.as_deref() == Some("CORE-SW") && !r.cites.is_empty()),
        "{:#?}",
        e.representatives
    );
    assert!(says.starts_with("Passed for 10.50.10.1 (CORE-SW Vlan10), 10.50.10.21 (ARP on CORE-SW Vlan10), 10.50.10.22 (ARP on CORE-SW Vlan10), 10.50.10.23 (ARP on CORE-SW Vlan10) to 172.20.50.10"), "{says}");
    assert!(says.contains("crosses FW-1"), "{says}");
    // The routes followed on both devices.
    assert!(
        evidence
            .iter()
            .any(|c| c.name.as_deref() == Some("CORE-SW")
                && c.command.as_deref() == Some("show ip cef")),
        "{evidence:#?}"
    );
    assert!(
        evidence.iter().any(|c| c.name.as_deref() == Some("FW-1")),
        "{evidence:#?}"
    );
    assert!(
        e.notes.iter().any(|n| n.contains("at most 3 hosts")),
        "{:?}",
        e.notes
    );
    assert_cited(&e);
    // The same by the zone it leaves FW-1 into.
    let e = one(
        &run,
        only_through(
            Endpoint::Prefix("10.50.10.0/24".into()),
            web(),
            Via::Zone("dmz".into()),
        ),
        &WhatIf::default(),
    );
    assert!(e.verdict.is_pass(), "{:?}", e.verdict);
}

#[test]
fn with_fw_1_marked_down_no_branch_is_delivered_and_it_is_unjudged() {
    let run = site();
    let e = one(
        &run,
        only_through(Endpoint::Vlan(10), web(), fw1()),
        &fw1_down(),
    );
    let Verdict::Unjudged { reason, .. } = &e.verdict else {
        panic!("{:#?}", e.verdict)
    };
    assert!(
        reason
            .to_lowercase()
            .contains("no branch delivered in the collected routes"),
        "{reason}"
    );
    assert!(
        e.notes
            .iter()
            .any(|n| n.contains("approximates how the network would reconverge")),
        "{:?}",
        e.notes
    );
    // Isolated it then is, as far as the collected routes go, and says so.
    let e = one(
        &run,
        Check::Isolated {
            from: Endpoint::Vlan(10),
            to: web(),
            vrf: None,
            protocol: None,
            port: None,
        },
        &fw1_down(),
    );
    let Verdict::Pass { says, .. } = &e.verdict else {
        panic!("{:#?}", e.verdict)
    };
    assert!(
        says.contains("No path in the collected routes; a routing protocol may find one."),
        "{says}"
    );
}

#[test]
fn vlan_10_to_vlan_20_avoids_fw_1_and_fails_naming_the_core_sw_path() {
    let run = site();
    let e = one(
        &run,
        only_through(Endpoint::Vlan(10), Endpoint::Vlan(20), fw1()),
        &WhatIf::default(),
    );
    let Verdict::Fail { failures } = &e.verdict else {
        panic!("{:#?}", e.verdict)
    };
    assert!(
        failures.iter().all(|f| f.device == "CORE-SW"
            && f.says.contains("by CORE-SW")
            && f.says.ends_with("without crossing FW-1.")),
        "{failures:#?}"
    );
    let host = failures.iter().find(|f| f.says.starts_with("10.50.10.21 (ARP on CORE-SW Vlan10) → 10.50.20.21 (ARP on CORE-SW Vlan20) by CORE-SW")).unwrap_or_else(|| panic!("{failures:#?}"));
    assert!(
        host.cites
            .iter()
            .any(|c| c.name.as_deref() == Some("CORE-SW") && c.table == "fib"),
        "{:#?}",
        host.cites
    );
    // Delivered to CORE-SW's own VLAN 20 address cites the row that says it holds it.
    let own = failures
        .iter()
        .find(|f| f.says.contains("→ 10.50.20.1 (CORE-SW Vlan20)"))
        .unwrap();
    assert!(
        own.cites.iter().any(|c| c.table == "ip_address"),
        "{:#?}",
        own.cites
    );
    assert_cited(&e);
    // Reachable it is; isolated it is not.
    let flow = |isolated: bool| {
        if isolated {
            Check::Isolated {
                from: Endpoint::Vlan(10),
                to: Endpoint::Vlan(20),
                vrf: None,
                protocol: None,
                port: None,
            }
        } else {
            Check::Reachable {
                from: Endpoint::Vlan(10),
                to: Endpoint::Vlan(20),
                vrf: None,
                protocol: None,
                port: None,
            }
        }
    };
    assert!(one(&run, flow(false), &WhatIf::default()).verdict.is_pass());
    assert!(one(&run, flow(true), &WhatIf::default()).verdict.is_fail());
}

#[test]
fn a_vlan_with_no_svi_is_unjudged() {
    let run = site();
    // VLAN 1's SVI has no address; VLAN 30 is not in the run at all.
    for v in [1, 30] {
        let e = one(
            &run,
            only_through(Endpoint::Vlan(v), web(), fw1()),
            &WhatIf::default(),
        );
        let Verdict::Unjudged { reason, .. } = &e.verdict else {
            panic!("VLAN {v}: {:#?}", e.verdict)
        };
        assert_eq!(
            reason,
            &format!(
                "VLAN {v} has no SVI with an address in the run of 2026-01-01 00:00:00 UTC, so nothing stands for it."
            )
        );
    }
}

#[test]
fn reachable_follows_what_the_firewall_allows() {
    let run = site();
    let flow = |port: Option<u16>| Check::Reachable {
        from: Endpoint::Vlan(10),
        to: web(),
        vrf: None,
        protocol: port.map(|_| "tcp".to_string()),
        port,
    };
    // The inside access list allows only HTTPS to the web server.
    assert!(one(&run, flow(Some(443)), &WhatIf::default())
        .verdict
        .is_pass());
    let e = one(&run, flow(Some(22)), &WhatIf::default());
    let Verdict::Fail { failures } = &e.verdict else {
        panic!("{:#?}", e.verdict)
    };
    assert!(
        failures
            .iter()
            .all(|f| f.device == "FW-1" && f.says.contains("denied at FW-1")),
        "{failures:#?}"
    );
    assert_cited(&e);
    // With no port given, the firewall's decision is not known.
    let e = one(&run, flow(None), &WhatIf::default());
    let Verdict::Unjudged { reason, .. } = &e.verdict else {
        panic!("{:#?}", e.verdict)
    };
    assert!(reason.contains("FW-1 decides"), "{reason}");
    // With FW-1 down the drop is the collected routes', and says so.
    let e = one(&run, flow(Some(443)), &fw1_down());
    let Verdict::Fail { failures } = &e.verdict else {
        panic!("{:#?}", e.verdict)
    };
    assert!(
        failures[0].says.contains("a routing protocol may find one"),
        "{}",
        failures[0].says
    );
}

#[test]
fn an_unknown_name_is_unjudged_with_the_real_ones() {
    let run = site();
    let e = one(
        &run,
        only_through(Endpoint::Device("CORE-9".into()), web(), fw1()),
        &WhatIf::default(),
    );
    assert!(
        matches!(&e.verdict, Verdict::Unjudged { reason, .. } if reason.contains("CORE-9") && reason.contains("CORE-SW")),
        "{:?}",
        e.verdict
    );
    let e = one(
        &run,
        only_through(Endpoint::Vlan(10), web(), Via::Device("FW-9".into())),
        &WhatIf::default(),
    );
    assert!(
        matches!(&e.verdict, Verdict::Unjudged { reason, .. } if reason.contains("FW-9") && reason.contains("FW-1")),
        "{:?}",
        e.verdict
    );
    let e = one(
        &run,
        only_through(Endpoint::Prefix("10.99.0.0/16".into()), web(), fw1()),
        &WhatIf::default(),
    );
    assert!(e.verdict.is_unjudged(), "{:?}", e.verdict);
}

#[test]
fn path_kinds_are_written_in_the_document() {
    let doc = corelens_intent::Document::from_value(&json!({
        "version": 1,
        "assertions": [
            {"id": "w", "kind": "only_through", "from": {"vlan": 10}, "to": {"address": "172.20.50.10"}, "via": {"device": "FW-1"}},
            {"id": "r", "kind": "reachable", "from": {"device": "CORE-SW"}, "to": {"prefix": "172.20.50.0/24"}, "protocol": "tcp", "port": 443},
        ]
    }))
    .unwrap();
    assert_eq!(
        doc.assertions[0].check,
        only_through(Endpoint::Vlan(10), web(), fw1())
    );
    assert_eq!(
        serde_json::to_value(&doc.assertions[1]).unwrap()["to"],
        json!({"prefix": "172.20.50.0/24"})
    );
    let out = evaluate(&site(), &doc.assertions);
    assert!(out[0].verdict.is_pass(), "{:?}", out[0].verdict);
    assert_eq!(out[1].representatives[0].target, "CORE-SW");
}
