//! A failure swept over runs of the simulated networks: a distribution
//! switch of the campus down, where every access layer is dual-homed, and
//! one link of a chain of switches with no routing table at all, where
//! what is behind the link is all that loses its way.

mod common;

use std::collections::BTreeSet;
use std::net::IpAddr;

use common::*;
use corelens_impact::paths::*;
use corelens_impact::sweep::*;
use corelens_impact::Run;
use corelens_path::walk::{DownLink, Ending};
use corelens_path::Net;

fn read(campus: &Campus) -> (Run, Net) {
    let (run, inputs) = campus.read(&campus.net);
    let net = Net::build(&inputs, &corelens_topology::build(&inputs));
    (run, net)
}

/// The chain of four switches, read as the campus is.
fn chain() -> Campus {
    let mut c = Campus::new();
    c.net = corelens_sim::Network::load(repo().join("crates/corelens-sim/networks/chain-quiet"))
        .unwrap();
    c
}

fn host_prefix(net: &Net, device: &str) -> BTreeSet<String> {
    let b = &net.boxes[net.find_box(device).unwrap()];
    b.addrs.iter().map(|a| format!("{}/32", a.ip)).collect()
}

/// Every prefix is cited, and every cite is a command sent to a device of
/// the run, at the time that device answered.
fn assert_cited(campus: &Campus, s: &Sweep) {
    for p in &s.prefixes {
        assert!(!p.cites.is_empty(), "{p:?}");
        assert!(p.cites.iter().any(|c| c.device == p.device), "{p:?}");
        for c in &p.cites {
            assert!(c.command.starts_with("show "), "{c:?}");
            assert_eq!(c.ran_at, ran_at(campus, &c.device), "{c:?}");
        }
    }
}

fn dist_1_flows() -> Vec<Flow> {
    flows_of_interest(
        &[],
        &[
            Flow::new("10.10.0.101", "10.100.0.20", Origin::DiagnoseScope),
            Flow::new("10.30.0.21", "10.100.0.20", Origin::DiagnoseScope),
            Flow::new("DIST-2", "10.10.0.101", Origin::DiagnoseScope),
            Flow::new("CORE-1", "10.10.0.101", Origin::DiagnoseScope),
        ],
        &[Flow::new("CORE-2", "10.30.0.21", Origin::CheckTarget)],
    )
}

