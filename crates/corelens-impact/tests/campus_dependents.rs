//! What depends on a touched object, on a run of the simulated campus read
//! from its replies with no session and no device, the way a collection
//! reads them: each dependent cited by device, command and time, and every
//! fact a change on the campus moves predicted.

mod common;

use std::collections::BTreeSet;

use common::*;
use corelens_impact::*;
use corelens_topology::diff::FactChange;
use corelens_topology::ifname::key as port_key;
use corelens_topology::Row;

fn touched(device: &str, object: Object, change: Change) -> Touched {
    Touched {
        device: device.into(),
        object,
        change,
    }
}

fn known(a: &Assessment) -> (&Vec<Dependent>, &Expected, &Vec<String>) {
    match &a.impact {
        Impact::Known {
            dependents,
            expected,
            reached,
        } => (dependents, expected, reached),
        other => panic!("{:?}: {other:?}", a.touched),
    }
}

/// The dependents on `device` of `kind` whose subject is `subject`.
fn named<'a>(deps: &'a [Dependent], device: &str, kind: Kind, subject: &str) -> Vec<&'a Dependent> {
    deps.iter()
        .filter(|d| d.device == device && d.kind == kind && d.subject == subject)
        .collect()
}

#[test]
fn shutting_a_routed_uplink_names_its_neighbour_its_adjacencies_its_routes_and_the_prefix_it_withdraws(
) {
    let campus = Campus::new();
    let run = campus.run(&campus.net);
    let shut = touched(
        "DIST-1",
        Object::Interface {
            name: "Twe1/1/1".into(),
        },
        Change::Down,
    );
    let out = assess(Some(&run), &[shut]);
    let (deps, expected, reached) = known(&out[0]);

    // Every dependent is cited by the device it is on, a command and the
    // time that device's replies came.
    for d in deps {
        assert_eq!(d.cite.device, d.device, "{d:?}");
        assert!(d.cite.command.starts_with("show "), "{d:?}");
        assert_eq!(d.cite.ran_at, ran_at(&campus, &d.device), "{d:?}");
    }

    // CORE-1's neighbour on the far end of the cable.
    let n: Vec<&Dependent> = deps
        .iter()
        .filter(|d| {
            d.device == "CORE-1"
                && d.kind == Kind::Neighbor
                && port_key(&d.subject) == port_key("Twe1/0/1")
        })
        .collect();
    assert_eq!(n.len(), 1, "{deps:#?}");
    assert_eq!(n[0].because, Because::CableOnPort);
    assert!(n[0].cite.command.contains("neighbors detail"), "{:?}", n[0]);

    // The OSPF adjacency on both ends.
    let dist = named(deps, "DIST-1", Kind::Adjacency, "ospf 10.0.0.1");
    assert_eq!(dist.len(), 1, "{deps:#?}");
    assert_eq!(dist[0].cite.command, "show ip ospf neighbor");
    let core = named(deps, "CORE-1", Kind::Adjacency, "ospf 10.0.0.11");
    assert_eq!(core.len(), 1, "{deps:#?}");
    assert_eq!(core[0].cite.command, "show ip ospf neighbor");
    // CORE-1's adjacency to DIST-2 is not on the cable.
    assert!(
        named(deps, "CORE-1", Kind::Adjacency, "ospf 10.0.0.12").is_empty(),
        "{deps:#?}"
    );

    // DIST-1's routes via 10.0.1.2: those with only that next hop, and
    // those, the server network among them, whose two equal-cost paths
    // narrow to the one through CORE-2.
    for (prefix, because) in [
        ("10.0.0.1/32", Because::NextHopOnPort),
        ("10.0.1.4/31", Because::NextHopOnPort),
        ("0.0.0.0/0", Because::EcmpNarrows),
        ("10.0.0.12/32", Because::EcmpNarrows),
        ("10.0.1.0/31", Because::EcmpNarrows),
        ("10.100.0.0/24", Because::EcmpNarrows),
    ] {
        let r = named(deps, "DIST-1", Kind::Route, prefix);
        assert_eq!(
            r.iter().map(|r| r.because).collect::<Vec<_>>(),
            [because],
            "{prefix}: {deps:#?}"
        );
        assert_eq!(r[0].cite.command, "show ip route");
    }
    // A route through DIST-1's other uplink does not depend on this one.
    assert!(
        named(deps, "DIST-1", Kind::Route, "10.0.1.8/31").is_empty(),
        "{deps:#?}"
    );

    // The /31 is withdrawn from CORE-2 and DIST-2, which learned it.
    for device in ["CORE-2", "DIST-2"] {
        let w = named(deps, device, Kind::Route, "10.0.1.2/31");
        assert_eq!(
            w.iter().map(|r| r.because).collect::<Vec<_>>(),
            [Because::ConnectedPrefixWithdrawn],
            "{device}: {deps:#?}"
        );
        assert_eq!(w[0].cite.command, "show ip route");
    }
    assert!(expected.classes.iter().any(|c| matches!(c, Class::PrefixWithdrawn { prefix, mask, devices, .. } if prefix == "10.0.1.2" && mask == "31" && devices.contains("CORE-2") && devices.contains("DIST-2"))), "{expected:#?}");

    // The access switches hold no route and run no OSPF: nothing on them
    // depends on a routed uplink.
    assert_eq!(reached, &["CORE-1", "CORE-2", "DIST-2"], "{deps:#?}");

    // What OSPF would do is expected: the /31 gone where it was learned,
    // the link's own facts at both ends, and elsewhere in area 0 a route
    // that changes its next hops while its prefix stays reachable.
    let fact = |device: &str, table: &str, key: &str, change: &str, columns: &[&str]| FactChange {
        device: device.into(),
        table: table.into(),
        key: key.into(),
        change: change.into(),
        columns: columns
            .iter()
            .map(|c| corelens_topology::diff::ColumnChange {
                column: c.to_string(),
                before: "a".into(),
                after: "b".into(),
            })
            .collect(),
    };
    let core1 = run.device("CORE-1").unwrap();
    let cdp = core1
        .rows("neighbor")
        .iter()
        .find(|r| {
            r.row
                .get("local_if")
                .is_some_and(|l| port_key(l) == port_key("Twe1/0/1"))
        })
        .unwrap();
    for f in [
        fact("CORE-2", "route", "10.0.1.2 31", "lost", &[]),
        fact("DIST-2", "route", "10.0.1.2 31", "lost", &[]),
        fact("DIST-1", "route", "10.0.1.3 32", "lost", &[]),
        fact(
            "DIST-1",
            "route",
            "10.100.0.0 24",
            "changed",
            &["next_hop", "interface"],
        ),
        fact(
            "DIST-1",
            "route",
            "0.0.0.0 0",
            "changed",
            &["next_hop", "interface"],
        ),
        fact(
            "DIST-2",
            "route",
            "10.0.0.11 32",
            "changed",
            &["next_hop", "interface", "metric"],
        ),
        fact(
            "CORE-1",
            "neighbor",
            &corelens_topology::diff::fact_key("neighbor", &cdp.row),
            "lost",
            &[],
        ),
        fact(
            "CORE-1",
            "interface",
            "Twe1/0/1",
            "changed",
            &["admin", "oper"],
        ),
    ] {
        assert!(expected.covers(&f), "{f:?} is expected: {expected:#?}");
    }
    // And nothing else: an SVI the change does not reach, a prefix that
    // must stay reachable gone, a route's protocol changed, an access switch.
    for f in [
        fact("CORE-1", "interface", "Vlan100", "changed", &["admin"]),
        fact("CORE-2", "route", "10.100.0.0 24", "lost", &[]),
        // A route whose equal-cost paths narrow keeps its prefix: DIST-1
        // losing it altogether is not what the change does.
        fact("DIST-1", "route", "10.100.0.0 24", "lost", &[]),
        fact("DIST-1", "route", "0.0.0.0 0", "lost", &[]),
        fact("DIST-2", "route", "10.0.0.11 32", "changed", &["proto"]),
        fact("ACC-1", "stp", "10 Po1", "changed", &["role"]),
    ] {
        assert!(!expected.covers(&f), "{f:?} is not expected");
    }
}

