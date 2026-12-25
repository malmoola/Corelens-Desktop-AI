//! Paths over the simulator's networks, held to what each network's plan
//! says a packet does: a FortiGate pair with SD-WAN and a tunnel, a VXLAN
//! EVPN fabric, a Palo Alto edge and a campus. Every device's replies are
//! read as a collection reads them.

mod common;

use std::sync::OnceLock;

use corelens_path::firewall::Verdict;
use corelens_path::walk::{Decision, Ending, Hop, Path, Request, Trace};
use corelens_path::Outcome;
use corelens_topology::{DeviceIn, Row};
use serde_json::json;

fn branch() -> &'static [DeviceIn] {
    static D: OnceLock<Vec<DeviceIn>> = OnceLock::new();
    D.get_or_init(|| common::collected(&common::network("branch-fortigate")))
}

fn fabric() -> &'static [DeviceIn] {
    static D: OnceLock<Vec<DeviceIn>> = OnceLock::new();
    D.get_or_init(|| common::collected(&common::network("fabric")))
}

fn edge() -> &'static [DeviceIn] {
    static D: OnceLock<Vec<DeviceIn>> = OnceLock::new();
    D.get_or_init(|| common::collected(&common::network("edge-paloalto")))
}

fn campus() -> &'static [DeviceIn] {
    static D: OnceLock<Vec<DeviceIn>> = OnceLock::new();
    D.get_or_init(|| common::collected(&common::network("campus")))
}

fn ask(from: &str, to: &str) -> Request {
    Request {
        from: from.into(),
        to: to.into(),
        protocol: Some("tcp".into()),
        port: Some(443),
        ..Default::default()
    }
}

fn trace(d: &[DeviceIn], from: &str, to: &str) -> Outcome {
    corelens_path::trace_run(d, &ask(from, to))
}

fn devices(p: &Path) -> Vec<&str> {
    p.hops.iter().map(|h| h.device.as_str()).collect()
}

fn hop<'a>(p: &'a Path, device: &str) -> &'a Hop {
    p.hops
        .iter()
        .find(|h| h.device == device)
        .unwrap_or_else(|| panic!("{device} is not on the path: {p:#?}"))
}

