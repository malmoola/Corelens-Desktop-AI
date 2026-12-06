//! A proposed change applied to the model of a simulated network's run:
//! VLAN 30 taken off DIST-1's bundle to ACC-3, an SVI shut where its
//! subnet is attached on one switch only and where it is attached on two,
//! a static route, and a line the model cannot represent.

mod common;

use common::*;
use corelens_impact::edits::*;
use corelens_impact::paths::{CitedPath, Flow, Origin};
use corelens_impact::sweep::{FlowVerdict, Loss, LIMITS};
use corelens_impact::{Change, Object, Touched};
use corelens_path::walk::Ending;

fn on(
    device: &str,
    block: Option<&str>,
    line: &str,
    object: Object,
    change: Change,
) -> ProposedLine {
    ProposedLine {
        block: block.map(str::to_string),
        line: line.into(),
        touched: vec![Touched {
            device: device.into(),
            object,
            change,
        }],
        ..ProposedLine::default()
    }
}

fn flows(list: &[(&str, &str)]) -> Vec<Flow> {
    list.iter()
        .map(|(f, t)| Flow::new(f, t, Origin::Proposal))
        .collect()
}

fn routers(paths: &[CitedPath]) -> Vec<Vec<String>> {
    paths
        .iter()
        .map(|p| p.hops.iter().map(|h| h.hop.device.clone()).collect())
        .collect()
}

/// Whether a path crosses `device` leaving by `port` in `vlan`, as a
/// router or as a switch on the way.
fn leaves_by(paths: &[CitedPath], device: &str, port: &str, vlan: &str) -> bool {
    paths.iter().flat_map(|p| &p.hops).any(|h| {
        h.hop.l2.iter().any(|l| {
            l.device == device
                && l.vlan.as_deref() == Some(vlan)
                && l.out_port.as_deref().is_some_and(|o| {
                    corelens_topology::ifname::key(o) == corelens_topology::ifname::key(port)
                })
        })
    })
}

fn result_of<'a>(
    c: &'a ChangeSweep,
    from: &str,
    to: &str,
) -> &'a corelens_impact::sweep::FlowSweep {
    c.flows
        .iter()
        .find(|f| f.impact.flow.from == from && f.impact.flow.to == to)
        .unwrap_or_else(|| panic!("{from} → {to}"))
}

fn po13_vlan_30() -> ProposedLine {
    on(
        "DIST-1",
        Some("interface Port-channel13"),
        "switchport trunk allowed vlan 10,20,99",
        Object::TrunkVlan {
            interface: "Port-channel13".into(),
            vlan: 30,
        },
        Change::Removed,
    )
}