/// Prediction covers observation: every fact a change on the campus moves,
/// read from the simulator's replies before and after, is one its impact
/// expected. `unpredicted` names the facts a case allows to move without
/// a prediction, and is asserted, never skipped silently.
struct Case {
    /// The replies after the change, as a scenario laid over the campus.
    replies: &'static str,
    touched: Vec<Touched>,
    unpredicted: &'static [(&'static str, &'static str, &'static str)],
}

fn cases() -> Vec<Case> {
    vec![
        // VLAN 30 taken off DIST-1's trunk to ACC-3.
        Case {
            replies: "vlan-missing-on-trunk",
            touched: vec![touched(
                "DIST-1",
                Object::TrunkVlan {
                    interface: "Po13".into(),
                    vlan: 30,
                },
                Change::Removed,
            )],
            unpredicted: &[],
        },
        // DIST-1's Twe1/0/6 taken out of Port-channel13 (its channel-group removed).
        Case {
            replies: "port-channel-member-suspended",
            touched: vec![touched(
                "DIST-1",
                Object::Interface {
                    name: "Twe1/0/6".into(),
                },
                Change::Removed,
            )],
            unpredicted: &[],
        },
    ]
}

#[test]
fn every_fact_a_change_on_the_campus_moves_was_expected() {
    let campus = Campus::new();
    let run = campus.run(&campus.net);
    for case in cases() {
        let mut expected = Expected::default();
        for a in assess(Some(&run), &case.touched) {
            expected.merge(known(&a).1.clone());
        }
        let moved = campus.moved(case.replies);
        let missed: Vec<&FactChange> = moved.iter().filter(|f| !expected.covers(f)).collect();
        let allowed: BTreeSet<(String, String, String)> = case
            .unpredicted
            .iter()
            .map(|(d, t, k)| (d.to_string(), t.to_string(), k.to_string()))
            .collect();
        let got: BTreeSet<(String, String, String)> = missed
            .iter()
            .map(|f| (f.device.clone(), f.table.clone(), f.key.clone()))
            .collect();
        assert_eq!(
            got, allowed,
            "{}: facts that moved unpredicted: {missed:#?}",
            case.replies
        );
    }
}