/// Everything a trace says in words beside its hops.
fn said(o: &Outcome) -> String {
    let words = |t: &Trace| {
        t.paths
            .iter()
            .flat_map(|p| p.hops.iter().flat_map(|h| h.notes.clone()))
            .chain(t.warnings.clone())
            .chain(t.source.iter().map(|s| s.how.clone()))
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!(
        "{}\n{}",
        words(&o.forward),
        o.reverse.as_ref().map(words).unwrap_or_default()
    )
}

/// `devices` with one device's rows changed.
fn with(devices: &[DeviceIn], name: &str, change: impl Fn(&mut DeviceIn)) -> Vec<DeviceIn> {
    let mut d = devices.to_vec();
    change(d.iter_mut().find(|x| x.device_id == name).expect(name));
    d
}

fn row(command: &str, cols: &[(&str, &str)]) -> Row {
    Row {
        command: command.into(),
        columns: cols
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect(),
        extra: Default::default(),
        at: None,
    }
}

// ------------------------------------------- a FortiGate's SD-WAN and routes

/// The SD-WAN rule matches every destination and steers among the two
/// WANs. It is asked only where the best route leaves by one of them: the
/// headquarters is behind a static route into a tunnel, which wins.
#[test]
fn a_more_specific_route_out_of_no_member_wins_over_an_sd_wan_rule_for_everything() {
    let o = trace(branch(), "10.40.10.21", "10.100.0.20");
    assert_eq!(o.forward.paths.len(), 1, "{:#?}", o.forward);
    let p = &o.forward.paths[0];
    let h = hop(p, "FGT-1");
    assert_eq!(h.out_interface.as_deref(), Some("HQ-VPN"), "{h:#?}");
    assert_eq!(
        h.matched
            .as_ref()
            .map(|m| (m.prefix.as_str(), m.kind.as_str())),
        Some(("10.100.0.0/16", "static"))
    );
    let fw = h.firewall.as_ref().unwrap();
    assert_eq!(
        (fw.verdict, fw.policy.as_deref()),
        (Verdict::Allow, Some("LAN-to-HQ (2)"))
    );
    assert!(h.nat.is_empty(), "the policy to HQ translates nothing");
    assert!(
        matches!(&p.ending, Ending::Unmanaged { at, next_hop, .. } if at == "FGT-1" && next_hop == "10.255.40.2"),
        "{:?}",
        p.ending
    );
}

/// A destination on an attached subnet skips the rule too: the packet stays
/// inside, and is held to the policies between the two VLANs.
#[test]
fn an_attached_subnet_wins_over_an_sd_wan_rule_for_everything() {
    let o = trace(branch(), "10.40.10.21", "10.40.20.21");
    let p = &o.forward.paths[0];
    let h = hop(p, "FGT-1");
    assert_eq!(h.decision, Decision::Connected);
    assert_eq!(h.out_interface.as_deref(), Some("VL20-VOICE"));
    // No policy of this firewall is between those two interfaces.
    assert!(
        matches!(&p.ending, Ending::Denied { policy: Some(p), .. } if p.contains("implicit deny")),
        "{:?}",
        p.ending
    );
    let o = trace(branch(), "FGT-1", "10.40.10.21");
    let h = &o.forward.paths[0].hops[0];
    assert_eq!(
        (h.decision, h.out_interface.as_deref()),
        (Decision::Connected, Some("VL10-USERS"))
    );
    assert!(
        matches!(&o.forward.paths[0].ending, Ending::Delivered { endpoint: Some(e), .. } if e.switch == "BR-SW-1"),
        "{:?}",
        o.forward.paths[0].ending
    );
}

/// The internet is behind the members: each is a way the rule may take,
/// with its provider's gateway as the next hop, under the policy that names
/// the SD-WAN zone, translated to that member's own address.
#[test]
fn an_sd_wan_rule_sends_the_internet_to_each_members_own_gateway() {
    let o = trace(branch(), "10.40.10.21", "8.8.8.8");
    let ways: Vec<(&str, &str, &str)> = o
        .forward
        .paths
        .iter()
        .map(|p| {
            let h = hop(p, "FGT-1");
            assert_eq!(h.decision, Decision::Sdwan);
            assert_eq!(h.ecmp, 0, "the rule's choice is no equal-cost route");
            let fw = h.firewall.as_ref().unwrap();
            assert_eq!(
                (fw.verdict, fw.policy.as_deref(), fw.zone_out.as_deref()),
                (
                    Verdict::Allow,
                    Some("LAN-to-Internet (1)"),
                    Some("virtual-wan-link")
                ),
                "{}",
                fw.reason
            );
            assert!(matches!(&p.ending, Ending::Unmanaged { .. }));
            (
                h.out_interface.as_deref().unwrap(),
                h.next_hop.as_deref().unwrap(),
                h.nat[0].now.as_str(),
            )
        })
        .collect();
    assert_eq!(
        ways,
        vec![
            ("wan1", "198.51.100.1", "198.51.100.2"),
            ("wan2", "203.0.113.1", "203.0.113.2")
        ]
    );
    assert!(
        said(&o).contains("SD-WAN rule Internet (1)"),
        "{}",
        said(&o)
    );
}

/// A member that is down is not used, and the packet has one way left.
#[test]
fn an_sd_wan_rule_does_not_use_a_member_that_is_down() {
    let d = with(branch(), "FGT-1", |d| {
        for r in d.tables.get_mut("interface").unwrap() {
            if r.columns.get("name").map(String::as_str) == Some("wan1") {
                r.columns.insert("oper".into(), "down".into());
            }
        }
    });
    let o = trace(&d, "10.40.10.21", "8.8.8.8");
    let outs: Vec<_> = o
        .forward
        .paths
        .iter()
        .map(|p| hop(p, "FGT-1").out_interface.clone().unwrap())
        .collect();
    assert_eq!(outs, vec!["wan2"]);
}

/// `set default enable` and `set gateway enable` on a rule: it is asked
/// whichever way the best route goes, and its members are used by their own
/// gateways. The attached subnets keep out of it all the same.
#[test]
fn a_rule_set_to_skip_the_route_checks_steers_what_the_table_sends_elsewhere() {
    let rules = |default: &str, gateway: &str| {
        let r = json!([{"id": "1", "name": "Internet", "default": default, "gateway": gateway}]);
        with(branch(), "FGT-1", move |d| {
            for z in d.tables.get_mut("fw_zone").unwrap() {
                z.extra.insert("sdwan_rules".into(), r.clone());
            }
        })
    };
    let outs = |d: &[DeviceIn], to: &str| -> Vec<String> {
        trace(d, "10.40.10.21", to)
            .forward
            .paths
            .iter()
            .map(|p| hop(p, "FGT-1").out_interface.clone().unwrap())
            .collect()
    };
    let both = rules("enable", "enable");
    assert_eq!(outs(&both, "10.100.0.20"), vec!["wan1", "wan2"]);
    assert_eq!(outs(&both, "10.40.20.21"), vec!["VL20-VOICE"]);
    // The members have a default route, which is a route to it.
    assert_eq!(
        outs(&rules("enable", "disable"), "10.100.0.20"),
        vec!["wan1", "wan2"]
    );
    // `gateway` alone leaves the best-route check in place.
    assert_eq!(
        outs(&rules("disable", "enable"), "10.100.0.20"),
        vec!["HQ-VPN"]
    );
}

/// A regular policy route comes before the SD-WAN rules. With an interface
/// alone it takes the gateway of a route by that interface; where there is
/// none it does not match; one naming no way out hands over to the table.
#[test]
fn a_fortigates_policy_route_needs_a_route_by_its_interface() {
    let first = |cols: &'static [(&'static str, &'static str)]| {
        with(branch(), "FGT-1", move |d| {
            let mut all = vec![
                ("seq", "1"),
                ("in_if", "VL10-USERS"),
                ("src", "10.40.10.0/24"),
            ];
            all.extend_from_slice(cols);
            d.tables
                .get_mut("policy_route")
                .unwrap()
                .insert(0, row("diagnose_firewall_proute_list", &all));
        })
    };
    let first_hop = |d: &[DeviceIn], to: &str| {
        let o = trace(d, "10.40.10.21", to);
        o.forward.paths[0].hops[0].clone()
    };
    let d = first(&[("dst", "any"), ("action_if", "wan2")]);
    let h = first_hop(&d, "8.8.8.8");
    assert_eq!(
        (h.decision, h.next_hop.as_deref()),
        (Decision::Pbr, Some("203.0.113.1")),
        "{h:#?}"
    );
    // The heartbeat port has no route at all: the next in the list decides.
    let d = first(&[("dst", "any"), ("action_if", "ha1")]);
    assert_eq!(first_hop(&d, "8.8.8.8").decision, Decision::Sdwan);
    let d = first(&[("dst", "any")]);
    assert_eq!(first_hop(&d, "8.8.8.8").decision, Decision::Default);
}