#[test]
fn vlan_30_off_dist_1_po13_changes_the_vlan_30_flows_across_it_and_no_others() {
    let campus = Campus::new();
    let (run, inputs) = campus.read(&campus.net);
    let named = flows(&[
        ("10.100.0.20", "10.30.0.21"),
        ("CORE-1", "10.30.0.21"),
        ("10.10.0.101", "10.30.0.21"),
        ("10.10.0.101", "10.100.0.20"),
    ]);
    let c = change(&inputs, &run, "dist-1", &[po13_vlan_30()], &named);

    assert_eq!(c.device, "DIST-1", "named as the run names it");
    assert_eq!((c.modelled, c.lines), (1, 1));
    assert_eq!(c.summary, "1 of 1 line modelled.");
    assert_eq!(
        c.edits[0].edits,
        vec![Edit::TrunkVlanRemove {
            interface: "Port-channel13".into(),
            vlan: 30
        }]
    );
    let mut limits: Vec<String> = LIMITS.iter().map(|l| l.to_string()).collect();
    limits.push(CHANGE_LIMIT.into());
    assert_eq!(c.limits, limits);

    for (from, to) in [
        ("10.100.0.20", "10.30.0.21"),
        ("CORE-1", "10.30.0.21"),
        ("10.10.0.101", "10.30.0.21"),
    ] {
        let f = result_of(&c, from, to);
        assert!(
            leaves_by(&f.impact.before, "DIST-1", "Po13", "30"),
            "{from} → {to} did not cross Po13 in VLAN 30: {:#?}",
            f.impact.before
        );
        assert_eq!(f.result, FlowVerdict::Rerouted, "{from} → {to}");
        // Found again as the spanning tree would: by DIST-2 and ACC-3's uplink to it.
        assert!(
            !leaves_by(&f.impact.after, "DIST-1", "Po13", "30"),
            "{:#?}",
            f.impact.after
        );
        assert!(
            f.impact
                .after
                .iter()
                .all(|p| matches!(p.ending, Ending::Delivered { .. })),
            "{:#?}",
            f.impact.after
        );
        assert!(
            f.impact
                .after
                .iter()
                .flat_map(|p| &p.hops)
                .flat_map(|h| &h.hop.l2)
                .any(|l| l.device == "ACC-3"
                    && l.in_port.as_deref() == Some("TenGigabitEthernet1/1/3")),
            "{:#?}",
            f.impact.after
        );
        for h in f.impact.after.iter().flat_map(|p| &p.hops) {
            assert!(!h.cites.is_empty(), "{h:#?}");
            assert!(
                h.cites
                    .iter()
                    .all(|c| c.command.starts_with("show ")
                        && c.ran_at == ran_at(&campus, &c.device)),
                "{h:#?}"
            );
        }
        assert!(
            f.impact.warnings.iter().any(|w| w.contains("for VLAN 30")),
            "{:?}",
            f.impact.warnings
        );
    }
    // VLAN 10 to the servers never crosses Po13.
    assert_eq!(
        result_of(&c, "10.10.0.101", "10.100.0.20").result,
        FlowVerdict::Unchanged
    );
    assert!(c.prefixes.is_empty() && c.routes.is_empty() && c.down.links.is_empty());
}

#[test]
fn an_svi_shut_on_the_only_switch_with_its_subnet_leaves_flows_to_it_no_path_not_delivered() {
    let site = Campus::network("site-asa");
    let (run, inputs) = site.read(&site.net);
    let shut = on(
        "CORE-SW",
        Some("interface Vlan10"),
        "shutdown",
        Object::Interface {
            name: "Vlan10".into(),
        },
        Change::Down,
    );
    let c = change(
        &inputs,
        &run,
        "CORE-SW",
        &[shut],
        &flows(&[("FW-1", "10.50.10.21"), ("10.50.20.21", "10.50.10.21")]),
    );
    assert_eq!(c.summary, "1 of 1 line modelled.");
    assert_eq!(c.down.links.len(), 1);
    for f in &c.flows {
        assert!(
            f.impact
                .before
                .iter()
                .any(|p| matches!(p.ending, Ending::Delivered { .. })),
            "{:#?}",
            f.impact.before
        );
        assert_eq!(
            f.result,
            FlowVerdict::NoPathInCollectedRoutes,
            "{} → {}: {:#?}",
            f.impact.flow.from,
            f.impact.flow.to,
            f.impact.after
        );
        assert!(
            !f.impact
                .after
                .iter()
                .any(|p| matches!(p.ending, Ending::Delivered { .. })),
            "{:#?}",
            f.impact.after
        );
    }
    // The subnet is lost where it was attached, cited by the reply it was read from.
    let lost = c
        .prefixes
        .iter()
        .find(|p| p.device == "CORE-SW" && p.prefix == "10.50.10.0/24")
        .unwrap_or_else(|| panic!("{:#?}", c.prefixes));
    assert_eq!(lost.loss, Loss::ConnectedDown);
    assert!(
        lost.cites
            .iter()
            .any(|c| c.device == "CORE-SW" && c.command.starts_with("show ")),
        "{lost:?}"
    );
}