/// The change touched DIST-1's Po13 only: what it expects is held to that,
/// so a fault elsewhere on the same VLAN is not covered by it.
#[test]
fn what_a_trunk_change_expects_does_not_cover_an_unrelated_fault() {
    let campus = Campus::new();
    let run = campus.run(&campus.net);
    let out = assess(
        Some(&run),
        &[touched(
            "DIST-1",
            Object::TrunkVlan {
                interface: "Po13".into(),
                vlan: 30,
            },
            Change::Removed,
        )],
    );
    let (deps, expected, _) = known(&out[0]);
    // The far end of the trunk, on ACC-3's bundle.
    let peer = named(deps, "ACC-3", Kind::TrunkPeer, "Po1");
    assert_eq!(peer.len(), 1, "{deps:#?}");
    assert_eq!(peer[0].cite.command, "show interfaces trunk");
    // Once: its cables name the bundle in one spelling, its member ports'
    // table in another.
    let peers: Vec<&str> = deps
        .iter()
        .filter(|d| d.kind == Kind::TrunkPeer)
        .map(|d| d.subject.as_str())
        .collect();
    assert_eq!(peers.len(), 1, "{peers:?}");
    let elsewhere = campus.moved("port-channel-member-suspended");
    assert!(
        elsewhere.iter().any(|f| !expected.covers(f)),
        "a member leaving a bundle is not a VLAN coming off a trunk"
    );
    let route = FactChange {
        device: "CORE-2".into(),
        table: "route".into(),
        key: "10.0.1.2 31".into(),
        change: "lost".into(),
        columns: Vec::new(),
    };
    assert!(!expected.covers(&route));
}