/// The firewall's own packets take the routing table: neither a policy route
/// nor an SD-WAN rule is asked about them.
#[test]
fn a_fortigates_own_packets_match_no_policy_route_and_no_sd_wan_rule() {
    let d = with(branch(), "FGT-1", |d| {
        let own = [("seq", "1"), ("dst", "any"), ("action_if", "ha1")];
        let rows = d.tables.get_mut("policy_route").unwrap();
        for r in rows.iter_mut() {
            r.columns.insert("action_if".into(), "wan2".into());
        }
        rows.insert(0, row("diagnose_firewall_proute_list", &own));
    });
    let o = trace(&d, "FGT-1", "8.8.8.8");
    let hops: Vec<_> = o.forward.paths.iter().map(|p| &p.hops[0]).collect();
    assert!(
        hops.iter().all(|h| h.decision == Decision::Default),
        "{hops:#?}"
    );
    assert_eq!(hops[0].out_interface.as_deref(), Some("wan1"));
    assert_eq!(hops[0].src, "198.51.100.2");
    assert!(!said(&o).contains("SD-WAN"), "{}", said(&o));
}

/// An SD-WAN rule for one application matches that application's flows,
/// which no address or port tells: the rules after it are asked, and the
/// hop says that it may apply.
#[test]
fn an_sd_wan_rule_for_an_application_does_not_steer_every_flow() {
    let d = with(branch(), "FGT-1", |d| {
        let mut r = row(
            "diagnose_firewall_proute_list",
            &[("seq", "2131361794"), ("src", "any"), ("action_if", "wan2")],
        );
        for (k, v) in [
            ("kind", "sdwan"),
            ("service_id", "7"),
            ("name", "Meetings"),
            ("application", "Example.Meeting"),
        ] {
            r.extra.insert(k.into(), json!(v));
        }
        d.tables.get_mut("policy_route").unwrap().insert(0, r);
    });
    let o = trace(&d, "10.40.10.21", "8.8.8.8");
    let outs: Vec<_> = o
        .forward
        .paths
        .iter()
        .map(|p| hop(p, "FGT-1").out_interface.clone().unwrap())
        .collect();
    assert_eq!(outs, vec!["wan1", "wan2"]);
    let notes = &hop(&o.forward.paths[0], "FGT-1").notes;
    assert!(
        notes
            .iter()
            .any(|n| n.contains("SD-WAN rule Meetings (7) may apply")
                && n.contains("Example.Meeting")),
        "{notes:?}"
    );
}

/// Read over its REST interface alone, a FortiGate gives its SD-WAN
/// configuration and not which rules are in force. The routing table's way
/// is shown, and said to be no more than that.
#[test]
fn where_the_rules_in_force_were_not_read_the_member_is_said_not_to_be_known() {
    let d = with(branch(), "FGT-1", |d| {
        d.tables.remove("policy_route");
    });
    let o = trace(&d, "10.40.10.21", "8.8.8.8");
    let h = hop(&o.forward.paths[0], "FGT-1");
    assert_eq!(h.next_hop.as_deref(), Some("198.51.100.1"));
    assert!(
        h.notes
            .iter()
            .any(|n| n.contains("SD-WAN rules are in force was not collected")),
        "{:?}",
        h.notes
    );
    let o = trace(&d, "10.40.10.21", "10.100.0.20");
    assert!(!said(&o).contains("SD-WAN"), "{}", said(&o));
}

// ------------------------------------------------------ which gateway it uses

/// The pair is active-passive, and the branch router on the users' VLAN
/// sends on to the firewall there. The packet has one way, from the primary.
#[test]
fn a_host_behind_a_firewall_pair_and_a_router_that_sends_back_has_one_gateway() {
    for to in ["10.100.0.20", "10.40.20.21"] {
        let o = trace(branch(), "10.40.10.21", to);
        let s = o.forward.source.as_ref().unwrap();
        assert_eq!(s.starts, vec!["FGT-1"], "{to}: {}", s.how);
        assert!(
            s.how
                .contains("FGT-2, the secondary of its HA pair, does not forward"),
            "{}",
            s.how
        );
        assert!(
            s.how.contains("BR-RTR-1 is on that subnet too"),
            "{}",
            s.how
        );
        let e = s.endpoint.as_ref().unwrap();
        assert_eq!((e.switch.as_str(), e.port.as_str()), ("BR-SW-1", "Gi1/0/1"));
    }
    let o = trace(branch(), "FGT-1", "10.40.10.21");
    let back = o.reverse.as_ref().unwrap();
    assert_eq!(back.to, "10.40.10.1", "the address the packet left from");
    assert_eq!(back.paths.len(), 1, "{back:#?}");
    assert_eq!(devices(&back.paths[0]), vec!["FGT-1"]);
    assert_eq!(o.asymmetry.as_ref().unwrap().notes, Vec::<String>::new());
}

/// What-if: the primary down. Its secondary takes its place, for a host
/// behind it and for a router that names the address they share.
#[test]
fn the_secondary_forwards_where_the_primary_is_marked_down() {
    let down = |from: &str| {
        let r = Request {
            down_devices: vec!["FGT-1".into()],
            ..ask(from, "8.8.8.8")
        };
        corelens_path::trace_run(branch(), &r)
    };
    let o = down("10.40.10.21");
    assert_eq!(
        o.forward.source.as_ref().unwrap().starts,
        vec!["FGT-2"],
        "{:#?}",
        o.forward
    );
    assert!(
        said(&o).contains("is taken to forward in its place"),
        "{}",
        said(&o)
    );
    let o = down("BR-RTR-1");
    let h = &o.forward.paths[0].hops[0];
    assert_eq!(h.next_device.as_deref(), Some("FGT-2"), "{:#?}", o.forward);
}