#[test]
fn with_dist_1_down_its_flows_go_by_dist_2_and_no_dual_homed_prefix_is_without_a_path() {
    let campus = Campus::new();
    let (run, net) = read(&campus);
    let s = sweep(
        &net,
        &run,
        &Down {
            devices: vec!["DIST-1".into()],
            ..Down::default()
        },
        &dist_1_flows(),
    );

    // Every flow crossed DIST-1 and still arrives, by DIST-2 and never DIST-1.
    assert_eq!(s.flows.len(), 5);
    for f in &s.flows {
        let crosses = |paths: &[CitedPath], d: &str| {
            paths
                .iter()
                .flat_map(|p| &p.hops)
                .any(|h| h.hop.device == d || h.hop.l2.iter().any(|l| l.device == d))
        };
        assert!(
            crosses(&f.impact.before, "DIST-1"),
            "{} → {} did not cross DIST-1: {:#?}",
            f.impact.flow.from,
            f.impact.flow.to,
            f.impact.before
        );
        assert!(
            matches!(f.result, FlowVerdict::Rerouted | FlowVerdict::EcmpNarrowed),
            "{} → {}: {:?}",
            f.impact.flow.from,
            f.impact.flow.to,
            f.result
        );
        assert!(
            f.impact
                .after
                .iter()
                .all(|p| matches!(p.ending, Ending::Delivered { .. })),
            "{:#?}",
            f.impact.after
        );
        assert!(crosses(&f.impact.after, "DIST-2"), "{:#?}", f.impact.after);
        assert!(!crosses(&f.impact.after, "DIST-1"), "{:#?}", f.impact.after);
        for h in f.impact.after.iter().flat_map(|p| &p.hops) {
            assert!(!h.cites.is_empty(), "{h:#?}");
        }
    }
    // A host whose active gateway is down is taken up by the other member
    // of its FHRP group, and the trace says so.
    let host = &s.flows[0];
    assert_eq!(host.impact.after[0].hops[0].hop.device, "DIST-2");
    assert!(
        host.impact
            .warnings
            .iter()
            .any(|w| w.contains("taken to become active")),
        "{:?}",
        host.impact.warnings
    );

    // No access VLAN and not the server network loses its way anywhere:
    // each is dual-homed. What goes is DIST-1's own: its loopback, the
    // links to it, and its addresses in each VLAN.
    let dual_homed = [
        "10.10.0.0/24",
        "10.20.0.0/24",
        "10.30.0.0/24",
        "10.100.0.0/24",
    ];
    assert!(!s.prefixes.is_empty());
    for p in &s.prefixes {
        assert!(!dual_homed.contains(&p.prefix.as_str()), "{p:?}");
        assert_ne!(
            p.device, "DIST-1",
            "a device marked down holds nothing: {p:?}"
        );
        match p.loss {
            Loss::BehindCut => assert!(host_prefix(&net, "DIST-1").contains(&p.prefix), "{p:?}"),
            Loss::NoNextHop | Loss::ConnectedDown => assert_eq!(
                (p.cites[0].device.as_str(), p.cites[0].command.as_str()),
                (p.device.as_str(), "show ip route"),
                "{p:?}"
            ),
        }
    }
    let lost: BTreeSet<(&str, &str, Loss)> = s
        .prefixes
        .iter()
        .filter(|p| p.loss != Loss::BehindCut)
        .map(|p| (p.device.as_str(), p.prefix.as_str(), p.loss))
        .collect();
    assert!(
        lost.contains(&("CORE-1", "10.0.0.11/32", Loss::NoNextHop)),
        "{lost:?}"
    );
    assert!(
        lost.contains(&("CORE-2", "10.0.0.11/32", Loss::NoNextHop)),
        "{lost:?}"
    );
    assert!(
        lost.iter()
            .any(|(d, _, l)| *d == "CORE-1" && *l == Loss::ConnectedDown),
        "{lost:?}"
    );
    assert_cited(&campus, &s);

    // The limits come with it.
    let v = serde_json::to_value(&s).unwrap();
    assert_eq!(v["limits"], serde_json::json!(LIMITS));
}

#[test]
fn with_nothing_down_nothing_is_lost_and_no_flow_changes() {
    let campus = Campus::new();
    let (run, net) = read(&campus);
    let s = sweep(&net, &run, &Down::default(), &dist_1_flows());
    assert!(s.prefixes.is_empty(), "{:?}", s.prefixes);
    assert!(
        s.flows.iter().all(|f| f.result == FlowVerdict::Unchanged),
        "{:?}",
        s.flows.iter().map(|f| &f.result).collect::<Vec<_>>()
    );
    assert_eq!(s.limits.len(), 4);
}

#[test]
fn a_flow_the_run_cannot_trace_is_not_judged_and_says_why() {
    let mut campus = Campus::new();
    // The access switches hold no routing table and say which gateway they
    // are set with. The simulator rewrites a switch's own address, so the
    // gateway is on no subnet of it and only its own ARP table says how it
    // is reached. Without that entry, how ACC-3 sends its packet is not known.
    let acc_3 = campus
        .net
        .devices
        .iter_mut()
        .find(|d| d.spec.name == "ACC-3")
        .unwrap();
    let arp = acc_3
        .replies
        .get_mut(&corelens_sim::network::slug("show ip arp"))
        .unwrap();
    assert!(arp.contains("10.255.1.254"));
    *arp = arp
        .lines()
        .filter(|l| !l.contains("10.255.1.254"))
        .collect::<Vec<_>>()
        .join("\n");
    let (run, net) = read(&campus);
    let s = sweep(
        &net,
        &run,
        &Down {
            devices: vec!["DIST-1".into()],
            ..Down::default()
        },
        &[Flow::new("ACC-3", "10.100.0.20", Origin::CheckTarget)],
    );
    assert!(
        matches!(&s.flows[0].result, FlowVerdict::Unjudged { reason } if reason.contains("routing table")),
        "{:?}",
        s.flows[0].result
    );
}