#[test]
fn an_svi_shut_where_its_subnet_is_on_two_switches_is_never_delivered_by_the_shut_one() {
    let campus = Campus::new();
    let (run, inputs) = campus.read(&campus.net);
    let shut = on(
        "DIST-1",
        Some("interface Vlan30"),
        "shutdown",
        Object::Interface {
            name: "Vlan30".into(),
        },
        Change::Down,
    );
    let c = change(
        &inputs,
        &run,
        "DIST-1",
        &[shut],
        &flows(&[("CORE-1", "10.30.0.21"), ("10.30.0.21", "10.100.0.20")]),
    );
    for f in &c.flows {
        assert_ne!(
            f.result,
            FlowVerdict::Unchanged,
            "{} → {}",
            f.impact.flow.from,
            f.impact.flow.to
        );
        // Delivered, where it is, by another router: never by DIST-1, whose
        // way onto the subnet is shut.
        for p in f
            .impact
            .after
            .iter()
            .filter(|p| matches!(p.ending, Ending::Delivered { .. }))
        {
            assert_ne!(
                p.hops.last().map(|h| h.hop.device.as_str()),
                Some("DIST-1"),
                "{:#?}",
                f.impact.after
            );
        }
    }
    // The host's own gateway moves to DIST-2.
    let from_host = result_of(&c, "10.30.0.21", "10.100.0.20");
    assert!(
        routers(&from_host.impact.after)
            .iter()
            .all(|r| r.first().map(String::as_str) == Some("DIST-2")),
        "{:#?}",
        from_host.impact.after
    );
    assert!(
        c.prefixes.iter().any(|p| p.device == "DIST-1"
            && p.prefix == "10.30.0.0/24"
            && p.loss == Loss::ConnectedDown),
        "{:#?}",
        c.prefixes
    );
}

#[test]
fn a_routing_process_is_not_modelled_and_nothing_is_said_unchanged() {
    let campus = Campus::new();
    let (run, inputs) = campus.read(&campus.net);
    let bgp = on(
        "DIST-1",
        None,
        "router bgp 65000",
        Object::RoutingProcess {
            proto: "bgp".into(),
            id: Some("65000".into()),
        },
        Change::Changed,
    );
    let c = change(
        &inputs,
        &run,
        "DIST-1",
        &[bgp],
        &flows(&[("10.10.0.101", "10.100.0.20")]),
    );
    assert_eq!((c.modelled, c.lines), (0, 1));
    assert_eq!(c.summary, "0 of 1 line modelled; the rest not shown.");
    assert!(matches!(&c.edits[0].edits[..], [Edit::Unknown { .. }]) && !c.edits[0].modelled);
    for f in &c.flows {
        assert!(
            matches!(&f.result, FlowVerdict::Unjudged { reason } if reason.contains("0 of 1")),
            "{:?}",
            f.result
        );
    }
    // A line the mapping could not read at all is not modelled either.
    let c = change(
        &inputs,
        &run,
        "DIST-1",
        &[ProposedLine {
            line: "banner motd x".into(),
            ..ProposedLine::default()
        }],
        &[],
    );
    assert_eq!(c.summary, "0 of 1 line modelled; the rest not shown.");
}