/// The other way about: the firewall is the users' gateway and sends the
/// packet back out to the router beside it. A firewall has a say in that, so
/// it stays on the path, and what it does is said as far as it is known.
#[test]
fn a_firewall_that_hands_a_packet_on_is_not_left_out() {
    let d = with(branch(), "FGT-1", |d| {
        for t in ["route", "fib"] {
            let Some(rows) = d.tables.get_mut(t) else {
                continue;
            };
            let command = rows[0].command.clone();
            rows.push(row(
                &command,
                &[
                    ("prefix", "10.250.0.0/16"),
                    ("proto", "S"),
                    ("next_hop", "10.40.10.254"),
                    ("interface", "VL10-USERS"),
                ],
            ));
        }
    });
    let o = trace(&d, "10.40.10.21", "10.250.0.5");
    let s = o.forward.source.as_ref().unwrap();
    assert!(s.starts.contains(&"FGT-1".to_string()), "{}", s.how);
    let p = o
        .forward
        .paths
        .iter()
        .find(|p| p.hops.first().is_some_and(|h| h.device == "FGT-1"))
        .expect("a path through the firewall");
    let fw = p.hops[0].firewall.as_ref().unwrap();
    assert_eq!(fw.verdict, Verdict::Undetermined, "{}", fw.reason);
    assert!(
        fw.reason.contains("allow-traffic-redirect"),
        "{}",
        fw.reason
    );
}

// -------------------------------------------------- the address it leaves from

/// A device named as the source sends from the address of the interface the
/// packet goes out of, not from the one the collection logged in to, and
/// the way back goes there.
#[test]
fn a_device_sends_from_the_interface_the_packet_leaves_by() {
    let o = trace(campus(), "DIST-1", "10.100.0.10");
    let srcs: Vec<(&str, &str)> = o
        .forward
        .paths
        .iter()
        .map(|p| {
            (
                p.hops[0].out_interface.as_deref().unwrap(),
                p.hops[0].src.as_str(),
            )
        })
        .collect();
    assert_eq!(
        srcs,
        vec![
            ("TwentyFiveGigE1/1/1", "10.0.1.3"),
            ("TwentyFiveGigE1/1/2", "10.0.1.7")
        ]
    );
    assert!(o.forward.paths[0].hops[0]
        .notes
        .iter()
        .any(|n| n == "The packet leaves from 10.0.1.3, DIST-1's address on TwentyFiveGigE1/1/1."));
    let back = o.reverse.as_ref().unwrap();
    assert_eq!(back.to, "10.0.1.3");
    assert!(
        matches!(&back.paths[0].ending, Ending::Delivered { device: Some(d), .. } if d == "DIST-1"),
        "{back:#?}"
    );
    // An address given is the address used.
    let o = trace(campus(), "10.0.1.7", "10.100.0.10");
    assert!(o.forward.paths.iter().all(|p| p.hops[0].src == "10.0.1.7"));
}

/// The simulator puts every device's management address on this computer's
/// loopback range. No network carries one, so nothing is said of the way
/// back to it, least of all that a router drops it.
#[test]
fn the_way_back_to_a_loopback_address_is_not_traced() {
    let o = trace(campus(), "ACC-1", "10.100.0.10");
    let back = o.reverse.as_ref().unwrap();
    assert!(
        matches!(&back.paths[0].ending, Ending::Insufficient { at: None, reason } if reason.contains("127.31.1.21 is a loopback address")),
        "{back:#?}"
    );
}

// ------------------------------------------------------------- a VXLAN fabric

/// From a terminal on LEAF-3 to a server on LEAF-2, in the tenant's VRF on
/// both: the packet comes out of the tunnel in the VRF its VNI is, and is
/// delivered there. The way back mirrors it.
#[test]
fn a_packet_crosses_a_vxlan_fabric_in_its_vrf() {
    let o = trace(fabric(), "10.110.0.21", "10.100.0.12");
    assert_eq!(o.forward.paths.len(), 1, "{:#?}", o.forward);
    let p = &o.forward.paths[0];
    assert_eq!(
        p.hops
            .iter()
            .map(|h| (h.device.as_str(), h.vrf.as_str()))
            .collect::<Vec<_>>(),
        vec![("LEAF-3", "ERP"), ("LEAF-2", "ERP")]
    );
    let over = p.hops[0].overlay.as_ref().expect("the tunnel is said");
    assert_eq!(
        (
            over.remote.as_str(),
            over.underlay.first().map(String::as_str),
            over.underlay.last().map(String::as_str)
        ),
        ("10.32.1.12", Some("LEAF-3"), Some("LEAF-2"))
    );
    assert!(p.hops[0]
        .notes
        .contains(&"Carried in VNI 50001, which is VRF ERP on LEAF-2.".to_string()));
    assert!(
        matches!(&p.ending, Ending::Delivered { endpoint: Some(e), .. } if e.switch == "LEAF-2" && e.port == "Eth1/1"),
        "{:?}",
        p.ending
    );
    assert!(o.asymmetry.as_ref().unwrap().symmetric, "{:?}", o.asymmetry);
}

/// The same with only the routing table read, which writes the VTEP as a
/// next hop in the global table and names no interface.
#[test]
fn a_packet_crosses_a_vxlan_fabric_by_the_routing_table_alone() {
    let mut d = fabric().to_vec();
    for x in &mut d {
        x.tables.remove("fib");
    }
    let o = trace(&d, "10.110.0.21", "10.100.0.12");
    let p = &o.forward.paths[0];
    assert_eq!(devices(p), vec!["LEAF-3", "LEAF-2"], "{p:#?}");
    assert_eq!(p.hops[0].matched.as_ref().unwrap().kind, "bgp");
    assert_eq!(p.hops[1].vrf, "ERP");
    assert!(matches!(&p.ending, Ending::Delivered { .. }));
}