#[test]
fn ios_standby_brief_leaves_the_peer_beside_the_row_and_the_group_s_other_member_is_found() {
    let campus = Campus::new();
    let run = campus.run(&campus.net);
    let dist1 = run.device("DIST-1").unwrap();
    let vl10 = dist1
        .rows("fhrp")
        .iter()
        .find(|r| r.row.get("interface") == Some("Vl10"))
        .expect("DIST-1 has HSRP on Vl10");
    // The Active and Standby columns are not the table's peer: they stay
    // beside the row as the template named them.
    assert_eq!(vl10.row.get("peer_ip"), None, "{:?}", vl10.row);
    assert_eq!(
        vl10.row.extra.get("active").and_then(|v| v.as_str()),
        Some("local")
    );
    assert_eq!(
        vl10.row.extra.get("standby").and_then(|v| v.as_str()),
        Some("10.10.0.3")
    );

    let out = assess(
        Some(&run),
        &[touched(
            "DIST-1",
            Object::FhrpGroup {
                interface: "Vlan10".into(),
                group: "10".into(),
            },
            Change::Changed,
        )],
    );
    let (deps, expected, reached) = known(&out[0]);
    let peer = named(deps, "DIST-2", Kind::FhrpPeer, "10");
    assert_eq!(peer.len(), 1, "{deps:#?}");
    assert_eq!(peer[0].cite.command, "show standby brief");
    assert_eq!(peer[0].cite.ran_at, ran_at(&campus, "DIST-2"));
    assert_eq!(reached, &["DIST-2"]);
    assert!(
        expected
            .facts
            .iter()
            .any(|f| f.device == "DIST-2" && f.table == "fhrp"),
        "{expected:#?}"
    );
}

#[test]
fn an_object_whose_dependents_cannot_be_read_says_why() {
    let campus = Campus::new();
    let mut run = campus.run(&campus.net);
    let shut = |device: &str| {
        touched(
            device,
            Object::Interface {
                name: "ge-0/0/0".into(),
            },
            Change::Down,
        )
    };

    // A Junos device in the run: its configuration is not mapped here.
    let mut junos = DeviceRows {
        name: "EDGE-J".into(),
        os: Some("juniper_junos".into()),
        ..Default::default()
    };
    junos.feeds.insert("interface".into());
    run.devices.push(junos);
    assert_eq!(
        assess(Some(&run), &[shut("EDGE-J")])[0].impact,
        Impact::Unknown(Unknown::NotMapped)
    );

    // A platform whose catalog has no command for the table.
    let mut xe = DeviceRows {
        name: "EDGE-X".into(),
        os: Some("cisco_xe".into()),
        ..Default::default()
    };
    xe.feeds.insert("interface".into());
    run.devices.push(xe);
    let trunk = touched(
        "EDGE-X",
        Object::TrunkVlan {
            interface: "Ethernet1/1".into(),
            vlan: 30,
        },
        Change::Removed,
    );
    assert_eq!(
        assess(Some(&run), &[trunk])[0].impact,
        Impact::Unknown(Unknown::NotCollected {
            table: "trunk".into()
        })
    );

    assert_eq!(
        assess(Some(&run), &[shut("NOT-THERE")])[0].impact,
        Impact::Unknown(Unknown::NotInRun)
    );
    assert_eq!(
        assess(None, &[shut("DIST-1")])[0].impact,
        Impact::Unknown(Unknown::NoRun)
    );
}

/// A device name is data: one read from a neighbour's reply is carried in
/// its own field and in no sentence, whatever it says.
#[test]
fn a_name_read_from_a_device_is_only_ever_a_field() {
    let campus = Campus::new();
    let run = campus.run(&campus.net);
    let out = assess(
        Some(&run),
        &[touched(
            "DIST-1",
            Object::Interface {
                name: "Twe1/1/1".into(),
            },
            Change::Down,
        )],
    );
    let json = serde_json::to_value(&out).unwrap();
    let (deps, _, _) = known(&out[0]);
    for (i, d) in deps.iter().enumerate() {
        let v = &json[0]["impact"]["dependents"][i];
        assert_eq!(v["device"], d.device.as_str());
        // `because` is one of a fixed set of codes.
        assert!(
            v["because"]
                .as_str()
                .unwrap()
                .chars()
                .all(|c| c.is_ascii_lowercase() || c == '_'),
            "{v}"
        );
    }
}