#[test]
fn an_access_switchs_own_flow_is_followed_by_its_gateway_and_judged() {
    let campus = Campus::new();
    let (run, net) = read(&campus);
    // ACC-3 does not route: its packet goes to the gateway its ARP table
    // holds on VLAN 99, the HSRP address DIST-2 is active for.
    let s = sweep(
        &net,
        &run,
        &Down {
            devices: vec!["DIST-1".into()],
            ..Down::default()
        },
        &[Flow::new("ACC-3", "10.100.0.20", Origin::CheckTarget)],
    );
    let f = &s.flows[0];
    assert!(
        !matches!(f.result, FlowVerdict::Unjudged { .. }),
        "{:?}",
        f.result
    );
    for p in f.impact.before.iter().chain(&f.impact.after) {
        assert!(matches!(p.ending, Ending::Delivered { .. }), "{p:?}");
        assert_eq!(p.hops[0].hop.device, "ACC-3");
        assert_eq!(p.hops[0].hop.next_hop.as_deref(), Some("10.255.1.254"));
        assert_eq!(p.hops[1].hop.device, "DIST-2");
    }
    assert!(f
        .impact
        .after
        .iter()
        .flat_map(|p| &p.hops)
        .all(|h| h.hop.device != "DIST-1" && h.hop.l2.iter().all(|l| l.device != "DIST-1")));
}

#[test]
fn one_link_of_the_chain_down_lists_exactly_the_addresses_behind_it() {
    let campus = chain();
    let (run, net) = read(&campus);
    // No routing table anywhere: what is lost is found at layer 2 alone.
    assert!(net
        .boxes
        .iter()
        .all(|b| b.routes.is_empty() && b.fib.is_empty()));
    for (port, behind) in [("Gi1/0/1", "SW-3"), ("Gi1/0/2", "SW-4")] {
        let s = sweep(
            &net,
            &run,
            &Down {
                links: vec![DownLink {
                    device: "SW-2".into(),
                    interface: port.into(),
                }],
                ..Down::default()
            },
            &[],
        );
        let behind_ip = host_prefix(&net, behind);
        for b in &net.boxes {
            let lost: BTreeSet<String> = s
                .prefixes
                .iter()
                .filter(|p| p.device == b.name)
                .map(|p| p.prefix.clone())
                .collect();
            let want: BTreeSet<String> = if b.name == behind {
                net.boxes
                    .iter()
                    .filter(|o| o.name != behind)
                    .flat_map(|o| host_prefix(&net, &o.name))
                    .filter(|p| !p.starts_with("10.12.10."))
                    .collect()
            } else {
                behind_ip.clone()
            };
            assert_eq!(lost, want, "SW-2 {port} down, as {} sees it", b.name);
        }
        assert!(
            s.prefixes
                .iter()
                .all(|p| p.loss == Loss::BehindCut && p.vlan.as_deref() == Some("99")),
            "{:?}",
            s.prefixes
        );
        // Each is cited by both addresses and by the MAC tables of the
        // switches between them.
        for p in &s.prefixes {
            assert!(
                p.cites
                    .iter()
                    .any(|c| c.command == "show ip interface brief" && c.device == p.device),
                "{p:?}"
            );
            assert!(
                p.cites
                    .iter()
                    .any(|c| c.command == "show mac address-table" && c.device == "SW-2"),
                "{p:?}"
            );
        }
        assert_cited(&campus, &s);
    }
    // The same link marked at its far end says the same.
    let near = sweep(
        &net,
        &run,
        &Down {
            links: vec![DownLink {
                device: "SW-2".into(),
                interface: "Gi1/0/1".into(),
            }],
            ..Down::default()
        },
        &[],
    );
    let far = sweep(
        &net,
        &run,
        &Down {
            links: vec![DownLink {
                device: "SW-3".into(),
                interface: "Gi1/0/48".into(),
            }],
            ..Down::default()
        },
        &[],
    );
    assert_eq!(near.prefixes, far.prefixes);
    let ip: IpAddr = "127.39.1.3".parse().unwrap();
    assert!(near.prefixes.iter().any(|p| p.prefix == format!("{ip}/32")));
}