/// It is the VNI that ties the two VRFs, not their names. Where the far
/// leaf has no VRF on it the answer is that it cannot be said.
#[test]
fn the_far_vrf_is_the_one_on_the_same_vni() {
    let rename = |kind: &'static str| {
        with(fabric(), "LEAF-2", move |d| {
            for rows in d.tables.values_mut() {
                for r in rows {
                    if r.get("vrf") == Some("ERP") {
                        r.columns.insert("vrf".into(), "TENANT-7".into());
                    }
                    if r.get("kind") == Some("L3 [ERP]") {
                        r.columns.insert("kind".into(), kind.into());
                    }
                }
            }
        })
    };
    let o = trace(&rename("L3 [TENANT-7]"), "10.110.0.21", "10.100.0.12");
    let p = &o.forward.paths[0];
    assert_eq!(p.hops[1].vrf, "TENANT-7", "{p:#?}");
    assert!(matches!(&p.ending, Ending::Delivered { .. }));
    let gone = with(&rename("L3 [TENANT-7]"), "LEAF-2", |d| {
        d.tables
            .get_mut("tunnel")
            .unwrap()
            .retain(|r| r.get("name") != Some("50001"));
    });
    let o = trace(&gone, "10.110.0.21", "10.100.0.12");
    assert!(
        matches!(&o.forward.paths[0].ending, Ending::Insufficient { at: Some(a), reason } if a == "LEAF-2" && reason.contains("VNI 50001")),
        "{:?}",
        o.forward.paths[0].ending
    );
}

/// A subnet on every leaf has the same gateway address on each. The path
/// starts at the leaf the host is plugged into: a leaf that learned its MAC
/// over the tunnel is not that one.
#[test]
fn a_host_behind_an_anycast_gateway_starts_at_its_own_leaf() {
    for (from, to, leaf) in [
        ("10.200.0.21", "10.100.0.11", "LEAF-3"),
        ("10.100.0.11", "10.110.0.21", "LEAF-1"),
        ("10.100.0.12", "10.110.0.21", "LEAF-2"),
    ] {
        let o = trace(fabric(), from, to);
        let s = o.forward.source.as_ref().unwrap();
        assert_eq!(s.starts, vec![leaf], "{from}: {}", s.how);
        assert_eq!(s.endpoint.as_ref().unwrap().switch, leaf);
        assert_eq!(o.forward.paths.len(), 1);
    }
    // Two tenants with no route between them: dropped where it starts.
    let o = trace(fabric(), "10.200.0.21", "10.100.0.11");
    assert!(
        matches!(&o.forward.paths[0].ending, Ending::Dropped { at, .. } if at == "LEAF-3"),
        "{:?}",
        o.forward.paths[0].ending
    );
}

/// Two hosts of one subnet on two leaves: bridged in the VLAN's own VNI,
/// by whatever number each leaf has the VLAN, and routed by neither.
#[test]
fn two_hosts_of_one_subnet_are_bridged_across_the_fabric() {
    let d = with(fabric(), "LEAF-2", |d| {
        for rows in d.tables.values_mut() {
            for r in rows {
                for c in ["vlan", "vlan_id"] {
                    if r.get(c) == Some("100") {
                        r.columns.insert(c.into(), "700".into());
                    }
                }
                if r.get("kind") == Some("L2 [100]") {
                    r.columns.insert("kind".into(), "L2 [700]".into());
                }
            }
        }
    });
    let o = trace(&d, "10.100.0.11", "10.100.0.12");
    let p = &o.forward.paths[0];
    assert_eq!(devices(p), vec!["LEAF-1"]);
    let across: Vec<(&str, Option<&str>)> = p.hops[0]
        .l2
        .iter()
        .map(|s| (s.device.as_str(), s.vlan.as_deref()))
        .collect();
    assert_eq!(
        across,
        vec![("LEAF-1", Some("100")), ("LEAF-2", Some("700"))]
    );
    assert!(
        matches!(&p.ending, Ending::Delivered { endpoint: Some(e), .. } if e.switch == "LEAF-2"),
        "{:?}",
        p.ending
    );
    assert!(p.hops[0].notes[0].contains("neither routes nor filters it"));
}

/// Two hosts of one subnet behind a firewall: it is asked nothing, and no
/// policy of its own denies them.
#[test]
fn a_firewall_does_not_filter_two_hosts_of_one_subnet() {
    let o = trace(branch(), "10.40.10.21", "10.40.10.22");
    let p = &o.forward.paths[0];
    assert!(
        p.hops
            .iter()
            .all(|h| h.firewall.is_none() && h.nat.is_empty()),
        "{p:#?}"
    );
    assert!(
        matches!(&p.ending, Ending::Delivered { endpoint: Some(e), .. } if e.switch == "BR-SW-1" && e.port == "Gi1/0/2"),
        "{:?}",
        p.ending
    );
}

/// An address of the inside subnet that the firewall holds a longer route to
/// out of another interface, a remote-access client's: the firewall answers
/// for it, routes to it and holds it to its policies.
#[test]
fn an_address_of_the_subnet_behind_a_tunnel_is_not_on_the_subnet() {
    let d = with(branch(), "FGT-1", |d| {
        for t in ["route", "fib"] {
            let Some(rows) = d.tables.get_mut(t) else {
                continue;
            };
            let command = rows[0].command.clone();
            rows.push(row(
                &command,
                &[
                    ("prefix", "10.40.10.200/32"),
                    ("proto", "S"),
                    ("interface", "HQ-VPN"),
                ],
            ));
        }
    });
    let o = trace(&d, "10.40.10.21", "10.40.10.200");
    let h = hop(&o.forward.paths[0], "FGT-1");
    assert_eq!(h.out_interface.as_deref(), Some("HQ-VPN"), "{h:#?}");
    assert!(h.firewall.is_some());
    assert!(!said(&o).contains("neither routes nor filters"));
    // The rest of the subnet is where it was.
    let o = trace(&d, "10.40.10.21", "10.40.10.22");
    assert!(said(&o).contains("neither routes nor filters"));
}