/// A platform's routing table as its reader gives it, for the joins to
/// read or refuse: NX-OS and EOS name a connected route `direct` or
/// `connected`, put a route's equal-cost interfaces in one cell and its
/// length in the prefix, and AOS-CX names no interface at all. The joins
/// read IOS's table, so on these a shut port's routes cannot be said and
/// the platform is not mapped, rather than known to have none.
#[test]
fn a_platform_whose_routing_table_the_joins_do_not_read_is_not_mapped() {
    let row = |cols: &[(&str, &str)]| CitedRow {
        row: Row {
            command: "route".into(),
            columns: cols
                .iter()
                .map(|(c, v)| (c.to_string(), v.to_string()))
                .collect(),
            extra: Default::default(),
            at: None,
        },
        cite: Cite {
            device: "LEAF".into(),
            command: "show ip route".into(),
            ran_at: RAN_AT,
        },
    };
    let platforms = [
        (
            "cisco_nxos",
            "Eth1/49",
            vec![
                row(&[
                    ("vrf", "default"),
                    ("prefix", "10.2.2.0/24"),
                    ("proto", "ospf-1"),
                    ("next_hop", "198.51.100.2, 198.51.100.6"),
                    ("interface", "Eth1/49, Eth1/50"),
                ]),
                row(&[
                    ("vrf", "default"),
                    ("prefix", "198.51.100.0/31"),
                    ("proto", "direct"),
                    ("interface", "Eth1/49"),
                ]),
            ],
        ),
        (
            "arista_eos",
            "Ethernet49/1",
            vec![
                row(&[
                    ("vrf", "default"),
                    ("prefix", "10.2.2.0/24"),
                    ("proto", "eBGP"),
                    ("next_hop", "198.51.100.2, 198.51.100.6"),
                    ("interface", "Ethernet49/1, Ethernet50/1"),
                ]),
                row(&[
                    ("vrf", "default"),
                    ("prefix", "198.51.100.0/31"),
                    ("proto", "connected"),
                    ("interface", "Ethernet49/1"),
                ]),
            ],
        ),
        (
            "aoscx",
            "1/1/49",
            vec![
                row(&[
                    ("prefix", "10.2.2.0/24"),
                    ("proto", "ospf"),
                    ("next_hop", "198.51.100.2"),
                ]),
                row(&[("prefix", "198.51.100.0/31"), ("proto", "connected")]),
            ],
        ),
    ];
    for (os, port, routes) in platforms {
        let mut leaf = DeviceRows {
            name: "LEAF".into(),
            os: Some(os.into()),
            ..Default::default()
        };
        leaf.feeds
            .extend(["interface".to_string(), "route".to_string()]);
        leaf.tables.insert("route".into(), routes);
        let run = Run {
            id: "leaf".into(),
            devices: vec![leaf],
            links: Vec::new(),
        };
        let out = assess(
            Some(&run),
            &[touched(
                "LEAF",
                Object::Interface { name: port.into() },
                Change::Down,
            )],
        );
        assert_eq!(out[0].impact, Impact::Unknown(Unknown::NotMapped), "{os}");
    }
}