#[test]
fn the_same_failure_over_the_same_run_says_the_same() {
    let campus = Campus::new();
    let down = Down {
        devices: vec!["DIST-1".into()],
        links: vec![DownLink {
            device: "CORE-2".into(),
            interface: "Twe1/0/2".into(),
        }],
        ..Down::default()
    };
    let once = {
        let (run, net) = read(&campus);
        serde_json::to_string(&sweep(&net, &run, &down, &dist_1_flows())).unwrap()
    };
    let again = {
        let (run, net) = read(&campus);
        serde_json::to_string(&sweep(&net, &run, &down, &dist_1_flows())).unwrap()
    };
    assert_eq!(once, again);
    assert!(once.contains("\"limits\""));
}

// ------------------------------------------------- the campus's FHRP groups

fn dist_1_down() -> Down {
    Down {
        devices: vec!["DIST-1".into()],
        ..Down::default()
    }
}

fn host_flow() -> [Flow; 1] {
    [Flow::new(
        "10.10.0.101",
        "10.100.0.20",
        Origin::DiagnoseScope,
    )]
}

/// The campus with one device's reply to `cmd` rewritten.
fn edited(campus: &mut Campus, device: &str, cmd: &str, edit: impl Fn(&str) -> String) {
    let d = campus
        .net
        .devices
        .iter_mut()
        .find(|d| d.spec.name == device)
        .unwrap();
    let key = corelens_sim::network::slug(cmd);
    let was = d.replies.get(&key).cloned().unwrap_or_default();
    d.replies.insert(key, edit(&was));
}

/// DIST-1 is VLAN 10's active HSRP router; down, DIST-2 takes over as the
/// standby, and the first hop cites both members' `show standby brief`
/// replies, as the warning names them.
#[test]
fn the_host_whose_active_router_is_down_cites_the_fhrp_replies_it_moved_by() {
    let campus = Campus::new();
    let (run, net) = read(&campus);
    let s = sweep(&net, &run, &dist_1_down(), &host_flow());
    let f = &s.flows[0].impact;
    let first = &f.after[0].hops[0];
    assert_eq!(first.hop.device, "DIST-2");
    for d in ["DIST-1", "DIST-2"] {
        let cite = corelens_impact::Cite {
            device: d.into(),
            command: "show standby brief".into(),
            ran_at: ran_at(&campus, d),
        };
        assert!(first.cites.contains(&cite), "{:?}", first.cites);
    }
    let w = f
        .warnings
        .iter()
        .find(|w| w.contains("taken to become active"))
        .unwrap_or_else(|| panic!("{:?}", f.warnings));
    assert!(
        w.contains("10.10.0.1 (HSRP group 10)")
            && w.contains("standby router")
            && w.contains("DIST-1 `")
            && w.contains("DIST-2 `"),
        "{w}"
    );
}

/// DIST-2 out of VLAN 10's group in the run itself (Init): with DIST-1
/// down no member is left, so the host's flow stops, and says why.
#[test]
fn with_no_member_of_the_group_left_the_hosts_flow_stops() {
    let mut campus = Campus::new();
    edited(&mut campus, "DIST-2", "show standby brief", |r| {
        r.replace(
            "Vl10        10   100 P Standby 10.10.0.2       local ",
            "Vl10        10   100 P Init    unknown         unknown",
        )
    });
    let (run, net) = read(&campus);
    let s = sweep(&net, &run, &dist_1_down(), &host_flow());
    let f = &s.flows[0];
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
        "{:#?}",
        f.impact.after
    );
    assert!(
        f.impact
            .warnings
            .iter()
            .any(|w| w.contains("no member of the group is left")),
        "{:?}",
        f.impact.warnings
    );
}