/// What-if: the gateways of two hosts on one switch are down. The hosts
/// still reach each other; they do not where the switch itself is down, or
/// the port one of them is on.
#[test]
fn two_hosts_of_one_subnet_do_not_need_their_gateway() {
    let what_if = |devices: &[&str], links: &[(&str, &str)]| {
        let r = Request {
            down_devices: devices.iter().map(|d| d.to_string()).collect(),
            down_links: links
                .iter()
                .map(|(d, i)| corelens_path::walk::DownLink {
                    device: d.to_string(),
                    interface: i.to_string(),
                })
                .collect(),
            ..ask("10.40.10.21", "10.40.10.22")
        };
        corelens_path::trace_run(branch(), &r).forward
    };
    let arrives = |t: &Trace| {
        t.paths.len() == 1
            && matches!(&t.paths[0].ending, Ending::Delivered { endpoint: Some(e), .. } if e.switch == "BR-SW-1" && e.port == "Gi1/0/2")
    };
    for t in [
        what_if(&[], &[]),
        what_if(&["FGT-1", "FGT-2"], &[]),
        what_if(&["FGT-1", "FGT-2", "BR-RTR-1"], &[]),
    ] {
        assert!(arrives(&t), "{t:#?}");
        assert_eq!(
            t.paths[0].hops[0]
                .l2
                .iter()
                .map(|s| (s.device.as_str(), s.out_port.as_deref()))
                .collect::<Vec<_>>(),
            vec![("BR-SW-1", Some("Gi1/0/2"))]
        );
    }
    for (t, why) in [
        (what_if(&["BR-SW-1"], &[]), "10.40.10.21 is plugged into"),
        (
            what_if(&[], &[("BR-SW-1", "Gi1/0/1")]),
            "10.40.10.21 is plugged into",
        ),
        (what_if(&[], &[("BR-SW-1", "Gi1/0/2")]), "which is down"),
    ] {
        assert!(
            matches!(&t.paths[0].ending, Ending::Dropped { reason, .. } if reason.contains(why)),
            "{t:#?}"
        );
    }
}

/// The same with the switch's tables not read: which switch the host is on
/// is not known, so what the gateway's failure does is not either.
#[test]
fn where_no_switch_was_read_a_gateway_down_leaves_it_unknown() {
    let d = with(branch(), "BR-SW-1", |d| {
        d.tables.remove("mac_table");
    });
    let r = Request {
        down_devices: vec!["FGT-1".into(), "FGT-2".into(), "BR-RTR-1".into()],
        ..ask("10.40.10.21", "10.40.10.22")
    };
    let t = corelens_path::trace_run(&d, &r).forward;
    assert!(
        matches!(&t.paths[0].ending, Ending::Insufficient { reason, .. } if reason.contains("was not collected")),
        "{t:#?}"
    );
}

/// What-if: a leaf down. A route to it over the fabric is not used, as one
/// to a router next door is not: the other leaf takes the packet where the
/// table holds a way there, and a host behind the leaf is cut off.
#[test]
fn a_leaf_marked_down_is_no_way_across_the_fabric() {
    let down = |from: &str, to: &str| {
        let r = Request {
            down_devices: vec!["LEAF-1".into()],
            ..ask(from, to)
        };
        corelens_path::trace_run(fabric(), &r).forward
    };
    for to in ["10.100.0.99", "10.100.0.11"] {
        let t = down("10.110.0.21", to);
        assert_eq!(t.paths.len(), 1, "{to}: {t:#?}");
        let h = &t.paths[0].hops[0];
        assert_eq!(h.next_device.as_deref(), Some("LEAF-2"), "{to}: {h:#?}");
        assert!(
            !t.paths
                .iter()
                .any(|p| matches!(p.ending, Ending::Unmanaged { .. })),
            "{to}: {t:#?}"
        );
    }
    let t = down("10.100.0.12", "10.100.0.11");
    assert!(
        matches!(&t.paths[0].ending, Ending::Dropped { reason, .. } if reason.contains("LEAF-1, which is marked down")),
        "{t:#?}"
    );
}

/// IOS-XE and FRR send a VRF's EVPN routes out of the VLAN interface of its
/// VNI, with the far VTEP as the next hop: the packet comes out in the VRF
/// there, not in the table the VTEP's address is in.
#[test]
fn a_packet_crosses_a_fabric_whose_routes_leave_by_the_vnis_vlan() {
    let mut d = fabric().to_vec();
    for x in &mut d {
        x.tables.remove("tunnel");
        for t in ["route", "fib"] {
            for r in x.tables.get_mut(t).into_iter().flatten() {
                let out = r.get("interface").is_some_and(|i| i.starts_with("nve"));
                let there = r.get("next_hop").is_some_and(|h| h.contains("%default"));
                if out || there {
                    let nh = r.get("next_hop").unwrap_or_default().to_string();
                    let nh = nh.split('%').next().unwrap_or_default().to_string();
                    r.columns.insert("next_hop".into(), nh);
                    r.columns.insert("interface".into(), "Vlan901".into());
                }
            }
        }
    }
    let o = trace(&d, "10.110.0.21", "10.100.0.12");
    let p = &o.forward.paths[0];
    assert_eq!(
        p.hops
            .iter()
            .map(|h| (h.device.as_str(), h.vrf.as_str()))
            .collect::<Vec<_>>(),
        vec![("LEAF-3", "ERP"), ("LEAF-2", "ERP")],
        "{p:#?}"
    );
    assert_eq!(
        p.hops[0].overlay.as_ref().and_then(|o| o.kind.as_deref()),
        Some("vxlan")
    );
    assert!(matches!(&p.ending, Ending::Delivered { .. }));
}