/// A trunk's allowed list is configuration: no spanning tree reconverging
/// moves it. A VLAN's classes never cover it changing on a trunk the
/// change did not touch, on the same VLAN or on the same device.
#[test]
fn an_allowed_list_changed_on_a_trunk_the_change_did_not_touch_is_not_expected() {
    let campus = Campus::new();
    let run = campus.run(&campus.net);
    // The trunk's VLAN list in `column` as the run read it, and the same
    // list without `vlan`.
    let list_change = |device: &str, port: &str, column: &str, vlan: u16, add: bool| {
        let r = run
            .device(device)
            .unwrap()
            .rows("trunk")
            .iter()
            .find(|r| {
                r.row
                    .get("interface")
                    .is_some_and(|i| port_key(i) == port_key(port))
            })
            .unwrap_or_else(|| panic!("{device} {port} is a trunk"));
        let before = r.row.get(column).unwrap_or("").to_string();
        let mut vlans: Vec<String> = before
            .split(',')
            .map(str::trim)
            .filter(|v| !v.is_empty() && *v != "none" && *v != vlan.to_string())
            .map(str::to_string)
            .collect();
        if add {
            vlans.push(vlan.to_string());
        }
        let after = if vlans.is_empty() {
            "none".to_string()
        } else {
            vlans.join(",")
        };
        assert_ne!(before, after, "{device} {port} {column}");
        FactChange {
            device: device.into(),
            table: "trunk".into(),
            key: corelens_topology::diff::fact_key("trunk", &r.row),
            change: "changed".into(),
            columns: vec![corelens_topology::diff::ColumnChange {
                column: column.into(),
                before,
                after,
            }],
        }
    };

    // VLAN 30 off DIST-1's Po13.
    let out = assess(
        Some(&run),
        &[touched(
            "DIST-1",
            Object::TrunkVlan {
                interface: "Po13".into(),
                vlan: 30,
            },
            Change::Removed,
        )],
    );
    let (_, expected, _) = known(&out[0]);
    assert!(
        expected.covers(&list_change("DIST-1", "Po13", "allowed_vlans", 30, false)),
        "the touched trunk's own list: {expected:#?}"
    );
    assert!(
        expected.covers(&list_change(
            "ACC-3",
            "Te1/1/3",
            "forwarding_vlans",
            30,
            true
        )),
        "the spanning tree moves forwarding: {expected:#?}"
    );
    for f in [
        list_change("DIST-2", "Twe1/0/3", "allowed_vlans", 30, false),
        list_change("DIST-1", "Po11", "allowed_vlans", 30, false),
        list_change("ACC-3", "Po1", "allowed_vlans", 30, false),
    ] {
        assert!(!expected.covers(&f), "{f:?} is not expected: {expected:#?}");
    }

    // An access port in VLAN 10 shut on ACC-1.
    let out = assess(
        Some(&run),
        &[touched(
            "ACC-1",
            Object::Interface {
                name: "Gi1/0/1".into(),
            },
            Change::Down,
        )],
    );
    let (_, expected, _) = known(&out[0]);
    for f in [
        list_change("DIST-1", "Po11", "allowed_vlans", 10, false),
        list_change("ACC-1", "Po1", "allowed_vlans", 10, false),
        list_change("ACC-2", "Po1", "active_vlans", 10, false),
    ] {
        assert!(!expected.covers(&f), "{f:?} is not expected: {expected:#?}");
    }
}

/// A routing process removed withdraws what only its device originates:
/// DIST-1's loopback leaves every router that learned it. A prefix that
/// another router also has connected stays reachable through it.
#[test]
fn removing_a_routing_process_withdraws_the_prefixes_only_its_device_originates() {
    let campus = Campus::new();
    let run = campus.run(&campus.net);
    let out = assess(
        Some(&run),
        &[touched(
            "DIST-1",
            Object::RoutingProcess {
                proto: "ospf".into(),
                id: Some("1".into()),
            },
            Change::Removed,
        )],
    );
    let (deps, expected, reached) = known(&out[0]);
    let lost = |device: &str, key: &str| FactChange {
        device: device.into(),
        table: "route".into(),
        key: key.into(),
        change: "lost".into(),
        columns: Vec::new(),
    };
    for device in ["CORE-1", "CORE-2", "DIST-2"] {
        let w = named(deps, device, Kind::Route, "10.0.0.11/32");
        assert_eq!(
            w.iter().map(|r| r.because).collect::<Vec<_>>(),
            [Because::ProcessPrefixWithdrawn],
            "{device}: {deps:#?}"
        );
        assert_eq!(w[0].cite.device, device);
        assert_eq!(w[0].cite.command, "show ip route");
        assert!(reached.iter().any(|r| r == device), "{reached:?}");
        assert!(
            expected.covers(&lost(device, "10.0.0.11 32")),
            "{device}: {expected:#?}"
        );
    }
    // DIST-2 has VLAN 10's network connected as well, and the server
    // network is CORE-1's and CORE-2's: neither is DIST-1's alone.
    for (device, key) in [("CORE-1", "10.10.0.0 24"), ("CORE-2", "10.100.0.0 24")] {
        assert!(
            !expected.covers(&lost(device, key)),
            "{device} {key}: {expected:#?}"
        );
    }
    assert!(
        named(deps, "CORE-1", Kind::Route, "10.10.0.0/24").is_empty(),
        "{deps:#?}"
    );
}