#[test]
fn a_static_route_added_is_followed_and_cited_as_proposed() {
    let campus = Campus::new();
    let (run, inputs) = campus.read(&campus.net);
    let line = "ip route 10.100.0.20 255.255.255.255 10.0.1.6";
    let add = on(
        "DIST-1",
        None,
        line,
        Object::Route {
            vrf: String::new(),
            prefix: "10.100.0.20".into(),
            mask: 32,
        },
        Change::Changed,
    );
    let c = change(
        &inputs,
        &run,
        "DIST-1",
        &[add],
        &flows(&[("DIST-1", "10.100.0.20")]),
    );
    assert_eq!(c.summary, "1 of 1 line modelled.");
    assert_eq!(c.routes.len(), 1, "{:#?}", c.routes);
    let r = &c.routes[0];
    assert_eq!(
        (r.prefix.as_str(), r.change),
        ("10.100.0.20/32", RouteMove::Added)
    );
    assert_eq!(r.cites[0].command, format!("{PROPOSED}{line}"));
    let f = &c.flows[0];
    assert_ne!(f.result, FlowVerdict::Unchanged);
    let first = f
        .impact
        .after
        .iter()
        .map(|p| &p.hops[0])
        .collect::<Vec<_>>();
    assert!(
        first
            .iter()
            .all(|h| h.hop.next_hop.as_deref() == Some("10.0.1.6")),
        "{first:#?}"
    );
    assert!(
        first.iter().all(|h| h
            .cites
            .iter()
            .any(|c| c.command == format!("{PROPOSED}{line}") && c.ran_at == 0)),
        "{first:#?}"
    );

    // A static route the device does not hold cannot be removed.
    let gone = on(
        "DIST-1",
        None,
        line,
        Object::Route {
            vrf: String::new(),
            prefix: "10.100.0.20".into(),
            mask: 32,
        },
        Change::Removed,
    );
    let c = change(&inputs, &run, "DIST-1", &[gone], &[]);
    assert_eq!(c.summary, "0 of 1 line modelled; the rest not shown.");
    assert!(
        matches!(&c.edits[0].edits[..], [Edit::Unknown { reason }] if reason.contains("no static route")),
        "{:?}",
        c.edits
    );
}

#[test]
fn the_same_change_over_the_same_run_says_the_same_and_changes_nothing_collected() {
    let campus = Campus::new();
    let (run, inputs) = campus.read(&campus.net);
    let named = flows(&[("CORE-1", "10.30.0.21")]);
    let once = change(&inputs, &run, "DIST-1", &[po13_vlan_30()], &named);
    let again = change(&inputs, &run, "DIST-1", &[po13_vlan_30()], &named);
    assert_eq!(
        serde_json::to_value(&once).unwrap(),
        serde_json::to_value(&again).unwrap()
    );
    // The run's own rows are left as collected.
    let (fresh, _) = campus.read(&campus.net);
    let trunk = |r: &corelens_impact::Run| {
        r.device("DIST-1")
            .unwrap()
            .rows("trunk")
            .iter()
            .map(|c| c.row.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(trunk(&run), trunk(&fresh));
}

/// A flow the modelled lines leave delivered, by another way or as
/// before, is not judged while a line was not modelled: the line left out
/// (here an access list bound on the way) may drop it.
#[test]
fn a_flow_still_delivered_is_not_judged_while_a_line_was_not_modelled() {
    let campus = Campus::new();
    let (run, inputs) = campus.read(&campus.net);
    let line = "ip route 10.100.0.20 255.255.255.255 10.0.1.6";
    let add = on(
        "DIST-1",
        None,
        line,
        Object::Route {
            vrf: String::new(),
            prefix: "10.100.0.20".into(),
            mask: 32,
        },
        Change::Changed,
    );
    let acl = on(
        "DIST-1",
        Some("interface Vlan30"),
        "ip access-group BLOCK out",
        Object::Acl {
            name: "BLOCK".into(),
        },
        Change::Changed,
    );
    let named = flows(&[("DIST-1", "10.100.0.20")]);
    // With the route alone the flow is judged.
    let alone = change(&inputs, &run, "DIST-1", std::slice::from_ref(&add), &named);
    assert!(
        matches!(
            alone.flows[0].result,
            FlowVerdict::Rerouted | FlowVerdict::EcmpNarrowed | FlowVerdict::NatChanged
        ),
        "{:?}",
        alone.flows[0].result
    );
    let c = change(&inputs, &run, "DIST-1", &[add, acl], &named);
    assert_eq!((c.modelled, c.lines), (1, 2));
    let f = &c.flows[0];
    assert!(
        f.impact
            .after
            .iter()
            .any(|p| matches!(p.ending, Ending::Delivered { .. })),
        "{:#?}",
        f.impact.after
    );
    assert!(
        matches!(&f.result, FlowVerdict::Unjudged { reason } if reason.contains("1 of 2")),
        "{:?}",
        f.result
    );
}