/// A FortiGate's VXLAN interface with an address is a segment like any
/// other: the next hop on it is a neighbour, reached in the global table and
/// arriving on that firewall's own interface, which its policy is asked of.
#[test]
fn a_firewalls_vxlan_interface_is_an_ordinary_segment() {
    let rename = |rows: &mut Vec<Row>| {
        for r in rows {
            for c in ["interface", "name"] {
                if r.get(c) == Some("VL10-USERS") {
                    r.columns.insert(c.into(), "vxlan10".into());
                }
            }
        }
    };
    // The router's address there, which the simulator puts on this
    // computer's loopback range.
    let mut d = with(branch(), "BR-RTR-1", |d| {
        d.tables.get_mut("ip_address").unwrap().push(row(
            "show_interfaces",
            &[
                ("interface", "GigabitEthernet0/0/1"),
                ("ip", "10.40.10.254"),
                ("prefixlen", "24"),
            ],
        ));
    });
    for x in d.iter_mut().filter(|x| x.device_id.starts_with("FGT")) {
        x.tables.values_mut().for_each(rename);
        for t in ["route", "fib"] {
            let Some(rows) = x.tables.get_mut(t) else {
                continue;
            };
            let command = rows[0].command.clone();
            rows.push(row(
                &command,
                &[
                    ("prefix", "10.250.0.0/16"),
                    ("proto", "S"),
                    ("next_hop", "10.40.10.254"),
                    ("interface", "vxlan10"),
                ],
            ));
        }
    }
    let o = trace(&d, "FGT-1", "10.250.0.5");
    let h = &o.forward.paths[0].hops[0];
    assert!(h.overlay.is_none(), "{h:#?}");
    assert_eq!(h.next_device.as_deref(), Some("BR-RTR-1"), "{h:#?}");
    let next = &o.forward.paths[0].hops[1];
    assert!(next.in_interface.is_some(), "{next:#?}");
}

// ------------------------------------------------ nothing said that is not so

/// A trunk that carries the VLAN by its allowed list, and a port in a VLAN
/// NX-OS lists as `Ethernet1/1-2`, are where their switch says they are.
/// Route-maps that filter routes are no policy routes.
#[test]
fn no_note_where_nothing_is_wrong() {
    for (d, from, to) in [
        (campus(), "ACC-1", "10.100.0.10"),
        (campus(), "DIST-1", "10.100.0.10"),
        (fabric(), "10.200.0.21", "10.200.0.22"),
        (fabric(), "LEAF-3", "10.32.1.11"),
        (branch(), "BR-RTR-1", "10.100.0.20"),
        (branch(), "10.40.10.21", "8.8.8.8"),
    ] {
        let words = said(&trace(d, from, to));
        for wrong in [
            "VLAN table",
            "does not carry VLAN",
            "action was not collected",
            "Route-map",
            "not in the collected tables",
        ] {
            assert!(!words.contains(wrong), "{from} to {to}: {words}");
        }
    }
}

/// A port the tables do place elsewhere is still said to be, with the MAC
/// written so a person can read it.
#[test]
fn a_trunk_that_leaves_the_vlan_out_is_still_said() {
    let d = with(campus(), "DIST-1", |d| {
        for r in d.tables.get_mut("trunk").unwrap() {
            r.columns.insert("allowed_vlans".into(), "10,20,30".into());
        }
    });
    let words = said(&trace(&d, "ACC-1", "10.100.0.10"));
    assert!(
        words.contains(
            "DIST-1's MAC table has 00:00:0c:07:ac:63 on Po1, which its own tables say does not carry VLAN 99."
        ),
        "{words}"
    );
}

/// A route-map that sets a next hop is a policy route where an interface
/// applies it. Where the device was not asked which one does, the trace says
/// that, and does not follow it; where it said that none does, there is
/// nothing to say.
#[test]
fn a_route_map_that_steers_is_said_to_be_unread() {
    let guest_out = |d: &mut DeviceIn| {
        let mut r = row("show_route_map", &[("seq", "10")]);
        r.extra.insert("name".into(), json!("GUEST-OUT"));
        r.extra.insert("action".into(), json!("permit"));
        r.extra
            .insert("set_clauses".into(), json!(["ip next-hop 172.16.40.1"]));
        d.tables.get_mut("policy_route").unwrap().push(r);
    };
    let asked = trace(
        &with(branch(), "BR-RTR-1", guest_out),
        "BR-RTR-1",
        "10.100.0.20",
    );
    let h = &asked.forward.paths[0].hops[0];
    assert_eq!(h.next_hop.as_deref(), Some("10.40.10.1"));
    assert!(!said(&asked).contains("Route-map"), "{}", said(&asked));

    let d = with(branch(), "BR-RTR-1", |d| {
        guest_out(d);
        d.tables
            .get_mut("policy_route")
            .unwrap()
            .retain(|r| r.command != "show_ip_policy");
    });
    let o = trace(&d, "BR-RTR-1", "10.100.0.20");
    let h = &o.forward.paths[0].hops[0];
    assert_eq!(h.next_hop.as_deref(), Some("10.40.10.1"));
    assert_eq!(
        h.notes
            .iter()
            .filter(|n| n.starts_with("Route-map GUEST-OUT"))
            .count(),
        1,
        "{:?}",
        h.notes
    );
}