/// VLAN 10 by GLBP instead: both distribution switches forward for it,
/// and with DIST-1 down DIST-2 takes over its forwarder.
#[test]
fn a_glbp_vlan_starts_at_every_forwarder_and_one_left_takes_the_other_over() {
    let mut campus = Campus::new();
    let header =
        "Interface   Grp  Fwd Pri State    Address         Active router   Standby router\n";
    for (d, glbp) in [
        ("DIST-1", "Vl10        10   -   110 Active   10.10.0.1       local           10.10.0.3\nVl10        10   1   -   Active   0007.b400.0a01  local           -\nVl10        10   2   -   Listen   0007.b400.0a02  10.10.0.3       -\n"),
        ("DIST-2", "Vl10        10   -   100 Standby  10.10.0.1       10.10.0.2       local\nVl10        10   1   -   Listen   0007.b400.0a01  10.10.0.2       -\nVl10        10   2   -   Active   0007.b400.0a02  local           -\n"),
    ] {
        edited(&mut campus, d, "show standby brief", |r| r.lines().filter(|l| !l.starts_with("Vl10 ")).map(|l| format!("{l}\n")).collect());
        edited(&mut campus, d, "show glbp brief", |_| format!("{header}{glbp}"));
    }
    let (run, net) = read(&campus);
    let s = sweep(&net, &run, &dist_1_down(), &host_flow());
    let f = &s.flows[0].impact;
    let firsts = |ps: &[CitedPath]| {
        ps.iter()
            .filter_map(|p| p.hops.first())
            .map(|h| h.hop.device.clone())
            .collect::<BTreeSet<String>>()
    };
    assert_eq!(
        firsts(&f.before),
        BTreeSet::from(["DIST-1".to_string(), "DIST-2".to_string()]),
        "{:#?}",
        f.before
    );
    assert_eq!(
        firsts(&f.after),
        BTreeSet::from(["DIST-2".to_string()]),
        "{:#?}",
        f.after
    );
    assert!(
        f.after
            .iter()
            .all(|p| matches!(p.ending, Ending::Delivered { .. })),
        "{:#?}",
        f.after
    );
    assert!(
        f.warnings
            .iter()
            .any(|w| w.contains("GLBP group 10") && w.contains("DIST-1")),
        "{:?}",
        f.warnings
    );
}

/// Two hosts of one subnet on one switch: their gateways are on no path
/// between them, and a failure of both changes nothing for them.
#[test]
fn a_gateway_down_breaks_nothing_between_two_hosts_of_its_subnet() {
    let campus = Campus::new();
    let (run, net) = read(&campus);
    let acc_1 = &net.boxes[net.find_box("ACC-1").unwrap()];
    let here: Vec<String> = net.boxes[net.find_box("DIST-1").unwrap()]
        .arp
        .iter()
        .filter(|a| a.iface.as_deref() == Some("Vlan10"))
        .filter(|a| {
            acc_1
                .macs
                .iter()
                .any(|m| m.mac == a.mac && m.iface.starts_with("Gi1/0/"))
        })
        .map(|a| a.ip.to_string())
        .collect();
    let [a, b, ..] = here.as_slice() else {
        panic!("two hosts on ACC-1: {here:?}")
    };
    let of = |devices: &[&str]| {
        let s = sweep(
            &net,
            &run,
            &Down {
                devices: devices.iter().map(|d| d.to_string()).collect(),
                ..Down::default()
            },
            &[Flow::new(a, b, Origin::DiagnoseScope)],
        );
        s.flows.first().map(|f| f.result.clone())
    };
    // Not on the path at all, so the sweep may leave the flow out.
    for down in [&["DIST-1"][..], &["DIST-1", "DIST-2"][..]] {
        let r = of(down);
        assert!(
            matches!(r, None | Some(FlowVerdict::Unchanged)),
            "{down:?}: {r:?}"
        );
    }
    assert_eq!(
        of(&["ACC-1"]),
        Some(FlowVerdict::NoPathInCollectedRoutes),
        "their own switch"
    );
}