/// The Palo Alto's route to HQ is static, into a tunnel whose far end is
/// named: nothing there is attached. Its default route is static, and the
/// source translated to `ethernet1/1` is translated to that port's address.
#[test]
fn a_palo_altos_static_routes_and_its_interface_nat_are_what_they_are() {
    let o = trace(edge(), "CORE-SW", "10.100.0.10");
    let p = &o.forward.paths[0];
    let h = hop(p, "PA-EDGE-1");
    assert_eq!(h.decision, Decision::Lpm);
    assert_eq!(h.matched.as_ref().unwrap().kind, "static");
    assert_eq!(h.out_interface.as_deref(), Some("tunnel.1"));
    assert_eq!(h.overlay.as_ref().unwrap().remote, "192.0.2.30");
    assert!(
        matches!(&p.ending, Ending::Unmanaged { next_hop, .. } if next_hop == "192.0.2.30"),
        "{:?}",
        p.ending
    );
    let o = trace(edge(), "10.60.10.21", "198.51.100.7");
    let h = hop(&o.forward.paths[0], "PA-EDGE-1");
    assert_eq!(h.matched.as_ref().unwrap().kind, "static");
    assert_eq!(
        h.nat
            .iter()
            .map(|n| (n.was.as_str(), n.now.as_str()))
            .collect::<Vec<_>>(),
        vec![("10.60.10.21", "203.0.113.10")]
    );
    assert!(!said(&o).contains("NAT rule"), "{}", said(&o));
}

/// The same static route with the tunnel's far end not read: where the
/// packet goes from there is not known, and it is not said to arrive.
#[test]
fn a_route_out_of_an_interface_alone_is_no_arrival() {
    let d = with(edge(), "PA-EDGE-1", |d| {
        d.tables.remove("tunnel");
    });
    let o = trace(&d, "10.60.10.21", "10.100.0.10");
    assert!(
        matches!(&o.forward.paths[0].ending, Ending::Insufficient { at: Some(a), reason } if a == "PA-EDGE-1" && reason.contains("tunnel.1")),
        "{:?}",
        o.forward.paths[0].ending
    );
}

// ---------------------------------------------- what a table's words mean

/// BGP over an unnumbered link names its neighbour by the link's own
/// address in the routing table and by an address of the neighbour's in the
/// kernel's: one way out, and no disagreement to report.
#[test]
fn an_unnumbered_neighbour_under_its_two_addresses_is_one_way() {
    let d = common::collected(&common::network("edge-and-rack"));
    let o = trace(&d, "10.65.10.40", "10.65.20.60");
    let h = hop(&o.forward.paths[0], "cl-leaf1");
    assert_eq!(h.out_interface.as_deref(), Some("swp51"));
    assert!(
        !said(&o).contains("the routing table holds"),
        "{}",
        said(&o)
    );
    // Another way out is still told, link-local or not.
    let elsewhere = with(&d, "cl-leaf1", |d| {
        for r in d.tables.get_mut("route").unwrap() {
            if r.columns.get("prefix").map(String::as_str) == Some("0.0.0.0/0") {
                r.columns.insert("interface".into(), "swp52".into());
            }
        }
    });
    let o = trace(&elsewhere, "10.65.10.40", "10.65.20.60");
    assert!(said(&o).contains("the routing table holds"), "{}", said(&o));
}

/// ArubaOS-Switch gives the mask beside its address and its gateway above
/// the table, in one reply.
#[test]
fn an_aruba_switch_hands_its_packet_to_the_gateway_it_states() {
    let d = common::collected(&common::network("office-mixed"));
    let o = trace(&d, "SW-ACC-1", "8.8.8.8");
    let h = hop(&o.forward.paths[0], "SW-ACC-1");
    assert_eq!(h.decision, Decision::Gateway, "{:?}", o.forward.paths[0]);
    assert_eq!(h.next_device.as_deref(), Some("CX-CORE-1"));
}

/// A FortiGate with virtual domains has a table in each and none of its own:
/// the message names the ones that were read, which the question can be
/// asked in.
#[test]
fn a_missing_global_table_names_the_ones_that_were_read() {
    let d = with(branch(), "FGT-1", |d| {
        for t in ["route", "fib"] {
            for (i, r) in d.tables.entry(t.into()).or_default().iter_mut().enumerate() {
                let vdom = if i % 2 == 0 { "root" } else { "BRANCH" };
                r.columns.insert("vrf".into(), vdom.into());
            }
        }
    });
    let o = trace(&d, "FGT-1", "8.8.8.8");
    assert!(
        matches!(&o.forward.paths[0].ending, Ending::Insufficient { reason, .. }
            if reason.contains("No routing table for the global table was collected from FGT-1 (those of VRF BRANCH and VRF root were)")),
        "{:?}",
        o.forward.paths[0].ending
    );
}

/// Two equal paths there and one back: the way back is one of the two
/// turned round, which is how any network with two cores answers.
#[test]
fn a_way_back_that_is_one_of_the_equal_paths_there_is_no_other_way() {
    for (d, from, to) in [
        (campus(), "DIST-1", "10.100.0.10"),
        (campus(), "10.10.0.101", "10.100.0.20"),
        (fabric(), "LEAF-3", "10.32.1.11"),
    ] {
        let o = trace(d, from, to);
        assert!(o.forward.paths.len() > 1, "{from} to {to}");
        let a = o.asymmetry.as_ref().unwrap();
        assert!(a.symmetric && a.notes.is_empty(), "{from} to {to}: {a:?}");
    }
}

/// The command a hop was decided from, as it was typed on the device, and
/// not the name the collection keeps the step by.
#[test]
fn a_hop_names_the_command_as_it_was_typed() {
    let sent = |d: &[DeviceIn]| {
        let o = trace(d, "LEAF-3", "10.32.1.11");
        let m = o.forward.paths[0].hops[0].matched.clone().unwrap();
        serde_json::to_value(m).unwrap()["sent"].clone()
    };
    let d = with(fabric(), "LEAF-3", |d| {
        for r in d.tables.get_mut("fib").unwrap() {
            r.columns
                .insert("_cmd".into(), "show forwarding ipv4 route detail".into());
        }
    });
    assert_eq!(sent(&d), "show forwarding ipv4 route detail");
    // A run that kept no more has the step's words.
    assert_eq!(sent(fabric()), "show forwarding ipv4 route");
}
